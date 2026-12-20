//! The sync engine against `waha-mock`, a real `store.db` and ingest (spec
//! M3-06, test plan). Nothing sleeps. The engine asks the mock through a
//! probe that records each call, can hold one, and moves the engine's clock,
//! so progress is timed the same on every run. The tests of the whole core
//! are at the end.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};
use switchloft_store::Store;
use switchloft_store::repo::chats::{self as chats_repo, ChatFilter};
use switchloft_store::repo::messages;
use switchloft_store::repo::servers as servers_repo;
use switchloft_store::repo::sessions as sessions_repo;
use switchloft_store::repo::sync_state;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;
use waha_api::{
    ApiKey, ClientConfig, MessagesQuery, RateLimit, RetryPolicy, SortOrder, Url, WahaClient,
};
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, ME, SESSION};
use waha_mock::{
    CLOCK_START_MS, DEFAULT_API_KEY, Engine as MockEngine, MockConfig, MockHandle, MockServer, Seed,
};
use waha_types::{MessageId, SessionStatusBody, Tier, WaMessage, WahaVersion};

use super::*;
use crate::caps::{Learned, MemoryLearnedStore};
use crate::normalize::Normalizer;
use crate::sync::remote::Call;

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(30);

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop. Removal errors
/// are ignored: on Windows the store can hold the files for a moment after it
/// is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-sync-{}-{}",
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

// ---- The engine's clock ------------------------------------------------------

/// A clock that moves only when the probe or the test moves it.
struct ManualClock(Mutex<SystemTime>);

impl ManualClock {
    fn new() -> Arc<Self> {
        let start = SystemTime::UNIX_EPOCH + Duration::from_millis(CLOCK_START_MS as u64);
        Arc::new(Self(Mutex::new(start)))
    }

    fn advance(&self, by: Duration) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

// ---- The probe ---------------------------------------------------------------

/// One call the engine made.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Overview { limit: u32, offset: u32 },
    Chat { chat: String, query: MessagesQuery },
    All { gte: i64, limit: u32, offset: u32 },
}

impl Asked {
    fn is_all(&self) -> bool {
        matches!(self, Self::All { .. })
    }

    fn is_chat(&self) -> bool {
        matches!(self, Self::Chat { .. })
    }
}

/// Holds the `nth` call that `matches`, from 1, until the test releases it.
struct Hold {
    matches: fn(&Asked) -> bool,
    nth: usize,
    seen: usize,
    reached: Option<oneshot::Sender<()>>,
    release: Arc<Notify>,
}

/// [`Remote`] over a client of the mock, recording each call.
struct Probe {
    client: WahaClient,
    asked: Mutex<Vec<Asked>>,
    clock: Arc<ManualClock>,
    /// How far each call moves the clock.
    tick: Mutex<Duration>,
    hold: Mutex<Option<Hold>>,
}

impl Probe {
    fn new(client: WahaClient, clock: Arc<ManualClock>) -> Arc<Self> {
        Arc::new(Self {
            client,
            asked: Mutex::default(),
            clock,
            tick: Mutex::new(Duration::ZERO),
            hold: Mutex::default(),
        })
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn set_tick(&self, tick: Duration) {
        *self.tick.lock().unwrap_or_else(PoisonError::into_inner) = tick;
    }

    /// Holds the `nth` call that `matches`. The first receiver ends once it
    /// is held; notify the second to let it go on.
    fn hold(
        &self,
        matches: fn(&Asked) -> bool,
        nth: usize,
    ) -> (oneshot::Receiver<()>, Arc<Notify>) {
        let (reached, held) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let hold = Hold {
            matches,
            nth,
            seen: 0,
            reached: Some(reached),
            release: Arc::clone(&release),
        };
        *self.hold.lock().unwrap_or_else(PoisonError::into_inner) = Some(hold);
        (held, release)
    }

    /// Records the call and moves the clock. Returns what to wait for when
    /// the call is held.
    fn record(&self, asked: Asked) -> Option<Arc<Notify>> {
        let tick = *self.tick.lock().unwrap_or_else(PoisonError::into_inner);
        self.clock.advance(tick);
        let mut hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner);
        let held = hold.as_mut().and_then(|hold| {
            if !(hold.matches)(&asked) {
                return None;
            }
            hold.seen += 1;
            if hold.seen != hold.nth {
                return None;
            }
            if let Some(reached) = hold.reached.take() {
                let _ = reached.send(());
            }
            Some(Arc::clone(&hold.release))
        });
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(asked);
        held
    }
}

async fn wait_for(release: Option<Arc<Notify>>) {
    if let Some(release) = release {
        release.notified().await;
    }
}

impl Remote for Probe {
    fn overview(&self, session: &SessionKey, limit: u32, offset: u32) -> Call<Vec<ChatSummary>> {
        let held = self.record(Asked::Overview { limit, offset });
        let (client, name) = (self.client.clone(), session.name.clone());
        Box::pin(async move {
            wait_for(held).await;
            Ok(client.chats_overview(&name, limit, offset, &[]).await?)
        })
    }

    fn chat_messages(
        &self,
        session: &SessionKey,
        chat: &ChatId,
        query: MessagesQuery,
    ) -> Call<Vec<WaMessage>> {
        let held = self.record(Asked::Chat {
            chat: chat.to_string(),
            query: query.clone(),
        });
        let (client, name, chat) = (self.client.clone(), session.name.clone(), chat.clone());
        Box::pin(async move {
            wait_for(held).await;
            Ok(client.chat_messages(&name, &chat, &query).await?)
        })
    }

    fn all_messages(
        &self,
        session: &SessionKey,
        gte: i64,
        limit: u32,
        offset: u32,
    ) -> Call<Vec<WaMessage>> {
        let held = self.record(Asked::All { gte, limit, offset });
        let (client, name) = (self.client.clone(), session.name.clone());
        Box::pin(async move {
            wait_for(held).await;
            Ok(client.all_messages(&name, gte, limit, offset).await?)
        })
    }
}

// ---- The harness -------------------------------------------------------------

const VERSION: &str = "2026.10.1";

fn engine_of(engine: MockEngine) -> Engine {
    match engine {
        MockEngine::Gows => Engine::Gows,
        MockEngine::Noweb => Engine::Noweb,
        MockEngine::Webjs => Engine::Webjs,
        MockEngine::Wpp => Engine::Wpp,
    }
}

/// A client of the mock that is never rate limited in practice, and sends
/// `merge=true` like the client of a 2026.10.1 server.
fn client(mock: &MockHandle) -> WahaClient {
    let mut config = ClientConfig::new(Url::parse(mock.base_url()).expect("a URL"));
    config.api_key = Some(ApiKey::new(DEFAULT_API_KEY));
    let lots = std::num::NonZeroU32::new(100_000).expect("not zero");
    config.session_rate = RateLimit::new(lots, lots);
    config.server_rate = RateLimit::new(lots, lots);
    config.retry = RetryPolicy {
        max_retries: 0,
        ..RetryPolicy::default()
    };
    let client = WahaClient::new(config).expect("builds");
    client.set_server_version(Some(version()));
    client
}

fn version() -> WahaVersion {
    VERSION.parse().expect("a version")
}

/// The engine over a store with one server, the mock, and its `default`
/// session `WORKING` with `config`.
struct Harness {
    mock: MockHandle,
    store: Store,
    session: SessionKey,
    caps: Arc<Caps>,
    ingest: Ingest,
    sync: SyncEngine,
    events: mpsc::Receiver<UiEvent>,
    probe: Arc<Probe>,
    dir: TempDir,
}

/// How many events the engine may tell without a reader.
const EVENTS: usize = 1 << 16;

impl Harness {
    async fn start(config: MockConfig) -> Self {
        Self::with_session_config(config, json!({ "debug": false })).await
    }

    async fn with_session_config(config: MockConfig, session_config: Value) -> Self {
        let engine = engine_of(config.engine);
        let mock = MockServer::start(config).await.expect("the mock starts");
        Self::with_server_engine(mock, engine, session_config).await
    }

    /// The server's row says `engine`, whatever the mock runs.
    async fn with_server_engine(mock: MockHandle, engine: Engine, session_config: Value) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let server = ServerId::new();
        let row = Server {
            id: server,
            name: "mock".to_owned(),
            base_url: mock.base_url().to_owned(),
            engine,
            version: Some(version()),
            tier: Tier::Core,
            worker_id: None,
            key_ref: None,
            key_scope: Some("admin".to_owned()),
            tls_mode: None,
            insecure_http: true,
            ssh_profile_id: None,
            last_seen_at: None,
        };
        let session = SessionKey {
            server,
            name: SESSION.to_owned(),
        };
        let stored = Session {
            key: session.clone(),
            status: SessionStatus::Working,
            status_data_json: None,
            status_at: None,
            me_id: None,
            me_lid: None,
            me_pushname: None,
            metadata_json: None,
            config_json: Some(session_config.to_string()),
            config_hash: None,
            color: None,
            last_activity_at: None,
            me_jid: None,
            assigned_worker: None,
            me_restrictions_json: None,
        };
        store
            .write(move |conn| {
                servers_repo::insert(conn, &row)?;
                sessions_repo::upsert(conn, &stored)
            })
            .await
            .expect("stores the server and session");
        Self::over(mock, dir, store, session, Arc::new(Caps::new()))
    }

    fn over(
        mock: MockHandle,
        dir: TempDir,
        store: Store,
        session: SessionKey,
        caps: Arc<Caps>,
    ) -> Self {
        let clock = ManualClock::new();
        let probe = Probe::new(client(&mock), Arc::clone(&clock));
        let (sender, events) = mpsc::channel(EVENTS);
        let changes = Changes::new(store.clone(), sender);
        let normalizer = Normalizer::with_changes(changes.clone());
        let hooks: Vec<Arc<dyn TxHook>> = vec![Arc::new(LastEventTs)];
        let ingest = Ingest::start_with(
            changes.clone(),
            normalizer,
            hooks,
            None,
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let sync = SyncEngine::start(
            changes,
            ingest.clone(),
            Arc::clone(&caps),
            Arc::clone(&probe) as Arc<dyn Remote>,
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        Self {
            mock,
            store,
            session,
            caps,
            ingest,
            sync,
            events,
            probe,
            dir,
        }
    }

    /// Stops the engine and starts another over the same database, as the
    /// app does when it quits and starts again.
    async fn restart(self) -> Self {
        let Self {
            mock,
            store,
            session,
            caps,
            sync,
            dir,
            ..
        } = self;
        sync.shutdown().await;
        Self::over(mock, dir, store, session, caps)
    }

    fn server(&self) -> ServerId {
        self.session.server
    }

    fn chat(&self, id: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: ChatId::parse(id).expect("a chat id"),
        }
    }

    /// Every progress event until the session enters `phase`, as
    /// `(phase, done, total)`.
    async fn until(&mut self, phase: SyncPhase) -> Vec<(SyncPhase, u32, u32)> {
        let mut seen = Vec::new();
        within(&format!("the session enters {phase:?}"), async {
            loop {
                let event = self.events.recv().await.expect("the channel is open");
                if let UiEvent::SyncProgress {
                    session,
                    phase: now,
                    done,
                    total,
                } = event
                    && session == self.session
                {
                    let entered = now == phase && (done, total) == (0, 0);
                    seen.push((now, done, total));
                    if entered {
                        return;
                    }
                }
            }
        })
        .await;
        seen
    }

    /// The first sync, as after the first connect, until the session is
    /// live.
    async fn first_sync(&mut self) -> Vec<(SyncPhase, u32, u32)> {
        self.sync.on_resynced(self.server()).await;
        self.until(SyncPhase::Live).await
    }

    /// A drop and a reconnect of the socket, the resync after it, and the
    /// gap-fill until the session is live again.
    async fn reconnect(&mut self) -> Vec<(SyncPhase, u32, u32)> {
        let server = self.server();
        self.drop_and_reopen().await;
        self.sync.on_resynced(server).await;
        let mut seen = self.until(SyncPhase::GapFill).await;
        seen.extend(self.until(SyncPhase::Live).await);
        seen
    }

    /// The socket's signals of a drop and a reconnect.
    async fn drop_and_reopen(&self) {
        let server = self.server();
        let dropped = WsSignal::Disconnected {
            server,
            reason: waha_ws::DisconnectReason::PingTimeout,
        };
        let reopened = WsSignal::Reconnected {
            server,
            gap_since: CLOCK_START_MS,
        };
        for signal in [dropped, reopened] {
            self.sync.on_output(server, &WsOutput::Signal(signal)).await;
        }
    }

    async fn state(&self) -> Option<SyncState> {
        let session = self.session.clone();
        self.store
            .read(move |conn| sync_state::get(conn, &session))
            .await
            .expect("reads")
    }

    /// The stored full ids of the chat's messages.
    async fn ids(&self, chat: &str) -> Vec<String> {
        let chat = self.chat(chat);
        self.store
            .read(move |conn| {
                let rows = messages::older_than(conn, &chat.session, &chat.chat_id, None, 100_000)?;
                Ok(rows
                    .into_iter()
                    .map(|row| row.message.id.canonical_string())
                    .collect())
            })
            .await
            .expect("reads")
    }

    /// How many messages the session has stored.
    fn message_count(&self) -> i64 {
        let conn = rusqlite::Connection::open(self.dir.0.join(switchloft_store::STORE_FILE_NAME))
            .expect("opens");
        conn.query_row("SELECT count(*) FROM messages", [], |row| row.get(0))
            .expect("counts")
    }

    /// The mock's requests whose path has `part`, as `(path, query)`.
    fn requests(&self, part: &str) -> Vec<(String, BTreeMap<String, String>)> {
        self.mock
            .requests()
            .into_iter()
            .filter(|record| record.path.contains(part))
            .map(|record| (record.path, record.query.into_iter().collect()))
            .collect()
    }
}

/// An incoming text that the socket never brought, at `at` (Unix seconds).
fn missed(chat: &str, wa_id: &str, at: i64) -> Value {
    json!({
        "id": format!("false_{chat}_{wa_id}"),
        "timestamp": at,
        "from": chat,
        "fromMe": false,
        "to": ME,
        "body": format!("missed {wa_id}"),
        "hasMedia": false,
        "media": null,
        "ack": 2,
        "ackName": "DEVICE",
    })
}

/// In a group, from a member.
fn missed_in_group(group: &str, wa_id: &str, at: i64) -> Value {
    let mut message = missed(group, wa_id, at);
    message["participant"] = json!("44444444444@c.us");
    message
}

const START_S: i64 = CLOCK_START_MS / 1000;

/// `count` messages the socket never brought, one a second from `from`,
/// spread over the English chat, the group and a new chat.
fn missed_messages(count: i64, from: i64) -> Vec<Value> {
    (0..count)
        .map(|n| {
            let at = from + n;
            let wa_id = format!("MISSED{n:04}");
            match n % 3 {
                0 => missed(ENGLISH_CHAT, &wa_id, at),
                1 => missed_in_group(GROUP_CHAT, &wa_id, at),
                _ => missed(NEW_CHAT, &wa_id, at),
            }
        })
        .collect()
}

/// A chat that only the missed messages are in.
const NEW_CHAT: &str = "55555550001@c.us";

fn full_ids(messages: &[Value]) -> BTreeSet<String> {
    messages
        .iter()
        .map(|message| {
            let id = message["id"].as_str().expect("an id");
            MessageId::parse(id).expect("a full id").canonical_string()
        })
        .collect()
}

fn newest_first(query: &MessagesQuery) -> bool {
    query.sort_order == Some(SortOrder::Desc)
}

// ---- AC1: the first sync (R2, R3) ---------------------------------------------

/// The 117 chats the first sync test adds to the mock's 3: newest last.
/// Two of the 32 newest are channels, which the first sync skips (R2).
fn chat_number(n: i64) -> String {
    match n {
        100 | 110 => format!("1203630000{n:05}@newsletter"),
        n if n % 5 == 1 => format!("1203630000{n:05}@g.us"),
        n => format!("5555551{n:04}@c.us"),
    }
}

/// Adds [`chat_number`]'s 117 chats to the mock, one message each.
fn add_117_chats(h: &Harness) {
    let added: Vec<Value> = (0..117)
        .map(|n| {
            let chat = chat_number(n);
            let at = START_S + n;
            if chat.ends_with("@g.us") {
                missed_in_group(&chat, &format!("FIRST{n:04}"), at)
            } else {
                missed(&chat, &format!("FIRST{n:04}"), at)
            }
        })
        .collect();
    h.mock.store_messages(SESSION, added).expect("stores");
}

/// AC1 (R2, R3): 120 chats are three overview pages; the 30 newest direct
/// and group chats get their newest messages; `lastMessage` is the preview,
/// not a message row.
#[tokio::test]
async fn the_first_sync_pages_the_chat_list_and_fetches_30_chats() {
    let mut h = Harness::start(MockConfig::default()).await;
    add_117_chats(&h);

    h.first_sync().await;

    let asked = h.probe.asked();
    let overviews: Vec<&Asked> = asked
        .iter()
        .filter(|asked| matches!(asked, Asked::Overview { .. }))
        .collect();
    assert_eq!(
        overviews,
        [
            &Asked::Overview {
                limit: 50,
                offset: 0
            },
            &Asked::Overview {
                limit: 50,
                offset: 50
            },
            &Asked::Overview {
                limit: 50,
                offset: 100
            },
        ]
    );
    let fetched: Vec<String> = asked
        .iter()
        .filter_map(|asked| match asked {
            Asked::Chat { chat, query } => {
                assert_eq!(query.limit, 50, "{chat}");
                assert!(newest_first(query), "{chat}");
                assert_eq!((query.offset, query.timestamp_gte), (None, None));
                Some(chat.clone())
            }
            _ => None,
        })
        .collect();
    let expected: Vec<String> = (85..117)
        .rev()
        .map(chat_number)
        .filter(|chat| !chat.ends_with("@newsletter"))
        .collect();
    assert_eq!(fetched, expected, "the 30 newest direct and group chats");
    assert!(!asked.iter().any(Asked::is_all));

    // On the wire, as spec R2 has it.
    for (_, query) in h.requests("/chats/overview") {
        assert_eq!(query.get("limit").map(String::as_str), Some("50"));
        assert_eq!(query.get("merge").map(String::as_str), Some("true"));
    }
    let wire = h.requests("/messages");
    assert_eq!(wire.len(), 30);
    for (path, query) in wire {
        let query: Vec<(&str, &str)> = query
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            query,
            [
                ("downloadMedia", "false"),
                ("limit", "50"),
                ("merge", "true"),
                ("sortOrder", "desc")
            ],
            "{path}"
        );
    }

    // R3: every chat is stored, with its preview, and only the fetched
    // messages are rows.
    let session = h.session.clone();
    let chats = h
        .store
        .read(move |conn| {
            let page = chats_repo::page(conn, &ChatFilter::Session(session), None, 500)?;
            Ok(page.items)
        })
        .await
        .expect("reads");
    assert_eq!(chats.len(), 120);
    let oldest_added = h.chat(&chat_number(0)).chat_id;
    let preview = chats
        .iter()
        .find(|row| row.chat.chat_id == oldest_added)
        .expect("a chat that wasn't fetched");
    let raw: Value =
        serde_json::from_str(preview.chat.raw_json.as_deref().expect("raw_json")).expect("JSON");
    assert_eq!(
        raw["lastMessage"]["id"],
        json!(format!("false_{}_FIRST0000", chat_number(0)))
    );
    assert!(raw.get("picture").is_some(), "{raw}");
    assert_eq!(preview.chat.last_msg_pk, None, "no message row");
    let group = chats
        .iter()
        .find(|row| row.chat.chat_id.to_string() == GROUP_CHAT)
        .expect("the seeded group");
    assert!(group.chat.name.is_some(), "the overview's name");
    assert_eq!(h.ids(&chat_number(0)).await, Vec::<String>::new());
    assert_eq!(h.message_count(), 30, "one message in each of 30 chats");

    let state = h.state().await.expect("a sync_state row");
    assert_eq!(state.last_event_ts, Some(START_S + 116));
    assert_eq!(state.gap_fill_cursor, None);
    assert_eq!(state.last_overview_at, Some(START_S));
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
}

/// R3, Plan §2 (paint from SQLite): after the first sync the stored chat
/// list comes in the overview's order, newest first, also for the 90 chats
/// whose `lastMessage` is only a preview.
#[tokio::test]
async fn the_stored_chat_list_keeps_the_overviews_order() {
    let mut h = Harness::start(MockConfig::default()).await;
    add_117_chats(&h);
    h.first_sync().await;

    let overview_client = client(&h.mock);
    let mut overview = Vec::new();
    for offset in [0, 50, 100] {
        let rows = overview_client
            .chats_overview(SESSION, 50, offset, &[])
            .await
            .expect("a page");
        overview.extend(rows.into_iter().map(|row| row.id));
    }
    assert_eq!(overview.len(), 120);
    let session = h.session.clone();
    let stored: Vec<String> = h
        .store
        .read(move |conn| {
            let page = chats_repo::page(conn, &ChatFilter::Session(session), None, 500)?;
            Ok(page
                .items
                .into_iter()
                .map(|row| row.chat.chat_id.to_string())
                .collect())
        })
        .await
        .expect("reads");
    assert_eq!(stored, overview);
}

/// R2: a session that has synced once doesn't sync from scratch again.
#[tokio::test]
async fn a_synced_session_that_goes_working_again_asks_nothing() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let asked = h.probe.asked().len();
    let body: SessionStatusBody =
        serde_json::from_value(json!({ "status": "WORKING" })).expect("a status");
    let envelope = waha_ws::Envelope {
        id: "evt_01kdvdpqwrhfh8nqntnn13rf99".to_owned(),
        timestamp: CLOCK_START_MS,
        event: "session.status".to_owned(),
        session: SESSION.to_owned(),
        metadata: None,
        me: None,
        engine: Some(Engine::Gows),
        environment: None,
        payload: Event::SessionStatus(Box::new(body)),
    };
    let output = WsOutput::Event(Box::new(envelope));
    h.sync.on_output(h.server(), &output).await;
    h.sync.on_resynced(h.server()).await;
    // The gap-fill after the resync has nothing to fill.
    h.until(SyncPhase::GapFill).await;
    h.until(SyncPhase::Live).await;
    let after: Vec<Asked> = h.probe.asked().split_off(asked);
    assert!(after.iter().all(Asked::is_all), "{after:?}");
}

/// R2: a session that reaches `WORKING` without a first sync gets one, also
/// without a resync.
#[tokio::test]
async fn a_session_that_goes_working_gets_its_first_sync() {
    let mut h = Harness::start(MockConfig::default()).await;
    let body: SessionStatusBody =
        serde_json::from_value(json!({ "status": "WORKING" })).expect("a status");
    let envelope = waha_ws::Envelope {
        id: "evt_01kdvdpqwrhfh8nqntnn13rf99".to_owned(),
        timestamp: CLOCK_START_MS,
        event: "session.status".to_owned(),
        session: SESSION.to_owned(),
        metadata: None,
        me: None,
        engine: Some(Engine::Gows),
        environment: None,
        payload: Event::SessionStatus(Box::new(body)),
    };
    h.sync
        .on_output(h.server(), &WsOutput::Event(Box::new(envelope)))
        .await;
    h.until(SyncPhase::Live).await;
    assert!(h.state().await.is_some(), "synced");
    assert_eq!(h.ids(ARABIC_CHAT).await.len(), 10, "the seeded chat");
}

// ---- AC2: gap-fill (R4, R5) ---------------------------------------------------

/// AC2 (R4) on WEBJS, which has no `all` chat: the first overview page, then
/// the chats whose last message is newer than what is stored, by page, from
/// what is stored. No `chats/all` call.
#[tokio::test]
async fn on_webjs_a_gap_fills_chat_by_chat() {
    let config = MockConfig {
        engine: MockEngine::Webjs,
        ..MockConfig::default()
    };
    let mut h = Harness::start(config).await;
    h.first_sync().await;
    let before = h.probe.asked().len();
    let cached_english = h.ids(ENGLISH_CHAT).await.len();
    let english_ts = START_S - 180;
    // 120 in the English chat: three pages.
    let mut missed_now: Vec<Value> = (0..120)
        .map(|n| missed(ENGLISH_CHAT, &format!("GAP{n:04}"), START_S + n))
        .collect();
    missed_now.extend(
        (0..5).map(|n| missed_in_group(GROUP_CHAT, &format!("GAPG{n}"), START_S + 200 + n)),
    );
    missed_now.push(missed(NEW_CHAT, "GAPNEW", START_S + 300));
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");

    h.reconnect().await;

    let after = h.probe.asked().split_off(before);
    assert!(!after.iter().any(Asked::is_all), "{after:?}");
    assert_eq!(h.requests("/chats/all").len(), 0);
    assert_eq!(
        after[0],
        Asked::Overview {
            limit: 50,
            offset: 0
        }
    );
    let english: Vec<&MessagesQuery> = after
        .iter()
        .filter_map(|asked| match asked {
            Asked::Chat { chat, query } if chat == ENGLISH_CHAT => Some(query),
            _ => None,
        })
        .collect();
    assert_eq!(english.len(), 3, "{english:?}");
    for (page, query) in english.iter().enumerate() {
        assert_eq!(query.limit, 50);
        assert!(newest_first(query));
        assert!(query.timestamp_gte.is_some_and(|gte| gte <= english_ts + 1));
        assert_eq!(
            query.offset,
            (page > 0).then(|| 50 * u32::try_from(page).unwrap_or(0))
        );
    }
    let chats: BTreeSet<&str> = after
        .iter()
        .filter_map(|asked| match asked {
            Asked::Chat { chat, .. } => Some(chat.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        chats,
        BTreeSet::from([ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT]),
        "the Arabic chat has nothing new"
    );
    assert_eq!(h.ids(ENGLISH_CHAT).await.len(), cached_english + 120);
    let mut stored: BTreeSet<String> = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
    let state = h.state().await.expect("synced");
    assert_eq!(state.last_event_ts, Some(START_S + 300));
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
}

/// R4: `last_overview_at` says when the chat list was last paged: the
/// WEBJS gap-fill's overview page moves it, a gap-fill through the `all`
/// chat, which pages no overview, doesn't.
#[tokio::test]
async fn a_gap_fill_that_pages_the_overview_records_when() {
    for (engine, pages_overview) in [(MockEngine::Webjs, true), (MockEngine::Gows, false)] {
        let config = MockConfig {
            engine,
            ..MockConfig::default()
        };
        let mut h = Harness::start(config).await;
        h.first_sync().await;
        let synced = h.state().await.and_then(|state| state.last_overview_at);
        assert_eq!(synced, Some(START_S), "{engine:?}");
        h.probe.clock.advance(Duration::from_secs(600));

        h.reconnect().await;

        let expected = if pages_overview {
            Some(START_S + 600)
        } else {
            synced
        };
        let state = h.state().await.expect("synced");
        assert_eq!(state.last_overview_at, expected, "{engine:?}");
    }
}

/// R4: a server whose `all` chat is missing (404) fills its gap chat by chat.
#[tokio::test]
async fn a_server_without_the_all_chat_fills_its_gap_chat_by_chat() {
    let config = MockConfig {
        engine: MockEngine::Webjs,
        ..MockConfig::default()
    };
    let mock = MockServer::start(config).await.expect("the mock starts");
    let mut h = Harness::with_server_engine(mock, Engine::Gows, json!({})).await;
    h.first_sync().await;
    let missed_now = missed_messages(9, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.reconnect().await;
    let asked = h.probe.asked();
    assert_eq!(
        asked.iter().filter(|asked| asked.is_all()).count(),
        1,
        "tried once"
    );
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
}

/// R4, Plan §7: a 404 or 501 from the `all` chat downgrades the gap-fill
/// action for that server at runtime, and it is saved. The next gap-fill
/// goes chat by chat at once, without asking for the `all` chat again.
#[tokio::test]
async fn a_server_without_the_all_chat_is_not_asked_for_it_again() {
    for (status, mock_engine) in [(404, MockEngine::Webjs), (501, MockEngine::Gows)] {
        let config = MockConfig {
            engine: mock_engine,
            ..MockConfig::default()
        };
        let mock = MockServer::start(config).await.expect("the mock starts");
        let mut h = Harness::with_server_engine(mock, Engine::Gows, json!({})).await;
        h.first_sync().await;
        if status == 501 {
            h.mock
                .fault(
                    "/api/{session}/chats/{chat}/messages",
                    waha_mock::Fault::status(501),
                )
                .expect("faults");
        }
        h.reconnect().await;
        let missed_now = missed_messages(9, START_S);
        h.mock
            .store_messages(SESSION, missed_now.clone())
            .expect("stores");
        let before = h.probe.asked().len();

        h.reconnect().await;

        let after = h.probe.asked().split_off(before);
        assert!(!after.iter().any(Asked::is_all), "{status}: {after:?}");
        assert_eq!(
            h.probe
                .asked()
                .iter()
                .filter(|asked| asked.is_all())
                .count(),
            1,
            "{status}: asked once"
        );
        let mut stored = BTreeSet::new();
        for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
            stored.extend(h.ids(chat).await);
        }
        assert!(full_ids(&missed_now).is_subset(&stored), "{status}");
        let row = {
            let server = h.server();
            h.store
                .read(move |conn| servers_repo::get(conn, server))
                .await
                .expect("reads")
                .expect("stored")
        };
        let facts = ServerFacts::of(&row);
        assert_eq!(
            h.caps.can(&facts, None, Action::GapFillAllMessages),
            Capability::No(Reason::LearnedUnsupported),
            "{status}"
        );
        let saved = h
            .store
            .read(move |conn| {
                switchloft_store::repo::settings::get(
                    conn,
                    &crate::caps::learned_settings_key(row.id),
                )
            })
            .await
            .expect("reads");
        assert!(saved.is_some(), "{status}: saved");
    }
}

/// R4, R5: a first sync that stored no message, here because every chat's
/// messages answered 404, starts the session's last event at the time the
/// first sync ran. The next gap-fill asks from then, never from 0: that
/// would be every message the server has.
#[tokio::test]
async fn a_gap_after_a_first_sync_without_messages_fills_from_the_first_sync() {
    for engine in [MockEngine::Gows, MockEngine::Webjs] {
        let config = MockConfig {
            engine,
            ..MockConfig::default()
        };
        let mut h = Harness::start(config).await;
        let overview = client(&h.mock)
            .chats_overview(SESSION, 50, 0, &[])
            .await
            .expect("the overview");
        let chats = overview
            .iter()
            .filter(|row| row.id.ends_with("@c.us") || row.id.ends_with("@g.us"))
            .count();
        let fault = waha_mock::Fault::status(404).times(u32::try_from(chats).expect("a few"));
        h.mock
            .fault("/api/{session}/chats/{chat}/messages", fault)
            .expect("faults");
        h.first_sync().await;
        assert_eq!(h.message_count(), 0, "{engine:?}: nothing stored");
        let synced = h.state().await.expect("synced");
        let before = h.probe.asked().len();

        h.reconnect().await;

        let after = h.probe.asked().split_off(before);
        for asked in &after {
            match asked {
                Asked::All { gte, .. } => assert_eq!(*gte, START_S, "{engine:?}"),
                Asked::Chat { query, .. } => {
                    assert!(
                        query.timestamp_gte.is_some_and(|gte| gte >= START_S),
                        "{engine:?}: {query:?}"
                    );
                }
                Asked::Overview { .. } => {}
            }
        }
        if engine == MockEngine::Gows {
            assert!(after.iter().any(Asked::is_all), "{after:?}");
        }
        assert_eq!(synced.last_event_ts, Some(START_S), "{engine:?}");
    }
}

/// R4, R5: a row without a last event, as one written before the first
/// sync recorded its time, fills its gap from its last overview; a row
/// without either isn't filled. Neither asks from 0.
#[tokio::test]
async fn a_gap_without_a_last_event_starts_at_the_last_overview() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    for overview in [Some(START_S - 10), None] {
        let state = SyncState {
            session: h.session.clone(),
            last_event_ts: None,
            last_overview_at: overview,
            gap_fill_cursor: None,
        };
        h.store
            .write(move |conn| sync_state::upsert(conn, &state))
            .await
            .expect("stores");
        let before = h.probe.asked().len();

        h.reconnect().await;

        let after = h.probe.asked().split_off(before);
        match overview {
            Some(at) => assert_eq!(
                after.first(),
                Some(&Asked::All {
                    gte: at,
                    limit: 100,
                    offset: 0
                })
            ),
            None => assert_eq!(after, [], "nothing to start from"),
        }
        let state = h.state().await.expect("synced");
        assert_eq!(
            state.gap_fill_cursor, None,
            "{overview:?}: the gap is closed"
        );
    }
}

/// R5: a gap that opens while a gap-fill runs stays open after it, and the
/// next gap-fill fills it.
#[tokio::test]
async fn a_gap_that_opens_during_a_gap_fill_stays_open() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    h.mock
        .store_messages(SESSION, missed_messages(150, START_S))
        .expect("stores");
    let (held, release) = h.probe.hold(Asked::is_all, 2);
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    h.until(SyncPhase::GapFill).await;
    within("the second page is asked for", held)
        .await
        .expect("held");
    h.drop_and_reopen().await;
    release.notify_one();
    h.until(SyncPhase::Live).await;
    let state = h.state().await.expect("synced");
    assert!(state.gap_fill_cursor.is_some(), "{state:?}");

    let later = missed_messages(3, START_S + 1_000);
    h.mock
        .store_messages(SESSION, later.clone())
        .expect("stores");
    h.sync.on_resynced(h.server()).await;
    h.until(SyncPhase::GapFill).await;
    h.until(SyncPhase::Live).await;
    assert_eq!(
        h.state().await.and_then(|state| state.gap_fill_cursor),
        None
    );
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&later).is_subset(&stored));
}

/// R4, R5: a socket that drops during the first sync leaves a gap from the
/// newest message stored by then, and a gap-fill follows the first sync.
#[tokio::test]
async fn a_drop_during_the_first_sync_is_filled_after_it() {
    let mut h = Harness::start(MockConfig::default()).await;
    let (held, release) = h.probe.hold(Asked::is_chat, 2);
    h.sync.on_resynced(h.server()).await;
    within("the second chat is asked for", held)
        .await
        .expect("held");
    let missed_now = missed_messages(6, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.drop_and_reopen().await;
    release.notify_one();
    let seen = h.until(SyncPhase::GapFill).await;
    assert!(
        seen.iter().any(|(phase, ..)| *phase == SyncPhase::Live),
        "{seen:?}"
    );
    h.until(SyncPhase::Live).await;
    assert!(h.probe.asked().iter().any(Asked::is_all));
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
}

// ---- AC3: history and the head of a chat (R6, R7) ------------------------------

/// AC3 (R6): paging the 10k chat back to its start brings every message
/// once, newest first, and marks the start of its history.
#[tokio::test]
async fn paging_the_10k_chat_to_its_start_returns_every_message_once() {
    let config = MockConfig {
        seed: Seed::TenK,
        ..MockConfig::default()
    };
    let mut h = Harness::start(config).await;
    h.first_sync().await;
    let chat = h.chat(waha_mock::fixtures::tenk::CHAT_ID);
    let mut seen: Vec<(i64, String)> = Vec::new();
    let mut before = None;
    let last = loop {
        let page = within("a page", h.sync.history_page(chat.clone(), before, 100))
            .await
            .expect("a page");
        assert!(!page.incomplete);
        let Some(oldest) = page.messages.last() else {
            break page;
        };
        before = Some(oldest.message.ts);
        seen.extend(
            page.messages
                .iter()
                .map(|row| (row.message.ts, row.message.id.canonical_string())),
        );
        if page.at_start {
            break page;
        }
    };
    assert!(last.at_start);
    assert_eq!(seen.len(), waha_mock::fixtures::tenk::MESSAGE_COUNT);
    let unique: HashSet<&String> = seen.iter().map(|(_, id)| id).collect();
    assert_eq!(unique.len(), seen.len(), "every message once");
    assert!(
        seen.windows(2).all(|pair| pair[0].0 >= pair[1].0),
        "newest first"
    );
    let session = chat.session.clone();
    let chat_id = chat.chat_id.clone();
    let reached = h
        .store
        .read(move |conn| chats_repo::history_start_reached(conn, &session, &chat_id))
        .await
        .expect("reads");
    assert!(reached);

    // The store answers from now on.
    let asked = h.probe.asked().len();
    let page = h.sync.history_page(chat, None, 100).await.expect("a page");
    assert_eq!(page.messages.len(), 100);
    assert_eq!(h.probe.asked().len(), asked, "nothing more is asked");
}

/// R6: a page asks WAHA from the oldest stored message, inclusive, and
/// drops what it has of that second.
#[tokio::test]
async fn a_history_page_asks_from_the_oldest_stored_message() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let chat = h.chat(ARABIC_CHAT);
    let stored = h.ids(ARABIC_CHAT).await.len();
    let before_all = START_S - 40 * 180;
    let older: Vec<Value> = (1..=4)
        .map(|n| missed(ARABIC_CHAT, &format!("OLD{n}"), before_all - n))
        .collect();
    h.mock
        .store_messages(SESSION, older.clone())
        .expect("stores");
    let asked = h.probe.asked().len();
    let page = h.sync.history_page(chat, None, 40).await.expect("a page");
    let after = h.probe.asked().split_off(asked);
    let [Asked::Chat { query, .. }] = after.as_slice() else {
        panic!("one call: {after:?}");
    };
    assert!(newest_first(query));
    assert_eq!(query.limit, 40);
    assert!(query.timestamp_lte.is_some());
    assert_eq!(page.messages.len(), stored + 4);
    assert!(page.at_start, "WAHA had fewer than 40");
    assert!(full_ids(&older).is_subset(&h.ids(ARABIC_CHAT).await.into_iter().collect()));
}

/// R6, R10: a page of history whose messages land in no row of the chat, as
/// when they name another chat (merged `@lid` history before the pair is
/// known) or have no id that names them, is no progress. WAHA is asked
/// once, and the page says it is incomplete, instead of asking the same
/// query again and again.
#[tokio::test]
async fn a_history_page_that_stores_nothing_in_the_chat_asks_once() {
    /// The id of the `n`th older message.
    type IdOf = fn(i64) -> String;
    const OTHER: &str = "55555550099@c.us";
    let cases: [(&str, IdOf); 2] = [
        ("another chat's ids", |n| {
            format!("false_{OTHER}_ELSEWHERE{n:02}")
        }),
        ("no usable ids", |n| format!("NO ID {n:02}")),
    ];
    for (case, id) in cases {
        let mut h = Harness::start(MockConfig::default()).await;
        h.first_sync().await;
        let chat = h.chat(ARABIC_CHAT);
        let stored = h.ids(ARABIC_CHAT).await;
        let before_all = START_S - 40 * 180;
        // A whole page of them, so WAHA doesn't look done.
        let older: Vec<Value> = (1..=40)
            .map(|n| {
                let mut message = missed(ARABIC_CHAT, "UNUSED", before_all - n);
                message["id"] = json!(id(n));
                message
            })
            .collect();
        h.mock.store_messages(SESSION, older).expect("stores");
        let asked = h.probe.asked().len();

        let page = within(case, h.sync.history_page(chat, None, 40))
            .await
            .expect("a page");

        let after = h.probe.asked().split_off(asked);
        assert_eq!(after.len(), 1, "{case}: {after:?}");
        assert!(page.incomplete, "{case}");
        assert!(!page.at_start, "{case}");
        assert_eq!(page.messages.len(), stored.len(), "{case}");
        assert_eq!(h.ids(ARABIC_CHAT).await, stored, "{case}");
    }
}

/// R10: one history page asks WAHA at most four times, also when each of
/// WAHA's pages adds a little to the chat: here one message in five is
/// filed under it, the rest under another chat.
#[tokio::test]
async fn a_history_page_asks_waha_at_most_four_times() {
    const CHAT: &str = "55555550002@c.us";
    const OTHER: &str = "55555550099@c.us";
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let sparse: Vec<Value> = (0..100)
        .map(|n| {
            let mut message = missed(CHAT, "UNUSED", START_S - 10 * 180 - n);
            let chat = if n % 5 == 0 { CHAT } else { OTHER };
            message["id"] = json!(format!("false_{chat}_SPARSE{n:03}"));
            message
        })
        .collect();
    h.mock.store_messages(SESSION, sparse).expect("stores");
    let asked = h.probe.asked().len();

    let page = within("a page", h.sync.history_page(h.chat(CHAT), None, 10))
        .await
        .expect("a page");

    let after = h.probe.asked().split_off(asked);
    assert_eq!(after.len(), 4, "{after:?}");
    assert!(page.incomplete);
    assert_eq!(page.messages.len(), 5, "two, then one a page");
}

/// AC3 (R7): a chat whose newest 120 messages are missing fetches pages
/// until one reaches the newest stored message.
#[tokio::test]
async fn opening_a_chat_fetches_until_its_pages_overlap_the_cache() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let stored = h.ids(GROUP_CHAT).await.len();
    let newer: Vec<Value> = (0..120)
        .map(|n| missed_in_group(GROUP_CHAT, &format!("HEAD{n:04}"), START_S + n))
        .collect();
    h.mock
        .store_messages(SESSION, newer.clone())
        .expect("stores");
    let asked = h.probe.asked().len();
    h.sync
        .refresh_head(h.chat(GROUP_CHAT))
        .await
        .expect("refreshes");
    let after = h.probe.asked().split_off(asked);
    let offsets: Vec<Option<u32>> = after
        .iter()
        .map(|asked| match asked {
            Asked::Chat { chat, query } if chat == GROUP_CHAT => {
                assert!(newest_first(query));
                assert_eq!(query.limit, 50);
                query.offset
            }
            other => panic!("only the group's pages: {other:?}"),
        })
        .collect();
    assert_eq!(offsets, [None, Some(50), Some(100)]);
    let ids = h.ids(GROUP_CHAT).await;
    assert_eq!(ids.len(), stored + 120);
    assert!(full_ids(&newer).is_subset(&ids.into_iter().collect()));
}

// ---- AC4: resuming (R5) -------------------------------------------------------

/// AC4 (R5): a core stopped in the middle of a gap-fill goes on from the
/// gap cursor when it starts again.
#[tokio::test]
async fn a_gap_fill_stopped_midway_resumes_from_its_cursor() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let missed_now = missed_messages(250, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    let (held, _release) = h.probe.hold(Asked::is_all, 2);
    let started_from = h.state().await.and_then(|state| state.last_event_ts);
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    within("the second page is asked for", held)
        .await
        .expect("held");
    // The first page: the newest message of the first sync again (the
    // bound is inclusive), and 99 of the missed ones.
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(START_S + 98), "the first page is stored");

    let mut h = h.restart().await;
    assert_eq!(
        h.state().await.and_then(|state| state.gap_fill_cursor),
        cursor
    );
    let server = h.server();
    h.sync
        .on_output(server, &WsOutput::Signal(WsSignal::Connected { server }))
        .await;
    h.sync.on_resynced(server).await;
    h.until(SyncPhase::GapFill).await;
    h.until(SyncPhase::Live).await;
    let asked = h.probe.asked();
    assert_eq!(
        asked.first(),
        Some(&Asked::All {
            gte: START_S + 98,
            limit: 100,
            offset: 0
        }),
        "from the cursor, not from {started_from:?}"
    );
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None);
    assert_eq!(state.last_event_ts, Some(START_S + 249));
}

// ---- AC5: progress and unavailable sessions (R1, R8, R9) -----------------------

/// AC5 (R1, R8): the progress of a first sync and a gap-fill, when each
/// call takes 100 ms: every phase change, and within a phase at most one
/// event every 250 ms.
#[tokio::test]
async fn the_progress_of_one_run() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.probe.set_tick(Duration::from_millis(100));
    let mut seen = h.first_sync().await;
    h.mock
        .store_messages(SESSION, missed_messages(250, START_S))
        .expect("stores");
    seen.extend(h.reconnect().await);
    let lines: Vec<String> = seen
        .iter()
        .map(|(phase, done, total)| format!("{phase:?} {done}/{total}"))
        .collect();
    insta::assert_snapshot!("progress_of_one_run", lines.join("\n"));
}

/// AC5 (R9): a session that can't serve chats is `Unavailable`, and sync
/// asks its server nothing: not for its history either.
#[tokio::test]
async fn a_session_that_cant_serve_chats_is_unavailable_and_asks_nothing() {
    let noweb = MockConfig {
        engine: MockEngine::Noweb,
        ..MockConfig::default()
    };
    let cases = [
        (noweb, json!({ "debug": false }), Unavailable::NowebStore),
        (
            MockConfig::default(),
            json!({ "gows": { "storage": { "messages": false } } }),
            Unavailable::GowsStorage,
        ),
        (
            MockConfig::default(),
            json!({ "gows": { "storage": { "chats": false, "messages": null } } }),
            Unavailable::GowsStorage,
        ),
    ];
    for (config, session_config, reason) in cases {
        let mut h = Harness::with_session_config(config, session_config).await;
        h.sync.on_resynced(h.server()).await;
        h.until(SyncPhase::Unavailable(reason.clone())).await;
        let page = h
            .sync
            .history_page(h.chat(ENGLISH_CHAT), None, 50)
            .await
            .expect("a page");
        assert!(page.incomplete && page.messages.is_empty(), "{reason:?}");
        let refreshed = h.sync.refresh_head(h.chat(ENGLISH_CHAT)).await;
        assert!(
            matches!(&refreshed, Err(SyncError::Unavailable(why)) if *why == reason),
            "{refreshed:?}"
        );
        assert_eq!(h.probe.asked(), [], "{reason:?}");
        assert_eq!(h.requests("/chats").len(), 0, "{reason:?}");
        assert_eq!(h.state().await, None);
    }
}

/// R9: what the capability registry learned counts too.
#[tokio::test]
async fn a_session_whose_server_has_no_chats_api_is_unavailable() {
    let mut h = Harness::start(MockConfig::default()).await;
    let row = {
        let server = h.server();
        h.store
            .read(move |conn| servers_repo::get(conn, server))
            .await
            .expect("reads")
            .expect("stored")
    };
    h.caps
        .learn(
            &MemoryLearnedStore::default(),
            &ServerFacts::of(&row),
            Action::ChatsApi,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
    h.sync.on_resynced(h.server()).await;
    let reason = Unavailable::Capability(Reason::LearnedUnsupported);
    h.until(SyncPhase::Unavailable(reason)).await;
    assert_eq!(h.probe.asked(), []);
}

/// R9: which config turns a session's store off. NOWEB's store is off unless
/// it is `true`; a GOWS storage flag is on unless it is `false`.
#[test]
fn the_storage_flags_of_a_session_config() {
    let off = |engine, config: Value| storage_off(engine, Some(&config.to_string()));
    let store = |enabled: Value| json!({ "noweb": { "store": { "enabled": enabled } } });
    assert_eq!(off(Engine::Noweb, store(json!(true))), None);
    for enabled in [json!(false), json!(null), json!("true")] {
        assert_eq!(
            off(Engine::Noweb, store(enabled)),
            Some(Unavailable::NowebStore)
        );
    }
    assert_eq!(off(Engine::Noweb, json!({})), Some(Unavailable::NowebStore));
    assert_eq!(
        storage_off(Engine::Noweb, None),
        Some(Unavailable::NowebStore)
    );

    let storage = |flags: Value| json!({ "gows": { "storage": flags } });
    for flags in [
        json!({}),
        json!({ "chats": true, "messages": null }),
        json!({ "contacts": false, "groups": false }),
    ] {
        assert_eq!(off(Engine::Gows, storage(flags.clone())), None, "{flags}");
    }
    for flags in [json!({ "chats": false }), json!({ "messages": false })] {
        assert_eq!(
            off(Engine::Gows, storage(flags.clone())),
            Some(Unavailable::GowsStorage),
            "{flags}"
        );
    }
    assert_eq!(storage_off(Engine::Gows, None), None);
    let both = json!({ "noweb": { "store": { "enabled": false } }, "gows": { "storage": { "chats": false } } });
    for engine in [Engine::Webjs, Engine::Wpp, Engine::Unknown] {
        assert_eq!(off(engine, both.clone()), None, "{engine:?}");
    }
}

/// R4: an overview row's `lastMessage.timestamp` is seconds, and a fraction
/// rounds down, as a message's own does.
#[test]
fn a_last_message_time_in_seconds() {
    assert_eq!(seconds(&json!(1_767_225_600)), Some(1_767_225_600));
    assert_eq!(seconds(&json!(1_767_225_600.9)), Some(1_767_225_600));
    assert_eq!(seconds(&json!("1767225600")), None);
    assert_eq!(seconds(&Value::Null), None);
}

// ---- AC6: no polling (R10) ----------------------------------------------------

/// AC6 (R10): once live, ten minutes without events ask WAHA nothing.
#[tokio::test]
async fn ten_quiet_minutes_ask_nothing() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let (asked, requests) = (h.probe.asked().len(), h.mock.requests().len());
    tokio::time::pause();
    for _ in 0..600 {
        tokio::time::advance(Duration::from_secs(1)).await;
        tokio::task::yield_now().await;
    }
    tokio::time::resume();
    assert_eq!(h.probe.asked().len(), asked);
    assert_eq!(h.mock.requests().len(), requests);
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
}

// ---- R5: the last event time ---------------------------------------------------

/// R5: what the socket and gap-fills bring raises `last_event_ts`; history
/// doesn't, nor does a session whose first sync isn't done.
#[tokio::test]
async fn only_live_and_gap_fill_messages_move_the_last_event_time() {
    let mut h = Harness::start(MockConfig::default()).await;
    let message = |id: &str, at: i64| -> WaMessage {
        serde_json::from_value(missed(ENGLISH_CHAT, id, at)).expect("a message")
    };
    h.ingest
        .page(
            h.session.clone(),
            Engine::Gows,
            Origin::GapFill,
            vec![message("EARLY", START_S + 50)],
        )
        .await
        .expect("stores");
    assert_eq!(h.state().await, None, "no row before the first sync");
    h.first_sync().await;
    let synced = h.state().await.and_then(|state| state.last_event_ts);
    assert_eq!(synced, Some(START_S + 50), "the newest stored message");
    for (origin, at) in [
        (Origin::History, START_S + 500),
        (Origin::Initial, START_S + 600),
    ] {
        h.ingest
            .page(
                h.session.clone(),
                Engine::Gows,
                origin,
                vec![message(&format!("{origin:?}"), at)],
            )
            .await
            .expect("stores");
    }
    assert_eq!(
        h.state().await.and_then(|state| state.last_event_ts),
        synced
    );
    h.ingest
        .page(
            h.session.clone(),
            Engine::Gows,
            Origin::GapFill,
            vec![message("GAP", START_S + 700)],
        )
        .await
        .expect("stores");
    assert_eq!(
        h.state().await.and_then(|state| state.last_event_ts),
        Some(START_S + 700)
    );
}

// ---- The whole core -----------------------------------------------------------

mod app {
    use super::*;
    use crate::app::{App, Keys};
    use crate::servers::AddServer;

    /// AC2 (R4, R5) in the running core: after a drop, the 250 messages the
    /// socket missed come in one paged query of every chat, each once, and
    /// `last_event_ts` moves to the newest. What the socket brings after it
    /// moves it too.
    #[tokio::test]
    async fn on_gows_a_reconnect_fills_the_gap_in_one_paged_query() {
        let mock = MockServer::start(MockConfig::default())
            .await
            .expect("the mock starts");
        let dir = TempDir::new();
        let (app, mut events) = App::start(&dir.0, Keys::in_memory()).await.expect("starts");
        let add = AddServer::new(
            "req-1".to_owned(),
            None,
            mock.base_url().to_owned(),
            DEFAULT_API_KEY.to_owned(),
            None,
        );
        let server = within("the add", app.servers().add(add, |_, _| {}))
            .await
            .expect("adds");
        let session = SessionKey {
            server: server.id,
            name: SESSION.to_owned(),
        };
        let mut phases = async |until: SyncPhase| {
            within(&format!("{until:?}"), async {
                loop {
                    if let Some(UiEvent::SyncProgress {
                        session: s, phase, ..
                    }) = events.recv().await
                        && s == session
                        && phase == until
                    {
                        return;
                    }
                }
            })
            .await;
        };
        phases(SyncPhase::Live).await;
        let state = |dir: &TempDir| {
            let conn = rusqlite::Connection::open(dir.0.join(switchloft_store::STORE_FILE_NAME))
                .expect("opens");
            conn.query_row(
                "SELECT last_event_ts, gap_fill_cursor FROM sync_state",
                [],
                |row| Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .expect("a row")
        };
        let (synced, _) = state(&dir);
        let synced = synced.expect("a last event");

        let missed_now = missed_messages(250, START_S);
        mock.store_messages(SESSION, missed_now.clone())
            .expect("stores");
        let before = mock.requests().len();
        mock.drop_sockets();
        phases(SyncPhase::GapFill).await;
        phases(SyncPhase::Live).await;

        let all: Vec<BTreeMap<String, String>> = mock.requests()[before..]
            .iter()
            .filter(|record| record.path == format!("/api/{SESSION}/chats/all/messages"))
            .map(|record| record.query.iter().cloned().collect())
            .collect();
        let offsets: Vec<&str> = all.iter().map(|query| query["offset"].as_str()).collect();
        assert_eq!(offsets[..4], ["0", "100", "200", "300"]);
        for query in &all[..4] {
            assert_eq!(query["filter.timestamp.gte"], synced.to_string());
            assert_eq!(query["sortOrder"], "asc");
            assert_eq!(query["limit"], "100");
            assert_eq!(query["downloadMedia"], "false");
            assert_eq!(query["merge"], "true");
        }
        let conn = rusqlite::Connection::open(dir.0.join(switchloft_store::STORE_FILE_NAME))
            .expect("opens");
        let ids = full_ids(&missed_now);
        let mut stored = 0;
        for id in &ids {
            let count: i64 = conn
                .query_row(
                    "SELECT count(*) FROM messages WHERE msg_id = ?1",
                    [id],
                    |row| row.get(0),
                )
                .expect("counts");
            stored += count;
        }
        assert_eq!(stored, 250, "each once");
        assert_eq!(state(&dir), (Some(START_S + 249), None));

        let live = missed(ENGLISH_CHAT, "LIVE", START_S + 400);
        mock.emit(SESSION, "message.any", live).expect("emits");
        within("the live message", async {
            loop {
                if let Some(UiEvent::MessagesUpsert { messages }) = events.recv().await
                    && messages.iter().any(|row| row.message.ts == START_S + 400)
                {
                    return;
                }
            }
        })
        .await;
        assert_eq!(state(&dir), (Some(START_S + 400), None));
        drop(app);
    }
}
