//! Erasing a deleted note leaves none of its text in the files of the app.
use sanukite::execute;
use sanukite_server::{Exposure, Server, Store};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::{TempDir, tempdir};

struct Device {
    _tmp: TempDir,
    root: PathBuf,
    state: PathBuf,
    credentials: Value,
}
impl Device {
    fn new() -> Self {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("vault");
        fs::create_dir(&root).unwrap();
        Self {
            root,
            state: tmp.path().join("private"),
            credentials: Value::Null,
            _tmp: tmp,
        }
    }
    fn attempt(&self, mut r: Value) -> Result<Value, String> {
        r["root"] = json!(self.root);
        r["stateDir"] = json!(self.state);
        r["language"] = json!("en");
        execute(&r).map_err(|e| format!("{e:#}"))
    }
    fn call(&self, r: Value) -> Value {
        self.attempt(r).unwrap()
    }
    fn version(&self, path: &str) -> Value {
        self.call(json!({"op":"read","path":path}))["version"].clone()
    }
    fn save(&self, path: &str, text: &str) {
        let version = if self.root.join(path).exists() {
            self.version(path)
        } else {
            json!("")
        };
        self.call(json!({"op":"save","path":path,"version":version,"text":text}));
    }
    fn delete(&self, path: &str) {
        self.call(json!({"op":"delete","path":path,"version":self.version(path)}));
    }
    fn sync(&self) -> Value {
        self.call(json!({"op":"sync","credentials":self.credentials}))
    }
    fn missing(&self) -> Value {
        self.call(json!({"op":"missingNotes"}))
    }
    fn erase(&self, path: &str) -> Result<Value, String> {
        let shown = self.attempt(json!({"op":"missingNote","path":path}))?;
        self.attempt(json!({"op":"eraseMissing","path":path,"version":shown["version"]}))
    }
    /// The files of the app that hold any of these words.
    fn holding(&self, words: &str) -> Vec<PathBuf> {
        let mut found = vec![];
        search(&self.state, words.as_bytes(), &mut found);
        found
    }
}
fn search(folder: &Path, words: &[u8], found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            search(&path, words, found);
        } else if fs::read(&path)
            .unwrap()
            .windows(words.len())
            .any(|part| part == words)
        {
            found.push(path);
        }
    }
}

#[test]
fn no_file_of_the_app_holds_an_erased_note() {
    let d = Device::new();
    let filler = "ordinary line\n".repeat(400);
    d.save("keep.md", "# Keep\n\nunrelated words");
    d.save("keep.md", "# Keep\n\nother words now");
    d.save("diary/secret.md", &format!("SECRETONE\n{filler}"));
    d.save(
        "diary/secret.md",
        &format!("SECRETTWO #SECRETTAG [[SECRETLINK]]\n{filler}"),
    );
    d.call(json!({"op":"index"}));
    d.save("diary/secret.md", "・SECRETSIX\n");
    d.call(
        json!({"op":"draft","path":"diary/secret.md","version":"other","text":"SECRETTEN draft"}),
    );
    d.call(
        json!({"op":"command","command":"markdownList","path":"diary/secret.md",
        "version":d.version("diary/secret.md"),"start":0,"end":"・SECRETSIX\n".len()}),
    );
    assert_eq!(
        d.call(json!({"op":"proposals"}))[0]["path"],
        "diary/secret.md"
    );
    d.call(json!({"op":"discard","id":d.call(json!({"op":"drafts"}))[0]["id"]}));
    d.delete("diary/secret.md");
    d.call(json!({"op":"draft","path":"diary/secret.md","version":"","text":"SECRETTEN draft"}));
    d.call(json!({"op":"index"}));
    assert!(!d.holding("SECRET").is_empty());
    assert_eq!(d.missing(), json!(["diary/secret.md"]));

    let warning = d.call(json!({"op":"eraseWarning","path":"diary/secret.md"}));
    let warning = warning["warning"].as_str().unwrap();
    assert!(warning.contains("versions (3), drafts (1)"), "{warning}");
    assert!(warning.contains("cannot be undone") && !warning.contains("sync destination"));

    // Only the version that the person looked at may go.
    assert!(
        d.attempt(json!({"op":"eraseMissing","path":"diary/secret.md","version":"x"}))
            .is_err()
    );
    assert_eq!(d.missing(), json!(["diary/secret.md"]));
    assert_eq!(
        d.erase("diary/secret.md").unwrap(),
        json!({"complete":true,"note":null})
    );
    assert_eq!(d.holding("SECRET"), Vec::<PathBuf>::new());
    assert_eq!(d.missing(), json!([]));
    assert_eq!(d.call(json!({"op":"drafts"})), json!([]));
    assert_eq!(d.call(json!({"op":"proposals"})), json!([]));
    assert_eq!(
        d.call(json!({"op":"history","path":"diary/secret.md"})),
        json!([])
    );

    // Everything else is still there.
    assert_eq!(
        d.call(json!({"op":"history","path":"keep.md"}))[0]["text"],
        "# Keep\n\nunrelated words"
    );
    assert_eq!(
        d.call(json!({"op":"search","query":"other words"}))[0]["path"],
        "keep.md"
    );
    // The name is free for a new note.
    d.save("diary/secret.md", "new");
    assert!(
        d.attempt(json!({"op":"eraseWarning","path":"diary/secret.md"}))
            .is_err()
    );
    assert!(
        d.attempt(json!({"op":"eraseWarning","path":"../secret.md"}))
            .is_err()
    );
}

#[test]
fn a_file_in_use_is_reported_and_cleaned_the_next_time() {
    let d = Device::new();
    d.save("a.md", "SECRETONE");
    d.save("b.md", "plain");
    d.delete("a.md");
    d.delete("b.md");
    let file = d.holding("SECRET").remove(0);
    let other = rusqlite::Connection::open(file.with_file_name("state.sqlite")).unwrap();
    other
        .execute_batch("BEGIN; SELECT count(*) FROM history;")
        .unwrap();
    let mut reading = other.prepare("SELECT body FROM history").unwrap();
    let mut rows = reading.query([]).unwrap();
    rows.next().unwrap();
    let result = d.erase("a.md").unwrap();
    assert_eq!(result["complete"], false);
    assert!(
        result["note"]
            .as_str()
            .unwrap()
            .contains("Traces may remain")
    );
    assert_eq!(d.missing(), json!(["b.md"]));
    drop(rows);
    drop(reading);
    drop(other);
    assert_eq!(d.erase("b.md").unwrap()["complete"], true);
    assert_eq!(d.holding("SECRET"), Vec::<PathBuf>::new());
}

#[test]
fn a_linked_note_is_erased_only_after_its_deletion_was_sent() {
    let dir = tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let data = dir.path().join("server");
    let address = "127.0.0.1:0".parse().unwrap();
    let host = runtime
        .block_on(Server::bind(&data, address, Exposure::Lan))
        .unwrap();
    let mut invite = host.first_invite.as_ref().unwrap().encode();
    runtime.spawn(host.serve());
    let [a, b] = std::array::from_fn(|n| {
        let mut device = Device::new();
        let pair = device.call(json!({"op":"pair","invite":invite,"device":format!("device-{n}")}));
        device.credentials = pair["credentials"].clone();
        invite = Store::open(&data).unwrap().issue("main").unwrap().encode();
        device
    });
    a.save("plan.md", "SECRETONE");
    a.save("other.md", "stays");
    a.sync();
    b.sync();
    assert!(!b.holding("SECRET").is_empty());

    // Gone from the folder, but nobody decided to delete it at the destination.
    let text = fs::read(a.root.join("plan.md")).unwrap();
    fs::remove_file(a.root.join("plan.md")).unwrap();
    a.sync();
    assert!(
        a.erase("plan.md")
            .unwrap_err()
            .contains("Sync its deletion first")
    );
    fs::write(a.root.join("plan.md"), text).unwrap();
    a.sync();

    a.delete("plan.md");
    assert!(
        a.erase("plan.md")
            .unwrap_err()
            .contains("Sync its deletion first")
    );
    a.sync();
    // The server answers once more with what this device itself has sent.
    a.sync();
    let warning = a.call(json!({"op":"eraseWarning","path":"plan.md"}));
    assert!(
        warning["warning"]
            .as_str()
            .unwrap()
            .contains("sync destination")
    );
    assert_eq!(a.erase("plan.md").unwrap()["complete"], true);
    assert_eq!(a.holding("SECRET"), Vec::<PathBuf>::new());

    // The other device deletes the file, keeps its own history and erases it by itself.
    b.sync();
    b.sync();
    assert!(!b.root.join("plan.md").exists());
    assert_eq!(b.missing(), json!(["plan.md"]));
    assert_eq!(b.erase("plan.md").unwrap()["complete"], true);
    assert_eq!(b.holding("SECRET"), Vec::<PathBuf>::new());
    for device in [&a, &b] {
        let result = device.sync();
        assert_eq!(
            (&result["sent"], &result["received"], &result["conflicts"]),
            (&json!(0), &json!(0), &json!(0))
        );
        assert_eq!(device.call(json!({"op":"list"})), json!(["other.md"]));
    }
    // A new note with the same name still travels.
    a.save("plan.md", "new plan");
    a.sync();
    b.sync();
    assert_eq!(
        fs::read_to_string(b.root.join("plan.md")).unwrap(),
        "new plan"
    );
}
