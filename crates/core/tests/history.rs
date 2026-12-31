//! Which earlier versions of a note stay, and how a client reaches all of them.
use sanukite::execute;
use serde_json::{Value, json};
use std::{collections::HashSet, fs, path::PathBuf};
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
    /// Save like a client does, on top of the version that is there.
    fn save(&self, text: &str) {
        let version = if self.root.join("a.md").exists() {
            self.call(json!({"op":"read","path":"a.md"}))["version"].clone()
        } else {
            json!("")
        };
        self.call(json!({"op":"save","path":"a.md","version":version,"text":text}));
    }
    fn page(&self, before: Option<&Value>) -> Vec<Value> {
        self.call(json!({"op":"history","path":"a.md","before":before}))
            .as_array()
            .unwrap()
            .clone()
    }
    fn texts(&self) -> Vec<String> {
        let mut all = self.page(None);
        while !all.is_empty() && all.len().is_multiple_of(100) {
            let next = self.page(Some(&all.last().unwrap()["id"]));
            if next.is_empty() {
                break;
            }
            all.extend(next);
        }
        all.iter()
            .map(|v| v["text"].as_str().unwrap().to_owned())
            .collect()
    }
    fn state(&self) -> rusqlite::Connection {
        let vaults: Vec<_> = walk(&self.state);
        rusqlite::Connection::open(&vaults[0]).unwrap()
    }
    fn wait(&self, seconds: i64) {
        self.state()
            .execute("UPDATE typing SET since=since-?", [seconds])
            .unwrap();
    }
}
fn walk(folder: &std::path::Path) -> Vec<PathBuf> {
    let mut found = vec![];
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(walk(&path));
        } else if path.file_name().unwrap() == "state.sqlite" {
            found.push(path);
        }
    }
    found
}

#[test]
fn every_version_that_was_kept_can_be_reached() {
    let d = Device::new();
    for n in 0..=250 {
        d.save(&format!("版 {n}"));
        d.wait(60);
    }
    let texts = d.texts();
    assert_eq!(texts.len(), 250);
    assert_eq!(texts[0], "版 249");
    assert_eq!(texts[249], "版 0");
    let first = d.page(None);
    assert_eq!(first.len(), 100);
    assert!(
        first
            .iter()
            .all(|v| v["until"].as_i64().unwrap() > 1_700_000_000)
    );
    // An unknown position is an empty page, never the first one again.
    assert!(d.page(Some(&json!("missing"))).is_empty());
}

#[test]
fn a_run_of_typing_keeps_its_start_and_one_version_a_minute() {
    let d = Device::new();
    d.save("はじめ");
    let mut text = "はじめ".to_owned();
    for minute in 0..3 {
        for n in 0..20 {
            text += &format!(" {minute}-{n}");
            d.save(&text);
        }
        d.wait(60);
    }
    let texts = d.texts();
    assert_eq!(texts.len(), 3, "{texts:?}");
    assert_eq!(texts[2], "はじめ");
    assert!(texts[1].ends_with("0-19") && texts[0].ends_with("1-19"));
}

#[test]
fn text_that_a_run_removes_stays_in_the_history() {
    let d = Device::new();
    d.save("題");
    let body = "消してはいけない長い文章。".repeat(10);
    d.save(&format!("題\n{body}"));
    d.save("題\n");
    assert!(d.texts().iter().any(|t| t.contains(&body)));
    // Small removals add up to the same limit.
    let mut text: String = (0..60).map(|n| format!("{n:02}語")).collect();
    d.save(&text);
    let full = text.clone();
    while !text.is_empty() {
        for _ in 0..3 {
            text.pop();
        }
        d.save(&text);
    }
    let kept: HashSet<_> = d.texts().into_iter().collect();
    // Nothing longer than the limit is lost, neither at the end of the full text nor later.
    let mut lengths: Vec<_> = kept
        .iter()
        .filter(|t| !t.is_empty() && full.starts_with(t.as_str()))
        .map(String::len)
        .collect();
    lengths.sort_unstable();
    assert!(full.len() - lengths.last().unwrap() <= 64, "{lengths:?}");
    assert!(lengths.windows(2).all(|w| w[1] - w[0] <= 72), "{lengths:?}");
}

#[test]
fn a_version_from_somewhere_else_always_stays() {
    let d = Device::new();
    d.save("一");
    d.save("一 二");
    // Another program writes the file, and the person types on right away.
    fs::write(d.root.join("a.md"), "一 二 外").unwrap();
    d.save("一 二 外 三");
    assert!(d.texts().contains(&"一 二 外".to_owned()));
}

#[test]
fn versions_of_an_earlier_release_stay_and_have_no_time() {
    let d = Device::new();
    d.save("今");
    let db = d.state();
    db.execute_batch(
        "DROP TRIGGER replacing; DROP TABLE replaced; DROP TABLE typing; PRAGMA user_version=3;",
    )
    .unwrap();
    for n in 0..150 {
        db.execute(
            "INSERT INTO history VALUES(?,'a.md','v',?)",
            rusqlite::params![format!("old-{n}"), format!("旧 {n}").into_bytes()],
        )
        .unwrap();
    }
    drop(db);
    d.save("今日");
    d.save("今日は");
    let texts = d.texts();
    assert_eq!(texts.len(), 151);
    assert_eq!(texts[0], "今");
    assert_eq!(texts[150], "旧 0");
    let page = d.page(None);
    assert!(page[0]["until"].is_i64() && page[1]["until"].is_null());
}

#[test]
fn a_renamed_note_keeps_its_versions_and_is_not_missing() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    std::fs::create_dir(&root).unwrap();
    let state = tmp.path().join("private");
    let call = |mut request: Value| {
        request["root"] = json!(root);
        request["stateDir"] = json!(state);
        request["language"] = json!("en");
        execute(&request)
    };
    let mut version = json!("");
    for text in ["一", "二", "三"] {
        let saved = call(json!({"op":"save","path":"朝.md","version":version,"text":text}));
        version = saved.unwrap()["version"].clone();
        call(json!({"op":"history","path":"朝.md"})).unwrap();
    }
    let earlier = call(json!({"op":"history","path":"朝.md"})).unwrap();
    let renamed =
        call(json!({"op":"rename","path":"朝.md","to":"夕/夜.md","version":version})).unwrap();
    let texts = |list: &Value| -> Vec<String> {
        let list = list.as_array().unwrap().iter();
        list.map(|entry| entry["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let kept = call(json!({"op":"history","path":"夕/夜.md"})).unwrap();
    assert_eq!(texts(&kept), texts(&earlier));
    assert_eq!(call(json!({"op":"missingNotes"})).unwrap(), json!([]));
    call(json!({"op":"delete","path":"夕/夜.md","version":renamed["version"]})).unwrap();
    assert_eq!(
        call(json!({"op":"missingNotes"})).unwrap(),
        json!(["夕/夜.md"])
    );

    let gone =
        call(json!({"op":"save","path":"夕/夜.md","version":renamed["version"],"text":"四"}));
    assert_eq!(
        gone.unwrap_err().to_string(),
        "The file is no longer in its folder."
    );
}

#[test]
fn changes_to_different_lines_are_joined() {
    let d = Device::new();
    let base = "一\n二\n三\n四\n五\n";
    let first = d.call(json!({"op":"save","path":"波.md","version":"","text":base}));
    fs::write(d.root.join("波.md"), "一！\n二\n三\n四\n五\n").unwrap();
    let late = json!({"op":"save","root":d.root,"stateDir":d.state,"path":"波.md",
        "version":first["version"],"text":"一\n二\n三\n四\n五\n六\n"});
    assert!(execute(&late).is_err());
    assert_eq!(d.call(json!({"op":"drafts"})).as_array().unwrap().len(), 1);
    let saved = d.call(
        json!({"op":"saveMerged","path":"波.md","version":first["version"],
        "base":base,"text":"一\n二\n三\n四\n五\n六\n"}),
    );
    assert_eq!(saved["text"], "一！\n二\n三\n四\n五\n六\n");
    assert_eq!(d.call(json!({"op":"drafts"})), json!([]));
    let held = || fs::read_to_string(d.root.join("波.md")).unwrap();
    assert_eq!(held(), "一！\n二\n三\n四\n五\n六\n");
    fs::write(d.root.join("波.md"), "一？\n二\n三\n四\n五\n六\n").unwrap();
    let clash = execute(
        &json!({"op":"saveMerged","root":d.root,"stateDir":d.state,"path":"波.md",
        "version":saved["version"],"base":saved["text"],"text":"一。\n二\n三\n四\n五\n六\n"}),
    );
    assert!(clash.is_err());
    assert!(held().starts_with("一？"));
}
