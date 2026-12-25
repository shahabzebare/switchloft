//! `get_file` (spec M3-12, R5 and AC2): which origins get the key, against
//! two wiremock servers, the WAHA server and another origin that stands in
//! for S3, in real time with no waits; and the timeouts, on a paused clock
//! against raw socket servers in the test's runtime (see the section below).

use std::num::NonZeroU32;

use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::{ApiKey, ClientConfig, RateLimit};

const KEY: &str = "files-k3y-s3cr3t";

/// A presigned query, as S3 hands out: credentials that must stay out of
/// every error and log line.
const SIGNED: &str = "X-Amz-Credential=AKIAEXAMPLE&X-Amz-Signature=deadbeefcafe";

fn url(text: &str) -> Url {
    Url::parse(text).expect("test URL parses")
}

/// A client of `base` with the key and a rate that never binds.
fn client(base: &str) -> WahaClient {
    let mut config = ClientConfig::new(url(base));
    config.api_key = Some(ApiKey::new(KEY));
    let lots = NonZeroU32::new(10_000).expect("non-zero");
    config.session_rate = RateLimit::new(lots, lots);
    config.server_rate = RateLimit::new(lots, lots);
    WahaClient::new(config).expect("client builds")
}

/// Every request `server` got, with whether it carried the key.
async fn keys_seen(server: &MockServer) -> Vec<(String, bool)> {
    server
        .received_requests()
        .await
        .expect("recording is on")
        .iter()
        .map(|request| {
            let key = request
                .headers
                .get("x-api-key")
                .map(|value| value.as_bytes());
            assert!(
                key.is_none_or(|key| key == KEY.as_bytes()),
                "only ever the client's key"
            );
            (request.url.path().to_owned(), key.is_some())
        })
        .collect()
}

/// The whole body, chunk by chunk.
async fn read_all(body: &mut FileBody) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(chunk) = body.chunk().await.expect("the body reads") {
        all.extend_from_slice(&chunk);
    }
    all
}

fn file(bytes: &[u8], mime: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(bytes.to_vec(), mime)
}

/// R5: a file on the server's own origin gets the key, also with a subpath
/// in the base URL, and its body comes whole with its type and length.
#[tokio::test]
async fn a_file_on_the_servers_origin_gets_the_key() {
    let waha = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/files/default/A.jpg"))
        .respond_with(file(b"jpeg bytes", "image/jpeg"))
        .mount(&waha)
        .await;
    let client = client(&format!("{}/waha", waha.uri()));
    let mut body = client
        .get_file(url(&format!("{}/api/files/default/A.jpg", waha.uri())))
        .await
        .expect("the file comes");
    assert_eq!(body.content_type(), Some("image/jpeg"));
    assert_eq!(body.content_length(), Some(10));
    assert_eq!(read_all(&mut body).await, b"jpeg bytes");
    assert_eq!(
        keys_seen(&waha).await,
        [("/api/files/default/A.jpg".to_owned(), true)]
    );
}

/// R5, AC2: a file on another origin never gets the key.
#[tokio::test]
async fn a_file_on_another_origin_never_gets_the_key() {
    let (waha, s3) = (MockServer::start().await, MockServer::start().await);
    Mock::given(method("GET"))
        .and(path("/bucket/A.jpg"))
        .respond_with(file(b"from s3", "image/jpeg"))
        .mount(&s3)
        .await;
    let client = client(&waha.uri());
    let mut body = client
        .get_file(url(&format!("{}/bucket/A.jpg?{SIGNED}", s3.uri())))
        .await
        .expect("the file comes");
    assert_eq!(read_all(&mut body).await, b"from s3");
    assert_eq!(keys_seen(&s3).await, [("/bucket/A.jpg".to_owned(), false)]);
    assert_eq!(keys_seen(&waha).await, []);
}

/// R5, AC2: a redirect from the server to another origin is followed
/// without the key.
#[tokio::test]
async fn a_redirect_to_another_origin_drops_the_key() {
    let (waha, s3) = (MockServer::start().await, MockServer::start().await);
    Mock::given(method("GET"))
        .and(path("/api/files/default/B.pdf"))
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/bucket/B.pdf?{SIGNED}", s3.uri())),
        )
        .mount(&waha)
        .await;
    Mock::given(method("GET"))
        .and(path("/bucket/B.pdf"))
        .respond_with(file(b"%PDF", "application/pdf"))
        .mount(&s3)
        .await;
    let client = client(&waha.uri());
    let mut body = client
        .get_file(url(&format!("{}/api/files/default/B.pdf", waha.uri())))
        .await
        .expect("the redirect is followed");
    assert_eq!(read_all(&mut body).await, b"%PDF");
    assert_eq!(
        keys_seen(&waha).await,
        [("/api/files/default/B.pdf".to_owned(), true)]
    );
    assert_eq!(keys_seen(&s3).await, [("/bucket/B.pdf".to_owned(), false)]);
}

/// A relative `Location` on the server's origin keeps the key.
#[tokio::test]
async fn a_relative_redirect_on_the_same_origin_keeps_the_key() {
    let waha = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/files/default/old.ogg"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "new.ogg"))
        .mount(&waha)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/files/default/new.ogg"))
        .respond_with(file(b"OggS", "audio/ogg"))
        .mount(&waha)
        .await;
    let client = client(&waha.uri());
    let mut body = client
        .get_file(url(&format!("{}/api/files/default/old.ogg", waha.uri())))
        .await
        .expect("the redirect is followed");
    assert_eq!(read_all(&mut body).await, b"OggS");
    assert_eq!(
        keys_seen(&waha).await,
        [
            ("/api/files/default/old.ogg".to_owned(), true),
            ("/api/files/default/new.ogg".to_owned(), true)
        ]
    );
}

/// Once a hop left the server's origin, no later hop carries the key, not
/// even one back on the server: another host can't send the client there
/// with it.
#[tokio::test]
async fn after_another_origin_no_hop_gets_the_key() {
    let (waha, s3) = (MockServer::start().await, MockServer::start().await);
    Mock::given(method("GET"))
        .and(path("/bucket/C.jpg"))
        .respond_with(ResponseTemplate::new(302).insert_header(
            "location",
            format!("{}/api/files/default/C.jpg", waha.uri()),
        ))
        .mount(&s3)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/files/default/C.jpg"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&waha)
        .await;
    let client = client(&waha.uri());
    let error = client
        .get_file(url(&format!("{}/bucket/C.jpg", s3.uri())))
        .await
        .expect_err("the server wants the key");
    assert_eq!(error.status(), Some(401));
    assert_eq!(
        keys_seen(&waha).await,
        [("/api/files/default/C.jpg".to_owned(), false)]
    );
}

/// At most five redirects are followed; the sixth answer is an error with
/// its 3xx status.
#[tokio::test]
async fn more_than_five_redirects_is_an_error() {
    let waha = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/files/loop"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/api/files/loop"))
        .mount(&waha)
        .await;
    let client = client(&waha.uri());
    let error = client
        .get_file(url(&format!("{}/api/files/loop", waha.uri())))
        .await
        .expect_err("too many redirects");
    assert_eq!(error.status(), Some(302));
    assert_eq!(keys_seen(&waha).await.len(), 1 + MAX_REDIRECTS);
}

/// R6: 404 and 410 can be told apart, and neither keeps the body, which
/// can repeat the signed request.
#[tokio::test]
async fn a_404_and_a_410_keep_their_status_and_no_body() {
    let waha = MockServer::start().await;
    for (name, status) in [("gone", 410), ("missing", 404)] {
        Mock::given(method("GET"))
            .and(path(format!("/api/files/{name}")))
            .respond_with(ResponseTemplate::new(status).set_body_string(format!(
                "<Error><StringToSign>{SIGNED}</StringToSign></Error>"
            )))
            .mount(&waha)
            .await;
    }
    let client = client(&waha.uri());
    for (name, status) in [("gone", 410), ("missing", 404)] {
        let error = client
            .get_file(url(&format!("{}/api/files/{name}?{SIGNED}", waha.uri())))
            .await
            .expect_err("an error status");
        assert_eq!(error.status(), Some(status));
        assert_eq!(error.message(), None, "{status}: no body");
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains("X-Amz"), "{text}");
            assert!(!text.contains(name), "{text}");
            assert!(!text.contains(KEY), "{text}");
        }
    }
}

/// A URL that isn't http or https sends nothing.
#[tokio::test]
async fn a_url_that_isnt_http_sends_nothing() {
    let waha = MockServer::start().await;
    let client = client(&waha.uri());
    let error = client
        .get_file(url("ftp://127.0.0.1/api/files/a.jpg"))
        .await
        .expect_err("not http");
    assert!(
        matches!(error, ApiError::InvalidRequest { .. }),
        "{error:?}"
    );
    assert_eq!(keys_seen(&waha).await, []);
}

/// A body bigger than one chunk comes whole, in order.
#[tokio::test]
async fn a_large_body_comes_whole_in_chunks() {
    let waha = MockServer::start().await;
    let bytes: Vec<u8> = (0..400_000u32).map(|n| (n % 251) as u8).collect();
    Mock::given(method("GET"))
        .and(path("/api/files/big.bin"))
        .respond_with(file(&bytes, "application/octet-stream"))
        .mount(&waha)
        .await;
    let client = client(&waha.uri());
    let mut body = client
        .get_file(url(&format!("{}/api/files/big.bin", waha.uri())))
        .await
        .expect("the file comes");
    assert_eq!(body.content_length(), Some(400_000));
    assert_eq!(read_all(&mut body).await, bytes);
}

/// Nothing listening is a network error.
#[tokio::test]
async fn nothing_listening_is_a_network_error() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("binds");
        listener.local_addr().expect("has an address").port()
    };
    let client = client(&format!("http://127.0.0.1:{port}"));
    let error = client
        .get_file(url(&format!(
            "http://127.0.0.1:{port}/api/files/a?{SIGNED}"
        )))
        .await
        .expect_err("nothing listens");
    assert!(matches!(error, ApiError::Network { .. }), "{error:?}");
    assert!(!format!("{error:?}").contains("X-Amz"));
}

// ---- Timeouts (reviews M2 and H1) ---------------------------------------------------
//
// On a paused clock, with the real timeouts: a server on a raw socket in the
// same runtime, on a 127.0.0.1 literal, so nothing waits for DNS. While a
// socket's readiness is on its way from the kernel, the runtime has nothing
// to do, and a paused clock would jump straight to the next timeout:
// `fine_steps` keeps those jumps to 1 ms.

use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// A task that wakes every millisecond of the paused clock, until dropped.
struct FineSteps(JoinHandle<()>);

impl Drop for FineSteps {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn fine_steps() -> FineSteps {
    FineSteps(tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }))
}

/// A client of `base` with the client's default request timeout (30 s), and
/// a connect timeout far past every timeout under test.
fn paused_client(base: &str) -> WahaClient {
    let mut config = ClientConfig::new(url(base));
    config.api_key = Some(ApiKey::new(KEY));
    config.timeouts.connect = Duration::from_secs(300);
    WahaClient::new(config).expect("client builds")
}

/// A server on a raw socket: it takes one connection, reads the request's
/// head, then does `answer` with it. Returns its base URL; the task stops
/// with the test's runtime.
async fn raw_server<F, A>(answer: F) -> String
where
    F: FnOnce(TcpStream) -> A + Send + 'static,
    A: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("binds");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a connection");
        let mut head = Vec::new();
        let mut byte = [0; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).await.expect("reads") == 0 {
                return;
            }
            head.push(byte[0]);
        }
        answer(stream).await;
    });
    base
}

/// An hour of the paused clock at most, so a download that never gives up
/// fails the test.
async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(3600), future)
        .await
        .unwrap_or_else(|_| panic!("{what} never gave up"))
}

fn is_timeout(error: &ApiError) -> bool {
    matches!(
        error,
        ApiError::Network {
            kind: crate::NetworkKind::Timeout,
            ..
        }
    )
}

/// Review M2: a server that never sends its headers is a timeout after
/// `FILE_HEADERS_TIMEOUT`, not before, and the error names no URL.
#[tokio::test(start_paused = true)]
async fn a_server_that_never_answers_times_out_after_the_headers_timeout() {
    let _steps = fine_steps();
    let base = raw_server(|stream| async move {
        let _held = stream;
        std::future::pending::<()>().await;
    })
    .await;
    let client = paused_client(&base);
    let start = Instant::now();
    let error = soon(
        "the headers",
        client.get_file(url(&format!("{base}/api/files/stall?{SIGNED}"))),
    )
    .await
    .expect_err("no headers");
    let waited = start.elapsed();
    assert!(is_timeout(&error), "{error:?}");
    assert!(
        waited >= FILE_HEADERS_TIMEOUT && waited < FILE_HEADERS_TIMEOUT + Duration::from_secs(1),
        "{waited:?}"
    );
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains("stall") && !text.contains("X-Amz"), "{text}");
    }
}

/// Review M2: a body that stops coming is a timeout after
/// `FILE_IDLE_TIMEOUT`, whatever was read before.
#[tokio::test(start_paused = true)]
async fn a_body_that_stalls_times_out_after_the_idle_timeout() {
    let _steps = fine_steps();
    let base = raw_server(|mut stream| async move {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
                    Content-Length: 100\r\n\r\n";
        stream.write_all(head.as_bytes()).await.expect("writes");
        stream.write_all(&[7; 10]).await.expect("writes");
        stream.flush().await.expect("flushes");
        std::future::pending::<()>().await;
    })
    .await;
    let client = paused_client(&base);
    let mut body = soon(
        "the headers",
        client.get_file(url(&format!("{base}/api/files/stall"))),
    )
    .await
    .expect("the headers come");
    let mut got = Vec::new();
    while got.len() < 10 {
        let chunk = soon("the first bytes", body.chunk()).await;
        got.extend_from_slice(&chunk.expect("reads").expect("not the end"));
    }
    assert_eq!(got, [7; 10]);
    let start = Instant::now();
    let error = soon("the stall", body.chunk())
        .await
        .expect_err("the body stalls");
    let waited = start.elapsed();
    assert!(is_timeout(&error), "{error:?}");
    assert!(
        waited >= FILE_IDLE_TIMEOUT && waited < FILE_IDLE_TIMEOUT + Duration::from_secs(1),
        "{waited:?}"
    );
}

/// Review M2: a slow body that keeps coming finishes: a chunk every 30 s,
/// two minutes in all, past the idle timeout and the client's own 30 s
/// request timeout.
#[tokio::test(start_paused = true)]
async fn a_slow_body_that_keeps_coming_finishes() {
    let _steps = fine_steps();
    let base = raw_server(|mut stream| async move {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\
                    Content-Length: 40\r\n\r\n";
        stream.write_all(head.as_bytes()).await.expect("writes");
        stream.flush().await.expect("flushes");
        for n in 0..4u8 {
            tokio::time::sleep(Duration::from_secs(30)).await;
            stream.write_all(&[n; 10]).await.expect("writes");
            stream.flush().await.expect("flushes");
        }
    })
    .await;
    let client = paused_client(&base);
    let start = Instant::now();
    let mut body = soon(
        "the headers",
        client.get_file(url(&format!("{base}/api/files/slow"))),
    )
    .await
    .expect("the headers come");
    let all = soon("the body", read_all(&mut body)).await;
    assert_eq!(all.len(), 40);
    assert!(
        start.elapsed() >= Duration::from_secs(120),
        "{:?}",
        start.elapsed()
    );
}
