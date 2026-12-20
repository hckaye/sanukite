//! Headless AI clients. No shell, free-form executable names or assistant-supplied arguments.
use crate::*;
use command_group::{CommandGroup, GroupChild};
use std::{
    collections::HashMap,
    env,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, LazyLock, Mutex},
    thread,
};

const OUTPUT_LIMIT: usize = 2 * 1024 * 1024;
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Agent {
    Codex,
    Claude,
    Gemini,
}
impl Agent {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "codex" => Ok(Self::Codex),
            "claude" => Ok(Self::Claude),
            "gemini" => Ok(Self::Gemini),
            _ => bail!("AI を選択してください"),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
        }
    }
    fn executable(self, root: &Path) -> Option<Command> {
        let mut dirs =
            env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
        if let Some(home) = directories::BaseDirs::new() {
            dirs.push(home.home_dir().join(".local/bin"));
            #[cfg(windows)]
            dirs.push(home.data_dir().join("npm"));
        }
        #[cfg(target_os = "macos")]
        dirs.extend([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ]);
        let trusted = |p: &Path| {
            p.is_absolute() && p.is_file() && p.canonicalize().is_ok_and(|p| !p.starts_with(root))
        };
        let file = format!("{}{}", self.name(), std::env::consts::EXE_SUFFIX);
        for d in &dirs {
            let p = d.join(&file);
            if trusted(&p) {
                return Some(Command::new(p));
            }
        }
        // Resolve global npm entry points without running .cmd wrappers or using the Vault as PATH.
        #[cfg(windows)]
        {
            let entries: &[&str] = match self {
                Self::Gemini => &[
                    "@google/gemini-cli/bundle/gemini.js",
                    "@google/gemini-cli/dist/index.js",
                ],
                Self::Claude => &[
                    "@anthropic-ai/claude-code/bin/claude.exe",
                    "@anthropic-ai/claude-code/cli.js",
                ],
                Self::Codex => &["@openai/codex/bin/codex.js"],
            };
            let entry = dirs
                .iter()
                .flat_map(|d| {
                    entries
                        .iter()
                        .map(move |file| d.join("node_modules").join(file))
                })
                .find(|p| trusted(p))?;
            if entry.extension().is_some_and(|ext| ext == "exe") {
                return Some(Command::new(entry));
            }
            let node = dirs
                .iter()
                .map(|d| d.join("node.exe"))
                .find(|p| trusted(p))?;
            let mut cmd = Command::new(node);
            cmd.arg(entry);
            return Some(cmd);
        }
        #[cfg(not(windows))]
        None
    }
    fn configure(self, cmd: &mut Command, session: Option<&str>) {
        match self {
            Self::Codex => {
                cmd.args([
                    "exec",
                    "--sandbox",
                    "read-only",
                    "--skip-git-repo-check",
                    "--json",
                ]);
                if let Some(s) = session {
                    cmd.args(["resume", s]);
                }
                cmd.arg("-");
            }
            Self::Claude => {
                cmd.args([
                    "-p",
                    "--output-format",
                    "stream-json",
                    "--verbose",
                    "--permission-mode",
                    "dontAsk",
                    "--tools",
                    "Read,Glob,Grep",
                ]);
                if let Some(s) = session {
                    cmd.args(["--resume", s]);
                }
            }
            Self::Gemini => {
                cmd.args(["--output-format", "stream-json", "--approval-mode", "plan"]);
                if let Some(s) = session {
                    cmd.args(["--resume", s]);
                }
            }
        }
    }
}

#[derive(Default, Debug)]
struct Response {
    text: String,
    session: String,
    failed: bool,
    done: bool,
}
impl Response {
    fn event(&mut self, agent: Agent, v: &Value) {
        let kind = v["type"].as_str().unwrap_or_default();
        let session = match (agent, kind) {
            (Agent::Codex, "thread.started") => v["thread_id"].as_str(),
            (Agent::Claude, "system" | "result") | (Agent::Gemini, "init") => {
                v["session_id"].as_str()
            }
            _ => None,
        };
        if let Some(s) = session
            && uuid::Uuid::parse_str(s).is_ok()
        {
            self.session = s.into();
        }
        match (agent, kind) {
            (Agent::Codex, "item.completed") if v["item"]["type"] == "agent_message" => {
                if let Some(s) = v["item"]["text"].as_str() {
                    self.append(s, true);
                }
            }
            (Agent::Codex, "turn.failed") => self.failed = true,
            (Agent::Gemini, "message") if v["role"] == "assistant" => {
                if let Some(s) = v["content"].as_str() {
                    self.append(s, false);
                }
            }
            (Agent::Gemini, "result") if v["status"] == "error" => self.failed = true,
            (Agent::Claude, "assistant") => {
                if let Some(blocks) = v["message"]["content"].as_array() {
                    for block in blocks {
                        if block["type"] == "text"
                            && let Some(s) = block["text"].as_str()
                        {
                            self.append(s, true);
                        }
                    }
                }
            }
            (Agent::Claude, "result") => {
                if v["is_error"] == true {
                    self.failed = true;
                } else if self.text.is_empty()
                    && let Some(s) = v["result"].as_str()
                {
                    self.append(s, false);
                }
            }
            _ => (),
        }
    }
    fn append(&mut self, s: &str, paragraph: bool) {
        if self.text.len().saturating_add(s.len()) > OUTPUT_LIMIT {
            self.failed = true;
            return;
        }
        if paragraph && !self.text.is_empty() {
            self.text.push_str("\n\n");
        }
        self.text.push_str(s);
    }
}
struct Request {
    root: PathBuf,
    agent: Agent,
    child: GroupChild,
    response: Arc<Mutex<Response>>,
}
impl Drop for Request {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
static LIVE: LazyLock<Mutex<HashMap<String, Request>>> = LazyLock::new(Default::default);
static SESSIONS: LazyLock<Mutex<HashMap<String, (Agent, PathBuf)>>> =
    LazyLock::new(Default::default);
fn start(root: PathBuf, r: &Value) -> Result<Request> {
    let agent = Agent::parse(field(r, "agent")?)?;
    let prompt = field(r, "prompt")?.to_owned();
    ensure!(
        !prompt.trim().is_empty() && prompt.len() <= 1024 * 1024 && !prompt.contains('\0'),
        "依頼文を確認してください"
    );
    let session = r["session"].as_str().filter(|s| !s.is_empty());
    if let Some(s) = session {
        let table = SESSIONS
            .lock()
            .map_err(|_| anyhow::anyhow!("会話が利用できません"))?;
        ensure!(
            table.get(s).is_some_and(|(a, p)| *a == agent && *p == root),
            "この Vault と AI で開始した会話を選んでください"
        );
    }
    let mut command = agent.executable(&root).with_context(|| {
        format!(
            "{} CLI が見つかりません。インストールしてログイン後、再起動してください",
            agent.name()
        )
    })?;
    agent.configure(&mut command, session);
    command
        .current_dir(dunce::simplified(&root))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut builder = command.group();
    #[cfg(windows)]
    builder.creation_flags(0x08000000).kill_on_drop(true);
    let mut child = builder
        .spawn()
        .context("AI を起動できません。CLI の設定を確認してください")?;
    let mut input = child.inner().stdin.take().context("入力を開けません")?;
    let output = child.inner().stdout.take().context("出力を開けません")?;
    thread::spawn(move || {
        let _ = input.write_all(prompt.as_bytes());
    });
    let response = Arc::new(Mutex::new(Response::default()));
    let result = response.clone();
    thread::spawn(move || {
        let mut reader = BufReader::new(output);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.by_ref().take(8 * 1024 * 1024).read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if let Ok(event) = serde_json::from_str(&line)
                        && let Ok(mut out) = result.lock()
                    {
                        out.event(agent, &event);
                    }
                }
            }
        }
        if let Ok(mut out) = result.lock() {
            out.done = true;
        }
    });
    Ok(Request {
        root,
        agent,
        child,
        response,
    })
}

pub fn dispatch(v: Vault, op: &str, r: &Value) -> Result<Value> {
    if op == "agentAvailability" {
        let mut out = json!({});
        for agent in [Agent::Codex, Agent::Claude, Agent::Gemini] {
            out[agent.name()] = json!(agent.executable(&v.root).is_some());
        }
        return Ok(out);
    }
    let mut live = LIVE
        .lock()
        .map_err(|_| anyhow::anyhow!("AI を利用できません"))?;
    if op == "agentStart" {
        ensure!(live.len() < 12, "終了した会話を閉じてください");
        let id = id();
        live.insert(id.clone(), start(v.root, r)?);
        return Ok(json!({"id":id}));
    }
    let key = field(r, "id")?;
    let task = live.get_mut(key).context("依頼は終了しています")?;
    ensure!(task.root == v.root, "別の Vault の依頼です");
    if op == "agentStop" {
        live.remove(key);
        return Ok(Value::Null);
    }
    let status = task.child.try_wait()?;
    let out = task
        .response
        .lock()
        .map_err(|_| anyhow::anyhow!("回答を取得できません"))?;
    let closed = out.done && status.is_some();
    let success =
        closed && status.is_some_and(|s| s.success()) && !out.failed && !out.text.trim().is_empty();
    if success && !out.session.is_empty() {
        SESSIONS
            .lock()
            .map_err(|_| anyhow::anyhow!("会話が利用できません"))?
            .insert(out.session.clone(), (task.agent, task.root.clone()));
    }
    match op {
        "agentRead" => {
            let text = if closed && !success && out.text.is_empty() {
                "回答を取得できません。CLI のバージョン、ログインと利用枠を確認してください。"
            } else {
                &out.text
            };
            Ok(json!({"text":text,"closed":closed,"success":success,"session":out.session}))
        }
        "agentPropose" => {
            ensure!(success, "回答の完了を待ってください");
            let path = field(r, "path")?;
            let note = v.note(path)?;
            let mut after = field(&note, "text")?.to_owned();
            let start = r["start"].as_u64().context("開始位置がありません")? as usize;
            let end = r["end"].as_u64().context("終了位置がありません")? as usize;
            ensure!(
                after.get(start..end).is_some(),
                "選択範囲を確認してください"
            );
            after.replace_range(start..end, &out.text);
            v.propose(path, field(r, "version")?, &after, task.agent.name())
        }
        _ => bail!("未対応の AI 操作です"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn display_only_ai_responses_and_keep_continuation_ids() {
        for agent in [Agent::Codex, Agent::Claude, Agent::Gemini] {
            let mut out = Response::default();
            let session = id();
            let events = match agent {
                Agent::Codex => vec![
                    json!({"type":"thread.started","thread_id":session}),
                    json!({"type":"item.completed","item":{"type":"agent_message","text":"日本語"}}),
                ],
                Agent::Claude => vec![
                    json!({"type":"system","session_id":session}),
                    json!({"type":"assistant","message":{"content":[{"type":"thinking","thinking":"hidden"},{"type":"text","text":"日本語"}]}}),
                    json!({"type":"result","result":"日本語"}),
                ],
                Agent::Gemini => vec![
                    json!({"type":"init","session_id":session}),
                    json!({"type":"message","role":"user","content":"question"}),
                    json!({"type":"message","role":"assistant","content":"日"}),
                    json!({"type":"message","role":"assistant","content":"本語","delta":true}),
                ],
            };
            for event in events {
                out.event(agent, &event);
            }
            assert_eq!(out.text, "日本語");
            assert_eq!(out.session, session);
        }
        assert!(Agent::parse("cmd").is_err());
    }
}
