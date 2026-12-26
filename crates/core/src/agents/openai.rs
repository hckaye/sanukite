//! User-selected OpenAI-compatible services. A turn contains only the conversation and,
//! for an explicit HTML app request, the ordinary app instructions.
use super::*;
use reqwest::{Client, Url, header};
use std::time::Duration;

#[cfg(test)]
mod tests;

const BODY_LIMIT: usize = 8 * 1024 * 1024;
type Reply<T> = std::result::Result<T, Failure>;

#[derive(Clone, Copy, Debug)]
pub(super) enum Failure {
    Network,
    Timeout,
    Http(u16),
    TooLarge,
    Invalid,
    Incomplete,
}

impl Failure {
    pub fn message(&self) -> String {
        match self {
            Self::Network => t("Cannot connect to the AI endpoint."),
            Self::Timeout => t("The AI request timed out."),
            Self::Http(401 | 403) => t("Access denied. Check the API key."),
            Self::Http(404) => t("Not found. Check the endpoint and model ID."),
            Self::Http(429) => t("Rate limit reached. Try again later."),
            Self::Http(400 | 422) => t("Check the model ID, API type and reasoning effort."),
            Self::Http(300..=399) => t("Enter the final URL. Redirects are disabled."),
            Self::Http(code) => return crate::tr!("AI request failed (HTTP {0}).", code),
            Self::TooLarge => t("The AI response is too large."),
            Self::Invalid => t("Unexpected response. Check the API type."),
            Self::Incomplete => t("The response was cut short."),
        }
        .to_owned()
    }
}

// A provider can echo arbitrary input in an error body. Do not return its text or headers.
impl From<reqwest::Error> for Failure {
    fn from(error: reqwest::Error) -> Self {
        if error.is_timeout() {
            Self::Timeout
        } else {
            Self::Network
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Protocol {
    Chat,
    Responses,
}

struct Endpoint {
    protocol: Protocol,
    url: Url,
    models: Url,
    key: Option<header::HeaderValue>,
}

/// Parse an endpoint before saving it or sending any credentials.
pub fn ai_endpoint(raw: &str) -> Result<Url> {
    let invalid = t("Enter an HTTP or HTTPS endpoint without credentials, query or fragment.");
    let url = Url::parse(raw).ok().context(invalid)?;
    ensure!(
        raw.len() <= 4096
            && !raw.contains(['\\', '\r', '\n', '\t'])
            && raw.split_once("://").is_some_and(|(_, rest)| {
                let authority = rest.split('/').next().unwrap_or_default();
                !authority.is_empty() && !authority.contains('@')
            })
            && matches!(url.scheme(), "http" | "https")
            && url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        invalid
    );
    Ok(url)
}

impl Endpoint {
    fn parse(r: &Value) -> Result<Self> {
        let raw = r["endpoint"].as_str().unwrap_or_default().trim();
        let mut url = ai_endpoint(raw)?;
        let path = url.path().trim_end_matches('/');
        let (base, protocol) = if let Some(base) = path.strip_suffix("/chat/completions") {
            (base, Protocol::Chat)
        } else if let Some(base) = path.strip_suffix("/responses") {
            (base, Protocol::Responses)
        } else {
            let kind = match r["protocol"].as_str().unwrap_or("chat") {
                "" | "chat" => Protocol::Chat,
                "responses" => Protocol::Responses,
                _ => bail!(t("Select an API type.")),
            };
            (if path.is_empty() { "/v1" } else { path }, kind)
        };
        let mut models = url.clone();
        models.set_path(&format!("{base}/models"));
        let suffix = match protocol {
            Protocol::Chat => "chat/completions",
            Protocol::Responses => "responses",
        };
        url.set_path(&format!("{base}/{suffix}"));
        let token = r["apiKey"].as_str().unwrap_or_default().trim();
        let key = if token.is_empty() {
            None
        } else {
            ensure!(
                token.len() <= 8192 && !token.contains(char::is_whitespace),
                t("Invalid API key.")
            );
            let mut header = header::HeaderValue::from_str(&format!("Bearer {token}"))
                .ok()
                .context(t("Invalid API key."))?;
            header.set_sensitive(true);
            Some(header)
        };
        Ok(Self {
            url,
            protocol,
            models,
            key,
        })
    }

    async fn send(&self, body: Option<&Value>) -> Reply<reqwest::Response> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(if body.is_some() { 600 } else { 15 }))
            .build()?;
        let mut request = match body {
            Some(data) => client.post(self.url.clone()).json(data),
            None => client.get(self.models.clone()),
        };
        if let Some(key) = &self.key {
            request = request.header(header::AUTHORIZATION, key.clone());
        }
        let response = request.send().await?;
        if !response.status().is_success() {
            return Err(Failure::Http(response.status().as_u16()));
        }
        Ok(response)
    }
}

async fn json_body(mut response: reqwest::Response) -> Reply<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len() + chunk.len() > BODY_LIMIT {
            return Err(Failure::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| Failure::Invalid)
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context(t("AI service unavailable."))
}

pub(super) fn models(r: &Value) -> Result<Value> {
    let endpoint = Endpoint::parse(r)?;
    let reply = runtime()?
        .block_on(async { json_body(endpoint.send(None).await?).await })
        .map_err(|e| anyhow::anyhow!(e.message()))?;
    let mut models = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(list) = reply["data"].as_array() {
        for item in list {
            if let Some(id) = item["id"].as_str().map(str::trim)
                && options::valid_model(Agent::OpenAi, id)
                && seen.insert(id)
            {
                models.push(id);
            }
            if models.len() == 4096 {
                break;
            }
        }
    }
    ensure!(!models.is_empty(), t("No models found. Enter a model ID."));
    Ok(json!(models))
}

#[derive(Clone)]
pub(super) struct History {
    url: Url,
    key_id: String,
    turns: VecDeque<(String, String)>,
}

impl History {
    fn new(endpoint: &Endpoint, session: Option<&Session>) -> Result<Self> {
        let key_id = vault::hash(endpoint.key.as_ref().map_or(&[], |v| v.as_bytes()));
        if let Some(session) = session {
            let history = session
                .history
                .as_ref()
                .context(t("Conversation unavailable."))?;
            ensure!(
                history.url == endpoint.url && history.key_id == key_id,
                t("Start a new chat for this endpoint or key.")
            );
            return Ok(history.clone());
        }
        Ok(Self {
            url: endpoint.url.clone(),
            key_id,
            turns: VecDeque::new(),
        })
    }

    fn push(&mut self, prompt: String, answer: &str) {
        self.turns.push_back((prompt, answer.to_owned()));
        let mut bytes = self
            .turns
            .iter()
            .map(|(p, a)| p.len() + a.len())
            .sum::<usize>();
        while self.turns.len() > 24 || (bytes > OUTPUT_LIMIT && self.turns.len() > 1) {
            if let Some((p, a)) = self.turns.pop_front() {
                bytes -= p.len() + a.len();
            }
        }
    }

    fn body(&self, protocol: Protocol, selection: options::Selection, prompt: &str) -> Value {
        let mut messages = vec![];
        for (question, answer) in &self.turns {
            messages.push(json!({"role":"user","content":question}));
            messages.push(json!({"role":"assistant","content":answer}));
        }
        messages.push(json!({"role":"user","content":prompt}));
        let mut body = json!({"model":selection.model,"stream":true});
        match protocol {
            Protocol::Chat => {
                body["messages"] = Value::Array(messages);
                if !selection.effort.is_empty() {
                    body["reasoning_effort"] = json!(selection.effort);
                }
            }
            Protocol::Responses => {
                body["input"] = Value::Array(messages);
                body["store"] = json!(false);
                if !selection.effort.is_empty() {
                    body["reasoning"] = json!({"effort":selection.effort});
                }
            }
        }
        body
    }
}

pub(super) fn start(
    root: PathBuf,
    r: &Value,
    prompt: String,
    selection: options::Selection,
    session: Option<&Session>,
) -> Result<Request> {
    let endpoint = Endpoint::parse(r)?;
    let mut history = History::new(&endpoint, session)?;
    let body = history.body(endpoint.protocol, selection, &prompt);
    let session_id = session.map_or_else(id, |s| s.id.clone());
    let response = Arc::new(Mutex::new(Response::default()));
    let out = response.clone();
    let rt = runtime()?;
    let work = rt.spawn(async move {
        let result = match endpoint.send(Some(&body)).await {
            Ok(reply) => receive(endpoint.protocol, reply, &out).await,
            Err(e) => Err(e),
        };
        if let Ok(mut result_state) = out.lock() {
            result_state.done = true;
            if let Err(error) = result {
                result_state.error = Some(error);
            } else if result_state.text.trim().is_empty() {
                result_state.error = Some(Failure::Invalid);
            } else {
                history.push(prompt, &result_state.text);
                result_state.session = session_id;
                result_state.history = Some(history);
            }
        }
    });
    let cancel = work.abort_handle();
    thread::Builder::new()
        .spawn(move || {
            let _ = rt.block_on(work);
        })
        .context(t("AI service unavailable."))?;
    Ok(Request {
        root,
        agent: Agent::OpenAi,
        run: Run::Api(cancel),
        response,
    })
}

fn chat_ended(choice: &Value) -> Reply<bool> {
    match choice["finish_reason"].as_str() {
        None | Some("") => Ok(false),
        Some("stop") => Ok(true),
        Some(_) => Err(Failure::Incomplete),
    }
}

fn final_text(protocol: Protocol, message: &Value) -> Reply<String> {
    if !message["error"].is_null() {
        return Err(Failure::Invalid);
    }
    let mut text = String::new();
    match protocol {
        Protocol::Chat => {
            let choice = &message["choices"][0];
            chat_ended(choice)?;
            let content = &choice["message"]["content"];
            if let Some(s) = content.as_str() {
                text.push_str(s);
            } else if let Some(parts) = content.as_array() {
                for part in parts {
                    if part["type"] == "text"
                        && let Some(s) = part["text"].as_str()
                    {
                        text.push_str(s);
                    }
                }
            }
        }
        Protocol::Responses => {
            if message["status"].as_str().is_some_and(|s| s != "completed") {
                return Err(Failure::Incomplete);
            }
            if let Some(s) = message["output_text"].as_str() {
                text.push_str(s);
            } else if let Some(output) = message["output"].as_array() {
                for item in output {
                    if item["type"] == "message"
                        && item["role"].as_str().is_none_or(|role| role == "assistant")
                        && let Some(parts) = item["content"].as_array()
                    {
                        for part in parts {
                            if part["type"] == "output_text"
                                && let Some(s) = part["text"].as_str()
                            {
                                text.push_str(s);
                            }
                        }
                    }
                }
            }
        }
    }
    if text.len() > OUTPUT_LIMIT {
        Err(Failure::TooLarge)
    } else {
        Ok(text)
    }
}

// Parse complete SSE records after reassembling network chunks, including split UTF-8.
fn event(protocol: Protocol, data: &[u8], out: &Mutex<Response>) -> Reply<bool> {
    if data == b"[DONE]" {
        return if protocol == Protocol::Chat {
            Ok(true)
        } else {
            Err(Failure::Incomplete)
        };
    }
    let v: Value = serde_json::from_slice(data).map_err(|_| Failure::Invalid)?;
    if !v["error"].is_null() {
        return Err(Failure::Invalid);
    }
    let mut state = out.lock().map_err(|_| Failure::Invalid)?;
    let (delta, done) = match protocol {
        Protocol::Chat => {
            let choice = &v["choices"][0];
            (choice["delta"]["content"].as_str(), chat_ended(choice)?)
        }
        Protocol::Responses => match v["type"].as_str() {
            Some("response.output_text.delta") => (v["delta"].as_str(), false),
            Some("response.completed") => {
                let text = final_text(protocol, &v["response"])?;
                if !text.is_empty() {
                    state.text = text;
                }
                return Ok(true);
            }
            Some("response.incomplete") => return Err(Failure::Incomplete),
            Some("response.failed" | "error") => return Err(Failure::Invalid),
            _ => return Ok(false),
        },
    };
    if let Some(s) = delta {
        state.append(s, false);
        if state.failed {
            return Err(Failure::TooLarge);
        }
    }
    Ok(done)
}

async fn receive(
    protocol: Protocol,
    mut reply: reqwest::Response,
    out: &Mutex<Response>,
) -> Reply<()> {
    let streaming = reply
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|s| s.to_str().ok())
        .is_some_and(|s| s.starts_with("text/event-stream"));
    if !streaming {
        let text = final_text(protocol, &json_body(reply).await?)?;
        out.lock().map_err(|_| Failure::Invalid)?.text = text;
        return Ok(());
    }
    let (mut pending, mut record) = (Vec::new(), Vec::new());
    let mut total = 0;
    while let Some(chunk) = reply.chunk().await? {
        total += chunk.len();
        if total > 64 * 1024 * 1024 {
            return Err(Failure::TooLarge);
        }
        for part in chunk.split_inclusive(|b| *b == b'\n') {
            if pending.len() + record.len() + part.len() > BODY_LIMIT {
                return Err(Failure::TooLarge);
            }
            pending.extend_from_slice(part);
            if !pending.ends_with(b"\n") {
                continue;
            }
            let line = pending.trim_ascii_end();
            if line.is_empty() && !record.is_empty() {
                if event(protocol, &record, out)? {
                    return Ok(());
                }
                record.clear();
            } else if let Some(data) = line.strip_prefix(b"data:") {
                if !record.is_empty() {
                    record.push(b'\n');
                }
                record.extend_from_slice(data.trim_ascii_start());
            }
            pending.clear();
        }
    }
    Err(Failure::Incomplete)
}
