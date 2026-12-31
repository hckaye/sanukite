//! One file that cannot be listed, sent or received must not stop the others.
use sanukite::execute;
use sanukite_server::{Exposure, Server, Store};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use tempfile::{TempDir, tempdir};
use tokio::runtime::{Builder, Runtime};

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
    fn save(&self, path: &str, text: &str) -> Value {
        self.call(json!({"op":"save","path":path,"text":text,"version":""}))
    }
    fn sync(&self) -> Value {
        self.try_sync().unwrap()
    }
    fn try_sync(&self) -> Result<Value, String> {
        self.attempt(json!({"op":"sync","credentials":self.credentials}))
    }
    fn write(&self, path: &str, body: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }
    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
    fn has(&self, path: &str) -> bool {
        self.list().contains(&path.to_owned())
    }
    fn list(&self) -> Vec<String> {
        serde_json::from_value(self.call(json!({"op":"list","includeAttachments":true}))).unwrap()
    }
    /// The files that sync leaves out, with the reason.
    fn held(&self) -> Vec<(String, String)> {
        let details = self.call(json!({"op":"syncDetails"}));
        details["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["operation"] == "held")
            .map(|item| {
                let text = |key: &str| item[key].as_str().unwrap().to_owned();
                (text("path"), text("reason"))
            })
            .collect()
    }
}
fn held(path: &str, reason: &str) -> Vec<(String, String)> {
    vec![(path.into(), reason.into())]
}

struct Net {
    _runtime: Runtime,
    _data: TempDir,
}
fn connect<const N: usize>() -> (Net, [Device; N]) {
    let dir = tempdir().unwrap();
    let data = dir.path().join("server");
    let runtime = Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let host = runtime
        .block_on(Server::bind(
            &data,
            "127.0.0.1:0".parse().unwrap(),
            Exposure::Lan,
        ))
        .unwrap();
    let mut invite = host.first_invite.as_ref().unwrap().encode();
    runtime.spawn(host.serve());
    let devices = std::array::from_fn(|n| {
        let mut device = Device::new();
        let pair = device.call(json!({"op":"pair","invite":invite,"device":format!("device-{n}")}));
        device.credentials = pair["credentials"].clone();
        invite = Store::open(&data).unwrap().issue("main").unwrap().encode();
        device
    });
    let net = Net {
        _runtime: runtime,
        _data: dir,
    };
    (net, devices)
}
/// Whether two names that differ only in case are two files here.
fn exact_names(device: &Device) -> bool {
    let probe = device.state.with_file_name("PROBE");
    fs::write(&probe, "").unwrap();
    !probe.with_file_name("probe").exists()
}

#[test]
fn a_file_removed_by_another_program_waits_while_the_others_sync() {
    let (_net, [a, b]) = connect();
    for path in ["keep.md", "old.md", "photo.png"] {
        a.write(path, path);
    }
    a.sync();
    b.sync();
    fs::remove_file(a.root.join("old.md")).unwrap();
    fs::remove_file(a.root.join("photo.png")).unwrap();
    a.save("new.md", "typed after");
    b.save("from-b.md", "b");
    b.sync();
    let result = a.sync();
    assert_eq!(result["held"], 2);
    assert_eq!(result["missing"], 2);
    assert_eq!(result["pendingDeletes"], 0);
    assert_eq!(a.text("from-b.md"), "b");
    b.sync();
    assert_eq!(b.text("new.md"), "typed after");
    // Nobody confirmed a deletion, so the other device keeps both files.
    assert_eq!(b.text("old.md"), "old.md");
    assert_eq!(b.text("photo.png"), "photo.png");

    // The confirmation covers the number that the person saw, and only files still gone.
    assert!(a.attempt(json!({"op":"deleteMissing","count":1})).is_err());
    assert_eq!(a.held().len(), 2);
    a.write("old.md", "old.md");
    a.call(json!({"op":"deleteMissing","count":2}));
    let result = a.sync();
    assert_eq!(result["held"], 0);
    b.sync();
    assert!(!b.has("photo.png"));
    assert_eq!(b.text("old.md"), "old.md");
    // The last content stays in the history of the device that confirmed it.
    let history = a.call(json!({"op":"history","path":"photo.png"}));
    assert_eq!(history[0]["text"], "photo.png");
}

#[test]
fn a_folder_that_lost_most_of_its_files_transfers_nothing() {
    let (_net, [a, b]) = connect();
    for n in 0..24 {
        a.write(&format!("{n:02}.md"), "text");
    }
    a.sync();
    b.sync();
    for n in 0..13 {
        fs::remove_file(a.root.join(format!("{n:02}.md"))).unwrap();
    }
    a.save("new.md", "x");
    b.save("from-b.md", "x");
    b.sync();
    let error = a.try_sync().unwrap_err();
    assert!(error.contains("13"), "{error}");
    assert!(!a.has("from-b.md"));
    b.sync();
    assert!(!b.has("new.md"));
    // They are listed, so that the person can bring them back or confirm.
    assert_eq!(a.held().len(), 13);
    a.call(json!({"op":"deleteMissing","count":13}));
    a.sync();
    b.sync();
    assert_eq!(b.list().len(), 13);

    // An unmounted disk leaves an empty folder. Even one synced file is then enough to stop.
    let (_net, [c]) = connect();
    c.save("only.md", "x");
    c.sync();
    fs::remove_file(c.root.join("only.md")).unwrap();
    assert!(c.try_sync().is_err());
    c.write("only.md", "x");
    c.sync();
}

#[test]
fn a_case_change_by_another_program_reaches_the_other_devices() {
    let (_net, [a, b]) = connect();
    a.save("note.md", "x");
    a.save("folder/deep.md", "y");
    a.call(json!({"op":"setBookmark","path":"note.md","enabled":true}));
    a.sync();
    b.sync();
    fs::rename(a.root.join("note.md"), a.root.join("Note.md")).unwrap();
    fs::rename(a.root.join("folder"), a.root.join("Folder")).unwrap();
    let result = a.sync();
    assert_eq!(result["held"], 0);
    assert_eq!(a.sync()["pending"], 0);
    assert_eq!(b.sync()["conflicts"], 0);
    assert_eq!(b.list(), ["Folder/deep.md", "Note.md"]);
    assert_eq!(b.text("Note.md"), "x");
    assert_eq!(a.call(json!({"op":"bookmarks"})), json!(["Note.md"]));
    assert_eq!(b.sync()["sent"], 0);
}

#[test]
fn names_that_differ_only_in_case_are_settled_without_losing_either() {
    let (_net, [a, b]) = connect();
    if !exact_names(&a) {
        return;
    }
    a.save("Meeting.md", "from A");
    b.save("meeting.md", "from B");
    b.save("other.md", "unrelated");
    a.sync();
    let result = b.sync();
    assert_eq!(result["conflicts"], 1);
    assert_eq!(result["held"], 1);
    assert_eq!(b.held(), held("meeting.md", "duplicate"));
    b.sync();
    a.sync();
    assert_eq!(a.list(), ["Meeting.md", "other.md"]);
    let conflict = b.call(json!({"op":"conflicts"}))[0].clone();
    assert_eq!(conflict["path"], "Meeting.md");
    assert_eq!(conflict["remote"], "from A");
    assert_eq!(conflict["choices"], json!(["both"]));
    b.call(json!({"op":"resolveConflict","id":conflict["id"],"choice":"both"}));
    assert_eq!(b.sync()["held"], 0);
    a.sync();
    assert_eq!(a.list(), b.list());
    assert_eq!(a.list().len(), 3);
    assert_eq!(b.text("Meeting.md"), "from A");
    let copy = a.list().into_iter().find(|p| p.contains("(local")).unwrap();
    assert_eq!(a.text(&copy), "from B");

    // Another name for the local file is enough. The received one then takes its place.
    a.save("Plan.md", "A plan");
    b.save("plan.md", "B plan");
    a.sync();
    b.sync();
    fs::rename(b.root.join("plan.md"), b.root.join("plan-b.md")).unwrap();
    assert_eq!(b.sync()["conflicts"], 0);
    assert_eq!(b.text("Plan.md"), "A plan");
    a.sync();
    assert_eq!(a.text("plan-b.md"), "B plan");
}

#[test]
fn files_that_never_sync_are_counted_with_a_reason() {
    let (_net, [a, b]) = connect();
    let outside = |d: &Device| d.call(json!({"op":"syncDetails"}))["outside"].clone();
    assert_eq!(outside(&a)["total"], 0);
    for path in [
        "board.canvas",
        "plan/other.CANVAS",
        "plan/table.csv",
        "app/index.html",
        "Makefile",
    ] {
        a.write(path, "x");
    }
    // Neither hidden files nor what a system adds by itself concern the person.
    for path in [
        ".obsidian/app.json",
        "plan/.DS_Store",
        "plan/desktop.ini",
        "plan/~$table.csv",
    ] {
        a.write(path, "x");
    }
    a.write("note.md", "note");
    a.write("photo.png", "photo");
    a.sync();
    b.sync();
    assert_eq!(b.list(), ["note.md", "photo.png"]);
    let left = outside(&a);
    assert_eq!(left["total"], 5);
    assert_eq!(left["title"], "Files that do not sync (5)");
    assert_eq!(
        left["summary"],
        ".canvas 2 · .csv 1 · .html 1 · no file type 1"
    );
    let paths: Vec<_> = left["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["path"].clone())
        .collect();
    assert_eq!(
        paths,
        [
            "Makefile",
            "app/index.html",
            "board.canvas",
            "plan/other.CANVAS",
            "plan/table.csv"
        ]
    );
    assert_eq!(left["items"][0]["note"], "This type of file does not sync");
    // They do not make the sync look unfinished.
    assert_eq!(a.call(json!({"op":"status"}))["held"], 0);
    assert_eq!(outside(&b)["total"], 0);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(a.root.join("note.md"), a.root.join("link.md")).unwrap();
        let left = outside(&a);
        assert_eq!(left["total"], 6);
        assert_eq!(
            left["items"][3]["note"],
            "Links to other places do not sync"
        );
    }
}

#[test]
fn a_file_over_the_size_limit_stays_on_this_device() {
    let (_net, [a, b]) = connect();
    a.save("a.md", "x");
    let clip = fs::File::create(a.root.join("clip.mp4")).unwrap();
    clip.set_len(50 * 1024 * 1024 + 1).unwrap();
    let result = a.sync();
    assert_eq!(result["held"], 1);
    assert_eq!(result["pending"], 0);
    assert_eq!(a.held(), held("clip.mp4", "size"));
    b.save("clip.mp4.md", "about the clip");
    b.sync();
    assert_eq!(b.text("a.md"), "x");
    // A smaller file of the same name elsewhere cannot replace the one that is not sent.
    b.write("clip.mp4", "small");
    b.sync();
    assert_eq!(a.sync()["conflicts"], 1);
    assert_eq!(a.text("clip.mp4.md"), "about the clip");
    assert_eq!(clip.metadata().unwrap().len(), 50 * 1024 * 1024 + 1);
    drop(clip);
    fs::rename(a.root.join("clip.mp4"), a.root.join("long.mp4")).unwrap();
    assert_eq!(a.sync()["conflicts"], 0);
    assert_eq!(a.text("clip.mp4"), "small");
    assert_eq!(a.held(), held("long.mp4", "size"));
}

#[test]
fn conflicts_show_what_differs_and_can_all_keep_both_versions() {
    let (_net, [a, b]) = connect();
    let body = |own: &str| format!("# Plan\n\none\ntwo\nthree\n{own}\nfour\nfive\nsix\nseven\n");
    for path in ["plan.md", "draft.md"] {
        a.save(path, &body("from A"));
        b.save(path, &body("from B"));
    }
    a.write("photo.png", "A's photo");
    b.write("photo.png", "B's photo");
    a.save("gone.md", "will change");
    a.sync();
    b.sync();
    let conflicts = b.call(json!({"op":"conflicts"}));
    let find = |path: &str| {
        let rows = conflicts.as_array().unwrap();
        rows.iter().find(|c| c["path"] == path).unwrap().clone()
    };
    assert_eq!(conflicts.as_array().unwrap().len(), 3);
    assert!(find("photo.png")["compare"].is_null());
    let compare = &find("plan.md")["compare"];
    assert_eq!(
        compare["summary"],
        "Lines only on this device: 1 · Lines only at the sync destination: 1"
    );
    let rows = compare["rows"].as_array().unwrap();
    assert_eq!(rows[0], json!({"kind":"gap","text":"Same lines: 2"}));
    assert_eq!(rows[4], json!({"kind":"local","text":"from B"}));
    assert_eq!(rows[5], json!({"kind":"remote","text":"from A"}));

    // Text that is not saved yet still needs a look.
    let version = b.call(json!({"op":"read","path":"draft.md"}))["version"].clone();
    b.call(json!({"op":"draft","path":"draft.md","version":version,"text":"typing"}));
    let result = b.call(json!({"op":"keepAllConflicts"}));
    assert_eq!((&result["kept"], &result["left"]), (&json!(2), &json!(1)));
    assert!(result["note"].as_str().unwrap().ends_with("one by one."));
    assert_eq!(b.call(json!({"op":"conflicts"}))[0]["path"], "draft.md");
    assert_eq!(b.text("plan.md"), body("from A"));
    assert_eq!(b.text("photo.png"), "A's photo");
    b.sync();
    a.sync();
    let copies: Vec<_> = a
        .list()
        .into_iter()
        .filter(|p| p.contains("(local"))
        .collect();
    assert_eq!(copies.len(), 2);
    assert_eq!(a.text(&copies[0]), "B's photo");
    assert_eq!(a.text(&copies[1]), body("from B"));
}

#[test]
fn text_in_another_encoding_arrives_with_its_bytes() {
    let (_net, [a, b]) = connect();
    let body = b"\x93\xfa\x96\x7b\x8c\xea";
    a.write("sjis.md", body);
    a.write("zebra.md", "after it");
    a.sync();
    b.sync();
    assert_eq!(fs::read(b.root.join("sjis.md")).unwrap(), body);
    assert_eq!(b.text("zebra.md"), "after it");
    assert_eq!(b.sync()["sent"], 0);
}

#[cfg(unix)]
#[test]
fn names_from_other_programs_open_here_and_stay_out_of_sync() {
    let (_net, [a, b]) = connect();
    let names = ["10:30 meeting.md", "What is this?.md", "aux.md", "x ./y.md"];
    a.write("fine.md", "[[What is this?]]");
    for name in names {
        a.write(name, "needle");
    }
    assert_eq!(a.list().len(), 5);
    assert_eq!(a.call(json!({"op":"index"}))["count"], 5);
    let found = a.call(json!({"op":"search","query":"needle"}));
    assert_eq!(found.as_array().unwrap().len(), 4);
    let links = a.call(json!({"op":"backlinks","path":"What is this?.md"}));
    assert_eq!(links, json!(["fine.md"]));
    assert_eq!(a.call(json!({"op":"folders"})), json!(["x ."]));

    let result = a.sync();
    assert_eq!((&result["held"], &result["sent"]), (&json!(4), &json!(1)));
    let note = a.call(json!({"op":"read","path":"What is this?.md"}));
    let edited = a.call(
        json!({"op":"save","path":"What is this?.md","text":"answer",
        "version":note["version"]}),
    );
    assert_eq!(a.text("What is this?.md"), "answer");
    assert_eq!(a.call(json!({"op":"status"}))["pending"], 0);
    assert_eq!(a.call(json!({"op":"drafts"})), json!([]));
    // A name that the other systems accept is all it takes to sync the note.
    a.call(
        json!({"op":"rename","path":"What is this?.md","to":"What is this.md",
        "version":edited["version"]}),
    );
    assert_eq!(a.sync()["held"], 3);
    b.sync();
    assert_eq!(b.list(), ["What is this.md", "fine.md"]);
    assert!(
        a.attempt(json!({"op":"save","path":"new?.md","text":"x","version":""}))
            .is_err()
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_folder_hides_only_its_own_files() {
    use std::os::unix::fs::PermissionsExt;
    let (_net, [a, b]) = connect();
    a.save("open.md", "x");
    a.save("shut/in.md", "y");
    a.sync();
    b.sync();
    let shut = a.root.join("shut");
    let mode = |mode| fs::set_permissions(&shut, fs::Permissions::from_mode(mode)).unwrap();
    mode(0);
    if fs::read_dir(&shut).is_ok() {
        // Root reads it all the same.
        return mode(0o755);
    }
    a.save("more.md", "z");
    let listed = a.attempt(json!({"op":"list"}));
    let index = a.attempt(json!({"op":"index"}));
    let synced = a.try_sync();
    let waiting = a.held();
    mode(0o755);
    assert_eq!(listed.unwrap(), json!(["more.md", "open.md"]));
    index.unwrap();
    synced.unwrap();
    assert_eq!(
        waiting,
        [held("shut/in.md", "missing"), held("shut", "unreadable")].concat()
    );
    b.sync();
    assert_eq!(b.list(), ["more.md", "open.md", "shut/in.md"]);
    assert_eq!(a.sync()["held"], 0);
}

#[test]
fn a_moved_folder_reaches_the_other_device_with_an_unsent_edit() {
    let (_net, [a, b]) = connect();
    let note = a.save("work/note.md", "one");
    a.write("work/photo.png", "photo");
    a.sync();
    b.sync();
    assert_eq!(b.text("work/note.md"), "one");
    // An edit that was not sent yet, a move, and a second move before the next sync.
    a.call(json!({"op":"save","path":"work/note.md","version":note["version"],"text":"one\ntwo"}));
    a.call(json!({"op":"moveFolder","path":"work","to":"archive"}));
    a.call(json!({"op":"moveFolder","path":"archive","to":"done"}));
    a.sync();
    b.sync();
    assert_eq!(b.list(), ["done/note.md", "done/photo.png"]);
    assert_eq!(b.text("done/note.md"), "one\ntwo");
    assert_eq!(a.call(json!({"op":"status"}))["conflicts"], 0);
    assert_eq!(b.call(json!({"op":"status"}))["conflicts"], 0);
}
