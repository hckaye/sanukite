//! Adapters for user-selected external Markdown storage.
use reqwest::{
    Url,
    blocking::{Client as Http, RequestBuilder},
    header::HeaderMap,
};
use sanukite_transport::{MAX_FILE, allowed, safe_component};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, io::Read, time::Duration};

mod auth;
mod dropbox;
mod folders;
mod github;
mod google;
#[cfg(test)]
mod tests;
use auth::{Credentials, Provider};
pub use auth::{begin, complete, desktop_preset, oidc_begin, oidc_complete, oidc_refresh, refresh};
pub use auth::{device_begin, device_poll, device_subject, validate_device};
pub use github::Edit;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("同期先の設定または認可情報が無効です")]
    Invalid,
    #[error("再認可が必要です")]
    Unauthorized,
    #[error("同期先の版が変わりました。差分を取り直してください")]
    Conflict,
    #[error("安全に上書きできないため、別名で保存してください")]
    Manual,
    #[error("同期先からの応答が不完全です")]
    Incomplete,
    #[error("{0} 秒以上待ってから再試行してください")]
    Retry(u64),
    #[error("添付ファイルのサイズが上限を超えています")]
    TooLarge,
    #[error("同期先に接続できません")]
    Network,
    #[error("同期先が HTTP {0} を返しました")]
    Http(u16),
}

impl Error {
    /// Whether the same request can succeed later without a decision of the user.
    pub fn temporary(&self) -> bool {
        match self {
            Self::Network | Self::Retry(_) | Self::Conflict => true,
            Self::Http(status) => matches!(status, 408 | 425 | 429 | 500..=599),
            Self::Invalid
            | Self::Unauthorized
            | Self::Manual
            | Self::Incomplete
            | Self::TooLarge => false,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub version: String,
    pub id: String,
    #[serde(default)]
    pub size: Option<u64>,
}

fn entry_size(meta: &Value) -> Option<u64> {
    meta["size"]
        .as_u64()
        .or_else(|| meta["size"].as_str()?.parse().ok())
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub entries: Vec<Entry>,
    #[serde(default)]
    pub cursor: Option<String>,
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    value[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or(Error::Incomplete)
}
fn items<'a>(value: &'a Value, key: &str) -> Result<&'a [Value]> {
    value[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or(Error::Incomplete)
}
fn valid_path(path: &str) -> bool {
    path.len() <= 4096 && path.split('/').all(safe_component) && allowed(path)
}
fn segment(value: &str) -> Result<String> {
    if value.is_empty() || matches!(value, "." | "..") {
        return Err(Error::Invalid);
    }
    let mut url = Url::parse("https://local.invalid/").map_err(|_| Error::Invalid)?;
    url.path_segments_mut()
        .map_err(|_| Error::Invalid)?
        .pop_if_empty()
        .push(value);
    Ok(url.path()[1..].to_string())
}

struct Response {
    status: u16,
    headers: HeaderMap,
    bytes: Vec<u8>,
}
impl Response {
    fn checked(self) -> Result<Self> {
        match self.status {
            200..=299 => Ok(self),
            401 => Err(Error::Unauthorized),
            409 | 412 => Err(Error::Conflict),
            429 | 503 => Err(Error::Retry(
                self.headers
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok()?.parse().ok())
                    .unwrap_or(60),
            )),
            n => Err(Error::Http(n)),
        }
    }
    fn json(self) -> Result<Value> {
        serde_json::from_slice(&self.checked()?.bytes).map_err(|_| Error::Incomplete)
    }
}

struct Network {
    http: Http,
    budget: sanukite_transport::TransferBudget,
    #[cfg(test)]
    mock: Option<Box<dyn Fn(reqwest::blocking::Request) -> Result<Response>>>,
}

impl Network {
    const TIMEOUT: Duration = Duration::from_secs(120);
    fn new() -> Result<Self> {
        Ok(Self {
            budget: Default::default(),
            http: Http::builder()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .connect_timeout(Duration::from_secs(10))
                .timeout(Self::TIMEOUT)
                .user_agent("Sanukite/0.1")
                .build()
                .map_err(|_| Error::Network)?,
            #[cfg(test)]
            mock: None,
        })
    }
    fn send(&self, request: RequestBuilder) -> Result<Response> {
        let timeout = self.budget.remaining(Self::TIMEOUT).ok_or(Error::Network)?;
        let req = request
            .timeout(timeout)
            .build()
            .map_err(|_| Error::Invalid)?;
        #[cfg(test)]
        if let Some(mock) = &self.mock {
            return mock(req);
        }
        let response = self.http.execute(req).map_err(|_| Error::Network)?;
        let status = response.status().as_u16();
        let headers = response.headers().clone();
        let limit = MAX_FILE * 2;
        let mut bytes = Vec::new();
        response
            .take(limit as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Network)?;
        if bytes.len() > limit {
            return Err(Error::TooLarge);
        }
        Ok(Response {
            status,
            headers,
            bytes,
        })
    }
    fn json(&self, req: RequestBuilder) -> Result<Value> {
        self.send(req)?.json()
    }
}

#[derive(Default)]
struct Listing {
    folders: HashMap<String, String>,
    files: HashMap<String, Entry>,
    id: String,
    cursor: Option<String>,
    branch: String,
    head: String,
}
impl Listing {
    fn add(&mut self, entry: Entry) -> Result<()> {
        if !valid_path(&entry.path) {
            return Err(Error::Invalid);
        }
        if self.folders.contains_key(&entry.path)
            || self.files.insert(entry.path.clone(), entry).is_some()
        {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    fn view(&self) -> Snapshot {
        let mut entries: Vec<_> = self.files.values().cloned().collect();
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Snapshot {
            id: self.id.clone(),
            entries,
            cursor: self.cursor.clone(),
        }
    }
}

/// Blocking, worker-thread client. Keep the token and OAuth pending state outside the Vault.
pub struct Client {
    net: Network,
    auth: Credentials,
    listing: std::cell::RefCell<Listing>,
    displaced: std::cell::RefCell<Vec<Vec<u8>>>,
}

impl Client {
    pub fn with_budget(mut self, budget: sanukite_transport::TransferBudget) -> Self {
        self.net.budget = budget;
        self
    }

    pub fn connect(credentials: &str) -> Result<Self> {
        let auth: Credentials = serde_json::from_str(credentials).map_err(|_| Error::Invalid)?;
        auth.settings.validate()?;
        Ok(Self {
            net: Network::new()?,
            auth,
            listing: Default::default(),
            displaced: Default::default(),
        })
    }
    pub fn credentials(&self) -> String {
        serde_json::to_string(&self.auth).expect("string-only credentials")
    }
    pub fn expires_at(&self) -> Option<u64> {
        self.auth.expires
    }
    fn root(&self) -> &str {
        &self.auth.settings.root
    }
    fn provider(&self) -> Provider {
        self.auth.settings.provider
    }
    fn send(&self, req: RequestBuilder) -> Result<Response> {
        self.net.send(req.bearer_auth(&self.auth.access))
    }
    fn json(&self, req: RequestBuilder) -> Result<Value> {
        self.send(req)?.json()
    }
    fn http(&self) -> &Http {
        &self.net.http
    }
    pub fn snapshot(&self) -> Result<Snapshot> {
        self.listing.replace(Listing::default());
        let listing = match self.provider() {
            Provider::Dropbox => self.dropbox_list(None)?,
            Provider::Github => self.github_list()?,
            _ => self.folder_list()?,
        };
        let view = listing.view();
        self.listing.replace(listing);
        Ok(view)
    }
    pub fn changes(&self, previous: &Snapshot) -> Result<Snapshot> {
        if self.provider() != Provider::Dropbox || previous.cursor.is_none() {
            return self.snapshot();
        }
        self.listing.replace(Listing::default());
        let new = match self.dropbox_list(Some(previous)) {
            Err(Error::Conflict) => self.dropbox_list(None)?,
            result => result?,
        };
        if new.id != previous.id {
            return Err(Error::Conflict);
        }
        let view = new.view();
        self.listing.replace(new);
        Ok(view)
    }
    fn require_base(&self, path: &str, base: Option<&Entry>) -> Result<()> {
        if !valid_path(path) {
            return Err(Error::Invalid);
        }
        let listing = self.listing.borrow();
        if listing.id.is_empty() || listing.files.get(path) != base {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub fn read(&self, entry: &Entry) -> Result<Vec<u8>> {
        self.require_base(&entry.path, Some(entry))?;
        let bytes = match self.provider() {
            Provider::Dropbox => self.dropbox_read(entry)?,
            Provider::Github => self.github_read(entry)?,
            _ => self.folder_read(entry)?,
        };
        if bytes.len() > MAX_FILE {
            return Err(Error::TooLarge);
        }
        Ok(bytes)
    }
    /// Versions of the last written file that another device saved in the same moment and that
    /// the write replaced. Store them before the next write.
    pub fn take_displaced(&self) -> Vec<Vec<u8>> {
        self.displaced.take()
    }
    pub fn write(
        &self,
        path: &str,
        base: Option<&Entry>,
        data: Option<&[u8]>,
    ) -> Result<Option<Entry>> {
        self.require_base(path, base)?;
        if data.is_some_and(|d| d.len() > MAX_FILE) {
            return Err(Error::TooLarge);
        }
        if data.is_none() && base.is_none() {
            return Ok(None);
        }
        let result = match self.provider() {
            Provider::Dropbox => self.dropbox_write(path, base, data)?,
            Provider::Github => self.github_write(path, base, data)?,
            _ => self.folder_write(path, base, data)?,
        };
        let mut listing = self.listing.borrow_mut();
        listing.files.remove(path);
        if let Some(entry) = &result {
            listing.add(entry.clone())?;
        }
        Ok(result)
    }
}
