//! The API key never reaches a log line (spec M1-09: R3, AC1), from
//! `tracing` or from the `log` crate, which tungstenite logs through.
//!
//! This is the only test in its binary on purpose: it installs process-wide
//! loggers, and tracing caches which callsites are on for the whole
//! process, so tests on other threads would make a per-thread capture
//! flaky.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::mpsc::Receiver;
use tokio::time::timeout;
use waha_mock::{Fault, MockConfig, MockServer};
use waha_types::ServerId;
use waha_ws::{ApiKey, Backoff, DisconnectReason, Scope, WsClient, WsConfig, WsOutput, WsSignal};

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

async fn next_signal(outputs: &mut Receiver<WsOutput>) -> WsSignal {
    match timeout(WAIT, outputs.recv())
        .await
        .expect("an output in time")
        .expect("the channel is open")
    {
        WsOutput::Signal(signal) => signal,
        WsOutput::Event(envelope) => panic!("expected a signal, got event {}", envelope.event),
    }
}

/// Every `log` record, from any crate.
static LOG_RECORDS: Mutex<String> = Mutex::new(String::new());

struct CaptureLog;

impl log::Log for CaptureLog {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!(
            "{} {}: {}\n",
            record.level(),
            record.target(),
            record.args()
        );
        LOG_RECORDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_str(&line);
    }

    fn flush(&self) {}
}

static CAPTURE_LOG: CaptureLog = CaptureLog;

/// A writer for the tracing capture.
#[derive(Clone, Default)]
struct TracingLines(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for TracingLines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// AC1, R3: across a 401, a connect, a drop and a reconnect, neither the
/// tracing output nor any `log` record holds the key, raw or encoded; the
/// URL shows as `x-api-key=***`.
#[tokio::test]
async fn captured_logs_never_contain_the_key() {
    const KEY: &str = "s3cr3t/K+y&=%ZZ";
    const ENCODED: &str = "s3cr3t%2FK%2By%26%3D%25ZZ";
    log::set_logger(&CAPTURE_LOG).expect("the only logger");
    log::set_max_level(log::LevelFilter::Trace);
    let lines = TracingLines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).expect("the only subscriber");

    let mock = MockServer::start(MockConfig {
        api_key: KEY.to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts");
    mock.fault("/ws", Fault::status(401)).expect("fault");
    let mut config = WsConfig::new(
        ServerId::new(),
        mock.base_url(),
        ApiKey::new(KEY),
        Scope::AllSessions,
    );
    config.backoff = Backoff {
        initial: Duration::from_millis(50),
        max: Duration::from_millis(200),
        reset_after: Duration::from_secs(30),
    };
    let (_handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected {
            reason: DisconnectReason::Unauthorized,
            ..
        }
    ));
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Connected { .. }
    ));
    mock.drop_sockets();
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected { .. }
    ));
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Reconnected { .. }
    ));

    let traced = String::from_utf8_lossy(&lines.0.lock().unwrap_or_else(PoisonError::into_inner))
        .into_owned();
    let logged = LOG_RECORDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert!(
        traced.contains("x-api-key=***"),
        "the scrubbed URL is logged: {traced}"
    );
    for (what, text) in [("tracing", &traced), ("log", &logged)] {
        for secret in [KEY, ENCODED, "s3cr3t"] {
            assert!(
                !text.contains(secret),
                "{what} output holds {secret:?}:\n{text}"
            );
        }
    }
}
