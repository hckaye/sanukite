//! Loopback-only OAuth relay. Place behind a trusted HTTPS reverse proxy.
//! Exactly one provider, application and redirect are permitted per instance.
use axum::{
    Form, Router,
    extract::{DefaultBodyLimit, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::post,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{env, sync::Arc, time::Duration};

struct Config {
    endpoint: &'static str,
    client_id: String,
    secret: String,
    redirect: String,
    google: bool,
    http: reqwest::Client,
    permits: tokio::sync::Semaphore,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    client_id: String,
    grant_type: String,
    redirect_uri: Option<String>,
    code: Option<String>,
    code_verifier: Option<String>,
    refresh_token: Option<String>,
}

fn fields<'a>(
    config: &'a Config,
    grant: &'a Grant,
) -> Result<Vec<(&'static str, &'a str)>, StatusCode> {
    let bad = StatusCode::BAD_REQUEST;
    if grant.client_id != config.client_id {
        return Err(bad);
    }
    let mut form: Vec<(&'static str, &str)> = vec![
        ("client_id", &config.client_id),
        ("client_secret", &config.secret),
        ("grant_type", &grant.grant_type),
    ];
    match grant.grant_type.as_str() {
        "authorization_code"
            if grant.refresh_token.is_none()
                && grant.redirect_uri.as_deref() == Some(&config.redirect) =>
        {
            form.push((
                "code",
                grant.code.as_deref().filter(|s| !s.is_empty()).ok_or(bad)?,
            ));
            if config.google {
                form.push(("redirect_uri", &config.redirect));
                form.push((
                    "code_verifier",
                    grant
                        .code_verifier
                        .as_deref()
                        .filter(|s| (43..=128).contains(&s.len()))
                        .ok_or(bad)?,
                ));
            } else if grant.code_verifier.is_some() {
                return Err(bad);
            }
        }
        "refresh_token"
            if grant.code.is_none()
                && grant.code_verifier.is_none()
                && grant.redirect_uri.is_none() =>
        {
            form.push((
                "refresh_token",
                grant
                    .refresh_token
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .ok_or(bad)?,
            ));
        }
        _ => return Err(bad),
    }
    Ok(form)
}

async fn token(
    State(config): State<Arc<Config>>,
    Form(grant): Form<Grant>,
) -> Result<Response, StatusCode> {
    let _permit = config
        .permits
        .try_acquire()
        .map_err(|_| StatusCode::TOO_MANY_REQUESTS)?;
    let response = config
        .http
        .post(config.endpoint)
        .form(&fields(&config, &grant)?)
        .send()
        .await
        .map_err(|_| StatusCode::BAD_GATEWAY)?;
    if !response.status().is_success() {
        return Err(match response.status().as_u16() {
            400 | 401 => StatusCode::UNAUTHORIZED,
            429 => StatusCode::TOO_MANY_REQUESTS,
            _ => StatusCode::BAD_GATEWAY,
        });
    }
    let value: Value = response.json().await.map_err(|_| StatusCode::BAD_GATEWAY)?;
    let access = value["access_token"]
        .as_str()
        .ok_or(StatusCode::BAD_GATEWAY)?;
    let body = json!({"access_token":access,"refresh_token":value["refresh_token"],
        "expires_in":value["expires_in"],"token_type":"Bearer"});
    Ok((
        [("Cache-Control", "no-store"), ("Pragma", "no-cache")],
        axum::Json(body),
    )
        .into_response())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let google = match env::var("SANUKITE_PROVIDER")?.as_str() {
        "google" => true,
        "box" => false,
        _ => return Err("SANUKITE_PROVIDER must be box or google".into()),
    };
    let config = Config {
        endpoint: if google {
            "https://oauth2.googleapis.com/token"
        } else {
            "https://api.box.com/oauth2/token"
        },
        client_id: env::var("SANUKITE_CLIENT_ID")?,
        secret: env::var("SANUKITE_CLIENT_SECRET")?,
        redirect: env::var("SANUKITE_REDIRECT_URI")?,
        google,
        http: reqwest::Client::builder()
            .https_only(true)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?,
        permits: tokio::sync::Semaphore::new(16),
    };
    if config.secret.is_empty()
        || config.client_id.is_empty()
        || !config.redirect.starts_with("https://")
    {
        return Err("set a verified HTTPS redirect, client ID and secret".into());
    }
    let app = Router::new()
        .route("/token", post(token))
        .layer(DefaultBodyLimit::max(16384))
        .with_state(Arc::new(config));
    let port = env::var("SANUKITE_PORT")
        .unwrap_or_else(|_| "47174".into())
        .parse::<u16>()?;
    axum::serve(
        tokio::net::TcpListener::bind(("127.0.0.1", port)).await?,
        app,
    )
    .await?;
    Ok(())
}
