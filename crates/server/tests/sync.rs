use anyhow::Result;
use sanukite_server::{Exposure, Server, Store, backup, restore};
use sanukite_transport::{Client, Error, Invite};
use std::{
    net::{Ipv4Addr, SocketAddrV4},
    path::Path,
};
use tempfile::tempdir;
use tokio::runtime::{Builder, Runtime};

fn runtime() -> Runtime {
    Builder::new_multi_thread()
        .enable_all()
        .worker_threads(2)
        .build()
        .unwrap()
}

fn start(rt: &Runtime, dir: &Path) -> Result<Option<String>> {
    let server = rt.block_on(Server::bind(
        dir,
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0),
        Exposure::Lan,
    ))?;
    let text = server.first_invite.as_ref().map(Invite::encode);
    rt.spawn(server.serve());
    Ok(text)
}

#[test]
fn closing_registration_invalidates_invites_but_keeps_connected_devices() -> Result<()> {
    let tmp = tempdir()?;
    let dir = tmp.path().join("data");
    let (credentials, outstanding) = {
        let rt = runtime();
        let first = start(&rt, &dir)?.unwrap();
        let device = Client::pair(&first, "registered")?;
        (
            device.credentials(),
            Store::open(&dir)?.issue("main")?.encode(),
        )
    };
    let addr = Store::previous_lan(&dir)?.unwrap();
    let rt = runtime();
    let closed = sanukite_server::Policy {
        methods: vec![],
        oidc: None,
    };
    let host = rt.block_on(Server::bind_with_policy(
        &dir,
        addr,
        Exposure::Lan,
        Some(closed),
    ))?;
    assert!(host.first_invite.is_none());
    rt.spawn(host.serve());
    assert!(Client::connect(&credentials)?.heads(0)?.is_empty());
    assert!(Store::open(&dir)?.issue("main").is_err());
    assert!(matches!(
        Client::pair(&outstanding, "late"),
        Err(Error::Unauthorized)
    ));
    drop(rt);
    let rt = runtime();
    let host = rt.block_on(Server::bind(&dir, addr, Exposure::Lan))?;
    assert!(host.first_invite.is_none());
    assert!(Store::open(&dir)?.policy()?.methods.is_empty());
    Ok(())
}

#[test]
fn pin_policy_survives_restart_and_limits_each_invitation() -> Result<()> {
    use sanukite_server::{Method, Policy};
    let tmp = tempdir()?;
    let dir = tmp.path().join("data");
    let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
    let policy = |method| {
        Some(Policy {
            methods: vec![method],
            oidc: None,
        })
    };
    {
        let rt = runtime();
        let host = rt.block_on(Server::bind_with_policy(
            &dir,
            addr,
            Exposure::Lan,
            policy(Method::Pin),
        ))?;
        assert!(host.first_invite.is_none());
        rt.spawn(host.serve());
        let mut store = Store::open(&dir)?;
        assert!(store.issue("main").is_err());
        assert!(store.issue_pin("main", "123").is_err());
        let invite = store.issue_pin("main", "036942")?.encode();
        assert!(matches!(
            Client::pair(&invite, "blank"),
            Err(Error::Unauthorized)
        ));
        for _ in 0..5 {
            assert!(matches!(
                Client::pair_with_pin(&invite, "test", "100000"),
                Err(Error::Unauthorized)
            ));
        }
        assert!(matches!(
            Client::pair_with_pin(&invite, "test", "036942"),
            Err(Error::Unauthorized)
        ));
        assert!(store.devices()?.is_empty());
    }
    let rt = runtime();
    assert!(start(&rt, &dir)?.is_none());
    let mut store = Store::open(&dir)?;
    assert!(store.issue("main").is_err());
    let invite = store.issue_pin("main", "720193")?.encode();
    let client = Client::pair_with_pin(&invite, "phone", "720193")?;
    assert!(client.heads(0)?.is_empty());
    assert!(matches!(
        Client::pair_with_pin(&invite, "again", "720193"),
        Err(Error::Unauthorized)
    ));
    assert_eq!(store.devices()?.len(), 1);
    Ok(())
}

#[test]
fn https_pair_sync_conflict_replay_notifications_and_revocation() -> Result<()> {
    let rt = runtime();
    let dir = tempdir()?;
    let data = dir.path().join("data");
    let invite = start(&rt, &data)?.unwrap();
    let mut store = Store::open(&data)?;
    let pc = Client::pair(&invite, "Windows")?;
    assert!(matches!(
        Client::pair(&invite, "reuse"),
        Err(Error::Unauthorized)
    ));
    let phone = Client::pair(&store.issue("main")?.encode(), "Android")?;
    let private = Client::pair(&store.issue("private")?.encode(), "iPhone")?;
    assert_eq!(pc.vault_id(), phone.vault_id());
    assert_ne!(pc.vault_id(), private.vault_id());

    let mut watch = phone.watch()?;
    assert_eq!(watch.next_seq()?, 0);
    let bytes = "## 計画\n新しいノート".as_bytes();
    let path = "仕事/計画.md";
    let first = pc.push("a", path, 0, Some(bytes))?;
    assert_eq!(first, 1);
    assert_eq!(watch.next_seq()?, first);
    let first_page = phone.changes(0)?;
    assert_eq!(first_page.len(), 1);
    assert_eq!(first_page[0].data.as_deref(), Some(bytes));
    assert!(private.changes(0)?.is_empty());
    assert_eq!(private.push("a", path, 0, Some(b"independent"))?, 1);

    assert_eq!(phone.push("b", path, 1, Some(&[]))?, 2);
    assert_eq!(pc.push("a", path, 0, Some(bytes))?, 1);
    assert!(matches!(
        pc.push("a", path, 0, Some(b"different")),
        Err(Error::Http(422))
    ));
    assert!(matches!(
        pc.push("c", path, 1, None),
        Err(Error::Conflict(2))
    ));
    assert_eq!(pc.push("d", path, 2, None)?, 3);
    assert!(matches!(
        phone.push("e", path, 2, Some(bytes)),
        Err(Error::Conflict(3))
    ));
    assert!(matches!(
        pc.push("bad", "../secret", 0, Some(bytes)),
        Err(Error::Http(422))
    ));
    let binary = vec![0u8; 1024 * 1024 + 1];
    assert_eq!(pc.push("file", "添付.png", 0, Some(&binary))?, 4);
    let resumed = Client::connect(&phone.credentials())?;
    let heads = resumed.heads(0)?;
    assert_eq!(heads.len(), 2);
    assert_eq!((heads[0].seq, heads[0].size), (3, None));
    assert_eq!(
        (heads[1].seq, heads[1].size),
        (4, Some(binary.len() as u64))
    );
    assert_eq!(resumed.current(0)?[0].seq, 3);
    assert_eq!(resumed.current(3)?[0].data.as_ref(), Some(&binary));
    assert_eq!(private.heads(0)?.len(), 1);
    let page = resumed.changes(1)?;
    assert_eq!(page.len(), 2);
    assert_eq!(page[0].data, Some(vec![]));
    assert_eq!(page[1].data, None);
    assert_eq!(resumed.changes(3)?[0].data.as_ref(), Some(&binary));
    assert!(resumed.changes(4)?.is_empty());
    assert!(matches!(resumed.changes(5), Err(Error::Http(410))));

    let android = store
        .devices()?
        .into_iter()
        .find(|row| row.2 == "Android")
        .unwrap();
    store.revoke(android.0)?;
    assert!(matches!(phone.heads(0), Err(Error::Unauthorized)));
    assert!(matches!(phone.changes(0), Err(Error::Unauthorized)));
    assert!(matches!(
        resumed.push("q", path, 3, Some(bytes)),
        Err(Error::Unauthorized)
    ));
    assert_eq!(pc.changes(0)?.len(), 3);
    Ok(())
}

#[test]
fn pinned_ca_and_expiration_are_enforced_before_pairing() -> Result<()> {
    let rt = runtime();
    let here = tempdir()?;
    let there = tempdir()?;
    let here_data = here.path().join("data");
    let there_data = there.path().join("data");
    let first = start(&rt, &here_data)?.unwrap();
    let other = start(&rt, &there_data)?.unwrap();
    let target = Invite::parse(&first)?;
    let wrong_server = first.replace(target.origin(), Invite::parse(&other)?.origin());
    assert!(matches!(
        Client::pair(&wrong_server, "Windows"),
        Err(Error::Certificate)
    ));
    // Nobody listens there. This one can pass by itself, the certificate of another server cannot.
    let nobody = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?;
    let silent = first.replace(target.origin(), &format!("https://{nobody}"));
    let error = Client::pair(&silent, "Windows").err().unwrap();
    assert!(matches!(error, Error::Connection) && error.temporary());
    assert!(!Error::Certificate.temporary());
    assert!(matches!(
        Invite::parse(&first.replace("https:", "http:")),
        Err(Error::Invalid)
    ));
    let mut parts: Vec<_> = first.split('|').collect();
    parts[4] = "broken";
    assert!(matches!(
        Invite::parse(&parts.join("|")),
        Err(Error::Invalid)
    ));
    assert!(Store::open(&there_data)?.devices()?.is_empty());
    rusqlite::Connection::open(here_data.join("server.sqlite3"))?
        .execute("UPDATE invites SET expires=unixepoch()-1", [])?;
    assert!(matches!(
        Client::pair(&first, "Windows"),
        Err(Error::Unauthorized)
    ));
    Ok(())
}

#[test]
fn restart_and_offline_restore_retain_data_without_reviving_access() -> Result<()> {
    let tmp = tempdir()?;
    let dir = tmp.path().join("data");
    let snapshot = tmp.path().join("backup");
    let destination = tmp.path().join("restored");
    let (credential, old_origin, vault) = {
        let rt = runtime();
        let pc = Client::pair(&start(&rt, &dir)?.unwrap(), "PC")?;
        pc.push("a", "hello.md", 0, Some(b"markdown"))?;
        assert!(backup(&dir, &snapshot).is_err());
        (
            pc.credentials(),
            pc.origin().to_owned(),
            pc.vault_id().to_owned(),
        )
    };
    assert_eq!(
        format!("https://{}", Store::previous_lan(&dir)?.unwrap()),
        old_origin
    );
    {
        let rt = runtime();
        assert!(start(&rt, &dir)?.is_none());
        let mut admin = Store::open(&dir)?;
        let latest = admin.issue("main")?;
        let client = Client::connect(&credential.replace(&old_origin, latest.origin()))?;
        assert_eq!(client.changes(0)?.len(), 1);
    }
    backup(&dir, &snapshot)?;
    assert!(restore(&snapshot, &dir).is_err());
    restore(&snapshot, &destination)?;
    assert!(Store::open(&destination)?.devices()?.is_empty());
    let rt = runtime();
    let recovered = Client::pair(&start(&rt, &destination)?.unwrap(), "Recovered")?;
    assert_ne!(vault, recovered.vault_id());
    assert_eq!(
        recovered.changes(0)?[0].data.as_deref(),
        Some(b"markdown".as_slice())
    );
    assert_eq!(recovered.push("b", "hello.md", 1, Some(b"new"))?, 2);
    Ok(())
}
