use crate::store::{Failure, Store, hash};
use axum::{
    Router,
    body::{Bytes, to_bytes},
    extract::{
        Query, Request, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use sanukite_transport::{MAX_MESSAGE, decode, encode, valid_secret};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, broadcast},
    time::{interval, timeout},
};

type Reply<T> = Result<T, Failure>;

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = match self {
            Self::Unauthorized => StatusCode::UNAUTHORIZED,
            Self::Invalid => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Conflict(seq) => {
                return (StatusCode::CONFLICT, encode(&seq).unwrap_or_default()).into_response();
            }
            Self::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::StaleCursor => StatusCode::GONE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        };
        status.into_response()
    }
}

#[derive(Clone)]
struct App {
    store: Arc<Mutex<Store>>,
    notices: broadcast::Sender<String>,
    transfers: Arc<Semaphore>,
}
impl App {
    async fn run<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Reply<T> + Send + 'static,
    ) -> Reply<T> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let mut store = store.lock().map_err(|_| Failure::Internal)?;
            f(&mut store)
        })
        .await
        .map_err(|_| Failure::Internal)?
    }
}

pub fn routes(store: Store) -> Router {
    let app = App {
        store: Arc::new(Mutex::new(store)),
        notices: broadcast::channel(128).0,
        transfers: Arc::new(Semaphore::new(4)),
    };
    Router::new()
        .route("/v1/pair", post(pair))
        .route("/v1/changes", get(changes))
        .route("/v1/heads", get(heads))
        .route("/v1/push", post(push))
        .route("/v1/watch", get(watch))
        .with_state(app)
}

fn auth(headers: &HeaderMap) -> Reply<[u8; 32]> {
    let token = headers
        .get("authorization")
        .and_then(|h| h.to_str().ok())
        .and_then(|h| h.strip_prefix("Bearer "))
        .filter(|v| valid_secret(v))
        .ok_or(Failure::Unauthorized)?;
    Ok(hash(token))
}

async fn read_body(request: Request, limit: usize) -> Reply<Bytes> {
    timeout(
        Duration::from_secs(90),
        to_bytes(request.into_body(), limit),
    )
    .await
    .map_err(|_| Failure::Invalid)?
    .map_err(|_| Failure::TooLarge)
}

async fn pair(State(app): State<App>, request: Request) -> Reply<Vec<u8>> {
    let key = auth(request.headers())?;
    let bytes = read_body(request, 1024).await?;
    let req = decode(&bytes).map_err(|_| Failure::Invalid)?;
    let credential = app.run(move |db| db.pair(key, req)).await?;
    encode(&credential).map_err(|_| Failure::Internal)
}

async fn push(State(app): State<App>, request: Request) -> Reply<Vec<u8>> {
    let key = auth(request.headers())?;
    app.run(move |db| db.authorized(key)).await?;
    let _transfer = app
        .transfers
        .acquire()
        .await
        .map_err(|_| Failure::Internal)?;
    let bytes = read_body(request, MAX_MESSAGE).await?;
    let notices = app.notices.clone();
    let seq = app
        .run(move |db| {
            let push = decode(&bytes).map_err(|_| Failure::Invalid)?;
            let (vault, seq) = db.push(key, push)?;
            // A lost HTTP response must not suppress notification of a committed change.
            let _ = notices.send(vault);
            Ok(seq)
        })
        .await?;
    encode(&seq).map_err(|_| Failure::Internal)
}

async fn changes(
    State(app): State<App>,
    query: Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Reply<Vec<u8>> {
    let key = auth(&headers)?;
    let after = cursor(&query)?;
    let current = query.get("current").is_some_and(|value| value == "1");
    let _transfer = app
        .transfers
        .acquire()
        .await
        .map_err(|_| Failure::Internal)?;
    app.run(move |db| encode(&db.changes(key, after, current)?).map_err(|_| Failure::Internal))
        .await
}

fn cursor(query: &HashMap<String, String>) -> Reply<i64> {
    query
        .get("after")
        .and_then(|n| n.parse().ok())
        .ok_or(Failure::Invalid)
}

async fn heads(
    State(app): State<App>,
    query: Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Reply<Vec<u8>> {
    let key = auth(&headers)?;
    let after = cursor(&query)?;
    app.run(move |db| encode(&db.heads(key, after)?).map_err(|_| Failure::Internal))
        .await
}

async fn watch(
    State(app): State<App>,
    ws: WebSocketUpgrade,
    headers: HeaderMap,
) -> Reply<Response> {
    let key = auth(&headers)?;
    app.run(move |db| db.authorized(key)).await?;
    Ok(ws
        .max_frame_size(1024)
        .max_message_size(1024)
        .on_upgrade(move |socket| stream(socket, app, key)))
}

async fn stream(mut socket: WebSocket, app: App, key: [u8; 32]) {
    let mut rx = app.notices.subscribe();
    let mut clock = interval(Duration::from_secs(25));
    clock.tick().await;
    let mut vault = String::new();
    let mut cursor = -1;
    let mut awaiting_pong = false;
    loop {
        if cursor >= 0 {
            tokio::select! {
                msg = socket.recv() => match msg {
                    Some(Ok(Message::Pong(_))) => { awaiting_pong = false; continue; },
                    Some(Ok(Message::Ping(_))) => continue,
                    _ => break,
                },
                msg = rx.recv() => match msg {
                    Ok(target) if target != vault => continue,
                    Err(broadcast::error::RecvError::Closed) => break,
                    _ => (),
                },
                _ = clock.tick() => {
                    if awaiting_pong || socket.send(Message::Ping(Bytes::new())).await.is_err() { break; }
                    awaiting_pong = true;
                },
            }
        }
        let Ok((id, seq)) = app.run(move |db| db.head(key)).await else {
            break;
        };
        vault = id;
        if seq > cursor {
            let msg = Message::Text(seq.to_string().into());
            if !matches!(
                timeout(Duration::from_secs(10), socket.send(msg)).await,
                Ok(Ok(()))
            ) {
                break;
            }
            cursor = seq;
        }
    }
}
