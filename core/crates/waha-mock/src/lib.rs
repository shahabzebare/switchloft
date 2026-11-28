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
pub mod fixtures;
mod log;
mod routes;
pub mod seed;
mod state;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

pub use clock::CLOCK_START_MS;
pub use config::{
    DEFAULT_API_KEY, DEFAULT_VERSION, Engine, LogSink, MockConfig, Seed, UnknownEngine, UnknownSeed,
};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

/// Errors from [`MockHandle`] calls.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MockError {
    /// No session with this name exists.
    #[error("session {0:?} does not exist")]
    UnknownSession(String),
    /// A `message.any` payload without a field the mock needs to file it
    /// (`id`, `timestamp`, `fromMe`, and `from` or `to`).
    #[error("message payload is missing {0}")]
    InvalidMessage(&'static str),
}

/// Starts mock servers.
pub struct MockServer;

impl MockServer {
    /// Binds `config.addr` (a free localhost port by default) and serves the
    /// mock in the background until the handle is dropped or shut down (R1).
    /// With [`Seed::TenK`] it first generates the 10k chat on a blocking
    /// thread, which takes a moment (well under a second in release builds).
    ///
    /// # Errors
    ///
    /// Fails if the address can't be bound (for example a port in use), or if
    /// generating the 10k chat panicked.
    pub async fn start(config: MockConfig) -> std::io::Result<MockHandle> {
        let tenk = match config.seed {
            // CPU-heavy: keep it off the async runtime.
            Seed::TenK => Some(
                tokio::task::spawn_blocking(|| {
                    fixtures::tenk::messages(fixtures::tenk::DEFAULT_SEED)
                })
                .await
                .map_err(std::io::Error::other)?,
            ),
            Seed::Builtin => None,
        };
        let listener = tokio::net::TcpListener::bind(config.addr).await?;
        let addr = listener.local_addr()?;
        let base_url = format!("http://{addr}");
        let (state, sockets_done) = state::State::new(&config, base_url.clone(), tenk);
        let state = Arc::new(state);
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
            sockets_done,
        })
    }
}

/// A running mock. Dropping it stops the server and closes its sockets;
/// [`MockHandle::shutdown`] does the same and waits for both.
#[must_use = "dropping the handle stops the server"]
pub struct MockHandle {
    addr: SocketAddr,
    base_url: String,
    state: Arc<state::State>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
    /// Ends once every socket task has finished after a stop.
    sockets_done: mpsc::Receiver<()>,
}

impl std::fmt::Debug for MockHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MockHandle")
            .field("base_url", &self.base_url)
            .field("now_ms", &self.now_ms())
            .finish_non_exhaustive()
    }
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
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name, and
    /// [`MockError::InvalidMessage`] if a `message.any` payload lacks `id`,
    /// `timestamp`, `fromMe`, or the chat field (`from`, or `to` for own
    /// messages). Nothing is sent in either case.
    pub fn emit(&self, session: &str, event: &str, payload: Value) -> Result<String, MockError> {
        self.state.emit(session, event, payload)
    }

    /// Stops the server: open sockets get a "going away" close frame, new
    /// connections are refused, and this returns once the server and every
    /// socket task have finished.
    pub async fn shutdown(mut self) {
        self.stop_all();
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
        // `None` once every socket task has dropped its guard.
        let _ = self.sockets_done.recv().await;
    }

    fn stop_all(&mut self) {
        self.state.stop();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

impl Drop for MockHandle {
    fn drop(&mut self) {
        self.stop_all();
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
