use base64::Engine;
use sanukite::execute;
use serde_json::{Value, json};
use sha2::Digest;
use std::{collections::BTreeMap, fs, path::PathBuf};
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
    fn ask(&self, mut r: Value) -> anyhow::Result<Value> {
        r["root"] = json!(self.root);
        r["stateDir"] = json!(self.state);
        execute(&r)
    }
    fn call(&self, r: Value) -> Value {
        self.ask(r).unwrap()
    }
    fn write(&self, path: &str, bytes: &[u8]) {
        let file = self.root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }
    fn asset(&self, session: &Value, path: &str) -> anyhow::Result<(String, Vec<u8>, String)> {
        let data = self.ask(json!({"op":"appAsset","session":session,"path":path}))?;
        Ok((
            data["type"].as_str().unwrap().to_owned(),
            base64::engine::general_purpose::STANDARD
                .decode(data["base64"].as_str().unwrap())
                .unwrap(),
            data["policy"].as_str().unwrap().to_owned(),
        ))
    }
    // Every file below the Vault with its bytes and modification time.
    fn disk(&self) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
        walkdir::WalkDir::new(&self.root)
            .into_iter()
            .map(Result::unwrap)
            .filter(|e| e.file_type().is_file())
            .map(|e| {
                let stamp = e.metadata().unwrap().modified().unwrap();
                (e.path().to_owned(), (fs::read(e.path()).unwrap(), stamp))
            })
            .collect()
    }
    fn shelf(&self) {
        self.write(
            "読書/本棚/index.html",
            "\u{feff}<!doctype html>\r\n<meta charset=\"utf-8\">\r\n<link rel=\"stylesheet\" href=\"style.css\">\r\n<h1>本棚 📚</h1>\r\n<img src=\"./絵/表紙.png\" alt=\"表紙\">\r\n<a href=\"https://example.com/\">外部</a>\r\n<a href=\"../読書記録.md\">記録</a>\r\n<script type=\"module\" src=\"main.js\"></script>\r\n".as_bytes(),
        );
        self.write(
            "読書/本棚/main.js",
            "import { cards } from './lib/cards.mjs';\nfetch('data.json');\ncards();\n".as_bytes(),
        );
        self.write(
            "読書/本棚/lib/cards.mjs",
            b"export const cards = () => import('../later.js');\n",
        );
        self.write(
            "読書/本棚/style.css",
            b"@import \"base.css\";\nbody { background: url(../../outside.png) }\n",
        );
        self.write(
            "読書/本棚/base.css",
            "h1::after { content: '読' }\n".as_bytes(),
        );
        self.write("読書/本棚/data.json", "{\"題\":\"坊っちゃん\"}".as_bytes());
        self.write("読書/本棚/絵/表紙.png", b"\x89PNG\r\n\x1a\n0000");
        self.write("読書/本棚/unlisted.js", b"alert('not referenced')\n");
        self.write("outside.png", b"\x89PNG\r\n\x1a\n1111");
        self.write(
            "読書/読書記録.md",
            "# 読書記録\n- [ ] 坊っちゃん\n- [x] 草枕\n".as_bytes(),
        );
    }
}

fn names(list: &Value) -> Vec<&str> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|item| item["path"].as_str().unwrap())
        .collect()
}

#[test]
fn opening_a_page_serves_a_fixed_snapshot_and_changes_nothing() {
    let d = Device::new();
    d.shelf();
    let before = d.disk();
    let app = d.call(json!({"op":"appOpen","path":"読書/本棚/index.html"}));
    assert_eq!(app["start"], "index.html");
    assert_eq!(
        names(&app["files"]),
        [
            "base.css",
            "data.json",
            "index.html",
            "lib/cards.mjs",
            "main.js",
            "style.css",
            "絵/表紙.png"
        ]
    );
    assert_eq!(app["missing"], json!(["later.js"]));
    // A parent folder, another site and a note are outside this app.
    assert_eq!(
        app["blocked"],
        json!([
            "../../outside.png",
            "../読書記録.md",
            "https://example.com/"
        ])
    );
    assert_eq!(app["scripts"], true);
    assert_eq!(app["granted"], false);
    let session = &app["session"];

    let (kind, page, policy) = d.asset(session, "/index.html").unwrap();
    assert_eq!(kind, "text/html; charset=utf-8");
    assert_eq!(page, fs::read(d.root.join("読書/本棚/index.html")).unwrap());
    assert!(policy.contains("script-src 'none'") && policy.contains("default-src 'none'"));
    assert!(!policy.contains("connect-src"));
    let (kind, picture, _) = d
        .asset(session, "/%E7%B5%B5/%E8%A1%A8%E7%B4%99.png")
        .unwrap();
    assert_eq!((kind.as_str(), picture.len()), ("image/png", 12));
    assert_eq!(
        d.asset(session, "lib/cards.mjs").unwrap().0,
        "text/javascript; charset=utf-8"
    );
    for outside in [
        "unlisted.js",
        "../読書記録.md",
        "/../../outside.png",
        "later.js",
        "%2e%2e/%2e%2e/outside.png",
    ] {
        assert!(d.asset(session, outside).is_err(), "{outside}");
    }

    // The snapshot does not follow later edits. Status reports that the code changed.
    d.write("読書/本棚/base.css", b"h1 { color: red }\n");
    assert_eq!(
        d.asset(session, "base.css").unwrap().1,
        "h1::after { content: '読' }\n".as_bytes()
    );
    let status = d.call(json!({"op":"appStatus","session":session}));
    assert_eq!(status, json!({"current":false,"granted":false}));
    d.write(
        "読書/本棚/base.css",
        "h1::after { content: '読' }\n".as_bytes(),
    );
    assert_eq!(
        d.call(json!({"op":"appStatus","session":session}))["current"],
        true
    );

    // A session of one Vault is unknown to another, and gone after closing.
    let other = Device::new();
    assert!(other.asset(session, "index.html").is_err());
    d.call(json!({"op":"appClose","session":session}));
    assert!(d.asset(session, "index.html").is_err());

    let mut after = d.disk();
    // The file rewritten above keeps its bytes; only its timestamp may differ.
    let rewritten = d.root.join("読書/本棚/base.css");
    assert_eq!(before[&rewritten].0, after.remove(&rewritten).unwrap().0);
    let mut expected = before.clone();
    expected.remove(&rewritten);
    assert_eq!(expected, after);
    // Sources are neither notes nor attachments, so they never enter the sync log.
    assert_eq!(
        d.call(json!({"op":"list","includeAttachments":true})),
        json!(["outside.png", "読書/本棚/絵/表紙.png", "読書/読書記録.md"])
    );
    assert_eq!(d.call(json!({"op":"status"}))["pending"], 0);
}

#[test]
fn only_html_inside_the_vault_opens_and_size_is_bounded() {
    let d = Device::new();
    d.shelf();
    for path in [
        "読書/本棚/main.js",
        "読書/読書記録.md",
        "読書/本棚/なし.html",
        "../outside.html",
        "読書/本棚/.hidden.html",
        "C:/Windows/win.html",
    ] {
        assert!(
            d.ask(json!({"op":"appOpen","path":path})).is_err(),
            "{path}"
        );
    }
    // A page without any script needs no grant and reports none.
    d.write("静的.html", "<h1>静的</h1><p onclick>text</p>".as_bytes());
    let plain = d.call(json!({"op":"appOpen","path":"静的.html"}));
    assert_eq!(
        (&plain["scripts"], &plain["granted"]),
        (&json!(false), &json!(false))
    );
    d.write("動的.html", b"<button onclick=\"go()\">run</button>");
    assert_eq!(
        d.call(json!({"op":"appOpen","path":"動的.html"}))["scripts"],
        true
    );

    let mut page = String::new();
    for i in 0..70 {
        d.write(&format!("多数/s{i}.css"), b"a{}");
        page.push_str(&format!("<link rel=stylesheet href=s{i}.css>"));
    }
    d.write("多数/index.html", page.as_bytes());
    assert!(
        d.ask(json!({"op":"appOpen","path":"多数/index.html"}))
            .is_err()
    );
    d.write("大/index.html", &vec![b' '; 1024 * 1024 + 1]);
    assert!(
        d.ask(json!({"op":"appOpen","path":"大/index.html"}))
            .is_err()
    );
    d.write("文字/index.html", b"<p>\xff\xfe</p>");
    assert!(
        d.ask(json!({"op":"appOpen","path":"文字/index.html"}))
            .is_err()
    );
}

#[test]
fn sources_keep_their_bytes_and_check_versions() {
    let d = Device::new();
    d.shelf();
    assert_eq!(
        d.call(json!({"op":"sourceList"})),
        json!([
            "読書/本棚/base.css",
            "読書/本棚/data.json",
            "読書/本棚/index.html",
            "読書/本棚/lib/cards.mjs",
            "読書/本棚/main.js",
            "読書/本棚/style.css",
            "読書/本棚/unlisted.js"
        ])
    );
    let path = "読書/本棚/index.html";
    let original = fs::read(d.root.join(path)).unwrap();
    let page = d.call(json!({"op":"sourceRead","path":path}));
    let text = page["text"].as_str().unwrap();
    assert!(text.starts_with("<!doctype html>\n") && !text.contains('\r'));
    // Saving the text that was read restores the same bytes, with BOM and CRLF.
    let same = d.call(json!({"op":"sourceSave","path":path,"version":page["version"],"text":text}));
    assert_eq!(same["version"], page["version"]);
    assert_eq!(fs::read(d.root.join(path)).unwrap(), original);

    let edited = text.replace("本棚 📚", "本棚 📚 改");
    let saved =
        d.call(json!({"op":"sourceSave","path":path,"version":page["version"],"text":edited}));
    let bytes = fs::read(d.root.join(path)).unwrap();
    assert!(bytes.starts_with(b"\xef\xbb\xbf<!doctype html>\r\n"));
    assert!(
        String::from_utf8(bytes)
            .unwrap()
            .contains("本棚 📚 改</h1>\r\n")
    );
    assert_ne!(saved["version"], page["version"]);
    // A stale editor cannot overwrite the newer file.
    assert!(
        d.ask(json!({"op":"sourceSave","path":path,"version":page["version"],"text":"old"}))
            .is_err()
    );
    assert_eq!(
        d.call(json!({"op":"sourceRead","path":path}))["text"],
        json!(edited)
    );
    assert_eq!(
        d.call(json!({"op":"history","path":path}))[0]["text"],
        json!(text)
    );

    let created = d.call(
        json!({"op":"sourceSave","path":"新規/page.html","version":"","text":"<p>新規</p>\n"}),
    );
    assert_eq!(
        fs::read(d.root.join("新規/page.html")).unwrap(),
        "<p>新規</p>\n".as_bytes()
    );
    assert!(
        d.ask(json!({"op":"sourceSave","path":"新規/page.html","version":"","text":"again"}))
            .is_err()
    );
    assert_eq!(created["path"], "新規/page.html");
    // A save that ended before the rename leaves a file whose name is made from the name of
    // the source. The next save of that source takes its place and leaves nothing.
    let left = d.root.join("新規").join(format!(
        ".sanukite-{:x}.tmp",
        sha2::Sha256::digest("page.html")
    ));
    fs::write(&left, "half").unwrap();
    d.call(json!({"op":"sourceSave","path":"新規/page.html","version":created["version"],"text":"<p>次</p>\n"}));
    assert_eq!(
        fs::read(d.root.join("新規/page.html")).unwrap(),
        "<p>次</p>\n".as_bytes()
    );
    assert_eq!(fs::read_dir(d.root.join("新規")).unwrap().count(), 1);
    for path in [
        "読書/読書記録.md",
        "outside.png",
        "../x.js",
        "a/.b.css",
        "x.exe",
    ] {
        assert!(
            d.ask(json!({"op":"sourceRead","path":path})).is_err(),
            "{path}"
        );
        assert!(
            d.ask(json!({"op":"sourceSave","path":path,"version":"","text":"x"}))
                .is_err(),
            "{path}"
        );
    }
    assert_eq!(d.call(json!({"op":"status"}))["pending"], 0);
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
#[test]
fn scripts_and_notes_need_a_grant_for_this_exact_code() {
    let d = Device::new();
    d.shelf();
    let entry = "読書/本棚/index.html";
    let note = "読書/読書記録.md";
    let app = d.call(json!({"op":"appOpen","path":entry}));
    let session = &app["session"];
    assert_eq!(app["canGrant"], true);
    assert!(app["shim"].as_str().unwrap().contains("proposeEdit"));
    // Without a grant the page gets no note and the native side cannot hand one over.
    assert!(
        d.ask(json!({"op":"appPick","session":session,"path":note}))
            .is_err()
    );
    assert!(
        d.ask(json!({"op":"appMessage","session":session,"message":{"call":"readNote","id":"x"}}))
            .is_err()
    );

    assert_eq!(
        d.call(json!({"op":"appGrant","session":session}))["granted"],
        true
    );
    let policy = d.asset(session, "index.html").unwrap().2;
    assert!(
        policy.contains("script-src 'self' 'unsafe-inline'")
            && policy.contains("connect-src 'self'")
    );
    assert!(!policy.contains("unsafe-eval") && !policy.contains("http"));
    assert!(policy.contains("worker-src 'none'"));
    // The engine itself refuses popups, downloads and modal dialogs.
    assert!(policy.contains("sandbox allow-scripts allow-same-origin allow-forms"));
    assert!(!policy.contains("allow-popups") && !policy.contains("allow-top-navigation"));
    let paused =
        d.call(json!({"op":"appAsset","session":session,"path":"index.html","static":true}));
    assert!(
        paused["policy"]
            .as_str()
            .unwrap()
            .contains("script-src 'none'")
    );
    let features = paused["features"].as_str().unwrap();
    assert!(features.contains("clipboard-read=()") && features.contains("camera=()"));
    let picked = d.call(json!({"op":"appPick","session":session,"path":note}));
    assert_eq!(picked["name"], "読書記録");
    let id = picked["id"].as_str().unwrap();
    assert!(!picked.to_string().contains("読書/"));
    assert!(
        d.ask(json!({"op":"appPick","session":session,"path":"読書/本棚/main.js"}))
            .is_err()
    );
    assert!(
        d.ask(json!({"op":"appPick","session":session,"path":"ない.md"}))
            .is_err()
    );

    let send = |session: &Value, message: Value| {
        d.ask(json!({"op":"appMessage","session":session,"message":message}))
    };
    let read = send(session, json!({"call":"readNote","id":id})).unwrap();
    let text = read["reply"]["text"].as_str().unwrap();
    assert_eq!(text, "# 読書記録\n- [ ] 坊っちゃん\n- [x] 草枕\n");
    assert_eq!(read["reply"].as_object().unwrap().len(), 2);
    // Only the picked reference works: no path, no other operation, no stale version.
    for message in [
        json!({"call":"readNote","id":note}),
        json!({"call":"readNote","id":"00000000-0000-4000-8000-000000000000"}),
        json!({"call":"read","id":id}),
        json!({"call":"save","id":id,"path":note,"text":"x","version":""}),
        json!({"call":"proposeEdit","id":id,"version":"stale","text":"x"}),
        json!({"call":"proposeEdit","id":id,"version":read["reply"]["version"],"text":text}),
    ] {
        assert!(send(session, message.clone()).is_err(), "{message}");
    }

    let done = text.replace("- [ ] 坊っちゃん", "- [x] 坊っちゃん");
    let asked = send(
        session,
        json!({"call":"proposeEdit","id":id,"version":read["reply"]["version"],"text":done}),
    )
    .unwrap();
    assert_eq!(
        asked["reply"],
        json!({"proposalId":asked["proposal"]["id"]})
    );
    assert_eq!(asked["proposal"]["path"], note);
    // The note changes only when the proposal is approved on the native side.
    assert_eq!(
        d.call(json!({"op":"read","path":note}))["text"],
        json!(text)
    );
    let saved = d.call(json!({"op":"approve","id":asked["proposal"]["id"]}));
    assert_eq!(saved["text"], json!(done));
    let undone = d.call(json!({"op":"undo","id":asked["proposal"]["id"]}));
    assert_eq!(undone["text"], json!(text));

    // Another session of the same code is granted too, but shares no note reference.
    let second = d.call(json!({"op":"appOpen","path":entry}));
    assert_eq!(second["granted"], true);
    assert_eq!(second["identity"], app["identity"]);
    assert!(send(&second["session"], json!({"call":"readNote","id":id})).is_err());

    // Changed code stops both sessions and voids the request that is still waiting.
    let waiting = send(
        session,
        json!({"call":"proposeEdit","id":id,"version":undone["version"],"text":done}),
    )
    .unwrap();
    d.write(
        "読書/本棚/lib/cards.mjs",
        b"export const cards = () => fetch('data.json');\n",
    );
    assert!(send(session, json!({"call":"readNote","id":id})).is_err());
    assert_eq!(
        d.call(json!({"op":"appStatus","session":second["session"]})),
        json!({"current":false,"granted":false})
    );
    assert!(
        d.ask(json!({"op":"approve","id":waiting["proposal"]["id"]}))
            .is_err()
    );
    assert_eq!(d.call(json!({"op":"proposals"})), json!([]));
    assert_eq!(
        d.call(json!({"op":"read","path":note}))["text"],
        json!(text)
    );
    assert!(d.ask(json!({"op":"appGrant","session":session})).is_err());
    let changed = d.call(json!({"op":"appOpen","path":entry}));
    assert_eq!(changed["granted"], false);
    assert_ne!(changed["identity"], app["identity"]);
    assert_eq!(changed["missing"], json!([]));

    // A grant is withdrawn natively. Editing a note never touches the grant.
    let session = &changed["session"];
    d.call(json!({"op":"appGrant","session":session}));
    let picked = d.call(json!({"op":"appPick","session":session,"path":note}));
    d.call(json!({"op":"save","path":note,"version":undone["version"],"text":"# 読書記録\n- [ ] 門\n"}));
    assert_eq!(
        d.call(json!({"op":"appStatus","session":session})),
        json!({"current":true,"granted":true})
    );
    let fresh = send(session, json!({"call":"readNote","id":picked["id"]})).unwrap();
    let waiting = send(
        session,
        json!({"call":"proposeEdit","id":picked["id"],"version":fresh["reply"]["version"],"text":"# 読書記録\n- [x] 門\n"}),
    )
    .unwrap();
    d.call(json!({"op":"appRevoke","path":entry}));
    assert!(send(session, json!({"call":"readNote","id":picked["id"]})).is_err());
    assert!(
        d.ask(json!({"op":"approve","id":waiting["proposal"]["id"]}))
            .is_err()
    );
    assert_eq!(
        d.asset(session, "index.html")
            .unwrap()
            .2
            .contains("script-src 'none'"),
        true
    );
    assert_eq!(
        d.call(json!({"op":"appOpen","path":entry}))["granted"],
        false
    );

    // Leaving the Vault drops every session of it.
    d.call(json!({"op":"appClose"}));
    assert!(d.asset(session, "index.html").is_err());
}

#[test]
fn an_agent_proposes_app_files_and_nothing_is_written_before_approval() {
    let d = Device::new();
    d.shelf();
    let vault = sanukite::Vault::open(&json!({"root":d.root,"stateDir":d.state})).unwrap();
    let before = d.disk();
    let entry = "読書/本棚/index.html";
    let original = fs::read(d.root.join(entry)).unwrap();
    let page = d.call(json!({"op":"sourceRead","path":entry}));
    let version = page["version"].as_str().unwrap();
    let edited = page["text"]
        .as_str()
        .unwrap()
        .replace("本棚 📚", "本棚 📚 改");

    let script = "export const card = '🃏';\n";
    let created = vault
        .propose_source("読書/本棚/新/card.js", "", script, "MCP")
        .unwrap();
    let changed = vault
        .propose_source(entry, version, &edited, "MCP")
        .unwrap();
    // A note, a path outside the Vault, a file that already exists, an unchanged text.
    for (path, version, text) in [
        ("読書/読書記録.md", "", "x"),
        ("../外.js", "", "x"),
        (entry, "", "x"),
        (entry, version, page["text"].as_str().unwrap()),
        ("読書/本棚/空.css", "", ""),
    ] {
        assert!(vault.propose_source(path, version, text, "MCP").is_err());
    }
    assert_eq!(d.disk(), before);
    assert_eq!(
        d.call(json!({"op":"proposals"})).as_array().unwrap().len(),
        2
    );
    assert_eq!(
        d.call(json!({"op":"proposalTarget","path":"読書/本棚/新/card.js"})),
        json!({"path":"読書/本棚/新/card.js","text":"","version":""})
    );
    assert_eq!(d.call(json!({"op":"proposalTarget","path":entry})), page);
    assert_eq!(
        d.call(json!({"op":"proposalTarget","path":"読書/読書記録.md"})),
        d.call(json!({"op":"read","path":"読書/読書記録.md"}))
    );

    // Approved code is new code: a grant for the earlier files does not cover it.
    let app = d.call(json!({"op":"appOpen","path":entry}));
    assert_eq!(
        d.call(json!({"op":"appGrant","session":app["session"]}))["granted"],
        true
    );
    let saved = d.call(json!({"op":"approve","id":changed["id"]}));
    assert_eq!(saved["text"], edited);
    assert_eq!(
        String::from_utf8(fs::read(d.root.join(entry)).unwrap()).unwrap(),
        format!("\u{feff}{}", edited.replace('\n', "\r\n"))
    );
    assert_eq!(
        d.call(json!({"op":"appStatus","session":app["session"]}))["current"],
        false
    );
    assert_eq!(
        d.call(json!({"op":"appOpen","path":entry}))["granted"],
        false
    );
    let made = d.call(json!({"op":"approve","id":created["id"]}));
    assert_eq!(made["text"], script);
    assert_eq!(
        fs::read(d.root.join("読書/本棚/新/card.js")).unwrap(),
        script.as_bytes()
    );
    assert!(d.ask(json!({"op":"approve","id":created["id"]})).is_err());
    assert_eq!(
        d.call(json!({"op":"appliedProposals"}))
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // Taking back a created file removes it. Taking back an edit restores every byte.
    d.call(json!({"op":"undo","id":created["id"]}));
    assert!(!d.root.join("読書/本棚/新/card.js").exists());
    d.call(json!({"op":"undo","id":changed["id"]}));
    assert_eq!(fs::read(d.root.join(entry)).unwrap(), original);

    // A file changed after the proposal keeps its content.
    let stale = vault
        .propose_source(entry, version, "古い版からの案\n", "MCP")
        .unwrap();
    d.write(entry, "別の編集\n".as_bytes());
    assert!(d.ask(json!({"op":"approve","id":stale["id"]})).is_err());
    assert_eq!(
        fs::read(d.root.join(entry)).unwrap(),
        "別の編集\n".as_bytes()
    );
    d.call(json!({"op":"reject","id":stale["id"]}));
    assert!(
        d.call(json!({"op":"proposals"}))
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(sanukite::app_guide().contains("propose_source"));
}

#[test]
fn files_of_an_answer_are_offered_together_or_not_at_all() {
    let d = Device::new();
    d.shelf();
    let vault = sanukite::Vault::open(&json!({"root":d.root,"stateDir":d.state})).unwrap();
    let before = d.disk();
    let file = |path: &str, text: &str| (path.to_owned(), text.to_owned());
    let entry = "読書/本棚/index.html";
    let page = d.call(json!({"op":"sourceRead","path":entry}));
    let style = d.call(json!({"op":"sourceRead","path":"読書/本棚/style.css"}));
    let made = file("新/index.html", "<p>新しい棚 🪴</p>\n");
    // A file type that is not source, a note, no file, more than a page may load, nothing changed.
    for files in [
        vec![made.clone(), file("新/外.exe", "x")],
        vec![made.clone(), file("読書/読書記録.md", "x")],
        vec![],
        (0..65).map(|n| file(&format!("新/{n}.js"), "x")).collect(),
        vec![file(entry, page["text"].as_str().unwrap())],
    ] {
        assert!(vault.propose_sources(&files, "claude").is_err());
    }
    assert!(
        d.call(json!({"op":"proposals"}))
            .as_array()
            .unwrap()
            .is_empty()
    );

    let offered = vault
        .propose_sources(
            &[
                made.clone(),
                file(entry, page["text"].as_str().unwrap()),
                file("読書/本棚/style.css", "body { margin: 0 }\n"),
            ],
            "claude",
        )
        .unwrap();
    let offered = offered.as_array().unwrap();
    assert_eq!(
        names(&json!(offered)),
        ["新/index.html", "読書/本棚/style.css"]
    );
    assert_eq!(offered[0]["version"], "");
    assert_eq!(offered[0]["before"], "");
    assert_eq!(offered[1]["version"], style["version"]);
    assert_eq!(offered[1]["before"], style["text"]);
    assert!(offered.iter().all(|item| item["source"] == "claude"));
    assert_eq!(d.disk(), before);
    assert_eq!(
        d.call(json!({"op":"proposals"})).as_array().unwrap().len(),
        2
    );
    for item in offered {
        let saved = d.call(json!({"op":"approve","id":item["id"]}));
        assert_eq!(saved["text"], item["after"]);
    }
    assert_eq!(
        fs::read(d.root.join("新/index.html")).unwrap(),
        made.1.as_bytes()
    );
    assert_eq!(
        fs::read(d.root.join("読書/本棚/style.css")).unwrap(),
        b"body { margin: 0 }\n"
    );
}

#[test]
fn a_host_without_a_way_before_the_page_gets_the_object_in_the_page() {
    let d = Device::new();
    d.shelf();
    let app = d.call(json!({"op":"appOpen","path":"読書/本棚/index.html"}));
    let page = |asked: Value| {
        let mut r =
            json!({"op":"appAsset","session":app["session"],"path":"/index.html","shim":true});
        for (name, value) in asked.as_object().unwrap() {
            r[name] = value.clone();
        }
        let bytes = d.call(r)["base64"].as_str().unwrap().to_owned();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(bytes)
            .unwrap();
        String::from_utf8(bytes).unwrap()
    };
    assert!(!page(json!({})).contains("window.sanukite"), "not allowed");
    d.call(json!({"op":"appGrant","session":app["session"]}));
    let whole = page(json!({}));
    assert!(whole.starts_with("\u{feff}<!doctype html><script>(() => {"));
    assert!(whole.contains("})();</script>\r\n<meta charset"));
    assert!(!page(json!({"static":true})).contains("window.sanukite"));
    assert!(!page(json!({"shim":false})).contains("window.sanukite"));
    // Only the page itself, and the file stays as it is.
    assert!(!page(json!({"path":"/main.js"})).contains("window.sanukite"));
}
