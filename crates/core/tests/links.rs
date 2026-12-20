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
