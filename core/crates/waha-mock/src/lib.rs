//! `waha-mock`: a mock WAHA server (axum) for tests and UI development.
//!
//! It serves the minimum WAHA REST API and the `/ws` event feed (spec P0-07,
//! Plan §4.11), with a deterministic clock and a small built-in seed.
//!
//! ```no_run
//! # async fn demo() -> std::io::Result<()> {
//! use waha_mock::{MockConfig, MockServer};
//! let mock = MockServer::start(MockConfig::default()).await?;
//! println!("WAHA at {}", mock.base_url());
//! # Ok(()) }
//! ```

mod clock;
mod config;
mod log;
mod routes;
pub mod seed;
mod state;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

pub use clock::CLOCK_START_MS;
pub use config::{DEFAULT_API_KEY, DEFAULT_VERSION, Engine, LogSink, MockConfig, UnknownEngine};
use serde_json::Value;
use tokio::sync::oneshot;

/// Errors from [`MockHandle`] calls.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MockError {
    /// No session with this name exists.
    #[error("session {0:?} does not exist")]
    UnknownSession(String),
    /// A `message.any` payload without a field the mock needs to file it
    /// (`id`, `fromMe`, and `from` or `to`).
    #[error("message payload is missing {0}")]
    InvalidMessage(&'static str),
}

/// Starts mock servers.
pub struct MockServer;

impl MockServer {
    /// Binds `config.addr` (a free localhost port by default) and serves the
    /// mock in the background until the handle is dropped or shut down (R1).
    pub async fn start(config: MockConfig) -> std::io::Result<MockHandle> {
        let listener = tokio::net::TcpListener::bind(config.addr).await?;
        let addr = listener.local_addr()?;
        let base_url = format!("http://{addr}");
        let state = Arc::new(state::State::new(&config, base_url.clone()));
        let app = routes::router(Arc::clone(&state));
        let (stop, stopped) = oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = stopped.await;
                })
                .await;
        });
        Ok(MockHandle {
            addr,
            base_url,
            state,
            stop: Some(stop),
            task: Some(task),
        })
    }
}

/// A running mock. Dropping it stops the server.
pub struct MockHandle {
    addr: SocketAddr,
    base_url: String,
    state: Arc<state::State>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl MockHandle {
    /// The address the server listens on.
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// The server's base URL, for example `http://127.0.0.1:52344`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The mock clock, in milliseconds since the Unix epoch. It starts at
    /// [`CLOCK_START_MS`].
    pub fn now_ms(&self) -> i64 {
        self.state.now_ms()
    }

    /// Moves the mock clock forward. Nothing else moves it (R5).
    pub fn advance_clock(&self, by: Duration) {
        self.state.advance_clock(by);
    }

    /// Sends an event envelope to every subscribed socket and returns its id.
    /// A `message.any` payload is also stored first, so later REST calls
    /// return it (R6).
    pub fn emit(&self, session: &str, event: &str, payload: Value) -> Result<String, MockError> {
        self.state.emit(session, event, payload)
    }

    /// Stops the server and waits for it to finish.
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for MockHandle {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// The internal crates this crate depends on, in the direction Plan §2 allows.
/// Checked by `just check-deps`; the list grows only by editing that table first.
pub fn internal_dependencies() -> [&'static str; 1] {
    [waha_types::crate_name()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "waha-mock");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(super::internal_dependencies(), ["waha-types"]);
    }
}
