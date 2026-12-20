//! RFC 8628. Only the verification URI goes into the QR. The opaque pending
//! value contains a device secret and never leaves the requesting process.
use super::*;

pub fn validate_device(settings: &Value) -> Result<()> {
    let s: Oidc = serde_json::from_value(settings.clone()).map_err(|_| Error::Invalid)?;
    if let Some(endpoint) = settings.get("userinfo_url") {
        Oidc::endpoint(endpoint.as_str().ok_or(Error::Invalid)?)?;
    }
    s.validate(true)
}

pub fn device_begin(settings: &Value) -> Result<Value> {
    start_device(&Network::new()?, settings)
}
fn start_device(net: &Network, settings: &Value) -> Result<Value> {
    let s: Oidc = serde_json::from_value(settings.clone()).map_err(|_| Error::Invalid)?;
    s.validate(true)?;
    let mut form = vec![("client_id", &s.client_id), ("scope", &s.scope)];
    if !s.audience.is_empty() {
        form.push(("audience", &s.audience));
    }
    let raw = net.json(
        net.http
            .post(&s.device_url)
            .header("Accept", "application/json")
            .form(&form),
    )?;
    let user = text(&raw, "user_code")?;
    let url = text(&raw, "verification_uri")?;
    let qr = raw["verification_uri_complete"].as_str().unwrap_or(url);
    for input in [url, qr] {
        let parsed = Url::parse(input).map_err(|_| Error::Invalid)?;
        if parsed.origin().ascii_serialization() != s.verification_origin
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || input.len() > 1800
            || input.chars().any(char::is_control)
        {
            return Err(Error::Invalid);
        }
    }
    if user.len() > 64 || user.chars().any(char::is_control) {
        return Err(Error::Invalid);
    }
    let mut pending = Pending::new(s)?;
    pending.device_code = text(&raw, "device_code")?.into();
    pending.interval = raw["interval"].as_u64().unwrap_or(5).max(5);
    let ttl = raw["expires_in"]
        .as_u64()
        .ok_or(Error::Incomplete)?
        .min(900);
    if pending.interval >= ttl {
        return Err(Error::Invalid);
    }
    pending.expires = now()? + ttl;
    Ok(
        json!({"url":url,"qr_url":qr,"user_code":user,"interval":pending.interval,
        "expires":pending.expires,"pending":serialize(&pending)?}),
    )
}

pub fn device_poll(pending: &str) -> Result<Value> {
    poll(&Network::new()?, pending)
}
fn poll(net: &Network, pending: &str) -> Result<Value> {
    let mut p: Pending<Oidc> = serde_json::from_str(pending).map_err(|_| Error::Invalid)?;
    let s = &p.settings;
    s.validate(true)?;
    if p.device_code.is_empty() || now()? >= p.expires {
        return Err(Error::Unauthorized);
    }
    let response = net.send(
        net.http
            .post(&s.token_url)
            .header("Accept", "application/json")
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
                ("client_id", s.client_id.as_str()),
                ("device_code", p.device_code.as_str()),
            ]),
    )?;
    if matches!(response.status, 400 | 403) {
        let error: Value =
            serde_json::from_slice(&response.bytes).map_err(|_| Error::Incomplete)?;
        match error["error"].as_str() {
            Some("authorization_pending") => (),
            Some("slow_down") => p.interval = p.interval.saturating_add(5),
            _ => return Err(Error::Unauthorized),
        }
        if now()?.saturating_add(p.interval) >= p.expires {
            return Err(Error::Unauthorized);
        }
        return Ok(json!({"pending":serialize(&p)?,"interval":p.interval}));
    }
    s.tokens(&response.json()?, None)
}

/// The self-hosted CLI accepts only UserInfo from its administrator's
/// configured issuer. Never use a name, email or a client-supplied subject.
pub fn device_subject(settings: &Value, token: &str) -> Result<String> {
    let net = Network::new()?;
    let endpoint = text(settings, "userinfo_url")?;
    Oidc::endpoint(endpoint)?;
    let user = net.json(net.http.get(endpoint).bearer_auth(token))?;
    Ok(text(&user, "sub")?.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn qr_sign_in_checks_origin_and_honors_slow_down() {
        let mut settings = json!({"client_id":"native","scope":"openid offline_access","audience":"sync",
           "token_url":"https://id.example/token","device_url":"https://id.example/device",
           "verification_origin":"https://id.example"});
        let mut net = Network::new().unwrap();
        net.mock = Some(Box::new(|request| {
            let form = std::str::from_utf8(request.body().unwrap().as_bytes().unwrap()).unwrap();
            let (status, value) = if request.url().path() == "/device" {
                assert!(form.contains("audience=sync"));
                (
                    200,
                    json!({"user_code":"PUBLIC","device_code":"PRIVATE","expires_in":600,
                    "verification_uri":"https://id.example/activate",
                    "verification_uri_complete":"https://id.example/activate?user_code=PUBLIC"}),
                )
            } else {
                assert!(form.contains("device_code=PRIVATE"));
                (403, json!({"error":"slow_down"}))
            };
            Ok(Response {
                status,
                headers: HeaderMap::new(),
                bytes: value.to_string().into_bytes(),
            })
        }));
        let mut other = settings.clone();
        other["verification_origin"] = json!("https://other.example");
        assert!(matches!(start_device(&net, &other), Err(Error::Invalid)));
        let first = start_device(&net, &settings).unwrap();
        assert_eq!(
            first["qr_url"],
            "https://id.example/activate?user_code=PUBLIC"
        );
        let waiting = poll(&net, text(&first, "pending").unwrap()).unwrap();
        assert_eq!(waiting["interval"], 10);
        net.mock = Some(Box::new(|_| {
            Ok(Response {
                status: 200,
                headers: HeaderMap::new(),
                bytes: br#"{"access_token":"access","refresh_token":"renew"}"#.to_vec(),
            })
        }));
        let granted = poll(&net, text(&waiting, "pending").unwrap()).unwrap();
        assert_eq!(granted["token"], "access");
        assert!(!granted.to_string().contains("PRIVATE"));
        settings["verification_origin"] = json!("http://id.example");
        assert!(validate_device(&settings).is_err());
    }
}
