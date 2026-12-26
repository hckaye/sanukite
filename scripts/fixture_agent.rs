use std::{env, io};
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let prompt = io::read_to_string(io::stdin()).unwrap();
    let id = "c363aefc-5e57-4533-a9d4-60e19e85b87a";
    // The command runs in the Vault: `notes`, or the folder the caller names.
    let folder = env::var("SANUKITE_FIXTURE_FOLDER").unwrap_or("notes".into());
    assert_eq!(
        env::current_dir().unwrap().file_name().unwrap(),
        folder.as_str()
    );
    // A request for an HTML app arrives with the rules of apps and the form of the answer.
    let app = prompt.ends_with("\nRequest:\n依頼アプリ");
    assert!(app || matches!(prompt.as_str(), "依頼1" | "依頼2"));
    assert!(!app || prompt.contains("FILE:") && prompt.contains("window.sanukite"));
    assert!(!args.contains(&prompt));
    assert_eq!(prompt == "依頼2", args.iter().any(|a| a == id));
    let answer = if app {
        "本棚を用意しました。\n\nFILE: 生成/本棚/index.html\n```html\n<!doctype html>\n<h1>本棚 📚</h1>\n<script src=\"main.js\"></script>\n```\n\nFILE: 生成/本棚/main.js\n````js\nconst fence = '```';\n````\n"
    } else {
        "確認済み"
    };
    // serde is not available to this single file: escape what a JSON string needs.
    let text = answer
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    let (head, tail) = text.split_at(text.char_indices().nth(2).unwrap().0);
    let exe = env::current_exe().unwrap();
    let provider = exe.file_stem().unwrap().to_str().unwrap();
    let option = |flag: &str| {
        args.windows(2)
            .find(|pair| pair[0] == flag)
            .map(|pair| pair[1].as_str())
    };
    if app {
        assert_eq!(option("--model"), None);
        assert_eq!(option("--effort"), None);
    } else {
        assert_eq!(
            option("--model"),
            Some(if prompt == "依頼1" {
                "fixture-1"
            } else {
                "fixture-2"
            })
        );
        assert_eq!(option("--effort"), (provider != "gemini").then_some("high"));
    }
    match provider {
        "codex" => {
            assert!(args.iter().any(|a| a == "--json") && args.iter().any(|a| a == "read-only"));
            println!(r#"{{"type":"thread.started","thread_id":"{id}"}}"#);
            println!(
                r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"{text}"}}}}"#
            );
        }
        "claude" => {
            assert!(args.iter().any(|a| a == "stream-json") && args.iter().any(|a| a == "-p"));
            println!(r#"{{"type":"result","result":"{text}","session_id":"{id}"}}"#);
        }
        "gemini" => {
            assert!(args.iter().any(|a| a == "stream-json") && args.iter().any(|a| a == "plan"));
            println!(r#"{{"type":"init","session_id":"{id}"}}"#);
            println!(r#"{{"type":"message","role":"assistant","content":"{head}"}}"#);
            println!(r#"{{"type":"message","role":"assistant","delta":true,"content":"{tail}"}}"#);
        }
        _ => panic!(),
    }
}
