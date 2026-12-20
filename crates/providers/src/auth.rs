use super::*;
use sanukite_transport::secret;
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Provider {
    Dropbox,
    Github,
    Onedrive,
    Google,
    Box,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Settings {
    pub provider: Provider,
    pub root: String,
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    #[serde(default)]
    broker: String,
}

impl Settings {
    pub fn validate(&self) -> Result<()> {
        if self.root.is_empty() || self.root.len() > 512 {
            return Err(Error::Invalid);
        }
        match self.provider {
            Provider::Github => {
                let parts: Vec<_> = self.root.split('/').collect();
                if parts.len() != 2
                    || parts.iter().any(|p| {
                        !safe_component(p)
                            || !p
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
                    })
                {
                    return Err(Error::Invalid);
                }
            }
            Provider::Dropbox | Provider::Onedrive if !safe_component(&self.root) => {
                return Err(Error::Invalid);
            }
            Provider::Box if !self.root.bytes().all(|b| b.is_ascii_digit()) => {
                return Err(Error::Invalid);
            }
            Provider::Google
                if !self
                    .root
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) =>
            {
                return Err(Error::Invalid);
            }
            _ => (),
        }
        self.validate_registration()
    }
    fn validate_registration(&self) -> Result<()> {
        if self.client_id.is_empty()
            || self.client_id.len() > 256
            || self.client_id.chars().any(char::is_whitespace)
            || (self.provider == Provider::Box && self.broker.is_empty())
        {
            return Err(Error::Invalid);
        }
        if self.provider != Provider::Github {
            validate_redirect(&self.redirect_uri)?;
        }
        if !self.broker.is_empty() {
            let broker = Url::parse(&self.broker).map_err(|_| Error::Invalid)?;
            if broker.scheme() != "https"
                || broker.origin().ascii_serialization() != self.broker
                || !matches!(self.provider, Provider::Box | Provider::Google)
            {
                return Err(Error::Invalid);
            }
        }
        Ok(())
    }
    fn token_url(&self) -> String {
        if !self.broker.is_empty() {
            return format!("{}/token", self.broker);
        }
        match self.provider {
            Provider::Dropbox => "https://api.dropboxapi.com/oauth2/token",
            Provider::Github => "https://github.com/login/oauth/access_token",
            Provider::Onedrive => "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            Provider::Google => "https://oauth2.googleapis.com/token",
            Provider::Box => unreachable!("broker required"),
        }
        .into()
    }
}

/// Return only the public registration fields. The destination always comes
/// from the person connecting this Vault, never from a bundled configuration.
pub fn desktop_preset(catalog: &Value, name: &str) -> Result<Value> {
    let provider: Provider = serde_json::from_value(json!(name)).map_err(|_| Error::Invalid)?;
    let entries = catalog.as_object().ok_or(Error::Invalid)?;
    let Some(entry) = entries.get(name) else {
        return Ok(Value::Null);
    };
    let fields = entry.as_object().ok_or(Error::Invalid)?;
    if fields.iter().any(|(key, v)| {
        !v.is_string() || !matches!(key.as_str(), "client_id" | "redirect_uri" | "broker")
    }) {
        return Err(Error::Invalid);
    }
    let settings = Settings {
        provider,
        root: String::new(),
        client_id: entry["client_id"].as_str().unwrap_or_default().to_owned(),
        redirect_uri: entry["redirect_uri"]
            .as_str()
            .unwrap_or("http://127.0.0.1:47838/callback")
            .to_owned(),
        broker: entry["broker"].as_str().unwrap_or_default().to_owned(),
    };
    settings.validate_registration()?;
    Ok(
        json!({"client_id":settings.client_id,"redirect_uri":settings.redirect_uri,"broker":settings.broker}),
    )
}

#[derive(Serialize, Deserialize)]
struct Pending<T = Settings> {
    settings: T,
    state: String,
    verifier: String,
    device_code: String,
    interval: u64,
    expires: u64,
}

impl<T> Pending<T> {
    fn new(settings: T) -> Result<Self> {
        Ok(Self {
            settings,
            state: nonce()?,
            verifier: nonce()?,
            device_code: String::new(),
            interval: 0,
            expires: now()? + 900,
        })
    }
    fn authorize_url(
        &self,
        endpoint: &str,
        client_id: &str,
        redirect: &str,
        scope: &str,
        pkce: bool,
    ) -> Result<Url> {
        let mut url = Url::parse(endpoint).map_err(|_| Error::Invalid)?;
        let mut q = url.query_pairs_mut();
        q.append_pair("client_id", client_id)
            .append_pair("redirect_uri", redirect)
            .append_pair("response_type", "code")
            .append_pair("state", &self.state);
        if !scope.is_empty() {
            q.append_pair("scope", scope);
        }
        if pkce {
            q.append_pair("code_challenge_method", "S256").append_pair(
                "code_challenge",
                &secret(Sha256::digest(self.verifier.as_bytes()).into()),
            );
        }
        drop(q);
        Ok(url)
    }
}

fn validate_redirect(value: &str) -> Result<()> {
    let redirect = Url::parse(value).map_err(|_| Error::Invalid)?;
    let loopback =
        redirect.scheme() == "http" && matches!(redirect.host_str(), Some("127.0.0.1" | "[::1]"));
    if !(loopback || redirect.scheme() == "https" || redirect.scheme().contains('.'))
        || !redirect.username().is_empty()
        || redirect.password().is_some()
        || redirect.query().is_some()
        || redirect.fragment().is_some()
    {
        return Err(Error::Invalid);
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
pub(super) struct Credentials {
    pub settings: Settings,
    pub access: String,
    refresh_token: Option<String>,
    pub expires: Option<u64>,
}

fn now() -> Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|v| v.as_secs())
        .map_err(|_| Error::Invalid)
}
fn nonce() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| Error::Invalid)?;
    Ok(secret(bytes))
}

fn serialize<T: Serialize>(v: &T) -> Result<String> {
    serde_json::to_string(v).map_err(|_| Error::Invalid)
}

pub fn begin(settings: &Value) -> Result<Value> {
    start(&Network::new()?, settings)
}

fn start(net: &Network, settings: &Value) -> Result<Value> {
    let settings: Settings =
        serde_json::from_value(settings.clone()).map_err(|_| Error::Invalid)?;
    settings.validate()?;
    let mut pending = Pending::new(settings)?;
    let s = &pending.settings;
    let (endpoint, scope) = match s.provider {
        Provider::Github => {
            let value = net.json(
                net.http
                    .post("https://github.com/login/device/code")
                    .header("Accept", "application/json")
                    .form(&[("client_id", &s.client_id)]),
            )?;
            pending.device_code = text(&value, "device_code")?.into();
            pending.interval = value["interval"].as_u64().unwrap_or(5).max(5);
            pending.expires = now()? + value["expires_in"].as_u64().unwrap_or(900).min(900);
            if text(&value, "verification_uri")? != "https://github.com/login/device" {
                return Err(Error::Invalid);
            }
            return Ok(
                json!({"url":value["verification_uri"],"user_code":text(&value,"user_code")?,
                "interval":pending.interval, "pending":serialize(&pending)?}),
            );
        }
        Provider::Dropbox => (
            "https://www.dropbox.com/oauth2/authorize",
            "files.metadata.read files.content.read files.content.write",
        ),
        Provider::Onedrive => (
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            "offline_access Files.ReadWrite.AppFolder",
        ),
        Provider::Google => (
            "https://accounts.google.com/o/oauth2/v2/auth",
            "https://www.googleapis.com/auth/drive.file",
        ),
        Provider::Box => ("https://account.box.com/api/oauth2/authorize", ""),
    };
    let mut url = pending.authorize_url(
        endpoint,
        &s.client_id,
        &s.redirect_uri,
        scope,
        s.provider != Provider::Box,
    )?;
    {
        let mut q = url.query_pairs_mut();
        match s.provider {
            Provider::Dropbox => {
                q.append_pair("token_access_type", "offline");
            }
            Provider::Google => {
                q.append_pair("access_type", "offline")
                    .append_pair("prompt", "consent");
            }
            _ => (),
        }
    }
    Ok(json!({"url":url.as_str(),"pending":serialize(&pending)?}))
}

fn exchange(
    net: &Network,
    s: &Settings,
    fields: &[(&str, &str)],
    old_refresh: Option<&str>,
    interval: u64,
) -> Result<String> {
    let response = net.send(
        net.http
            .post(s.token_url())
            .header("Accept", "application/json")
            .form(fields),
    )?;
    let raw = if response.status == 400 {
        response.bytes
    } else {
        response.checked()?.bytes
    };
    let value: Value = serde_json::from_slice(&raw).map_err(|_| Error::Incomplete)?;
    if let Some(error) = value["error"].as_str() {
        return Err(match error {
            "authorization_pending" => Error::Retry(interval),
            "slow_down" => Error::Retry(interval.saturating_add(5)),
            _ => Error::Unauthorized,
        });
    }
    let access = text(&value, "access_token")?.to_owned();
    let refresh_token = value["refresh_token"]
        .as_str()
        .or(old_refresh)
        .map(String::from);
    let expires = value["expires_in"]
        .as_u64()
        .map(|sec| now().map(|t| t.saturating_add(sec)))
        .transpose()?;
    serialize(&Credentials {
        settings: s.clone(),
        access,
        refresh_token,
        expires,
    })
}

pub fn complete(pending: &str, callback: &str) -> Result<String> {
    finish(&Network::new()?, pending, callback)
}

fn finish(net: &Network, pending: &str, callback: &str) -> Result<String> {
    let p: Pending = serde_json::from_str(pending).map_err(|_| Error::Invalid)?;
    p.settings.validate()?;
    if now()? >= p.expires {
        return Err(Error::Unauthorized);
    }
    let s = &p.settings;
    if s.provider == Provider::Github {
        return exchange(
            net,
            s,
            &[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", &s.client_id),
                ("device_code", &p.device_code),
            ],
            None,
            p.interval,
        );
    }
    let code = callback_code(callback, &s.redirect_uri, &p.state)?;
    let mut fields: Vec<(&str, &str)> = vec![
        ("grant_type", "authorization_code"),
        ("client_id", &s.client_id),
        ("code", &code),
        ("redirect_uri", &s.redirect_uri),
    ];
    if s.provider != Provider::Box {
        fields.push(("code_verifier", &p.verifier));
    }
    exchange(net, s, &fields, None, 0)
}

fn callback_code(callback: &str, redirect: &str, state: &str) -> Result<String> {
    let mut url = Url::parse(callback).map_err(|_| Error::Invalid)?;
    let mut args = HashMap::new();
    for (key, value) in url.query_pairs() {
        if args.insert(key.into_owned(), value.into_owned()).is_some() {
            return Err(Error::Invalid);
        }
    }
    url.set_query(None);
    if url != Url::parse(redirect).map_err(|_| Error::Invalid)?
        || args.get("state").map(String::as_str) != Some(state)
        || args.contains_key("error")
    {
        return Err(Error::Invalid);
    }
    args.remove("code")
        .filter(|c| !c.is_empty())
        .ok_or(Error::Unauthorized)
}

#[derive(Serialize, Deserialize)]
struct Oidc {
    #[serde(default)]
    authorize_url: String,
    token_url: String,
    client_id: String,
    #[serde(default)]
    redirect_uri: String,
    scope: String,
    #[serde(default)]
    audience: String,
    #[serde(default)]
    device_url: String,
    #[serde(default)]
    verification_origin: String,
}
impl Oidc {
    fn endpoint(value: &str) -> Result<()> {
        let url = Url::parse(value).map_err(|_| Error::Invalid)?;
        if url.scheme() != "https"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err(Error::Invalid);
        }
        Ok(())
    }
    fn validate(&self, device: bool) -> Result<()> {
        if self.client_id.is_empty() || !self.scope.split_ascii_whitespace().any(|s| s == "openid")
        {
            return Err(Error::Invalid);
        }
        let start = if device {
            &self.device_url
        } else {
            &self.authorize_url
        };
        Self::endpoint(start)?;
        Self::endpoint(&self.token_url)?;
        if device {
            let origin = Url::parse(&self.verification_origin).map_err(|_| Error::Invalid)?;
            if origin.scheme() != "https"
                || origin.origin().ascii_serialization() != self.verification_origin
            {
                return Err(Error::Invalid);
            }
            Ok(())
        } else {
            validate_redirect(&self.redirect_uri)
        }
    }
    fn grant(&self, net: &Network, fields: &[(&str, &str)], old: Option<&str>) -> Result<Value> {
        self.validate(self.authorize_url.is_empty())?;
        let response = net.send(
            net.http
                .post(&self.token_url)
                .header("Accept", "application/json")
                .form(fields),
        )?;
        if response.status == 400 {
            return Err(Error::Unauthorized);
        }
        let raw = response.json()?;
        self.tokens(&raw, old)
    }
    fn tokens(&self, raw: &Value, old: Option<&str>) -> Result<Value> {
        let token = text(raw, "access_token")?;
        let refresh = match raw["refresh_token"].as_str().or(old) {
            Some(value) => serialize(&json!({"settings":self,"refresh":value}))?,
            None => String::new(),
        };
        Ok(json!({"token":token,"refresh":refresh}))
    }
}
pub fn oidc_begin(settings: &Value) -> Result<Value> {
    let s: Oidc = serde_json::from_value(settings.clone()).map_err(|_| Error::Invalid)?;
    s.validate(false)?;
    let p = Pending::new(s)?;
    let s = &p.settings;
    let mut url = p.authorize_url(
        &s.authorize_url,
        &s.client_id,
        &s.redirect_uri,
        &s.scope,
        true,
    )?;
    if !s.audience.is_empty() {
        url.query_pairs_mut().append_pair("audience", &s.audience);
    }
    Ok(json!({"url":url.as_str(),"pending":serialize(&p)?}))
}

mod device;
pub use device::{device_begin, device_poll, device_subject, validate_device};
pub fn oidc_complete(pending: &str, callback: &str) -> Result<Value> {
    oidc_finish(&Network::new()?, pending, callback)
}
fn oidc_finish(net: &Network, pending: &str, callback: &str) -> Result<Value> {
    let p: Pending<Oidc> = serde_json::from_str(pending).map_err(|_| Error::Invalid)?;
    if now()? >= p.expires {
        return Err(Error::Unauthorized);
    }
    let s = &p.settings;
    let code = callback_code(callback, &s.redirect_uri, &p.state)?;
    s.grant(
        net,
        &[
            ("grant_type", "authorization_code"),
            ("client_id", &s.client_id),
            ("redirect_uri", &s.redirect_uri),
            ("code", &code),
            ("code_verifier", &p.verifier),
        ],
        None,
    )
}
pub fn oidc_refresh(refresh: &str) -> Result<Value> {
    oidc_renew(&Network::new()?, refresh)
}
fn oidc_renew(net: &Network, refresh: &str) -> Result<Value> {
    #[derive(Deserialize)]
    struct Saved {
        settings: Oidc,
        refresh: String,
    }
    let data: Saved = serde_json::from_str(refresh).map_err(|_| Error::Invalid)?;
    data.settings.grant(
        net,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &data.settings.client_id),
            ("refresh_token", &data.refresh),
        ],
        Some(&data.refresh),
    )
}

/// Persist the new JSON immediately, including the rotated refresh token.
pub fn refresh(credentials: &str) -> Result<String> {
    let auth: Credentials = serde_json::from_str(credentials).map_err(|_| Error::Invalid)?;
    auth.settings.validate()?;
    if auth.settings.provider == Provider::Github {
        return Err(Error::Unauthorized);
    }
    let token = auth.refresh_token.as_deref().ok_or(Error::Unauthorized)?;
    exchange(
        &Network::new()?,
        &auth.settings,
        &[
            ("grant_type", "refresh_token"),
            ("client_id", &auth.settings.client_id),
            ("refresh_token", token),
        ],
        Some(token),
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn oidc_rotation_and_endpoint_restriction() {
        let mut settings = json!({"authorize_url":"https://id.example/auth","token_url":"https://id.example/token",
            "client_id":"public","redirect_uri":"app.sanukite:/callback","scope":"openid offline_access","audience":"sync"});
        let auth = oidc_begin(&settings).unwrap();
        assert!(text(&auth, "url").unwrap().contains("audience=sync"));
        let pending = text(&auth, "pending").unwrap();
        let p: Pending<Oidc> = serde_json::from_str(pending).unwrap();
        let mut net = Network::new().unwrap();
        net.mock = Some(Box::new(move |req| {
            let form = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
            let bytes = if form.contains("grant_type=refresh_token") {
                assert!(form.contains("refresh_token=first"));
                br#"{"access_token":"two","refresh_token":"rotated"}"#.to_vec()
            } else {
                assert!(form.contains(&format!("code_verifier={}", p.verifier)));
                br#"{"access_token":"one","refresh_token":"first"}"#.to_vec()
            };
            Ok(Response {
                status: 200,
                headers: HeaderMap::new(),
                bytes,
            })
        }));
        let raw = oidc_finish(
            &net,
            pending,
            &format!("app.sanukite:/callback?state={}&code=abc", p.state),
        )
        .unwrap();
        assert_eq!(raw["token"], "one");
        let next = oidc_renew(&net, text(&raw, "refresh").unwrap()).unwrap();
        assert_eq!(next["token"], "two");
        assert!(text(&next, "refresh").unwrap().contains("rotated"));
        settings["token_url"] = json!("http://id.example/token");
        assert!(matches!(oidc_begin(&settings), Err(Error::Invalid)));
    }
    #[test]
    fn dropbox_verifier_never_leaves_the_client_before_a_matching_redirect() {
        let net = Network::new().unwrap();
        let params = json!({"provider":"dropbox","client_id":"test-app","redirect_uri":"http://127.0.0.1:8844/ok","root":"仕事"});
        let authorization = start(&net, &params).unwrap();
        let opaque = authorization["pending"].as_str().unwrap();
        let pending: Pending = serde_json::from_str(opaque).unwrap();
        let url = authorization["url"].as_str().unwrap();
        assert!(!url.contains(&pending.verifier));
        assert!(url.contains(&secret(Sha256::digest(pending.verifier.as_bytes()).into())));
        assert!(matches!(
            finish(&net, opaque, "http://127.0.0.1:8844/ok?code=x&state=wrong"),
            Err(Error::Invalid)
        ));
        let callback = format!("http://127.0.0.1:8844/ok?code=x&state={}", pending.state);
        let mut net = net;
        net.mock = Some(Box::new(move |req| {
            assert_eq!(
                req.url().as_str(),
                "https://api.dropboxapi.com/oauth2/token"
            );
            let raw = std::str::from_utf8(req.body().unwrap().as_bytes().unwrap()).unwrap();
            assert!(raw.contains(&format!("code_verifier={}", pending.verifier)));
            assert!(!raw.contains("client_secret"));
            Ok(Response {
                status: 200,
                headers: HeaderMap::new(),
                bytes: br#"{"access_token":"test","refresh_token":"next"}"#.to_vec(),
            })
        }));
        let credentials = finish(&net, opaque, &callback).unwrap();
        assert!(Client::connect(&credentials).is_ok());
    }
}
