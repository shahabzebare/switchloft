//! Helpers shared by the integration tests: start a mock, call it over HTTP,
//! and open WebSockets to it.

use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::redirect::Policy;
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use waha_mock::{Engine, MockConfig, MockHandle, MockServer, ScopedKey};

/// The repository root: `core/crates/waha-mock` is three levels down.
/// `ancestors` is lexical, so it also works for Windows `\\?\` paths.
pub fn repo_root() -> PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the crate sits at core/crates/waha-mock")
        .to_path_buf()
}

/// The default key of the mock.
pub const KEY: &str = "dev-key";

/// The second key of a mock from [`start_scoped`]. It starts with [`KEY`], so
/// masking only the first key would leave its tail readable.
pub const SCOPED_KEY: &str = "dev-key-scoped-5f2c";

/// Upper bound for one wait in a test, so a bug fails the test instead of hanging it.
pub const WAIT: Duration = Duration::from_secs(10);

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub async fn start() -> MockHandle {
    start_with(MockConfig::default()).await
}

pub async fn start_with(config: MockConfig) -> MockHandle {
    MockServer::start(config).await.expect("the mock starts")
}

/// A mock where [`SCOPED_KEY`] reaches `session` only (spec M1-14).
pub async fn start_scoped(session: &str) -> MockHandle {
    start_with(MockConfig {
        scoped_key: Some(ScopedKey {
            key: SCOPED_KEY.to_owned(),
            session: session.to_owned(),
        }),
        ..MockConfig::default()
    })
    .await
}

/// A mock pretending to run `engine`.
pub async fn start_engine(engine: Engine) -> MockHandle {
    start_with(MockConfig {
        engine,
        ..MockConfig::default()
    })
    .await
}

/// Every engine, in the order the research tables use.
pub const ENGINES: [Engine; 4] = [Engine::Webjs, Engine::Wpp, Engine::Noweb, Engine::Gows];

/// An HTTP client that gives up after [`WAIT`] and never uses a proxy, so a
/// stuck handler fails the test and a proxy in the environment can't interfere.
/// It follows redirects like reqwest's default.
pub fn client() -> reqwest::Client {
    client_with(Policy::default())
}

/// Like [`client`], but it never follows a redirect.
pub fn no_redirect_client() -> reqwest::Client {
    client_with(Policy::none())
}

fn client_with(redirects: Policy) -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(WAIT)
        .no_proxy()
        .redirect(redirects)
        .build()
        .expect("the client builds")
}

/// Waits until `check` holds, giving the mock's tasks a turn between checks,
/// for at most [`WAIT`]. For what the mock does after a client has gone away,
/// which no answer can signal. It never sleeps.
pub async fn eventually(what: &str, mut check: impl FnMut() -> bool) {
    let waited = tokio::time::timeout(WAIT, async {
        while !check() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(waited.is_ok(), "timed out waiting until {what}");
}

/// An id with `@` encoded, for a path segment.
pub fn encoded(id: &str) -> String {
    id.replace('@', "%40")
}

/// A response's status, `Content-Type` and raw body.
#[derive(Debug)]
pub struct Fetched {
    pub status: StatusCode,
    pub content_type: Option<String>,
    pub body: Vec<u8>,
}

/// `GET` an absolute URL, with `key` in the `X-Api-Key` header if given.
pub async fn get_bytes(url: &str, key: Option<&str>) -> Fetched {
    let mut request = client().get(url);
    if let Some(key) = key {
        request = request.header("X-Api-Key", key);
    }
    let response = request.send().await.expect("the request completes");
    let status = response.status();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let body = response.bytes().await.expect("the body arrives").to_vec();
    Fetched {
        status,
        content_type,
        body,
    }
}

/// `POST` a raw body (no `Content-Type` unless given) with the default key.
pub async fn post_raw(
    mock: &MockHandle,
    path: &str,
    content_type: Option<&str>,
    body: &str,
) -> (StatusCode, Value) {
    let mut request = client()
        .post(format!("{}{path}", mock.base_url()))
        .header("X-Api-Key", KEY)
        .body(body.to_owned());
    if let Some(content_type) = content_type {
        request = request.header(reqwest::header::CONTENT_TYPE, content_type);
    }
    into_json(request.send().await.expect("the request completes")).await
}

/// `GET` with the default key in the `X-Api-Key` header.
pub async fn get(mock: &MockHandle, path: &str) -> (StatusCode, Value) {
    get_with_key(mock, path, Some(KEY)).await
}

/// `GET` with `key` in the `X-Api-Key` header, or no header at all.
pub async fn get_with_key(mock: &MockHandle, path: &str, key: Option<&str>) -> (StatusCode, Value) {
    let mut request = client().get(format!("{}{path}", mock.base_url()));
    if let Some(key) = key {
        request = request.header("X-Api-Key", key);
    }
    into_json(request.send().await.expect("the request completes")).await
}

/// `POST` a JSON body, with `key` in the `X-Api-Key` header if given.
pub async fn post_json(
    mock: &MockHandle,
    path: &str,
    key: Option<&str>,
    body: &Value,
) -> (StatusCode, Value) {
    let mut request = client()
        .post(format!("{}{path}", mock.base_url()))
        .json(body);
    if let Some(key) = key {
        request = request.header("X-Api-Key", key);
    }
    into_json(request.send().await.expect("the request completes")).await
}

async fn into_json(response: reqwest::Response) -> (StatusCode, Value) {
    let status = response.status();
    let text = response.text().await.expect("the body arrives");
    let body = if text.is_empty() {
        Value::Null
    } else {
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    };
    (status, body)
}

/// Opens `/ws?{query}`; panics if the server refuses.
pub async fn ws(mock: &MockHandle, query: &str) -> Ws {
    ws_connect(mock, query)
        .await
        .unwrap_or_else(|status| panic!("/ws?{query} was refused with {status}"))
}

/// Opens `/ws?{query}`, or returns the HTTP status the server refused it with.
pub async fn ws_connect(mock: &MockHandle, query: &str) -> Result<Ws, u16> {
    let url = format!("{}/ws?{query}", mock.base_url().replacen("http", "ws", 1));
    let connected = tokio::time::timeout(WAIT, tokio_tungstenite::connect_async(url))
        .await
        .unwrap_or_else(|_| panic!("/ws?{query} didn't answer in time"));
    match connected {
        Ok((socket, _)) => Ok(socket),
        Err(tungstenite::Error::Http(response)) => Err(response.status().as_u16()),
        Err(other) => panic!("/ws?{query} failed: {other}"),
    }
}

/// The next frame from the server, within [`WAIT`].
pub async fn next_frame(socket: &mut Ws) -> Message {
    tokio::time::timeout(WAIT, socket.next())
        .await
        .expect("a frame arrives in time")
        .expect("the socket is open")
        .expect("the frame is valid")
}

/// Reads until the server ends the socket. `Ok` if it ended with a proper
/// close handshake, `Err` with the error if it was cut off.
pub async fn ends_cleanly(socket: &mut Ws) -> Result<(), String> {
    loop {
        match tokio::time::timeout(WAIT, socket.next()).await {
            Err(_) => return Err("the socket stayed open".to_owned()),
            Ok(None) => return Ok(()),
            Ok(Some(Ok(_))) => {}
            Ok(Some(Err(error))) => return Err(error.to_string()),
        }
    }
}

/// The next text frame, parsed as JSON. Fails on any other frame.
pub async fn next_event(socket: &mut Ws) -> Value {
    match next_frame(socket).await {
        Message::Text(text) => serde_json::from_str(text.as_str()).expect("the frame is JSON"),
        other => panic!("expected a JSON text frame, got {other:?}"),
    }
}

/// A `message.any` payload shaped like WAHA's `WAMessage`.
pub fn incoming_text(chat: &str, wa_id: &str, timestamp: i64, body: &str) -> Value {
    serde_json::json!({
        "id": format!("false_{chat}_{wa_id}"),
        "timestamp": timestamp,
        "from": chat,
        "fromMe": false,
        "to": waha_mock::seed::ME,
        "body": body,
        "hasMedia": false,
        "media": null,
        "ack": 2,
        "ackName": "DEVICE",
    })
}

/// The `timestamp` field of each message in a list.
pub fn timestamps(messages: &Value) -> Vec<i64> {
    messages
        .as_array()
        .expect("a JSON array")
        .iter()
        .map(|message| message["timestamp"].as_i64().expect("a timestamp"))
        .collect()
}

/// The object's keys, sorted.
pub fn keys(object: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = object
        .as_object()
        .expect("a JSON object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    keys
}

/// Any method with the default key and an optional JSON body.
pub async fn call(
    mock: &MockHandle,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> (StatusCode, Value) {
    call_with_key(mock, method, path, KEY, body).await
}

/// Any method with `key` and an optional JSON body.
pub async fn call_with_key(
    mock: &MockHandle,
    method: &str,
    path: &str,
    key: &str,
    body: Option<&Value>,
) -> (StatusCode, Value) {
    let method = method.parse().expect("an HTTP method");
    let mut request = client()
        .request(method, format!("{}{path}", mock.base_url()))
        .header("X-Api-Key", key);
    if let Some(body) = body {
        request = request.json(body);
    }
    into_json(request.send().await.expect("the request completes")).await
}

/// A socket that collects `session.status` envelopes.
pub struct StatusFeed(Ws);

impl StatusFeed {
    pub async fn open(mock: &MockHandle) -> Self {
        // `engine.event` marks the end of what `drain` reads.
        let query = format!("x-api-key={KEY}&session=*&events=session.status&events=engine.event");
        Self(ws(mock, &query).await)
    }

    /// Every envelope sent since the last call, oldest first.
    pub async fn drain(&mut self, mock: &MockHandle) -> Vec<Value> {
        mock.emit(waha_mock::seed::SESSION, "engine.event", Value::Null)
            .expect("the seeded session exists");
        let mut envelopes = Vec::new();
        loop {
            let envelope = next_event(&mut self.0).await;
            if envelope["event"] == "engine.event" {
                return envelopes;
            }
            envelopes.push(envelope);
        }
    }

    /// The status in every envelope sent since the last call.
    pub async fn statuses(&mut self, mock: &MockHandle) -> Vec<String> {
        self.drain(mock)
            .await
            .iter()
            .map(|envelope| text(&envelope["payload"]["status"]))
            .collect()
    }
}

/// A JSON string's text.
pub fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{value} is not a string"))
        .to_owned()
}
