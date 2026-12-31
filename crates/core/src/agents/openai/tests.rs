use super::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};

fn request(url: String) -> (tempfile::TempDir, Value) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("notes");
    std::fs::create_dir(&root).unwrap();
    let data = json!({"language":"en","root":root,"stateDir":tmp.path().join("state"),
        "agent":"openai","endpoint":url,"apiKey":"local-test-key","model":"local/one:8b",
        "prompt":"明日の予定","effort":"medium"});
    (tmp, data)
}

fn call(op: &str, request: &Value) -> Result<Value> {
    let mut request = request.clone();
    request["op"] = json!(op);
    crate::execute(&request)
}

fn ask(request: &mut Value) -> Value {
    request["id"] = call("agentStart", request).unwrap()["id"].clone();
    for _ in 0..300 {
        let result = call("agentRead", request).unwrap();
        if result["closed"] == true {
            call("agentStop", request).unwrap();
            return result;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("No response from the test server");
}

// The HTTP fixture listens only on loopback and handles one request per connection.
fn incoming(listener: &TcpListener) -> (TcpStream, String, Value) {
    let (stream, _) = listener.accept().unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(&stream);
    let mut header = String::new();
    while !header.ends_with("\r\n\r\n") {
        assert!(reader.read_line(&mut header).unwrap() > 0);
    }
    let size = header
        .lines()
        .find_map(|s| {
            s.to_ascii_lowercase()
                .strip_prefix("content-length: ")?
                .parse::<usize>()
                .ok()
        })
        .unwrap_or(0);
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (stream, header, body)
}

fn serve(
    responses: Vec<(&'static str, &'static str, String)>,
) -> (String, thread::JoinHandle<Vec<(String, Value)>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for (status, mime, reply) in responses {
            let (mut stream, header, body) = incoming(&listener);
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).unwrap();
            requests.push((header, body));
        }
        requests
    });
    (url, server)
}

#[test]
fn stopping_a_partial_answer_closes_the_stream() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (_tmp, mut input) = request(format!("http://{}", listener.local_addr().unwrap()));
    input["id"] = call("agentStart", &input).unwrap()["id"].clone();
    let (mut stream, _, _) = incoming(&listener);
    stream
        .write_all(
            concat!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"first\"}}]}\n\n"
            )
            .as_bytes(),
        )
        .unwrap();
    for _ in 0..300 {
        let reply = call("agentRead", &input).unwrap();
        if reply["text"] == "first" {
            assert_eq!(reply["closed"], false);
            call("agentStop", &input).unwrap();
            assert_eq!(stream.read(&mut [0]).unwrap(), 0);
            assert!(call("agentRead", &input).is_err());
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("No partial response");
}

#[test]
fn endpoint_normalization_and_options() {
    let base = "http://[::1]:1234";
    for (suffix, kind, expected) in [
        ("", "chat", "/v1/chat/completions"),
        ("/custom/v1/", "responses", "/custom/v1/responses"),
        (
            "/custom/chat/completions/",
            "responses",
            "/custom/chat/completions",
        ),
        ("/v1/responses", "chat", "/v1/responses"),
    ] {
        let endpoint =
            Endpoint::parse(&json!({"endpoint":format!("{base}{suffix}"),"protocol":kind}))
                .unwrap();
        assert_eq!(endpoint.url.path(), expected);
        assert!(endpoint.key.is_none());
    }
    for invalid in [
        "file:///read",
        "http://user:pass@example.org/v1",
        "https://test/?key=test",
        "https://test/#fragment",
        "http://",
        "http:/test/v1",
    ] {
        assert!(Endpoint::parse(&json!({"endpoint":invalid})).is_err());
    }
    assert!(options::Selection::parse(Agent::OpenAi, &json!({})).is_err());
    assert!(options::Selection::parse(Agent::Codex, &json!({"model":"--config"})).is_err());
    assert!(options::Selection::parse(Agent::Gemini, &json!({"effort":"low"})).is_err());
    assert!(options::Selection::parse(Agent::Claude, &json!({"effort":"high --extra"})).is_err());
}

#[test]
fn chat_fetches_models_streams_resumes_and_forgets() {
    let (base, server) = serve(vec![
        ("200 OK", "application/json", json!({"data":[{"id":"local/one:8b"},{"id":"local/one:8b"},{"id":"local/two"},{}]}).to_string()),
        ("200 OK", "text/event-stream; charset=utf-8",
            concat!(": keep-alive\r\n\r\n","data: {\"choices\":[{\"delta\":{\"reasoning\":\"secret\",\"content\":\"午\"}}]}\r\n\r\n",
                "data: {\"choices\":[{\"delta\":{\"content\":\"前\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n").into()),
        ("200 OK", "application/json", json!({"choices":[{"message":{"content":"10時"}}]}).to_string()),
    ]);
    let (_tmp, mut input) = request(format!("{base}/custom/v1/chat/completions"));
    assert_eq!(
        call("agentModels", &input).unwrap(),
        json!(["local/one:8b", "local/two"])
    );
    let reply = ask(&mut input);
    assert_eq!(reply["success"], true);
    assert_eq!(reply["text"], "午前");
    input["session"] = reply["session"].clone();
    for (key, value) in [
        ("endpoint", format!("{base}/other")),
        ("protocol", "responses".to_string()),
        ("apiKey", "new".to_string()),
    ] {
        let mut changed = input.clone();
        if key == "protocol" {
            changed["endpoint"] = json!(format!("{base}/custom/v1"));
        }
        changed[key] = json!(value);
        assert!(call("agentStart", &changed).is_err());
    }
    input["model"] = json!("local/two");
    input["effort"] = json!("");
    input["prompt"] = json!("何時？");
    let reply = ask(&mut input);
    assert_eq!(reply["session"], input["session"]);
    assert_eq!(reply["text"], "10時");
    let requests = server.join().unwrap();
    assert!(requests[0].0.starts_with("GET /custom/v1/models "));
    for (header, _) in &requests {
        assert!(
            header
                .to_lowercase()
                .contains("authorization: bearer local-test-key\r\n")
        );
    }
    assert!(
        requests[1]
            .0
            .starts_with("POST /custom/v1/chat/completions ")
    );
    assert_eq!(requests[1].1["reasoning_effort"], "medium");
    assert_eq!(requests[1].1["model"], "local/one:8b");
    assert_eq!(
        requests[2].1["messages"],
        json!([
            {"role":"user","content":"明日の予定"},{"role":"assistant","content":"午前"},{"role":"user","content":"何時？"}
        ])
    );
    assert!(requests[2].1.get("reasoning_effort").is_none());
    call("agentForget", &input).unwrap();
    assert!(call("agentStart", &input).is_err());
}

#[test]
fn responses_stream_omits_private_reasoning_and_incomplete_files() {
    let data = json!({"type":"response.completed","response":{"status":"completed",
        "output":[{"type":"reasoning","text":"private"},{"type":"message","role":"assistant",
        "content":[{"type":"output_text","text":"回答"}]}]}});
    let (url,server) = serve(vec![
        ("200 OK","text/event-stream",format!("event: response.completed\ndata: {data}\n\n")),
        ("200 OK","text/event-stream","data: {\"type\":\"response.output_text.delta\",\"delta\":\"FILE: x.js\\n~~~\\n1\\n~~~\"}\n\n".into()),
    ]);
    let (_tmp, mut input) = request(url);
    input["protocol"] = json!("responses");
    input["apiKey"] = Value::Null;
    assert_eq!(ask(&mut input)["text"], "回答");
    let partial = ask(&mut input);
    assert_eq!(partial["success"], false);
    assert_eq!(partial["files"], json!([]));
    let calls = server.join().unwrap();
    let (head, body) = &calls[0];
    assert!(head.starts_with("POST /v1/responses "));
    assert!(!head.to_lowercase().contains("authorization:"));
    assert_eq!(body["input"][0]["content"], "明日の予定");
    assert_eq!(body["store"], false);
    assert_eq!(body["reasoning"]["effort"], "medium");
}

#[test]
fn api_failures_hide_credentials_and_do_not_follow_redirects() {
    let (url, server) = serve(vec![
        (
            "302 Found\r\nLocation: /other",
            "application/json",
            "{}".into(),
        ),
        (
            "401 Unauthorized",
            "application/json",
            r#"{"error":"local-test-key"}"#.into(),
        ),
    ]);
    let (_tmp, mut input) = request(url);
    assert!(
        call("agentModels", &input)
            .unwrap_err()
            .to_string()
            .contains("Redirects")
    );
    input["language"] = json!("ja");
    let reply = ask(&mut input);
    assert_eq!(reply["success"], false);
    assert!(reply["text"].as_str().unwrap().contains("API キー"));
    assert!(!reply.to_string().contains("local-test-key"));
    assert_eq!(server.join().unwrap().len(), 2);
}
