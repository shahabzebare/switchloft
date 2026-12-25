//! The sync engine against `waha-mock`, a real `store.db` and ingest (spec
//! M3-06, test plan). Nothing sleeps. The engine asks the mock through a
//! probe that records each call, can hold one, and moves the engine's clock,
//! so progress is timed the same on every run. The tests of the whole core
//! are at the end.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};
use switchloft_store::Store;
use switchloft_store::repo::MAX_PAGE_LIMIT;
use switchloft_store::repo::accounts;
use switchloft_store::repo::chats::{self as chats_repo, ChatFilter};
use switchloft_store::repo::messages;
use switchloft_store::repo::servers as servers_repo;
use switchloft_store::repo::sessions as sessions_repo;
use switchloft_store::repo::sync_state;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::timeout;
use waha_api::{
    ApiKey, ClientConfig, MessagesQuery, RateLimit, RetryPolicy, SortOrder, Url, WahaClient,
};
use waha_mock::Fault;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, ME, SESSION};
use waha_mock::{
    CLOCK_START_MS, DEFAULT_API_KEY, Engine as MockEngine, MockConfig, MockHandle, MockServer, Seed,
};
use waha_types::{MessageId, SessionStatusBody, Tier, WaMessage, WahaVersion};

use super::*;
use crate::app::WindowState;
use crate::caps::{Learned, MemoryLearnedStore};
use crate::normalize::Normalizer;
use crate::sync::gapfill::{CROWDED_CALLS, Tally};
use crate::sync::history::{MAX_CROWDED_FETCHES, MAX_FETCHES};
use crate::sync::remote::Call;
use crate::test_log::{capture_log, captured_log};
use crate::unread::ChatCounters;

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

    /// Sync never marks a chat read: the inbox does (spec M3-08).
    fn read_chat(&self, session: &SessionKey, chat: &ChatId) -> Call<()> {
        let (client, name, chat) = (self.client.clone(), session.name.clone(), chat.clone());
        Box::pin(async move {
            client.read_chat(&name, &chat, None, None).await?;
            Ok(())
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
    changes: Changes,
    ingest: Ingest,
    sync: SyncEngine,
    events: mpsc::Receiver<UiEvent>,
    /// The size of each [`UiEvent::MessagesUpsert`] the session's events
    /// brought so far: one per batch of ingest.
    batches: Vec<usize>,
    /// Each of the session's chats a [`UiEvent::ChatsUpsert`] told so far,
    /// with its unread messages.
    chats_told: Vec<(String, u32)>,
    /// The unread messages of each [`UiEvent::SessionUpsert`] of the session
    /// told so far.
    unread_told: Vec<u32>,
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
        // As in the app: what the UI hears was removed stops its sync.
        let engine = Arc::new(OnceLock::new());
        let changes = Changes::watched(store.clone(), sender, forget_removed(Arc::clone(&engine)));
        let normalizer = Normalizer::with_changes(changes.clone());
        // As in the app: the unread counters (spec M3-07), with no chat in
        // view, and the last event time.
        let counters = ChatCounters::new(watch::channel(WindowState::default()).1);
        let hooks: Vec<Arc<dyn TxHook>> = vec![Arc::new(counters), Arc::new(LastEventTs)];
        let ingest = Ingest::start_with(
            changes.clone(),
            normalizer,
            hooks,
            None,
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let sync = SyncEngine::start(
            changes.clone(),
            ingest.clone(),
            Arc::clone(&caps),
            Arc::clone(&probe) as Arc<dyn Remote>,
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let _ = engine.set(sync.downgrade());
        Self {
            mock,
            store,
            session,
            caps,
            changes,
            ingest,
            sync,
            events,
            batches: Vec::new(),
            chats_told: Vec::new(),
            unread_told: Vec::new(),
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
                self.note(&event);
                if let UiEvent::SyncProgress {
                    session,
                    chat: None,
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

    /// Notes the size of a batch of the session's messages, the session's
    /// chats told with their unread, and its unread totals.
    fn note(&mut self, event: &UiEvent) {
        match event {
            UiEvent::MessagesUpsert { messages }
                if messages
                    .iter()
                    .any(|row| row.message.session == self.session) =>
            {
                self.batches.push(messages.len());
            }
            UiEvent::ChatsUpsert { chats } => {
                let told = chats
                    .iter()
                    .filter(|row| row.chat.session == self.session)
                    .map(|row| (row.chat.chat_id.to_string(), row.chat.unread));
                self.chats_told.extend(told);
            }
            UiEvent::SessionUpsert { session } if session.key == self.session => {
                self.unread_told.push(session.unread.messages);
            }
            _ => {}
        }
    }

    /// Every event told so far, without waiting: the sizes of the batches
    /// noted since the last call, and every progress event as `(phase,
    /// done, total)`.
    fn drain(&mut self) -> (Vec<usize>, Vec<(SyncPhase, u32, u32)>) {
        let mut progress = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            self.note(&event);
            if let UiEvent::SyncProgress {
                session,
                chat: None,
                phase,
                done,
                total,
            } = event
                && session == self.session
            {
                progress.push((phase, done, total));
            }
        }
        (std::mem::take(&mut self.batches), progress)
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

    /// The stored message `bare` of `chat`.
    async fn stored_row(&self, chat: &str, bare: &str) -> StoredMessage {
        let id = MessageId::parse(&format!("false_{chat}_{bare}")).expect("an id");
        let session = self.session.clone();
        self.store
            .read(move |conn| messages::get(conn, &session, &id))
            .await
            .expect("reads")
            .expect("stored")
    }

    /// The stored full ids of the chat's messages, newest first.
    async fn ids(&self, chat: &str) -> Vec<String> {
        let chat = self.chat(chat);
        self.store
            .read(move |conn| {
                let mut ids = Vec::new();
                let mut before = None;
                loop {
                    let rows =
                        messages::older_than(conn, &chat.session, &chat.chat_id, before, 500)?;
                    let Some(last) = rows.last() else {
                        return Ok(ids);
                    };
                    before = Some(cursor_of(last));
                    ids.extend(rows.iter().map(|row| row.message.id.canonical_string()));
                }
            })
            .await
            .expect("reads")
    }

    /// Queues `message` as the session's socket brings it: `message.any`.
    async fn live(&self, message: &Value) {
        let payload: WaMessage = serde_json::from_value(message.clone()).expect("a message");
        let envelope = waha_ws::Envelope {
            id: "evt_01kdvdpqwrhfh8nqntnn13rf98".to_owned(),
            timestamp: CLOCK_START_MS,
            event: "message.any".to_owned(),
            session: SESSION.to_owned(),
            metadata: None,
            me: None,
            engine: Some(Engine::Gows),
            environment: None,
            payload: Event::MessageAny(Box::new(payload)),
        };
        self.ingest.event(self.server(), envelope).await;
    }

    /// Waits until everything queued for ingest so far is committed: an
    /// empty page goes after it.
    async fn settle(&self) {
        let page = self.ingest.page(
            self.session.clone(),
            Engine::Gows,
            Origin::History,
            Vec::new(),
        );
        within("the empty page", page).await.expect("stores");
    }

    /// The chat's unread messages: 0 when it isn't stored.
    async fn unread(&self, chat: &str) -> u32 {
        let chat = self.chat(chat);
        let row = self
            .store
            .read(move |conn| chats_repo::get(conn, &chat.session, &chat.chat_id))
            .await
            .expect("reads");
        row.map_or(0, |row| row.chat.unread)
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

/// Where the page after the one that ends with `row` starts.
fn cursor_of(row: &StoredMessage) -> MessageCursor {
    MessageCursor {
        ts: row.message.ts,
        pk: row.pk,
    }
}

/// A `session.status` event that says the session is `WORKING`.
fn working() -> WsOutput {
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
    WsOutput::Event(Box::new(envelope))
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
        before = Some(cursor_of(oldest));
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
/// filed under it, the rest under another chat. The page that cap ends
/// leaves out the oldest stored message, as WAHA may have more of its
/// second (spec M3-06d, R1): the next page starts with it.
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
    assert_eq!(
        page.messages.len(),
        4,
        "two, then one a page, less the oldest"
    );
    let oldest = page.messages.last().map(cursor_of);
    let next = within(
        "the next page",
        h.sync.history_page(h.chat(CHAT), oldest, 10),
    )
    .await
    .expect("a page");
    let first = next.messages.first().map(|row| row.message.ts);
    assert_eq!(
        first,
        Some(START_S - 10 * 180 - 20),
        "the oldest stored message"
    );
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
    // AC3 (spec M3-06b, R3): each phase's last event says it is done, also
    // inside the 250 ms after the one before.
    for run in seen.chunk_by(|a, b| a.0 == b.0) {
        let (phase, done, total) = run.last().expect("a run has events");
        if *phase != SyncPhase::Live {
            assert_eq!(done, total, "{phase:?}: {run:?}");
        }
    }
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

// ---- M3-07b: a message that comes during the first sync ------------------------

/// Spec M3-07b, AC1 (R1, R2): the first sync stores a message of its first
/// chat, and the message's socket copy comes while the second chat is
/// fetched. The page counts nothing; the copy counts the message once, and
/// so it stays once the session is live. A message of the second chat whose
/// socket copy comes only after the first sync ended counts nothing: the
/// first sync's end forgot what it held back.
#[tokio::test]
async fn a_message_on_the_socket_during_the_first_sync_counts_once() {
    let mut h = Harness::start(MockConfig::default()).await;
    let earlier = missed(ENGLISH_CHAT, "EARLIER", START_S + 10);
    let during = missed(NEW_CHAT, "DURING", START_S + 20);
    h.mock
        .store_messages(SESSION, vec![earlier.clone(), during.clone()])
        .expect("stores");
    let (held, release) = h.probe.hold(Asked::is_chat, 2);
    h.sync.on_resynced(h.server()).await;
    within("the second chat is asked for", held)
        .await
        .expect("held");
    // The premise: the page stored the message before its socket copy came.
    assert_eq!(h.message_count(), 1, "the first chat's page is stored");
    assert_eq!(h.unread(NEW_CHAT).await, 0, "the first sync's page");

    h.live(&during).await;
    release.notify_one();
    h.until(SyncPhase::Live).await;
    let chats: Vec<String> = h
        .probe
        .asked()
        .into_iter()
        .filter_map(|asked| match asked {
            Asked::Chat { chat, .. } => Some(chat),
            _ => None,
        })
        .take(2)
        .collect();
    assert_eq!(chats, [NEW_CHAT, ENGLISH_CHAT], "the newest chats first");
    assert_eq!(h.unread(NEW_CHAT).await, 1, "its socket copy");

    h.live(&earlier).await;
    h.live(&during).await;
    h.settle().await;
    assert_eq!(h.unread(ENGLISH_CHAT).await, 0, "after the first sync");
    assert_eq!(h.unread(NEW_CHAT).await, 1, "counted once");
}

/// Spec M3-07b, AC2 (R1, R3): the socket copy of a message comes before the
/// first sync fetches its chat. The copy counts it as new, and the page's
/// copy after it is a duplicate. A second socket copy that comes while the
/// first sync still runs (the next chat's fetch is held, so its marks are
/// still kept) is a duplicate too, and the count stays 1 once the session
/// is live.
#[tokio::test]
async fn a_message_on_the_socket_before_its_first_sync_page_counts_once() {
    let mut h = Harness::start(MockConfig::default()).await;
    let during = missed(NEW_CHAT, "DURING", START_S + 20);
    h.mock
        .store_messages(SESSION, vec![during.clone()])
        .expect("stores");
    let (held, release) = h.probe.hold(Asked::is_chat, 1);
    h.sync.on_resynced(h.server()).await;
    within("the first chat is asked for", held)
        .await
        .expect("held");
    // The premise: no page stored it yet.
    assert_eq!(h.message_count(), 0, "no page is stored");

    h.live(&during).await;
    h.settle().await;
    assert_eq!(h.unread(NEW_CHAT).await, 1, "its socket copy");
    // Hold the next chat, so the first sync still runs after the page.
    let (next, go_on) = h.probe.hold(Asked::is_chat, 1);
    release.notify_one();
    within("the next chat is asked for", next)
        .await
        .expect("held");
    // The raw path has the chat id's `@` encoded: match on its number.
    let number = NEW_CHAT.trim_end_matches("@c.us");
    let pages: Vec<Option<u16>> = h
        .mock
        .requests()
        .into_iter()
        .filter(|record| {
            record.method == "GET"
                && record
                    .path
                    .ends_with(&format!("/chats/{number}%40c.us/messages"))
        })
        .map(|record| record.status)
        .collect();
    assert_eq!(pages, [Some(200)], "the first sync fetched its chat");
    assert_eq!(h.unread(NEW_CHAT).await, 1, "the page's copy");

    h.live(&during).await;
    h.settle().await;
    assert_eq!(
        h.unread(NEW_CHAT).await,
        1,
        "a second socket copy, during it"
    );
    go_on.notify_one();
    h.until(SyncPhase::Live).await;
    assert_eq!(h.unread(NEW_CHAT).await, 1, "once the session is live");
}

/// Spec M3-07b, R1 (#231, deviation 2: the first sync runs until the session
/// has a `sync_state` row): a first sync that fails partway keeps the marks
/// of what it stored. A socket copy that comes before the retry counts the
/// message once; a second one, the retry's page copy and a socket copy after
/// the retry count nothing.
#[tokio::test]
async fn a_mark_outlives_a_first_sync_that_fails_partway() {
    let mut h = Harness::start(MockConfig::default()).await;
    let during = missed(NEW_CHAT, "DURING", START_S + 20);
    h.mock
        .store_messages(SESSION, vec![during.clone()])
        .expect("stores");
    let (held, release) = h.probe.hold(Asked::is_chat, 2);
    h.sync.on_resynced(h.server()).await;
    within("the second chat is asked for", held)
        .await
        .expect("held");
    assert_eq!(h.message_count(), 1, "the first chat's page is stored");
    assert_eq!(h.ids(NEW_CHAT).await.len(), 1, "the new chat's page");
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");
    release.notify_one();
    h.until(SyncPhase::Idle).await;
    assert_eq!(h.state().await, None, "not synced");
    assert_eq!(h.unread(NEW_CHAT).await, 0, "the failed first sync's page");

    h.live(&during).await;
    h.settle().await;
    assert_eq!(
        h.unread(NEW_CHAT).await,
        1,
        "its socket copy, before the retry"
    );
    h.live(&during).await;
    h.settle().await;
    assert_eq!(
        h.unread(NEW_CHAT).await,
        1,
        "a second socket copy, before the retry"
    );

    h.sync.on_resynced(h.server()).await;
    h.until(SyncPhase::Initial).await;
    h.until(SyncPhase::Live).await;
    assert!(h.state().await.is_some(), "synced");
    assert_eq!(h.unread(NEW_CHAT).await, 1, "the retry's page copy");
    h.live(&during).await;
    h.settle().await;
    assert_eq!(h.unread(NEW_CHAT).await, 1, "counted once");
}

// ---- M3-07c: what waits in ingest when the first sync ends ----------------------

/// Spec M3-07c, AC1 (R1, R2): the first sync's pages stored a message, and
/// marked it for its socket copy. The copy reaches ingest after the last
/// page's batch was cut, and waits there, held, until the first sync ends.
/// Ingest received it before the end, so it counts the message
/// once, and the UI hears of the chat and the session's totals with it.
/// (Before M3-07c the end was written past the held copy; now it is queued
/// behind it, which lets the hold go.) AC2: a socket copy that reaches ingest
/// after the end counts nothing.
#[tokio::test]
async fn a_socket_copy_waiting_in_ingest_when_the_first_sync_ends_counts_once() {
    let mut h = Harness::start(MockConfig::default()).await;
    let earlier = missed(ENGLISH_CHAT, "EARLIER", START_S + 10);
    let during = missed(NEW_CHAT, "DURING", START_S + 20);
    h.mock
        .store_messages(SESSION, vec![earlier.clone(), during.clone()])
        .expect("stores");
    let (paused, is_paused) = oneshot::channel();
    let go_on = Arc::new(Notify::new());
    let wait = Arc::clone(&go_on);
    h.sync.pause_before_end(async move {
        let _ = paused.send(());
        wait.notified().await;
    });
    h.sync.on_resynced(h.server()).await;
    within("the last page is stored", is_paused)
        .await
        .expect("paused");
    // The premise: a page stored the message without counting it, and the
    // end isn't written yet.
    let stored: BTreeSet<String> = h.ids(NEW_CHAT).await.into_iter().collect();
    let during_id = full_ids(std::slice::from_ref(&during));
    assert!(during_id.is_subset(&stored), "{stored:?}");
    assert_eq!(h.unread(NEW_CHAT).await, 0, "the first sync's page");
    assert_eq!(h.state().await, None, "the end isn't written yet");

    let (held, release) = h.ingest.hold_next_batch();
    h.live(&during).await;
    within("the socket copy waits in ingest", held)
        .await
        .expect("held");
    h.drain();
    h.chats_told.clear();
    h.unread_told.clear();
    go_on.notify_one();
    h.until(SyncPhase::Live).await;
    let _ = release.send(());
    h.settle().await;

    assert_eq!(h.unread(NEW_CHAT).await, 1, "it came before the end");
    h.drain();
    assert!(
        h.chats_told.contains(&(NEW_CHAT.to_owned(), 1)),
        "{:?}",
        h.chats_told
    );
    assert!(h.unread_told.contains(&1), "{:?}", h.unread_told);

    h.live(&earlier).await;
    h.live(&during).await;
    h.settle().await;
    assert_eq!(h.unread(ENGLISH_CHAT).await, 0, "after the end");
    assert_eq!(h.unread(NEW_CHAT).await, 1, "counted once");
}

/// Spec M3-07c, R2, with spec M2-03b: a session that its server deleted
/// while its first sync ran gets no `sync_state` row when the first sync
/// ends. The end goes through ingest, which leaves out what comes for a
/// deleted session, as the end's own check did before: a skip, not a
/// failure. The session goes `Idle`.
#[tokio::test]
async fn a_first_sync_whose_session_was_deleted_meanwhile_writes_no_end() {
    capture_log();
    let mut h = Harness::start(MockConfig::default()).await;
    let (paused, is_paused) = oneshot::channel();
    let go_on = Arc::new(Notify::new());
    let wait = Arc::clone(&go_on);
    h.sync.pause_before_end(async move {
        let _ = paused.send(());
        wait.notified().await;
    });
    h.sync.on_resynced(h.server()).await;
    within("the last page is stored", is_paused)
        .await
        .expect("paused");
    let key = h.session.clone();
    h.changes
        .write(move |conn| {
            sessions_repo::mark_deleted(conn, &key, CLOCK_START_MS)?;
            Ok(((), Vec::new()))
        })
        .await
        .expect("marks it deleted");

    go_on.notify_one();
    h.until(SyncPhase::Idle).await;

    assert_eq!(h.state().await, None, "no end is written");
    // A failed step logs after `Idle`: wait for the step to end. The test's
    // runtime is current-thread, so the engine's task logs on this thread;
    // the store's writer, where ingest skips the write, doesn't.
    within("the step ends", h.sync.settle()).await;
    let log = captured_log();
    assert!(!log.contains("a sync step failed"), "{log}");
}

// ---- M3-06b: page caps (R1) ----------------------------------------------------

/// `count` messages in the group, one a second from `from`, newest last.
fn in_group(count: i64, from: i64, tag: &str) -> Vec<Value> {
    (0..count)
        .map(|n| missed_in_group(GROUP_CHAT, &format!("{tag}{n:04}"), from + n))
        .collect()
}

/// The offsets of the chat's pages asked for, each of 50, newest first.
fn chat_offsets(asked: &[Asked], of: &str) -> Vec<Option<u32>> {
    asked
        .iter()
        .filter_map(|asked| match asked {
            Asked::Chat { chat, query } if chat == of => {
                assert_eq!(query.limit, 50, "{query:?}");
                assert!(newest_first(query), "{query:?}");
                Some(query.offset)
            }
            _ => None,
        })
        .collect()
}

/// The offsets of `pages` pages of 50 from `first`.
fn offsets_from(first: u32, pages: u32) -> Vec<Option<u32>> {
    (0..pages)
        .map(|page| {
            let offset = first + page * 50;
            (offset > 0).then_some(offset)
        })
        .collect()
}

/// AC1 (R1): a chat 620 messages behind is 13 pages. One `refresh_head`
/// asks for 10 of them, stores each in a batch of its own, and says there
/// is more; the next call goes on at the 11th page and reaches the stored
/// messages.
#[tokio::test]
async fn refresh_head_stops_at_its_page_cap_and_the_next_call_goes_on() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let stored = h.ids(GROUP_CHAT).await.len();
    let newer = in_group(620, START_S, "HEAD");
    h.mock
        .store_messages(SESSION, newer.clone())
        .expect("stores");
    h.drain();

    let asked = h.probe.asked().len();
    let more = h
        .sync
        .refresh_head(h.chat(GROUP_CHAT))
        .await
        .expect("refreshes");
    assert!(more, "it stopped at the cap");
    let first = h.probe.asked().split_off(asked);
    assert_eq!(first.len(), 10, "{first:?}");
    assert_eq!(chat_offsets(&first, GROUP_CHAT), offsets_from(0, 10));
    let (batches, _) = h.drain();
    assert_eq!(batches, [50; 10], "each page its own batch");
    assert_eq!(h.ids(GROUP_CHAT).await.len(), stored + 500);

    let asked = h.probe.asked().len();
    let more = h
        .sync
        .refresh_head(h.chat(GROUP_CHAT))
        .await
        .expect("refreshes");
    assert!(!more, "it reached the stored messages");
    let second = h.probe.asked().split_off(asked);
    assert_eq!(chat_offsets(&second, GROUP_CHAT), offsets_from(500, 3));
    let (batches, _) = h.drain();
    assert!(batches.iter().all(|size| *size <= 50), "{batches:?}");
    let ids = h.ids(GROUP_CHAT).await;
    assert_eq!(ids.len(), stored + 620);
    assert!(full_ids(&newer).is_subset(&ids.into_iter().collect()));

    // Done: the next call starts from the newest page again.
    let asked = h.probe.asked().len();
    let more = h
        .sync
        .refresh_head(h.chat(GROUP_CHAT))
        .await
        .expect("refreshes");
    assert!(!more);
    let third = h.probe.asked().split_off(asked);
    assert_eq!(chat_offsets(&third, GROUP_CHAT), [None]);
}

/// A head refresh of the group, on a task of its own.
fn refresh_group(h: &Harness) -> tokio::task::JoinHandle<Result<bool, SyncError>> {
    let (sync, chat) = (h.sync.clone(), h.chat(GROUP_CHAT));
    tokio::spawn(async move { sync.refresh_head(chat).await })
}

/// R1: a head refresh that is cancelled while it waits for its third page
/// leaves where it stopped. The next call goes on at that page and reaches
/// the stored messages: no hole is left between the two pages it stored
/// and the older ones.
#[tokio::test]
async fn a_cancelled_head_refresh_goes_on_where_it_stopped() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let stored = h.ids(GROUP_CHAT).await.len();
    let newer = in_group(170, START_S, "HEAD");
    h.mock
        .store_messages(SESSION, newer.clone())
        .expect("stores");
    let (held, _release) = h.probe.hold(Asked::is_chat, 3);
    let call = refresh_group(&h);
    within("the third page is asked for", held)
        .await
        .expect("held");
    call.abort();
    let ended = within("the call ends", call).await;
    assert!(ended.is_err_and(|error| error.is_cancelled()));
    assert_eq!(h.ids(GROUP_CHAT).await.len(), stored + 100, "two pages");

    let asked = h.probe.asked().len();
    let more = within("the next call", h.sync.refresh_head(h.chat(GROUP_CHAT)))
        .await
        .expect("refreshes");

    assert!(!more, "it reached the stored messages");
    let after = h.probe.asked().split_off(asked);
    assert_eq!(chat_offsets(&after, GROUP_CHAT), offsets_from(100, 2));
    let ids = h.ids(GROUP_CHAT).await;
    assert_eq!(ids.len(), stored + 170);
    assert!(full_ids(&newer).is_subset(&ids.into_iter().collect()));
}

/// R1: where a head refresh stopped outlives the app. The first call fails
/// on its second page, and the app starts again: the next call goes on at
/// that page and stops at its cap. After another start, the call after it
/// goes on from there and reaches the stored messages.
#[tokio::test]
async fn a_head_refresh_cut_short_goes_on_after_a_restart() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let stored = h.ids(GROUP_CHAT).await.len();
    let newer = in_group(620, START_S, "HEAD");
    h.mock
        .store_messages(SESSION, newer.clone())
        .expect("stores");
    let (held, release) = h.probe.hold(Asked::is_chat, 2);
    let call = refresh_group(&h);
    within("the second page is asked for", held)
        .await
        .expect("held");
    h.mock
        .fault(
            "/api/{session}/chats/{chat}/messages",
            Fault::status(500).times(1),
        )
        .expect("faults");
    release.notify_one();
    let failed = within("the call ends", call).await.expect("joins");
    assert!(failed.is_err(), "{failed:?}");
    assert_eq!(h.ids(GROUP_CHAT).await.len(), stored + 50, "one page");

    let h = h.restart().await;
    let more = within("a call", h.sync.refresh_head(h.chat(GROUP_CHAT)))
        .await
        .expect("refreshes");
    assert!(more, "it stopped at the cap");
    let asked = h.probe.asked();
    assert_eq!(chat_offsets(&asked, GROUP_CHAT), offsets_from(50, 10));

    let h = h.restart().await;
    let more = within("a call", h.sync.refresh_head(h.chat(GROUP_CHAT)))
        .await
        .expect("refreshes");
    assert!(!more, "it reached the stored messages");
    let asked = h.probe.asked();
    assert_eq!(chat_offsets(&asked, GROUP_CHAT), offsets_from(550, 2));
    let ids = h.ids(GROUP_CHAT).await;
    assert_eq!(ids.len(), stored + 620);
    assert!(full_ids(&newer).is_subset(&ids.into_iter().collect()));
}

/// AC1 (R1): a gap-fill's `newest_since` stops after 10 pages of a chat,
/// each stored in a batch of its own, and the next call goes on at the
/// offset where it stopped, until a page is short.
#[tokio::test]
async fn newest_since_stops_at_its_page_cap_and_the_next_call_goes_on() {
    let config = MockConfig {
        engine: MockEngine::Webjs,
        ..MockConfig::default()
    };
    let mut h = Harness::start(config).await;
    h.first_sync().await;
    let missed_now: Vec<Value> = (0..620)
        .map(|n| missed(ENGLISH_CHAT, &format!("GAP{n:04}"), START_S + n))
        .collect();
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.drain();
    let shared = Arc::clone(&h.sync.shared);
    let chat = h.chat(ENGLISH_CHAT).chat_id;

    let asked = h.probe.asked().len();
    let first = shared
        .newest_since(&h.session, Engine::Webjs, &chat, START_S, 0)
        .await
        .expect("pages");
    assert_eq!(first, Paged::More(500));
    let pages = h.probe.asked().split_off(asked);
    assert_eq!(chat_offsets(&pages, ENGLISH_CHAT), offsets_from(0, 10));
    for page in &pages {
        let Asked::Chat { query, .. } = page else {
            panic!("{page:?}");
        };
        assert_eq!(query.timestamp_gte, Some(START_S));
    }
    let (batches, _) = h.drain();
    assert_eq!(batches, [50; 10], "each page its own batch");

    let asked = h.probe.asked().len();
    let second = shared
        .newest_since(&h.session, Engine::Webjs, &chat, START_S, 500)
        .await
        .expect("pages");
    assert_eq!(second, Paged::Done);
    let pages = h.probe.asked().split_off(asked);
    assert_eq!(chat_offsets(&pages, ENGLISH_CHAT), offsets_from(500, 3));
    let (batches, _) = h.drain();
    assert_eq!(batches, [50, 50, 20]);
    let ids: BTreeSet<String> = h.ids(ENGLISH_CHAT).await.into_iter().collect();
    assert!(full_ids(&missed_now).is_subset(&ids));
}

/// AC1 (R1) on WEBJS: a gap of 620 messages in one chat fills in two calls
/// of `newest_since`, page after page with no page skipped or asked twice,
/// each page in a batch of its own. The gap closes.
#[tokio::test]
async fn on_webjs_a_long_gap_fills_page_by_page() {
    let config = MockConfig {
        engine: MockEngine::Webjs,
        ..MockConfig::default()
    };
    let mut h = Harness::start(config).await;
    h.first_sync().await;
    let missed_now: Vec<Value> = (0..620)
        .map(|n| missed(ENGLISH_CHAT, &format!("GAP{n:04}"), START_S + n))
        .collect();
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.drain();
    let before = h.probe.asked().len();

    h.reconnect().await;

    let after = h.probe.asked().split_off(before);
    assert_eq!(chat_offsets(&after, ENGLISH_CHAT), offsets_from(0, 13));
    let (batches, _) = h.drain();
    assert!(!batches.is_empty());
    assert!(batches.iter().all(|size| *size <= 50), "{batches:?}");
    let ids: BTreeSet<String> = h.ids(ENGLISH_CHAT).await.into_iter().collect();
    assert!(full_ids(&missed_now).is_subset(&ids));
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
}

/// AC1 (R1): `fill_all` stops after 10 pages of 100, with the gap cursor at
/// the newest message it stored; the next call goes on from that cursor.
#[tokio::test]
async fn fill_all_stops_at_its_page_cap_and_the_next_call_goes_on_from_its_cursor() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let missed_now = missed_messages(1_150, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.drain();
    let shared = Arc::clone(&h.sync.shared);
    let facts = shared
        .facts(&h.session)
        .await
        .expect("reads")
        .expect("stored");
    let from = h
        .state()
        .await
        .and_then(|state| state.last_event_ts)
        .expect("synced");

    let asked = h.probe.asked().len();
    let mut tally = Tally::default();
    let first = shared
        .fill_all(&h.session, &facts, from, 0, &mut tally, true)
        .await
        .expect("fills");
    // The newest message of the first sync again (the bound is
    // inclusive), then 999 of the missed ones.
    assert_eq!(first, Paged::More(START_S + 998));
    assert_eq!(tally.done, 1_000);
    let pages = h.probe.asked().split_off(asked);
    let expected: Vec<Asked> = (0..10)
        .map(|page| Asked::All {
            gte: from,
            limit: 100,
            offset: page * 100,
        })
        .collect();
    assert_eq!(pages, expected);
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(START_S + 998));
    let (batches, _) = h.drain();
    assert_eq!(batches.len(), 10, "each page its own batch: {batches:?}");

    let asked = h.probe.asked().len();
    let second = shared
        .fill_all(&h.session, &facts, START_S + 998, 0, &mut tally, false)
        .await
        .expect("fills");
    assert_eq!(second, Paged::Done);
    let pages = h.probe.asked().split_off(asked);
    assert_eq!(
        pages.first(),
        Some(&Asked::All {
            gte: START_S + 998,
            limit: 100,
            offset: 0
        })
    );
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
}

/// AC1 (R1) on GOWS: a gap of 1,150 messages fills in calls of 10 pages:
/// each call after the first asks from the cursor the last one left. The
/// gap closes, and every message is stored once.
#[tokio::test]
async fn on_gows_a_long_gap_fills_in_calls_of_ten_pages() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let from = h
        .state()
        .await
        .and_then(|state| state.last_event_ts)
        .expect("synced");
    let missed_now = missed_messages(1_150, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    let (before, count) = (h.probe.asked().len(), h.message_count());

    h.reconnect().await;

    let after = h.probe.asked().split_off(before);
    let mut expected: Vec<Asked> = (0..10)
        .map(|page| Asked::All {
            gte: from,
            limit: 100,
            offset: page * 100,
        })
        .collect();
    expected.extend((0..3).map(|page| Asked::All {
        gte: START_S + 998,
        limit: 100,
        offset: page * 100,
    }));
    assert_eq!(after, expected);
    assert_eq!(h.message_count(), count + 1_150, "each once");
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    assert_eq!(state.last_event_ts, Some(START_S + 1_149));
}

/// R1, Plan §7: a 404 on the first page of a gap-fill's second call of
/// every chat, as when a GOWS session restarts in the middle of a long
/// gap-fill, says nothing about the `all` chat: it just served ten pages.
/// The gap-fill fails and keeps its gap, without the overview's fallback,
/// and the server isn't downgraded. The next gap-fill asks the `all` chat
/// again, from the cursor.
#[tokio::test]
async fn a_404_on_a_later_call_of_every_chat_downgrades_nothing() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let missed_now = missed_messages(1_150, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.drain();
    let before = h.probe.asked().len();
    let (held, release) = h.probe.hold(Asked::is_all, 11);
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    within("the second call's first page is asked for", held)
        .await
        .expect("held");
    h.mock
        .fault(
            "/api/{session}/chats/all/messages",
            Fault::status(404).times(1),
        )
        .expect("faults");
    release.notify_one();
    within("the gap-fill ends", h.sync.settle()).await;

    let after = h.probe.asked().split_off(before);
    let overviews = after
        .iter()
        .filter(|asked| matches!(asked, Asked::Overview { .. }))
        .count();
    assert_eq!(overviews, 0, "no fallback: {after:?}");
    let (_, progress) = h.drain();
    assert!(
        !progress.iter().any(|(phase, ..)| *phase == SyncPhase::Live),
        "{progress:?}"
    );
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);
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
        Capability::Yes,
        "not downgraded"
    );
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(START_S + 998), "the gap stays open");

    let before = h.probe.asked().len();
    h.reconnect().await;
    let after = h.probe.asked().split_off(before);
    assert_eq!(
        after.first(),
        Some(&Asked::All {
            gte: START_S + 998,
            limit: 100,
            offset: 0
        })
    );
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
}

// ---- M3-06b: history past a crowded second (R2) ---------------------------------

/// A chat that only the tests of a crowded second use.
const CROWDED: &str = "55555550003@c.us";

/// Stores `messages` as earlier history pages would have.
async fn store_as_history(h: &Harness, messages: &[Value]) {
    let messages: Vec<WaMessage> = messages
        .iter()
        .map(|message| serde_json::from_value(message.clone()).expect("a message"))
        .collect();
    for page in messages.chunks(250) {
        h.ingest
            .page(
                h.session.clone(),
                Engine::Gows,
                Origin::History,
                page.to_vec(),
            )
            .await
            .expect("stores");
    }
}

/// Pages the chat back from its newest message, at most `calls` times or
/// until a page reaches the start of its history. Returns every message
/// seen as `(ts, id)`, each page's size, and whether the start was reached.
async fn page_back(
    h: &Harness,
    chat: &str,
    limit: u32,
    calls: usize,
) -> (Vec<(i64, String)>, Vec<usize>, bool) {
    let (mut seen, mut sizes) = (Vec::new(), Vec::new());
    let mut before = None;
    for _ in 0..calls {
        let page = within("a page", h.sync.history_page(h.chat(chat), before, limit))
            .await
            .expect("a page");
        sizes.push(page.messages.len());
        seen.extend(
            page.messages
                .iter()
                .map(|row| (row.message.ts, row.message.id.canonical_string())),
        );
        if page.at_start {
            return (seen, sizes, true);
        }
        if let Some(last) = page.messages.last() {
            before = Some(cursor_of(last));
        }
    }
    (seen, sizes, false)
}

/// Asserts that `seen` has `count` messages, each once, newest first.
fn assert_each_once(seen: &[(i64, String)], count: usize) {
    assert_eq!(seen.len(), count);
    let unique: HashSet<&String> = seen.iter().map(|(_, id)| id).collect();
    assert_eq!(unique.len(), count, "every message once");
    assert!(
        seen.windows(2).all(|pair| pair[0].0 >= pair[1].0),
        "newest first"
    );
}

/// AC2 (R2): 30 stored messages share the chat's oldest stored second, more
/// than a page of 10. WAHA's first page of that second brings nothing new;
/// the call pages on through the second by offset, within the same filter,
/// to the messages before it, [`MAX_PAGE_LIMIT`] rows a page (spec M3-06c,
/// R2). Paging back reaches the start, with every message once.
#[tokio::test]
async fn a_second_with_more_stored_messages_than_a_page_pages_back_to_the_start() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let crowded: Vec<Value> = (0..30)
        .map(|n| missed(CROWDED, &format!("SAME{n:02}"), at))
        .collect();
    let older: Vec<Value> = (1..=40)
        .map(|n| missed(CROWDED, &format!("OLDER{n:02}"), at - n))
        .collect();
    let all: Vec<Value> = crowded.iter().chain(&older).cloned().collect();
    h.mock.store_messages(SESSION, all).expect("stores");
    store_as_history(&h, &crowded).await;
    let asked = h.probe.asked().len();

    let (seen, sizes, at_start) = page_back(&h, CROWDED, 10, 20).await;

    assert!(at_start, "{sizes:?}");
    assert_each_once(&seen, 70);
    let after = h.probe.asked().split_off(asked);
    let in_second: Vec<(Option<u32>, u32)> = after
        .iter()
        .filter_map(|asked| match asked {
            Asked::Chat { query, .. } if query.timestamp_lte == Some(at) => {
                Some((query.offset, query.limit))
            }
            _ => None,
        })
        .collect();
    let crowded_page = u32::try_from(MAX_PAGE_LIMIT).expect("small");
    assert_eq!(in_second, [(None, 10), (Some(10), crowded_page)]);
}

/// AC2 (R2): 600 stored messages share one second. No page holds more than
/// 500 rows: the first ends inside the second, and the next goes on there
/// from its last row. Paging back reaches the start, every message once.
#[tokio::test]
async fn no_history_page_holds_more_than_500_rows() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let crowded: Vec<Value> = (0..600)
        .map(|n| missed(CROWDED, &format!("SAME{n:03}"), at))
        .collect();
    let older: Vec<Value> = (1..=20)
        .map(|n| missed(CROWDED, &format!("OLDER{n:02}"), at - n))
        .collect();
    let all: Vec<Value> = crowded.iter().chain(&older).cloned().collect();
    h.mock.store_messages(SESSION, all).expect("stores");
    store_as_history(&h, &crowded).await;

    let (seen, sizes, at_start) = page_back(&h, CROWDED, 100, 20).await;

    assert!(sizes.iter().all(|size| *size <= 500), "{sizes:?}");
    assert_eq!(sizes.first(), Some(&500), "{sizes:?}");
    assert!(at_start, "{sizes:?}");
    assert_each_once(&seen, 620);
}

/// AC2 (R2): 600 stored messages share the chat's first second, and nothing
/// is older. The first page ends inside that second at 500 rows, so it
/// doesn't reach the start of the chat's history, even once WAHA says the
/// chat has nothing older: only the page with the second's last 100 rows
/// does. Paging back sees every message once.
#[tokio::test]
async fn a_first_second_of_more_than_500_messages_reaches_the_start_on_its_last_page() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let crowded: Vec<Value> = (0..600)
        .map(|n| missed(CROWDED, &format!("SAME{n:03}"), at))
        .collect();
    h.mock
        .store_messages(SESSION, crowded.clone())
        .expect("stores");
    store_as_history(&h, &crowded).await;

    let (seen, sizes, at_start) = page_back(&h, CROWDED, 100, 20).await;

    assert_eq!(sizes, [500, 100], "only the last page says at_start");
    assert!(at_start, "{sizes:?}");
    assert_each_once(&seen, 600);
}

/// AC2 (R2): the store has the chat's 499 newest messages, each in its own
/// second, and three of the five sent in the second before them, as a WAHA
/// page that ends inside that second leaves it. WAHA has 20 older ones too.
/// A page of 500 ends inside that second, the chat's oldest stored one, so
/// WAHA is asked for the rest of it before the page is cut: the two the
/// store lacked land above the cut, not below the next page's cursor.
/// Paging back sees every message once.
#[tokio::test]
async fn a_page_cut_inside_a_partly_stored_oldest_second_misses_none_of_it() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let newer: Vec<Value> = (1..=499)
        .map(|n| missed(CROWDED, &format!("NEWER{n:03}"), at + n))
        .collect();
    let second: Vec<Value> = (0..5)
        .map(|n| missed(CROWDED, &format!("SAME{n}"), at))
        .collect();
    let older: Vec<Value> = (1..=20)
        .map(|n| missed(CROWDED, &format!("OLDER{n:02}"), at - n))
        .collect();
    let all: Vec<Value> = older.iter().chain(&second).chain(&newer).cloned().collect();
    h.mock.store_messages(SESSION, all).expect("stores");
    // Newest first, WAHA's page brings the second's last three.
    let stored: Vec<Value> = newer.iter().chain(&second[2..]).cloned().collect();
    store_as_history(&h, &stored).await;

    let (seen, sizes, at_start) = page_back(&h, CROWDED, 500, 10).await;

    assert_eq!(sizes.first(), Some(&500), "{sizes:?}");
    assert!(at_start, "{sizes:?}");
    assert_each_once(&seen, 524);
}

// ---- M3-06b: stopping (R4) -----------------------------------------------------

/// AC4 (R4): a session that is removed in the middle of its gap-fill stops:
/// the page it waited for is never asked of the mock, nothing more is, and
/// its machine is gone.
#[tokio::test]
async fn removing_a_session_mid_gap_fill_stops_its_requests_and_drops_its_machine() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    h.mock
        .store_messages(SESSION, missed_messages(250, START_S))
        .expect("stores");
    let (held, release) = h.probe.hold(Asked::is_all, 2);
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    within("the second page is asked for", held)
        .await
        .expect("held");
    assert!(h.sync.has_machine(&h.session));
    let (all, requests) = (h.requests("/chats/all").len(), h.mock.requests().len());
    assert_eq!(all, 1, "the first page");

    // Its server deleted it, as `sessions` stores that.
    let key = h.session.clone();
    h.changes
        .write(move |conn| {
            let removed = crate::sessions::forget_session(conn, key, CLOCK_START_MS)?;
            Ok(((), removed.into_iter().collect()))
        })
        .await
        .expect("deletes");

    within("the session's task ends", h.sync.settle()).await;
    assert!(!h.sync.has_machine(&h.session));
    let asked = h.probe.asked().len();
    release.notify_one();
    tokio::task::yield_now().await;
    assert_eq!(h.probe.asked().len(), asked);
    assert_eq!(h.mock.requests().len(), requests, "no more calls");
}

/// R4: a session removed while a head refresh of one of its chats waits
/// for a page gets no machine back from that call, and the call stops after
/// the page: nothing more is asked.
#[tokio::test]
async fn removing_a_session_during_a_head_refresh_leaves_no_machine() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    h.mock
        .store_messages(SESSION, in_group(620, START_S, "HEAD"))
        .expect("stores");
    let asked = h.probe.asked().len();
    let (held, release) = h.probe.hold(Asked::is_chat, 2);
    let call = refresh_group(&h);
    within("the second page is asked for", held)
        .await
        .expect("held");
    let key = h.session.clone();
    h.changes
        .write(move |conn| {
            let removed = crate::sessions::forget_session(conn, key, CLOCK_START_MS)?;
            Ok(((), removed.into_iter().collect()))
        })
        .await
        .expect("deletes");
    within("the session's task ends", h.sync.settle()).await;
    assert!(!h.sync.has_machine(&h.session));

    release.notify_one();
    let ended = within("the call ends", call).await.expect("joins");

    assert!(!h.sync.has_machine(&h.session), "{ended:?}");
    assert!(matches!(ended, Err(SyncError::UnknownSession)), "{ended:?}");
    let after = h.probe.asked().split_off(asked);
    assert_eq!(chat_offsets(&after, GROUP_CHAT), offsets_from(0, 2));
}

/// R4: a trigger that comes as the engine stops starts nothing. Here the
/// stop lands after the trigger was handed in, before it starts a task.
#[tokio::test]
async fn a_trigger_that_races_stop_starts_nothing() {
    let h = Harness::start(MockConfig::default()).await;
    let engine = h.sync.clone();
    h.sync.on_next_start(move || engine.stop());

    h.sync.on_resynced(h.server()).await;

    assert_eq!(h.sync.task_count(), 0);
    within("nothing runs", h.sync.settle()).await;
    assert_eq!(h.probe.asked(), []);
}

/// AC4 (R4): a trigger after `stop` starts no task.
#[tokio::test]
async fn a_trigger_after_stop_starts_no_task() {
    let h = Harness::start(MockConfig::default()).await;
    h.sync.stop();

    h.sync.on_resynced(h.server()).await;
    h.sync.on_output(h.server(), &working()).await;

    assert_eq!(h.sync.task_count(), 0);
    assert!(!h.sync.has_machine(&h.session));
    assert_eq!(h.probe.asked(), []);
}

/// R4: a gap-fill that fails leaves its gap open, and the session `Idle`,
/// not `Live`. A `WORKING` status after it doesn't make it `Live` either.
/// The next reconnect fills the gap.
#[tokio::test]
async fn a_gap_fill_that_fails_is_not_live() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let missed_now = missed_messages(9, START_S);
    h.mock
        .store_messages(SESSION, missed_now.clone())
        .expect("stores");
    h.mock
        .fault("/api/{session}/chats/all/messages", Fault::status(500))
        .expect("faults");
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    h.until(SyncPhase::GapFill).await;

    let seen = h.until(SyncPhase::Idle).await;

    assert!(
        !seen.iter().any(|(phase, ..)| *phase == SyncPhase::Live),
        "{seen:?}"
    );
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert!(cursor.is_some(), "the gap stays open");
    h.sync.on_output(h.server(), &working()).await;
    within("the step ends", h.sync.settle()).await;
    let (_, progress) = h.drain();
    assert_eq!(progress, []);
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);

    h.reconnect().await;
    let mut stored = BTreeSet::new();
    for chat in [ENGLISH_CHAT, GROUP_CHAT, NEW_CHAT] {
        stored.extend(h.ids(chat).await);
    }
    assert!(full_ids(&missed_now).is_subset(&stored));
    assert_eq!(
        h.state().await.and_then(|state| state.gap_fill_cursor),
        None
    );
}

/// R4: only a gap-fill that failed holds a session `Idle` when it goes
/// `WORKING`. A synced session whose gap is open only because its socket
/// opened, here after the app started again and before the session works
/// again, goes `Live` on `WORKING`, as before spec M3-06b. Whether it should
/// get a gap-fill then is the spec's open question 3: nothing is asked.
#[tokio::test]
async fn a_session_that_goes_working_with_a_gap_no_fill_failed_on_is_live() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let h = h.restart().await;
    let server = h.server();
    let connected = WsOutput::Signal(WsSignal::Connected { server });
    h.sync.on_output(server, &connected).await;
    let gap = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert!(gap.is_some(), "the gap is open");

    h.sync.on_output(server, &working()).await;
    within("the step ends", h.sync.settle()).await;

    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
    assert_eq!(h.probe.asked(), [], "nothing is asked");
}

// ---- M3-06b: the tests #220's review asked for (AC5) ----------------------------

/// AC5: a first sync that fails part-way, on the second chat's messages
/// with a 500 (not a 404), returns to `Idle` without a `sync_state` row.
/// The next resync runs it again from the start.
#[tokio::test]
async fn a_first_sync_that_fails_partway_runs_again_from_the_start() {
    let mut h = Harness::start(MockConfig::default()).await;
    let (held, release) = h.probe.hold(Asked::is_chat, 2);
    h.sync.on_resynced(h.server()).await;
    within("the second chat is asked for", held)
        .await
        .expect("held");
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");
    release.notify_one();

    let seen = h.until(SyncPhase::Idle).await;

    assert!(
        !seen.iter().any(|(phase, ..)| *phase == SyncPhase::Live),
        "{seen:?}"
    );
    assert_eq!(h.state().await, None, "not synced");
    let first_run = h.probe.asked().len();

    h.sync.on_resynced(h.server()).await;
    h.until(SyncPhase::Initial).await;
    h.until(SyncPhase::Live).await;

    let again = h.probe.asked().split_off(first_run);
    assert_eq!(
        again.first(),
        Some(&Asked::Overview {
            limit: 50,
            offset: 0
        })
    );
    let chats: BTreeSet<String> = again
        .iter()
        .filter_map(|asked| match asked {
            Asked::Chat { chat, .. } => Some(chat.clone()),
            _ => None,
        })
        .collect();
    let expected: BTreeSet<String> = [ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT]
        .map(str::to_owned)
        .into();
    assert_eq!(chats, expected, "every chat again");
    assert!(h.state().await.is_some(), "synced");
    assert_eq!(h.ids(ARABIC_CHAT).await.len(), 10);
}

// ---- M3-06b: logging (R6) --------------------------------------------------------

/// R6: history runs outside the session's span, so each of its debug lines
/// names the session as well as the server: a failed call to WAHA, a page
/// that adds nothing to the chat, and a call that stops after its last
/// fetch.
#[tokio::test]
async fn the_debug_lines_of_history_name_the_session() {
    const SPARSE: &str = "55555550002@c.us";
    const EMPTY: &str = "55555550004@c.us";
    const OTHER: &str = "55555550099@c.us";
    capture_log();
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let before_all = START_S - 10 * 180;
    // One in five is the sparse chat's, the rest another chat's.
    let sparse: Vec<Value> = (0..100)
        .map(|n| {
            let mut message = missed(SPARSE, "UNUSED", before_all - n);
            let chat = if n % 5 == 0 { SPARSE } else { OTHER };
            message["id"] = json!(format!("false_{chat}_SPARSE{n:03}"));
            message
        })
        .collect();
    // A whole page of another chat's.
    let elsewhere: Vec<Value> = (1..=40)
        .map(|n| {
            let mut message = missed(EMPTY, "UNUSED", before_all - n);
            message["id"] = json!(format!("false_{OTHER}_ELSEWHERE{n:02}"));
            message
        })
        .collect();
    h.mock.store_messages(SESSION, sparse).expect("stores");
    h.mock.store_messages(SESSION, elsewhere).expect("stores");
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");
    for (chat, limit) in [(ARABIC_CHAT, 40), (SPARSE, 10), (EMPTY, 40)] {
        let page = within(chat, h.sync.history_page(h.chat(chat), None, limit))
            .await
            .expect("a page");
        assert!(page.incomplete, "{chat}");
    }

    let log = captured_log();
    for message in [
        "older messages were not fetched",
        "a history page stopped after its last fetch",
        "a page of history added nothing to the chat",
    ] {
        let line = log
            .lines()
            .find(|line| line.contains(message))
            .unwrap_or_else(|| panic!("{message}: {log}"));
        assert!(line.contains("session=default"), "{line}");
        assert!(line.contains("server="), "{line}");
    }
}

// ---- M3-06c: a crowded second in a gap-fill (R1) ---------------------------------

/// How many chats [`in_one_second`] spreads its messages over. The mock
/// files each message among the messages of its chat, one by one, so the
/// stall test's messages, spread this way, are fast to store.
const CROWD_CHATS: usize = 100;

/// `count` messages the socket never brought, all sent in the second `at`,
/// spread over [`CROWD_CHATS`] chats of their own.
fn in_one_second(count: usize, at: i64) -> Vec<Value> {
    (0..count)
        .map(|n| {
            let chat = format!("5555553{:04}@c.us", n % CROWD_CHATS);
            missed(&chat, &format!("CROWD{n:05}"), at)
        })
        .collect()
}

/// `pages` pages of every chat from `gte`, of [`ALL_PAGE`] each, from the
/// offset `first`.
fn all_pages(gte: i64, first: u32, pages: u32) -> Vec<Asked> {
    (0..pages)
        .map(|page| Asked::All {
            gte,
            limit: ALL_PAGE,
            offset: first + page * ALL_PAGE,
        })
        .collect()
}

/// The most calls the stall tests let a gap-fill make from one second, in
/// place of [`CROWDED_CALLS`]: a stall then takes a thousand messages, not
/// ten thousand, fast to store and to page. Going on through a second
/// within one gap-fill, at the engine's own cap, is the test of 1,250
/// messages.
const TEST_CROWDED_CALLS: u32 = 1;

/// Lowers the most calls a gap-fill makes from one second to
/// [`TEST_CROWDED_CALLS`], after checking that the engine starts with
/// [`CROWDED_CALLS`]. Returns how many messages that many calls read.
fn lower_crowded_calls(h: &Harness) -> usize {
    let calls = &h.sync.shared.crowded_calls;
    assert_eq!(calls.load(Ordering::Relaxed), CROWDED_CALLS);
    calls.store(TEST_CROWDED_CALLS, Ordering::Relaxed);
    usize::try_from(TEST_CROWDED_CALLS * PAGES_PER_CALL * ALL_PAGE).expect("small")
}

/// Lets a gap-fill make at most `calls` calls from one second.
fn set_crowded_calls(h: &Harness, calls: u32) {
    h.sync.shared.crowded_calls.store(calls, Ordering::Relaxed);
}

/// Opens the session's gap at `at`, as a gap-fill that read up to that
/// second leaves it: the next gap-fill asks from there.
async fn open_gap_at(h: &Harness, at: i64) {
    let key = h.session.clone();
    h.store
        .write(move |conn| sync_state::set_gap_fill_cursor(conn, &key, Some(at)))
        .await
        .expect("stores");
}

/// A drop, a reconnect and the resync after it; returns once the gap-fill
/// it starts has ended.
async fn fill_the_gap(h: &mut Harness) {
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    h.until(SyncPhase::GapFill).await;
    within("the gap-fill ends", h.sync.settle()).await;
}

/// AC1 (R1): 1,250 missed messages share one second, more than a call of
/// [`PAGES_PER_CALL`] pages of every chat holds. The call that asks from
/// that second reads only it, so the gap-fill goes on with the same filter
/// at the next offset, past the second, instead of stopping. Every message
/// is stored once, the gap closes and the session goes `Live`.
#[tokio::test]
async fn a_gap_fill_pages_on_through_a_crowded_second_and_goes_live() {
    // The pages below: a call holds 1,000.
    const _: () = assert!(PAGES_PER_CALL * ALL_PAGE == 1_000);
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let from = h
        .state()
        .await
        .and_then(|state| state.last_event_ts)
        .expect("synced");
    let at = START_S;
    let mut missed_now = in_one_second(1_250, at);
    missed_now.extend(missed_messages(30, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    h.drain();
    let (before, count) = (h.probe.asked().len(), h.message_count());

    fill_the_gap(&mut h).await;

    let (_, progress) = h.drain();
    assert!(
        !progress.iter().any(|(phase, ..)| *phase == SyncPhase::Idle),
        "{progress:?}"
    );
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
    // The first call reaches the crowded second: the next asks from it, and
    // its pages are all of that second. The one after goes on with the same
    // filter, at the next offset, until a page is empty.
    let mut expected = all_pages(from, 0, PAGES_PER_CALL);
    expected.extend(all_pages(at, 0, PAGES_PER_CALL));
    expected.extend(all_pages(at, 1_000, 4));
    assert_eq!(h.probe.asked().split_off(before), expected);
    assert_eq!(h.message_count(), count + 1_280, "each once");
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    assert_eq!(state.last_event_ts, Some(at + 30));
}

/// AC1 (R1): a second with as many messages as the most calls a gap-fill
/// makes from one second read ([`TEST_CROWDED_CALLS`] here), and more after
/// it. The gap-fill reads that many calls of that second, then stops
/// `Stalled`: the gap stays open at the second, so no message is skipped,
/// and the stall is logged at warn without message content. The session
/// goes `Live` at once, with no `WORKING` status: a `WORKING` status may
/// not come again in this run, and the session would stay `Idle` till then.
#[tokio::test]
async fn a_gap_fill_stalls_only_at_its_cap_and_goes_live_with_its_gap_open() {
    capture_log();
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let from = h
        .state()
        .await
        .and_then(|state| state.last_event_ts)
        .expect("synced");
    let at = START_S;
    let read = lower_crowded_calls(&h);
    let pages = TEST_CROWDED_CALLS * PAGES_PER_CALL;
    let mut missed_now = in_one_second(read, at);
    missed_now.extend(missed_messages(5, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    h.drain();
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live, "not held Idle");
    let (_, progress) = h.drain();
    assert!(
        !progress.iter().any(|(phase, ..)| *phase == SyncPhase::Idle),
        "{progress:?}"
    );
    assert!(!gap_failed(&h));
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "the gap stays open at the crowded second");
    let mut expected = all_pages(from, 0, PAGES_PER_CALL);
    expected.extend(all_pages(at, 0, pages));
    assert_eq!(h.probe.asked().split_off(before), expected);

    let log = captured_log();
    let line = log
        .lines()
        .find(|line| line.contains("a gap-fill stalled"))
        .unwrap_or_else(|| panic!("{log}"));
    assert!(line.contains("WARN"), "{line}");
    assert!(line.contains("session=default"), "{line}");
    assert!(line.contains("server="), "{line}");
    for content in ["missed", "CROWD", "5555553"] {
        assert!(!line.contains(content), "{line}");
    }
}

/// A session whose gap-fill stalled: the mock has `crowded` missed messages
/// in the second `at`, at least as many as a gap-fill reads of it, and five
/// newer ones; the first gap-fill stalled at that second. Returns the
/// session's last event before it, and what that gap-fill asked for.
async fn stall_a_gap_fill(h: &mut Harness, crowded: usize, at: i64) -> (i64, Vec<Asked>) {
    let from = h
        .state()
        .await
        .and_then(|state| state.last_event_ts)
        .expect("synced");
    let mut missed_now = in_one_second(crowded, at);
    missed_now.extend(missed_messages(5, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    h.drain();
    let before = h.probe.asked().len();
    fill_the_gap(h).await;
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "it stalled at the crowded second");
    assert!(!gap_failed(h), "a stall, not a failure");
    assert_eq!(
        h.sync.phase(&h.session),
        SyncPhase::Live,
        "a stall goes live"
    );
    (from, h.probe.asked().split_off(before))
}

/// The pages of a gap-fill from `from` that stalls at `at`: a call from
/// `from` reaches `at`, then the most calls a gap-fill makes from it read
/// only that second.
fn stalled_pages(from: i64, at: i64) -> Vec<Asked> {
    let mut pages = all_pages(from, 0, PAGES_PER_CALL);
    pages.extend(all_pages(at, 0, TEST_CROWDED_CALLS * PAGES_PER_CALL));
    pages
}

/// AC1 (R1): a gap-fill that stalled keeps where it stopped, for the run.
/// The next one, from the same cursor, asks for the stall's last page
/// again, finds it as it was, and goes on after it: it asks for no other
/// page the first asked for, gets past the crowded second to the newer
/// messages, stores each message once, closes the gap and goes `Live`.
#[tokio::test]
async fn the_gap_fill_after_a_stall_goes_on_where_it_stopped() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    let (from, stalled) = stall_a_gap_fill(&mut h, read + 500, at).await;
    assert_eq!(stalled, stalled_pages(from, at));
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    let resumed = h.probe.asked().split_off(before);
    // The stall's last page again, as it was; then the 500 left of the
    // second, the five newer, and an empty page.
    let kept = u32::try_from(read).expect("small");
    assert_eq!(resumed, all_pages(at, kept - ALL_PAGE, 8));
    let again: Vec<&Asked> = resumed
        .iter()
        .filter(|page| stalled.contains(page))
        .collect();
    assert_eq!(
        again,
        [&all_pages(at, kept - ALL_PAGE, 1)[0]],
        "only that page twice"
    );
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    assert_eq!(state.last_event_ts, Some(at + 5));
    let stored = i64::try_from(read + 505).expect("small");
    assert_eq!(h.message_count(), count + stored, "each once");
}

/// R1 (review of M3-06c, M1): a gap-fill goes on where the last one
/// stalled only while the second is as it was up to there: the stall's last
/// page, asked for again, has the message the stall read last at the same
/// place. Here a message of the second goes before the next gap-fill (the
/// mock can't delete one: it moves to a later second), so the one the stall
/// read last is one place earlier. One message going skips nothing, as the
/// page asked for again holds the place it left, but the gap-fill can't
/// tell how many went: it reads the second from its first page, gets past
/// it and stores every message. The test after this one shows a message
/// that going on would lose.
#[tokio::test]
async fn a_gap_fill_after_a_stall_reads_a_second_that_changed_from_its_first_page() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    let crowded = in_one_second(read, at);
    let mut missed_now = crowded.clone();
    missed_now.extend(missed_messages(5, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    open_gap_at(&h, at).await;
    fill_the_gap(&mut h).await;
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "it stalled at the crowded second");
    assert!(!gap_failed(&h), "a stall, not a failure");
    assert_eq!(
        h.sync.phase(&h.session),
        SyncPhase::Live,
        "a stall goes live"
    );
    let mut moved = crowded[0].clone();
    moved["timestamp"] = json!(at + 10);
    h.mock.store_messages(SESSION, vec![moved]).expect("stores");
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    let stored = i64::try_from(read + 5).expect("small");
    assert_eq!(h.message_count(), count + stored, "each message once");
    let kept = u32::try_from(read).expect("small");
    let mut expected = all_pages(at, kept - ALL_PAGE, 1);
    expected.extend(all_pages(at, 0, PAGES_PER_CALL));
    expected.extend(all_pages(at + 1, 0, 2));
    assert_eq!(h.probe.asked().split_off(before), expected);
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
}

/// R1 (review of the stall check, M1): the case the check is for. After a
/// stall, a message stamped with the crowded second comes in a chat that
/// WAHA lists before the crowd's chats, so it sorts first in the second
/// (the mock orders one second by chat, then by arrival), and every message
/// of the second moves one place on. The stall's last page, asked for
/// again, no longer ends with the message the stall read last, so the
/// gap-fill reads the second from its first page and stores the new one.
/// Going on after that page would never read it, and close the gap.
#[tokio::test]
async fn a_message_that_comes_first_in_a_stalled_second_is_stored() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    let mut missed_now = in_one_second(read, at);
    missed_now.extend(missed_messages(5, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    open_gap_at(&h, at).await;
    fill_the_gap(&mut h).await;
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "it stalled at the crowded second");
    assert!(!gap_failed(&h), "a stall, not a failure");
    assert_eq!(
        h.sync.phase(&h.session),
        SyncPhase::Live,
        "a stall goes live"
    );
    let first = missed(ENGLISH_CHAT, "FIRSTINSECOND", at);
    h.mock.store_messages(SESSION, vec![first]).expect("stores");
    // The second is one message longer: two calls get past it.
    set_crowded_calls(&h, 2);
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    let stored = i64::try_from(read + 1 + 5).expect("small");
    assert_eq!(h.message_count(), count + stored, "each message once");
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    // The stall's last page again, then the second from its first page:
    // two calls, the second's last page ending with the newer messages.
    let kept = u32::try_from(read).expect("small");
    let mut expected = all_pages(at, kept - ALL_PAGE, 1);
    expected.extend(all_pages(at, 0, 2 + PAGES_PER_CALL));
    assert_eq!(h.probe.asked().split_off(before), expected);
}

/// R1 (review of the stall check, L4): a gap-fill that asked for a stall's
/// last page again had an answer from the `all` chat. So a 404 on its next
/// page, here the second's first as the second changed, is an error like
/// any other: no fallback to chat by chat, and no downgrade. The gap-fill
/// fails, and its gap stays open at the second.
#[tokio::test]
async fn a_404_after_a_stalls_last_page_is_asked_again_downgrades_nothing() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let mut missed_now = in_one_second(read, at);
    missed_now.extend(missed_messages(5, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    open_gap_at(&h, at).await;
    fill_the_gap(&mut h).await;
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "it stalled at the crowded second");
    assert!(!gap_failed(&h), "a stall, not a failure");
    assert_eq!(
        h.sync.phase(&h.session),
        SyncPhase::Live,
        "a stall goes live"
    );
    let first = missed(ENGLISH_CHAT, "FIRSTINSECOND", at);
    h.mock.store_messages(SESSION, vec![first]).expect("stores");
    let before = h.probe.asked().len();
    // The stall's last page goes through; the second's first page is held.
    let (held, release) = h.probe.hold(Asked::is_all, 2);
    h.drop_and_reopen().await;
    h.sync.on_resynced(h.server()).await;
    within("the second's first page is asked for", held)
        .await
        .expect("held");
    h.mock
        .fault(
            "/api/{session}/chats/all/messages",
            Fault::status(404).times(1),
        )
        .expect("faults");
    release.notify_one();
    within("the gap-fill ends", h.sync.settle()).await;

    let after = h.probe.asked().split_off(before);
    let kept = u32::try_from(read).expect("small");
    let mut expected = all_pages(at, kept - ALL_PAGE, 1);
    expected.extend(all_pages(at, 0, 1));
    assert_eq!(after, expected, "no fallback");
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);
    assert!(gap_failed(&h));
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
        Capability::Yes,
        "not downgraded"
    );
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "the gap stays open");
}

/// R1 (review of M3-06c, M2): a gap-fill that goes on after a stall and
/// stalls again keeps where it got to, not where it started or how many
/// calls it made. The first gap-fill may make one call from the second and
/// stalls at 1,000; the second may make two, asks for the page before 1,000
/// again, goes on at 1,000 and stalls at 3,000; the third asks for the page
/// before 3,000 again, goes on there, reaches the newer messages and closes
/// the gap. Only those pages are asked for twice.
#[tokio::test]
async fn each_gap_fill_after_a_stall_gets_further_through_the_second() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let call = usize::try_from(PAGES_PER_CALL * ALL_PAGE).expect("small");
    lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    let mut missed_now = in_one_second(3 * call, at);
    missed_now.extend(missed_messages(5, at + 1));
    h.mock.store_messages(SESSION, missed_now).expect("stores");
    open_gap_at(&h, at).await;
    let mut pages = Vec::new();
    for calls in [1, 2, 2] {
        set_crowded_calls(&h, calls);
        let before = h.probe.asked().len();
        fill_the_gap(&mut h).await;
        pages.push(h.probe.asked().split_off(before));
    }

    let call = PAGES_PER_CALL * ALL_PAGE;
    assert_eq!(pages[0], all_pages(at, 0, PAGES_PER_CALL));
    // The stall's last page again, then two calls from where it stopped.
    let mut second = all_pages(at, call - ALL_PAGE, 1);
    second.extend(all_pages(at, call, 2 * PAGES_PER_CALL));
    assert_eq!(pages[1], second);
    // The second stall's last page again, the five newer, an empty page.
    let mut third = all_pages(at, 3 * call - ALL_PAGE, 1);
    third.extend(all_pages(at, 3 * call, 2));
    assert_eq!(pages[2], third);
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    let stored = i64::from(3 * PAGES_PER_CALL * ALL_PAGE + 5);
    assert_eq!(h.message_count(), count + stored, "each message once");
}

/// R1 (review of the stall check, H1): the last page of the call that
/// stalls can be short. Here the crowded second has 50 fewer messages than
/// the most a gap-fill reads of it, and nothing is newer: the stall's last
/// page has 50, and the place after its last message is empty. The next
/// gap-fill asks for that page again, finds the message the stall read last
/// at the same place in it, and goes on after the page: an empty page, so
/// the gap closes. It asks for no page of the second but that one.
#[tokio::test]
async fn a_stall_whose_last_page_was_short_closes_its_gap_on_the_next_gap_fill() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    h.mock
        .store_messages(SESSION, in_one_second(read - 50, at))
        .expect("stores");
    open_gap_at(&h, at).await;
    fill_the_gap(&mut h).await;
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "it stalled at the crowded second");
    assert!(!gap_failed(&h), "a stall, not a failure");
    assert_eq!(
        h.sync.phase(&h.session),
        SyncPhase::Live,
        "a stall goes live"
    );
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    let kept = u32::try_from(read).expect("small");
    assert_eq!(
        h.probe.asked().split_off(before),
        all_pages(at, kept - ALL_PAGE, 2)
    );
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
    let stored = i64::try_from(read - 50).expect("small");
    assert_eq!(h.message_count(), count + stored, "each message once");
}

/// R1 (review of the stall check, H1): messages that come after a stall,
/// in a later second, land in the place of the stall's last page that was
/// empty. The next gap-fill stores them from that page asked for again,
/// goes on after it and closes the gap: none is skipped.
#[tokio::test]
async fn messages_that_come_inside_a_stalls_last_page_are_stored() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    h.mock
        .store_messages(SESSION, in_one_second(read - 50, at))
        .expect("stores");
    open_gap_at(&h, at).await;
    fill_the_gap(&mut h).await;
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "it stalled at the crowded second");
    assert!(!gap_failed(&h), "a stall, not a failure");
    assert_eq!(
        h.sync.phase(&h.session),
        SyncPhase::Live,
        "a stall goes live"
    );
    h.mock
        .store_messages(SESSION, missed_messages(5, at + 1))
        .expect("stores");
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    let kept = u32::try_from(read).expect("small");
    assert_eq!(
        h.probe.asked().split_off(before),
        all_pages(at, kept - ALL_PAGE, 2)
    );
    let stored = i64::try_from(read - 50 + 5).expect("small");
    assert_eq!(h.message_count(), count + stored, "each message once");
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    assert_eq!(state.last_event_ts, Some(at + 5));
}

/// R1 (review of the stall check, M1): the request that goes on after a
/// stall, the stall's last page asked for again, fails. The gap-fill fails:
/// the session is `Idle` with `gap_failed`, its gap still open at the
/// crowded second. Nothing was read, so where the stall stopped still
/// holds and is kept: the next gap-fill goes on there, not from the
/// second's first page.
#[tokio::test]
async fn a_failed_request_to_go_on_after_a_stall_keeps_where_it_stopped() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    let count = h.message_count();
    stall_a_gap_fill(&mut h, read, at).await;
    h.mock
        .fault("/api/{session}/chats/all/messages", Fault::status(500))
        .expect("faults");
    let kept = u32::try_from(read).expect("small");
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    assert_eq!(
        h.probe.asked().split_off(before),
        all_pages(at, kept - ALL_PAGE, 1)
    );
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);
    assert!(gap_failed(&h));
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, Some(at), "the gap stays open at the crowded second");
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    // The stall's last page again, the five newer, an empty page.
    assert_eq!(
        h.probe.asked().split_off(before),
        all_pages(at, kept - ALL_PAGE, 3)
    );
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "the gap is closed");
    let stored = i64::try_from(read + 5).expect("small");
    assert_eq!(h.message_count(), count + stored, "each message once");
}

/// R1 (final review, L2): a 404 or 501 to the stall's last page, asked for
/// again, says the `all` chat may be gone, not that the page failed. The stall is
/// dropped, so the next gap-fill starts at the second's first page, where
/// a 404 or 501 may still fall back to chat by chat (spec M3-06b, R1),
/// instead of asking for that page and failing again for the rest of the
/// run.
#[tokio::test]
async fn a_404_or_501_to_a_stalls_last_page_drops_where_it_stopped() {
    for status in [404, 501] {
        let mut h = Harness::start(MockConfig::default()).await;
        h.first_sync().await;
        let read = lower_crowded_calls(&h);
        let at = START_S;
        stall_a_gap_fill(&mut h, read, at).await;
        h.mock
            .fault("/api/{session}/chats/all/messages", Fault::status(status))
            .expect("faults");
        let kept = u32::try_from(read).expect("small");
        let before = h.probe.asked().len();

        fill_the_gap(&mut h).await;

        assert_eq!(
            h.probe.asked().split_off(before),
            all_pages(at, kept - ALL_PAGE, 1),
            "{status}"
        );
        assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle, "{status}");
        assert!(gap_failed(&h), "{status}");
        let before = h.probe.asked().len();

        fill_the_gap(&mut h).await;

        // The second from its first page, up to the cap: it stalls again.
        assert_eq!(
            h.probe.asked().split_off(before),
            all_pages(at, 0, TEST_CROWDED_CALLS * PAGES_PER_CALL),
            "{status}: from the second's first page"
        );
        assert_eq!(h.sync.phase(&h.session), SyncPhase::Live, "{status}");
    }
}

/// R1 (review of the stall check, L2): what a stall keeps holds a message
/// id, which names a chat and so can hold a phone number. Its `Debug`, and
/// so a machine's and a tally's, prints `***` for it.
#[test]
fn a_stall_never_shows_its_message_id() {
    let id = "false_15550001234@c.us_ABCDEF";
    let page = LastPage {
        offset: 900,
        rows: 50,
        last: id.to_owned(),
    };
    let stall = Stall {
        second: START_S,
        page: page.clone(),
    };
    let machine = Machine {
        stalled: Some(stall.clone()),
        ..Machine::default()
    };
    let tally = Tally {
        done: 1,
        last: Some(page),
    };
    for shown in [
        format!("{stall:?}"),
        format!("{machine:?}"),
        format!("{tally:?}"),
    ] {
        assert!(!shown.contains("15550001234"), "{shown}");
        assert!(shown.contains("***"), "{shown}");
    }
}

/// R1: where a stalled gap-fill stopped holds only for its cursor. A gap
/// whose cursor is another time, here the second after the one it stalled
/// on, is filled from its first page: the five newer messages, then an
/// empty page. The gap closes.
#[tokio::test]
async fn a_gap_fill_from_another_cursor_starts_at_its_first_page() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    stall_a_gap_fill(&mut h, read, at).await;
    open_gap_at(&h, at + 1).await;
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    assert_eq!(h.probe.asked().split_off(before), all_pages(at + 1, 0, 2));
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
    let cursor = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(cursor, None, "the gap is closed");
}

/// R1: a first sync forgets where a stalled gap-fill stopped, as soon as it
/// starts. Account A's gap-fill stalled, then B logs in and its first sync
/// starts (and fails on its first page, which is enough here), then A logs
/// in again, its gap open at the crowded second. What WAHA has may not be
/// what it was, so A's next gap-fill reads that second from its first page.
#[tokio::test]
async fn a_first_sync_forgets_where_a_stall_stopped() {
    let mut h = Harness::start(MockConfig::default()).await;
    log_in_as(&h, ACCOUNT_A).await;
    h.first_sync().await;
    let read = lower_crowded_calls(&h);
    let at = START_S;
    stall_a_gap_fill(&mut h, read, at).await;
    log_in_as(&h, ACCOUNT_B).await;
    h.mock
        .fault("/api/{session}/chats/overview", Fault::status(500))
        .expect("faults");
    h.sync.on_output(h.server(), &working()).await;
    h.until(SyncPhase::Initial).await;
    h.until(SyncPhase::Idle).await;
    within("the first sync ends", h.sync.settle()).await;
    log_in_as(&h, ACCOUNT_A).await;
    let back = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(back, Some(at), "A's gap is back");
    let before = h.probe.asked().len();

    fill_the_gap(&mut h).await;

    let asked = h.probe.asked().split_off(before);
    assert_eq!(asked, all_pages(at, 0, TEST_CROWDED_CALLS * PAGES_PER_CALL));
}

// ---- M3-06c: a crowded second in a history page (R2) -----------------------------

/// AC2 (R2): a page has 20, and more stored messages share one second than
/// one call pages through: its first page of the second, then
/// [`MAX_CROWDED_FETCHES`] pages of [`MAX_PAGE_LIMIT`] past what the store
/// has of it. Paging through that second has a cap of its own: the call
/// asks WAHA no more, and ends incomplete with what the store has: a page
/// of [`MAX_PAGE_LIMIT`] rows, as a page ends inside a second only there.
/// The chat's newer message is stored too, and the page keeps the crowded
/// second under it (spec M3-06d, R1): the call paged only through what the
/// store has, and every later one at the same `limit` pages through the
/// same to the same cap, so it stores no more of that second to sort
/// between pages. A larger `limit` reaches a little further (#235).
#[tokio::test]
async fn paging_through_a_crowded_second_stops_at_its_own_cap() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let reach = 20 + MAX_CROWDED_FETCHES * MAX_PAGE_LIMIT;
    let mut crowded: Vec<Value> = (0..reach)
        .map(|n| missed(CROWDED, &format!("SAME{n:05}"), at))
        .collect();
    crowded.push(missed(CROWDED, "NEWER", at + 1));
    h.mock
        .store_messages(SESSION, crowded.clone())
        .expect("stores");
    store_as_history(&h, &crowded).await;
    let asked = h.probe.asked().len();

    let page = within("a page", h.sync.history_page(h.chat(CROWDED), None, 20))
        .await
        .expect("a page");

    let after = h.probe.asked().split_off(asked);
    assert!(
        after.len() <= MAX_FETCHES + MAX_CROWDED_FETCHES,
        "{after:?}"
    );
    let pages: Vec<(Option<u32>, u32)> = after
        .iter()
        .map(|asked| match asked {
            Asked::Chat { chat, query } if chat == CROWDED => {
                assert_eq!(query.timestamp_lte, Some(at), "{query:?}");
                (query.offset, query.limit)
            }
            other => panic!("only the chat's pages: {other:?}"),
        })
        .collect();
    let crowded_page = u32::try_from(MAX_PAGE_LIMIT).expect("small");
    let mut expected = vec![(None, 20)];
    expected.extend((0..MAX_CROWDED_FETCHES).map(|page| {
        let page = u32::try_from(page).expect("small");
        (Some(20 + page * crowded_page), crowded_page)
    }));
    assert_eq!(pages, expected);
    assert!(page.incomplete);
    assert!(!page.at_start);
    assert_eq!(page.messages.len(), MAX_PAGE_LIMIT);
    let first = page.messages.first().map(|row| row.message.ts);
    assert_eq!(first, Some(at + 1), "the newer message");
}

/// R2: a chat has 1,000 messages in one second that the store lacks, and
/// one older. With a page of 20, the pages that go on through the second
/// ask for [`MAX_PAGE_LIMIT`] rows, not 20: else a call would reach only so
/// far into the second, and once the store had that much of it, every call
/// would ask for the same pages and end incomplete. The first call pages
/// through the second to the older message, within the cap; the next ones
/// read the store. Paging back sees every message once, the older one last.
#[tokio::test]
async fn paging_back_at_a_small_limit_gets_past_a_crowded_second_the_store_lacks() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let mut all: Vec<Value> = (0..1_000)
        .map(|n| missed(CROWDED, &format!("SAME{n:04}"), at))
        .collect();
    let older = missed(CROWDED, "OLDER", at - 1);
    all.push(older.clone());
    h.mock.store_messages(SESSION, all).expect("stores");

    let first = h.probe.asked().len();
    let (mut seen, mut requests, mut before) = (Vec::new(), Vec::new(), None);
    let mut at_start = false;
    for _ in 0..10 {
        let asked = h.probe.asked().len();
        let page = within("a page", h.sync.history_page(h.chat(CROWDED), before, 20))
            .await
            .expect("a page");
        requests.push(h.probe.asked().len() - asked);
        seen.extend(
            page.messages
                .iter()
                .map(|row| (row.message.ts, row.message.id.canonical_string())),
        );
        if let Some(last) = page.messages.last() {
            before = Some(cursor_of(last));
        }
        if page.at_start {
            at_start = true;
            break;
        }
    }

    assert!(
        requests
            .iter()
            .all(|count| *count <= MAX_FETCHES + MAX_CROWDED_FETCHES),
        "{requests:?}"
    );
    assert!(at_start, "the older message is reached: {requests:?}");
    assert_eq!(requests, [4, 0, 0]);
    let pages: Vec<(Option<i64>, Option<u32>, u32)> = h
        .probe
        .asked()
        .split_off(first)
        .into_iter()
        .map(|asked| match asked {
            Asked::Chat { query, .. } => (query.timestamp_lte, query.offset, query.limit),
            other => panic!("only the chat's pages: {other:?}"),
        })
        .collect();
    let crowded_page = u32::try_from(MAX_PAGE_LIMIT).expect("small");
    // The newest page, the second from its start, then past what the
    // store has of it.
    let expected = [
        (None, None, 20),
        (Some(at), None, 20),
        (Some(at), Some(20), crowded_page),
        (Some(at), Some(20 + crowded_page), crowded_page),
    ];
    assert_eq!(pages, expected);
    assert_each_once(&seen, 1_001);
    let oldest = full_ids(&[older]).into_iter().next().expect("an id");
    assert_eq!(seen.last().map(|(_, id)| id), Some(&oldest));
}

// ---- M3-06d: a second more crowded than one call stores (R1, R2) ---------------

/// How many messages the crowded second of the M3-06d tests has: more than
/// one call stores of a second the store lacks (spec M3-06d, AC1).
const TOO_CROWDED: usize = 3_000;

/// The chat's `count` messages of the second `at`, and one older.
fn crowded_second(at: i64, count: usize) -> Vec<Value> {
    let mut all: Vec<Value> = (0..count)
        .map(|n| missed(CROWDED, &format!("SAME{n:04}"), at))
        .collect();
    all.push(missed(CROWDED, "OLDER", at - 1));
    all
}

/// Like [`page_back`], 20 a page, but from `before`, and with how many
/// requests each call sent instead of each page's size. A page that comes
/// back empty short of the start is asked for again from the same place.
async fn page_back_from(
    h: &Harness,
    chat: &str,
    before: Option<MessageCursor>,
    calls: usize,
) -> (Vec<(i64, String)>, Vec<usize>, bool) {
    page_back_at(h, chat, before, 20, calls).await
}

/// [`page_back_from`], `limit` a page.
async fn page_back_at(
    h: &Harness,
    chat: &str,
    mut before: Option<MessageCursor>,
    limit: u32,
    calls: usize,
) -> (Vec<(i64, String)>, Vec<usize>, bool) {
    let (mut seen, mut requests) = (Vec::new(), Vec::new());
    for _ in 0..calls {
        let asked = h.probe.asked().len();
        let page = within("a page", h.sync.history_page(h.chat(chat), before, limit))
            .await
            .expect("a page");
        requests.push(h.probe.asked().len() - asked);
        seen.extend(
            page.messages
                .iter()
                .map(|row| (row.message.ts, row.message.id.canonical_string())),
        );
        if let Some(last) = page.messages.last() {
            before = Some(cursor_of(last));
        }
        if page.at_start {
            return (seen, requests, true);
        }
    }
    (seen, requests, false)
}

/// AC1, AC2 (R1, R2): a chat has 3,000 messages in one second that the
/// store lacks, one older, and one newer that the store has, as a first
/// sync leaves the chat's last message. One call stores only so much of
/// that second, and ends at its cap. What a later call stores of the second
/// gets higher row ids, so it sorts above a cursor that a page handed out
/// inside the second, where paging back would never show it. Paging back
/// sees every message once, in the store's order, the older one last, and
/// no call sends more than its cap.
#[tokio::test]
async fn paging_back_sees_every_message_of_a_second_too_crowded_for_one_call() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let newer = missed(CROWDED, "NEWER", at + 1);
    let mut all = crowded_second(at, TOO_CROWDED);
    all.push(newer.clone());
    h.mock.store_messages(SESSION, all).expect("stores");
    store_as_history(&h, &[newer]).await;

    let (seen, requests, at_start) = page_back_from(&h, CROWDED, None, 40).await;

    assert!(
        requests
            .iter()
            .all(|count| *count <= MAX_FETCHES + MAX_CROWDED_FETCHES),
        "{requests:?}"
    );
    assert!(at_start, "the older message is reached: {requests:?}");
    assert_each_once(&seen, TOO_CROWDED + 2);
    let shown: Vec<String> = seen.into_iter().map(|(_, id)| id).collect();
    assert_eq!(shown, h.ids(CROWDED).await, "the store's order");
    let older = missed(CROWDED, "OLDER", at - 1);
    let oldest = full_ids(&[older]).into_iter().next().expect("an id");
    assert_eq!(shown.last(), Some(&oldest));
}

/// Spec M3-06e, AC1 (R1, case 1): the store lacks the whole chat, 3,000
/// messages in one second and one older. The newest page has rows of that
/// second only, as its call ends before the store has all of it. What
/// later calls store of that second sorts under what the store had, so
/// paging back from the newest page alone sees every message once, in the
/// store's order, the older one last.
#[tokio::test]
async fn paging_back_from_a_newest_page_all_of_a_too_crowded_second_sees_every_message() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let all = crowded_second(at, TOO_CROWDED);
    let older = all.last().cloned().expect("the older message");
    h.mock.store_messages(SESSION, all).expect("stores");

    let first = within("a page", h.sync.history_page(h.chat(CROWDED), None, 20))
        .await
        .expect("a page");

    assert!(first.incomplete && !first.at_start, "{first:?}");
    assert!(first.messages.iter().all(|row| row.message.ts == at));
    let from = first.messages.last().map(cursor_of);
    let (rest, requests, at_start) = page_back_from(&h, CROWDED, from, 40).await;
    assert!(at_start, "{requests:?}");
    let mut seen: Vec<(i64, String)> = first
        .messages
        .iter()
        .map(|row| (row.message.ts, row.message.id.canonical_string()))
        .collect();
    seen.extend(rest);
    assert_each_once(&seen, TOO_CROWDED + 1);
    let shown: Vec<String> = seen.into_iter().map(|(_, id)| id).collect();
    assert_eq!(shown, h.ids(CROWDED).await, "the store's order");
    let oldest = full_ids(&[older]).into_iter().next().expect("an id");
    assert_eq!(shown.last(), Some(&oldest));
}

/// AC3 (R1): with 5,000 messages in the crowded second, the call after the
/// first one also ends at its last fetch with every row of that second,
/// which the store still lacks more of. Its page is empty, short of the
/// start. Asked again from the same place, the next call goes on, and
/// paging back sees every message once, in the store's order.
#[tokio::test]
async fn a_page_can_be_empty_short_of_the_start_and_the_next_call_goes_on() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let newer = missed(CROWDED, "NEWER", at + 1);
    let mut all = crowded_second(at, 5_000);
    all.push(newer.clone());
    h.mock.store_messages(SESSION, all).expect("stores");
    store_as_history(&h, &[newer]).await;
    let first = within("a page", h.sync.history_page(h.chat(CROWDED), None, 20))
        .await
        .expect("a page");
    assert_eq!(first.messages.len(), 1, "the newer message only");
    let from = first.messages.last().map(cursor_of);
    let asked = h.probe.asked().len();

    let empty = within("a page", h.sync.history_page(h.chat(CROWDED), from, 20))
        .await
        .expect("a page");

    assert!(h.probe.asked().len() > asked, "WAHA was asked");
    assert!(empty.messages.is_empty(), "{empty:?}");
    assert!(empty.incomplete && !empty.at_start, "{empty:?}");
    let (rest, requests, at_start) = page_back_from(&h, CROWDED, from, 40).await;
    assert!(at_start, "{requests:?}");
    assert!(
        requests
            .iter()
            .all(|count| *count <= MAX_FETCHES + MAX_CROWDED_FETCHES),
        "{requests:?}"
    );
    let mut seen: Vec<(i64, String)> = first
        .messages
        .iter()
        .map(|row| (row.message.ts, row.message.id.canonical_string()))
        .collect();
    seen.extend(rest);
    assert_each_once(&seen, 5_002);
    let shown: Vec<String> = seen.into_iter().map(|(_, id)| id).collect();
    assert_eq!(shown, h.ids(CROWDED).await, "the store's order");
}

/// R1, as the lead's decision in the spec says: only a page that its last
/// fetch ends leaves out the oldest stored second. A page that WAHA fails
/// for keeps it, so a chat paints from the store offline (plan §2, rule 4).
/// Its cost is #235's.
#[tokio::test]
async fn a_page_that_waha_fails_for_keeps_the_oldest_stored_message() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let stored = h.ids(ARABIC_CHAT).await;
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");

    let page = within("a page", h.sync.history_page(h.chat(ARABIC_CHAT), None, 40))
        .await
        .expect("a page");

    assert!(page.incomplete && !page.at_start, "{page:?}");
    let shown: Vec<String> = page
        .messages
        .iter()
        .map(|row| row.message.id.canonical_string())
        .collect();
    assert_eq!(shown, stored);
}

// ---- M3-06e: what paging back stores sorts under its second (R1, R2) ----------------

/// The messages of a page, as `(ts, id)`, in page order.
fn seen_of(page: &HistoryPage) -> Vec<(i64, String)> {
    page.messages
        .iter()
        .map(|row| (row.message.ts, row.message.id.canonical_string()))
        .collect()
}

/// Spec M3-06e, AC2 (R1, case 2): a second has 100 messages, and the chat
/// one older. The store has WAHA's first 30 of that second, newest first,
/// as a page that ends inside it leaves them. A page that WAHA fails for
/// has what the store has, all 30 of them, as a page fills its oldest
/// second, and ends inside that second, the chat's oldest stored one. Once WAHA is back, paging back from it stores
/// the rest of that second under what the store had, and sees every
/// message once, in the store's order, the older one last.
#[tokio::test]
async fn paging_back_from_a_page_waha_failed_for_sees_the_rest_of_its_second() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let all = crowded_second(at, 100);
    let older = all.last().cloned().expect("the older message");
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    let split: Vec<Value> = all[70..100].iter().rev().cloned().collect();
    store_as_history(&h, &split).await;
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");

    let failed = within("a page", h.sync.history_page(h.chat(CROWDED), None, 20))
        .await
        .expect("a page");

    assert!(failed.incomplete && !failed.at_start, "{failed:?}");
    assert_eq!(failed.messages.len(), 30);
    assert!(failed.messages.iter().all(|row| row.message.ts == at));
    let from = failed.messages.last().map(cursor_of);
    let (rest, requests, at_start) = page_back_from(&h, CROWDED, from, 20).await;
    assert!(at_start, "{requests:?}");
    let mut seen = seen_of(&failed);
    seen.extend(rest);
    assert_each_once(&seen, 101);
    let shown: Vec<String> = seen.into_iter().map(|(_, id)| id).collect();
    assert_eq!(shown, h.ids(CROWDED).await, "the store's order");
    let oldest = full_ids(&[older]).into_iter().next().expect("an id");
    assert_eq!(shown.last(), Some(&oldest));
}

/// Spec M3-06e, AC3 (R1, case 3): a second has 30 more messages than one
/// call at 20 pages through ([`MAX_CROWDED_FETCHES`]), and the chat one
/// older and one newer. The store has the newer one and all of that second
/// but its oldest 30 in WAHA's order. A call at 20 ends at that cap inside
/// the second, as in [`paging_through_a_crowded_second_stops_at_its_own_cap`].
/// Paging back from it at 500 reaches the 30, which sort under what the
/// store had, and sees every message once, in the store's order, the older
/// one last.
#[tokio::test]
async fn paging_back_at_500_from_a_call_its_crowded_cap_ended_sees_every_message() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let reach = 20 + MAX_CROWDED_FETCHES * MAX_PAGE_LIMIT;
    let mut all = crowded_second(at, reach + 30);
    let older = all.last().cloned().expect("the older message");
    let newer = missed(CROWDED, "NEWER", at + 1);
    all.push(newer.clone());
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    let mut stored = vec![newer];
    stored.extend(all[30..30 + reach].iter().rev().cloned());
    store_as_history(&h, &stored).await;

    let first = within("a page", h.sync.history_page(h.chat(CROWDED), None, 20))
        .await
        .expect("a page");

    assert!(first.incomplete && !first.at_start, "{first:?}");
    assert_eq!(first.messages.len(), MAX_PAGE_LIMIT);
    assert_eq!(first.messages.last().map(|row| row.message.ts), Some(at));
    let from = first.messages.last().map(cursor_of);
    let limit = u32::try_from(MAX_PAGE_LIMIT).expect("small");
    let (rest, requests, at_start) = page_back_at(&h, CROWDED, from, limit, 40).await;
    assert!(at_start, "{requests:?}");
    assert!(
        requests
            .iter()
            .all(|count| *count <= MAX_FETCHES + MAX_CROWDED_FETCHES),
        "{requests:?}"
    );
    let mut seen = seen_of(&first);
    seen.extend(rest);
    assert_each_once(&seen, reach + 32);
    let shown: Vec<String> = seen.into_iter().map(|(_, id)| id).collect();
    assert_eq!(shown, h.ids(CROWDED).await, "the store's order");
    let oldest = full_ids(&[older]).into_iter().next().expect("an id");
    assert_eq!(shown.last(), Some(&oldest));
}

/// Spec M3-06e, R2: the chat's newest second has two messages and the
/// store has WAHA's newest of them, the chat's last message. A history
/// page stores the other under it, in the thread and in the inbox: the
/// chat's last message stays the one it was.
#[tokio::test]
async fn a_message_paged_back_into_the_newest_second_is_not_the_chats_last() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let at = START_S - 50_000;
    let older = missed(CROWDED, "OLDER", at - 1);
    let under = missed(CROWDED, "UNDER", at);
    let last = missed(CROWDED, "LAST", at);
    h.mock
        .store_messages(SESSION, vec![older, under, last.clone()])
        .expect("stores");
    store_as_history(&h, &[last]).await;
    let last = h.stored_row(CROWDED, "LAST").await;

    let page = within("a page", h.sync.history_page(h.chat(CROWDED), None, 20))
        .await
        .expect("a page");

    let shown: Vec<String> = seen_of(&page).into_iter().map(|(_, id)| id).collect();
    let id = |bare: &str| format!("false_{CROWDED}_{bare}");
    assert_eq!(shown, [id("LAST"), id("UNDER"), id("OLDER")]);
    let (key, chat) = (h.session.clone(), h.chat(CROWDED).chat_id);
    let row = h
        .store
        .read(move |conn| chats_repo::get(conn, &key, &chat))
        .await
        .expect("reads")
        .expect("the chat");
    assert_eq!(row.chat.last_msg_pk, Some(last.pk));
}

// ---- M3-06c: a new first sync clears gap_failed (R3) -------------------------------

/// The accounts the session logs in as.
const ACCOUNT_A: &str = "15550000001@c.us";
const ACCOUNT_B: &str = "15550000002@c.us";

/// Stores that the session is logged in as `phone`, as `sessions` does for
/// its `me`: what another account stored is kept apart, and what this one
/// stored before comes back, its `sync_state` row too.
async fn log_in_as(h: &Harness, phone: &str) {
    let (key, id) = (h.session.clone(), ChatId::parse(phone).expect("an id"));
    h.store
        .write(move |conn| accounts::claim(conn, &key, &id, None))
        .await
        .expect("claims");
}

/// Whether the session's machine says its last gap-fill failed.
fn gap_failed(h: &Harness) -> bool {
    h.sync
        .shared
        .machines()
        .get(&h.session)
        .is_some_and(|machine| machine.gap_failed)
}

/// A reconnect whose gap-fill fails on its first page: the session is
/// `Idle`, its gap open.
async fn fail_a_gap_fill(h: &mut Harness) {
    h.mock
        .fault("/api/{session}/chats/all/messages", Fault::status(500))
        .expect("faults");
    fill_the_gap(h).await;
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);
    assert!(gap_failed(h));
}

/// Stores `config` as the session's config.
async fn set_session_config(h: &Harness, config: Value) {
    let key = h.session.clone();
    h.store
        .write(move |conn| {
            let mut row = sessions_repo::get(conn, &key)?.expect("stored");
            row.config_json = Some(config.to_string());
            sessions_repo::upsert(conn, &row)
        })
        .await
        .expect("stores");
}

/// AC3 (R3): account A's gap-fill failed, then B logs in: B has no
/// `sync_state` row, so `WORKING` runs its first sync, which clears
/// `gap_failed`. A's failure no longer holds the session: once it can't
/// serve chats for a while, `WORKING` makes it `Live` again.
#[tokio::test]
async fn a_first_sync_after_a_failed_gap_fill_clears_gap_failed() {
    let mut h = Harness::start(MockConfig::default()).await;
    log_in_as(&h, ACCOUNT_A).await;
    h.first_sync().await;
    fail_a_gap_fill(&mut h).await;
    log_in_as(&h, ACCOUNT_B).await;
    assert_eq!(h.state().await, None, "B isn't synced");

    h.sync.on_output(h.server(), &working()).await;
    h.until(SyncPhase::Initial).await;
    h.until(SyncPhase::Live).await;
    within("the first sync ends", h.sync.settle()).await;

    assert!(!gap_failed(&h));
    set_session_config(&h, json!({ "gows": { "storage": { "messages": false } } })).await;
    h.sync.on_output(h.server(), &working()).await;
    h.until(SyncPhase::Unavailable(Unavailable::GowsStorage))
        .await;
    within("the step ends", h.sync.settle()).await;
    set_session_config(&h, json!({ "debug": false })).await;
    h.sync.on_output(h.server(), &working()).await;
    within("the step ends", h.sync.settle()).await;
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Live);
}

/// R3: a first sync clears `gap_failed` once it stores its row, not when it
/// starts. One that fails partway stores none, so the flag still tells of
/// the row that is stored. Here A's gap-fill failed, B's first sync fails
/// partway, and A logs in again: A's row comes back with its gap open, and
/// `WORKING` holds the session `Idle` until a gap-fill fills that gap.
#[tokio::test]
async fn a_first_sync_that_fails_partway_leaves_gap_failed_as_it_was() {
    let mut h = Harness::start(MockConfig::default()).await;
    log_in_as(&h, ACCOUNT_A).await;
    h.first_sync().await;
    fail_a_gap_fill(&mut h).await;
    let gap = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert!(gap.is_some(), "A's gap is open");
    log_in_as(&h, ACCOUNT_B).await;
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");

    h.sync.on_output(h.server(), &working()).await;
    h.until(SyncPhase::Initial).await;
    h.until(SyncPhase::Idle).await;
    within("the first sync ends", h.sync.settle()).await;

    assert_eq!(h.state().await, None, "B isn't synced");
    assert!(gap_failed(&h), "it still tells of A's gap");
    log_in_as(&h, ACCOUNT_A).await;
    let back = h.state().await.and_then(|state| state.gap_fill_cursor);
    assert_eq!(back, gap, "A's gap is back");
    h.sync.on_output(h.server(), &working()).await;
    within("the step ends", h.sync.settle()).await;
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);

    h.reconnect().await;
    assert!(!gap_failed(&h));
    let state = h.state().await.expect("synced");
    assert_eq!(state.gap_fill_cursor, None, "A's gap is filled");
}

// ---- M3-06c: what #223 left uncovered (AC4) -------------------------------------

/// Deletes the session as `sessions` stores that its server deleted it: the
/// UI hears it, and so does sync.
async fn remove_session(h: &Harness) {
    let key = h.session.clone();
    h.changes
        .write(move |conn| {
            let removed = crate::sessions::forget_session(conn, key, CLOCK_START_MS)?;
            Ok(((), removed.into_iter().collect()))
        })
        .await
        .expect("deletes");
}

/// AC4: a session removed while a history page waits for WAHA's answer
/// leaves no machine once the call returns: history asks WAHA outside the
/// session's machine, and makes none. Today's behaviour, pinned too: the
/// call doesn't hear of the removal. Its pages store nothing, so it asks
/// again until its last fetch, and returns an empty page that says it is
/// incomplete.
#[tokio::test]
async fn removing_a_session_during_a_history_page_leaves_no_machine() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    let asked = h.probe.asked().len();
    let (held, release) = h.probe.hold(Asked::is_chat, 1);
    let call = {
        let (sync, chat) = (h.sync.clone(), h.chat(ARABIC_CHAT));
        tokio::spawn(async move { sync.history_page(chat, None, 40).await })
    };
    within("the page is asked for", held).await.expect("held");
    remove_session(&h).await;
    within("the session's task ends", h.sync.settle()).await;
    assert!(!h.sync.has_machine(&h.session));

    release.notify_one();
    let ended = within("the call ends", call).await.expect("joins");

    assert!(!h.sync.has_machine(&h.session), "{ended:?}");
    let page = ended.expect("a page");
    assert!(page.messages.is_empty(), "{page:?}");
    assert!(page.incomplete, "{page:?}");
    let after = h.probe.asked().split_off(asked);
    assert!(after.iter().all(Asked::is_chat), "{after:?}");
    assert_eq!(after.len(), MAX_FETCHES, "{after:?}");
}

/// AC4: a trigger that comes after `forget`, as a `WORKING` status of the
/// removed session that was on its way, makes an idle machine for it again,
/// with no task, that asks for nothing and tells nothing: the store has no
/// session to sync. Today's behaviour, pinned: the machine stays until the
/// engine stops. A resync of its server doesn't list it.
#[tokio::test]
async fn a_trigger_after_forget_makes_an_idle_machine_that_asks_for_nothing() {
    let mut h = Harness::start(MockConfig::default()).await;
    h.first_sync().await;
    remove_session(&h).await;
    within("the session's task ends", h.sync.settle()).await;
    assert!(!h.sync.has_machine(&h.session));
    h.drain();
    let (asked, requests) = (h.probe.asked().len(), h.mock.requests().len());

    h.sync.on_output(h.server(), &working()).await;
    within("the step ends", h.sync.settle()).await;

    assert!(h.sync.has_machine(&h.session), "a machine again");
    assert_eq!(h.sync.phase(&h.session), SyncPhase::Idle);
    let has_task = h
        .sync
        .shared
        .machines()
        .get(&h.session)
        .is_some_and(|machine| machine.task.is_some());
    assert!(!has_task);
    h.sync.on_resynced(h.server()).await;
    within("nothing runs", h.sync.settle()).await;
    assert_eq!(h.probe.asked().len(), asked, "nothing is asked");
    assert_eq!(h.mock.requests().len(), requests);
    let (_, progress) = h.drain();
    assert_eq!(progress, [], "nothing is told");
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

    /// AC4 (R4) in the running core: removing a server stops the sync of
    /// its sessions and drops their machines.
    #[tokio::test]
    async fn removing_a_server_drops_the_sync_of_its_sessions() {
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
        within("the first sync", async {
            loop {
                if let Some(UiEvent::SyncProgress {
                    session: s, phase, ..
                }) = events.recv().await
                    && s == session
                    && phase == SyncPhase::Live
                {
                    return;
                }
            }
        })
        .await;
        assert!(app.sync().has_machine(&session));

        within("the remove", app.servers().remove(server.id))
            .await
            .expect("removes");
        within("the session is removed", async {
            loop {
                if let Some(UiEvent::SessionRemoved { session: s }) = events.recv().await
                    && s == session
                {
                    return;
                }
            }
        })
        .await;

        assert!(!app.sync().has_machine(&session));
        drop(app);
    }
}
