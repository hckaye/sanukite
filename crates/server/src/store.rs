use crate::cert;
use crate::{Method, Policy};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use sanukite_transport::{Change, Head, Invite, MAX_FILE, PAGE_SIZE, Pair, Push, secret};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::Path,
};

const DB: &str = "server.sqlite3";
const BACKUP: &str = "backup.sqlite3";

pub struct Store(pub(crate) Connection);

#[derive(Debug)]
pub(crate) enum Failure {
    Unauthorized,
    Invalid,
    Conflict(i64),
    Internal,
    TooLarge,
    StaleCursor,
}
impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::Internal
    }
}
type Reply<T> = std::result::Result<T, Failure>;

fn random_id() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| anyhow::anyhow!("OS random generator unavailable"))?;
    Ok(secret(bytes))
}

pub(crate) fn hash(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

fn valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
}

fn private_directory(path: &Path, recursive: bool) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.recursive(recursive).create(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        ensure!(
            fs::metadata(path)?.permissions().mode() & 0o077 == 0,
            "data directory must be private (chmod 700)"
        );
    }
    Ok(())
}

pub(crate) fn lock_directory(dir: &Path) -> Result<File> {
    private_directory(dir, true)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("server.lock"))?;
    file.try_lock()
        .context("Server is already running in this directory")?;
    Ok(file)
}

fn check_db(connection: &Connection) -> Result<()> {
    let app_id: i64 = connection.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let version: i64 = connection.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(
        app_id == 1397444180 && matches!(version, 1 | 2),
        "not a supported Sanukite Server DB"
    );
    Ok(())
}

impl Store {
    pub(crate) fn init(dir: &Path) -> Result<Self> {
        let mut connection = Connection::open(dir.join(DB))?;
        connection.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL;",
        )?;
        let new = connection.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 0;
        if new {
            let tx = connection.transaction()?;
            tx.execute_batch(include_str!("schema.sql"))?;
            let (der, key) = cert::authority()?;
            tx.execute(
                "INSERT INTO identity(id,root,private_key) VALUES(1,?,?)",
                params![der, key],
            )?;
            tx.commit()?;
        }
        check_db(&connection)?;
        if connection.pragma_query_value(None, "user_version", |r| r.get::<_, i32>(0))? == 1 {
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            tx.execute_batch(include_str!("registration.sql"))?;
            tx.commit()?;
        }
        Ok(Self(connection))
    }

    pub fn open(dir: &Path) -> Result<Self> {
        ensure!(dir.join(DB).is_file(), "run sanukite-server first");
        let connection =
            Connection::open_with_flags(dir.join(DB), rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        connection.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;")?;
        check_db(&connection)?;
        Ok(Self(connection))
    }

    pub(crate) fn ca_key(&self) -> Result<String> {
        Ok(self
            .0
            .query_row("SELECT private_key FROM identity", [], |r| r.get(0))?)
    }

    pub(crate) fn endpoint(&self) -> Result<Option<String>> {
        Ok(self
            .0
            .query_row("SELECT origin FROM identity", [], |r| r.get(0))?)
    }

    pub fn previous_lan(dir: &Path) -> Result<Option<std::net::SocketAddrV4>> {
        if !dir.join(DB).is_file() {
            return Ok(None);
        }
        let Some(origin) = Self::open(dir)?.endpoint()? else {
            return Ok(None);
        };
        let address = origin
            .strip_prefix("https://")
            .context("invalid stored origin")?;
        let endpoint = if address.contains(':') {
            address.to_owned()
        } else {
            format!("{address}:443")
        };
        Ok(Some(endpoint.parse().context(
            "restart with --public-url or explicitly choose --bind",
        )?))
    }

    pub(crate) fn publish(&self, origin: &str, public: bool) -> Result<()> {
        self.0.execute(
            "UPDATE identity SET origin=?, public=?",
            params![origin, public],
        )?;
        Ok(())
    }

    /// One local-admin operation. Persist only the hash of the one-time credential.
    pub fn issue(&mut self, name: &str) -> Result<Invite> {
        self.issue_grant(name, Method::Qr, None, None)
    }
    pub(crate) fn issue_grant(
        &mut self,
        name: &str,
        method: Method,
        pin: Option<&str>,
        expected: Option<&Policy>,
    ) -> Result<Invite> {
        ensure!(valid_name(name), "invalid Vault name");
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let policy = Policy::read(&tx)?;
        ensure!(
            policy.methods.contains(&method) && expected.is_none_or(|p| *p == policy),
            "登録方法が無効か、認証設定が変更されました"
        );
        let (origin, root): (String, Vec<u8>) = tx.query_row(
            "SELECT origin, CASE WHEN public THEN x'' ELSE root END FROM identity",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        tx.execute(
            "INSERT INTO vaults(id,name) VALUES(?,?) ON CONFLICT(name) DO NOTHING",
            params![random_id()?, name],
        )?;
        let vault: String =
            tx.query_row("SELECT id FROM vaults WHERE name=?", [name], |r| r.get(0))?;
        let token = random_id()?;
        let invite = Invite::new(&origin, &vault, &root, token.clone())?;
        tx.execute("DELETE FROM invites WHERE expires<=unixepoch()", [])?;
        tx.execute(
            "INSERT INTO invites(digest,vault,expires,method,pin_hash) VALUES(?,?,unixepoch()+600,?,?)",
            params![hash(&token), vault,method.to_possible_value().context("unknown method")?.get_name(),pin],
        )?;
        tx.commit()?;
        Ok(invite)
    }

    pub fn devices(&self) -> Result<Vec<(i64, String, String)>> {
        let mut q = self.0.prepare(
            "SELECT d.id,v.name,d.name FROM devices d JOIN vaults v ON d.vault=v.id ORDER BY d.id",
        )?;
        Ok(q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn revoke(&self, id: i64) -> Result<()> {
        ensure!(
            self.0.execute("DELETE FROM devices WHERE id=?", [id])? == 1,
            "unknown device"
        );
        Ok(())
    }

    pub(crate) fn pair(&mut self, digest: [u8; 32], request: Pair) -> Reply<String> {
        if !valid_name(&request.name) {
            return Err(Failure::Invalid);
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let (method,stored):(String,Option<String>)=tx.query_row(
            "SELECT method,pin_hash FROM invites WHERE digest=? AND vault=? AND expires>unixepoch() AND attempts<5",
            params![digest,request.vault],|r|Ok((r.get(0)?,r.get(1)?))
        ).optional()?.ok_or(Failure::Unauthorized)?;
        let method = Method::from_str(&method, false).map_err(|_| Failure::Internal)?;
        if !Policy::read(&tx)
            .map_err(|_| Failure::Internal)?
            .methods
            .contains(&method)
        {
            return Err(Failure::Unauthorized);
        }
        if method == Method::Pin {
            if request.pin.is_empty() {
                return Err(Failure::Unauthorized);
            }
            if !stored.is_some_and(|s| crate::auth::matches_pin(&s, &request.pin)) {
                tx.execute(
                    "UPDATE invites SET attempts=attempts+1 WHERE digest=?",
                    [digest],
                )?;
                tx.commit()?;
                return Err(Failure::Unauthorized);
            }
        } else if !request.pin.is_empty() || stored.is_some() {
            return Err(Failure::Unauthorized);
        }
        if tx.execute(
            "DELETE FROM invites WHERE digest=? AND vault=? AND expires>unixepoch()",
            params![digest, request.vault],
        )? != 1
        {
            return Err(Failure::Unauthorized);
        }
        let token = random_id().map_err(|_| Failure::Internal)?;
        tx.execute(
            "INSERT INTO devices(name,vault,digest) VALUES(?,?,?)",
            params![request.name, request.vault, hash(&token)],
        )?;
        tx.commit()?;
        Ok(token)
    }

    pub(crate) fn authorized(&self, digest: [u8; 32]) -> Reply<String> {
        authorized(&self.0, digest)
    }

    pub(crate) fn push(&mut self, digest: [u8; 32], push: Push<'_>) -> Reply<(String, i64)> {
        if !valid_name(push.id)
            || push.base < 0
            || push.path.len() > 4096
            || !sanukite_transport::allowed(push.path)
            || !push.path.split('/').all(sanukite_transport::safe_component)
        {
            return Err(Failure::Invalid);
        }
        if push.data.is_some_and(|d| d.len() > MAX_FILE) {
            return Err(Failure::TooLarge);
        }
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let vault = authorized(&tx, digest)?;
        let old: Option<(i64,bool)> = tx.query_row(
            "SELECT seq,path=? AND base=? AND data IS ? FROM changes WHERE vault=? AND change_id=?",
            params![push.path,push.base,push.data,vault,push.id], |r| Ok((r.get(0)?,r.get(1)?))).optional()?;
        if let Some((seq, identical)) = old {
            return if identical {
                Ok((vault, seq))
            } else {
                Err(Failure::Invalid)
            };
        }
        let head: i64 = tx.query_row(
            "SELECT coalesce(max(seq),0) FROM changes WHERE vault=? AND path=?",
            params![vault, push.path],
            |r| r.get(0),
        )?;
        if head != push.base {
            return Err(Failure::Conflict(head));
        }
        let seq = last(&tx, &vault)? + 1;
        tx.execute(
            "INSERT INTO changes(vault,seq,change_id,path,base,data) VALUES(?,?,?,?,?,?)",
            params![vault, seq, push.id, push.path, push.base, push.data],
        )?;
        tx.commit()?;
        Ok((vault, seq))
    }

    fn change_page(
        &self,
        digest: [u8; 32],
        after: i64,
        current: bool,
        metadata: bool,
    ) -> Reply<rusqlite::Statement<'_>> {
        let (vault, latest) = self.head(digest)?;
        if after < 0 || after > latest {
            return Err(Failure::StaleCursor);
        }
        let fields = if metadata {
            "seq,path,length(data)"
        } else {
            "seq,change_id,path,data"
        };
        let latest = if current {
            "AND NOT EXISTS (SELECT 1 FROM changes n WHERE n.vault=c.vault AND n.path=c.path AND n.seq>c.seq)"
        } else {
            ""
        };
        let mut q = self.0.prepare(&format!(
            "SELECT {fields} FROM changes c WHERE vault=? AND seq>? {latest} ORDER BY seq LIMIT ?"
        ))?;
        q.raw_bind_parameter(1, vault)?;
        q.raw_bind_parameter(2, after)?;
        q.raw_bind_parameter(3, PAGE_SIZE)?;
        Ok(q)
    }

    pub(crate) fn heads(&self, digest: [u8; 32], after: i64) -> Reply<Vec<Head>> {
        let mut query = self.change_page(digest, after, true, true)?;
        let mut rows = query.raw_query();
        let mut heads = Vec::new();
        while let Some(row) = rows.next()? {
            heads.push(Head {
                seq: row.get(0)?,
                path: row.get(1)?,
                size: row.get(2)?,
            });
        }
        Ok(heads)
    }

    pub(crate) fn changes(
        &self,
        digest: [u8; 32],
        after: i64,
        current: bool,
    ) -> Reply<Vec<Change>> {
        let mut query = self.change_page(digest, after, current, false)?;
        let mut rows = query.raw_query();
        let mut page = Vec::new();
        let mut bytes = 0;
        while let Some(row) = rows.next()? {
            let blob = row
                .get_ref(3)?
                .as_blob_or_null()
                .map_err(|_| Failure::Internal)?;
            bytes += blob.map_or(0, <[u8]>::len);
            if !page.is_empty() && bytes > 1024 * 1024 {
                break;
            }
            page.push(Change {
                seq: row.get(0)?,
                id: row.get(1)?,
                path: row.get(2)?,
                data: blob.map(ToOwned::to_owned),
            });
            if bytes >= 1024 * 1024 {
                break;
            }
        }
        Ok(page)
    }

    pub(crate) fn head(&self, digest: [u8; 32]) -> Reply<(String, i64)> {
        let vault = self.authorized(digest)?;
        let seq = last(&self.0, &vault)?;
        Ok((vault, seq))
    }
}

fn authorized(db: &Connection, digest: [u8; 32]) -> Reply<String> {
    db.query_row("SELECT vault FROM devices WHERE digest=?", [digest], |r| {
        r.get(0)
    })
    .optional()?
    .ok_or(Failure::Unauthorized)
}

fn last(db: &Connection, vault: &str) -> Reply<i64> {
    Ok(db.query_row(
        "SELECT coalesce(max(seq),0) FROM changes WHERE vault=?",
        [vault],
        |r| r.get(0),
    )?)
}

/// Refuse to overwrite an existing directory. Capture all committed WAL pages.
pub fn backup(dir: &Path, destination: &Path) -> Result<()> {
    let _guard = lock_directory(dir)?;
    let db = Store::open(dir)?;
    private_directory(destination, false)?;
    db.0.backup("main", destination.join(BACKUP), None)?;
    Ok(())
}

/// Restore into a new directory. Rotate credentials, authority and Vault identities
/// so pre-restore devices cannot continue with stale cursors.
pub fn restore(source: &Path, dir: &Path) -> Result<()> {
    let snapshot = Connection::open_with_flags(
        source.join(BACKUP),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    check_db(&snapshot)?;
    ensure!(
        snapshot.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? == "ok",
        "invalid snapshot"
    );
    private_directory(dir, false)?;
    let _guard = lock_directory(dir)?;
    let temp = dir.join("restoring.sqlite3");
    snapshot.backup("main", &temp, None)?;
    let mut db = Connection::open(&temp)?;
    db.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA foreign_keys=ON;")?;
    let tx = db.transaction()?;
    tx.execute_batch("DELETE FROM devices; DELETE FROM invites;")?;
    let vaults = tx
        .prepare("SELECT id FROM vaults")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    for id in vaults {
        tx.execute(
            "UPDATE vaults SET id=? WHERE id=?",
            params![random_id()?, id],
        )?;
    }
    let (ca, key) = cert::authority()?;
    tx.execute(
        "UPDATE identity SET origin=NULL, public=0, root=?, private_key=?",
        params![ca, key],
    )?;
    tx.commit()?;
    drop(db);
    fs::rename(temp, dir.join(DB))?;
    Ok(())
}
