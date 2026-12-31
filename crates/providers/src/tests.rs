use super::*;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
type Log = Rc<RefCell<Vec<reqwest::blocking::Request>>>;

#[test]
fn public_presets_never_supply_secrets_or_a_destination() {
    let catalog = json!({"dropbox":{"client_id":"public-app"},"box":{"client_id":"box-client","broker":"https://example.org"}});
    assert!(desktop_preset(&catalog, "github").unwrap().is_null());
    let preset = desktop_preset(&catalog, "dropbox").unwrap();
    assert_eq!(preset["redirect_uri"], "http://127.0.0.1:47838/callback");
    assert_eq!(
        desktop_preset(&catalog, "box").unwrap()["broker"],
        "https://example.org"
    );
    for invalid in [
        json!({"client_id":"app","client_secret":"private"}),
        json!({"client_id":"app","root":"forced"}),
        json!({"client_id":"app","redirect_uri":"http://external.invalid/callback"}),
    ] {
        assert!(desktop_preset(&json!({"dropbox":invalid}), "dropbox").is_err());
    }
    assert!(desktop_preset(&json!({"box":{"client_id":"app"}}), "box").is_err());
}

fn fixture(provider: &str, root: &str, steps: Vec<(u16, Value)>) -> (Client, Log) {
    let mut settings = json!({"provider":provider,"root":root,"client_id":"test","redirect_uri":"https://callback.example/native"});
    if provider == "box" {
        settings["broker"] = json!("https://broker.example");
    }
    let mut client =
        Client::connect(&json!({"access":"fixture","settings":settings}).to_string()).unwrap();
    let q = RefCell::new(VecDeque::from(steps));
    let log = Log::default();
    let copy = log.clone();
    client.net.mock = Some(Box::new(move |request| {
        copy.borrow_mut().push(request);
        let (status, reply) = q.borrow_mut().pop_front().expect("unexpected API request");
        let mut headers = HeaderMap::new();
        if let Some(location) = reply["location"].as_str() {
            headers.insert("location", location.parse().unwrap());
        }
        Ok(Response {
            status,
            headers,
            bytes: serde_json::to_vec(&reply).unwrap(),
        })
    }));
    (client, log)
}
fn body(request: &reqwest::blocking::Request) -> Value {
    serde_json::from_slice(request.body().unwrap().as_bytes().unwrap()).unwrap()
}
#[test]
fn dropbox_cursor_and_rev_guard() {
    let root = json!({".tag":"folder","id":"id:root","path_display":"/Vault"});
    let file =
        json!({".tag":"file","id":"id:x","path_display":"/Vault/foo.md","rev":"123","size":317});
    let (client, log) = fixture(
        "dropbox",
        "Vault",
        vec![
            (200, root.clone()),
            (
                200,
                json!({"entries":[file],"cursor":"c1","has_more":false}),
            ),
            (200, root.clone()),
            (409, json!({})),
            (200, root),
            (
                200,
                json!({"entries":[{".tag":"deleted","path_display":"/Vault/foo.md"}],"cursor":"c2","has_more":false}),
            ),
        ],
    );
    let view = client.snapshot().unwrap();
    assert_eq!(view.entries[0].size, Some(317));
    assert!(matches!(
        client.write("foo.md", view.entries.first(), Some(b"edited")),
        Err(Error::Conflict)
    ));
    let next = client.changes(&view).unwrap();
    assert!(next.entries.is_empty());
    let calls = log.borrow();
    let arg: Value =
        serde_json::from_slice(calls[3].headers()["dropbox-api-arg"].as_bytes()).unwrap();
    assert_eq!(arg["mode"]["update"], "123");
    assert_eq!(arg["strict_conflict"], true);
    assert_eq!(body(&calls[5])["cursor"], "c1");
}
#[test]
fn github_public_rejected_and_private_commit_uses_branch_head() {
    let (public, _) = fixture("github", "org/vault", vec![(200, json!({"private":false}))]);
    assert!(matches!(public.snapshot(), Err(Error::Invalid)));
    let repo = json!({"private":true,"id":42,"default_branch":"main"});
    let (client, log) = fixture(
        "github",
        "org/vault",
        vec![
            (200, repo.clone()),
            (
                200,
                json!({"sha":"before","commit":{"tree":{"sha":"tree"}}}),
            ),
            (200, json!({"sha":"tree","tree":[],"truncated":false})),
            (200, repo),
            (200, json!({"errors":[{"message":"changed"}]})),
        ],
    );
    client.snapshot().unwrap();
    assert!(matches!(
        client.write("today.md", None, Some(b"hi")),
        Err(Error::Conflict)
    ));
    let request = body(&log.borrow()[4]);
    assert_eq!(request["variables"]["input"]["expectedHeadOid"], "before");
    assert_eq!(
        request["variables"]["input"]["fileChanges"]["additions"][0]["contents"],
        "aGk="
    );
}
#[test]
fn box_signed_download_does_not_send_access_token() {
    let meta = json!({"id":"21","etag":"5"});
    let (client, log) = fixture(
        "box",
        "12",
        vec![
            (200, json!({"type":"folder","id":"12"})),
            (
                200,
                json!({"entries":[{"type":"file","id":"21","name":"file.md","etag":"5"}]}),
            ),
            (200, meta.clone()),
            (302, json!({"location":"https://signed.example/content"})),
            (200, json!("data")),
            (200, meta),
            (412, json!({})),
        ],
    );
    let entry = &client.snapshot().unwrap().entries[0];
    assert_eq!(client.read(entry).unwrap(), b"\"data\"");
    assert!(matches!(
        client.write("file.md", Some(entry), None),
        Err(Error::Conflict)
    ));
    assert!(!log.borrow()[4].headers().contains_key("authorization"));
    assert_eq!(log.borrow()[6].headers()["if-match"], "5");
}
const GOOGLE_FOLDER: &str = "application/vnd.google-apps.folder";
#[test]
fn onedrive_send_if_match_and_stop_at_conflict() {
    let (client, log) = fixture(
        "onedrive",
        "Vault",
        vec![
            (
                200,
                json!({"id":"a","folder":{},"parentReference":{"driveId":"D"}}),
            ),
            (
                200,
                json!({"value":[{"id":"1","name":"file.md","file":{},"eTag":"version"}]}),
            ),
            (412, json!({})),
        ],
    );
    let entry = &client.snapshot().unwrap().entries[0];
    assert!(matches!(
        client.write("file.md", Some(entry), Some(b"edit")),
        Err(Error::Conflict)
    ));
    assert_eq!(log.borrow()[2].headers()["if-match"], "version");
}

/// One Markdown file in Google Drive, with its revisions and its trash.
struct Drive {
    version: u64,
    revisions: Vec<(String, Vec<u8>, bool)>,
    trashed: bool,
    conditional: bool,
    // Another device saves this text before the nth request.
    race: Option<(usize, &'static str)>,
    refuse: Option<(u16, &'static str)>,
    calls: Vec<String>,
}
impl Drive {
    fn save(&mut self, bytes: &[u8]) {
        self.version += 3;
        let id = format!("r{}", self.revisions.len());
        self.revisions.push((id, bytes.to_vec(), false));
    }
    fn answer(&mut self, request: &reqwest::blocking::Request) -> Response {
        if let Some((at, text)) = self.race
            && at == self.calls.len()
        {
            self.save(text.as_bytes());
        }
        let path = request.url().path().to_owned();
        let query = request.url().query().unwrap_or_default().to_owned();
        self.calls.push(format!("{} {path}", request.method()));
        let head = self.revisions.last().unwrap().0.clone();
        let etag = format!("\"e{}\"", self.version);
        let reply = |status, value: Value| Response {
            status,
            headers: HeaderMap::new(),
            bytes: serde_json::to_vec(&value).unwrap(),
        };
        let change = path.starts_with("/upload/") || path.ends_with("/trash");
        if change && let Some((status, reason)) = self.refuse {
            return reply(status, json!({"error":{"errors":[{"reason":reason}]}}));
        }
        if change && self.conditional && request.headers()["if-match"].to_str().unwrap() != etag {
            return reply(412, json!({}));
        }
        let state = json!({"id":"f1","version":self.version.to_string(),"headRevisionId":head,
            "etag":etag,"mimeType":"text/markdown","trashed":self.trashed});
        match (request.method().as_str(), path.as_str()) {
            ("GET", "/drive/v3/files/folder123") => reply(
                200,
                json!({"id":"folder123","mimeType":GOOGLE_FOLDER,"trashed":false}),
            ),
            ("GET", "/drive/v3/files") => {
                let mut file = state;
                file["name"] = json!("a.md");
                let files = if self.trashed { vec![] } else { vec![file] };
                reply(200, json!({"files":files}))
            }
            ("GET", "/drive/v3/files/f1" | "/drive/v2/files/f1") => reply(200, state),
            ("PUT", "/upload/drive/v2/files/f1") if query.contains("uploadType=resumable") => {
                let mut session = reply(200, json!({}));
                let address = "https://www.googleapis.com/upload/drive/v2/files/f1?upload_id=1";
                session.headers.insert("location", address.parse().unwrap());
                session
            }
            ("PUT", "/upload/drive/v2/files/f1") => {
                assert_eq!(request.headers()["content-type"], "text/markdown");
                let bytes = request.body().unwrap().as_bytes().unwrap().to_vec();
                self.save(&bytes);
                let head = &self.revisions.last().unwrap().0;
                reply(
                    200,
                    json!({"version":self.version.to_string(),"headRevisionId":head}),
                )
            }
            ("POST", "/drive/v2/files/f1/trash") => {
                self.trashed = true;
                self.version += 1;
                reply(200, json!({"id":"f1"}))
            }
            ("PATCH", "/drive/v3/files/f1") => {
                self.trashed = body(request)["trashed"] == true;
                self.version += 1;
                reply(200, json!({"id":"f1"}))
            }
            ("GET", "/drive/v3/files/f1/revisions") => {
                // Two pages.
                let ids: Vec<_> = self.revisions.iter().map(|r| json!({"id":r.0})).collect();
                let (first, second) = ids.split_at(1);
                if query.contains("pageToken") {
                    reply(200, json!({"revisions":second}))
                } else {
                    reply(200, json!({"revisions":first,"nextPageToken":"2"}))
                }
            }
            (method, path) => {
                let id = path.strip_prefix("/drive/v3/files/f1/revisions/").unwrap();
                let found = self.revisions.iter_mut().find(|r| r.0 == id).unwrap();
                if method == "PATCH" {
                    found.2 = true;
                    return reply(200, json!({"id":id}));
                }
                assert!(found.2, "only a kept revision can be downloaded");
                Response {
                    status: 200,
                    headers: HeaderMap::new(),
                    bytes: found.1.clone(),
                }
            }
        }
    }
}
fn drive(change: impl FnOnce(&mut Drive)) -> (Client, Entry, Rc<RefCell<Drive>>) {
    let mut state = Drive {
        version: 7,
        revisions: vec![("r0".into(), b"first".to_vec(), false)],
        trashed: false,
        conditional: true,
        race: None,
        refuse: None,
        calls: vec![],
    };
    change(&mut state);
    let state = Rc::new(RefCell::new(state));
    let (mut client, _) = fixture("google", "folder123", vec![]);
    let shared = state.clone();
    client.net.mock = Some(Box::new(move |request| {
        Ok(shared.borrow_mut().answer(&request))
    }));
    let entry = client.snapshot().unwrap().entries[0].clone();
    (client, entry, state)
}

#[test]
fn google_updates_and_trashes_a_file_that_nobody_else_changed() {
    let (client, entry, state) = drive(|_| ());
    let saved = client
        .write("a.md", Some(&entry), Some(b"second"))
        .unwrap()
        .unwrap();
    assert_eq!(state.borrow().revisions[1].1, b"second");
    assert!(client.take_displaced().is_empty());
    // The next listing shows the same version, so the file is not read again.
    assert_eq!(client.snapshot().unwrap().entries[0].version, saved.version);
    let entry = client.snapshot().unwrap().entries[0].clone();
    assert!(client.write("a.md", Some(&entry), None).unwrap().is_none());
    assert!(state.borrow().trashed);
    assert!(client.snapshot().unwrap().entries.is_empty());
    // A large attachment goes through an upload session.
    let (client, entry, state) = drive(|_| ());
    let large = vec![b'x'; 6 * 1024 * 1024];
    client.write("a.md", Some(&entry), Some(&large)).unwrap();
    assert_eq!(state.borrow().revisions[1].1.len(), large.len());
}

#[test]
fn google_never_replaces_a_newer_version_silently() {
    // The listing takes two requests. Another device saves before each of the later ones.
    for at in 2..12 {
        for conditional in [true, false] {
            let (client, entry, state) = drive(|d| {
                d.race = Some((at, "theirs"));
                d.conditional = conditional;
            });
            let result = client.write("a.md", Some(&entry), Some(b"mine"));
            let displaced = client.take_displaced();
            let drive = state.borrow();
            let latest = drive.revisions.last().unwrap().1.clone();
            let raced = drive.revisions.iter().any(|r| r.1 == b"theirs");
            match result {
                Err(error) => {
                    assert!(matches!(error, Error::Conflict), "{at} {conditional}");
                    assert_eq!(latest, b"theirs");
                }
                Ok(saved) if latest == b"theirs" => {
                    // Saved after ours: the next sync has to read the file.
                    let version = saved.unwrap().version;
                    assert!(version != drive.version.to_string() || at >= drive.calls.len());
                }
                Ok(_) if raced => assert_eq!(displaced, [b"theirs"], "{at} {conditional}"),
                Ok(_) => assert_eq!(latest, b"mine"),
            }
            assert!(!conditional || displaced.is_empty(), "{at}");
        }
    }
}

#[test]
fn google_brings_back_a_file_that_was_saved_while_it_went_to_the_trash() {
    for at in 2..8 {
        for conditional in [true, false] {
            let (client, entry, state) = drive(|d| {
                d.race = Some((at, "theirs"));
                d.conditional = conditional;
            });
            let result = client.write("a.md", Some(&entry), None);
            let drive = state.borrow();
            let raced = drive.revisions.len() > 1;
            match result {
                Ok(_) => assert!(!raced && drive.trashed, "{at} {conditional}"),
                Err(error) => {
                    assert!(matches!(error, Error::Conflict));
                    assert!(raced && !drive.trashed, "{at} {conditional}");
                }
            }
        }
    }
}

#[test]
fn google_tells_a_missing_permission_from_a_busy_or_full_drive() {
    for (status, reason) in [
        (403, "insufficientFilePermissions"),
        (403, "userRateLimitExceeded"),
        (403, "storageQuotaExceeded"),
        (404, "notFound"),
    ] {
        let (client, entry, _) = drive(|d| d.refuse = Some((status, reason)));
        let error = client
            .write("a.md", Some(&entry), Some(b"mine"))
            .unwrap_err();
        match reason {
            "insufficientFilePermissions" => assert!(matches!(error, Error::Manual)),
            "userRateLimitExceeded" => assert!(matches!(error, Error::Retry(60))),
            "storageQuotaExceeded" => assert!(matches!(error, Error::Http(403))),
            _ => assert!(matches!(error, Error::Conflict)),
        }
    }
}
