use super::*;
use reqwest::blocking::{Client as Http, Response};
use rustls::{ClientConfig, RootCertStore, pki_types::CertificateDer};
use serde::de::DeserializeOwned;
use std::{io::Read, net::TcpStream, sync::Arc, time::Duration};
use tungstenite::{
    Connector, Message, WebSocket, client::IntoClientRequest, protocol::WebSocketConfig,
    stream::MaybeTlsStream,
};

/// Not Debug or Clone: holds a device credential. Keep in OS-protected storage.
pub struct Client {
    http: Http,
    tls: Arc<ClientConfig>,
    identity: Invite,
    budget: TransferBudget,
}

const TIMEOUT: Duration = Duration::from_secs(90);

// The peer answered, but with a certificate that this device does not accept. The HTTP client
// wraps the error of rustls in several others.
fn refused(error: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(tls) = error.downcast_ref::<rustls::Error>() {
        return matches!(tls, rustls::Error::InvalidCertificate(_));
    }
    // An I/O error does not name the error it carries as its source.
    let carried = error
        .downcast_ref::<std::io::Error>()
        .and_then(|error| error.get_ref());
    match carried {
        Some(inner) => refused(inner),
        None => error.source().is_some_and(refused),
    }
}

fn read<T: DeserializeOwned>(response: reqwest::Result<Response>, limit: usize) -> Result<T> {
    let response = response.map_err(|error| {
        if refused(&error) {
            Error::Certificate
        } else {
            Error::Connection
        }
    })?;
    let status = response.status().as_u16();
    if status != 200 && status != 409 {
        return Err(match status {
            401 | 403 => Error::Unauthorized,
            413 => Error::TooLarge,
            status => Error::Http(status),
        });
    }
    let mut bytes = Vec::new();
    response
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::Connection)?;
    if bytes.len() > limit {
        return Err(Error::Protocol);
    }
    if status == 409 {
        return Err(Error::Conflict(decode(&bytes)?));
    }
    decode(&bytes)
}

impl Client {
    pub fn with_budget(mut self, budget: TransferBudget) -> Self {
        self.budget = budget;
        self
    }

    fn from_identity(identity: Invite) -> Result<Self> {
        identity.validate()?;
        let mut roots = RootCertStore::empty();
        if identity.ca.is_empty() {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        } else {
            let der = B64.decode(&identity.ca).map_err(|_| Error::Invalid)?;
            roots
                .add(CertificateDer::from(der))
                .map_err(|_| Error::Invalid)?;
        }
        // Match axum-server's portable ring backend even in hosts with another TLS provider.
        #[allow(
            deprecated,
            reason = "rustls 0.23 ring backend supports the cross-compiled mobile targets"
        )]
        let provider = rustls::crypto::ring::default_provider();
        let tls = ClientConfig::builder_with_provider(Arc::new(provider))
            .with_safe_default_protocol_versions()
            .map_err(|_| Error::Invalid)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let http = Http::builder()
            .use_preconfigured_tls(tls.clone())
            .no_proxy()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .timeout(TIMEOUT)
            .build()
            .map_err(|_| Error::Connection)?;
        Ok(Self {
            http,
            tls: Arc::new(tls),
            identity,
            budget: TransferBudget::default(),
        })
    }

    pub fn pair(invite: &str, device_name: &str) -> Result<Self> {
        Self::pair_with_pin(invite, device_name, "")
    }

    pub fn pair_with_pin(invite: &str, device_name: &str, pin: &str) -> Result<Self> {
        let mut client = Self::from_identity(Invite::parse(invite)?)?;
        let body = encode(&Pair {
            name: device_name.to_owned(),
            vault: client.identity.vault.clone(),
            pin: pin.to_owned(),
        })?;
        let response = client
            .http
            .post(format!("{}/v1/pair", client.origin()))
            .bearer_auth(&client.identity.token)
            .body(body)
            .send();
        let credential: String = read(response, 256)?;
        if !valid_secret(&credential) {
            return Err(Error::Protocol);
        }
        client.identity.token = credential;
        Ok(client)
    }

    pub fn connect(credentials: &str) -> Result<Self> {
        if credentials.len() > 8192 {
            return Err(Error::Invalid);
        }
        Self::from_identity(serde_json::from_str(credentials).map_err(|_| Error::Invalid)?)
    }

    pub fn credentials(&self) -> String {
        serde_json::to_string(&self.identity).expect("string fields are serializable")
    }

    pub fn vault_id(&self) -> &str {
        self.identity.vault_id()
    }
    pub fn origin(&self) -> &str {
        self.identity.origin()
    }

    /// Fetch one ordered page. Persist each change before advancing the cursor.
    pub fn changes(&self, after: i64) -> Result<Vec<Change>> {
        self.page(after, false)
    }

    /// Materialize current versions without replaying superseded edits on first sync.
    pub fn current(&self, after: i64) -> Result<Vec<Change>> {
        self.page(after, true)
    }

    fn page(&self, after: i64, current: bool) -> Result<Vec<Change>> {
        let suffix = if current { "&current=1" } else { "" };
        let response = self
            .http
            .get(format!(
                "{}/v1/changes?after={after}{suffix}",
                self.origin()
            ))
            .timeout(self.budget.remaining(TIMEOUT).ok_or(Error::Connection)?)
            .bearer_auth(&self.identity.token)
            .send();
        let page: Vec<Change> = read(response, MAX_MESSAGE)?;
        let mut expected = after;
        if page.len() > PAGE_SIZE {
            return Err(Error::Protocol);
        }
        for change in &page {
            if change.seq <= expected
                || (!current && change.seq != expected + 1)
                || change.data.as_ref().is_some_and(|d| d.len() > MAX_FILE)
            {
                return Err(Error::Protocol);
            }
            expected = change.seq;
        }
        Ok(page)
    }

    pub fn heads(&self, after: i64) -> Result<Vec<Head>> {
        let response = self
            .http
            .get(format!("{}/v1/heads?after={after}", self.origin()))
            .bearer_auth(&self.identity.token)
            .send();
        let page: Vec<Head> = read(response, 1024 * 1024)?;
        if page.len() > PAGE_SIZE {
            return Err(Error::Protocol);
        }
        let mut last = after;
        for h in &page {
            if h.seq <= last
                || !allowed(&h.path)
                || !h.path.split('/').all(safe_component)
                || h.size.is_some_and(|n| n > MAX_FILE as u64)
            {
                return Err(Error::Protocol);
            }
            last = h.seq;
        }
        Ok(page)
    }

    /// Retry a lost response with the *identical* id, path, base and body.
    pub fn push(&self, id: &str, path: &str, base: i64, data: Option<&[u8]>) -> Result<i64> {
        if data.is_some_and(|d| d.len() > MAX_FILE) {
            return Err(Error::TooLarge);
        }
        let body = encode(&Push {
            id,
            path,
            base,
            data,
        })?;
        let response = self
            .http
            .post(format!("{}/v1/push", self.origin()))
            .timeout(self.budget.remaining(TIMEOUT).ok_or(Error::Connection)?)
            .bearer_auth(&self.identity.token)
            .body(body)
            .send();
        let seq: i64 = read(response, 64)?;
        if seq <= base {
            return Err(Error::Protocol);
        }
        Ok(seq)
    }

    /// Subscribe before fetching the first page to avoid missing a notification.
    pub fn watch(&self) -> Result<Watch> {
        let url = Url::parse(self.origin()).map_err(|_| Error::Invalid)?;
        let mut request = format!("wss://{}/v1/watch", &self.origin()["https://".len()..])
            .into_client_request()
            .map_err(|_| Error::Invalid)?;
        let mut auth = format!("Bearer {}", self.identity.token)
            .parse::<tungstenite::http::HeaderValue>()
            .map_err(|_| Error::Invalid)?;
        auth.set_sensitive(true);
        request.headers_mut().insert("authorization", auth);
        let stream = url
            .socket_addrs(|| Some(443))
            .map_err(|_| Error::Connection)?
            .iter()
            .find_map(|addr| TcpStream::connect_timeout(addr, Duration::from_secs(8)).ok())
            .ok_or(Error::Connection)?;
        stream
            .set_read_timeout(Some(Duration::from_secs(65)))
            .map_err(|_| Error::Connection)?;
        stream
            .set_write_timeout(Some(Duration::from_secs(8)))
            .map_err(|_| Error::Connection)?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(1024))
            .max_frame_size(Some(1024));
        let (socket, _) = tungstenite::client_tls_with_config(
            request,
            stream,
            Some(config),
            Some(Connector::Rustls(self.tls.clone())),
        )
        .map_err(|_| Error::Connection)?;
        Ok(Watch(socket))
    }
}

/// A hint only. Always rescan from the last durable cursor on wake or disconnect.
pub struct Watch(WebSocket<MaybeTlsStream<TcpStream>>);

impl Watch {
    pub fn next_seq(&mut self) -> Result<i64> {
        loop {
            match self.0.read().map_err(|_| Error::Connection)? {
                Message::Text(seq) => return seq.parse().map_err(|_| Error::Protocol),
                Message::Ping(_) | Message::Pong(_) => continue,
                Message::Close(_) => return Err(Error::Connection),
                _ => return Err(Error::Protocol),
            }
        }
    }
}
