use sanukite::execute;
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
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
    fn req(&self, mut r: Value) -> Value {
        r["root"] = json!(self.root);
        r["stateDir"] = json!(self.state);
        r
    }
    fn call(&self, r: Value) -> Value {
        execute(&self.req(r)).unwrap()
    }
    fn save(&self, text: &str, version: &Value) -> Value {
        self.call(json!({"op":"save","text":text,"path":"記録.md","version":version}))
    }
    fn read(&self) -> Value {
        self.call(json!({"op":"read","path":"記録.md"}))
    }
}

#[test]
fn folder_move_keeps_files_and_combines_link_edits_for_review() {
    let d = Device::new();
    let folders = || d.call(json!({"op":"folders"}));
    d.call(json!({"op":"createFolder","path":"資料/空"}));
    d.call(json!({"op":"createFolder","path":"保管"}));
    assert_eq!(folders(), json!(["保管", "資料", "資料/空"]));
    assert!(execute(&d.req(json!({"op":"deleteFolder","path":"資料"}))).is_err());
    d.call(json!({"op":"deleteFolder","path":"資料/空"}));
    assert!(execute(&d.req(json!({"op":"createFolder","path":"../外"}))).is_err());
    let page = "\u{feff}[戻る](../記録.md)\r\n[[資料/地図]]\r\n";
    fs::write(d.root.join("資料/旅.md"), page).unwrap();
    fs::write(d.root.join("資料/地図.md"), "地図").unwrap();
    fs::write(d.root.join("資料/海.png"), [1, 2, 3]).unwrap();
    fs::write(d.root.join("資料/index.html"), "<b>test</b>").unwrap();
    let initial = "[[資料/旅]] [地図](資料/地図.md) ![[資料/海.png]]";
    d.save(initial, &json!(""));
    assert!(execute(&d.req(json!({"op":"save","path":"記録.md","version":"","text":""}))).is_err());
    assert_eq!(d.call(json!({"op":"drafts"})), json!([]));
    for to in ["保管", "資料/中", "../外"] {
        assert!(execute(&d.req(json!({"op":"moveFolder","path":"資料","to":to}))).is_err());
    }
    let result = d.call(json!({"op":"moveFolder","path":"資料","to":"保管/昔"}));
    assert_eq!(folders(), json!(["保管", "保管/昔"]));
    assert_eq!(d.read()["text"], initial);
    assert_eq!(
        fs::read_to_string(d.root.join("保管/昔/旅.md")).unwrap(),
        page
    );
    assert!(d.root.join("保管/昔/index.html").is_file());
    assert_eq!(result["skipped"], json!([]));
    let changes = result["proposals"].as_array().unwrap();
    assert_eq!(changes.len(), 2, "{result}");
    for item in changes {
        d.call(json!({"op":"approve","id":item["id"]}));
    }
    assert_eq!(
        d.read()["text"],
        "[[保管/昔/旅]] [地図](保管/昔/地図.md) ![[保管/昔/海.png]]"
    );
    let moved = "保管/昔/旅.md";
    let updated = d.call(json!({"op":"read","path":moved}));
    assert_eq!(updated["text"], "[戻る](../../記録.md)\n[[保管/昔/地図]]\n");
    let copy = json!({"op":"duplicate","path":moved,"to":"別紙.md","version":updated["version"]});
    assert_eq!(d.call(copy.clone())["version"], updated["version"]);
    assert!(execute(&d.req(copy)).is_err());
    d.call(json!({"op":"draft","path":moved,"version":updated["version"],"text":"未確定"}));
    assert!(execute(&d.req(json!({"op":"moveFolder","path":"保管","to":"新規"}))).is_err());
    assert!(d.root.join(moved).is_file());
}

#[test]
fn reusing_an_externally_removed_path_keeps_the_last_local_copy() {
    let d = Device::new();
    let remove = |path: &str| {
        let saved = d.call(json!({"op":"save","path":path,"text":"未送信の原稿 📝","version":""}));
        fs::remove_file(d.root.join(path)).unwrap();
        assert_eq!(d.call(json!({"op":"missingNote","path":path})), saved);
        saved
    };
    let check = |saved: Value| {
        let history = d.call(json!({"op":"history","path":saved["path"]}));
        assert_eq!(history[0]["text"], saved["text"]);
        assert_eq!(history[0]["version"], saved["version"]);
    };
    let saved = remove("2026-12-26.md");
    let daily = d.call(json!({"op":"dailyNote","date":"2026-12-26"}));
    assert_eq!(daily["text"], "");
    check(saved);

    let saved = remove("保管/記録.md");
    fs::remove_dir(d.root.join("保管")).unwrap();
    d.call(json!({"op":"save","path":"資料/記録.md","text":"新規","version":""}));
    d.call(json!({"op":"moveFolder","path":"資料","to":"保管"}));
    assert_eq!(
        d.call(json!({"op":"read","path":"保管/記録.md"}))["text"],
        "新規"
    );
    check(saved);
}

#[test]
fn deleting_a_note_does_not_discard_a_draft_of_the_same_version() {
    let d = Device::new();
    let note = d.save("保存済み", &json!(""));
    d.call(json!({"op":"draft","path":"記録.md","version":note["version"],"text":"編集中"}));
    let delete = d.req(json!({"op":"delete","path":"記録.md","version":note["version"]}));
    assert!(execute(&delete).is_err());
    assert_eq!(d.read(), note);
    assert_eq!(d.call(json!({"op":"drafts"}))[0]["text"], "編集中");
}

#[test]
fn restore_missing_notes_preserves_bytes_and_requires_the_previewed_version() {
    let d = Device::new();
    let path = "記録.md";
    let file = d.root.join(path);
    let original = "\u{feff}会議\r\n🌸\n";
    let current = json!({"op":"readCurrent","path":path});
    assert!(execute(&d.req(current.clone())).is_err());
    fs::write(&file, original).unwrap();
    let item = d.read();
    assert_eq!(d.call(current.clone()), item);
    let delete = |version: &Value| d.call(json!({"op":"delete","path":path,"version":version}));
    let preview = || d.call(json!({"op":"missingNote","path":path}));
    let list = || d.call(json!({"op":"missingNotes"}));
    let restore = |version: &Value| {
        execute(&d.req(json!({"op":"restoreMissing","path":path,"version":version})))
    };
    delete(&item["version"]);
    assert_eq!(list(), json!([path]));
    assert_eq!(preview(), item);
    assert!(!file.exists());
    fs::write(&file, "新しい内容").unwrap();
    assert!(restore(&item["version"]).is_err());
    assert_eq!(d.read()["text"], "新しい内容");
    delete(&d.read()["version"]);
    assert!(restore(&item["version"]).is_err());
    let latest = preview();
    assert_eq!(restore(&latest["version"]).unwrap(), latest);
    let copy = d.save(original.trim_start_matches('\u{feff}'), &latest["version"]);
    // A removal outside the app has no tombstone. Prefer the pending save to older history.
    fs::remove_file(&file).unwrap();
    d.call(json!({"op":"index"}));
    assert_eq!(preview(), copy);
    d.call(json!({"op":"draft","path":path,"version":"","text":"書きかけ"}));
    assert!(restore(&copy["version"]).is_err());
    assert_eq!(d.call(json!({"op":"drafts"}))[0]["text"], "書きかけ");
    let other = "記録/元.md";
    fs::create_dir(d.root.join("記録")).unwrap();
    let other_file = d.root.join(other);
    fs::write(&other_file, original).unwrap();
    d.call(json!({"op":"delete","path":other,"version":item["version"]}));
    d.call(json!({"op":"restoreMissing","path":other,"version":item["version"]}));
    assert_eq!(fs::read_to_string(other_file).unwrap(), original);
    assert_eq!(list(), json!([path]));
    assert_eq!(
        d.call(json!({"op":"search","query":"会議"}))[0]["path"],
        other
    );
}

#[test]
fn import_attachment_preserves_binary_and_rejects_races() {
    use sha2::{Digest, Sha256};
    let d = Device::new();
    let path = "資料/図.PDF";
    let staged = format!(".sanukite-{}.new", uuid::Uuid::new_v4());
    let import = |staged: &str, version: &str, data: &[u8]| {
        execute(
            &d.req(json!({"op":"attachStaged","path":path,"staged":staged,
            "version":version,"expected":format!("{:x}",Sha256::digest(data))})),
        )
    };
    let tmp = d.root.join(&staged);
    fs::write(&tmp, b"initial").unwrap();
    let initial = import(&staged, "", b"initial").unwrap();
    assert_eq!(d.call(json!({"op":"list"})), json!([]));
    assert_eq!(
        d.call(json!({"op":"list","includeAttachments":true})),
        json!([path])
    );
    let bytes = b"%PDF\x00\xff";
    fs::write(&tmp, bytes).unwrap();
    let version = initial["version"].as_str().unwrap();
    assert!(import(&staged, version, b"changed").is_err());
    assert!(import(&format!("../vault/{staged}"), version, bytes).is_err());
    assert!(import(&staged, "", bytes).is_err());
    import(&staged, version, bytes).unwrap();
    assert!(import(&staged, version, bytes).is_err());
    assert_eq!(fs::read(d.root.join(path)).unwrap(), bytes);
    let v = sanukite::Vault::open(&d.req(json!({}))).unwrap();
    let queued: Vec<u8> =
        v.db.query_row("SELECT body FROM outbox WHERE path=?", [path], |r| r.get(0))
            .unwrap();
    assert_eq!(queued, bytes);
}

#[test]
fn preview_only_small_matching_local_images() {
    let d = Device::new();
    let image = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
    let path = "写真/資料.PNG";
    let read = |p| execute(&d.req(json!({"op":"image","path":p})));
    d.call(json!({"op":"attach","path":path,"base64":image}));
    assert_eq!(read(path).unwrap()["base64"], image);
    assert!(read("../写真/資料.PNG").is_err());
    assert!(read("https://example.org/photo.PNG").is_err());
    fs::write(d.root.join(path), b"not a png").unwrap();
    assert!(read(path).is_err());
    let big = fs::File::create(d.root.join("large.jpg")).unwrap();
    big.set_len(5 * 1024 * 1024).unwrap();
    assert!(read("large.jpg").is_err());
}

#[test]
fn attachments_resolve_by_link_target_and_check_content() {
    use base64::Engine;
    let d = Device::new();
    let encode = |bytes: &[u8]| base64::engine::general_purpose::STANDARD.encode(bytes);
    let attach = |path: &str, bytes: &[u8]| {
        d.call(json!({"op":"attach","path":path,"base64":encode(bytes)}));
    };
    let image = |target: &str| execute(&d.req(json!({"op":"image","path":target})));
    let file = |target: &str| execute(&d.req(json!({"op":"attachmentFile","path":target})));
    let webp = b"RIFF\x1a\0\0\0WEBPVP8 ";
    attach("添付/動き.gif", b"GIF89a\x01\0\x01\0");
    attach("添付/写真.webp", webp);
    attach(
        "添付/図.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\"/>".as_bytes(),
    );
    attach("添付/撮影.heic", b"\0\0\0\x18ftypheic\0\0\0\0");
    attach("資料/報告.pdf", b"%PDF-1.7\n");
    attach("別/報告.pdf", b"%PDF-1.4\n");
    attach("資料/偽物.gif", b"<html>");
    // A wiki embed may name only the file. A Markdown link arrives as an exact "./" path.
    let found = image("写真.webp").unwrap();
    assert_eq!(found["path"], "添付/写真.webp");
    assert_eq!(found["type"], "webp");
    assert_eq!(found["base64"], encode(webp));
    assert_eq!(image("./添付/動き.gif").unwrap()["type"], "gif");
    assert_eq!(image("添付/図.svg").unwrap()["type"], "svg");
    assert_eq!(image("撮影.heic|200").unwrap()["path"], "添付/撮影.heic");
    assert!(image("./写真.webp").is_err());
    assert!(image("偽物.gif").is_err());
    assert!(image("資料/報告.pdf").is_err());
    assert!(image("ない.png").is_err());
    let opened = file("資料/報告.pdf#page=2").unwrap();
    assert_eq!(opened["path"], "資料/報告.pdf");
    assert_eq!(opened["type"], "pdf");
    assert_eq!(opened["size"], 9);
    let native = opened["file"].as_str().unwrap();
    assert!(!native.starts_with(r"\\?\"));
    assert_eq!(fs::read(native).unwrap(), b"%PDF-1.7\n");
    // Two files share the bare name, so only a path identifies one of them.
    assert!(file("報告.pdf").is_err());
    assert!(file("../資料/報告.pdf").is_err());
    fs::write(d.root.join("記録.md"), "本文").unwrap();
    assert!(file("記録.md").is_err());
    assert!(file("C:/Windows/win.ini").is_err());
}

#[test]
fn a_save_that_ended_before_the_rename_leaves_no_file_and_keeps_its_text() {
    let d = Device::new();
    let first = d.save("一\n", &json!(""));
    // What a save leaves when its process ends after it wrote the new content beside the
    // note and before it renamed the file: the record of the change, and the file.
    let change = "0b5c1c2e-6d0c-4f0e-9a51-3f0d6f1e2a77";
    let partial = d.root.join(format!(".sanukite-{change}.tmp"));
    fs::write(&partial, "二").unwrap();
    let vaults: Vec<_> = fs::read_dir(d.state.join("vaults"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(vaults.len(), 1);
    let db = rusqlite::Connection::open(vaults[0].join("state.sqlite")).unwrap();
    db.execute(
        "INSERT INTO staged VALUES(?,?,?,?,?,1)",
        rusqlite::params![
            "記録.md",
            change,
            first["version"].as_str().unwrap(),
            "一\n".as_bytes(),
            "二\n".as_bytes()
        ],
    )
    .unwrap();
    drop(db);
    // Opening the Vault again settles it.
    assert_eq!(d.read()["text"], "一\n");
    let names: Vec<_> = fs::read_dir(&d.root)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["記録.md"]);
    assert_eq!(d.call(json!({"op":"drafts"}))[0]["text"], "二\n");
    // A later save uses a name of the same form, and leaves nothing when it ends well.
    d.save("三\n", &first["version"]);
    assert_eq!(fs::read_dir(&d.root).unwrap().count(), 1);
}

#[test]
fn operations_that_meet_at_the_first_opening_of_a_vault_all_succeed() {
    use std::sync::{Arc, Barrier};
    for _ in 0..12 {
        let device = Arc::new(Device::new());
        fs::write(device.root.join("a.md"), "first [[b]]\n").unwrap();
        let requests = [
            json!({"op":"index"}),
            json!({"op":"index"}),
            json!({"op":"save","path":"b.md","version":"","text":"second\n"}),
            json!({"op":"draft","path":"a.md","version":"","text":"draft\n"}),
            json!({"op":"search","query":"first"}),
            json!({"op":"backlinks","path":"b.md"}),
            json!({"op":"list"}),
            json!({"op":"status"}),
        ];
        let start = Arc::new(Barrier::new(requests.len()));
        let running: Vec<_> = requests
            .into_iter()
            .map(|request| {
                let (device, start) = (device.clone(), start.clone());
                std::thread::spawn(move || {
                    let request = device.req(request);
                    start.wait();
                    execute(&request).map_err(|error| format!("{}: {error}", request["op"]))
                })
            })
            .collect();
        for thread in running {
            thread.join().unwrap().unwrap();
        }
    }
}

#[test]
fn preserve_markdown_and_recover_stale_edits() {
    let d = Device::new();
    let path = d.root.join("記録.md");
    let original = "\u{feff}---\r\nextra: [x]\r\n---\r\n# 設計🍀\r\n[[資料#題|参照]]\r\n";
    fs::write(&path, original).unwrap();
    let read = d.read();
    d.call(json!({"op":"index"}));
    assert_eq!(fs::read_to_string(&path).unwrap(), original);
    let updated = d.save(
        &format!("{}追記\n", read["text"].as_str().unwrap()),
        &read["version"],
    );
    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        format!("{original}追記\r\n")
    );
    fs::write(&path, "外部更新").unwrap();
    assert!(
        execute(&d.req(
            json!({"op":"save","path":"記録.md","text":"入力中","version":updated["version"]})
        ))
        .is_err()
    );
    assert_eq!(d.read()["text"], "外部更新");
    assert_eq!(d.call(json!({"op":"drafts"}))[0]["text"], "入力中");
    assert_eq!(
        d.call(json!({"op":"history","path":"記録.md"}))[0]["text"],
        read["text"]
    );
}

#[test]
fn search_pages_cross_names_and_body_without_duplicates_or_missing_notes() {
    let d = Device::new();
    for n in 0..121 {
        let title = if n % 3 == 0 { "日誌" } else { "メモ" };
        let prefix = if n % 5 == 0 {
            "---\naliases: [日誌の記録]\n---\n"
        } else {
            ""
        };
        fs::write(
            d.root.join(format!("{title} {n:03}.md")),
            format!("{prefix}日誌の記録"),
        )
        .unwrap();
    }
    d.call(json!({"op":"index"}));
    for query in ["日", "日誌", "日誌の記録"] {
        let mut seen = std::collections::HashSet::new();
        let mut cursor = Value::Null;
        loop {
            let page = d.call(json!({"op":"searchPage","query":query,"limit":13,"cursor":cursor}));
            let items = page["items"].as_array().unwrap();
            for item in items {
                assert!(seen.insert(item["path"].as_str().unwrap().to_owned()));
            }
            if page["next"].is_null() {
                break;
            }
            assert_eq!(items.len(), 13);
            cursor = page["next"].clone();
        }
        assert_eq!(seen.len(), 121);
        assert!(
            execute(&d.req(json!({"op":"searchPage","query":"別の検索","cursor":cursor}))).is_err()
        );
    }
}

#[test]
fn exact_names_and_aliases_are_found_even_after_the_body_limit() {
    let d = Device::new();
    for n in 0..12 {
        fs::write(d.root.join(format!("{n:02}.md")), "会議の資料を確認する").unwrap();
    }
    fs::write(d.root.join("会議.md"), "参加者一覧").unwrap();
    fs::write(
        d.root.join("研究.md"),
        "---\naliases: [会議, 会議の資料]\n---\n研究会",
    )
    .unwrap();
    d.call(json!({"op":"index"}));
    let results = d.call(json!({"op":"search","query":"会議","limit":3}));
    assert_eq!(results[0]["path"], "会議.md");
    assert_eq!(results[1]["path"], "研究.md");
    assert!(results[2]["snippet"].as_str().unwrap().starts_with("会議"));
    let single = d.call(json!({"op":"search","query":"会議の資料","limit":1}));
    assert_eq!(single[0]["path"], "研究.md");
}

#[test]
fn jp_search_and_wiki_links_exclude_code() {
    let d = Device::new();
    let text = "# 🍀\n会議の資料\n[[資料#題|参照]]\n\n    [[code]]\n";
    let doc = d.call(json!({"op":"parse","text":text}));
    assert_eq!(doc["links"].as_array().unwrap().len(), 1);
    let l = &doc["links"][0];
    assert_eq!(
        &text[l["start"].as_u64().unwrap() as usize..l["end"].as_u64().unwrap() as usize],
        "[[資料#題|参照]]"
    );
    d.save(text, &json!(""));
    fs::write(d.root.join("資料.md"), "# 題").unwrap();
    d.call(json!({"op":"index"}));
    assert_eq!(
        d.call(json!({"op":"backlinks","path":"資料.md"})),
        json!(["記録.md"])
    );
    for query in ["会議", "会議の", "🍀", "記録", "\""] {
        let found = d.call(json!({"op":"search","query":query}));
        if query != "\"" {
            assert_eq!(found[0]["path"], "記録.md");
        }
    }
    assert_eq!(d.call(json!({"op":"index"}))["updated"], 0);
}

#[test]
fn refuse_unsafe_paths_and_collisions() {
    let d = Device::new();
    fs::write(d.root.join("File.md"), "original").unwrap();
    for path in [
        "../secret.md",
        "/etc/x.md",
        ".obsidian/x.md",
        "X:note.md",
        "x\\e.md",
        "NUL.md",
        "file.md",
        "other.js",
        "../dir/a.md",
    ] {
        assert!(
            execute(&d.req(json!({"op":"save","path":path,"version":"","text":"denied"}))).is_err(),
            "{path}"
        );
    }
    assert_eq!(
        fs::read_to_string(d.root.join("File.md")).unwrap(),
        "original"
    );
}

#[test]
fn read_only_plugin_lists_selected_tasks_without_proposing_an_edit() {
    let d = Device::new();
    let before = "- [ ] 非公開\n";
    let selected = "- [ ] 集合 🌸\n- [x] 済\n\n```\n- [ ] コード\n```\n\n1. [ ] 予約";
    let text = format!("{before}{selected}\n- [ ] 選択外");
    let note = d.save(&text, &json!(""));
    let reply = d.call(json!({"op":"command","command":"taskList","path":"記録.md",
        "version":note["version"],"start":before.len(),"end":before.len()+selected.len()}));
    assert_eq!(
        reply["items"],
        json!([
        {"title":"集合 🌸","description":"選択範囲の 1 行目"},
        {"title":"予約","description":"選択範囲の 8 行目"}])
    );
    assert_eq!(d.call(json!({"op":"proposals"})), json!([]));
    assert_eq!(d.read(), note);
    assert!(
        sanukite::evaluate(
            "function bad(){return {items:[{title:'a',url:'file'}]}}",
            "bad",
            "a"
        )
        .is_err()
    );
    assert!(
        sanukite::evaluate(
            "function bad(){return {items:Array(101).fill({title:'x'})}}",
            "bad",
            "a"
        )
        .is_err()
    );
}

#[test]
fn js_approval_rechecks_versions_and_supports_undo() {
    let d = Device::new();
    let text = "🍀\n・ 相談\n・案\n";
    let note = d.save(text, &json!(""));
    let invoke = json!({"op":"command","command":"markdownList","path":"記録.md","version":note["version"],"start":"🍀\n".len(),"end":text.len()});
    let proposal = d.call(invoke.clone());
    assert_eq!(proposal["after"], "🍀\n- 相談\n- 案\n");
    assert_eq!(d.read(), note);
    let accept = json!({"op":"approve","id":proposal["id"]});
    let saved = d.call(accept);
    assert_eq!(saved["text"], proposal["after"]);
    let history = json!({"op":"appliedProposals"});
    assert_eq!(d.call(history.clone()), json!([proposal]));
    assert_eq!(d.call(json!({"op":"proposals"})), json!([]));
    assert!(execute(&d.req(json!({"op":"reject","id":proposal["id"]}))).is_err());
    assert_eq!(d.call(json!({"op":"undo","id":proposal["id"]})), note);
    assert_eq!(d.call(history), json!([]));
    let stale = d.call(invoke.clone());
    let applied = d.call(invoke);
    let latest = d.call(json!({"op":"approve","id":applied["id"]}));
    d.save("別の編集", &latest["version"]);
    assert!(execute(&d.req(json!({"op":"undo","id":applied["id"]}))).is_err());
    assert!(execute(&d.req(json!({"op":"approve","id":stale["id"]}))).is_err());
    assert_eq!(d.read()["text"], "別の編集");
    assert!(sanukite::evaluate("function loop(){while(true){}}", "loop", "a").is_err());
    assert!(
        sanukite::evaluate(
            "function bad(){return {path:'other.md',replacement:'x'}}",
            "bad",
            "a"
        )
        .is_err()
    );
}

#[test]
fn mcp_default_read_only_cannot_redirect_or_apply() {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let d = Device::new();
    let other = Device::new();
    let note = d.save("原本", &json!(""));
    other.save("別 Vault", &json!(""));
    let mut process = Command::new(env!("CARGO_BIN_EXE_sanukite"))
        .args(["mcp", "--vault"])
        .arg(&d.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut pipe = process.stdin.take().unwrap();
        for (index,(method,params)) in [
            ("initialize",json!({"protocolVersion":"2025-11-25"})),
            ("tools/list",json!({})),
            ("tools/call",json!({"name":"read_note","arguments":{"path":"記録.md","op":"delete","root":other.root}})),
            ("tools/call",json!({"name":"propose_patch","arguments":{"path":"記録.md","version":note["version"],"text":"申請"}})),
            ("tools/call",json!({"name":"approve","arguments":{}})),
            ("tools/call",json!({"name":"propose_source","arguments":{"path":"道具/index.html","version":"","text":"<p>申請</p>"}})),
            ("tools/call",json!({"name":"app_guide","arguments":{}})),
            ("tools/call",json!({"name":"list_sources","arguments":{}}))
        ].into_iter().enumerate(){
            writeln!(pipe,"{}",json!({"jsonrpc":"2.0","id":index,"method":method,"params":params})).unwrap();
        }
    }
    let result = process.wait_with_output().unwrap();
    let rows: Vec<Value> = String::from_utf8(result.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(rows.len(), 8);
    assert!(!rows[1].to_string().contains("propose_"));
    assert!(rows[1].to_string().contains("read_source"));
    assert!(rows[2].to_string().contains("原本"));
    for row in &rows[3..6] {
        assert_eq!(row["result"]["isError"], true);
    }
    assert_eq!(rows[6]["result"]["isError"], false);
    assert!(rows[6].to_string().contains("proposeEdit"));
    assert_eq!(rows[7]["result"]["content"][0]["text"], "[]");
    assert_eq!(d.read(), note);
    assert!(!d.root.join("道具").exists());
}

#[test]
fn review_stops_automatic_transfer_and_preserves_unrelated_local_files() {
    use sanukite_server::{Exposure, Server};
    use sanukite_transport::Client;
    let dir = tempdir().unwrap();
    let data = dir.path().join("server");
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let host = rt
        .block_on(Server::bind(
            &data,
            "127.0.0.1:0".parse().unwrap(),
            Exposure::Lan,
        ))
        .unwrap();
    let invite = host.first_invite.as_ref().unwrap().encode();
    let server = rt.spawn(host.serve());
    let d = Device::new();
    let pair = d.call(json!({"op":"pair","invite":invite,"device":"preview","review":true}));
    let token = &pair["credentials"];
    let remote = Client::connect(token.as_str().unwrap()).unwrap();
    remote.push("prior", "旧版.md", 0, Some(b"retain")).unwrap();
    remote.push("removed", "旧版.md", 1, None).unwrap();
    remote.push("latest", "記録.md", 0, Some(b"other")).unwrap();
    d.save("mine", &json!(""));
    let sync = json!({"op":"sync","credentials":token});
    let preview = json!({"op":"syncPreview","credentials":token});
    assert_eq!(d.call(sync.clone())["review"], true);
    assert!(execute(&d.req(json!({"op":"watch","credentials":token}))).is_err());
    let details = d.call(json!({"op":"syncDetails"}));
    assert_eq!(
        details["items"][0],
        json!({"path":"記録.md","operation":"create","bytes":4,"reason":"pending"})
    );
    let view = d.call(preview.clone());
    assert_eq!(view["action"], "merge");
    assert_eq!(view["remoteCount"], 1);
    assert_eq!(view["remoteBytes"], 5);
    assert_eq!(view["samples"], json!(["記録.md"]));
    fs::write(d.root.join("旧版.md"), "retain").unwrap();
    let approve = |p: &Value| execute(&d.req(json!({"op":"approveSync","token":p["token"]})));
    assert!(approve(&view).is_err());
    let final_view = d.call(preview);
    assert_eq!(final_view["localBytes"], 10);
    assert_eq!(remote.heads(0).unwrap().len(), 2);
    assert_eq!(d.read()["text"], "mine");
    assert!(approve(&view).is_err());
    approve(&final_view).unwrap();
    assert!(approve(&final_view).is_err());
    assert_eq!(d.call(sync.clone())["conflicts"], 1);
    assert_eq!(
        d.call(json!({"op":"syncDetails"}))["items"][0]["reason"],
        "conflict"
    );
    assert_eq!(fs::read(d.root.join("旧版.md")).unwrap(), b"retain");
    assert!(execute(&d.req(json!({"op":"disconnect"}))).is_err());
    let conflict = d.call(json!({"op":"conflicts"}));
    d.call(json!({"op":"resolveConflict","id":conflict[0]["id"],"choice":"both"}));
    d.call(json!({"op":"disconnect"}));
    assert!(execute(&d.req(sync)).is_err());
    assert_eq!(d.call(json!({"op":"status"}))["linked"], false);
    server.abort();
}

#[test]
fn real_tls_four_devices_offline_conflict_and_recovery() {
    use sanukite_server::{Exposure, Server, Store};
    let dir = tempdir().unwrap();
    let data = dir.path().join("server");
    let runtime = tokio::runtime::Builder::new_multi_thread()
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
    let first = host.first_invite.as_ref().unwrap().encode();
    // Inspect without a Vault or a running listener, then redeem the same invitation.
    assert_eq!(
        sanukite::execute(&json!({"op":"inspectInvite","invite":first})).unwrap(),
        json!({"origin":host.origin})
    );
    assert!(
        sanukite::execute(&json!({"op":"inspectInvite","invite":first.replace("https:", "http:")}))
            .is_err()
    );
    let server = runtime.spawn(host.serve());
    let devices: Vec<_> = (0..4)
        .map(|n| {
            let d = Device::new();
            let invite = if n == 0 {
                first.clone()
            } else {
                Store::open(&data).unwrap().issue("main").unwrap().encode()
            };
            let pair = d.call(json!({"op":"pair","invite":invite,"device":format!("test-{n}")}));
            (d, json!({"op":"sync","credentials":pair["credentials"]}))
        })
        .collect();
    let sync = |n: usize| devices[n].0.call(devices[n].1.clone());
    let a = &devices[0].0;
    let b = &devices[1].0;
    let old = a.save("A\nB\nC\n", &json!(""));
    assert_eq!(sync(0)["sent"], 1);
    assert_eq!(
        b.call(json!({"op":"watch","credentials":devices[1].1["credentials"]}))["seq"],
        1
    );
    for n in 1..4 {
        sync(n);
        assert_eq!(devices[n].0.read()["text"], old["text"]);
    }
    a.save("AA\nB\nC\n", &old["version"]);
    b.save("A\nB\nCC\n", &old["version"]);
    sync(0);
    sync(1);
    sync(0);
    let merged = a.read();
    assert_eq!(merged["text"], "AA\nB\nCC\n");
    a.save("x\nB\nCC\n", &merged["version"]);
    b.save("y\nB\nCC\n", &merged["version"]);
    sync(0);
    assert_eq!(sync(1)["conflicts"], 1);
    let entry = &b.call(json!({"op":"conflicts"}))[0];
    assert_eq!(entry["remote"], "x\nB\nCC\n");
    assert_eq!(entry["local"], "y\nB\nCC\n");
    b.call(json!({"op":"resolveConflict","id":entry["id"],"choice":"both"}));
    assert_eq!(sync(1)["conflicts"], 0);
    for n in [0, 2, 3] {
        sync(n);
        assert_eq!(
            devices[n]
                .0
                .call(json!({"op":"list"}))
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }
    let path = "記録.md";
    let current = json!({"op":"readCurrent","path":path});
    let version = b.read()["version"].clone();
    b.call(json!({"op":"draft","path":path,"version":version,"text":"草稿"}));
    let details = b.call(json!({"op":"syncDetails"}));
    assert_eq!(details["drafts"], 1);
    assert_eq!(details["pending"], 1);
    assert_eq!(
        details["items"],
        json!([{"path":path,"operation":"update","bytes":6,"reason":"draft"}])
    );
    assert_eq!(sync(1)["sent"], 0);
    let draft = &b.call(json!({"op":"drafts"}))[0];
    b.call(json!({"op":"discard","id":draft["id"]}));
    a.call(json!({"op":"delete","path":path,"version":version}));
    assert_eq!(sync(0)["sent"], 1);
    assert_eq!(sync(1)["conflicts"], 0);
    assert!(b.call(current.clone()).is_null());
    assert!(execute(&b.req(json!({"op":"read","path":path}))).is_err());
    let prior = b.call(json!({"op":"missingNote","path":path}));
    assert_eq!(prior["version"], version);
    b.call(json!({"op":"restoreMissing","path":path,"version":version}));
    assert_eq!(sync(1)["sent"], 1);
    sync(0);
    assert_eq!(a.call(current)["version"], version);

    // Keep the local format, plus both inputs, after a hand-edited merge.
    fs::write(b.root.join(path), "\u{feff}端末\r\n").unwrap();
    a.save("同期先\n", &version);
    sync(0);
    assert_eq!(sync(1)["conflicts"], 1);
    let conflict = &b.call(json!({"op":"conflicts"}))[0];
    assert!(
        conflict["choices"]
            .as_array()
            .unwrap()
            .contains(&json!("manual"))
    );
    b.call(json!({"op":"resolveConflict","id":conflict["id"],"choice":"manual","text":"統合\n"}));
    assert_eq!(
        fs::read_to_string(b.root.join(path)).unwrap(),
        "\u{feff}統合\r\n"
    );
    let history = b.call(json!({"op":"history","path":path}));
    assert_eq!(history[0]["text"], "同期先\n");
    assert_eq!(history[1]["text"], "端末\n");
    let file = "差し替え.md";
    let pending = b.call(json!({"op":"save","path":file,"version":"","text":"送信前の本文"}));
    fs::write(b.root.join(file), "外部で差し替え").unwrap();
    sync(1);
    let history = b.call(json!({"op":"history","path":file}));
    assert_eq!(history[0]["version"], pending["version"]);
    assert_eq!(history[0]["text"], pending["text"]);
    server.abort();
}

#[test]
fn everyday_note_actions_survive_reopen_and_keep_source_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    std::fs::create_dir(&root).unwrap();
    let request = |mut r: serde_json::Value| {
        r["root"] = json!(root);
        r["stateDir"] = json!(tmp.path().join("local"));
        sanukite::execute(&r)
    };
    let daily = json!({"op":"dailyNote", "date":"2028-02-29"});
    assert!(request(json!({"op":"dailyNote","date":"2027-02-29"})).is_err());
    let today = request(daily.clone()).unwrap();
    assert_eq!(today["path"], "2028-02-29.md");
    let saved =
        request(json!({"op":"save","path":today["path"],"text":"朝","version":today["version"]}))
            .unwrap();
    assert_eq!(request(daily).unwrap(), saved);
    let path = "テンプレート/日誌.md";
    let body = "# {{title}}\n{{date}} {{time}}　{{date:YYYY年MM月DD日}} {{unknown}}";
    let template = request(json!({"op":"save","path":path,"text":body,"version":""})).unwrap();
    assert_eq!(
        request(json!({"op":"templateList"})).unwrap(),
        json!([path])
    );
    let expanded = request(json!({"op":"templateText","path":path,"title":"朝{{time}}","date":"2028-02-29","time":"09:45"})).unwrap();
    assert_eq!(
        expanded["text"],
        "# 朝{{time}}\n2028-02-29 09:45　2028年02月29日 {{unknown}}"
    );
    assert_eq!(std::fs::read_to_string(root.join(path)).unwrap(), body);
    assert_eq!(
        request(json!({"op":"setBookmark","path":path,"enabled":true})).unwrap(),
        json!([path])
    );
    request(json!({"op":"rename","path":path,"to":"テンプレート/日記.md","version":template["version"]})).unwrap();
    request(json!({"op":"moveFolder","path":"テンプレート","to":"Templates"})).unwrap();
    assert_eq!(
        request(json!({"op":"bookmarks"})).unwrap(),
        json!(["Templates/日記.md"])
    );
    request(json!({"op":"delete","path":"Templates/日記.md","version":template["version"]}))
        .unwrap();
    assert_eq!(request(json!({"op":"bookmarks"})).unwrap(), json!([]));
}
