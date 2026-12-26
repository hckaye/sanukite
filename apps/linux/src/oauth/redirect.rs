use anyhow::{Context, Result, ensure};
use sanukite::i18n::t;
use std::{borrow::Cow, collections::HashMap, net::SocketAddr};
use url::{Position, Url};

pub(super) const MAX_REQUEST: usize = 16_384;

// Bound to this authorization only. The core independently verifies state and
// the redirect before it redeems the authorization code.
pub(super) struct Redirect<'a> {
    registered: &'a str,
    uri: Url,
    state: String,
    pub endpoint: Option<SocketAddr>,
}

fn fields(query: &str) -> Option<HashMap<Cow<'_, str>, Cow<'_, str>>> {
    let mut fields = HashMap::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        if key.is_empty() || fields.insert(key, value).is_some() {
            return None;
        }
    }
    Some(fields)
}

impl<'a> Redirect<'a> {
    pub fn new(registered: &'a str, login: &Url) -> Result<Self> {
        let invalid = t("Invalid redirect URI.");
        let mut args = login.query().and_then(fields).context(invalid)?;
        let state = args.remove("state").context(invalid)?.into_owned();
        let uri = Url::parse(registered).context(invalid)?;
        ensure!(
            !state.is_empty()
                && args.get("redirect_uri").is_some_and(|v| v == registered)
                && uri.username().is_empty()
                && uri.password().is_none()
                && uri.query().is_none()
                && uri.fragment().is_none(),
            invalid
        );
        // RFC 8252 §7.3. Never resolve hostnames or listen on a wildcard address.
        let endpoint = if uri.scheme() == "http" {
            let ip = match uri.host_str() {
                Some("127.0.0.1") => std::net::Ipv4Addr::LOCALHOST.into(),
                Some("[::1]") => std::net::Ipv6Addr::LOCALHOST.into(),
                _ => anyhow::bail!(t("Use a loopback IP for the sign-in redirect.")),
            };
            let port = uri.port_or_known_default().context(invalid)?;
            ensure!(
                port > 0
                    && (uri.as_str() == registered || uri.as_str() == format!("{registered}/")),
                invalid
            );
            Some(SocketAddr::new(ip, port))
        } else {
            ensure!(
                uri.scheme() == "https" || uri.scheme().contains('.'),
                invalid
            );
            None
        };
        Ok(Self {
            registered,
            uri,
            state,
            endpoint,
        })
    }

    fn matches(&self, query: &str) -> bool {
        if query.contains('#') || query.chars().any(char::is_control) {
            return false;
        }
        let Some(args) = fields(query) else {
            return false;
        };
        args.get("state").is_some_and(|s| s == &self.state)
            && matches!(
                (args.get("code"), args.get("error")),
                (Some(value), None) | (None, Some(value)) if !value.is_empty()
            )
    }

    pub fn manual(&self, callback: &str) -> Result<String> {
        ensure!(
            self.endpoint.is_none()
                && callback.len() <= MAX_REQUEST
                && callback
                    .split_once('?')
                    .is_some_and(|(uri, query)| { uri == self.registered && self.matches(query) }),
            t("Paste the complete redirect URL from this sign-in.")
        );
        Ok(callback.to_owned())
    }

    pub fn request(&self, bytes: &[u8]) -> Option<String> {
        self.endpoint?;
        if bytes.len() > MAX_REQUEST || !bytes.ends_with(b"\r\n\r\n") {
            return None;
        }
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut req = httparse::Request::new(&mut headers);
        if req.parse(bytes).ok()? != httparse::Status::Complete(bytes.len())
            || req.method != Some("GET")
            || req.version != Some(1)
        {
            return None;
        }
        let mut host = None;
        for header in req.headers.iter() {
            if header.name.eq_ignore_ascii_case("content-length")
                || header.name.eq_ignore_ascii_case("transfer-encoding")
                || header.name.eq_ignore_ascii_case("host") && host.replace(header.value).is_some()
            {
                return None;
            }
        }
        let (path, query) = req.path?.split_once('?')?;
        (host? == self.uri[Position::BeforeHost..Position::AfterPort].as_bytes()
            && path == self.uri.path()
            && self.matches(query))
        .then(|| format!("{}?{query}", self.registered))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn login(registered: &str) -> Url {
        Url::parse_with_params(
            "https://example.invalid/auth",
            [("state", "xyz"), ("redirect_uri", registered)],
        )
        .unwrap()
    }

    #[test]
    fn loopback_request_is_bound_to_this_browser_flow() {
        for host in ["127.0.0.1:47838", "[::1]:47838"] {
            let registered = format!("http://{host}/callback");
            let redirect = Redirect::new(&registered, &login(&registered)).unwrap();
            let valid =
                format!("GET /callback?state=xyz&code=e%2By HTTP/1.1\r\nHost: {host}\r\n\r\n");
            assert_eq!(
                redirect.request(valid.as_bytes()),
                Some(format!("{registered}?state=xyz&code=e%2By"))
            );
            for bad in [
                valid.replace("xyz", "abc"),
                valid.replace("xyz", "abc&%73tate=xyz"),
                valid.replace(host, "localhost:47838"),
                valid.replace("callback", "other"),
                valid.replace("Host:", &format!("Host: {host}\r\nHost:")),
                valid.replace("code=", "error=denied&code="),
                valid.replace("GET", "POST"),
                valid.replace("Host:", "Content-Length: 1\r\nHost:"),
            ] {
                assert!(redirect.request(bad.as_bytes()).is_none());
            }
        }
        for bad in [
            "http://0.0.0.0:3456/x",
            "http://localhost:3456/x",
            "http://127.1:3456/x",
            "http://127.0.0.1:0/x",
        ] {
            assert!(Redirect::new(bad, &login(bad)).is_err());
        }
    }

    #[test]
    fn manual_paste_requires_exact_uri_and_current_state() {
        let uri = "app.sanukite:/return";
        let redirect = Redirect::new(uri, &login(uri)).unwrap();
        assert!(redirect.manual(&format!("{uri}?state=xyz&code=ok")).is_ok());
        assert!(
            redirect
                .manual(&format!("{uri}?state=old&code=ok"))
                .is_err()
        );
        assert!(
            redirect
                .manual(&format!("{uri}/?state=xyz&code=ok"))
                .is_err()
        );
        assert!(Redirect::new(uri, &login("https://wrong.invalid/")).is_err());
    }
}
