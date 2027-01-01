//! `waha-mock`: a mock WAHA server (axum) for tests and UI development.
//!
//! It serves the minimum WAHA REST API and the `/ws` event feed (spec P0-07,
//! Plan §4.11), with a deterministic clock and a small built-in seed. For the
//! M3 read path (spec M3-02) it adds the chats, media, people and presence
//! endpoints, expiring `/api/files`, a foreign origin for S3-like and CDN
//! URLs, fault injection ([`MockHandle::fault`]), a request log
//! ([`MockHandle::requests`]) and event payload [`builders`]. For the
//! WebSocket client (spec M1-09) it can cut every socket
//! ([`MockHandle::drop_sockets`]) and stop answering pings
//! ([`MockHandle::set_ignore_pings`]). For adding servers (spec M1-14) it
//! takes a second key that reaches one session only ([`ScopedKey`]). For
//! sessions and pairing (spec M2-01) it serves the session lifecycle and
//! pairing routes, and plays named [`Scenario`]s on its clock
//! ([`MockHandle::start_scenario`]).
//!
//! ```no_run
//! # async fn demo() -> std::io::Result<()> {
//! use waha_mock::{MockConfig, MockServer};
//! let mock = MockServer::start(MockConfig::default()).await?;
//! println!("WAHA at {}", mock.base_url());
//! # Ok(()) }
//! ```

pub mod builders;
mod clock;
mod config;
mod fault;
pub mod fixtures;
mod foreign;
mod log;
mod percent;
mod request_log;
mod routes;
mod scenarios;
pub mod seed;
mod sessions;
mod state;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

pub use clock::CLOCK_START_MS;
pub use config::{
    DEFAULT_API_KEY, DEFAULT_FILES_LIFETIME, DEFAULT_VERSION, Duplicates, Engine, LogSink,
    MockConfig, ScopedActions, ScopedKey, Seed, UnknownEngine, UnknownSeed,
};
pub use fault::Fault;
pub use foreign::ForeignOrigin;
pub use request_log::RequestRecord;
pub use scenarios::{Failure, Scenario, UnknownScenario};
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
    /// A fault that can't be applied: a bad route pattern (or one with `?`
    /// or `#`), a bad method, a status outside 400 to 599, a count of 0, a
    /// barrier count that isn't a multiple of its size, or a body on anything
    /// but a status.
    #[error("invalid fault: {0}")]
    InvalidFault(String),
    /// A scenario that can't happen on this mock's engine.
    #[error("invalid scenario: {0}")]
    InvalidScenario(String),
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

    /// Moves the mock clock forward. Nothing else moves it (R5). Scenario
    /// steps on the way are taken one by one, each at its own time.
    pub fn advance_clock(&self, by: Duration) {
        self.state.advance_clock(by);
    }

    /// Starts `scenario` on a session at once, whatever the session was doing
    /// (spec M2-01, R9). Each step sends `session.status`.
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name, and
    /// [`MockError::InvalidScenario`] for [`Scenario::Passkey`] on an engine
    /// other than GOWS.
    pub fn start_scenario(&self, session: &str, scenario: Scenario) -> Result<(), MockError> {
        self.state.start_scenario(session, scenario)
    }

    /// Keeps `scenario` until a session called `session` starts, and plays it
    /// then, once. The session may not exist yet, so a test can cover create,
    /// start and pair (Plan §6.3) from the client's side alone.
    ///
    /// Without a scenario, a session that isn't logged in plays
    /// [`Scenario::QrExpire`] when it starts, and one that is goes WORKING.
    ///
    /// # Errors
    ///
    /// [`MockError::InvalidScenario`] for [`Scenario::Passkey`] on an engine
    /// other than GOWS.
    pub fn scenario_on_start(&self, session: &str, scenario: Scenario) -> Result<(), MockError> {
        self.state.scenario_on_start(session, scenario)
    }

    /// The sessions that were logged out with `{"apps": {"purge": true}}`,
    /// in order (spec M2-01, R3).
    pub fn purged_apps(&self) -> Vec<String> {
        self.state.purged_apps()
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

    /// Stores `message.any` payloads the way WAHA stores messages that came
    /// while no socket was open: later REST calls return them, and no event
    /// is sent (spec M3-06, AC2). They are stored in order, until one that
    /// can't be.
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name, and
    /// [`MockError::InvalidMessage`] like [`MockHandle::emit`].
    pub fn store_messages(&self, session: &str, messages: Vec<Value>) -> Result<(), MockError> {
        self.state.store_messages(session, messages)
    }

    /// The engine the mock pretends to run.
    pub fn engine(&self) -> Engine {
        self.state.engine
    }

    /// Starts the foreign origin (R3), or returns the one already running:
    /// a second server for S3-like and CDN-like URLs. Picture URLs and
    /// `/_mock/redirect/…` point at it. It stops with the mock.
    ///
    /// # Errors
    ///
    /// Fails if no port can be bound, or if the mock is shutting down.
    pub async fn start_foreign_origin(&self) -> std::io::Result<ForeignOrigin> {
        self.state.foreign().await
    }

    /// Every request so far, oldest first (R7). A request is recorded once
    /// it has an answer, or with no status once the mock notices that its
    /// client went away. Requests to the control routes aren't recorded,
    /// except `/_mock/redirect/…`. The log keeps the latest 10,000.
    pub fn requests(&self) -> Vec<RequestRecord> {
        self.state.requests.records()
    }

    /// The most requests whose path starts with `path_prefix` that were in
    /// flight at the same moment (R7). The prefix is compared with the
    /// logged path, which has the key masked (see [`RequestRecord::path`]),
    /// raw and percent-decoded. With a very short key, such as `k`, the
    /// masking also hides ordinary segments that contain it, and a prefix
    /// naming them matches nothing: use a key no segment contains.
    pub fn max_in_flight(&self, path_prefix: &str) -> usize {
        self.state.requests.max_in_flight(path_prefix)
    }

    /// Injects `fault` into the next calls whose path matches
    /// `route_pattern`, in axum's syntax (`/api/{session}/chats/overview`,
    /// `/api/files/{*path}`), whatever the method unless [`Fault::method`]
    /// names one (R8). The control routes are never faulted, and a call to
    /// `/api/…` or `/ws` without a key the mock knows gets its 401 without
    /// using the fault up. When several faults match, the oldest applies.
    ///
    /// # Errors
    ///
    /// [`MockError::InvalidFault`] for a bad pattern (or one with `?` or
    /// `#`), a status outside 400 to 599, a count of 0, or a barrier count
    /// that isn't a multiple of its size. Also for a method that isn't one,
    /// and for a body on anything but a status.
    pub fn fault(&self, route_pattern: &str, fault: Fault) -> Result<(), MockError> {
        self.state.faults.add(route_pattern, &fault)
    }

    /// Gives the file `name` under `/api/files/` (what follows `/api/files/`
    /// in its URL, such as `default/A.pdf`) `bytes` bytes: its name,
    /// repeated, whatever its type (spec M3-12, AC5). Test infrastructure for
    /// large media: the file is still created by an event or a
    /// `downloadMedia=true` call as usual, and expires as usual.
    pub fn set_file_size(&self, name: &str, bytes: usize) {
        self.state.placeholder.set_size(name, bytes);
    }

    /// Adds `GET /api/contacts/all` entries to a session, for tests that need
    /// many contacts. Each should have at least an `id`.
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name.
    pub fn add_contacts(&self, session: &str, contacts: Vec<Value>) -> Result<(), MockError> {
        self.state.add_contacts(session, contacts)
    }

    /// Answers `GET /api/{session}/groups/{id}` with `info`, as it is, for
    /// the group its `id` names, and `participants/v2` with its
    /// `participants`: for tests of answers in other shapes, or that
    /// changed (spec M3-22). It replaces that group's seeded info. An
    /// `info` without a string `id` is kept, but no route finds it.
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name.
    pub fn set_group(&self, session: &str, info: Value) -> Result<(), MockError> {
        self.state.set_group(session, info)
    }

    /// Gives these ids of a session a profile picture: its picture routes
    /// then answer with a link to one, for tests of people without a chat
    /// (spec M3-22).
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name.
    pub fn add_pictures(&self, session: &str, ids: &[&str]) -> Result<(), MockError> {
        self.state.add_pictures(session, ids)
    }

    /// Adds `(lid, pn)` pairs to a session, for tests that page `/lids`.
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name.
    pub fn add_lid_pairs(
        &self,
        session: &str,
        pairs: Vec<(String, String)>,
    ) -> Result<(), MockError> {
        self.state.add_lid_pairs(session, pairs)
    }

    /// Removes a session, as if someone else deleted it on the server (spec
    /// M1-15, AC2). No event is sent: WAHA documents none for it.
    ///
    /// # Errors
    ///
    /// [`MockError::UnknownSession`] if no session has this name.
    pub fn remove_session(&self, session: &str) -> Result<(), MockError> {
        self.state.remove_session(session)
    }

    /// Cuts every open `/ws` socket at once, with no close frame, as a
    /// network drop would (spec M1-09, AC4). Clients see the stream end
    /// without a close handshake; new sockets open as usual.
    pub fn drop_sockets(&self) {
        self.state.drop_sockets();
    }

    /// While `ignore` is true, `/ws` sockets stop reading what clients send,
    /// so a ping gets no pong (spec M1-09, AC5). Events are still sent. Set
    /// it before a client connects to cover that socket from its start;
    /// turning it off makes sockets read again and answer the pings that
    /// waited.
    pub fn set_ignore_pings(&self, ignore: bool) {
        self.state.set_ignore_pings(ignore);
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
