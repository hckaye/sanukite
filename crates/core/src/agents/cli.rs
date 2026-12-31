//! The command-line tools of AI services. Options are passed without a shell.
use super::*;
use command_group::CommandGroup;
use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Command, Stdio},
};

impl Agent {
    pub(super) fn executable(self, root: &Path) -> Option<Command> {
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

impl Response {
    pub(super) fn event(&mut self, agent: Agent, v: &Value) {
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
}

pub(super) fn start(
    root: PathBuf,
    agent: Agent,
    prompt: String,
    session: Option<&str>,
    options: &options::Selection,
) -> Result<Request> {
    let mut command = agent
        .executable(&root)
        .with_context(|| crate::tr!("{0} CLI not found. Install it and sign in.", agent.name()))?;
    agent.configure(&mut command, session, options);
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
