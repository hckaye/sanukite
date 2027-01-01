//! Moving a folder: what the state database keeps, and what a crash in the middle leaves.
use sanukite::execute;
use serde_json::{Value, json};
use std::{fs, path::Path, path::PathBuf};
use tempfile::{TempDir, tempdir};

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
    fn call(&self, mut r: Value) -> Value {
        r["root"] = json!(self.root);
        r["stateDir"] = json!(self.state);
        execute(&r).unwrap()
    }
    fn file(&self, name: &str) -> PathBuf {
        fn find(folder: &Path, name: &str) -> Option<PathBuf> {
            fs::read_dir(folder).unwrap().find_map(|entry| {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    find(&path, name)
                } else {
                    (path.file_name().unwrap() == name).then_some(path)
                }
            })
        }
        find(&self.state, name).unwrap()
    }
    fn index(&self) -> PathBuf {
        self.file("search.sqlite")
    }
    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.file("state.sqlite")).unwrap()
    }
    fn size(&self) -> u64 {
        fn sum(folder: &Path) -> u64 {
            fs::read_dir(folder)
                .unwrap()
                .map(|entry| {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        sum(&path)
                    } else {
                        path.metadata().unwrap().len()
                    }
                })
                .sum()
        }
        sum(&self.state)
    }
    fn outbox(&self) -> Vec<(String, Option<String>)> {
        let db = self.db();
        let mut q = db
            .prepare("SELECT path,body FROM outbox ORDER BY path")
            .unwrap();
        q.query_map([], |r| {
            let body: Option<Vec<u8>> = r.get(1)?;
            Ok((r.get(0)?, body.map(|b| String::from_utf8(b).unwrap())))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
    }
}

#[test]
fn moving_large_files_leaves_no_copies_of_them() {
    let d = Device::new();
    fs::create_dir(d.root.join("写真")).unwrap();
    for n in 0..8_u8 {
        let mut picture = b"\x89PNG\r\n\x1a\n".to_vec();
        picture.resize(1024 * 1024, n);
        fs::write(d.root.join(format!("写真/{n}.png")), picture).unwrap();
    }
    d.call(json!({"op":"index"}));
    let before = d.size();
    d.call(json!({"op":"moveFolder","path":"写真","to":"旅行"}));
    d.call(json!({"op":"moveFolder","path":"旅行","to":"写真"}));
    assert!(d.size() < before + 512 * 1024, "{before} {}", d.size());
    assert_eq!(fs::read_dir(d.root.join("写真")).unwrap().count(), 8);
    assert!(d.outbox().is_empty());
}

#[test]
fn versions_and_the_last_copy_follow_a_moved_note() {
    let d = Device::new();
    let first = d.call(json!({"op":"save","path":"資料/a.md","version":"","text":"一"}));
    d.call(json!({"op":"save","path":"資料/a.md","version":first["version"],"text":"二"}));
    d.call(json!({"op":"moveFolder","path":"資料","to":"保管"}));
    let history = d.call(json!({"op":"history","path":"保管/a.md"}));
    assert_eq!(history[0]["text"], "一");
    assert_eq!(history.as_array().unwrap().len(), 1);
    assert_eq!(d.call(json!({"op":"missingNotes"})), json!([]));
    assert_eq!(d.outbox(), [("保管/a.md".into(), Some("二".into()))]);
    // The copy that protects a note from another program still works under the new name.
    fs::remove_file(d.root.join("保管/a.md")).unwrap();
    let lost = d.call(json!({"op":"missingNote","path":"保管/a.md"}));
    assert_eq!(lost["text"], "二");
}

#[test]
fn a_move_that_was_cut_off_is_finished_or_forgotten() {
    for moved in [false, true] {
        let d = Device::new();
        let note = d.call(json!({"op":"save","path":"資料/a.md","version":"","text":"一"}));
        let note =
            d.call(json!({"op":"save","path":"資料/a.md","version":note["version"],"text":"二"}));
        d.db()
            .execute(
                "INSERT INTO staged VALUES('保管/a.md','change',?,?,NULL,4)",
                rusqlite::params![note["version"].as_str().unwrap(), "資料/a.md".as_bytes()],
            )
            .unwrap();
        if moved {
            fs::rename(d.root.join("資料"), d.root.join("保管")).unwrap();
        }
        let place = if moved { "保管/a.md" } else { "資料/a.md" };
        assert_eq!(d.call(json!({"op":"read","path":place}))["text"], "二");
        let history = d.call(json!({"op":"history","path":place}));
        assert_eq!(history[0]["text"], "一");
        assert_eq!(d.outbox(), [(place.into(), Some("二".into()))]);
        assert_eq!(d.call(json!({"op":"drafts"})), json!([]));
        let left: i64 = d
            .db()
            .query_row("SELECT count(*) FROM staged", [], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }
}

#[test]
fn a_file_that_is_no_text_keeps_no_other_note_from_its_new_name() {
    let d = Device::new();
    fs::write(d.root.join("a.md"), "# A\n").unwrap();
    fs::write(d.root.join("b.md"), "[[a]]\n").unwrap();
    fs::write(d.root.join("old.md"), [0x93, 0xfa, 0x96, 0x7b]).unwrap();
    let version = d.call(json!({"op":"read","path":"a.md"}))["version"].clone();
    let moved = d.call(
        json!({"op":"rename","path":"a.md","version":version,"to":"c.md","suggestLinks":true}),
    );
    assert_eq!(moved["proposals"][0]["after"], "[[c]]\n");
    assert!(d.root.join("c.md").exists());
}

#[test]
fn a_note_that_another_program_moved_is_found() {
    let d = Device::new();
    let note = d.call(json!({"op":"save","path":"波.md","version":"","text":"海\n岸\n"}));
    let ask = json!({"op":"moved","path":"波.md","version":note["version"],"text":note["text"]});
    assert_eq!(d.call(ask.clone()), "波.md");
    fs::create_dir(d.root.join("浜")).unwrap();
    fs::rename(d.root.join("波.md"), d.root.join("浜/潮.md")).unwrap();
    fs::write(d.root.join("他.md"), "海\n崖\n").unwrap();
    assert_eq!(d.call(ask.clone()), "浜/潮.md");
    // The same after the index saw it, and back again.
    d.call(json!({"op":"index"}));
    assert_eq!(d.call(ask.clone()), "浜/潮.md");
    fs::rename(d.root.join("浜/潮.md"), d.root.join("波.md")).unwrap();
    let back =
        json!({"op":"moved","path":"浜/潮.md","version":note["version"],"text":note["text"]});
    assert_eq!(d.call(back.clone()), "波.md");
    d.call(json!({"op":"index"}));
    assert_eq!(d.call(back), "波.md");
    // Nobody needs to have read a note.
    let unread = |path: &str| json!({"op":"moved","path":path,"version":""});
    fs::create_dir(d.root.join("岬")).unwrap();
    fs::write(d.root.join("岬/灯.md"), "灯台\n").unwrap();
    d.call(json!({"op":"index"}));
    fs::write(d.root.join("岬/空.md"), "").unwrap();
    fs::write(d.root.join("岬/無.md"), "").unwrap();
    d.call(json!({"op":"index"}));
    fs::rename(d.root.join("岬"), d.root.join("港")).unwrap();
    assert_eq!(d.call(unread("岬/空.md")), "港/空.md");
    assert_eq!(d.call(unread("岬/灯.md")), "港/灯.md");
    assert_eq!(d.call(unread("無い.md")), Value::Null);
    fs::remove_dir_all(d.root.join("港")).unwrap();
    assert_eq!(d.call(unread("港/灯.md")), Value::Null);
    // What was there before is a copy, and two new ones are no answer.
    fs::copy(d.root.join("波.md"), d.root.join("控え.md")).unwrap();
    d.call(json!({"op":"index"}));
    rusqlite::Connection::open(d.index())
        .unwrap()
        .execute("UPDATE known SET came=came-60 WHERE path='控え.md'", [])
        .unwrap();
    fs::remove_file(d.root.join("波.md")).unwrap();
    assert_eq!(d.call(ask.clone()), Value::Null);
    d.call(json!({"op":"index"}));
    assert_eq!(d.call(ask.clone()), Value::Null);
    fs::rename(d.root.join("控え.md"), d.root.join("一.md")).unwrap();
    fs::copy(d.root.join("一.md"), d.root.join("二.md")).unwrap();
    assert_eq!(d.call(ask), Value::Null);
}
