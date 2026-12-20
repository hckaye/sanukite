use std::{env, io};
fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let prompt = io::read_to_string(io::stdin()).unwrap();
    let id = "c363aefc-5e57-4533-a9d4-60e19e85b87a";
    assert_eq!(env::current_dir().unwrap().file_name().unwrap(), "notes");
    assert!(matches!(prompt.as_str(), "依頼1" | "依頼2"));
    assert!(!args.contains(&prompt));
    assert_eq!(prompt == "依頼2", args.iter().any(|a| a == id));
    let exe = env::current_exe().unwrap();
    match exe.file_stem().unwrap().to_str().unwrap() {
        "codex" => {
            assert!(args.iter().any(|a| a == "--json") && args.iter().any(|a| a == "read-only"));
            println!(r#"{{"type":"thread.started","thread_id":"{id}"}}"#);
            println!(
                r#"{{"type":"item.completed","item":{{"type":"agent_message","text":"確認済み"}}}}"#
            );
        }
        "claude" => {
            assert!(args.iter().any(|a| a == "stream-json") && args.iter().any(|a| a == "-p"));
            println!(r#"{{"type":"result","result":"確認済み","session_id":"{id}"}}"#);
        }
        "gemini" => {
            assert!(args.iter().any(|a| a == "stream-json") && args.iter().any(|a| a == "plan"));
            println!(r#"{{"type":"init","session_id":"{id}"}}"#);
            println!(r#"{{"type":"message","role":"assistant","content":"確認"}}"#);
            println!(r#"{{"type":"message","role":"assistant","delta":true,"content":"済み"}}"#);
        }
        _ => panic!(),
    }
}
