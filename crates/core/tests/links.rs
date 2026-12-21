use sanukite::execute;
use serde_json::json;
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
    assert_eq!(preview.as_array().unwrap().len(), 1);
    assert_eq!(
        preview[0]["after"],
        "[[New Name#見出し|別名]] と [[会議]]\n![[archive/New Name.md]]\n[説明](../archive/New%20Name.md#題 \"保持\")\n`[[Old Name]]`\n\n    [[Old Name]]\n"
    );
    assert_eq!(
        fs::read_to_string(root.join("notes/参照.md")).unwrap(),
        note
    );
    assert!(!root.join("archive").exists());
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
