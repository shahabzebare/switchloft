//! Helpers for the server, session and pairing tests: a client for a wiremock
//! server, checks on the one request it received, log capture, and the crate's
//! source files.

#![allow(dead_code, reason = "each test binary uses only some of the helpers")]

use std::fs;
use std::io::{self, Write};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use tracing_subscriber::fmt::MakeWriter;
use waha_api::{ApiKey, ClientConfig, RateLimit, RetryPolicy, Url, WahaClient, WhatsAppTap};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

pub const KEY: &str = "test-k3y-s3cr3t";

/// A session name that only reaches the server when it is percent-encoded.
pub const ODD_NAME: &str = "team a/b@1";
pub const ODD_NAME_ENCODED: &str = "team%20a%2Fb%401";

/// A client for `server`: retries without delay, and no rate limiting in
/// practice.
pub fn client(server: &MockServer) -> WahaClient {
    WahaClient::new(test_config(server)).expect("client builds")
}

/// [`client`] with a tap that keeps what it hears: each session's name with
/// the endpoint's `METHOD /path/template`, in order.
pub fn tapped_client(server: &MockServer) -> (WahaClient, Heard) {
    let heard = Heard::default();
    let mut config = test_config(server);
    let keep = heard.clone();
    config.whatsapp_tap = Some(WhatsAppTap::new(move |session, endpoint| {
        let name = format!("{} {}", endpoint.method, endpoint.path_template);
        keep.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((session.to_owned(), name));
    }));
    (WahaClient::new(config).expect("client builds"), heard)
}

/// What a tap heard: the session's name and the endpoint, in order.
#[derive(Clone, Default)]
pub struct Heard(Arc<Mutex<Vec<(String, String)>>>);

impl Heard {
    /// Everything so far.
    pub fn all(&self) -> Vec<(String, String)> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Takes everything so far.
    pub fn take(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn test_config(server: &MockServer) -> ClientConfig {
    let lots = NonZeroU32::new(10_000).expect("non-zero");
    let mut config = ClientConfig::new(Url::parse(&server.uri()).expect("server URL parses"));
    config.api_key = Some(ApiKey::new(KEY));
    config.retry = RetryPolicy {
        max_retries: 3,
        min_delay: Duration::ZERO,
    };
    config.session_rate = RateLimit::new(lots, lots);
    config.server_rate = RateLimit::new(lots, lots);
    config
}

/// A server that answers every request with `response`.
pub async fn server_with(response: ResponseTemplate) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(response)
        .mount(&server)
        .await;
    server
}

pub fn reply(status: u16, body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(body)
}

pub async fn received(server: &MockServer) -> Vec<Request> {
    server
        .received_requests()
        .await
        .expect("request recording is on")
}

/// What one request must look like.
pub struct Expected<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub query: Option<&'a str>,
    /// The JSON body, or `None` for a request without a body.
    pub body: Option<Value>,
}

/// Checks that the server got exactly one request, with this method, path,
/// query and body, the key header, and a JSON content type only with a body.
pub async fn assert_only_request(server: &MockServer, expected: Expected<'_>) {
    let requests = received(server).await;
    assert_eq!(requests.len(), 1, "{requests:?}");
    let request = &requests[0];
    assert_eq!(request.method.as_str(), expected.method);
    assert_eq!(request.url.path(), expected.path);
    assert_eq!(request.url.query(), expected.query);
    assert_eq!(header(request, "x-api-key"), Some(KEY));
    match expected.body {
        Some(body) => {
            assert_eq!(request.body_json::<Value>().expect("a JSON body"), body);
            assert_eq!(header(request, "content-type"), Some("application/json"));
        }
        None => {
            assert!(request.body.is_empty(), "{:?}", request.body);
            assert_eq!(header(request, "content-type"), None);
        }
    }
}

pub fn header<'a>(request: &'a Request, name: &str) -> Option<&'a str> {
    request
        .headers
        .get(name)
        .map(|value| value.to_str().expect("ASCII header"))
}

/// Checks that each request since `logs` started went through the rate limit
/// of the session `name`: the client logs every request with the scope it
/// draws from.
pub fn assert_session_scope(logs: &LogCapture, name: &str, requests: usize) {
    let output = logs.text();
    let done: Vec<&str> = output
        .lines()
        .filter(|line| line.contains("WAHA request done"))
        .collect();
    assert_eq!(done.len(), requests, "{output}");
    for line in done {
        assert!(line.contains(&format!("scope=Session({name:?})")), "{line}");
    }
}

#[derive(Clone, Default)]
struct CapturedLogs(Arc<Mutex<Vec<u8>>>);

impl Write for CapturedLogs {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for CapturedLogs {
    type Writer = CapturedLogs;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

/// TRACE-level logs of this thread, captured until it is dropped.
pub struct LogCapture {
    logs: CapturedLogs,
    _default: tracing::subscriber::DefaultGuard,
    _idle: tracing::Dispatch,
}

impl LogCapture {
    pub fn start() -> Self {
        let logs = CapturedLogs::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(logs.clone())
            .finish();
        let default = tracing::subscriber::set_default(subscriber);
        // A second, idle dispatcher, then a rebuild: without them a callsite
        // first reached by a parallel test without a subscriber stays muted
        // here (see `LogCapture` in `src/client/tests.rs`).
        let idle = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::callsite::rebuild_interest_cache();
        Self {
            logs,
            _default: default,
            _idle: idle,
        }
    }

    pub fn text(&self) -> String {
        let bytes = self.logs.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

/// Every `.rs` file of this crate, by its path in `src/`, with its text.
pub fn source_files() -> Vec<(PathBuf, String)> {
    fn collect(dir: &Path, src: &Path, files: &mut Vec<(PathBuf, String)>) {
        for entry in fs::read_dir(dir).expect("the source folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                collect(&path, src, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = fs::read_to_string(&path).expect("UTF-8 source");
                let name = path.strip_prefix(src).expect("under src").to_owned();
                files.push((name, text));
            }
        }
    }
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&src, &src, &mut files);
    files
}
