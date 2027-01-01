use sanukite::execute;
use serde_json::{Value, json};
use std::fs;

#[test]
fn resolve_aliases_and_rewrite_only_known_links() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    let private = temp.path().join("state");
    fs::create_dir_all(root.join("folder")).unwrap();
    fs::create_dir_all(root.join("notes")).unwrap();
    let document = "---\naliases: [会議, \"議事, 録\"]\n---\n# 内容\n[[Old Name]]";
    fs::write(root.join("folder/Old Name.md"), document).unwrap();
    let note = "[[Old Name#見出し|別名]] と [[会議]]\n![[folder/Old Name.md]]\n[説明](../folder/Old%20Name.md#題 \"保持\")\n`[[Old Name]]`\n\n    [[Old Name]]\n";
    fs::write(root.join("notes/参照.md"), note).unwrap();
    let request = |mut value: serde_json::Value| {
        value["root"] = json!(root);
        value["stateDir"] = json!(private);
        execute(&value).unwrap()
    };
    request(json!({"op":"index"}));
    for target in [
        "会議",
        "folder/Old Name.md",
        "ファイル.pdf",
        "../x",
        "https://example.org",
        "a//b",
        "#題",
        "view.html",
    ] {
        assert_eq!(
            request(json!({"op":"newLinkPath","target":target})),
            json!({"path":null})
        );
    }
    assert_eq!(
        request(
            json!({"op":"missingLinks","targets":["まだない","まだない#節","https://example.com","絵.png"]})
        ),
        json!(["まだない", "まだない#節"])
    );
    assert_eq!(
        request(json!({"op":"newLinkPath","target":"./予定/v1.2 リリース#概要|公開"})),
        json!({"path":"予定/v1.2 リリース.md"})
    );
    let problem = |path: &str, from: &str| {
        let answer = request(json!({"op":"checkName","path":path,"from":from,"language":"en"}));
        answer.as_str().unwrap_or_default().to_owned()
    };
    for (path, from, text) in [
        ("予定/新しい.md", "", ""),
        ("folder/Old Name.md", "folder/Old Name.md", ""),
        ("folder/Old Name.md", "a.md", "That name is already in use."),
        ("folder", "", "That name is already in use."),
        ("folder/old name.md", "a.md", "That name is already in use."),
        ("何？/a:b.md", "", "A name cannot contain “:”."),
        ("a/.md", "", "Enter a name."),
        ("a..md", "", "A name cannot begin or end with a period."),
        ("con.md", "", "“con” cannot be a name."),
    ] {
        assert_eq!(problem(path, from), text, "{path}");
    }
    let long = format!("{}.md", "a".repeat(300));
    assert_eq!(problem(&long, ""), "This name is too long.");
    assert!(!root.join("予定").exists());
    assert_eq!(
        request(json!({"op":"resolve","target":"議事, 録#題"})),
        json!(["folder/Old Name.md"])
    );
    assert_eq!(
        request(json!({"op":"backlinks","path":"folder/Old Name.md"})),
        json!(["folder/Old Name.md", "notes/参照.md"])
    );
    let preview = request(
        json!({"op":"renamePreview","path":"folder/Old Name.md","to":"archive/New Name.md"}),
    );
    assert_eq!(preview.as_array().unwrap().len(), 2);
    assert_eq!(preview[0]["path"], "archive/New Name.md");
    assert_eq!(
        preview[0]["after"],
        document.replace("[[Old Name]]", "[[New Name]]")
    );
    assert_eq!(
        preview[1]["after"],
        "[[New Name#見出し|別名]] と [[会議]]\n![[archive/New Name.md]]\n[説明](../archive/New%20Name.md#題 \"保持\")\n`[[Old Name]]`\n\n    [[Old Name]]\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("notes/参照.md")).unwrap(),
        note
    );
    assert!(!root.join("archive").exists());
}

#[test]
fn moving_a_note_proposes_relative_links_and_keeps_ambiguous_titles_precise() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    fs::create_dir_all(root.join("旅")).unwrap();
    fs::create_dir_all(root.join("仕事")).unwrap();
    fs::write(root.join("仕事/日記.md"), "").unwrap();
    fs::write(root.join("旅/写真 1.png"), b"image").unwrap();
    fs::write(root.join("旅/宿.md"), "宿").unwrap();
    let body = "---\naliases: [香川]\n---\n# 旅\n[[旅/記録]] [宿](宿.md#詳細) ![写真](写真%201.png \"朝\")\n[外部](https://example.org/) \x60[宿](宿.md)\x60";
    fs::write(root.join("旅/記録.md"), body).unwrap();
    fs::write(root.join("目次.md"), "[[記録#旅|移動]]").unwrap();
    let call = |mut request: serde_json::Value| {
        request["root"] = json!(root);
        request["stateDir"] = json!(temp.path().join("private"));
        execute(&request).unwrap()
    };
    let version = call(json!({"op":"read","path":"旅/記録.md"}))["version"].clone();
    let moved = call(
        json!({"op":"rename","path":"旅/記録.md","version":version,"to":"日記.md","suggestLinks":true}),
    );
    assert_eq!(moved["text"], body);
    assert_eq!(moved["proposals"].as_array().unwrap().len(), 2);
    for proposal in moved["proposals"].as_array().unwrap() {
        call(json!({"op":"approve","id":proposal["id"]}));
    }
    let revised = body
        .replace("旅/記録", "./日記")
        .replace("(宿.md#", "(旅/宿.md#")
        .replace("(写真%20", "(旅/写真%20");
    assert_eq!(fs::read_to_string(root.join("日記.md")).unwrap(), revised);
    assert_eq!(
        fs::read_to_string(root.join("目次.md")).unwrap(),
        "[[./日記#旅|移動]]"
    );
    for (query, expected) in [
        ("日記", "./日記"),
        ("香川", "./日記|香川"),
        ("香川#旅", "./日記#旅"),
    ] {
        let offered = call(json!({"op":"linkCandidates","query":query}));
        assert!(
            offered
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["insert"] == expected)
        );
        assert_eq!(
            call(json!({"op":"resolve","target":expected})),
            json!(["日記.md"])
        );
    }
    let offered = call(json!({"op":"linkCandidates","query":"香川","table":true}));
    assert_eq!(offered[0]["insert"], "./日記\\|香川");
}

#[test]
fn link_candidates_cover_names_aliases_and_headings() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    fs::create_dir_all(root.join("仕事")).unwrap();
    fs::create_dir_all(root.join("私用")).unwrap();
    fs::write(
        root.join("仕事/会議.md"),
        "---\naliases: [定例, ミーティング]\n---\n# 議題\n\n## 決定事項\n\n## 宿題 | 担当\n\n## 決定事項\n",
    )
    .unwrap();
    fs::write(root.join("私用/会議.md"), "# 町内会\n").unwrap();
    fs::write(root.join("会議室の予約.md"), "# 手順\n").unwrap();
    fs::write(root.join("日記.md"), "# 今日\n").unwrap();
    let ask = |mut value: serde_json::Value| {
        value["op"] = json!("linkCandidates");
        value["root"] = json!(root);
        value["stateDir"] = json!(temp.path().join("state"));
        execute(&value).unwrap()
    };
    execute(&json!({"op":"index","root":root,"stateDir":temp.path().join("state")})).unwrap();
    let inserts = |value: serde_json::Value| -> Vec<String> {
        ask(value)
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["insert"].as_str().unwrap().to_owned())
            .collect()
    };
    // Exact titles first; the folder tells same-named notes apart.
    let names = ask(json!({"query":"会議"}));
    assert_eq!(names[0]["insert"], "仕事/会議");
    assert_eq!(names[0]["detail"], "仕事");
    assert_eq!(names[1]["insert"], "私用/会議");
    assert_eq!(names[2]["insert"], "会議室の予約");
    assert_eq!(names[2]["kind"], "note");
    assert_eq!(
        inserts(json!({"query":"ミーティ"})),
        ["仕事/会議|ミーティング"]
    );
    assert_eq!(inserts(json!({"query":"会議","limit":1})), ["仕事/会議"]);
    // Headings of another note; a title with link syntax cannot be a target.
    assert_eq!(
        inserts(json!({"query":"仕事/会議#"})),
        ["仕事/会議#議題", "仕事/会議#決定事項"]
    );
    assert_eq!(
        inserts(json!({"query":"定例#決定"})),
        ["仕事/会議#決定事項"]
    );
    assert_eq!(
        inserts(json!({"query":"会議#"})),
        ["仕事/会議#議題", "仕事/会議#決定事項", "私用/会議#町内会"]
    );
    // Headings of the edited note come from its unsaved text.
    assert_eq!(
        inserts(json!({"query":"#下書","path":"日記.md","text":"# 今日\n## 下書きの見出し\n"})),
        ["#下書きの見出し"]
    );
    assert_eq!(inserts(json!({"query":"#今","path":"日記.md"})), ["#今日"]);
    assert_eq!(inserts(json!({"query":"今日","path":"日記.md"})), ["#今日"]);
    assert!(inserts(json!({"query":"存在しない"})).is_empty());
    let broken = execute(
        &json!({"op":"linkCandidates","query":"a]]b","root":root,"stateDir":temp.path().join("state")}),
    );
    assert!(broken.is_err());
}

#[test]
fn unresolved_short_names_remain_intact_while_relative_links_are_exact() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("vault");
    fs::create_dir_all(root.join("duplicate")).unwrap();
    fs::write(root.join("old.md"), "---\naliases:\n  - 議事録\n---\n").unwrap();
    fs::write(root.join("duplicate/old.md"), "").unwrap();
    fs::write(root.join("notes.md"), "[[old]] [項目](old.md) [[議事録]]").unwrap();
    let preview=execute(&json!({"root":root,"stateDir":tmp.path().join("state"),"op":"renamePreview","path":"old.md","to":"new.md"})).unwrap();
    assert_eq!(preview[0]["after"], "[[old]] [項目](new.md) [[議事録]]");
    let resolved = execute(
        &json!({"root":root,"stateDir":tmp.path().join("state"),"op":"resolve","target":"議事録"}),
    )
    .unwrap();
    assert_eq!(resolved, json!(["old.md"]));
}

#[test]
fn linked_mentions_quote_each_link_and_continue_over_pages() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("vault");
    fs::create_dir_all(root.join("旅")).unwrap();
    fs::write(
        root.join("宿.md"),
        "---\naliases: [旅館]\n---\n[[宿]]に戻る",
    )
    .unwrap();
    let plan = "朝は市場。\n夜は[[宿|海辺の宿]]に泊まる。朝食は[別の話](宿.md#朝食)。\n\n[[旅館]]";
    fs::write(root.join("計画.md"), plan).unwrap();
    fs::write(root.join("旅/記録.md"), "- [前の宿](../宿.md)🥞\n- [[旅]]").unwrap();
    let call = |mut request: serde_json::Value| {
        request["root"] = json!(root);
        request["stateDir"] = json!(temp.path().join("private"));
        execute(&request)
    };
    call(json!({"op":"index"})).unwrap();
    let all = call(json!({"op":"linkedMentions","path":"宿.md"})).unwrap();
    assert_eq!(all["notes"], 2);
    assert_eq!(all["next"], json!(null));
    let items = all["items"].as_array().unwrap();
    let shown: Vec<_> = items
        .iter()
        .map(|hit| {
            (
                hit["path"].as_str().unwrap(),
                hit["snippet"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            ("旅/記録.md", "前の宿🥞"),
            ("計画.md", "夜は海辺の宿に泊まる。"),
            ("計画.md", "朝食は別の話。"),
            ("計画.md", "旅館"),
        ]
    );
    assert_eq!(items[1]["lead"], "夜は");
    assert_eq!(items[1]["name"], "海辺の宿");
    assert_eq!(items[1]["tail"], "に泊まる。");
    let range = |name: &str| items[1][name].as_u64().unwrap() as usize;
    assert_eq!(
        &plan[range("matchStart")..range("matchEnd")],
        items[1]["matchText"].as_str().unwrap()
    );

    let mut paged = vec![];
    let mut cursor = json!(null);
    loop {
        let page =
            call(json!({"op":"linkedMentions","path":"宿.md","limit":1,"cursor":cursor})).unwrap();
        paged.extend(page["items"].as_array().unwrap().clone());
        cursor = page["next"].clone();
        if cursor.is_null() {
            break;
        }
    }
    assert_eq!(paged, *items);
    let other = json!({"op":"linkedMentions","path":"計画.md","cursor":"[\"宿.md\",\"\",null]"});
    assert!(call(other).is_err());

    // A second note with this name makes the short links ambiguous, as it does for backlinks.
    fs::write(root.join("旅/宿.md"), "").unwrap();
    call(json!({"op":"index"})).unwrap();
    let left = call(json!({"op":"linkedMentions","path":"宿.md"})).unwrap();
    let left: Vec<_> = left["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|hit| hit["snippet"].clone())
        .collect();
    assert_eq!(left, ["前の宿🥞", "朝食は別の話。", "旅館"]);
}

#[test]
fn an_attachment_is_renamed_deleted_and_restored_like_a_note() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("vault");
    fs::create_dir(&root).unwrap();
    let state = directory.path().join("state");
    let call = |mut request: Value| {
        request["root"] = json!(root);
        request["stateDir"] = json!(state);
        request["language"] = json!("en");
        execute(&request)
    };
    let picture = b"\x89PNG\r\n\x1a\nsea";
    call(json!({"op":"attach","path":"添付/海.png","base64":STANDARD.encode(picture)})).unwrap();
    call(json!({"op":"attach","path":"他/山.png","base64":STANDARD.encode(b"\x89PNG\r\n\x1a\nhill")}))
        .unwrap();
    for (path, text) in [
        ("短い.md", "![[海.png|300]] と [[海.png]] と ![[山.png]]"),
        ("長い.md", "![[添付/海.png]] ![[./添付/海.png]]"),
        ("日誌/記法.md", "![海](../%E6%B7%BB%E4%BB%98/%E6%B5%B7.png)"),
        ("無関係.md", "海.png"),
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    call(json!({"op":"index"})).unwrap();
    let linking = json!(["日誌/記法.md", "短い.md", "長い.md"]);
    assert_eq!(
        call(json!({"op":"backlinks","path":"添付/海.png"})).unwrap(),
        linking
    );
    let file = call(json!({"op":"attachmentFile","path":"海.png","version":true})).unwrap();
    assert_eq!(file["path"], "添付/海.png");
    let version = file["version"].clone();
    let after = |to: &str| -> Vec<String> {
        let found = call(json!({"op":"renamePreview","path":"添付/海.png","to":to})).unwrap();
        let found = found.as_array().unwrap().iter();
        found
            .map(|n| {
                format!(
                    "{}: {}",
                    n["path"].as_str().unwrap(),
                    n["after"].as_str().unwrap()
                )
            })
            .collect()
    };
    assert_eq!(
        after("絵/波.png"),
        [
            "日誌/記法.md: ![海](../絵/波.png)",
            "短い.md: ![[波.png|300]] と [[波.png]] と ![[山.png]]",
            "長い.md: ![[絵/波.png]] ![[./絵/波.png]]",
        ]
    );
    // The short name goes on where only the folder changes, and grows where it would mean another file.
    assert_eq!(after("海.png").len(), 2);
    assert!(after("絵/山.png")[1].starts_with("短い.md: ![[絵/山.png|300]]"));
    for to in ["絵/波.jpg", "波.md", "他/山.png"] {
        assert!(
            call(json!({"op":"rename","path":"添付/海.png","to":to,"version":version})).is_err()
        );
    }
    let renamed = call(
        json!({"op":"rename","path":"添付/海.png","to":"絵/波.png","version":version,"suggestLinks":true}),
    )
    .unwrap();
    assert_eq!(renamed["path"], "絵/波.png");
    assert_eq!(renamed["version"], version);
    assert_eq!(renamed["proposals"].as_array().unwrap().len(), 3);
    assert_eq!(fs::read(root.join("絵/波.png")).unwrap(), picture);
    assert!(!root.join("添付/海.png").exists());
    let missing = |attachments: bool| {
        call(json!({"op":"missingNotes","includeAttachments":attachments})).unwrap()
    };
    assert_eq!(missing(true), json!([]));
    call(json!({"op":"delete","path":"絵/波.png","version":version})).unwrap();
    assert!(!root.join("絵/波.png").exists());
    assert_eq!(missing(false), json!([]));
    assert_eq!(missing(true), json!(["絵/波.png"]));
    let lost = call(json!({"op":"missingNote","path":"絵/波.png"})).unwrap();
    assert_eq!(
        (&lost["text"], &lost["size"]),
        (&Value::Null, &json!(picture.len()))
    );
    call(json!({"op":"restoreMissing","path":"絵/波.png","version":version})).unwrap();
    assert_eq!(fs::read(root.join("絵/波.png")).unwrap(), picture);
    call(json!({"op":"delete","path":"絵/波.png","version":version})).unwrap();
    call(json!({"op":"eraseMissing","path":"絵/波.png","version":version})).unwrap();
    assert_eq!(missing(true), json!([]));
}
