//! Servers against `waha-mock` over real sockets, a real `store.db` and
//! `MemoryStore` (spec M1-14, test plan). Nothing here touches the OS
//! keychain, and nothing sleeps: every wait is for something that happens.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError, mpsc as std_mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod actions;
mod live;

use proptest::prelude::*;
use serde_json::json;
use switchloft_store::repo::sessions::{self as sessions_repo, Session};
use switchloft_store::{STORE_FILE_NAME, Store};
use switchloft_sys::secrets::{KeyRef, KeychainErrorKind, MemoryStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::timeout;
use waha_mock::seed::{ENGLISH_CHAT, ME, ME_LID, SESSION, STOPPED_SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer, ScopedKey};
use waha_types::{SessionStatus, StatusData};
use waha_ws::WsSignal;

use super::*;
use crate::caps::{Action, Capability, Learned, ServerFacts, SettingsLearnedStore};

/// The mock's second key, which reaches one session only.
const SCOPED_KEY: &str = "scoped-key-77f1";

/// The key of [`mock_with_new_key`], which the other mocks refuse.
const NEW_KEY: &str = "new-key-3c9e";

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

// ---- The harness -----------------------------------------------------------

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, never in the repo, removed
/// on drop. Removal errors are ignored: on Windows the store's writer thread
/// can hold the files for a moment after the store is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-servers-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Where [`TestSecrets`] can make a call wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hold {
    /// In `put`, with nothing stored yet.
    BeforePut,
    /// In `put`, with the key stored.
    AfterPut,
    /// In `delete`, with the key still there.
    BeforeDelete,
}

/// A call to hold: where, whom to tell, and what lets it go on.
type Gate = (Hold, mpsc::UnboundedSender<()>, std_mpsc::Receiver<()>);

/// `MemoryStore` that knows its entries and can be made to fail or wait.
#[derive(Default)]
struct TestSecrets {
    inner: MemoryStore,
    entries: Mutex<BTreeSet<KeyRef>>,
    fail_put: AtomicBool,
    /// `put` stores the key, then reports an error anyway.
    fail_put_late: AtomicBool,
    fail_get: AtomicBool,
    /// `get` panics for the entry with this name.
    panic_get: Mutex<Option<String>>,
    fail_delete: AtomicBool,
    gate: Mutex<Option<Gate>>,
}

impl TestSecrets {
    fn refused(key_ref: &KeyRef) -> SecretError {
        SecretError::Keychain {
            key_ref: key_ref.clone(),
            kind: KeychainErrorKind::AccessDenied,
        }
    }

    /// Makes the next call that gets to `at` wait there. The first value
    /// hears when one does, the second lets it go on, also by being dropped.
    fn hold_next(&self, at: Hold) -> (mpsc::UnboundedReceiver<()>, std_mpsc::Sender<()>) {
        let (entered, reached) = mpsc::unbounded_channel();
        let (release, released) = std_mpsc::channel();
        *self.gate.lock().unwrap_or_else(PoisonError::into_inner) = Some((at, entered, released));
        (reached, release)
    }

    fn pass(&self, here: Hold) {
        let gate = self
            .gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_if(|(at, ..)| *at == here);
        if let Some((_, entered, released)) = gate {
            let _ = entered.send(());
            let _ = released.recv_timeout(WAIT);
        }
    }

    fn entries(&self) -> Vec<String> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(KeyRef::to_string)
            .collect()
    }

    /// The key stored under exactly this name.
    fn key(&self, name: &str) -> Option<String> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let key_ref = entries.iter().find(|entry| entry.as_str() == name)?;
        let secret = self.inner.get(key_ref).expect("reads")?;
        Some(secret.expose().to_owned())
    }

    /// Another keychain with the same entries.
    fn copy(&self) -> Self {
        let copy = Self::default();
        for entry in &*self.entries.lock().unwrap_or_else(PoisonError::into_inner) {
            let secret = self.inner.get(entry).expect("reads").expect("an entry");
            copy.put(entry, &secret).expect("stores");
        }
        copy
    }
}

impl SecretStore for TestSecrets {
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        self.pass(Hold::BeforePut);
        if self.fail_put.load(Ordering::SeqCst) {
            return Err(Self::refused(key_ref));
        }
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key_ref.clone());
        self.inner.put(key_ref, secret)?;
        self.pass(Hold::AfterPut);
        if self.fail_put_late.load(Ordering::SeqCst) {
            return Err(Self::refused(key_ref));
        }
        Ok(())
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        if self.fail_get.load(Ordering::SeqCst) {
            return Err(SecretError::Locked);
        }
        let panics = self
            .panic_get
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_deref()
            == Some(key_ref.as_str());
        if panics {
            panic!("a bug in the keychain library");
        }
        self.inner.get(key_ref)
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        self.pass(Hold::BeforeDelete);
        if self.fail_delete.load(Ordering::SeqCst) {
            return Err(Self::refused(key_ref));
        }
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key_ref);
        self.inner.delete(key_ref)
    }
}

/// One app run: its folder, store, keychain and servers.
struct App {
    servers: Servers,
    outputs: mpsc::Receiver<ServerOutput>,
    /// What the UI hears. It has room for everything a test causes, so a test
    /// that doesn't care needn't read it.
    events: mpsc::Receiver<UiEvent>,
    store: Store,
    secrets: Arc<TestSecrets>,
    caps: Arc<Caps>,
    normalizer: Normalizer,
    dir: TempDir,
}

/// How many events a test can cause without reading them.
const EVENTS: usize = 4096;

impl App {
    async fn start() -> Self {
        Self::start_with(Backoff::default()).await
    }

    async fn start_with(backoff: Backoff) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens the store");
        Self::over(dir, store, Arc::new(TestSecrets::default()), backoff)
    }

    fn over(dir: TempDir, store: Store, secrets: Arc<TestSecrets>, backoff: Backoff) -> Self {
        Self::on_clock(dir, store, secrets, backoff, Arc::new(SystemClock))
    }

    fn on_clock(
        dir: TempDir,
        store: Store,
        secrets: Arc<TestSecrets>,
        backoff: Backoff,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let caps = Arc::new(Caps::new());
        let (sender, events) = mpsc::channel(EVENTS);
        let changes = Changes::new(store.clone(), sender);
        let normalizer = Normalizer::with_changes(changes.clone());
        let (servers, outputs) = Servers::build(
            changes,
            Arc::clone(&secrets) as Arc<dyn SecretStore>,
            Arc::clone(&caps),
            normalizer.clone(),
            clock,
            backoff,
            None,
        );
        Self {
            servers,
            outputs,
            events,
            store,
            secrets,
            caps,
            normalizer,
            dir,
        }
    }

    /// Quits and starts again on the same database and keychain.
    fn restart(self) -> Self {
        let Self {
            store,
            secrets,
            dir,
            ..
        } = self;
        Self::over(dir, store, secrets, Backoff::default())
    }

    /// What the next start finds if the app quits right now: copies of the
    /// database and the keychain as they are.
    async fn after_a_crash(&self) -> Self {
        let dir = TempDir::new();
        let copy = dir.0.join(STORE_FILE_NAME);
        self.sql()
            .execute("VACUUM INTO ?1", [copy.to_str().expect("UTF-8")])
            .expect("copies the database");
        let store = Store::open(&dir.0).await.expect("opens the copy");
        let secrets = Arc::new(self.secrets.copy());
        Self::over(dir, store, secrets, Backoff::default())
    }

    async fn rows(&self) -> Vec<Server> {
        self.store.read(servers::list).await.expect("lists")
    }

    async fn row(&self, id: ServerId) -> Server {
        self.store
            .read(move |conn| servers::get(conn, id))
            .await
            .expect("reads")
            .expect("the server is stored")
    }

    /// The key the server's row names.
    async fn key(&self, id: ServerId) -> Option<String> {
        self.secrets.key(&self.row(id).await.key_ref?)
    }

    /// There is one key, the one the server's row names.
    async fn assert_one_key(&self, id: ServerId, what: &str) {
        let named = self.row(id).await.key_ref.expect("a key ref");
        assert_eq!(self.secrets.entries(), [named], "{what}");
    }

    async fn sessions(&self, id: ServerId) -> Vec<Session> {
        self.store
            .read(move |conn| sessions_repo::list_by_server(conn, id))
            .await
            .expect("lists")
    }

    /// Adds a server and records its steps.
    async fn add(&self, server: AddServer) -> (Result<Server, AddServerError>, Steps) {
        let steps = Arc::new(Mutex::new(Steps::new()));
        let sink = Arc::clone(&steps);
        let result = within(
            "the add finishes",
            self.servers.add(server, move |step, state| {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push((step, state));
            }),
        )
        .await;
        let steps = steps.lock().unwrap_or_else(PoisonError::into_inner).clone();
        (result, steps)
    }

    async fn added(&self, server: AddServer) -> Server {
        self.add(server).await.0.expect("adds")
    }

    /// Adds the mock with its first key and waits for the socket.
    async fn connected(&mut self, mock: &MockHandle) -> Server {
        let server = self.added(add_server(mock.base_url())).await;
        self.expect_connected(server.id).await;
        server
    }

    /// The next signal of `server`, skipping events and other servers.
    async fn signal(&mut self, server: ServerId) -> WsSignal {
        within("a signal arrives", async {
            loop {
                let item = self.outputs.recv().await.expect("the channel is open");
                if let WsOutput::Signal(signal) = item.output
                    && item.server == server
                {
                    return signal;
                }
            }
        })
        .await
    }

    async fn expect_connected(&mut self, server: ServerId) {
        assert_eq!(self.signal(server).await, WsSignal::Connected { server });
    }

    /// Sends an event from `closed`, and checks that only the events of
    /// `open`, the mock behind `server`, arrive. They make several trips, so
    /// the other one would have had every chance to show up.
    async fn expect_silence(&mut self, closed: &MockHandle, open: &MockHandle, server: ServerId) {
        closed
            .emit(SESSION, "session.status", status_payload())
            .expect("emit");
        for _ in 0..5 {
            let id = open
                .emit(SESSION, "session.status", status_payload())
                .expect("emit");
            let item = within("an event arrives", self.outputs.recv())
                .await
                .expect("the channel is open");
            assert!(
                matches!(&item.output, WsOutput::Event(envelope)
                    if item.server == server && envelope.id == id),
                "{item:?}"
            );
        }
    }

    /// The next event for the UI.
    async fn event(&mut self) -> UiEvent {
        within("an event for the UI", self.events.recv())
            .await
            .expect("the channel is open")
    }

    /// Returns once everything the socket of `server` brought so far is
    /// stored, the resync after its last connect too: an event waits for that
    /// one (spec M1-15, R2). Skips the events for the UI until then.
    async fn settle(&mut self, mock: &MockHandle, server: ServerId) {
        self.settle_with(mock, server, SESSION).await;
    }

    /// [`App::settle`] with an event of another session, for a scoped key.
    async fn settle_with(&mut self, mock: &MockHandle, server: ServerId, session: &str) {
        static ROUND: AtomicUsize = AtomicUsize::new(1);
        let round = ROUND.fetch_add(1, Ordering::Relaxed);
        let data = json!({ "messageCapping": {
            "cappingStatus": "NONE", "totalQuota": -1, "usedQuota": round } });
        mock.emit(
            session,
            "session.status",
            json!({ "status": "WORKING", "data": data }),
        )
        .expect("emit");
        let expected = StatusData::from_parts(&SessionStatus::Working, Some(data));
        loop {
            if let UiEvent::SessionStatus { session, data, .. } = self.event().await
                && (session.server, data) == (server, expected.clone())
            {
                return;
            }
        }
    }

    /// A second connection to the database.
    fn sql(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(self.dir.0.join(STORE_FILE_NAME)).expect("opens");
        conn.busy_timeout(WAIT).expect("sets the timeout");
        conn
    }

    /// Nothing was stored: no server, no session and no key.
    async fn assert_nothing_stored(&self, what: &str) {
        assert_eq!(self.rows().await, [], "{what}: no server");
        let sessions: i64 = self
            .sql()
            .query_row("SELECT count(*) FROM sessions", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(sessions, 0, "{what}: no session");
        assert_eq!(self.secrets.entries(), [""; 0], "{what}: no key");
    }
}

type Steps = Vec<(ProbeStep, StepState)>;

/// The steps of a call that failed at `last`: each earlier one ran and
/// finished.
fn steps_failing_at(last: ProbeStep) -> Steps {
    let mut steps = Steps::new();
    for step in ALL_STEPS {
        steps.push((step, StepState::Running));
        if step == last {
            steps.push((step, StepState::Failed));
            break;
        }
        steps.push((step, StepState::Done));
    }
    steps
}

const ALL_STEPS: [ProbeStep; 6] = [
    ProbeStep::Normalize,
    ProbeStep::Ping,
    ProbeStep::Version,
    ProbeStep::Sessions,
    ProbeStep::SaveKey,
    ProbeStep::Connect,
];

fn all_steps_done() -> Steps {
    ALL_STEPS
        .into_iter()
        .flat_map(|step| [(step, StepState::Running), (step, StepState::Done)])
        .collect()
}

fn secret(key: &str) -> Secret {
    Secret::new(key.to_owned())
}

fn add_server(base_url: &str) -> AddServer {
    AddServer {
        request_id: "req-1".to_owned(),
        name: None,
        base_url: base_url.to_owned(),
        api_key: secret(DEFAULT_API_KEY),
        session_name: None,
    }
}

fn add_scoped(base_url: &str, session: Option<&str>) -> AddServer {
    AddServer {
        api_key: secret(SCOPED_KEY),
        session_name: session.map(str::to_owned),
        ..add_server(base_url)
    }
}

async fn mock() -> MockHandle {
    MockServer::start(MockConfig::default())
        .await
        .expect("the mock starts")
}

/// A mock that knows [`NEW_KEY`] only.
async fn mock_with_new_key() -> MockHandle {
    MockServer::start(MockConfig {
        api_key: NEW_KEY.to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts")
}

/// A mock whose [`SCOPED_KEY`] reaches [`STOPPED_SESSION`] only.
async fn scoped_mock() -> MockHandle {
    MockServer::start(MockConfig {
        scoped_key: Some(ScopedKey {
            key: SCOPED_KEY.to_owned(),
            session: STOPPED_SESSION.to_owned(),
        }),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts")
}

/// Runs `call` until `reached` hears that it waits for the keychain, then
/// drops it, like a caller that stops waiting (a timeout, a closed window).
async fn drop_once_held<T>(
    call: impl Future<Output = T>,
    reached: &mut mpsc::UnboundedReceiver<()>,
) {
    let mut call = Box::pin(call);
    within("the keychain is asked", async {
        tokio::select! {
            _ = &mut call => panic!("the call waits for the keychain"),
            held = reached.recv() => held.expect("the keychain call starts"),
        }
    })
    .await;
}

/// How many requests the mock got for exactly `path`.
fn requests(mock: &MockHandle, path: &str) -> usize {
    mock.requests()
        .iter()
        .filter(|record| record.path == path)
        .count()
}

/// The requests only a probe sends: what `connect_all` must never send. A
/// resync asks for the sessions too (spec M1-15).
fn probe_requests(mock: &MockHandle) -> usize {
    requests(mock, "/ping") + requests(mock, "/api/server/version")
}

/// The `session=` of every socket the mock was asked for.
fn socket_sessions(mock: &MockHandle) -> Vec<String> {
    mock.requests()
        .into_iter()
        .filter(|record| record.path == "/ws")
        .flat_map(|record| record.query)
        .filter(|(name, _)| name == "session")
        .map(|(_, value)| value)
        .collect()
}

fn status_payload() -> serde_json::Value {
    json!({ "name": SESSION, "status": "WORKING", "statuses": [], "data": null })
}

fn now_s() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_secs()).expect("in range")
}

/// A base URL nothing listens on.
async fn closed_port() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("binds");
    let addr = listener.local_addr().expect("an address");
    drop(listener);
    format!("http://{addr}")
}

/// A web server that isn't WAHA: every request gets a 200 with `body`.
async fn other_web_server(body: &'static str) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("binds");
    let addr = listener.local_addr().expect("an address");
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut chunk = [0; 1024];
            while !request.windows(4).any(|end| end == b"\r\n\r\n") {
                match stream.read(&mut chunk).await {
                    Ok(read) if read > 0 => request.extend_from_slice(&chunk[..read]),
                    _ => break,
                }
            }
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    format!("http://{addr}")
}

// ---- Keychain errors for the UI (spec M1-16) -------------------------------

/// The UI is told what to do about it, and never the name of the entry.
#[test]
fn a_keychain_error_for_the_ui_says_why_without_the_entry() {
    let key_ref = KeyRef::for_server(&ServerId::new());
    let keychain = |kind| SecretError::Keychain {
        key_ref: key_ref.clone(),
        kind,
    };
    for (error, expected) in [
        (SecretError::Locked, KeyProblem::Locked),
        (SecretError::WrongPassphrase, KeyProblem::Locked),
        (
            keychain(KeychainErrorKind::AccessDenied),
            KeyProblem::AccessDenied,
        ),
        (SecretError::Unavailable, KeyProblem::NoKeychain),
        (keychain(KeychainErrorKind::NoStore), KeyProblem::NoKeychain),
        (keychain(KeychainErrorKind::Platform), KeyProblem::Failed),
        (SecretError::Corrupt, KeyProblem::Failed),
        (SecretError::TooLarge, KeyProblem::Failed),
    ] {
        let problem = ServersError::from(error.clone()).key_problem();
        assert_eq!(problem, Some(expected), "{error:?}");
        let text = expected.to_string();
        assert!(!text.contains("waha-api-key"), "{text}");
    }
    assert_eq!(ServersError::TaskFailed.key_problem(), None);
}

// ---- Adding ----------------------------------------------------------------

/// AC1 (R1, R9): the six steps in order, then one row, one key, the sessions
/// and an open socket.
#[tokio::test]
async fn add_reports_six_steps_in_order_then_stores_and_connects() {
    let mock = mock().await;
    let mut app = App::start().await;
    let before = now_s();
    let (result, steps) = app
        .add(add_server(&format!(" {}/ ", mock.base_url())))
        .await;
    let server = result.expect("adds");
    assert_eq!(steps, all_steps_done());

    assert_eq!(server.name, "127.0.0.1", "the URL's host by default");
    assert_eq!(server.base_url, mock.base_url());
    assert_eq!((server.engine, server.tier), (Engine::Gows, Tier::Core));
    assert_eq!(
        server.version.as_ref().map(|v| v.as_str()),
        Some("2026.10.1")
    );
    assert_eq!(server.worker_id.as_deref(), Some("waha-mock"));
    assert_eq!(server.key_scope.as_deref(), Some("admin"));
    assert_eq!(server.tls_mode.as_deref(), Some("system"));
    assert!(!server.insecure_http, "a loopback host");

    let key_ref = format!("waha-api-key/{}", server.id);
    assert_eq!(server.key_ref.as_deref(), Some(key_ref.as_str()));
    assert_eq!(app.secrets.entries(), [key_ref]);
    assert_eq!(app.key(server.id).await.as_deref(), Some(DEFAULT_API_KEY));

    let stored = app.sessions(server.id).await;
    let names: Vec<&str> = stored.iter().map(|s| s.key.name.as_str()).collect();
    assert_eq!(names, [SESSION, STOPPED_SESSION]);
    assert_eq!(stored[0].status, SessionStatus::Working);
    assert_eq!(
        stored[0].me_id.as_ref().map(ToString::to_string).as_deref(),
        Some(ME)
    );
    assert_eq!(
        stored[0]
            .me_lid
            .as_ref()
            .map(ToString::to_string)
            .as_deref(),
        Some(ME_LID)
    );
    assert!(stored[0].me_pushname.is_some());
    assert_eq!(stored[1].status, SessionStatus::Stopped);
    assert_eq!(stored[1].me_id, None);

    app.expect_connected(server.id).await;
    assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));
    assert_eq!(socket_sessions(&mock), ["*"]);
    assert_eq!(requests(&mock, "/ping"), 1);
    assert_eq!(requests(&mock, "/api/server/version"), 1);
    app.settle(&mock, server.id).await;
    let listed: Vec<_> = mock
        .requests()
        .into_iter()
        .filter(|record| record.path == "/api/sessions")
        .map(|record| record.query)
        .collect();
    let all = || [("all".to_owned(), "true".to_owned())];
    assert_eq!(listed, [all(), all()], "the probe, then the resync (#35)");

    // Every connect updates last_seen_at; the rest of the row stays.
    let row = app.row(server.id).await;
    let seen = row.last_seen_at.expect("seen");
    assert!((before..=now_s()).contains(&seen), "{seen}");
    assert_eq!(
        Server {
            last_seen_at: None,
            ..row
        },
        server
    );
}

/// R1.2: `/ping` goes out before the key does, and without it.
#[tokio::test]
async fn ping_is_sent_without_the_key() {
    let mock = mock().await;
    let app = App::start().await;
    app.added(add_server(mock.base_url())).await;
    let sent: Vec<(String, bool)> = mock
        .requests()
        .into_iter()
        .take(3)
        .map(|record| (record.path, record.key_present))
        .collect();
    assert_eq!(
        sent,
        [
            ("/ping".to_owned(), false),
            ("/api/server/version".to_owned(), true),
            ("/api/sessions".to_owned(), true)
        ]
    );
}

/// The sessions keep their config and metadata, as JSON text.
#[tokio::test]
async fn the_stored_sessions_keep_their_config_and_metadata() {
    let mock = mock().await;
    let app = App::start().await;
    let server = app.added(add_server(mock.base_url())).await;
    let stored = app.sessions(server.id).await;
    let config: serde_json::Value =
        serde_json::from_str(stored[0].config_json.as_deref().expect("a config")).expect("JSON");
    let metadata: serde_json::Value =
        serde_json::from_str(stored[0].metadata_json.as_deref().expect("metadata")).expect("JSON");
    assert!(metadata.is_object());
    assert_eq!(config["metadata"], metadata);
    assert_eq!(
        stored[0].last_activity_at, None,
        "WAHA doesn't document the unit of timestamps.activity"
    );
}

/// R1: a given name is kept, trimmed, and a blank one counts as none.
#[tokio::test]
async fn a_given_name_is_trimmed_and_a_blank_one_is_the_host() {
    let mock = mock().await;
    let app = App::start().await;
    let named = AddServer {
        name: Some("  Office ".to_owned()),
        ..add_server(mock.base_url())
    };
    assert_eq!(app.added(named).await.name, "Office");
    let other = App::start().await;
    let blank = AddServer {
        name: Some("  ".to_owned()),
        ..add_server(mock.base_url())
    };
    assert_eq!(other.added(blank).await.name, "127.0.0.1");
}

/// [`DEFAULT_API_KEY`] as it comes out of a clipboard.
const PASTED_KEYS: [&str; 3] = [" dev-key ", "dev-key\n", "\tdev-key\r\n"];

/// A header loses the spaces around its value, so a key with some passes the
/// whole probe. The socket sends the key in its URL, where they would stay
/// and get a 401 on every attempt.
#[tokio::test]
async fn a_key_pasted_with_space_around_it_connects_and_is_stored_without_it() {
    for pasted in PASTED_KEYS {
        let mock = mock().await;
        let mut app = App::start().await;
        let (result, _) = app
            .add(AddServer {
                api_key: secret(pasted),
                ..add_server(mock.base_url())
            })
            .await;
        let server = result.unwrap_or_else(|error| panic!("{pasted:?}: {error:?}"));
        app.expect_connected(server.id).await;
        assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));
        assert_eq!(
            app.key(server.id).await.as_deref(),
            Some(DEFAULT_API_KEY),
            "{pasted:?}"
        );
    }
}

/// The key is in the keychain and nowhere else on disk.
#[tokio::test]
async fn the_key_is_never_written_to_the_database() {
    let mock = MockServer::start(MockConfig {
        api_key: "s3cr3t-k3y-0042".to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts");
    let mut app = App::start().await;
    let server = app
        .added(AddServer {
            api_key: secret("s3cr3t-k3y-0042"),
            ..add_server(mock.base_url())
        })
        .await;
    app.expect_connected(server.id).await;
    let mut files = 0;
    for name in [STORE_FILE_NAME.to_owned(), format!("{STORE_FILE_NAME}-wal")] {
        let path = app.dir.0.join(name);
        if file_holds(&path, server.base_url.as_bytes()) {
            files += 1;
        }
        assert!(!file_holds(&path, b"s3cr3t-k3y-0042"), "{path:?}");
    }
    assert!(files > 0, "the row is on disk, so the search works");
}

fn file_holds(path: &Path, needle: &[u8]) -> bool {
    let bytes = std::fs::read(path).expect("reads the file");
    bytes.windows(needle.len()).any(|part| part == needle)
}

// ---- Scoped keys -------------------------------------------------------------

/// AC2 (R3, R4): a scoped key that gets 403 for the version and the list is
/// checked against its session, stored with that scope, and its socket asks
/// for that session only.
#[tokio::test]
async fn a_scoped_key_is_added_with_its_session_although_the_version_is_forbidden() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let (result, steps) = app
        .add(add_scoped(
            mock.base_url(),
            Some(&format!(" {STOPPED_SESSION} ")),
        ))
        .await;
    let server = result.expect("adds");
    assert_eq!(steps, all_steps_done());
    assert_eq!(server.key_scope.as_deref(), Some("session:sales"));
    assert_eq!(
        (server.engine, server.version.clone(), server.tier),
        (Engine::Unknown, None, Tier::Unknown),
        "the first envelope fills these in (#35)"
    );
    assert_eq!(app.key(server.id).await.as_deref(), Some(SCOPED_KEY));
    let stored = app.sessions(server.id).await;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].key.name, STOPPED_SESSION);
    app.expect_connected(server.id).await;
    assert_eq!(socket_sessions(&mock), [STOPPED_SESSION]);
}

/// R3: only a 403 on the list makes a key scoped. Where the version still
/// works, it is kept.
#[tokio::test]
async fn a_scoped_key_that_may_read_the_version_keeps_it() {
    let mock = mock().await;
    mock.fault("/api/sessions", Fault::status(403))
        .expect("fault");
    let app = App::start().await;
    let server = app
        .added(AddServer {
            session_name: Some(SESSION.to_owned()),
            ..add_server(mock.base_url())
        })
        .await;
    assert_eq!(server.key_scope.as_deref(), Some("session:default"));
    assert_eq!(server.engine, Engine::Gows);
    assert_eq!(app.sessions(server.id).await.len(), 1);
}

/// R3: "otherwise it saves `Admin`", a session name given or not.
#[tokio::test]
async fn an_admin_key_stays_admin_although_a_session_name_is_given() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app
        .added(AddServer {
            session_name: Some(SESSION.to_owned()),
            ..add_server(mock.base_url())
        })
        .await;
    assert_eq!(server.key_scope.as_deref(), Some("admin"));
    assert_eq!(app.sessions(server.id).await.len(), 2);
    app.expect_connected(server.id).await;
    assert_eq!(socket_sessions(&mock), ["*"]);
    assert_eq!(requests(&mock, "/api/sessions/default"), 0);
}

// ---- Failures ----------------------------------------------------------------

/// Adds `server`, checks that it fails at `step` with nothing stored, and
/// returns the error.
async fn add_fails_at(step: ProbeStep, server: AddServer) -> AddServerError {
    let app = App::start().await;
    let (result, steps) = app.add(server).await;
    let error = result.expect_err("fails");
    assert_eq!(steps, steps_failing_at(step), "{error:?}");
    app.assert_nothing_stored(&format!("{error:?}")).await;
    error
}

/// R1.1: a URL or key that can't be used fails before anything is sent.
#[tokio::test]
async fn a_bad_url_or_key_fails_at_normalize() {
    for (url, reason) in [
        ("", "the URL is empty"),
        ("http://a b", "not a valid URL"),
        ("ftp://h", "the scheme must be http or https"),
        (
            "https://user:s3cr3t@h",
            "the URL must not hold a user name or password",
        ),
        (
            "https://h/?x-api-key=s3cr3t",
            "the URL must not have a query or fragment",
        ),
    ] {
        let error = add_fails_at(ProbeStep::Normalize, add_server(url)).await;
        assert!(
            matches!(error, AddServerError::InvalidUrl(r) if r == reason),
            "{url}: {error:?}"
        );
        assert!(
            !format!("{error} {error:?}").contains("s3cr3t"),
            "{error:?}"
        );
    }
    for key in ["", " \n", "two\nlines"] {
        let server = AddServer {
            api_key: secret(key),
            ..add_server("http://localhost:3000")
        };
        let error = add_fails_at(ProbeStep::Normalize, server).await;
        assert!(matches!(error, AddServerError::InvalidKey), "{error:?}");
    }
}

/// AC2: a closed port.
#[tokio::test]
async fn a_closed_port_is_unreachable() {
    let error = add_fails_at(ProbeStep::Ping, add_server(&closed_port().await)).await;
    assert!(matches!(error, AddServerError::Unreachable(_)), "{error:?}");
}

/// R2: a TLS failure. The mock speaks plain HTTP, so the handshake fails.
#[tokio::test]
async fn a_failed_tls_handshake_is_a_tls_error() {
    let mock = mock().await;
    let url = mock.base_url().replacen("http://", "https://", 1);
    let error = add_fails_at(ProbeStep::Ping, add_server(&url)).await;
    assert!(matches!(error, AddServerError::Tls), "{error:?}");
}

/// AC2: `/ping` answering 404.
#[tokio::test]
async fn a_404_on_ping_is_not_waha() {
    let mock = mock().await;
    mock.fault("/ping", Fault::status(404)).expect("fault");
    let error = add_fails_at(ProbeStep::Ping, add_server(mock.base_url())).await;
    assert!(matches!(error, AddServerError::NotWaha), "{error:?}");
    assert_eq!(mock.requests().len(), 1, "the key was never sent");
}

/// R2: a page or other JSON instead of `{"message": "pong"}`.
#[tokio::test]
async fn an_answer_without_pong_is_not_waha() {
    for body in ["<html>Welcome</html>", "{\"message\":\"hello\"}", ""] {
        let url = other_web_server(body).await;
        let error = add_fails_at(ProbeStep::Ping, add_server(&url)).await;
        assert!(
            matches!(error, AddServerError::NotWaha),
            "{body:?}: {error:?}"
        );
    }
}

/// AC2: a wrong key gets 401.
#[tokio::test]
async fn a_401_is_a_wrong_key() {
    let mock = mock().await;
    let server = AddServer {
        api_key: secret("not-the-key"),
        ..add_server(mock.base_url())
    };
    let error = add_fails_at(ProbeStep::Version, server).await;
    assert!(matches!(error, AddServerError::WrongKey), "{error:?}");
}

/// AC2: 403 without a session name, at either step. A blank name is none.
#[tokio::test]
async fn a_403_without_a_session_name_asks_for_one() {
    let mock = scoped_mock().await;
    for session in [None, Some("  ")] {
        let server = add_scoped(mock.base_url(), session);
        let error = add_fails_at(ProbeStep::Version, server).await;
        assert!(
            matches!(error, AddServerError::NeedsSessionName),
            "{error:?}"
        );
    }
    mock.fault("/api/sessions", Fault::status(403))
        .expect("fault");
    let error = add_fails_at(ProbeStep::Sessions, add_server(mock.base_url())).await;
    assert!(
        matches!(error, AddServerError::NeedsSessionName),
        "{error:?}"
    );
}

/// AC2: 403 (the mock's answer for a foreign name) or 404 on the session.
#[tokio::test]
async fn an_unknown_session_name_is_scoped_session_not_found() {
    let mock = scoped_mock().await;
    let error = add_fails_at(
        ProbeStep::Sessions,
        add_scoped(mock.base_url(), Some("nobody")),
    )
    .await;
    assert!(
        matches!(error, AddServerError::ScopedSessionNotFound),
        "{error:?}"
    );
    mock.fault("/api/sessions/{name}", Fault::status(404))
        .expect("fault");
    let error = add_fails_at(
        ProbeStep::Sessions,
        add_scoped(mock.base_url(), Some(STOPPED_SESSION)),
    )
    .await;
    assert!(
        matches!(error, AddServerError::ScopedSessionNotFound),
        "{error:?}"
    );
}

/// R2 names no error for these. A server before 2024.9.1 answers 404 to
/// `/api/server/version`; the step and status are kept for the UI.
#[tokio::test]
async fn an_answer_the_spec_does_not_name_keeps_its_step_and_status() {
    for (path, step, status) in [
        ("/api/server/version", ProbeStep::Version, 404),
        ("/api/sessions", ProbeStep::Sessions, 500),
        ("/ping", ProbeStep::Ping, 502),
    ] {
        let mock = mock().await;
        mock.fault(path, Fault::status(status)).expect("fault");
        let error = add_fails_at(step, add_server(mock.base_url())).await;
        assert!(
            matches!(&error, AddServerError::Api { step: s, source }
                if *s == step && source.status() == Some(status)),
            "{path}: {error:?}"
        );
        assert_eq!(requests(&mock, path), 1, "{path}: asked once");
    }
}

/// AC2: the same URL, spelled differently, with the same scope. The first
/// server keeps its row, key and socket.
#[tokio::test]
async fn the_same_url_and_key_scope_is_already_added() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let first = app.connected(&mock).await;
    let (result, steps) = app
        .add(add_server(&format!("{}/", mock.base_url().to_uppercase())))
        .await;
    let error = result.expect_err("a duplicate");
    assert!(matches!(error, AddServerError::AlreadyAdded), "{error:?}");
    assert_eq!(steps, steps_failing_at(ProbeStep::SaveKey));
    assert_eq!(app.rows().await.len(), 1);
    assert_eq!(app.secrets.entries(), [first.key_ref.expect("a key ref")]);
    assert_eq!(app.servers.state(first.id), Some(ServerState::Connected));

    // Another scope on the same URL is another server.
    let scoped = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    assert_eq!(app.rows().await.len(), 2);
    let (result, _) = app
        .add(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    assert!(
        matches!(result, Err(AddServerError::AlreadyAdded)),
        "{result:?}"
    );
    assert_ne!(scoped.id, first.id);
}

/// Two clicks on "Add": the check and the insert can't interleave.
#[tokio::test]
async fn two_adds_of_one_server_at_once_store_it_once() {
    let mock = mock().await;
    let app = App::start().await;
    let (one, two) = tokio::join!(
        app.add(add_server(mock.base_url())),
        app.add(add_server(mock.base_url()))
    );
    let results = [one.0, two.0];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert!(
        results
            .iter()
            .any(|r| matches!(r, Err(AddServerError::AlreadyAdded))),
        "{results:?}"
    );
    assert_eq!(app.rows().await.len(), 1);
    assert_eq!(app.secrets.entries().len(), 1);
}

// ---- Undoing a failed add ------------------------------------------------------

/// AC3 (R5): the key is stored, then the database refuses a session. The
/// key, the server row and the first session go away again.
#[tokio::test]
async fn a_store_failure_after_the_key_was_saved_leaves_no_rows_and_no_key() {
    let mock = mock().await;
    let app = App::start().await;
    app.sql()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON sessions WHEN new.name = 'sales'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .expect("adds the trigger");
    let (result, steps) = app.add(add_server(mock.base_url())).await;
    let error = result.expect_err("the store fails");
    assert!(
        matches!(error, AddServerError::Local(ServersError::Store(_))),
        "{error:?}"
    );
    assert_eq!(steps, steps_failing_at(ProbeStep::SaveKey));
    app.assert_nothing_stored("after the failure").await;
    assert_eq!(requests(&mock, "/ws"), 0, "no socket was started");

    // The same add works once the store does.
    app.sql()
        .execute_batch("DROP TRIGGER refuse")
        .expect("drops the trigger");
    app.added(add_server(mock.base_url())).await;
}

/// R5: the keychain refuses the key, so nothing else is stored.
#[tokio::test]
async fn a_keychain_failure_leaves_no_rows_and_no_key() {
    let mock = mock().await;
    let app = App::start().await;
    app.secrets.fail_put.store(true, Ordering::SeqCst);
    let (result, steps) = app.add(add_server(mock.base_url())).await;
    let error = result.expect_err("the keychain fails");
    assert!(
        matches!(error, AddServerError::Local(ServersError::Secrets(_))),
        "{error:?}"
    );
    assert_eq!(steps, steps_failing_at(ProbeStep::SaveKey));
    app.assert_nothing_stored("after the failure").await;
}

/// R5: `Connect` is after `SaveKey`, so its failure undoes the key and the
/// rows that were already committed. A zero delay is a setting the socket
/// client refuses.
#[tokio::test]
async fn a_connect_failure_removes_the_committed_rows_and_the_key() {
    let mock = mock().await;
    let app = App::start_with(Backoff {
        initial: Duration::ZERO,
        ..Backoff::default()
    })
    .await;
    let (result, steps) = app.add(add_server(mock.base_url())).await;
    let error = result.expect_err("the socket doesn't start");
    assert!(
        matches!(error, AddServerError::Local(ServersError::Socket(_))),
        "{error:?}"
    );
    assert_eq!(steps, steps_failing_at(ProbeStep::Connect));
    app.assert_nothing_stored("after the failure").await;
}

/// A `progress` callback that panics when it hears `at`.
fn panics_at(at: (ProbeStep, StepState)) -> impl FnMut(ProbeStep, StepState) + Send + 'static {
    move |step, state| {
        if (step, state) == at {
            panic!("a bug in the caller's callback");
        }
    }
}

/// R5: an add that returns an error leaves nothing behind, also when the
/// error is a panic in the caller's `progress`, whenever that happens.
#[tokio::test]
async fn a_panic_in_the_progress_callback_leaves_nothing_behind() {
    let mock = mock().await;
    let app = App::start().await;
    for step in ALL_STEPS.into_iter().rev() {
        for state in [StepState::Done, StepState::Running] {
            let what = format!("a panic at {step} {state:?}");
            let add = app
                .servers
                .add(add_server(mock.base_url()), panics_at((step, state)));
            let error = within(&what, add).await.expect_err("the callback panicked");
            app.assert_nothing_stored(&what).await;
            assert!(app.servers.inner.links.lock().await.is_empty(), "{what}");
            assert!(app.servers.inner.states.map().is_empty(), "{what}");
            assert!(
                matches!(error, AddServerError::Local(ServersError::TaskFailed)),
                "{what}: {error:?}"
            );
        }
    }
    // Nothing is in the way of the next try.
    app.added(add_server(mock.base_url())).await;
}

/// What went wrong with the step says more than what went wrong with the
/// report about it. What the step had stored goes away all the same (R5).
#[tokio::test]
async fn a_panic_while_a_failure_is_reported_keeps_the_failure() {
    let mock = mock().await;
    let app = App::start().await;
    app.sql()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE INSERT ON sessions WHEN new.name = 'sales'
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .expect("adds the trigger");
    let progress = panics_at((ProbeStep::SaveKey, StepState::Failed));
    let add = app.servers.add(add_server(mock.base_url()), progress);
    let error = within("the add fails", add).await.expect_err("fails");
    assert!(
        matches!(error, AddServerError::Local(ServersError::Store(_))),
        "{error:?}"
    );
    app.assert_nothing_stored("after a panic at SaveKey").await;

    let app = App::start_with(Backoff {
        initial: Duration::ZERO,
        ..Backoff::default()
    })
    .await;
    let progress = panics_at((ProbeStep::Connect, StepState::Failed));
    let add = app.servers.add(add_server(mock.base_url()), progress);
    let error = within("the add fails", add).await.expect_err("fails");
    assert!(
        matches!(error, AddServerError::Local(ServersError::Socket(_))),
        "{error:?}"
    );
    app.assert_nothing_stored("after a panic at Connect").await;

    let progress = panics_at((ProbeStep::Ping, StepState::Failed));
    let add = app.servers.add(add_server(&closed_port().await), progress);
    let error = within("the add fails", add).await.expect_err("fails");
    assert!(matches!(error, AddServerError::Unreachable(_)), "{error:?}");
}

/// A caller that stops waiting while the key is being saved must not leave a
/// key without a server: the add finishes.
#[tokio::test]
async fn an_add_dropped_while_saving_still_finishes() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (mut reached, release) = app.secrets.hold_next(Hold::BeforePut);
    let add = app.servers.add(add_server(mock.base_url()), |_, _| {});
    drop_once_held(add, &mut reached).await;
    release.send(()).expect("the put still waits");

    let output = within("the socket opens", app.outputs.recv())
        .await
        .expect("the channel is open");
    let rows = app.rows().await;
    assert_eq!(rows.len(), 1);
    assert_eq!(output.server, rows[0].id);
    assert_eq!(app.secrets.entries().len(), 1);
}

// ---- Editing -----------------------------------------------------------------

/// AC4 (R6): a new name is stored without asking the server anything.
#[tokio::test]
async fn a_rename_sends_no_request_and_keeps_the_rest() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let before = app.row(server.id).await;
    let sent = mock.requests().len();
    let renamed = app
        .servers
        .update(
            server.id,
            ServerPatch {
                name: Some(" Office ".to_owned()),
                // The same URL, spelled differently, is not a new one.
                base_url: Some(format!("{}/", mock.base_url())),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("renames");
    assert_eq!(
        renamed,
        Server {
            name: "Office".to_owned(),
            ..before
        }
    );
    assert_eq!(app.row(server.id).await, renamed);
    assert_eq!(mock.requests().len(), sent, "no probe and no reconnect");
    assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));

    let reset = app
        .servers
        .update(
            server.id,
            ServerPatch {
                name: Some(String::new()),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("resets the name");
    assert_eq!(reset.name, "127.0.0.1");
}

/// AC4 (R6): a key that passes the probe replaces the stored one, and the
/// socket opens again with it.
#[tokio::test]
async fn a_new_key_is_probed_then_replaces_the_stored_one_and_reconnects() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let server = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    app.expect_connected(server.id).await;
    let pings = requests(&mock, "/ping");

    let updated = app
        .servers
        .update(
            server.id,
            ServerPatch {
                api_key: Some(secret(DEFAULT_API_KEY)),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("takes the key");
    assert_eq!(requests(&mock, "/ping"), pings + 1, "probed again");
    assert_eq!(updated.id, server.id);
    assert_eq!(updated.name, server.name);
    assert_eq!(updated.key_scope.as_deref(), Some("admin"), "a wider key");
    assert_eq!(updated.engine, Engine::Gows, "known now");
    assert_eq!(app.key(server.id).await.as_deref(), Some(DEFAULT_API_KEY));
    assert_eq!(app.row(server.id).await.key_ref, updated.key_ref);
    app.assert_one_key(server.id, "the old key is gone").await;
    app.expect_connected(server.id).await;
    assert_eq!(socket_sessions(&mock), [STOPPED_SESSION, "*"]);
}

/// R6: a new key is tidied up like a first one.
#[tokio::test]
async fn a_new_key_pasted_with_space_around_it_connects_and_is_stored_without_it() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    for pasted in PASTED_KEYS {
        app.servers
            .update(
                server.id,
                ServerPatch {
                    api_key: Some(secret(pasted)),
                    ..ServerPatch::default()
                },
            )
            .await
            .unwrap_or_else(|error| panic!("{pasted:?}: {error:?}"));
        app.expect_connected(server.id).await;
        assert_eq!(
            app.key(server.id).await.as_deref(),
            Some(DEFAULT_API_KEY),
            "{pasted:?}"
        );
        app.assert_one_key(server.id, "one change after another")
            .await;
    }
    let mut app = app.restart();
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
}

/// R6: "replaces the stored key only on success".
#[tokio::test]
async fn a_key_that_fails_the_probe_changes_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    let before = app.row(server.id).await;
    let error = app
        .servers
        .update(
            server.id,
            ServerPatch {
                name: Some("Renamed".to_owned()),
                api_key: Some(secret("not-the-key")),
                ..ServerPatch::default()
            },
        )
        .await
        .expect_err("a wrong key");
    assert!(
        matches!(error, UpdateServerError::Rejected(AddServerError::WrongKey)),
        "{error:?}"
    );
    assert_eq!(app.row(server.id).await, before, "not even the name");
    assert_eq!(app.key(server.id).await.as_deref(), Some(DEFAULT_API_KEY));
    assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));
    assert_eq!(requests(&mock, "/ws"), 1, "the socket stayed open");
}

/// R6: the URL and key passed the probe, but storing them failed. The row,
/// the old key and the socket stay, and the new key doesn't: also when the
/// keychain reports an error although it stored the key.
#[tokio::test]
async fn a_failure_while_storing_a_new_key_keeps_the_old_one() {
    let (mock, other) = (mock().await, mock_with_new_key().await);
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    let before = app.row(server.id).await;
    let patch = || ServerPatch {
        name: Some("Renamed".to_owned()),
        base_url: Some(other.base_url().to_owned()),
        api_key: Some(secret(NEW_KEY)),
    };

    for fault in [&app.secrets.fail_put, &app.secrets.fail_put_late] {
        fault.store(true, Ordering::SeqCst);
        let error = app
            .servers
            .update(server.id, patch())
            .await
            .expect_err("the keychain fails");
        assert!(
            matches!(
                error,
                UpdateServerError::Rejected(AddServerError::Local(ServersError::Secrets(_)))
            ),
            "{error:?}"
        );
        fault.store(false, Ordering::SeqCst);
        assert_eq!(app.row(server.id).await, before);
        assert_eq!(app.key(server.id).await.as_deref(), Some(DEFAULT_API_KEY));
        app.assert_one_key(server.id, "the keychain failed").await;
    }

    app.sql()
        .execute_batch(
            "CREATE TRIGGER refuse BEFORE UPDATE OF name ON servers
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        )
        .expect("adds the trigger");
    let error = app
        .servers
        .update(server.id, patch())
        .await
        .expect_err("the store fails");
    assert!(
        matches!(
            error,
            UpdateServerError::Rejected(AddServerError::Local(ServersError::Store(_)))
        ),
        "{error:?}"
    );
    assert_eq!(app.row(server.id).await, before);
    assert_eq!(app.key(server.id).await.as_deref(), Some(DEFAULT_API_KEY));
    app.assert_one_key(server.id, "the store failed").await;
    assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));
}

/// Every place in a change of URL and key where the keychain is asked. The
/// row is written between the last two.
const HOLDS: [Hold; 3] = [Hold::BeforePut, Hold::AfterPut, Hold::BeforeDelete];

/// Changes a server's URL and key from a mock that knows the old key only to
/// one that knows [`NEW_KEY`] only, and quits when the change gets to `at`.
/// Returns both mocks, and what the next start finds.
async fn quit_during_a_change(at: Hold) -> (MockHandle, MockHandle, App, ServerId) {
    let (old, new) = (mock().await, mock_with_new_key().await);
    let mut app = App::start().await;
    let server = app.connected(&old).await;
    let (mut reached, _release) = app.secrets.hold_next(at);
    let update = app.servers.update(server.id, to_new_key(&new));
    drop_once_held(update, &mut reached).await;
    let next = app.after_a_crash().await;
    (old, new, next, server.id)
}

fn to_new_key(mock: &MockHandle) -> ServerPatch {
    ServerPatch {
        base_url: Some(mock.base_url().to_owned()),
        api_key: Some(secret(NEW_KEY)),
        ..ServerPatch::default()
    }
}

/// The app quits while it stores a new URL and key, for example while the OS
/// asks for access to the keychain. The next start uses the old pair or the
/// new one: the old server's key never goes to the new address.
#[tokio::test]
async fn a_crash_during_a_change_never_pairs_a_url_with_another_ones_key() {
    for at in HOLDS {
        let (old, new, mut next, id) = quit_during_a_change(at).await;
        next.servers.connect_all().await.expect("starts");
        let signal = next.signal(id).await;
        let pair = (next.row(id).await.base_url, next.key(id).await);
        assert_eq!(
            signal,
            WsSignal::Connected { server: id },
            "{at:?}: {pair:?}"
        );
        let expected = match at {
            Hold::BeforePut | Hold::AfterPut => (old.base_url(), DEFAULT_API_KEY),
            Hold::BeforeDelete => (new.base_url(), NEW_KEY),
        };
        assert_eq!(
            (pair.0.as_str(), pair.1.as_deref()),
            (expected.0, Some(expected.1)),
            "{at:?}"
        );
    }
}

/// A crash can leave a second key behind. The next change of the key cleans
/// it up, and so does a remove.
#[tokio::test]
async fn a_key_left_by_a_crash_goes_with_the_next_change_or_a_remove() {
    for at in HOLDS {
        let (_old, new, next, id) = quit_during_a_change(at).await;
        let keys = match at {
            Hold::BeforePut => 1,
            Hold::AfterPut | Hold::BeforeDelete => 2,
        };
        assert_eq!(next.secrets.entries().len(), keys, "{at:?}: left behind");
        let removed = next.after_a_crash().await;
        next.servers
            .update(id, to_new_key(&new))
            .await
            .unwrap_or_else(|error| panic!("{at:?}: {error:?}"));
        assert_eq!(next.row(id).await.base_url, new.base_url(), "{at:?}");
        assert_eq!(next.key(id).await.as_deref(), Some(NEW_KEY), "{at:?}");
        next.assert_one_key(id, &format!("{at:?}")).await;

        removed.servers.remove(id).await.expect("removes");
        removed
            .assert_nothing_stored(&format!("{at:?}, then a remove"))
            .await;
    }
}

/// The new URL and key are in use once the row names them. An old key that
/// the keychain won't delete is no reason to report a failure: it stays
/// until the next change or a remove.
#[tokio::test]
async fn an_old_key_that_cannot_be_deleted_does_not_fail_the_change() {
    let (old, new) = (mock().await, mock_with_new_key().await);
    let mut app = App::start().await;
    let server = app.connected(&old).await;
    app.secrets.fail_delete.store(true, Ordering::SeqCst);
    app.servers
        .update(server.id, to_new_key(&new))
        .await
        .expect("changes");
    app.secrets.fail_delete.store(false, Ordering::SeqCst);
    app.expect_connected(server.id).await;
    assert_eq!(app.row(server.id).await.base_url, new.base_url());
    assert_eq!(app.key(server.id).await.as_deref(), Some(NEW_KEY));
    app.servers.remove(server.id).await.expect("removes");
    app.assert_nothing_stored("after the remove").await;
}

/// R6: a new URL is probed with the stored key, and the socket moves there.
#[tokio::test]
async fn a_new_url_is_probed_with_the_stored_key_and_reconnects_there() {
    let old = mock().await;
    let new = MockServer::start(MockConfig {
        engine: waha_mock::Engine::Noweb,
        version: "2026.9.2".to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts");
    let mut app = App::start().await;
    let server = app.connected(&old).await;
    let updated = app
        .servers
        .update(
            server.id,
            ServerPatch {
                base_url: Some(new.base_url().to_owned()),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("moves");
    assert_eq!(updated.base_url, new.base_url());
    assert_eq!(updated.engine, Engine::Noweb);
    assert_eq!(
        updated.version.as_ref().map(|v| v.as_str()),
        Some("2026.9.2")
    );
    assert_eq!(app.row(server.id).await.base_url, new.base_url());
    app.expect_connected(server.id).await;
    assert_eq!((requests(&old, "/ws"), requests(&new, "/ws")), (1, 1));
    app.expect_silence(&old, &new, server.id).await;
    assert_eq!(app.key(server.id).await.as_deref(), Some(DEFAULT_API_KEY));
}

/// R6 with R2: a server can't move onto another one.
#[tokio::test]
async fn a_new_url_that_another_server_has_is_already_added() {
    let (one, two) = (mock().await, mock().await);
    let mut app = App::start().await;
    let first = app.connected(&one).await;
    let second = app.connected(&two).await;
    let error = app
        .servers
        .update(
            second.id,
            ServerPatch {
                base_url: Some(one.base_url().to_owned()),
                ..ServerPatch::default()
            },
        )
        .await
        .expect_err("taken");
    assert!(
        matches!(
            error,
            UpdateServerError::Rejected(AddServerError::AlreadyAdded)
        ),
        "{error:?}"
    );
    assert_eq!(app.row(second.id).await.base_url, two.base_url());
    assert_eq!(app.row(first.id).await.base_url, one.base_url());
}

/// `ServerPatch` has no session name, so an admin server can't take a
/// scoped key; a scoped one is checked against its own session.
#[tokio::test]
async fn a_scoped_key_needs_the_session_the_server_already_has() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    let error = app
        .servers
        .update(
            server.id,
            ServerPatch {
                api_key: Some(secret(SCOPED_KEY)),
                ..ServerPatch::default()
            },
        )
        .await
        .expect_err("no session name");
    assert!(
        matches!(
            error,
            UpdateServerError::Rejected(AddServerError::NeedsSessionName)
        ),
        "{error:?}"
    );

    let scoped = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    let again = app
        .servers
        .update(
            scoped.id,
            ServerPatch {
                api_key: Some(secret(SCOPED_KEY)),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("its own session");
    assert_eq!(again.key_scope.as_deref(), Some("session:sales"));
}

#[tokio::test]
async fn updating_an_unknown_server_or_one_without_a_key_says_so() {
    let mock = mock().await;
    let mut app = App::start().await;
    let rename = || ServerPatch {
        name: Some("x".to_owned()),
        ..ServerPatch::default()
    };
    let move_to = |url: &str| ServerPatch {
        base_url: Some(url.to_owned()),
        ..ServerPatch::default()
    };
    for patch in [rename(), move_to("http://localhost:3000")] {
        let error = app
            .servers
            .update(ServerId::new(), patch)
            .await
            .expect_err("no such server");
        assert!(
            matches!(error, UpdateServerError::UnknownServer),
            "{error:?}"
        );
    }
    let server = app.connected(&mock).await;
    app.secrets
        .delete(&KeyRef::for_server(&server.id))
        .expect("deletes");
    let other = self::mock().await;
    let error = app
        .servers
        .update(server.id, move_to(other.base_url()))
        .await
        .expect_err("no key to try");
    assert!(matches!(error, UpdateServerError::KeyMissing), "{error:?}");
    assert_eq!(other.requests().len(), 0);
}

/// Without an answer to the version request, a known engine and version
/// stay, unless the URL changed: that may be another server.
#[test]
fn a_change_without_a_version_keeps_the_known_one_only_for_the_same_url() {
    let known = WahaEnvironment {
        version: Some("2026.10.1".to_owned()),
        engine: Engine::Gows,
        tier: Tier::Core,
        browser: None,
        platform: None,
        worker: None,
    };
    let base = |url: &str| BaseUrl::normalize(url).expect("a URL");
    let row = new_row(
        ServerId::new(),
        Some("Office"),
        &base("https://one.example.com"),
        &KeyScope::Admin,
        Some(&known),
    );
    let change = |url: &str| RowChange {
        name: None,
        base: base(url),
        scope: KeyScope::Session("sales".to_owned()),
        environment: None,
    };
    let same = change("https://one.example.com").apply_to(row.clone());
    assert_eq!((same.engine, &same.version), (Engine::Gows, &row.version));
    assert_eq!(same.name, "Office");
    assert_eq!(same.key_scope.as_deref(), Some("session:sales"));
    let moved = change("http://10.0.0.5").apply_to(row);
    assert_eq!((moved.engine, moved.version), (Engine::Unknown, None));
    assert!(moved.insecure_http);
}

/// R6: a caller that stops waiting while its change is stored doesn't let
/// the next update in early. That one is probed with the key the first one
/// stores, so a URL is never stored with a key it wasn't tried with.
#[tokio::test]
async fn an_update_after_a_dropped_one_is_probed_with_the_key_that_one_stored() {
    let (old, first, second) = (mock().await, mock_with_new_key().await, mock().await);
    let mut app = App::start().await;
    let server = app.connected(&old).await;
    let (mut reached, release) = app.secrets.hold_next(Hold::BeforePut);
    let update = app.servers.update(server.id, to_new_key(&first));
    drop_once_held(update, &mut reached).await;

    // `second` knows the old key only.
    let (servers, url) = (app.servers.clone(), second.base_url().to_owned());
    let next = tokio::spawn(async move {
        let patch = ServerPatch {
            base_url: Some(url),
            ..ServerPatch::default()
        };
        servers.update(server.id, patch).await
    });
    // Two whole probes of the same address: if the next update didn't wait,
    // it would be done with its own by then.
    for _ in 0..2 {
        App::start()
            .await
            .added(add_server(second.base_url()))
            .await;
    }
    assert_eq!(
        requests(&second, "/ping"),
        2,
        "the next update waits before its probe"
    );
    release.send(()).expect("the put still waits");

    let result = within("the next update finishes", next)
        .await
        .expect("no panic");
    assert_eq!(
        (
            app.row(server.id).await.base_url.as_str(),
            app.key(server.id).await.as_deref()
        ),
        (first.base_url(), Some(NEW_KEY)),
        "the URL and key that were probed together"
    );
    assert!(
        matches!(
            result,
            Err(UpdateServerError::Rejected(AddServerError::WrongKey))
        ),
        "{result:?}"
    );
    app.expect_connected(server.id).await;
}

/// R7 against R6: a server removed while its new URL and key are probed
/// stays gone, and the key is not stored.
#[tokio::test]
async fn a_server_removed_during_its_update_stays_gone() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    // The new address: it holds the probe's connection until the server is
    // gone, then passes it on to the mock.
    let gate = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("binds");
    let new_url = format!("http://{}", gate.local_addr().expect("an address"));
    let servers = app.servers.clone();
    let update = tokio::spawn(async move {
        servers
            .update(
                server.id,
                ServerPatch {
                    base_url: Some(new_url),
                    api_key: Some(secret(DEFAULT_API_KEY)),
                    ..ServerPatch::default()
                },
            )
            .await
    });
    let (mut probe, _) = within("the probe starts", gate.accept())
        .await
        .expect("accepts");
    within("the remove finishes", app.servers.remove(server.id))
        .await
        .expect("removes");
    let mut upstream = tokio::net::TcpStream::connect(mock.addr())
        .await
        .expect("connects");
    let update = within("the update finishes", async {
        tokio::select! {
            result = update => result.expect("no panic"),
            _ = async {
                let _ = tokio::io::copy_bidirectional(&mut probe, &mut upstream).await;
                std::future::pending::<()>().await;
            } => unreachable!("never ends"),
        }
    })
    .await;
    let error = update.expect_err("the server is gone");
    assert!(
        matches!(error, UpdateServerError::UnknownServer),
        "{error:?}"
    );
    app.assert_nothing_stored("after the update").await;
    assert_eq!(app.servers.state(server.id), None);
}

// ---- Removing ------------------------------------------------------------------

/// Every stored row that mentions the server, by table.
fn rows_about(conn: &rusqlite::Connection, server: ServerId) -> Vec<(String, i64)> {
    let mut tables = conn
        .prepare(
            "SELECT m.name, c.name FROM sqlite_master m, pragma_table_info(m.name) c
             WHERE m.type = 'table' AND c.name IN ('server_id', 'id', 'key')",
        )
        .expect("prepares");
    let tables: Vec<(String, String)> = tables
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("queries")
        .collect::<Result<_, _>>()
        .expect("reads");
    tables
        .into_iter()
        .map(|(table, column)| {
            let count: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM {table} WHERE {column} LIKE '%' || ?1 || '%'"),
                    [server.to_string()],
                    |row| row.get(0),
                )
                .expect("counts");
            (table, count)
        })
        .filter(|(_, count)| *count > 0)
        .collect()
}

/// AC4 (R7): the socket, the key, the row, its cached data and what caps
/// learned are gone. Another server keeps everything. Spec M2-03b, R4: so
/// do the marks of its deleted sessions.
#[tokio::test]
async fn a_remove_leaves_nothing_behind() {
    let (doomed_mock, kept_mock) = (mock().await, mock().await);
    let mut app = App::start().await;
    let doomed = app.connected(&doomed_mock).await;
    let kept = app.connected(&kept_mock).await;
    app.settle(&doomed_mock, doomed.id).await;
    app.settle(&kept_mock, kept.id).await;
    let facts = |server: &Server| ServerFacts {
        id: server.id,
        engine: server.engine,
        version: server.version.clone(),
        tier: server.tier,
    };
    let learned = SettingsLearnedStore::new(app.store.clone());
    for server in [&doomed, &kept] {
        app.caps
            .learn(
                &learned,
                &facts(server),
                Action::CreateChannel,
                Learned::Unsupported,
            )
            .await
            .expect("learns");
        app.sql()
            .execute(
                "INSERT INTO chats (server_id, session, chat_id, kind)
                 VALUES (?1, 'default', '1@c.us', 'contact')",
                [server.id.to_string()],
            )
            .expect("caches a chat");
        // Spec M2-03b, R4: the mark of a session a Delete removed goes too.
        app.sql()
            .execute(
                "INSERT INTO deleted_sessions (server_id, name, deleted_at) VALUES (?1, 'gone', 1)",
                [server.id.to_string()],
            )
            .expect("marks a deleted session");
    }
    let tables = |server: &Server| -> Vec<String> {
        let mut tables: Vec<String> = rows_about(&app.sql(), server.id)
            .into_iter()
            .map(|(table, _)| table)
            .collect();
        tables.sort();
        tables
    };
    let full = [
        "chat_aliases",
        "chats",
        "deleted_sessions",
        "servers",
        "session_accounts",
        "session_status_history",
        "sessions",
        "settings",
    ];
    assert_eq!(tables(&doomed), full, "there is something to remove");

    within("the remove finishes", app.servers.remove(doomed.id))
        .await
        .expect("removes");

    assert_eq!(rows_about(&app.sql(), doomed.id), []);
    assert_eq!(
        app.secrets.entries(),
        [kept.key_ref.clone().expect("a key ref")]
    );
    assert_eq!(app.servers.state(doomed.id), None);
    assert_eq!(
        app.caps.can(&facts(&doomed), None, Action::CreateChannel),
        Capability::Yes,
        "the registry forgot it"
    );
    // An answer that comes in late brings nothing back.
    app.caps
        .learn(
            &learned,
            &facts(&doomed),
            Action::CreateChannel,
            Learned::Unsupported,
        )
        .await
        .expect("does nothing");
    assert_eq!(rows_about(&app.sql(), doomed.id), []);

    assert_eq!(tables(&kept), full);
    assert_eq!(app.servers.state(kept.id), Some(ServerState::Connected));

    // Removing it again is fine: it is gone.
    app.servers.remove(doomed.id).await.expect("nothing to do");
}

/// R7: the socket is stopped. An event sent after the remove never arrives,
/// while one from another server does.
#[tokio::test]
async fn a_removed_server_sends_nothing_more() {
    let (doomed_mock, kept_mock) = (mock().await, mock().await);
    let mut app = App::start().await;
    let doomed = app.connected(&doomed_mock).await;
    let kept = app.connected(&kept_mock).await;
    app.servers.remove(doomed.id).await.expect("removes");
    app.expect_silence(&doomed_mock, &kept_mock, kept.id).await;
    assert_eq!(requests(&doomed_mock, "/ws"), 1, "it didn't come back");
}

/// R7: when the keychain refuses, the server stays in the list, so that the
/// user can try again. The second try removes everything.
#[tokio::test]
async fn a_remove_the_keychain_refuses_can_be_tried_again() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.secrets.fail_delete.store(true, Ordering::SeqCst);
    let error = app
        .servers
        .remove(server.id)
        .await
        .expect_err("the keychain fails");
    assert!(matches!(error, ServersError::Secrets(_)), "{error:?}");
    assert_eq!(app.rows().await.len(), 1, "still listed");
    app.secrets.fail_delete.store(false, Ordering::SeqCst);
    app.servers.remove(server.id).await.expect("removes");
    app.assert_nothing_stored("after the second try").await;
}

/// The consumer of the outputs may be slow: it must not hold up a remove.
#[tokio::test]
async fn a_remove_does_not_wait_for_a_full_output_channel() {
    let mock = mock().await;
    let app = App::start().await;
    let server = app.added(add_server(mock.base_url())).await;
    // Wait for the socket without reading the channel.
    within("the socket opens", async {
        while app.servers.state(server.id) != Some(ServerState::Connected) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    within("the channel fills up", async {
        while app.outputs.len() < app.outputs.max_capacity() {
            let presence = json!({ "id": ENGLISH_CHAT, "presences": [] });
            mock.emit(SESSION, "presence.update", presence)
                .expect("emit");
            tokio::task::yield_now().await;
        }
    })
    .await;
    within("the remove finishes", app.servers.remove(server.id))
        .await
        .expect("removes");
}

// ---- Connecting ------------------------------------------------------------------

/// AC5 (R8): after a restart, `connect_all` opens every socket with the
/// stored key and scope, and a second call opens them again. Neither probes.
#[tokio::test]
async fn connect_all_connects_and_reconnects_without_a_probe() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let admin = app.connected(&mock).await;
    let scoped = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    app.expect_connected(scoped.id).await;
    let probes = probe_requests(&mock);

    let mut app = app.restart();
    assert_eq!(app.servers.state(admin.id), None, "nothing connects yet");
    app.servers.connect_all().await.expect("starts");
    let mut connected = BTreeSet::new();
    for _ in 0..2 {
        let item = within("both connect", app.outputs.recv())
            .await
            .expect("the channel is open");
        assert_eq!(
            item.output,
            WsOutput::Signal(WsSignal::Connected {
                server: item.server
            })
        );
        connected.insert(item.server);
    }
    assert_eq!(connected, BTreeSet::from([admin.id, scoped.id]));
    let mut asked = socket_sessions(&mock);
    assert_eq!(asked.len(), 4);
    let mut again = asked.split_off(2);
    again.sort();
    assert_eq!(again, ["*", STOPPED_SESSION]);
    assert_eq!(probe_requests(&mock), probes, "no probe");

    app.servers.connect_all().await.expect("starts again");
    let mut signals = Vec::new();
    for _ in 0..4 {
        let item = within("both reconnect", app.outputs.recv())
            .await
            .expect("the channel is open");
        let WsOutput::Signal(signal) = item.output else {
            panic!("expected signals only");
        };
        signals.push((item.server, signal));
    }
    for id in [admin.id, scoped.id] {
        let of_server: Vec<&WsSignal> = signals
            .iter()
            .filter(|(server, _)| *server == id)
            .map(|(_, signal)| signal)
            .collect();
        assert!(
            matches!(
                of_server[..],
                [
                    WsSignal::Disconnected {
                        reason: DisconnectReason::ReconnectRequested,
                        ..
                    },
                    WsSignal::Reconnected { .. }
                ]
            ),
            "{of_server:?}"
        );
        assert_eq!(app.servers.state(id), Some(ServerState::Connected));
    }
    assert_eq!(requests(&mock, "/ws"), 6);
    assert_eq!(probe_requests(&mock), probes, "still no probe");
}

/// R8: a server without a key says so, and the others connect.
#[tokio::test]
async fn a_missing_key_is_key_missing_and_the_others_connect() {
    let (one, two) = (mock().await, mock().await);
    let mut app = App::start().await;
    let locked_out = app.connected(&one).await;
    let fine = app.connected(&two).await;
    app.secrets
        .delete(&KeyRef::for_server(&locked_out.id))
        .expect("deletes");
    let mut app = app.restart();
    app.servers.connect_all().await.expect("nothing crashes");
    assert_eq!(
        app.servers.state(locked_out.id),
        Some(ServerState::KeyMissing)
    );
    app.expect_connected(fine.id).await;
    assert_eq!(requests(&one, "/ws"), 1, "only the first run's");

    // A new key is all it takes.
    app.servers
        .update(
            locked_out.id,
            ServerPatch {
                api_key: Some(secret(DEFAULT_API_KEY)),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("takes the key");
    app.expect_connected(locked_out.id).await;
}

/// The row says which key belongs to its URL. When it names none this build
/// knows, no other key is tried: the server asks for one.
#[tokio::test]
async fn a_row_that_names_no_known_key_is_key_missing_until_it_gets_one() {
    for key_ref in ["NULL", "'waha-api-key/another'"] {
        let mock = mock().await;
        let mut app = App::start().await;
        let server = app.connected(&mock).await;
        app.sql()
            .execute(&format!("UPDATE servers SET key_ref = {key_ref}"), [])
            .expect("updates");
        let mut app = app.restart();
        app.servers.connect_all().await.expect("nothing crashes");
        assert_eq!(
            app.servers.state(server.id),
            Some(ServerState::KeyMissing),
            "{key_ref}"
        );
        assert_eq!(requests(&mock, "/ws"), 1, "only the first run's");

        app.servers
            .update(
                server.id,
                ServerPatch {
                    api_key: Some(secret(DEFAULT_API_KEY)),
                    ..ServerPatch::default()
                },
            )
            .await
            .expect("takes the key");
        app.expect_connected(server.id).await;
        app.assert_one_key(server.id, key_ref).await;
    }
}

/// A locked keychain is not a missing key: the user shouldn't be asked for
/// it again. Connecting works once it is unlocked.
#[tokio::test]
async fn a_locked_keychain_is_not_a_missing_key() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    let mut app = app.restart();
    app.secrets.fail_get.store(true, Ordering::SeqCst);
    app.servers.connect_all().await.expect("nothing crashes");
    assert_eq!(
        app.servers.state(server.id),
        Some(ServerState::KeyUnavailable(SecretError::Locked))
    );
    app.secrets.fail_get.store(false, Ordering::SeqCst);
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
}

/// R8: a keychain read that panics stops nothing but its own server. That
/// one says so, and connects once the keychain works again.
#[tokio::test]
async fn a_keychain_read_that_panics_does_not_stop_the_other_servers() {
    let (one, two) = (mock().await, mock().await);
    let mut app = App::start().await;
    app.connected(&one).await;
    app.connected(&two).await;
    let mut app = app.restart();
    let rows = app.rows().await;
    let [broken, fine] = &rows[..] else {
        panic!("two servers: {rows:?}");
    };
    let panic_get = |name: Option<String>| {
        *app.secrets
            .panic_get
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = name;
    };
    panic_get(broken.key_ref.clone());

    let result = app.servers.connect_all().await;
    assert_eq!(
        app.servers.state(broken.id),
        Some(ServerState::KeyUnavailable(SecretError::Keychain {
            key_ref: KeyRef::for_server(&broken.id),
            kind: KeychainErrorKind::Other,
        })),
        "{result:?}"
    );
    result.expect("the servers could be read");
    panic_get(None);
    app.expect_connected(fine.id).await;

    app.servers.connect_all().await.expect("starts");
    app.expect_connected(broken.id).await;
}

/// A key scope this build doesn't know is never widened to every session.
#[tokio::test]
async fn an_unknown_key_scope_is_unusable_and_never_connects() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.sql()
        .execute("UPDATE servers SET key_scope = 'galaxy'", [])
        .expect("updates");
    let app = app.restart();
    app.servers.connect_all().await.expect("nothing crashes");
    assert_eq!(app.servers.state(server.id), Some(ServerState::Unusable));
    assert_eq!(requests(&mock, "/ws"), 1, "only the first run's");
}

/// `waha-ws` keeps trying after a 401 and reports each one. The state asks for
/// a key, and a later success clears it.
#[tokio::test]
async fn a_socket_the_server_refuses_shows_why_until_it_opens() {
    let mock = mock().await;
    mock.fault("/ws", Fault::status(401).times(2))
        .expect("fault");
    let mut app = App::start().await;
    let server = app.added(add_server(mock.base_url())).await;
    let unauthorized = WsSignal::Disconnected {
        server: server.id,
        reason: DisconnectReason::Unauthorized,
    };
    assert_eq!(app.signal(server.id).await, unauthorized);
    assert_eq!(app.servers.state(server.id), Some(ServerState::AuthFailed));
    assert_eq!(app.row(server.id).await.last_seen_at, None, "never seen");
    app.servers.connect_all().await.expect("tries again");
    assert_eq!(app.signal(server.id).await, unauthorized, "reported again");
    app.servers.connect_all().await.expect("tries again");
    app.expect_connected(server.id).await;
    assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));
}

/// Design note: `last_seen_at` updates on every connect, reconnects too.
#[tokio::test]
async fn every_connect_updates_last_seen_at() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.sql()
        .execute("UPDATE servers SET last_seen_at = 1", [])
        .expect("turns it back");
    app.servers.connect_all().await.expect("reconnects");
    assert!(matches!(
        app.signal(server.id).await,
        WsSignal::Disconnected { .. }
    ));
    assert!(matches!(
        app.signal(server.id).await,
        WsSignal::Reconnected { .. }
    ));
    assert!(app.row(server.id).await.last_seen_at > Some(1));
}

/// Dropping the last handle stops every socket, also when nobody reads the
/// outputs.
#[tokio::test]
async fn dropping_the_servers_closes_the_output_channel() {
    let mock = mock().await;
    let mut app = App::start().await;
    app.connected(&mock).await;
    let App {
        servers,
        mut outputs,
        ..
    } = app;
    drop(servers);
    assert_eq!(within("the channel closes", outputs.recv()).await, None);
}

// ---- What is stored ----------------------------------------------------------------

/// R9: `insecure_http` is true for plain HTTP to another machine. The mock
/// only listens on loopback, so this checks the row that would be stored.
#[test]
fn the_row_of_a_plain_http_server_is_marked_insecure() {
    let row = |url: &str| {
        let base = url::BaseUrl::normalize(url).expect("a URL");
        new_row(ServerId::new(), None, &base, &KeyScope::Admin, None)
    };
    let lan = row("http://10.0.0.5:3000");
    assert!(lan.insecure_http);
    assert_eq!(lan.tls_mode.as_deref(), Some("system"));
    assert_eq!(lan.name, "10.0.0.5");
    assert!(!row("https://10.0.0.5:3000").insecure_http);
    assert!(!row("http://localhost:3000").insecure_http);
}

#[test]
fn key_scopes_have_a_stored_text() {
    assert_eq!(KeyScope::Admin.to_text(), "admin");
    assert_eq!(
        KeyScope::Session("sales".to_owned()).to_text(),
        "session:sales"
    );
    for unknown in ["", "Admin", "session", "session:", "galaxy"] {
        assert_eq!(KeyScope::parse(unknown), None, "{unknown:?}");
    }
}

proptest! {
    /// A session can have any name, also `admin` or one with a colon.
    #[test]
    fn prop_key_scopes_round_trip(name in "\\PC{1,20}") {
        let scope = KeyScope::Session(name);
        prop_assert_eq!(KeyScope::parse(&scope.to_text()), Some(scope));
    }
}

#[test]
fn the_admin_scope_round_trips() {
    assert_eq!(
        KeyScope::parse(&KeyScope::Admin.to_text()),
        Some(KeyScope::Admin)
    );
}

/// The settings key is the one caps writes: a typo would leave it behind.
#[test]
fn the_learned_settings_key_matches_the_registrys() {
    let id = ServerId::new();
    assert_eq!(
        crate::caps::learned_settings_key(id),
        format!("caps.learned.{id}")
    );
}

/// The calls can run on any thread, so the bridge can spawn them.
#[test]
fn servers_is_shareable_and_its_futures_are_send() {
    fn send<T: Send>(_: T) {}
    fn shared<T: Send + Sync + Clone>() {}
    shared::<Servers>();
    #[allow(dead_code)]
    fn futures(servers: &Servers, server: AddServer, id: ServerId) {
        send(servers.add(server, |_, _| {}));
        send(servers.update(id, ServerPatch::default()));
        send(servers.remove(id));
        send(servers.connect_all());
    }
}
