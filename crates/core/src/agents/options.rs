use super::*;

pub(super) struct Selection<'a> {
    pub model: &'a str,
    pub effort: &'a str,
}

impl<'a> Selection<'a> {
    pub fn parse(agent: Agent, r: &'a Value) -> Result<Self> {
        let model = r["model"].as_str().unwrap_or_default().trim();
        let effort = r["effort"].as_str().unwrap_or_default().trim();
        ensure!(
            agent != Agent::OpenAi || !model.is_empty(),
            t("Enter a model ID.")
        );
        ensure!(
            model.is_empty() || valid_model(agent, model),
            t("Invalid model ID.")
        );
        ensure!(
            effort.is_empty() || levels(agent, model).contains(&effort),
            t("Unsupported reasoning effort.")
        );
        Ok(Self { model, effort })
    }

    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    pub fn apply(&self, cmd: &mut std::process::Command) {
        if !self.model.is_empty() {
            cmd.args(["--model", self.model]);
        }
        if !self.effort.is_empty() {
            cmd.args(["--effort", self.effort]);
        }
    }
}

pub(super) fn valid_model(agent: Agent, model: &str) -> bool {
    !model.is_empty()
        && model.len() <= 512
        && !model.chars().any(char::is_control)
        && (agent == Agent::OpenAi
            || (!model.starts_with('-') && !model.contains(char::is_whitespace)))
}

fn levels(agent: Agent, model: &str) -> &'static [&'static str] {
    match agent {
        Agent::Codex => &["minimal", "low", "medium", "high", "xhigh"],
        Agent::Claude if model == "haiku" || model.starts_with("claude-haiku-") => &[],
        Agent::Claude if model == "sonnet" || model.starts_with("claude-sonnet-4-6") => {
            &["low", "medium", "high"]
        }
        Agent::Claude => &["low", "medium", "high", "xhigh", "max"],
        Agent::Gemini => &[],
        Agent::OpenAi => &["none", "minimal", "low", "medium", "high", "xhigh"],
    }
}

// Use the CLI's local catalog when available. Showing the picker never contacts a provider.
#[cfg(not(any(target_os = "ios", target_os = "android")))]
fn codex_catalog() -> Option<Value> {
    use std::io::Read;
    let home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|b| b.home_dir().join(".codex")))?;
    let path = home.join("models_cache.json");
    if !path.is_absolute() || !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(8 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) fn menu(r: &Value) -> Result<Value> {
    let agent = Agent::parse(field(r, "agent")?)?;
    let selected = r["model"].as_str().unwrap_or_default().trim();
    let mut efforts = levels(agent, selected).to_vec();
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    let catalog = (agent == Agent::Codex).then(codex_catalog).flatten();
    #[cfg(any(target_os = "ios", target_os = "android"))]
    let catalog: Option<Value> = None;
    let mut models = vec![];
    if let Some(rows) = catalog.as_ref().and_then(|v| v["models"].as_array()) {
        for row in rows {
            let Some(slug) = row["slug"].as_str() else {
                continue;
            };
            if !valid_model(agent, slug) || row["visibility"] == "hide" || models.contains(&slug) {
                continue;
            }
            models.push(slug);
            if selected == slug
                && let Some(supported) = row["supported_reasoning_levels"].as_array()
            {
                efforts.retain(|level| supported.iter().any(|s| s["effort"] == *level));
            }
            if models.len() == 200 {
                break;
            }
        }
    }
    if models.is_empty() {
        models = match agent {
            Agent::Codex => vec!["gpt-6.2-sol", "gpt-5.5", "gpt-5.4", "gpt-5.3-codex"],
            Agent::Claude => vec!["sonnet", "opus", "haiku", "fable"],
            Agent::Gemini => vec!["auto", "pro", "flash", "flash-lite"],
            Agent::OpenAi => vec![],
        };
    }
    Ok(json!({"models":models, "efforts":efforts}))
}
