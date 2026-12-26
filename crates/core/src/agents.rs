//! The desktop AI panel. CLI options are passed without a shell.
mod openai;
mod options;
pub use openai::ai_endpoint;
pub(crate) use options::menu;

use crate::*;
use command_group::{CommandGroup, GroupChild};
use std::{
    collections::{HashMap, VecDeque},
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
    OpenAi,
}
impl Agent {
    fn parse(value: &str) -> Result<Self> {
        match value {
            "codex" => Ok(Self::Codex),
            "claude" => Ok(Self::Claude),
            "gemini" => Ok(Self::Gemini),
            "openai" => Ok(Self::OpenAi),
            _ => bail!(crate::t("Select an AI service.")),
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Codex => "codex",
            Self::Claude => "claude",
            Self::Gemini => "gemini",
            Self::OpenAi => "openai",
        }
    }
    fn executable(self, root: &Path) -> Option<Command> {
        if self == Self::OpenAi {
            return None;
        }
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
                Self::OpenAi => return None,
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
            Some(cmd)
        }
        #[cfg(not(windows))]
        None
    }
    fn configure(self, cmd: &mut Command, session: Option<&str>, options: &options::Selection) {
        match self {
            Self::Codex => {
                cmd.args([
                    "exec",
                    "--sandbox",
                    "read-only",
                    "--skip-git-repo-check",
                    "--json",
                ]);
                options.apply(cmd);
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
                options.apply(cmd);
                if let Some(s) = session {
                    cmd.args(["--resume", s]);
                }
            }
            Self::Gemini => {
                cmd.args(["--output-format", "stream-json", "--approval-mode", "plan"]);
                options.apply(cmd);
                if let Some(s) = session {
                    cmd.args(["--resume", s]);
                }
            }
            Self::OpenAi => unreachable!("no CLI for HTTP requests"),
        }
    }
}

#[derive(Default)]
struct Response {
    text: String,
    session: String,
    failed: bool,
    done: bool,
    error: Option<openai::Failure>,
    history: Option<openai::History>,
    saved: bool,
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
// Files an assistant returns in an answer: a line `FILE: path`, then a fenced block with the
// complete text. Fences follow CommonMark, so a longer fence holds a file with backticks.
// A block that never closes is a cut-off answer and offers nothing.
fn offered(answer: &str) -> Vec<(String, String)> {
    fn fence(line: &str) -> Option<(char, usize, &str)> {
        let rest = line.trim_start_matches(' ');
        let mark = rest.chars().next().filter(|c| matches!(c, '`' | '~'))?;
        let count = rest.chars().take_while(|c| *c == mark).count();
        (line.len() - rest.len() <= 3 && count >= 3).then(|| (mark, count, &rest[count..]))
    }
    let decoration = |c: char| matches!(c, '#' | '*' | '`' | ' ' | '\t');
    let mut files: Vec<(String, String)> = vec![];
    let mut name = None;
    let mut lines = answer.lines();
    while let Some(line) = lines.next() {
        match fence(line) {
            // Backticks in the rest of the line make it inline code, not a fence.
            Some((mark, count, info)) if mark != '`' || !info.contains('`') => {
                let (mut body, mut closed) = (String::new(), false);
                for inner in lines.by_ref() {
                    closed = fence(inner).is_some_and(|(end, length, rest)| {
                        end == mark && length >= count && rest.trim().is_empty()
                    });
                    if closed {
                        break;
                    }
                    body.push_str(inner);
                    body.push('\n');
                }
                if let Some(path) = name.take().filter(|_| closed) {
                    files.retain(|(known, _)| *known != path);
                    files.push((path, body));
                }
            }
            _ => {
                let label = line.trim_matches(decoration);
                if let Some(path) = label.strip_prefix("FILE:") {
                    let path = path.trim_matches(decoration).trim_start_matches("./");
                    name = (!path.is_empty()).then(|| path.to_owned());
                } else if !label.is_empty() {
                    name = None;
                }
            }
        }
    }
    files
}
struct Request {
    root: PathBuf,
    agent: Agent,
    run: Run,
    response: Arc<Mutex<Response>>,
}
enum Run {
    Cli(GroupChild),
    Api(tokio::task::AbortHandle),
}
impl Drop for Run {
    fn drop(&mut self) {
        match self {
            Self::Cli(child) => {
                if !matches!(child.try_wait(), Ok(Some(_))) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            Self::Api(task) => task.abort(),
        }
    }
}
struct Session {
    id: String,
    root: PathBuf,
    agent: Agent,
    history: Option<openai::History>,
}
#[derive(Default)]
struct Registry {
    live: HashMap<String, Request>,
    sessions: VecDeque<Session>,
}
static REQUESTS: LazyLock<Mutex<Registry>> = LazyLock::new(Default::default);

fn start(root: PathBuf, r: &Value, sessions: &VecDeque<Session>) -> Result<Request> {
    let agent = Agent::parse(field(r, "agent")?)?;
    let options = options::Selection::parse(agent, r)?;
    let mut prompt = field(r, "prompt")?.to_owned();
    ensure!(
        !prompt.trim().is_empty() && prompt.len() <= 1024 * 1024 && !prompt.contains('\0'),
        crate::t("Enter a message.")
    );
    if r["app"] == true {
        // The rules of HTML apps and the form of an answer whose files can be reviewed.
        prompt = crate::apps::brief(&prompt);
    }
    let session = r["session"].as_str().filter(|s| !s.is_empty());
    let previous = session
        .map(|s| {
            sessions
                .iter()
                .find(|item| item.id == s && item.agent == agent && item.root == root)
                .context(t("Choose a conversation for this vault and service."))
        })
        .transpose()?;
    if agent == Agent::OpenAi {
        return openai::start(root, r, prompt, options, previous);
    }
    let mut command = agent
        .executable(&root)
        .with_context(|| crate::tr!("{0} CLI not found. Install it and sign in.", agent.name()))?;
    agent.configure(&mut command, session, &options);
    command
        .current_dir(dunce::simplified(&root))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut builder = command.group();
    #[cfg(windows)]
    builder.creation_flags(0x08000000).kill_on_drop(true);
    let mut child = builder.spawn().context(crate::t(
        "Cannot start the AI service. Check the CLI settings.",
    ))?;
    let mut input = child
        .inner()
        .stdin
        .take()
        .context(crate::t("Cannot open input."))?;
    let output = child
        .inner()
        .stdout
        .take()
        .context(crate::t("Cannot open output."))?;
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
        run: Run::Cli(child),
        response,
    })
}

pub fn dispatch(v: Vault, op: &str, r: &Value) -> Result<Value> {
    if op == "agentModels" {
        return openai::models(r);
    }
    if op == "agentAvailability" {
        let mut out = json!({});
        for agent in [Agent::Codex, Agent::Claude, Agent::Gemini] {
            out[agent.name()] = json!(agent.executable(&v.root).is_some());
        }
        return Ok(out);
    }
    let mut registry = REQUESTS
        .lock()
        .map_err(|_| anyhow::anyhow!(crate::t("AI service unavailable.")))?;
    let Registry { live, sessions } = &mut *registry;
    if op == "agentForget" {
        let id = field(r, "session")?;
        sessions.retain(|s| s.id != id || s.root != v.root);
        return Ok(Value::Null);
    }
    if op == "agentStart" {
        ensure!(
            live.len() < 12,
            crate::t("Close the finished conversation.")
        );
        let id = id();
        live.insert(id.clone(), start(v.root, r, sessions)?);
        return Ok(json!({"id":id}));
    }
    let key = field(r, "id")?;
    let task = live
        .get_mut(key)
        .context(crate::t("This request has ended."))?;
    ensure!(
        task.root == v.root,
        crate::t("This request belongs to another vault.")
    );
    if op == "agentStop" {
        live.remove(key);
        return Ok(Value::Null);
    }
    let status = match &mut task.run {
        Run::Cli(child) => child.try_wait()?.map(|status| status.success()),
        Run::Api(_) => Some(true),
    };
    let mut out = task
        .response
        .lock()
        .map_err(|_| anyhow::anyhow!(crate::t("Cannot retrieve the response.")))?;
    let closed = out.done && status.is_some();
    let success = closed
        && status == Some(true)
        && !out.failed
        && out.error.is_none()
        && !out.text.trim().is_empty();
    if success && !out.session.is_empty() && !out.saved {
        sessions.retain(|s| s.id != out.session || s.root != task.root || s.agent != task.agent);
        sessions.push_front(Session {
            id: out.session.clone(),
            agent: task.agent,
            root: task.root.clone(),
            history: out.history.take(),
        });
        sessions.truncate(32);
        out.saved = true;
    }
    match op {
        "agentRead" => {
            let text = if let Some(error) = &out.error {
                &error.message()
            } else if closed && !success && out.text.is_empty() {
                crate::t("No response. Check the CLI version, sign-in and quota.")
            } else {
                &out.text
            };
            // Paths of the files a finished answer offers. They are checked when proposed.
            let files: Vec<String> = if success {
                offered(&out.text).into_iter().map(|file| file.0).collect()
            } else {
                vec![]
            };
            Ok(
                json!({"text":text,"closed":closed,"success":success,"session":out.session,"files":files}),
            )
        }
        "agentPropose" => {
            ensure!(success, crate::t("Wait for the response to finish."));
            if r["files"] == true {
                let files = offered(&out.text);
                ensure!(
                    !files.is_empty(),
                    crate::t("The response contains no files.")
                );
                return v.propose_sources(&files, task.agent.name());
            }
            let path = field(r, "path")?;
            let note = v.note(path)?;
            let mut after = field(&note, "text")?.to_owned();
            let start = r["start"]
                .as_u64()
                .context(crate::t("Missing start position."))? as usize;
            let end = r["end"]
                .as_u64()
                .context(crate::t("Missing end position."))? as usize;
            ensure!(
                after.get(start..end).is_some(),
                crate::t("Invalid selection.")
            );
            after.replace_range(start..end, &out.text);
            v.propose(path, field(r, "version")?, &after, task.agent.name())
        }
        _ => bail!(crate::t("Unsupported AI action.")),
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
                Agent::OpenAi => unreachable!(),
            };
            for event in events {
                out.event(agent, &event);
            }
            assert_eq!(out.text, "日本語");
            assert_eq!(out.session, session);
        }
        assert!(Agent::parse("cmd").is_err());
    }

    #[test]
    fn answers_offer_only_complete_named_files() {
        let answer = [
            "本棚を作りました。",
            "",
            "FILE: 読書/本棚/index.html",
            "```html",
            "<!doctype html>",
            "<h1>本棚 📚</h1>",
            "",
            "```",
            "**FILE: `./読書/本棚/main.js`**",
            "",
            "````js",
            "const fence = '```';",
            "FILE: 中身.js",
            "````",
            "説明のための例です。",
            "```js",
            "FILE: 例.js",
            "```",
            "FILE: 読書/本棚/前置き.css",
            "次のとおりです。",
            "```css",
            "body { color: red }",
            "```",
            "### FILE: 読書/本棚/style.css",
            "~~~css",
            "body { margin: 0 }\r",
            "~~~",
            "FILE: 読書/本棚/index.html",
            "```",
            "<h1>改訂</h1>",
            "```",
            "FILE: 読書/本棚/途中.js",
            "```js",
            "let cut = ",
        ]
        .join("\n");
        assert_eq!(
            offered(&answer),
            [
                (
                    "読書/本棚/main.js".to_owned(),
                    "const fence = '```';\nFILE: 中身.js\n".to_owned()
                ),
                (
                    "読書/本棚/style.css".to_owned(),
                    "body { margin: 0 }\n".to_owned()
                ),
                (
                    "読書/本棚/index.html".to_owned(),
                    "<h1>改訂</h1>\n".to_owned()
                ),
            ]
        );
        assert!(offered("FILE: a.js\n`code` and text\n```\nx\n```\n").is_empty());
        assert!(offered("```\nFILE: a.js\n```\n").is_empty());
        let brief = crate::apps::brief("読書記録を本棚に");
        assert!(
            brief.contains("FILE:")
                && brief.contains("proposeEdit")
                && brief.ends_with("読書記録を本棚に")
        );
    }
}
