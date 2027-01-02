//! Folders and large files that go in one step and come back in one step, and moves that take the
//! links with them and back.
use sanukite::execute;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use tempfile::{TempDir, tempdir};

const LARGE: u64 = 50 * 1024 * 1024 + 1;

struct Device {
    _tmp: TempDir,
    root: PathBuf,
    state: PathBuf,
}
impl Device {
    fn new() -> Self {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("vault");
        fs::create_dir(&root).unwrap();
        Self {
            root,
            state: tmp.path().join("private"),
            _tmp: tmp,
        }
    }
    fn ask(&self, mut r: Value) -> anyhow::Result<Value> {
        r["root"] = json!(self.root);
        r["stateDir"] = json!(self.state);
        execute(&r)
    }
    fn call(&self, r: Value) -> Value {
        self.ask(r).unwrap()
    }
    fn put(&self, path: &str, text: &str) {
        let place = self.root.join(path);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::write(place, text).unwrap();
    }
    fn large(&self, path: &str) {
        let place = self.root.join(path);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        fs::File::create(place).unwrap().set_len(LARGE).unwrap();
    }
    fn text(&self, path: &str) -> String {
        fs::read_to_string(self.root.join(path)).unwrap()
    }
    fn version(&self, path: &str) -> Value {
        if path.ends_with(".md") {
            self.call(json!({"op":"read","path":path}))["version"].clone()
        } else {
            self.call(json!({"op":"attachmentFile","path":path,"version":true}))["version"].clone()
        }
    }
    fn missing(&self) -> Value {
        self.call(json!({"op":"missingNotes","includeAttachments":true}))
    }
    fn delete(&self, path: &str) -> Value {
        self.call(json!({"op":"deleteFolder","path":path,"contents":true}))
    }
}

#[test]
fn a_folder_goes_and_comes_back_with_everything_in_it() {
    let d = Device::new();
    d.put("旅/計画.md", "# 計画\r\n");
    d.put("旅/写真/海.png", "png");
    d.put("旅/写真/.DS_Store", "finder");
    d.put("旅/アプリ/index.html", "<p>");
    d.put("旅/表.xlsx", "sheet");
    d.large("旅/動画.mp4");
    fs::create_dir(d.root.join("旅/空")).unwrap();
    d.put("残る.md", "[[旅/計画]]");
    d.call(json!({"op":"setBookmark","path":"旅/計画.md","enabled":true}));

    assert!(
        d.ask(json!({"op":"deleteFolder","path":"旅"})).is_err(),
        "only on request"
    );
    assert_eq!(
        d.call(json!({"op":"folderContents","path":"旅"})),
        json!({"notes":1,"files":5,"folders":3})
    );
    let gone = d.delete("旅");
    assert_eq!(gone["notes"], 1);
    assert!(!d.root.join("旅").exists());
    assert_eq!(d.text("残る.md"), "[[旅/計画]]");
    assert_eq!(
        d.missing(),
        json!([
            "旅/アプリ/index.html",
            "旅/写真/海.png",
            "旅/動画.mp4",
            "旅/表.xlsx",
            "旅/計画.md"
        ])
    );
    let listed = d.call(json!({"op":"deletedFolders"}));
    assert_eq!(listed[0]["id"], gone["id"]);
    assert_eq!(listed[0]["path"], "旅");
    assert_eq!(listed[0]["files"], 6);

    assert_eq!(d.call(json!({"op":"bookmarks"})), json!([]));
    let back = d.call(json!({"op":"restoreFolder","id":gone["id"]}));
    assert_eq!(d.call(json!({"op":"bookmarks"})), json!(["旅/計画.md"]));
    assert_eq!(back, json!({"path":"旅","restored":6,"skipped":[]}));
    assert_eq!(d.text("旅/計画.md"), "# 計画\r\n");
    assert_eq!(d.text("旅/写真/.DS_Store"), "finder");
    assert_eq!(d.text("旅/アプリ/index.html"), "<p>");
    assert_eq!(
        fs::metadata(d.root.join("旅/動画.mp4")).unwrap().len(),
        LARGE
    );
    assert!(d.root.join("旅/空").is_dir());
    assert_eq!(d.missing(), json!([]));
    assert_eq!(d.call(json!({"op":"deletedFolders"})), json!([]));
    // The private state keeps nothing of it.
    let kept = walk(&d.state)
        .into_iter()
        .filter(|p| p.ends_with("removed"));
    for folder in kept {
        assert_eq!(fs::read_dir(folder).unwrap().count(), 0);
    }
}
fn walk(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
            found.push(path);
        }
    }
    found
}

#[test]
fn a_file_that_came_back_by_itself_is_not_replaced() {
    let d = Device::new();
    d.put("a/one.md", "old one");
    d.put("a/two.md", "old two");
    let gone = d.delete("a");
    d.put("a/one.md", "new one");
    let back = d.call(json!({"op":"restoreFolder","id":gone["id"]}));
    assert_eq!(back["restored"], 1);
    assert_eq!(back["skipped"], json!(["a/one.md"]));
    assert_eq!(d.text("a/one.md"), "new one");
    assert_eq!(d.text("a/two.md"), "old two");
}

#[test]
fn a_folder_with_an_unsaved_text_stays() {
    let d = Device::new();
    d.put("a/one.md", "text");
    let version = d.version("a/one.md");
    d.call(json!({"op":"draft","path":"a/one.md","version":version,"text":"more"}));
    assert!(
        d.ask(json!({"op":"deleteFolder","path":"a","contents":true}))
            .is_err()
    );
    assert_eq!(d.text("a/one.md"), "text");
    assert_eq!(d.call(json!({"op":"deletedFolders"})), json!([]));
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_go_completely_stays_as_it_was() {
    use std::os::unix::fs::PermissionsExt;
    let d = Device::new();
    d.put("a/one.md", "one");
    d.put("a/z/two.md", "two");
    let locked = d.root.join("a/z");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
    // The superuser may write everywhere.
    if fs::write(locked.join("probe"), "").is_ok() {
        fs::remove_file(locked.join("probe")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    let result = d.ask(json!({"op":"deleteFolder","path":"a","contents":true}));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(result.is_err());
    assert_eq!(d.text("a/one.md"), "one");
    assert_eq!(d.text("a/z/two.md"), "two");
    assert_eq!(d.missing(), json!([]));
    assert_eq!(d.call(json!({"op":"deletedFolders"})), json!([]));
}

#[test]
fn a_crash_between_two_files_leaves_what_went_restorable() {
    let d = Device::new();
    d.put("a/one.md", "one");
    d.put("a/two.md", "two");
    let gone = d.delete("a");
    // As if the second file had not gone yet.
    d.put("a/two.md", "two");
    let db = walk(&d.state)
        .into_iter()
        .map(|folder| folder.join("state.sqlite"))
        .find(|file| file.exists())
        .unwrap();
    let db = rusqlite::Connection::open(db).unwrap();
    db.execute("UPDATE deletions SET ready=0", []).unwrap();
    drop(db);
    let listed = d.call(json!({"op":"deletedFolders"}));
    assert_eq!(listed[0]["files"], 1);
    d.call(json!({"op":"restoreFolder","id":gone["id"]}));
    assert_eq!(d.text("a/one.md"), "one");
    assert_eq!(d.text("a/two.md"), "two");
}

#[test]
fn a_large_file_moves_copies_goes_and_comes_back() {
    let d = Device::new();
    d.large("動画/長い.mp4");
    d.put("記録.md", "![[動画/長い.mp4]]");
    let version = d.version("動画/長い.mp4");
    let moved = d.call(
        json!({"op":"rename","path":"動画/長い.mp4","version":version,
        "to":"保管/海.mp4","links":"update"}),
    );
    assert_eq!(moved["path"], "保管/海.mp4");
    assert_eq!(d.text("記録.md"), "![[保管/海.mp4]]");
    assert!(!d.root.join("動画/長い.mp4").exists());
    // A changed file is another file.
    assert!(
        d.ask(json!({"op":"delete","path":"保管/海.mp4","version":"large:1:1"}))
            .is_err()
    );
    d.call(
        json!({"op":"duplicate","path":"保管/海.mp4","version":moved["version"],"to":"写し.mp4"}),
    );
    assert_eq!(fs::metadata(d.root.join("写し.mp4")).unwrap().len(), LARGE);
    d.call(json!({"op":"delete","path":"保管/海.mp4","version":moved["version"]}));
    assert_eq!(d.missing(), json!(["保管/海.mp4"]));
    let found = d.call(json!({"op":"missingNote","path":"保管/海.mp4"}));
    assert_eq!(found["size"], LARGE);
    d.call(json!({"op":"restoreMissing","path":"保管/海.mp4","version":found["version"]}));
    assert!(d.root.join("保管/海.mp4").is_file());
    assert_eq!(d.missing(), json!([]));

    d.call(json!({"op":"moveFolder","path":"保管","to":"海の動画","links":"update"}));
    assert_eq!(d.text("記録.md"), "![[海の動画/海.mp4]]");

    let version = d.version("海の動画/海.mp4");
    d.call(json!({"op":"delete","path":"海の動画/海.mp4","version":version}));
    let found = d.call(json!({"op":"missingNote","path":"海の動画/海.mp4"}));
    d.call(json!({"op":"eraseWarning","path":"海の動画/海.mp4"}));
    d.call(json!({"op":"eraseMissing","path":"海の動画/海.mp4","version":found["version"]}));
    assert_eq!(d.missing(), json!([]));
}

#[test]
fn links_follow_a_new_name_at_once_and_go_back_with_it() {
    let d = Device::new();
    d.put("旅.md", "# 旅\n[[旅#旅]]");
    d.put("一.md", "[[旅]] と [[旅|あの旅]]");
    d.put("二.md", "[旅](旅.md)");
    d.put("三.md", "[[旅行]] はまだない");
    d.put("四.md", "[[旅]]");
    let version = d.version("四.md");
    d.call(json!({"op":"draft","path":"四.md","version":version,"text":"書きかけ [[旅]]"}));

    let moved = d.call(
        json!({"op":"rename","path":"旅.md","version":d.version("旅.md"),
        "to":"旅行.md","links":"update"}),
    );
    assert_eq!(moved["text"], "# 旅\n[[旅行#旅]]");
    assert_eq!(moved["version"], d.version("旅行.md"));
    assert_eq!(d.text("一.md"), "[[旅行]] と [[旅行|あの旅]]");
    assert_eq!(d.text("二.md"), "[旅](<旅行.md>)".replace(['<', '>'], ""));
    assert_eq!(d.text("四.md"), "[[旅]]", "an unsaved text waits");
    assert_eq!(moved["updated"].as_array().unwrap().len(), 3);
    assert_eq!(moved["proposals"][0]["path"], "四.md");

    // One of them is written in before the undo.
    let version = d.version("一.md");
    d.call(json!({"op":"save","path":"一.md","version":version,"text":"[[旅行]] と [[旅行|あの旅]]、続き"}));
    let ids: Vec<_> = ["updated", "proposals"]
        .iter()
        .flat_map(|list| moved[list].as_array().unwrap())
        .map(|item| item["id"].clone())
        .collect();
    let back = d.call(json!({"op":"undoMove","path":"旅行.md","to":"旅.md",
        "version":moved["version"],"links":ids}));
    assert_eq!(back["path"], "旅.md");
    assert_eq!(d.text("旅.md"), "# 旅\n[[旅#旅]]");
    assert_eq!(d.text("一.md"), "[[旅]] と [[旅|あの旅]]、続き");
    assert_eq!(d.text("二.md"), "[旅](旅.md)");
    assert_eq!(
        d.text("三.md"),
        "[[旅行]] はまだない",
        "never led to this note"
    );
    assert_eq!(d.call(json!({"op":"proposals"})), json!([]));
}

#[test]
fn a_moved_folder_takes_its_links_along_and_back() {
    let d = Device::new();
    d.put("資料/本.md", "[図](図.png)");
    d.put("資料/図.png", "png");
    d.put("一.md", "[[資料/本]] ![[資料/図.png]]");
    let moved = d.call(json!({"op":"moveFolder","path":"資料","to":"保管","links":"update"}));
    assert_eq!(d.text("一.md"), "[[保管/本]] ![[保管/図.png]]");
    let ids: Vec<_> = moved["updated"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].clone())
        .collect();
    d.call(json!({"op":"undoMove","folder":true,"path":"保管","to":"資料","links":ids}));
    assert_eq!(d.text("一.md"), "[[資料/本]] ![[資料/図.png]]");
    assert_eq!(d.text("資料/本.md"), "[図](図.png)");
    assert!(!d.root.join("保管").exists());
}

#[cfg(unix)]
#[test]
fn names_that_only_this_system_allows_come_back_as_well() {
    let d = Device::new();
    d.put("旅/なぜ?.md", "理由");
    d.put("旅/10:30/朝.md", "朝");
    let gone = d.delete("旅");
    assert_eq!(gone["notes"], 2);
    let back = d.call(json!({"op":"restoreFolder","id":gone["id"]}));
    assert_eq!(back, json!({"path":"旅","restored":2,"skipped":[]}));
    assert_eq!(d.text("旅/なぜ?.md"), "理由");
    assert_eq!(d.text("旅/10:30/朝.md"), "朝");
}

#[test]
fn a_note_that_came_back_alone_has_left_its_folder() {
    let d = Device::new();
    d.put("旅/朝.md", "朝");
    d.put("旅/昼.md", "昼");
    let gone = d.delete("旅");
    let note = d.call(json!({"op":"missingNote","path":"旅/朝.md"}));
    d.call(json!({"op":"restoreMissing","path":"旅/朝.md","version":note["version"]}));
    d.call(json!({"op":"rename","path":"旅/朝.md","version":d.version("旅/朝.md"),"to":"朝.md"}));
    assert_eq!(d.call(json!({"op":"deletedFolders"}))[0]["files"], 1);
    let back = d.call(json!({"op":"restoreFolder","id":gone["id"]}));
    assert_eq!(back, json!({"path":"旅","restored":1,"skipped":[]}));
    assert!(!d.root.join("旅/朝.md").exists());
}
