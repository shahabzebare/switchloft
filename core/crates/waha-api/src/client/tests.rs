//! Client tests against wiremock (AC1–AC4, AC6) and local sockets (the
//! network rows of AC3). They run on real time with no retry delay and a rate
//! limit that never binds; the timing rules have paused-clock tests in
//! `retry` and `ratelimit`.

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpListener};
use std::num::NonZeroU32;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::Instant;
use tracing_subscriber::fmt::MakeWriter;
use waha_types::ChatId;
use waha_types::redact::REDACTED;
use wiremock::matchers::{any, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::NetworkKind;

const KEY: &str = "test-k3y-s3cr3t";
const TRACEPARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
const TRACE_ID: &str = "4bf92f3577b34da6a3ce929d0e0e4736";

fn url(text: &str) -> Url {
    Url::parse(text).expect("test URL parses")
}

/// A rate that never makes these tests wait.
fn unlimited() -> RateLimit {
    let lots = NonZeroU32::new(10_000).expect("non-zero");
    RateLimit::new(lots, lots)
}

/// The key, retries with no delay, and no rate limiting in practice.
fn test_config(base: &str) -> ClientConfig {
    let mut config = ClientConfig::new(url(base));
    config.api_key = Some(ApiKey::new(KEY));
    config.retry = RetryPolicy {
        max_retries: 3,
        min_delay: Duration::ZERO,
    };
    config.session_rate = unlimited();
    config.server_rate = unlimited();
    config
}

fn client(base: &str) -> WahaClient {
    WahaClient::new(test_config(base)).expect("client builds")
}

fn session() -> Scope {
    Scope::Session("default".to_owned())
}

/// Requests by path. The endpoint functions can't send them.
impl WahaClient {
    async fn get<T: DeserializeOwned>(
        &self,
        scope: Scope,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        self.send_query(scope, Method::GET, path, query).await
    }

    async fn send_query<T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        self.execute(scope, method, path, query, None, ResponseRule::Usual.into())
            .await
    }

    async fn send<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ApiError> {
        let body = body.map(|body| serde_json::to_vec(body).expect("the body is JSON"));
        self.execute(scope, method, path, &[], body, ResponseRule::Usual.into())
            .await
    }
}

async fn received(server: &MockServer) -> Vec<wiremock::Request> {
    server
        .received_requests()
        .await
        .expect("request recording is on")
}

/// Mounts one response for any request, then sends one `POST` (never
/// retried) and returns its error.
async fn error_for(response: ResponseTemplate) -> ApiError {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(response)
        .mount(&server)
        .await;
    let result: Result<Value, ApiError> = client(&server.uri())
        .send::<(), _>(session(), Method::POST, "/api/sendText", None)
        .await;
    result.expect_err("an error status")
}

fn json_error(status: u16, message: &str) -> ResponseTemplate {
    ResponseTemplate::new(status)
        .insert_header("traceparent", TRACEPARENT)
        .set_body_json(json!({ "statusCode": status, "message": message }))
}

// ---- R1: construction -------------------------------------------------------

#[test]
fn new_applies_the_proposed_default_policies() {
    let config = ClientConfig::new(url("https://h/waha"));
    assert!(config.api_key.is_none());
    assert_eq!(
        config.timeouts,
        Timeouts {
            connect: Duration::from_secs(10),
            request: Duration::from_secs(30),
        }
    );
    assert_eq!(
        config.retry,
        RetryPolicy {
            max_retries: 3,
            min_delay: Duration::from_millis(500),
        }
    );
    let five = NonZeroU32::new(5).expect("non-zero");
    let ten = NonZeroU32::new(10).expect("non-zero");
    assert_eq!(config.session_rate, RateLimit::new(five, ten));
    assert_eq!(config.server_rate, RateLimit::new(five, ten));
    assert!(WahaClient::new(config).is_ok());
}

#[test]
fn new_rejects_a_base_url_that_is_not_http_or_has_a_query() {
    for base in [
        "ftp://h/",
        "ws://h/",
        "file:///tmp/x",
        "mailto:someone@example.com",
        "https://h/waha?x=1",
        "https://h/waha#top",
        "https://user:p4ssw0rd@h/waha",
        "https://user@h/waha",
    ] {
        let mut config = ClientConfig::new(url(base));
        config.api_key = Some(ApiKey::new(KEY));
        let err = WahaClient::new(config).expect_err(base);
        assert!(matches!(err, ConfigError::BaseUrl(_)), "{base}: {err:?}");
        assert!(!err.to_string().contains("p4ssw0rd"), "{err}");
    }
    for base in [
        "http://localhost:3000",
        "https://h/waha/",
        "http://[::1]:3000/",
    ] {
        assert!(
            WahaClient::new(ClientConfig::new(url(base))).is_ok(),
            "{base}"
        );
    }
}

#[test]
fn new_rejects_an_api_key_that_is_not_a_header_value() {
    for key in ["", "line\nbreak", "nul\0byte", "del\u{7f}"] {
        let mut config = ClientConfig::new(url("https://h/"));
        config.api_key = Some(ApiKey::new(key));
        let err = WahaClient::new(config).expect_err("key is refused");
        assert!(matches!(err, ConfigError::ApiKey), "{err:?}");
        assert!(!format!("{err} {err:?}").contains("break"));
    }
}

#[test]
fn new_accepts_an_api_key_with_a_space_tab_or_non_ascii_text() {
    // Tab is the one control character a header value may hold; non-ASCII
    // text goes out as its UTF-8 bytes.
    for key in ["with space", "with\ttab", "cl\u{e9}-\u{e9}t\u{e9}"] {
        let mut config = ClientConfig::new(url("https://h/"));
        config.api_key = Some(ApiKey::new(key));
        assert!(WahaClient::new(config).is_ok(), "{key:?}");
        let header = key_header(&ApiKey::new(key)).expect("the key is a header value");
        assert_eq!(header.as_bytes(), key.as_bytes(), "{key:?}");
        assert!(header.is_sensitive(), "{key:?}");
    }
}

#[test]
fn server_version_is_stored_and_cleared() {
    let client = client("https://h/");
    assert_eq!(client.known_server_version(), None);
    let version = WahaVersion::parse("2026.10.1").expect("version parses");
    client.set_server_version(Some(version.clone()));
    assert_eq!(client.known_server_version(), Some(version.clone()));
    // Clones share it.
    assert_eq!(client.clone().known_server_version(), Some(version));
    client.set_server_version(None);
    assert_eq!(client.known_server_version(), None);
}

#[tokio::test]
async fn client_and_its_futures_are_send() {
    fn assert_send<T: Send>(_: &T) {}
    fn assert_shareable<T: Send + Sync + Clone + 'static>() {}
    assert_shareable::<WahaClient>();
    let client = client("http://127.0.0.1:9");
    let get = client.get::<Value>(session(), "/api/sessions", &[]);
    assert_send(&get);
    let send = client.send::<Value, Value>(session(), Method::POST, "/api/sendText", None);
    assert_send(&send);
}

// ---- R2 and R4 (AC1): URLs --------------------------------------------------

async fn assert_subpath_reaches_the_api_path(base_suffix: &str) {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/waha/api/sessions"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(1)
        .mount(&server)
        .await;
    let base = format!("{}{base_suffix}", server.uri());
    let sessions: Vec<Value> = client(&base)
        .get(Scope::Server, "/api/sessions", &[])
        .await
        .expect("the subpath is kept");
    assert!(sessions.is_empty());
    assert_eq!(received(&server).await[0].url.path(), "/waha/api/sessions");
}

#[tokio::test]
async fn subpath_without_trailing_slash_reaches_the_api_path() {
    assert_subpath_reaches_the_api_path("/waha").await;
}

#[tokio::test]
async fn subpath_with_trailing_slash_reaches_the_api_path() {
    assert_subpath_reaches_the_api_path("/waha/").await;
}

#[tokio::test]
async fn chat_id_with_at_sign_arrives_as_percent_40() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let chat = ChatId::parse("123@c.us").expect("chat id parses");
    let request_path = format!(
        "/api/{}/chats/{}/messages",
        path::segment("default"),
        chat.path_encoded()
    );
    let _: Value = client(&server.uri())
        .get(session(), &request_path, &[])
        .await
        .expect("request succeeds");
    let requests = received(&server).await;
    assert_eq!(
        requests[0].url.path(),
        "/api/default/chats/123%40c.us/messages"
    );
}

#[tokio::test]
async fn repeated_query_names_are_sent_in_order() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let query = [
        ("ids", "a@c.us".to_owned()),
        ("ids", "b@c.us".to_owned()),
        ("limit", "10".to_owned()),
    ];
    let _: Value = client(&server.uri())
        .get(session(), "/api/default/chats/overview", &query)
        .await
        .expect("request succeeds");
    let requests = received(&server).await;
    assert_eq!(
        requests[0].url.query(),
        Some("ids=a%40c.us&ids=b%40c.us&limit=10")
    );
}

#[tokio::test]
async fn dot_segment_path_is_refused_before_sending() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let client = client(&format!("{}/waha", server.uri()));
    let name = "..";
    let request_path = format!("/api/sessions/{}", path::segment(name));
    let err = client
        .send::<(), Value>(
            Scope::Session(name.to_owned()),
            Method::DELETE,
            &request_path,
            None,
        )
        .await
        .expect_err("a `..` segment is refused");
    assert!(matches!(err, ApiError::InvalidRequest { .. }), "{err:?}");
    assert!(received(&server).await.is_empty(), "nothing was sent");
}

/// R4: an endpoint that forgets `path::segment` can't send a raw `@`; the
/// request is refused before anything goes out.
#[tokio::test]
async fn unescaped_at_sign_in_path_is_refused_before_sending() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let result: Result<Value, ApiError> = client(&server.uri())
        .get(session(), "/api/default/chats/123@c.us/messages", &[])
        .await;
    let requests = received(&server).await;
    let sent: Vec<&str> = requests.iter().map(|request| request.url.path()).collect();
    assert!(sent.is_empty(), "nothing was sent, but got {sent:?}");
    assert!(
        matches!(result, Err(ApiError::InvalidRequest { .. })),
        "{result:?}"
    );
}

// ---- R3 (AC2): the API key header -------------------------------------------

#[tokio::test]
async fn api_key_header_is_sent_on_api_paths_for_get_and_send() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let client = client(&format!("{}/waha", server.uri()));
    let _: Value = client
        .get(Scope::Server, "/api/sessions", &[])
        .await
        .expect("GET");
    let _: Value = client
        .send(
            session(),
            Method::POST,
            "/api/sendText",
            Some(&json!({ "text": "hi" })),
        )
        .await
        .expect("POST");
    let _: Value = client
        .send::<(), _>(Scope::Server, Method::PUT, "/api/sessions/default", None)
        .await
        .expect("PUT");
    let _: Value = client
        .send::<(), _>(Scope::Server, Method::DELETE, "/api/sessions/default", None)
        .await
        .expect("DELETE");
    // `/ping` with another method is not the exception.
    let _: Value = client
        .send::<(), _>(Scope::Server, Method::POST, "/ping", None)
        .await
        .expect("POST /ping");
    let requests = received(&server).await;
    assert_eq!(requests.len(), 5);
    for request in &requests {
        assert_eq!(
            request.headers.get("x-api-key").map(|v| v.as_bytes()),
            Some(KEY.as_bytes()),
            "{} {}",
            request.method,
            request.url.path()
        );
        assert!(!request.url.as_str().contains(KEY));
    }
    assert_eq!(
        requests[1].body_json::<Value>().expect("JSON body"),
        json!({ "text": "hi" })
    );
    assert_eq!(
        requests[1]
            .headers
            .get("content-type")
            .map(|v| v.as_bytes()),
        Some(&b"application/json"[..])
    );
}

#[tokio::test]
async fn api_key_header_is_absent_on_get_ping() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "message": "pong" })))
        .mount(&server)
        .await;
    for base in [server.uri(), format!("{}/waha/", server.uri())] {
        let pong: Value = client(&base)
            .get(Scope::Server, "/ping", &[])
            .await
            .expect("GET /ping");
        assert_eq!(pong, json!({ "message": "pong" }));
    }
    let requests = received(&server).await;
    assert_eq!(requests.len(), 2);
    for request in &requests {
        assert!(request.url.path().ends_with("/ping"));
        assert!(request.headers.get("x-api-key").is_none());
        assert!(!request.url.as_str().contains(KEY));
    }
}

#[test]
fn api_key_header_is_sensitive_and_never_in_the_url() {
    let client = client("https://h/waha");
    let target = url("https://h/waha/api/sessions");
    let request = client
        .build_request(&Method::GET, "/api/sessions", &target, None, None)
        .expect("request builds");
    let header = request.headers().get("x-api-key").expect("key header");
    assert!(header.is_sensitive());
    assert_eq!(header.as_bytes(), KEY.as_bytes());
    assert!(!request.url().as_str().contains(KEY));
    let ping = url("https://h/waha/ping");
    let request = client
        .build_request(&Method::GET, "/ping", &ping, None, None)
        .expect("request builds");
    assert!(request.headers().get("x-api-key").is_none());
}

#[tokio::test]
async fn no_api_key_configured_sends_no_header() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let mut config = test_config(&server.uri());
    config.api_key = None;
    let client = WahaClient::new(config).expect("client builds");
    let _: Value = client
        .get(Scope::Server, "/api/sessions", &[])
        .await
        .expect("GET");
    assert!(
        received(&server).await[0]
            .headers
            .get("x-api-key")
            .is_none()
    );
}

// ---- R5 and R6 (AC3): one test per row --------------------------------------

#[tokio::test]
async fn status_401_is_unauthorized_with_the_server_message() {
    // The documented body (research sessions-auth §6.1).
    let err = error_for(
        ResponseTemplate::new(401)
            .insert_header("traceparent", TRACEPARENT)
            .set_body_raw(
                r#"{"message":"Unauthorized","statusCode":401}"#,
                "application/json",
            ),
    )
    .await;
    assert!(matches!(err, ApiError::Unauthorized { .. }), "{err:?}");
    assert_eq!(err.message(), Some("Unauthorized"));
    assert_eq!(err.trace_id(), Some(TRACE_ID));
}

#[tokio::test]
async fn status_403_is_forbidden() {
    let err = error_for(json_error(403, "Forbidden resource")).await;
    assert!(matches!(err, ApiError::Forbidden { .. }), "{err:?}");
    assert_eq!(err.message(), Some("Forbidden resource"));
}

#[tokio::test]
async fn status_404_is_not_found() {
    let err = error_for(json_error(404, "Session not found")).await;
    assert!(matches!(err, ApiError::NotFound { .. }), "{err:?}");
    assert_eq!(err.message(), Some("Session not found"));
}

#[tokio::test]
async fn status_501_is_unsupported() {
    let err = error_for(json_error(501, "Not Implemented")).await;
    assert!(matches!(err, ApiError::Unsupported { .. }), "{err:?}");
    assert_eq!(err.message(), Some("Not Implemented"));
}

#[tokio::test]
async fn status_463_is_reachout_timelock() {
    let err = error_for(json_error(463, "timelocked")).await;
    assert!(
        matches!(err, ApiError::ReachoutTimelock { status: 463, .. }),
        "{err:?}"
    );
    assert_eq!(err.message(), Some("timelocked"));
}

#[tokio::test]
async fn status_475_is_message_capped() {
    let err = error_for(json_error(475, "capped")).await;
    assert!(
        matches!(err, ApiError::MessageCapped { status: 475, .. }),
        "{err:?}"
    );
}

#[tokio::test]
async fn status_429_is_rate_limited() {
    let err = error_for(json_error(429, "Too Many Requests")).await;
    assert!(matches!(err, ApiError::RateLimited { .. }), "{err:?}");
    assert_eq!(err.status(), Some(429));
}

#[tokio::test]
async fn other_4xx_is_rejected_with_status_and_message() {
    for status in [400, 409, 422] {
        let err = error_for(json_error(status, "chatId must be a string")).await;
        assert!(
            matches!(err, ApiError::Rejected { status: s, .. } if s == status),
            "{err:?}"
        );
        assert_eq!(err.message(), Some("chatId must be a string"));
    }
}

#[tokio::test]
async fn status_5xx_is_server_with_status_and_message() {
    for status in [500, 502, 503] {
        let err = error_for(json_error(status, "Internal server error")).await;
        assert!(
            matches!(err, ApiError::Server { status: s, .. } if s == status),
            "{err:?}"
        );
        assert_eq!(err.message(), Some("Internal server error"));
    }
}

/// A local address that refuses connections: the listener closes at once.
fn closed_port() -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    listener.local_addr().expect("address")
}

/// Network row: connect. A `POST`, so the error comes from one attempt.
#[tokio::test]
async fn refused_connection_is_network_connect() {
    let addr = closed_port();
    let err = client(&format!("http://{addr}"))
        .send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None)
        .await
        .expect_err("refused");
    assert!(
        matches!(
            err,
            ApiError::Network {
                kind: NetworkKind::Connect,
                ..
            }
        ),
        "{err:?}"
    );
}

/// Network row: timeout. The listener never accepts, so the request waits
/// until the request timeout (on a paused clock: no real waiting).
#[tokio::test(start_paused = true)]
async fn request_timeout_is_network_timeout() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let mut config = test_config(&format!("http://{addr}"));
    config.timeouts = Timeouts {
        connect: Duration::from_secs(10),
        request: Duration::from_secs(2),
    };
    let client = WahaClient::new(config).expect("client builds");
    let start = Instant::now();
    // A safety net, so a missing timeout fails the test instead of hanging it.
    let request = client.send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None);
    let err = tokio::time::timeout(Duration::from_secs(60), request)
        .await
        .expect("the client's own timeout fires first")
        .expect_err("times out");
    let elapsed = start.elapsed();
    assert!(
        matches!(
            err,
            ApiError::Network {
                kind: NetworkKind::Timeout,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(2) && elapsed < Duration::from_secs(3),
        "the configured request timeout applies: {elapsed:?}"
    );
    drop(listener);
}

/// Network row: TLS. An `https` request to a server that answers in plain
/// HTTP fails the handshake.
#[tokio::test]
async fn tls_handshake_failure_is_network_tls() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let mut hello = [0_u8; 4096];
        let _ = stream.read(&mut hello);
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        let _ = stream.shutdown(Shutdown::Write);
        // Drain until the client closes, so no reset discards our reply.
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
    });
    let client = client(&format!("https://{addr}"));
    let err = client
        .send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None)
        .await
        .expect_err("handshake fails");
    drop(client);
    assert!(
        matches!(
            err,
            ApiError::Network {
                kind: NetworkKind::Tls,
                ..
            }
        ),
        "{err:?}"
    );
    server.join().expect("server thread");
}

/// R5: every error carries the trace id when the server sent one, also when
/// the body breaks off after the headers (a reset, a proxy timeout).
#[tokio::test]
async fn body_cut_off_after_the_headers_keeps_the_trace_id() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("address");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let mut request = [0_u8; 4096];
        let _ = stream.read(&mut request);
        // Promises 100 bytes of body, sends 6, then ends the stream.
        let head = format!(
            "HTTP/1.1 200 OK\r\ntraceparent: {TRACEPARENT}\r\n\
             content-type: application/json\r\ncontent-length: 100\r\n\r\n{{\"id\":"
        );
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.shutdown(Shutdown::Write);
        // Drain until the client closes, so no reset discards our reply.
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
    });
    let client = client(&format!("http://{addr}"));
    let err = client
        .send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None)
        .await
        .expect_err("the body is cut off");
    drop(client);
    server.join().expect("server thread");
    assert!(matches!(err, ApiError::Network { .. }), "{err:?}");
    assert_eq!(err.trace_id(), Some(TRACE_ID), "{err:?}");
}

/// A resolver that never answers, so the connection is never made.
struct HangingResolver;

impl reqwest::dns::Resolve for HangingResolver {
    fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(std::future::pending())
    }
}

/// R1: the configured connect timeout applies, well before the request
/// timeout (on a paused clock: no real waiting, no real lookup).
#[tokio::test(start_paused = true)]
async fn connect_timeout_applies_before_the_request_timeout() {
    let mut config = test_config("http://waha.invalid/");
    config.timeouts = Timeouts {
        connect: Duration::from_secs(2),
        request: Duration::from_secs(30),
    };
    let client = WahaClient::with_builder(config, |builder| builder.dns_resolver(HangingResolver))
        .expect("client builds");
    let start = Instant::now();
    // A safety net, so a missing timeout fails the test instead of hanging it.
    let request = client.send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None);
    let err = tokio::time::timeout(Duration::from_secs(60), request)
        .await
        .expect("the client's own timeout fires first")
        .expect_err("times out");
    let elapsed = start.elapsed();
    assert!(
        matches!(
            err,
            ApiError::Network {
                kind: NetworkKind::Timeout,
                trace_id: None,
            }
        ),
        "{err:?}"
    );
    assert!(
        elapsed >= Duration::from_secs(2) && elapsed < Duration::from_secs(3),
        "the configured connect timeout applies: {elapsed:?}"
    );
}

/// The client never follows a redirect, which could carry `X-Api-Key` to
/// another host (Plan §8): the 3xx comes back as `Rejected`, and the other
/// host gets nothing.
#[tokio::test]
async fn redirect_is_not_followed() {
    let elsewhere = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&elsewhere)
        .await;
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/api/sessions", elsewhere.uri())),
        )
        .mount(&server)
        .await;
    let result: Result<Value, ApiError> = client(&server.uri())
        .get(Scope::Server, "/api/sessions", &[])
        .await;
    assert!(
        received(&elsewhere).await.is_empty(),
        "the redirect was followed"
    );
    assert!(
        matches!(result, Err(ApiError::Rejected { status: 307, .. })),
        "{result:?}"
    );
    assert_eq!(received(&server).await.len(), 1, "a 3xx is not retried");
}

struct FailingResolver;

impl reqwest::dns::Resolve for FailingResolver {
    fn resolve(&self, _name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async { Err(io::Error::new(io::ErrorKind::NotFound, "no such host").into()) })
    }
}

/// Network row: DNS, through a resolver that always fails (no real lookup).
#[tokio::test]
async fn dns_failure_is_network_dns() {
    let client = WahaClient::with_builder(test_config("http://waha.invalid/"), |builder| {
        builder.dns_resolver(FailingResolver)
    })
    .expect("client builds");
    let err = client
        .send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None)
        .await
        .expect_err("does not resolve");
    assert!(
        matches!(
            err,
            ApiError::Network {
                kind: NetworkKind::Dns,
                ..
            }
        ),
        "{err:?}"
    );
}

#[derive(Debug, Deserialize)]
struct Counter {
    #[expect(dead_code, reason = "only decoding is tested")]
    n: u32,
}

#[tokio::test]
async fn body_that_does_not_fit_the_model_is_decode() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("traceparent", TRACEPARENT)
                .set_body_json(json!({ "n": "4915551234567@c.us" })),
        )
        .mount(&server)
        .await;
    let err = client(&server.uri())
        .get::<Counter>(session(), "/api/default/counter", &[])
        .await
        .expect_err("wrong type");
    assert!(
        matches!(err, ApiError::Decode { status: 200, .. }),
        "{err:?}"
    );
    assert_eq!(err.trace_id(), Some(TRACE_ID));
    let message = err.message().expect("a position");
    assert!(message.contains("line 1"), "{message}");
    assert!(!message.contains("4915551234567"), "{message}");
    assert_eq!(received(&server).await.len(), 1, "Decode is never retried");
}

#[tokio::test]
async fn decode_error_never_contains_the_key() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "n": KEY })))
        .mount(&server)
        .await;
    let err = client(&server.uri())
        .get::<Counter>(session(), "/api/default/counter", &[])
        .await
        .expect_err("wrong type");
    assert!(err.message().is_some(), "{err:?}");
    let shown = format!("{err} {err:?} {:?}", err.message());
    assert!(!shown.contains(KEY), "{shown}");
}

/// AC3: a 500 whose body says `server returned error 463` is a timelock and
/// keeps the trace id.
#[tokio::test]
async fn server_500_saying_error_463_is_timelock_and_keeps_the_trace_id() {
    let err = error_for(json_error(
        500,
        "failed to send message: server returned error 463",
    ))
    .await;
    assert!(
        matches!(err, ApiError::ReachoutTimelock { status: 500, .. }),
        "{err:?}"
    );
    assert_eq!(err.trace_id(), Some(TRACE_ID));
    assert_eq!(
        err.message(),
        Some("failed to send message: server returned error 463")
    );
}

#[tokio::test]
async fn any_status_saying_error_475_is_message_capped() {
    for status in [400, 500, 503] {
        let err = error_for(
            ResponseTemplate::new(status).set_body_string("Error: server returned error 475"),
        )
        .await;
        assert!(
            matches!(err, ApiError::MessageCapped { status: s, .. } if s == status),
            "{err:?}"
        );
    }
}

#[tokio::test]
async fn every_error_response_carries_the_trace_id() {
    for status in [400, 401, 403, 404, 409, 429, 463, 475, 500, 501, 503] {
        let err = error_for(json_error(status, "m")).await;
        assert_eq!(err.trace_id(), Some(TRACE_ID), "{status}");
        assert_eq!(err.message(), Some("m"), "{status}");
    }
    // A malformed header gives no trace id but keeps the error.
    let err = error_for(
        ResponseTemplate::new(500)
            .insert_header("traceparent", "garbage")
            .set_body_string("oops"),
    )
    .await;
    assert_eq!(err.trace_id(), None);
    assert_eq!(err.message(), Some("oops"));
}

/// Synthetic fixture: the status and body of `NotImplementedByEngineError`
/// aren't documented (research engines §2.4, §8.1). Whatever the status, the
/// variant follows the R5 row and the raw message survives for caps (#33).
#[tokio::test]
async fn engine_not_implemented_message_is_kept_raw() {
    let text = "NotImplementedByEngineError: this method is not implemented by the GOWS engine";
    let err = error_for(ResponseTemplate::new(501).set_body_string(text)).await;
    assert!(matches!(err, ApiError::Unsupported { .. }), "{err:?}");
    assert_eq!(err.message(), Some(text));
    let err = error_for(json_error(500, text)).await;
    assert!(
        matches!(err, ApiError::Server { status: 500, .. }),
        "{err:?}"
    );
    assert_eq!(err.message(), Some(text));
}

#[tokio::test]
async fn empty_success_body_decodes_as_null() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(201))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(204))
        .mount(&server)
        .await;
    let client = client(&server.uri());
    let unit: Result<(), ApiError> = client.get(session(), "/api/x", &[]).await;
    assert!(unit.is_ok(), "{unit:?}");
    let none: Option<u32> = client.get(session(), "/api/x", &[]).await.expect("Option");
    assert_eq!(none, None);
    let value: Value = client.get(session(), "/api/x", &[]).await.expect("Value");
    assert_eq!(value, Value::Null);
    let created: Result<(), ApiError> = client
        .send(session(), Method::POST, "/api/x", Some(&json!({})))
        .await;
    assert!(created.is_ok(), "{created:?}");
    let deleted: Result<(), ApiError> = client
        .send::<(), _>(session(), Method::DELETE, "/api/x", None)
        .await;
    assert!(deleted.is_ok(), "{deleted:?}");
}

// ---- R7 (AC4): retries -------------------------------------------------------

#[tokio::test]
async fn get_503_503_200_succeeds_after_three_calls() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(2)
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "ok": true })))
        .expect(1)
        .mount(&server)
        .await;
    let body: Value = client(&server.uri())
        .get(session(), "/api/default/chats", &[])
        .await
        .expect("succeeds on the third call");
    assert_eq!(body, json!({ "ok": true }));
    assert_eq!(received(&server).await.len(), 3);
}

#[tokio::test]
async fn post_put_and_delete_503_are_sent_once() {
    for verb in [Method::POST, Method::PUT, Method::DELETE] {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(503))
            .mount(&server)
            .await;
        let err = client(&server.uri())
            .send::<(), Value>(session(), verb.clone(), "/api/sendText", None)
            .await
            .expect_err("503");
        assert!(
            matches!(err, ApiError::Server { status: 503, .. }),
            "{err:?}"
        );
        assert_eq!(received(&server).await.len(), 1, "{verb} is sent once");
    }
}

#[tokio::test]
async fn get_stops_after_three_retries() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let err = client(&server.uri())
        .get::<Value>(session(), "/api/default/chats", &[])
        .await
        .expect_err("503 every time");
    assert!(
        matches!(err, ApiError::Server { status: 503, .. }),
        "{err:?}"
    );
    assert_eq!(
        received(&server).await.len(),
        4,
        "one call plus three retries"
    );
}

#[tokio::test]
async fn get_429_is_retried() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(429))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let _: Value = client(&server.uri())
        .get(session(), "/api/default/chats", &[])
        .await
        .expect("succeeds after a 429");
    assert_eq!(received(&server).await.len(), 2);
}

#[tokio::test]
async fn get_timelock_or_capped_is_never_retried() {
    for response in [
        ResponseTemplate::new(463),
        ResponseTemplate::new(475),
        ResponseTemplate::new(500).set_body_string("server returned error 463"),
        ResponseTemplate::new(503).set_body_string("server returned error 475"),
        ResponseTemplate::new(400),
        ResponseTemplate::new(401),
        ResponseTemplate::new(404),
        ResponseTemplate::new(501),
    ] {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(response)
            .mount(&server)
            .await;
        let err = client(&server.uri())
            .get::<Value>(session(), "/api/default/chats", &[])
            .await
            .expect_err("an error");
        assert_eq!(received(&server).await.len(), 1, "{err:?} is not retried");
    }
}

// ---- R8: rate-limit wiring --------------------------------------------------

#[tokio::test]
async fn requests_draw_from_their_own_scope_bucket() {
    let server = MockServer::start().await;
    Mock::given(path("/api/a/retry"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    let client = client(&server.uri());
    let a = Scope::Session("a".to_owned());
    let b = Scope::Session("b".to_owned());
    for _ in 0..2 {
        let _: Value = client
            .get(Scope::Server, "/api/server/version", &[])
            .await
            .expect("server");
    }
    for _ in 0..3 {
        let _: Value = client.get(a.clone(), "/api/a/chats", &[]).await.expect("a");
    }
    let _: Value = client
        .send(b.clone(), Method::POST, "/api/sendText", Some(&json!({})))
        .await
        .expect("b");
    // A retried GET takes a token for each attempt.
    let _: Value = client
        .get(a.clone(), "/api/a/retry", &[])
        .await
        .expect("a, retried");
    let limiters = &client.inner.limiters;
    assert_eq!(limiters.grants(&Scope::Server), 2);
    assert_eq!(limiters.grants(&a), 5);
    assert_eq!(limiters.grants(&b), 1);
}

// ---- M1-05: requests with a query and no body --------------------------------

/// M1-05, R5: `POST …/messages/read` takes its input as query params. Like
/// any `POST`, such a request is sent once.
#[tokio::test]
async fn send_query_puts_the_params_in_the_url_and_sends_no_body() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let query = [("messages", "30".to_owned()), ("days", "7".to_owned())];
    let result: Result<Value, ApiError> = client(&server.uri())
        .send_query(session(), Method::POST, "/api/default/read", &query)
        .await;
    assert!(
        matches!(result, Err(ApiError::Server { status: 503, .. })),
        "{result:?}"
    );
    let requests = received(&server).await;
    assert_eq!(requests.len(), 1, "a POST is never retried");
    assert_eq!(requests[0].method, Method::POST);
    assert_eq!(requests[0].url.path(), "/api/default/read");
    assert_eq!(requests[0].url.query(), Some("messages=30&days=7"));
    assert!(requests[0].body.is_empty());
    assert!(!requests[0].headers.contains_key("content-type"));
    assert_eq!(
        requests[0]
            .headers
            .get("x-api-key")
            .and_then(|v| v.to_str().ok()),
        Some(KEY)
    );
}

/// M1-05: every chats and messages request waits for its session's bucket,
/// never for the server-wide one.
#[tokio::test]
async fn chats_endpoints_draw_from_their_session_bucket() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(400))
        .mount(&server)
        .await;
    let client = client(&server.uri());
    let chat = ChatId::parse("1@c.us").expect("chat id parses");
    let id = waha_types::MessageId::parse("true_1@c.us_A").expect("message id parses");
    let query = crate::MessagesQuery::new(10);
    let results = [
        client.chats_overview("a", 20, 0, &[]).await.map(drop),
        client.chat_messages("a", &chat, &query).await.map(drop),
        client.message("a", &chat, &id, false).await.map(drop),
        client.all_messages("a", 0, 10, 0).await.map(drop),
        client.message_by_bare_id("a", "A").await.map(drop),
        client.read_chat("a", &chat, None, None).await.map(drop),
    ];
    for result in results {
        assert!(
            matches!(result, Err(ApiError::Rejected { status: 400, .. })),
            "{result:?}"
        );
    }
    let limiters = &client.inner.limiters;
    assert_eq!(limiters.grants(&Scope::Session("a".to_owned())), 6);
    assert_eq!(limiters.grants(&Scope::Server), 0);
}

// ---- R9 (AC6): the key never shows ------------------------------------------

#[derive(Clone, Default)]
struct CapturedLogs(Arc<Mutex<Vec<u8>>>);

impl CapturedLogs {
    fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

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
struct LogCapture {
    logs: CapturedLogs,
    _default: tracing::subscriber::DefaultGuard,
    _idle: tracing::Dispatch,
}

impl LogCapture {
    fn start() -> Self {
        let logs = CapturedLogs::default();
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(logs.clone())
            .finish();
        let default = tracing::subscriber::set_default(subscriber);
        // tracing-core caches each callsite's interest for the whole process.
        // While only one dispatcher exists, it asks the default of whichever
        // thread reaches a callsite first, so a callsite first hit by a
        // parallel test (no subscriber) would stay muted here and the checks
        // would pass on empty output. A second, idle dispatcher makes it ask
        // every live dispatcher instead; the rebuild re-asks for callsites
        // already cached.
        let idle = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        tracing::callsite::rebuild_interest_cache();
        Self {
            logs,
            _default: default,
            _idle: idle,
        }
    }

    fn text(&self) -> String {
        self.logs.text()
    }
}

#[tokio::test]
async fn failing_request_never_logs_or_returns_the_key() {
    let logs = LogCapture::start();

    let server = MockServer::start().await;
    // The server echoes the key, in header form and bare, in a JSON message…
    Mock::given(path("/api/sessions"))
        .respond_with(
            ResponseTemplate::new(500)
                .insert_header("traceparent", TRACEPARENT)
                .set_body_json(
                    json!({ "message": format!("X-Api-Key: {KEY} rejected; key {KEY}") }),
                ),
        )
        .mount(&server)
        .await;
    // …and in a plain-text body.
    Mock::given(path("/api/server/status"))
        .respond_with(
            ResponseTemplate::new(401).set_body_string(format!("x-api-key={KEY} and {KEY}")),
        )
        .mount(&server)
        .await;
    let client = client(&server.uri());
    let retried = client
        .get::<Value>(Scope::Server, "/api/sessions", &[])
        .await
        .expect_err("500");
    let refused = client
        .send::<(), Value>(Scope::Server, Method::POST, "/api/server/status", None)
        .await
        .expect_err("401");
    let network = WahaClient::new(test_config(&format!("http://{}", closed_port())))
        .expect("client builds")
        .send::<(), Value>(Scope::Server, Method::POST, "/api/sessions", None)
        .await
        .expect_err("refused");

    for err in [&retried, &refused, &network] {
        let shown = format!("{err} {err:?} {:?}", err.message());
        assert!(!shown.contains(KEY), "{shown}");
    }
    for err in [&retried, &refused] {
        assert!(
            err.message().is_some_and(|m| m.contains(REDACTED)),
            "{err:?}"
        );
    }
    assert!(!format!("{client:?}").contains(KEY));

    let output = logs.text();
    assert!(!output.contains(KEY), "{output}");
    // The failures were logged, so the check above means something.
    assert!(output.contains("500"), "{output}");
    assert!(output.contains("401"), "{output}");
    assert!(output.contains(TRACE_ID), "{output}");
    assert!(output.contains(REDACTED), "{output}");
}

#[test]
fn api_key_debug_and_display_print_stars() {
    let key = ApiKey::new(KEY);
    assert_eq!(format!("{key:?}"), "***");
    assert_eq!(format!("{key}"), "***");
    assert_eq!(format!("{:?}", Some(ApiKey::new(KEY))), "Some(***)");
}

#[test]
fn client_config_debug_hides_the_key() {
    let mut config = test_config("https://h/waha");
    config.api_key = Some(ApiKey::new(KEY));
    let debug = format!("{config:?}");
    assert!(!debug.contains(KEY), "{debug}");
    assert!(debug.contains("https://h/waha"), "{debug}");
    // Credentials in a (refused) base URL don't show either.
    let config = ClientConfig::new(url("https://user:p4ssw0rd@h/waha?x-api-key=abc"));
    let debug = format!("{config:?}");
    assert!(
        !debug.contains("p4ssw0rd") && !debug.contains("abc"),
        "{debug}"
    );
}

/// Every log line of a request names its scope, so a failure can be tied to
/// its session (CLAUDE.md: spans per server and session). The session name
/// is not in this path, so only the scope can put it in the line.
#[tokio::test]
async fn request_logs_name_the_scope() {
    let logs = LogCapture::start();
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let err = client(&server.uri())
        .get::<Value>(
            Scope::Session("sales-team".to_owned()),
            "/api/sessions",
            &[],
        )
        .await
        .expect_err("503");
    assert!(
        matches!(err, ApiError::Server { status: 503, .. }),
        "{err:?}"
    );

    let output = logs.text();
    let failed: Vec<&str> = output
        .lines()
        .filter(|line| line.contains("WAHA request failed"))
        .collect();
    let retrying: Vec<&str> = output
        .lines()
        .filter(|line| line.contains("retrying a WAHA GET"))
        .collect();
    assert_eq!((failed.len(), retrying.len()), (4, 3), "{output}");
    for line in failed.iter().chain(&retrying) {
        assert!(line.contains("sales-team"), "{line}");
    }
}

/// The scope's session name goes through the same redaction as the path:
/// a session named after the key, or holding an `x-api-key=` value, must
/// not put either secret in the span that every line of the request carries.
#[tokio::test]
async fn request_logs_never_show_the_key_in_the_scope() {
    let logs = LogCapture::start();
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let client = client(&server.uri());
    for name in [format!("team-{KEY}"), "x-api-key=another-secret".to_owned()] {
        let err = client
            .get::<Value>(Scope::Session(name), "/api/sessions", &[])
            .await
            .expect_err("503");
        assert!(
            matches!(err, ApiError::Server { status: 503, .. }),
            "{err:?}"
        );
    }

    let output = logs.text();
    assert!(!output.contains(KEY), "{output}");
    assert!(!output.contains("another-secret"), "{output}");
    // The lines were logged inside the span, so the checks above mean
    // something.
    let failed: Vec<&str> = output
        .lines()
        .filter(|line| line.contains("WAHA request failed"))
        .collect();
    assert_eq!(failed.len(), 8, "{output}");
    for line in failed {
        assert!(line.contains("Session(\""), "{line}");
        assert!(line.contains(REDACTED), "{line}");
    }
}

/// A 32-hex-digit key fits the trace id field of `traceparent`, so a
/// server or proxy that echoes the key there must not get it into the
/// error, its `Debug` or the logs. The trace id is lowercased, so the echo
/// counts in any letter case, whatever the case of the configured key. Part
/// of a longer key, a shorter key inside the trace id, and a key with a dash
/// echoed across two fields count too.
#[tokio::test]
async fn traceparent_echoing_the_key_never_shows_it() {
    const HEX_KEY: &str = "0123456789abcdef0123456789abcdef";
    // Every key below holds these 16 digits, and every echo shows them in
    // the trace id field.
    const SECRET: &str = "0123456789abcdef";
    let upper = HEX_KEY.to_ascii_uppercase();
    // The configured key, then the header's version and trace id fields.
    let cases = [
        (HEX_KEY.to_owned(), format!("00-{HEX_KEY}")),
        (upper.clone(), format!("00-{upper}")),
        (HEX_KEY.to_owned(), format!("00-{upper}")),
        (upper.clone(), format!("00-{HEX_KEY}")),
        (
            format!("{HEX_KEY}fedcba9876543210fedcba9876543210"),
            format!("00-{upper}"),
        ),
        (
            SECRET.to_ascii_uppercase(),
            format!("00-{SECRET}fedcba9876543210"),
        ),
        (
            format!("ab-{SECRET}"),
            format!("AB-{}FEDCBA9876543210", SECRET.to_ascii_uppercase()),
        ),
    ];
    let logs = LogCapture::start();
    for (key, echo) in &cases {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(500)
                    .insert_header("traceparent", format!("{echo}-00f067aa0ba902b7-01")),
            )
            .mount(&server)
            .await;
        let mut config = test_config(&server.uri());
        config.api_key = Some(ApiKey::new(key.clone()));
        let err = WahaClient::new(config)
            .expect("client builds")
            .get::<Value>(Scope::Server, "/api/sessions", &[])
            .await
            .expect_err("500");
        assert!(
            matches!(err, ApiError::Server { status: 500, .. }),
            "{err:?}"
        );
        assert_eq!(err.trace_id(), None, "{key} {echo}");
        let shown = format!("{err} {err:?}").to_ascii_lowercase();
        assert!(!shown.contains(SECRET), "{key} {echo}: {shown}");
    }

    let output = logs.text();
    assert!(!output.to_ascii_lowercase().contains(SECRET), "{output}");
    // Every request failed inside the capture, four attempts each, so the
    // check above means something.
    let failed = output
        .lines()
        .filter(|line| line.contains("WAHA request failed"))
        .count();
    assert_eq!(failed, 4 * cases.len(), "{output}");
}

// ---- Failed calls (spec M5-05, R3) ------------------------------------------

/// One failed call, as [`Heard`] keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Failed {
    method: String,
    route: &'static str,
    scope: Scope,
    status: Option<u16>,
    kind: &'static str,
    trace_id: Option<String>,
}

/// Keeps what its client says about every call that failed.
#[derive(Default)]
struct Heard(Mutex<Vec<Failed>>);

impl Heard {
    fn calls(&self) -> Vec<Failed> {
        self.0.lock().expect("not poisoned").clone()
    }
}

impl CallObserver for Heard {
    fn failed(&self, call: FailedCall<'_>) {
        self.0.lock().expect("not poisoned").push(Failed {
            method: call.endpoint.method.to_string(),
            route: call.endpoint.path_template,
            scope: call.scope.clone(),
            status: call.error.status(),
            kind: call.error.kind_name(),
            trace_id: call.error.trace_id().map(str::to_owned),
        });
    }
}

/// A client of `base` that tells `heard` about each failed call.
fn observed(base: &str, heard: &Arc<Heard>) -> WahaClient {
    let mut config = test_config(base);
    config.observer = Some(Arc::clone(heard) as Arc<dyn CallObserver>);
    WahaClient::new(config).expect("client builds")
}

/// R3: a failed call says which endpoint it was, as its definition writes
/// it, never the path with the session and chat in it. Retries are one call.
#[tokio::test]
async fn a_failed_call_tells_its_endpoint_and_trace_id_not_its_path() {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(json_error(500, "no chat 4915112345678@c.us"))
        .mount(&server)
        .await;
    let heard = Arc::new(Heard::default());
    let client = observed(&server.uri(), &heard);
    let chat = ChatId::parse("4915112345678@c.us").expect("a chat id");
    let result = client
        .chat_messages("my-session", &chat, &crate::MessagesQuery::new(10))
        .await;
    assert!(result.is_err(), "{result:?}");
    // Retried, and still heard once.
    assert_eq!(received(&server).await.len(), 4);
    assert_eq!(
        heard.calls(),
        [Failed {
            method: "GET".to_owned(),
            route: "/api/{session}/chats/{chatId}/messages",
            scope: Scope::Session("my-session".to_owned()),
            status: Some(500),
            kind: "Server",
            trace_id: Some(TRACE_ID.to_owned()),
        }]
    );
}

/// R3: a call that worked, and a 2xx without JSON where the body doesn't
/// matter, are no failures.
#[tokio::test]
async fn a_call_that_worked_tells_nothing() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/server/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "version": "2026.10.1", "engine": "GOWS", "tier": "PLUS"
        })))
        .mount(&server)
        .await;
    Mock::given(method("DELETE"))
        .respond_with(ResponseTemplate::new(200).set_body_string("deleted"))
        .mount(&server)
        .await;
    let heard = Arc::new(Heard::default());
    let client = observed(&server.uri(), &heard);
    client.server_version().await.expect("the version");
    client.delete_session("default").await.expect("deleted");
    assert_eq!(heard.calls(), []);
}

/// R3: a network failure is heard too, with its kind, and a client
/// without an observer works as before.
#[tokio::test]
async fn a_network_failure_is_heard_with_its_kind() {
    let addr = closed_port();
    let heard = Arc::new(Heard::default());
    let observed = observed(&format!("http://{addr}"), &heard);
    let result = observed.delete_session("default").await;
    assert!(result.is_err(), "{result:?}");
    let calls = heard.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].route, "/api/sessions/{session}");
    assert_eq!(calls[0].method, "DELETE");
    assert_eq!(calls[0].kind, "Network");
    assert_eq!(calls[0].status, None);

    let unobserved = client(&format!("http://{addr}"));
    let result = unobserved.delete_session("default").await;
    assert!(
        matches!(
            result,
            Err(ApiError::Network {
                kind: NetworkKind::Connect,
                ..
            })
        ),
        "{result:?}"
    );
}

/// R3: an answer that the call itself takes for success is no failure: a
/// pairing code request whose 2xx has no JSON, and a 422 for a passkey step
/// that has nothing pending. Other errors of the same calls are.
#[tokio::test]
async fn an_error_the_call_takes_for_success_is_not_heard() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/default/auth/request-code"))
        .respond_with(ResponseTemplate::new(201).set_body_string("sent"))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/default/auth/passkey/challenge"))
        .respond_with(json_error(422, "nothing pending"))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/default/auth/passkey/confirmation"))
        .respond_with(json_error(422, "nothing pending"))
        .mount(&server)
        .await;
    let heard = Arc::new(Heard::default());
    let client = observed(&server.uri(), &heard);
    let code = client
        .request_code("default", "491701234567", None)
        .await
        .expect("sent, without a code");
    assert_eq!(code.code, None);
    assert!(
        client
            .passkey_challenge("default")
            .await
            .expect("none")
            .is_none()
    );
    let confirmation = client.passkey_confirmation("default").await;
    assert!(confirmation.expect("none").is_none());
    assert_eq!(heard.calls(), []);

    // The same request failing for real is heard.
    Mock::given(method("POST"))
        .and(path("/api/default/auth/request-code"))
        .respond_with(json_error(500, "boom"))
        .mount(&server)
        .await;
    let failed = client.request_code("default", "491701234567", None).await;
    assert!(failed.is_err(), "{failed:?}");
    let routes: Vec<&str> = heard.calls().iter().map(|call| call.route).collect();
    assert_eq!(routes, ["/api/{session}/auth/request-code"]);
}

/// Spec M5-05, R5: a name the user typed loses the client's key and any
/// `x-api-key=` value, and the key itself is never handed out.
#[test]
fn mask_key_takes_the_key_out_of_text() {
    let client = client("http://127.0.0.1:9");
    assert_eq!(client.mask_key(&format!("prod {KEY} box")), "prod *** box");
    assert_eq!(client.mask_key("lab x-api-key=abc123"), "lab x-api-key=***");
    assert_eq!(client.mask_key("nothing"), "nothing");
}

/// Spec M5-05, R5 (review LOW-E): `mask_key` also takes out the key in
/// another letter case and percent-encoded, with either case of hex.
#[test]
fn mask_key_takes_out_the_key_in_any_case_and_percent_encoded() {
    let mut config = ClientConfig::new(url("http://127.0.0.1:9"));
    config.api_key = Some(ApiKey::new("k3y/Se+cret"));
    let client = WahaClient::new(config).expect("client builds");
    for (text, masked) in [
        ("a K3Y/SE+CRET b", "a *** b"),
        ("a k3y%2FSe%2Bcret b", "a *** b"),
        ("a K3Y%2fSE%2bCRET b", "a *** b"),
        ("a k3y/Se+cret b", "a *** b"),
    ] {
        assert_eq!(client.mask_key(text), masked, "{text}");
    }
}
