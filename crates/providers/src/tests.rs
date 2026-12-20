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
#[test]
fn google_rejects_overwriting_existing_copy() {
    let (client, log) = fixture(
        "google",
        "folder123",
        vec![
            (
                200,
                json!({"id":"folder123","mimeType":GOOGLE_FOLDER,"trashed":false}),
            ),
            (
                200,
                json!({"files":[{"name":"file.md","id":"1","version":"1","mimeType":"text/plain"}]}),
            ),
        ],
    );
    let entry = &client.snapshot().unwrap().entries[0];
    assert!(matches!(
        client.write("file.md", Some(entry), Some(b"new")),
        Err(Error::Manual)
    ));
    assert_eq!(log.borrow().len(), 2);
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
