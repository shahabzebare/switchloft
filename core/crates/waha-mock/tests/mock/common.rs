//! Helpers shared by the integration tests: start a mock, call it over HTTP,
//! and open WebSockets to it.

use std::path::PathBuf;
use std::time::Duration;

use futures_util::StreamExt;
use reqwest::StatusCode;
use serde_json::Value;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::{self, Message};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use waha_mock::{MockConfig, MockHandle, MockServer};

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

/// Upper bound for one wait in a test, so a bug fails the test instead of hanging it.
pub const WAIT: Duration = Duration::from_secs(10);

pub type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub async fn start() -> MockHandle {
    start_with(MockConfig::default()).await
}

pub async fn start_with(config: MockConfig) -> MockHandle {
    MockServer::start(config).await.expect("the mock starts")
}

/// An HTTP client that gives up after [`WAIT`] and never uses a proxy, so a
/// stuck handler fails the test and a proxy in the environment can't interfere.
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(WAIT)
        .no_proxy()
        .build()
        .expect("the client builds")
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
