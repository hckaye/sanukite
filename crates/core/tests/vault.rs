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
fn metadata_keeps_unsupported_fields_comments_and_line_endings() {
    let text = "\u{feff}---\r\ntitle: '日記'  # keep\r\naliases: [朝, \"昼,夜\"]\r\npeople:\r\n  editor: Bob\r\ntags:\r\n  - Abc\r\n  - 会議/来週\r\n---\r\n📌 本文\r\n";
    let fields = execute(&json!({"op":"properties","text":text})).unwrap();
    assert_eq!(fields[0]["value"], "日記");
    assert_eq!(fields[1]["value"], "朝\n昼,夜");
    assert_eq!(fields[2]["editable"], false);
    assert_eq!(fields[3]["value"], "Abc\n会議/来週");
    let edit = |name: &str, original: &str| {
        execute(&json!({"op":"setProperty","text":text,
        "name":name,"originalName":original,"kind":"text","value":"引用: \"午後\""}))
    };
    assert_eq!(
        edit("題名", "title").unwrap()["text"],
        text.replace("title: '日記'  ", "題名: \"引用: \\\"午後\\\"\" ")
    );
    assert!(edit("people", "people").is_err());
    assert!(edit("Tags", "title").is_err());
    assert!(edit("bad\nkey", "title").is_err());
    let remove = execute(
        &json!({"op":"setProperty","text":text,"originalName":"tags","name":"tags","remove":true}),
    )
    .unwrap();
    assert_eq!(
        remove["text"],
        text.replace("tags:\r\n  - Abc\r\n  - 会議/来週\r\n", "")
    );
    let add = |text: &str, kind: &str, value: &str| {
        execute(&json!({"op":"setProperty","text":text,"name":"when","kind":kind,"value":value}))
    };
    assert_eq!(
        add("# Start", "date", "2028-02-29").unwrap()["text"],
        "---\nwhen: 2028-02-29\n---\n# Start"
    );
    for (note, kind, value) in [
        ("", "date", "2027-02-29"),
        ("", "number", "nan"),
        ("", "number", "23\n"),
        ("", "checkbox", "yes"),
        ("---\na: b\n", "text", "?"),
    ] {
        assert!(add(note, kind, value).is_err());
    }
}

#[test]
fn tags_count_distinct_notes_with_children_and_refresh_after_saves() {
    let d = Device::new();
    let source = "---\ntags: [旅/東京, \"#WORK\", 🌻]\n---\n# 見出し\n#旅/東京 #work #次_回 #旅/大阪 #123\n\n    #code\n\n";
    let first = d.save(
        &format!(
            "{}{}{}{}",
            source, "\u{60}#inline\u{60} ", "\\#escape ", "[[記録#参照]]"
        ),
        &json!(""),
    );
    fs::write(
        d.root.join("another.md"),
        "---\ntags:\n  - 旅\n  - work\n---\n#旅/大阪",
    )
    .unwrap();
    d.call(json!({"op":"index"}));
    let list = |q: &str| d.call(json!({"op":"tags","query":q}));
    let tags = list("");
    assert_eq!(tags.as_array().unwrap().len(), 6, "{tags}");
    assert_eq!(
        list("#旅"),
        json!([{"tag":"旅","count":2},{"tag":"旅/大阪","count":2},{"tag":"旅/東京","count":1}])
    );
    assert_eq!(list("work")[0]["count"], 2);
    assert_eq!(list("次")[0]["tag"], "次_回");
    assert_eq!(list("🌻")[0]["count"], 1);
    d.save("no more tags", &first["version"]);
    assert_eq!(
        list("旅"),
        json!([{"tag":"旅","count":1},{"tag":"旅/大阪","count":1}])
    );
    assert_eq!(list("🌻"), json!([]));
}

#[test]
fn graph_uses_unambiguous_links_and_never_presents_stale_edges() {
    let d = Device::new();
    fs::create_dir(d.root.join("other")).unwrap();
    for (path, body) in [
        ("A.md", "[[B]] [[B#見出し]] [[同名]] [[A]] [[未作成]]"),
        ("標題.md", "---\naliases: [B]\n---\n[C](C.md)"),
        ("C.md", "[[A]]"),
        ("同名.md", ""),
        ("other/同名.md", "[A](../A.md)"),
        ("D.md", "[[C]]"),
    ] {
        fs::write(d.root.join(path), body).unwrap();
    }
    d.call(json!({"op":"index"}));
    let whole = d.call(json!({"op":"graph"}));
    assert_eq!(whole["nodes"].as_array().unwrap().len(), 6);
    assert_eq!(whole["edges"].as_array().unwrap().len(), 5);
    let near = d.call(json!({"op":"graph","path":"A.md"}));
    assert_eq!(near["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(near["nodes"][0]["path"], "A.md");
    assert_eq!(near["nodes"][0]["x"], 0.5);
    assert_eq!(near["nodes"][0]["degree"], 3);
    for node in near["nodes"].as_array().unwrap() {
        for axis in ["x", "y"] {
            assert!((0.0..=1.0).contains(&node[axis].as_f64().unwrap()));
        }
    }
    let limited = d.call(json!({"op":"graph","limit":2,"path":"A.md","depth":2}));
    assert_eq!(limited["truncated"], true);
    assert_eq!(limited["nodes"].as_array().unwrap().len(), 2);
    let filtered = d.call(json!({"op":"graph","query":"同名","orphans":false}));
    assert_eq!(filtered["nodes"].as_array().unwrap().len(), 1);
    assert_eq!(filtered["nodes"][0]["path"], "other/同名.md");
    fs::remove_file(d.root.join("C.md")).unwrap();
    d.call(json!({"op":"index"}));
    let after = d.call(json!({"op":"graph","orphans":false}));
    assert_eq!(after["edges"].as_array().unwrap().len(), 2);
    assert_eq!(after["nodes"].as_array().unwrap().len(), 3);
}

#[test]
fn structured_search_matches_terms_in_context_and_reports_original_byte_ranges() {
    let d = Device::new();
    fs::create_dir_all(d.root.join("仕事")).unwrap();
    let note = "---\ntags: [東京/仕事]\nstatus: Draft\npriority: 3\nowner:\n---\n# ページ\n🟠 発売 日\nBlue\n\n- [ ] Call 山田\n- [x] mail 田中\n\n## その後\n進行中 #作業\n\n~~~\n- [ ] 偽タスク\n#偽タグ\n~~~\n";
    fs::write(d.root.join("仕事/予定.md"), note).unwrap();
    fs::write(d.root.join("予定.md"), "- [x] Call everyone #東京\n").unwrap();
    d.call(json!({"op":"index"}));
    let find = |query: &str| d.call(json!({"op":"search","query":query}));
    for (query, hit) in [
        ("tag:#東京 -task-done:call", "東京/仕事"),
        ("path:仕事/ file:予定 task-todo:(mail OR call)", "Call"),
        ("tag:作業", "#作業"),
        (
            "[status:Draft OR Published] [priority:>=3] [owner:null]",
            "Draft",
        ),
        ("content:\"発売 日\" -file:other", "発売 日"),
        ("発売 日", "発売 日"),
        ("section:(発売 Blue)", "発売"),
        ("task-done:/田./", "田中"),
        ("task:山田", "山田"),
        ("task-todo:call", "Call"),
        ("task-done:MAIL", "mail"),
        ("content:blue -task-done:call", "Blue"),
        ("line:(発売 日)", "発売"),
        ("発売 進行中", "発売"),
        ("blue", "Blue"),
    ] {
        let rows = find(query);
        assert_eq!(rows.as_array().unwrap().len(), 1, "{query}: {rows}");
        let first = &rows[0];
        assert_eq!(first["path"], "仕事/予定.md");
        let (start, end) = (
            first["matchStart"].as_u64().unwrap() as usize,
            first["matchEnd"].as_u64().unwrap() as usize,
        );
        assert_eq!(&note[start..end], hit, "{query}");
        assert_eq!(first["matchText"], hit);
    }
    for query in [
        "line:(発売 Blue)",
        "task:偽タスク",
        "tag:東京/私用",
        "tag:偽タグ",
        "[priority:<3]",
        "task-done:山田",
        "section:(発売 進行中)",
    ] {
        assert_eq!(find(query), json!([]), "{query}");
    }
    let first = d.call(json!({"op":"searchPage","query":"tag:#東京","limit":1}));
    let next =
        d.call(json!({"op":"searchPage","query":"tag:#東京","limit":1,"cursor":first["next"]}));
    assert_eq!(next["next"], Value::Null);
    assert_ne!(first["items"][0]["path"], next["items"][0]["path"]);
    assert!(execute(&d.req(json!({"op":"search","query":"/[invalid/"}))).is_err());
}

#[test]
fn vault_export_keeps_original_bytes_and_existing_folders_private() {
    let d = Device::new();
    let target = tempdir().unwrap();
    let text = "\u{FEFF}# 旅行\r\n";
    fs::create_dir_all(d.root.join("写真/空")).unwrap();
    fs::write(d.root.join("メモ.md"), text).unwrap();
    fs::write(d.root.join("写真/画像.png"), [0, 1, 255]).unwrap();
    fs::write(d.root.join("地図.canvas"), "{}").unwrap();
    fs::create_dir(d.root.join(".private")).unwrap();
    fs::write(d.root.join(".private/token"), "secret").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(d.root.join(".private"), d.root.join("linked")).unwrap();
    let export =
        |dir: &std::path::Path| execute(&d.req(json!({"op":"exportVault","directory":dir})));
    assert!(export(&d.root).is_err());
    assert!(export(&d.root.join("写真")).is_err());
    let report = export(target.path()).unwrap();
    assert_eq!(report["files"], 3);
    let output = target.path().join(report["folder"].as_str().unwrap());
    assert_eq!(fs::read(output.join("メモ.md")).unwrap(), text.as_bytes());
    assert!(output.join("写真/空").is_dir());
    assert_eq!(fs::read(output.join("写真/画像.png")).unwrap(), [0, 1, 255]);
    assert!(!output.join(".private").exists());
    assert!(!output.join("linked").exists());
    assert_ne!(report["folder"], export(target.path()).unwrap()["folder"]);
}

#[test]
fn per_vault_daily_templates_follow_moves_and_apply_once() {
    let d = Device::new();
    let other = Device::new();
    fs::create_dir(d.root.join("記録")).unwrap();
    fs::create_dir(d.root.join("例")).unwrap();
    let template = d.call(json!({"op":"save","path":"例/朝.md","version":"",
        "text":"# {{title}}\n{{date}} {{time}}\n- [ ] "}));
    let settings = json!({"op":"setNoteOptions","dailyFolder":"記録","templateFolder":"例","dailyTemplate":"例/朝.md","dateFormat":"YYYY/MM/YYYY-MM-DD"});
    d.call(settings.clone());
    assert_eq!(d.call(json!({"op":"templateList"})), json!(["例/朝.md"]));
    let daily = json!({"op":"dailyNote","date":"2028-02-29","time":"06:34"});
    let today = d.call(daily.clone());
    assert_eq!(today["path"], "記録/2028/02/2028-02-29.md");
    assert_eq!(today["text"], "# 2028-02-29\n2028-02-29 06:34\n- [ ] ");
    assert_eq!(other.call(daily.clone())["path"], "2028-02-29.md");
    let mut invalid = settings;
    invalid["dateFormat"] = json!("../date");
    invalid["dailyFolder"] = json!("");
    assert!(execute(&d.req(invalid)).is_err());
    d.call(
        json!({"op":"rename","path":"例/朝.md","version":template["version"],"to":"例/日報.md"}),
    );
    d.call(json!({"op":"moveFolder","path":"例","to":"雛形"}));
    let options = d.call(json!({"op":"noteOptions"}));
    assert_eq!(options["dailyTemplate"], "雛形/日報.md");
    assert_eq!(options["templateFolder"], "雛形");
    assert_eq!(options["dailyFolder"], "記録");
    fs::remove_file(d.root.join("雛形/日報.md")).unwrap();
    assert_eq!(d.call(daily), today);
    let tomorrow = json!({"op":"dailyNote","date":"2028-03-01","time":"08:00"});
    assert!(execute(&d.req(tomorrow)).is_err());
    assert!(!d.root.join("記録/2028/03/2028-03-01.md").exists());
    // The template is gone. That does not hold back the other choices.
    let mut next = options;
    next["op"] = json!("setNoteOptions");
    next["dateFormat"] = json!("YYYY-MM-DD");
    assert_eq!(d.call(next.clone())["dateFormat"], "YYYY-MM-DD");
    next["dailyFolder"] = json!("ない");
    assert!(execute(&d.req(next)).is_err());
}

#[test]
fn unlinked_mentions_skip_markup_and_self_and_page_over_aliases() {
    let d = Device::new();
    let files = [
        ("駅前.md", "---\naliases: [Central, 都心]\n---\n駅前"),
        ("A.md", "🌸 [[駅前]] [都心](https://example.org) 駅前へ"),
        ("B.md", "Centralized decentralized CENTRAL."),
        (
            "C.md",
            "---\ntitle: 駅前\n---\n`都心` [[駅前|Central]] ![[駅前]]\n\n~~~\n駅前\n~~~",
        ),
        ("D.md", "市内から都心へ"),
        ("Lake.md", "---\naliases: [青い湖]\n---\n"),
        ("E.md", "青い湖"),
    ];
    for (path, text) in files {
        fs::write(d.root.join(path), text).unwrap();
    }
    d.call(json!({"op":"index"}));
    let mut cursor = Value::Null;
    let mut found = Vec::new();
    loop {
        let page = d.call(json!({"op":"mentions","path":"駅前.md","limit":1,"cursor":cursor}));
        let item = &page["items"][0];
        let path = item["path"].as_str().unwrap();
        let text = fs::read_to_string(d.root.join(path)).unwrap();
        let at = item["matchStart"].as_u64().unwrap() as usize;
        let end = item["matchEnd"].as_u64().unwrap() as usize;
        assert_eq!(&text[at..end], item["matchText"].as_str().unwrap());
        assert_eq!(at, text.rfind(&text[at..end]).unwrap());
        found.push((path.to_string(), text[at..end].to_string()));
        cursor = page["next"].clone();
        if cursor.is_null() {
            break;
        }
        assert!(found.len() < 4);
    }
    found.sort();
    assert_eq!(
        found,
        [
            ("A.md".into(), "駅前".into()),
            ("B.md".into(), "CENTRAL".into()),
            ("D.md".into(), "都心".into())
        ]
    );
    let indexed = d.call(json!({"op":"mentions","path":"Lake.md"}));
    assert_eq!(indexed["items"][0]["path"], "E.md");
}

#[test]
fn note_embeds_return_only_unambiguous_live_notes_and_the_requested_section() {
    let d = Device::new();
    fs::create_dir_all(d.root.join("other")).unwrap();
    for path in ["A.md", "other/A.md", "self.md", "gone.md"] {
        fs::write(d.root.join(path), "skip").unwrap();
    }
    let source = "---\naliases: [山]\n---\n# 頂上\n1\n## 小見出し\n![[self]]\n# 下山\n散歩 ^walk\n";
    fs::write(d.root.join("B.md"), source).unwrap();
    fs::write(d.root.join("long.md"), "🌸".repeat(4097)).unwrap();
    d.call(json!({"op":"index"}));
    fs::remove_file(d.root.join("gone.md")).unwrap();
    let result=d.call(json!({"op":"noteEmbeds","path":"self.md","targets":["A","self","山#頂上","B#無し","gone","B#^walk","B","long"]}));
    assert_eq!(result.as_array().unwrap().len(), 4);
    assert_eq!(
        result[0],
        json!({"target":"山#頂上","path":"B.md","text":"# 頂上\n1\n## 小見出し\n![[self]]","truncated":false})
    );
    assert_eq!(result[1]["text"], "散歩");
    assert_eq!(
        result[2]["text"],
        source.split("---\n").last().unwrap().trim()
    );
    assert_eq!(result[3]["text"], "🌸".repeat(4096));
    assert_eq!(result[3]["truncated"], true);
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
    big.set_len(24 * 1024 * 1024 + 1).unwrap();
    assert!(read("large.jpg").is_err());
}

#[test]
fn another_attachment_of_the_same_name_gets_a_number() {
    use base64::Engine;
    let d = Device::new();
    let attach = |bytes: &[u8]| {
        let body = base64::engine::general_purpose::STANDARD.encode(bytes);
        let request = json!({"op":"attach","path":"添付/写真.png","base64":body,"number":true});
        d.call(request)["path"].as_str().unwrap().to_owned()
    };
    assert_eq!(attach(b"one"), "添付/写真.png");
    assert_eq!(attach(b"two"), "添付/写真 2.png");
    assert_eq!(attach(b"one"), "添付/写真.png");
    assert_eq!(attach(b"two"), "添付/写真 2.png");
    let taken = json!({"op":"attach","path":"添付/写真.png","base64":"dHdv"});
    assert!(execute(&d.req(taken)).is_err());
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
    let background = |n: usize| {
        let mut request = devices[n].1.clone();
        request["background"] = json!(true);
        request["syncId"] = json!(uuid::Uuid::new_v4().to_string());
        execute(&devices[n].0.req(request))
    };
    let a = &devices[0].0;
    let b = &devices[1].0;
    let old = a.save("A\nB\nC\n", &json!(""));
    let mut expired = devices[0].1.clone();
    expired["deadlineMs"] = json!(1);
    assert!(execute(&a.req(expired)).is_err());
    assert_eq!(a.call(json!({"op":"status"}))["pending"], 1);
    assert_eq!(background(0).unwrap()["sent"], 1);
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
    assert_eq!(background(1).unwrap()["deferred"], true);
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
    assert_eq!(background(1).unwrap()["deferred"], true);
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
    let blocked = background(0).unwrap();
    assert_eq!(blocked["deferred"], true);
    assert_eq!(blocked["pendingDeletes"], 1);
    assert_eq!(sync(0)["sent"], 1);
    assert!(background(1).is_err());
    assert_eq!(b.read()["version"], version);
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
    request(
        json!({"op":"restoreMissing","path":"Templates/日記.md","version":template["version"]}),
    )
    .unwrap();
    assert_eq!(
        request(json!({"op":"bookmarks"})).unwrap(),
        json!(["Templates/日記.md"])
    );
}

#[test]
fn a_new_note_gets_its_name_from_the_first_line_once() {
    let one = Device::new();
    let place = "仕事/新しいノート.md";
    let new = |text: &str, finished: bool| {
        one.call(json!({"op":"saveNew","path":place,"text":text,"finished":finished}))
    };
    let drafts = || one.call(json!({"op":"drafts"})).as_array().unwrap().len();
    one.call(json!({"op":"createFolder","path":"仕事"}));
    // The text is safe before the first line is finished, and there is no file yet.
    let waiting = new("# 会議", false);
    assert_eq!(
        (&waiting["path"], &waiting["version"]),
        (&json!(place), &json!(""))
    );
    assert_eq!(drafts(), 1);
    assert_eq!(one.call(json!({"op":"list"})), json!([]));
    let saved = new("# 会議メモ\n", false);
    assert_eq!(saved["path"], "仕事/会議メモ.md");
    assert_eq!(saved["text"], "# 会議メモ\n");
    assert_eq!(drafts(), 0);
    // A later first line renames nothing.
    let later = one.call(json!({"op":"save","path":"仕事/会議メモ.md","version":saved["version"],"text":"# 別の題\n"}));
    assert_eq!(later["path"], "仕事/会議メモ.md");
    // Leaving the note finishes a line without a line break.
    assert_eq!(new("会議メモ", true)["path"], "仕事/会議メモ 2.md");
    let unnamed = new("- [ ] ", true);
    assert!(["仕事/無題.md", "仕事/Untitled.md"].contains(&unnamed["path"].as_str().unwrap()));
    // An empty note leaves neither a file nor a draft.
    new("消す", false);
    // The note that is being written is no draft to review.
    assert_eq!(one.call(json!({"op":"status"}))["drafts"], 0);
    assert_eq!(new(" \n", true)["version"], "");
    assert_eq!(drafts(), 0);
    assert_eq!(one.call(json!({"op":"list"})).as_array().unwrap().len(), 3);
    // A name in another folder, or an alias, keeps its short links.
    one.call(json!({"op":"save","path":"旅.md","version":"","text":"---\naliases: [Trip]\n---\n"}));
    one.call(json!({"op":"index"}));
    assert_eq!(new("旅\n", false)["path"], "仕事/旅 2.md");
    assert_eq!(new("trip\n", false)["path"], "仕事/trip 2.md");
    // An unresolved draft of the same name is not touched.
    one.call(json!({"op":"draft","path":"仕事/案.md","version":"","text":"前の案"}));
    assert_eq!(new("案\n", false)["path"], "仕事/案 2.md");
    assert_eq!(drafts(), 1);
    // A system that ignores case sees one name.
    fs::write(one.root.join("仕事/Plan.md"), "").unwrap();
    assert_eq!(new("plan\n", false)["path"], "仕事/plan 2.md");
    assert_eq!(new("CON\n", false)["path"], "仕事/CON 2.md");
}

#[test]
fn an_unnamed_note_of_an_app_that_ended_gets_its_name_later() {
    let one = Device::new();
    let state = one.state.clone();
    let place =
        json!({"op":"saveNew","path":"新しいノート.md","text":"途中の一行","finished":false});
    one.call(place);
    let find = || {
        let mut found = vec![state.clone()];
        while let Some(at) = found.pop() {
            for entry in fs::read_dir(at).unwrap().flatten() {
                match entry.path() {
                    path if path.is_dir() => found.push(path),
                    path if path.ends_with("state.sqlite") => return path,
                    _ => (),
                }
            }
        }
        unreachable!()
    };
    let db = rusqlite::Connection::open(find()).unwrap();
    let age = "UPDATE drafts SET id='new-0000000000001-' || id";
    db.execute(age, []).unwrap();
    // This app still has the note open.
    assert_eq!(one.call(json!({"op":"list"})), json!([]));
    db.execute("UPDATE drafts SET path='前の.md'", []).unwrap();
    assert_eq!(one.call(json!({"op":"list"})), json!(["途中の一行.md"]));
    assert_eq!(one.call(json!({"op":"drafts"})), json!([]));
}

#[test]
fn a_note_that_cannot_be_written_leaves_no_drafts_behind() {
    let temp = tempfile::tempdir().unwrap();
    let call = |mut r: Value| {
        r["root"] = json!(temp.path().join("vault"));
        r["stateDir"] = json!(temp.path().join("state"));
        execute(&r)
    };
    fs::create_dir(temp.path().join("vault")).unwrap();
    // No system can store a name of this length.
    let path = format!("{}.md", "a".repeat(300));
    for _ in 0..3 {
        let problem = call(json!({"op":"save","path":path,"version":"","text":"x"})).unwrap_err();
        assert!(!problem.to_string().contains("os error"), "{problem}");
    }
    assert_eq!(call(json!({"op":"drafts"})).unwrap(), json!([]));
    assert_eq!(fs::read_dir(temp.path().join("vault")).unwrap().count(), 0);
}

#[test]
fn an_attachment_gets_a_name_that_a_link_can_hold() {
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("vault")).unwrap();
    for (given, kept) in [
        ("添付/Screenshot #3.png", "添付/Screenshot 3.png"),
        ("図 [下書き]|1.png", "図 下書き 1.png"),
        ("二つ  の空白.png", "二つ  の空白.png"),
    ] {
        let saved = execute(
            &json!({"op":"attach","path":given,"base64":"AA==","number":true,
            "root":temp.path().join("vault"),"stateDir":temp.path().join("state")}),
        );
        assert_eq!(saved.unwrap()["path"], kept);
    }
}

#[test]
fn a_tag_that_is_typed_offers_those_that_it_can_become() {
    let d = Device::new();
    fs::write(
        d.root.join("家.md"),
        "#home/garden #home/kitchen #homework #買い物",
    )
    .unwrap();
    fs::write(d.root.join("庭.md"), "#home/garden #work #home").unwrap();
    fs::write(d.root.join("今.md"), "買う #ho と #買").unwrap();
    d.call(json!({"op":"index"}));
    let ask = |line: &str| {
        let found = d.call(json!({"op":"tagCandidates","line":line,"path":"今.md"}));
        let tags = found["tags"].as_array().unwrap().iter();
        let tags: Vec<_> = tags
            .map(|tag| tag["tag"].as_str().unwrap().to_owned())
            .collect();
        (found["typed"].as_str().unwrap().to_owned(), tags.join(" "))
    };
    let found = |typed: &str, tags: &str| (typed.to_owned(), tags.to_owned());
    assert_eq!(
        ask("買う #ho"),
        found("ho", "home home/garden homework home/kitchen")
    );
    assert_eq!(ask("- #HOMEW"), found("HOMEW", "homework"));
    assert_eq!(ask("（#買"), found("買", "買い物"));
    assert_eq!(ask("#home/"), found("home/", "home/garden home/kitchen"));
    assert_eq!(ask("#gar"), found("gar", "home/garden"));
    // The saved copy can hold letters that are gone from the text again.
    d.save("#projectt", &json!(""));
    let own = |line: &str, text: &str| {
        let request = json!({"op":"tagCandidates","line":line,"path":"記録.md","text":text});
        d.call(request)["tags"].clone()
    };
    assert_eq!(own("#project", "#project"), json!([]));
    let text = "#projectt\n\n#project";
    assert_eq!(own("#project", text), json!([{"tag":"projectt","count":1}]));
    assert_eq!(own("#project", "#projectt #project\n#project"), json!([]));
    for line in [
        "#home", "#", "## ho", "x#ho", "[a](#ho", "a #ho ", "#1", "ho",
    ] {
        assert_eq!(ask(line), found("", ""), "{line}");
    }
}

#[test]
fn what_someone_asks_for_waits_for_a_sync_that_runs() {
    let d = Device::new();
    fs::create_dir(d.root.join("古い")).unwrap();
    d.save("本文", &json!(""));
    fn find(folder: &std::path::Path) -> Option<std::path::PathBuf> {
        fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
            let path = entry.path();
            if path.is_dir() {
                return find(&path);
            }
            (path.extension()? == "sqlite").then(|| path.with_file_name("sync.lock"))
        })
    }
    let held = fs::File::create(find(&d.state).unwrap()).unwrap();
    held.lock().unwrap();
    let failed: Value =
        serde_json::from_str(&sanukite::call(d.req(json!({"op":"sync"})).to_string())).unwrap();
    assert_eq!(failed["code"], "temporary", "{failed}");
    let wait = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        drop(held);
    });
    let start = std::time::Instant::now();
    d.call(json!({"op":"moveFolder","path":"古い","to":"新しい"}));
    assert!(start.elapsed().as_millis() >= 250);
    wait.join().unwrap();
}
