//! The inbox and its threads against `waha-mock`, a real `store.db`, ingest
//! and the sync engine (spec M3-08, test plan). Nothing sleeps. The core asks
//! the mock through a probe that records each call and can hold one.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use switchloft_store::Store;
use switchloft_store::repo::chats::{self, HeadCursor};
use switchloft_store::repo::messages;
use switchloft_store::repo::reactions::{self, Reaction};
use switchloft_store::repo::servers::{self as servers_repo, Server};
use switchloft_store::repo::sessions::{self as sessions_repo, Session};
use switchloft_store::repo::settings;
use tokio::sync::{Notify, mpsc, oneshot};
use tokio::time::timeout;
use waha_api::{ApiKey, ClientConfig, MessagesQuery, RateLimit, RetryPolicy, Url, WahaClient};
use waha_mock::fixtures::tenk;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, ME, ME_LID, SESSION};
use waha_mock::{CLOCK_START_MS, DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer, Seed};
use waha_types::{Engine, ServerId, SessionStatus, Tier, WaMessage, WahaVersion};

use super::*;
use crate::events::{StoredMessage, UiEvent};
use crate::normalize::Normalizer;
use crate::sync::SyncPhase;
use crate::sync::engine::LastEventTs;
use crate::sync::ingest::{Ingest, Origin, TxHook};
use crate::sync::remote::Call;

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(60);

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-inbox-{}-{}",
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

/// A clock that stands still unless a test moves it.
struct ManualClock(Mutex<SystemTime>);

impl ManualClock {
    fn new() -> Arc<Self> {
        let start = SystemTime::UNIX_EPOCH + Duration::from_millis(CLOCK_START_MS as u64);
        Arc::new(Self(Mutex::new(start)))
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

/// One call to WAHA.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Asked {
    Overview,
    Chat { chat: String, query: MessagesQuery },
    All,
    Read { chat: String },
}

impl Asked {
    /// A page of the chat's history: older than a time.
    fn is_history_of(&self, of: &str) -> bool {
        matches!(self, Self::Chat { chat, query } if chat == of && query.timestamp_lte.is_some())
    }
}

/// Holds the first call that `matches` until the test releases it.
struct Hold {
    matches: Box<dyn Fn(&Asked) -> bool + Send>,
    reached: oneshot::Sender<()>,
    release: Arc<Notify>,
}

/// [`Remote`] over a client of the mock, recording each call.
struct Probe {
    client: WahaClient,
    asked: Mutex<Vec<Asked>>,
    hold: Mutex<Option<Hold>>,
}

impl Probe {
    fn asked(&self) -> Vec<Asked> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Holds the next call that `matches`. The first receiver ends once it
    /// is held; notify the second to let it go on.
    fn hold(
        &self,
        matches: impl Fn(&Asked) -> bool + Send + 'static,
    ) -> (oneshot::Receiver<()>, Arc<Notify>) {
        let (reached, held) = oneshot::channel();
        let release = Arc::new(Notify::new());
        let hold = Hold {
            matches: Box::new(matches),
            reached,
            release: Arc::clone(&release),
        };
        *self.hold.lock().unwrap_or_else(PoisonError::into_inner) = Some(hold);
        (held, release)
    }

    /// Records the call. Returns what to wait for when it is held.
    fn record(&self, asked: Asked) -> Option<Arc<Notify>> {
        let held = {
            let mut hold = self.hold.lock().unwrap_or_else(PoisonError::into_inner);
            if hold.as_ref().is_some_and(|hold| (hold.matches)(&asked)) {
                hold.take()
            } else {
                None
            }
        };
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(asked);
        held.map(|hold| {
            let _ = hold.reached.send(());
            hold.release
        })
    }
}

async fn wait_for(release: Option<Arc<Notify>>) {
    if let Some(release) = release {
        release.notified().await;
    }
}

impl Remote for Probe {
    fn overview(
        &self,
        session: &SessionKey,
        limit: u32,
        offset: u32,
    ) -> Call<Vec<waha_api::ChatSummary>> {
        let held = self.record(Asked::Overview);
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
        let held = self.record(Asked::All);
        let (client, name) = (self.client.clone(), session.name.clone());
        Box::pin(async move {
            wait_for(held).await;
            Ok(client.all_messages(&name, gte, limit, offset).await?)
        })
    }

    fn read_chat(&self, session: &SessionKey, chat: &ChatId) -> Call<()> {
        let held = self.record(Asked::Read {
            chat: chat.to_string(),
        });
        let (client, name, chat) = (self.client.clone(), session.name.clone(), chat.clone());
        Box::pin(async move {
            wait_for(held).await;
            client.read_chat(&name, &chat, None, None).await?;
            Ok(())
        })
    }
}

// ---- The harness -------------------------------------------------------------

const VERSION: &str = "2026.10.1";

/// The session's color in its row.
const COLOR: u8 = 4;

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
    client.set_server_version(Some(VERSION.parse::<WahaVersion>().expect("a version")));
    client
}

/// The inbox over a store with one GOWS server, the mock, and its
/// `default` session `WORKING`, logged in as the mock's account.
struct Harness {
    mock: MockHandle,
    store: Store,
    session: SessionKey,
    ingest: Ingest,
    sync: SyncEngine,
    inbox: Inbox,
    events: mpsc::Receiver<UiEvent>,
    probe: Arc<Probe>,
    _dir: TempDir,
}

impl Harness {
    async fn start(seed: Seed) -> Self {
        let config = MockConfig {
            seed,
            ..MockConfig::default()
        };
        let mock = MockServer::start(config).await.expect("the mock starts");
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let server = ServerId::new();
        let row = Server {
            id: server,
            name: "mock".to_owned(),
            base_url: mock.base_url().to_owned(),
            engine: Engine::Gows,
            version: Some(VERSION.parse().expect("a version")),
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
            me_id: Some(ME.parse().expect("an id")),
            me_lid: Some(ME_LID.parse().expect("an id")),
            me_pushname: Some("Switchloft Mock".to_owned()),
            metadata_json: None,
            config_json: Some(json!({ "debug": false }).to_string()),
            config_hash: None,
            color: Some(COLOR),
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
        let clock = ManualClock::new();
        let probe = Arc::new(Probe {
            client: client(&mock),
            asked: Mutex::default(),
            hold: Mutex::default(),
        });
        let (sender, events) = mpsc::channel(1 << 16);
        let changes = Changes::new(store.clone(), sender);
        let normalizer = Normalizer::with_changes(changes.clone());
        let hooks: Vec<Arc<dyn TxHook>> = vec![Arc::new(LastEventTs)];
        let clock: Arc<dyn Clock> = clock;
        let ingest =
            Ingest::start_with(changes.clone(), normalizer, hooks, None, Arc::clone(&clock));
        let caps = Arc::new(Caps::new());
        let remote: Arc<dyn Remote> = Arc::clone(&probe) as Arc<dyn Remote>;
        let sync = SyncEngine::start(
            changes.clone(),
            ingest.clone(),
            Arc::clone(&caps),
            Arc::clone(&remote),
            Arc::clone(&clock),
        );
        let media = crate::media::MediaLookup::new(
            switchloft_media::cache::MediaCache::new(dir.0.join("cache")),
            Arc::clone(&caps),
        );
        let inbox = Inbox::new(changes, sync.clone(), caps, remote, clock, media);
        Self {
            mock,
            store,
            session,
            ingest,
            sync,
            inbox,
            events,
            probe,
            _dir: dir,
        }
    }

    fn chat(&self, id: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: ChatId::parse(id).expect("a chat id"),
        }
    }

    /// The first sync, as after the first connect, until the session is
    /// live.
    async fn first_sync(&mut self) {
        self.sync.on_resynced(self.session.server).await;
        let session = self.session.clone();
        within("the first sync", async {
            loop {
                let event = self.events.recv().await.expect("the channel is open");
                if let UiEvent::SyncProgress {
                    session: told,
                    chat: None,
                    phase: SyncPhase::Live,
                    ..
                } = event
                    && told == session
                {
                    return;
                }
            }
        })
        .await;
    }

    /// Stores `messages` as a page of history.
    async fn store_history(&self, messages: &[Value]) {
        let messages: Vec<WaMessage> = messages
            .iter()
            .map(|message| serde_json::from_value(message.clone()).expect("a message"))
            .collect();
        self.ingest
            .page(
                self.session.clone(),
                Engine::Gows,
                Origin::History,
                messages,
            )
            .await
            .expect("stores");
    }

    /// The stored message with this full id.
    async fn stored(&self, id: &str) -> StoredMessage {
        let (session, id) = (self.session.clone(), MessageId::parse(id).expect("an id"));
        self.store
            .read(move |conn| messages::get(conn, &session, &id))
            .await
            .expect("reads")
            .expect("stored")
    }

    /// The bare ids of every message of `chat` in the store.
    async fn stored_bares(&self, chat: &ChatRef) -> HashSet<String> {
        let chat = chat.clone();
        self.store
            .read(move |conn| {
                let mut ids = HashSet::new();
                let mut cursor = None;
                loop {
                    let page = messages::page(
                        conn,
                        &chat.session,
                        &chat.chat_id,
                        cursor,
                        Direction::Older,
                        500,
                    )?;
                    ids.extend(
                        page.items
                            .iter()
                            .map(|row| row.message.id.bare().to_owned()),
                    );
                    match page.next {
                        Some(next) => cursor = Some(next),
                        None => return Ok(ids),
                    }
                }
            })
            .await
            .expect("reads")
    }

    /// How many history pages of `chat` were asked for so far.
    fn history_asks(&self, chat: &str) -> usize {
        let asked = self.probe.asked();
        asked
            .iter()
            .filter(|asked| asked.is_history_of(chat))
            .count()
    }

    /// The chat's stored unread counts.
    async fn unread(&self, chat: &ChatRef) -> (u32, u32) {
        let chat = chat.clone();
        let row = self
            .store
            .read(move |conn| chats::get(conn, &chat.session, &chat.chat_id))
            .await
            .expect("reads")
            .expect("stored");
        (row.chat.unread, row.chat.unread_mentions)
    }

    /// [`CHAT`] with a hole a head refresh that stopped short left: WAHA
    /// has 200 texts, `M0000` to `M0199`, one a second; the store has the
    /// oldest 50 and the newest 50, and the head cursor says the refresh
    /// goes on at offset 50 towards `M0049`.
    async fn store_with_hole(&self) {
        let all = texts(CHAT, "M", 200, START_S - 1_000);
        self.mock
            .store_messages(SESSION, all.clone())
            .expect("stores");
        self.store_history(&all[..50]).await;
        self.store_history(&all[150..]).await;
        let (key, id) = (self.session.clone(), ChatId::parse(CHAT).expect("an id"));
        let newest_before = START_S - 1_000 + 49;
        self.store
            .write(move |conn| {
                let head = HeadCursor {
                    newest: newest_before,
                    offset: 50,
                };
                chats::set_head_cursor(conn, &key, &id, Some(head))
            })
            .await
            .expect("keeps where it goes on");
    }

    /// Every progress event of a jump in `chat` told so far, as `(done,
    /// total)`.
    fn jump_progress(&mut self, chat: &ChatRef) -> Vec<(u32, u32)> {
        let mut seen = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            if let UiEvent::SyncProgress {
                session,
                chat: Some(id),
                done,
                total,
                ..
            } = event
                && session == chat.session
                && id == chat.chat_id
            {
                seen.push((done, total));
            }
        }
        seen
    }
}

/// An incoming text in a direct chat at `at` (Unix seconds).
fn text(chat: &str, wa_id: &str, at: i64) -> Value {
    json!({
        "id": format!("false_{chat}_{wa_id}"), "timestamp": at, "from": chat, "fromMe": false,
        "to": ME, "body": format!("text {wa_id}"), "hasMedia": false, "ack": 2, "_data": {},
    })
}

/// `count` texts in `chat`, one a second from `from`, oldest first.
fn texts(chat: &str, tag: &str, count: i64, from: i64) -> Vec<Value> {
    (0..count)
        .map(|n| text(chat, &format!("{tag}{n:04}"), from + n))
        .collect()
}

/// A chat only these tests write.
const CHAT: &str = "55555550001@c.us";

const START_S: i64 = CLOCK_START_MS / 1000;

/// The bare ids of a page's messages, in page order.
fn bares(page: &MessagePage) -> Vec<String> {
    page.items
        .iter()
        .map(|item| item.id.bare().to_owned())
        .collect()
}

/// Where the stored row `pk` sorts: its cursor.
async fn cursor_at(h: &Harness, pk: MessagePk) -> MessageCursor {
    h.store
        .read(move |conn| messages::cursor_of(conn, pk))
        .await
        .expect("reads")
        .expect("stored")
}

/// Whether a page is in the store's strict `(ts, ord, pk)` order, oldest
/// first (spec M3-06e).
async fn is_oldest_first(h: &Harness, page: &MessagePage) -> bool {
    let pks: Vec<MessagePk> = page.items.iter().map(|item| item.pk).collect();
    let cursors = h
        .store
        .read(move |conn| {
            pks.into_iter()
                .map(|pk| messages::cursor_of(conn, pk))
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .expect("reads");
    cursors.iter().all(Option::is_some) && cursors.windows(2).all(|pair| pair[0] < pair[1])
}

// ---- Names (R6, R7) ----------------------------------------------------------

/// Research contacts §8.1, as far as the store knows names: a name, then
/// the phone number, then the LID's own number.
#[test]
fn a_display_name_is_the_name_then_the_phone_then_the_lid() {
    let id = |text: &str| ChatId::parse(text).expect("an id");
    let phone = id("15550001111@c.us");
    assert_eq!(display_name(&phone, Some("Sara")), "Sara");
    assert_eq!(display_name(&phone, Some("  ")), "+15550001111", "blank");
    assert_eq!(display_name(&phone, None), "+15550001111");
    assert_eq!(
        display_name(&id("100000000000044@lid"), None),
        "100000000000044"
    );
    assert_eq!(
        display_name(&id("120363000000000001@g.us"), None),
        "120363000000000001"
    );
}

// ---- The inbox (R2, R6) ------------------------------------------------------

/// R6: each row has its chat's name, kind, session and color, the last
/// message as its preview with the sender in a group, the counts, and
/// whether it is muted now. Archived chats wait for their filter.
#[tokio::test]
async fn an_inbox_row_has_what_the_list_shows() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let (group, arabic) = (h.chat(GROUP_CHAT), h.chat(ARABIC_CHAT));
    let (key, id) = (h.session.clone(), arabic.chat_id.clone());
    h.store
        .write(move |conn| {
            chats::set_unread(conn, &key, &id, 3, 1)?;
            chats::set_muted_until(conn, &key, &id, Some(START_S + 3_600))
        })
        .await
        .expect("counts and mutes");

    let page = h
        .inbox
        .inbox(InboxQuery {
            limit: 50,
            ..InboxQuery::default()
        })
        .await
        .expect("a page");
    assert_eq!(page.next, None);
    let row = |chat: &ChatRef| {
        page.items
            .iter()
            .find(|row| row.chat == *chat)
            .unwrap_or_else(|| panic!("{chat:?} in {:?}", page.items))
            .clone()
    };
    let in_order = page
        .items
        .windows(2)
        .all(|pair| pair[0].last_ts >= pair[1].last_ts);
    assert!(in_order, "newest first");

    let team = row(&group);
    assert_eq!(team.kind, ChatKind::Group);
    assert_eq!(team.display_name, "Switchloft Team");
    assert_eq!(team.session_color, Some(COLOR));
    assert_eq!(
        (team.unread, team.unread_mentions, team.muted),
        (0, 0, false)
    );
    assert_eq!(
        team.preview,
        Some(Preview {
            kind: MessageKind::Text,
            text: Some("Lunch after?".to_owned()),
            from_me: false,
            sender_name: Some("Alex Rivera".to_owned()),
            ack: Some(Ack::Device),
            revoked: false,
        })
    );

    let layla = row(&arabic);
    assert_eq!(layla.kind, ChatKind::Direct);
    assert_eq!(layla.display_name, "ليلى حسن");
    assert_eq!(
        (layla.unread, layla.unread_mentions, layla.muted),
        (3, 1, true)
    );
    let preview = layla.preview.expect("a preview");
    assert_eq!(preview.kind, MessageKind::Voice);
    assert_eq!(preview.sender_name, None, "a direct chat has one sender");
    assert_eq!(layla.avatar_path, None);
}

/// R2: an inbox page has at most 200 chats, however many are asked for,
/// and a cursor to the rest.
#[tokio::test]
async fn an_inbox_page_has_at_most_200_chats() {
    let h = Harness::start(Seed::Builtin).await;
    let key = h.session.clone();
    h.store
        .write(move |conn| {
            for n in 0..205 {
                let chat = Chat {
                    session: key.clone(),
                    chat_id: ChatId::parse(&format!("5555556{n:04}@c.us")).expect("an id"),
                    name: None,
                    avatar_media: None,
                    last_msg_pk: None,
                    last_ts: START_S - n,
                    unread: 0,
                    unread_mentions: 0,
                    archived: false,
                    pinned: false,
                    muted_until: None,
                    draft: None,
                    raw_json: None,
                };
                chats::upsert(conn, &chat)?;
            }
            Ok(())
        })
        .await
        .expect("stores 205 chats");
    let query = |cursor, limit| InboxQuery {
        cursor,
        limit,
        ..InboxQuery::default()
    };

    let first = h.inbox.inbox(query(None, 500)).await.expect("a page");
    assert_eq!(first.items.len(), 200, "R2's most");
    assert!(first.next.is_some(), "more to come");
    let rest = h.inbox.inbox(query(first.next, 500)).await.expect("a page");
    assert_eq!(rest.items.len(), 5);
    assert_eq!(rest.next, None);
}

/// R2: the query's filters and cursor reach the store: a limit of 2 pages
/// the inbox, and 0 counts as 1.
#[tokio::test]
async fn the_inbox_pages_by_its_query() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let query = |cursor, limit| InboxQuery {
        sessions: vec![h.session.clone()],
        cursor,
        limit,
        ..InboxQuery::default()
    };
    let all = h.inbox.inbox(query(None, 500)).await.expect("a page");
    assert!(all.items.len() >= 3, "{:?}", all.items);
    let first = h.inbox.inbox(query(None, 2)).await.expect("a page");
    assert_eq!(first.items, all.items[..2]);
    let second = h.inbox.inbox(query(first.next, 2)).await.expect("a page");
    assert_eq!(second.items[0], all.items[2]);
    let one = h.inbox.inbox(query(None, 0)).await.expect("a page");
    assert_eq!(one.items.len(), 1);
    let groups = InboxQuery {
        groups_only: true,
        limit: 50,
        ..InboxQuery::default()
    };
    let groups = h.inbox.inbox(groups).await.expect("a page");
    let kinds: BTreeSet<_> = groups.items.iter().map(|row| row.kind as u8).collect();
    assert_eq!(kinds, BTreeSet::from([ChatKind::Group as u8]));
}

/// Spec M3-08b, AC3: an inbox limit of 0 counts as 1: the page has the
/// newest chat, and a cursor to the rest.
#[tokio::test]
async fn an_inbox_limit_of_0_counts_as_1() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let query = |limit| InboxQuery {
        limit,
        ..InboxQuery::default()
    };
    let all = h.inbox.inbox(query(50)).await.expect("a page");
    assert!(all.items.len() >= 2, "{:?}", all.items);

    let one = h.inbox.inbox(query(0)).await.expect("a page");
    assert_eq!(one.items, all.items[..1]);
    assert!(one.next.is_some(), "more to come");
}

// ---- Chat rows (spec M3-09, R11) ---------------------------------------------

/// A chat of `session` for [`chat_world`].
fn plain_chat(session: &SessionKey, id: &str, last_ts: i64) -> Chat {
    Chat {
        session: session.clone(),
        chat_id: ChatId::parse(id).expect("an id"),
        name: None,
        avatar_media: None,
        last_msg_pk: None,
        last_ts,
        unread: 0,
        unread_mentions: 0,
        archived: false,
        pinned: false,
        muted_until: None,
        draft: None,
        raw_json: None,
    }
}

/// The builtin seed after its first sync, with more chats for every filter
/// (an unread one, archived ones, a status chat, a channel and a second
/// session with a group), and every stored chat. Returns the second session.
async fn chat_world(h: &mut Harness) -> (SessionKey, Vec<ChatRef>) {
    h.first_sync().await;
    let work = SessionKey {
        server: h.session.server,
        name: "work".to_owned(),
    };
    let (key, other) = (h.session.clone(), work.clone());
    h.store
        .write(move |conn| {
            let session = Session {
                key: other.clone(),
                status: SessionStatus::Working,
                status_data_json: None,
                status_at: None,
                me_id: None,
                me_lid: None,
                me_pushname: None,
                metadata_json: None,
                config_json: None,
                config_hash: None,
                color: Some(1),
                last_activity_at: None,
                me_jid: None,
                assigned_worker: None,
                me_restrictions_json: None,
            };
            sessions_repo::upsert(conn, &session)?;
            for (session, id, ts, unread, archived) in [
                (&key, "55555550011@c.us", START_S + 5, 2, false),
                (&key, "55555550012@c.us", START_S + 5, 0, true),
                (&key, "120363000000000099@g.us", START_S + 4, 1, true),
                (&key, "status@broadcast", START_S + 9, 3, false),
                (&key, "120363000000000098@newsletter", START_S + 8, 1, false),
                (&other, "55555550011@c.us", START_S + 5, 0, false),
                (&other, "120363000000000097@g.us", START_S + 3, 4, false),
            ] {
                let chat = plain_chat(session, id, ts);
                chats::upsert(conn, &chat)?;
                chats::set_unread(conn, session, &chat.chat_id, unread, 0)?;
                chats::set_archived(conn, session, &chat.chat_id, archived)?;
            }
            Ok(())
        })
        .await
        .expect("stores the chats");
    let every = h
        .store
        .read(|conn| chats::page(conn, &chats::ChatFilter::All, None, 500))
        .await
        .expect("reads")
        .items
        .into_iter()
        .map(|stored| ChatRef {
            session: stored.chat.session,
            chat_id: stored.chat.chat_id,
        })
        .collect();
    (work, every)
}

/// AC7 (R11): for every filter and a set of sessions, `chat_rows` of every
/// stored chat, in another order, with one that isn't stored, gives
/// exactly the rows that `inbox` gives, in its order.
#[tokio::test]
async fn chat_rows_lists_exactly_what_the_inbox_lists() {
    let mut h = Harness::start(Seed::Builtin).await;
    let (work, mut every) = chat_world(&mut h).await;
    every.reverse();
    every.push(h.chat("55555559999@c.us"));
    let session_sets = [
        Vec::new(),
        vec![h.session.clone()],
        vec![work.clone()],
        vec![work.clone(), h.session.clone()],
    ];
    let mut listed = 0;
    for sessions in session_sets {
        for (unread_only, groups_only, archived) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, false),
            (false, true, true),
        ] {
            // Nothing stores labels before #140, so a label lists nothing
            // here: the store's own test covers labels.
            for label_id in [None, Some("1".to_owned())] {
                let query = InboxQuery {
                    sessions: sessions.clone(),
                    unread_only,
                    groups_only,
                    label_id,
                    archived,
                    cursor: None,
                    limit: MAX_INBOX_LIMIT,
                };
                let page = h.inbox.inbox(query.clone()).await.expect("a page");
                assert_eq!(page.next, None, "one page has them all");
                // The cursor and limit of the query don't count.
                let paged = InboxQuery {
                    cursor: Some(ChatCursor {
                        last_ts: 0,
                        pk: ChatPk::new(0),
                    }),
                    limit: 1,
                    ..query.clone()
                };
                let rows = h.inbox.chat_rows(paged, every.clone()).await.expect("rows");
                assert_eq!(rows, page.items, "{query:?}");
                listed += usize::from(!rows.is_empty());
            }
        }
    }
    assert!(listed >= 20, "most filters list something: {listed}");
}

/// R11: a chat that isn't stored, a status chat and a channel are left
/// out, a chat asked for twice comes once, and no chats give no rows.
#[tokio::test]
async fn chat_rows_leaves_out_what_the_inbox_never_lists() {
    let mut h = Harness::start(Seed::Builtin).await;
    chat_world(&mut h).await;
    let group = h.chat(GROUP_CHAT);
    let asked = vec![
        h.chat("55555559999@c.us"),
        h.chat("status@broadcast"),
        h.chat("120363000000000098@newsletter"),
        group.clone(),
        group.clone(),
    ];
    let rows = h
        .inbox
        .chat_rows(InboxQuery::default(), asked)
        .await
        .expect("rows");
    let chats: Vec<ChatRef> = rows.into_iter().map(|row| row.chat).collect();
    assert_eq!(chats, [group]);
    let none = h.inbox.chat_rows(InboxQuery::default(), Vec::new()).await;
    assert_eq!(none.expect("rows"), Vec::new());
}

/// R11: at most 200 chats at a time; more is refused, not cut.
#[tokio::test]
async fn chat_rows_reads_at_most_200_chats() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let asked = |count: usize| -> Vec<ChatRef> {
        (0..count)
            .map(|n| h.chat(&format!("5555557{n:04}@c.us")))
            .collect()
    };
    let at_most = h.inbox.chat_rows(InboxQuery::default(), asked(200)).await;
    assert_eq!(at_most.expect("200 is allowed"), Vec::new());
    let more = h.inbox.chat_rows(InboxQuery::default(), asked(201)).await;
    assert!(matches!(more, Err(InboxError::TooManyChats)), "{more:?}");
}

/// R11: a row's `pk` is its chat's row id, and with `last_ts` it is the
/// inbox's order: both descending, strictly.
#[tokio::test]
async fn a_rows_pk_is_its_chats_number_and_the_inbox_order() {
    let mut h = Harness::start(Seed::Builtin).await;
    chat_world(&mut h).await;
    let page = h
        .inbox
        .inbox(InboxQuery {
            limit: MAX_INBOX_LIMIT,
            ..InboxQuery::default()
        })
        .await
        .expect("a page");
    assert!(page.items.len() >= 4, "{:?}", page.items);
    for row in &page.items {
        let (session, id) = (row.chat.session.clone(), row.chat.chat_id.clone());
        let stored = h
            .store
            .read(move |conn| chats::get(conn, &session, &id))
            .await
            .expect("reads")
            .expect("stored");
        assert_eq!(row.pk, stored.pk, "{:?}", row.chat);
    }
    let ordered = page
        .items
        .windows(2)
        .all(|pair| (pair[0].last_ts, pair[0].pk) > (pair[1].last_ts, pair[1].pk));
    assert!(ordered, "(last_ts, pk) descending");
}

// ---- A thread (R3) -----------------------------------------------------------

/// AC2 (R3): paging the 10k chat back to its start, then forward to its
/// end, returns each message once in each direction, oldest first on every
/// page, and the cursors end at both ends.
#[tokio::test]
async fn paging_the_10k_chat_both_ways_returns_each_message_once() {
    let mut h = Harness::start(Seed::TenK).await;
    h.first_sync().await;
    let chat = h.chat(tenk::CHAT_ID);

    let mut back = Vec::new();
    let mut cursor = None;
    let mut pages = 0;
    loop {
        let page = within(
            "an older page",
            h.inbox
                .messages(chat.clone(), cursor, Direction::Older, 100),
        )
        .await
        .expect("a page");
        assert!(is_oldest_first(&h, &page).await);
        pages += 1;
        assert!(pages <= 200, "it ends");
        let mut ids: Vec<_> = page.items.iter().map(|item| item.pk).collect();
        ids.reverse();
        back.extend(ids);
        match page.older {
            Some(older) => cursor = Some(older),
            None => break,
        }
    }
    assert_eq!(back.len(), tenk::MESSAGE_COUNT);
    let unique: HashSet<_> = back.iter().collect();
    assert_eq!(unique.len(), back.len(), "each message once going back");

    let mut forward = Vec::new();
    let mut cursor = None;
    loop {
        let page = h
            .inbox
            .messages(chat.clone(), cursor, Direction::Newer, 500)
            .await
            .expect("a page");
        assert!(is_oldest_first(&h, &page).await);
        forward.extend(page.items.iter().map(|item| item.pk));
        match page.newer {
            Some(newer) => cursor = Some(newer),
            None => break,
        }
    }
    assert_eq!(forward.len(), tenk::MESSAGE_COUNT);
    back.reverse();
    assert_eq!(forward, back, "the same messages, in the same order");
}

/// AC2 (R3): an older page that the store has only part of asks WAHA once,
/// and one that the store has whole asks nothing.
#[tokio::test]
async fn a_short_sqlite_page_asks_waha_once() {
    let mut h = Harness::start(Seed::TenK).await;
    h.first_sync().await;
    let chat = h.chat(tenk::CHAT_ID);
    // The first sync stored the newest 50.
    let newest = h
        .inbox
        .messages(chat.clone(), None, Direction::Newer, 500)
        .await
        .expect("a page");
    assert_eq!(newest.items.len(), 50);
    h.inbox.head_settled(&chat).await;
    let from_45 = cursor_at(&h, newest.items[45].pk).await;
    let from_10 = cursor_at(&h, newest.items[10].pk).await;

    let asked = h.history_asks(tenk::CHAT_ID);
    let whole = h
        .inbox
        .messages(chat.clone(), Some(from_45), Direction::Older, 20)
        .await
        .expect("a page");
    assert_eq!(whole.items.len(), 20);
    assert_eq!(h.history_asks(tenk::CHAT_ID), asked, "the store had it");

    let short = h
        .inbox
        .messages(chat.clone(), Some(from_10), Direction::Older, 100)
        .await
        .expect("a page");
    assert_eq!(short.items.len(), 100);
    assert!(is_oldest_first(&h, &short).await);
    assert_eq!(h.history_asks(tenk::CHAT_ID), asked + 1, "one request");
    let request = h
        .mock
        .requests()
        .into_iter()
        .filter(|request| {
            request
                .query
                .iter()
                .any(|(name, _)| name == "filter.timestamp.lte")
        })
        .count();
    assert_eq!(request, 1, "the mock's log has it once");
}

/// R3: the newest page comes from the store at once, while the head
/// refresh it starts runs in the background, call after call, until it
/// reaches the stored messages: 600 new ones are more than one call's 500.
#[tokio::test]
async fn the_newest_page_comes_from_the_store_and_the_head_refreshes_behind_it() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let chat = h.chat(ENGLISH_CHAT);
    let stored = h
        .inbox
        .messages(chat.clone(), None, Direction::Older, 5)
        .await
        .expect("a page");
    h.inbox.head_settled(&chat).await;
    let newer = texts(ENGLISH_CHAT, "HEAD", 600, START_S + 10);
    h.mock
        .store_messages(SESSION, newer.clone())
        .expect("stores");
    let (held, release) = h.probe.hold(|asked| {
        matches!(asked, Asked::Chat { chat, query } if chat == ENGLISH_CHAT && query.timestamp_lte.is_none())
    });

    let page = within(
        "the newest page",
        h.inbox.messages(chat.clone(), None, Direction::Older, 5),
    )
    .await
    .expect("a page");
    assert_eq!(
        page.items, stored.items,
        "from the store, while the refresh waits"
    );
    assert_eq!(page.newer, None);
    within("the refresh asks", held).await.expect("held");
    release.notify_one();
    within("the refresh", h.inbox.head_settled(&chat)).await;

    let ids = h.stored_bares(&chat).await;
    assert!(
        (0..600).all(|n| ids.contains(&format!("HEAD{n:04}"))),
        "all 600"
    );
}

/// R3: the newest page of a chat with nothing stored is the head refresh's
/// newest messages. It never races the refresh for them: a page that asked
/// WAHA for the same newest messages would find them stored by the refresh,
/// add nothing, and come back empty, as if the chat had none.
#[tokio::test]
async fn the_newest_page_of_a_chat_with_nothing_stored_has_its_newest_messages() {
    let h = Harness::start(Seed::Builtin).await;
    h.mock
        .store_messages(SESSION, texts(CHAT, "M", 30, START_S - 1_000))
        .expect("stores");
    // A request of the page's own size waits until the refresh is over.
    let (held, release) = h.probe.hold(
        |asked| matches!(asked, Asked::Chat { chat, query } if chat == CHAT && query.limit == 20),
    );
    let chat = h.chat(CHAT);
    let h = Arc::new(h);
    let mut page = {
        let (h, chat) = (Arc::clone(&h), chat.clone());
        tokio::spawn(async move { h.inbox.messages(chat, None, Direction::Older, 20).await })
    };
    let page = within("the newest page", async {
        tokio::select! {
            page = &mut page => page,
            reached = held => {
                reached.expect("held");
                h.inbox.head_settled(&chat).await;
                release.notify_one();
                page.await
            }
        }
    })
    .await
    .expect("ran")
    .expect("a page");
    let expected: Vec<String> = (10..30).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
    assert!(page.older.is_some(), "ten more");
}

/// The note on #71 from M3-06b: an older page from above a head refresh
/// that stopped short first lets the refresh fill the hole under it, so the
/// page has the messages in the hole instead of the older ones under it.
#[tokio::test]
async fn an_older_page_waits_for_the_head_refresh_to_fill_its_hole() {
    let h = Harness::start(Seed::Builtin).await;
    // A refresh stored the newest page and stopped before the next.
    h.store_with_hole().await;
    let chat = h.chat(CHAT);
    let above = h.stored(&format!("false_{CHAT}_M0150")).await;

    let page = within(
        "the older page",
        h.inbox
            .messages(chat, Some(above.cursor()), Direction::Older, 20),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (130..150).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
}

/// The note on #71 from M3-06b, going up: a newer page from under the hole
/// a head refresh that stopped short left, which the store can't fill
/// under it, first lets the refresh fill the hole, so the page has the
/// messages in the hole instead of jumping to the ones above it.
#[tokio::test]
async fn a_newer_page_from_below_a_hole_waits_for_the_refresh() {
    let h = Harness::start(Seed::Builtin).await;
    h.store_with_hole().await;
    let below = h.stored(&format!("false_{CHAT}_M0040")).await;

    let page = within(
        "the newer page",
        h.inbox
            .messages(h.chat(CHAT), Some(below.cursor()), Direction::Newer, 20),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (41..61).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
}

/// The note on #71 from M3-06b, going up: around a message under the hole
/// a head refresh that stopped short left, the newer side first lets the
/// refresh fill the hole, so it has the messages in the hole.
#[tokio::test]
async fn messages_around_below_a_hole_waits_for_the_refresh() {
    let h = Harness::start(Seed::Builtin).await;
    h.store_with_hole().await;
    let below = MessageId::parse(&format!("false_{CHAT}_M0045")).expect("an id");

    let page = within(
        "the page around",
        h.inbox.messages_around(h.chat(CHAT), below, 10),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (35..56).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
}

/// The note on #71 from M3-06b, going down: around a message above the
/// hole, the older side first lets the refresh fill the hole, so it has
/// the messages in the hole instead of the ones under it.
#[tokio::test]
async fn messages_around_above_a_hole_waits_for_the_refresh() {
    let h = Harness::start(Seed::Builtin).await;
    h.store_with_hole().await;
    let above = MessageId::parse(&format!("false_{CHAT}_M0155")).expect("an id");

    let page = within(
        "the page around",
        h.inbox.messages_around(h.chat(CHAT), above, 10),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (145..166).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
}

/// A page that waited for a head refresh that failed doesn't wait for
/// another: it has what the store has, across the hole, after one failed
/// request, not two. WAHA answers 503 to every request of the chat.
#[tokio::test]
async fn a_page_waits_once_for_a_refresh_that_fails() {
    let h = Harness::start(Seed::Builtin).await;
    h.store_with_hole().await;
    h.mock
        .fault(
            "/api/{session}/chats/{chat_id}/messages",
            Fault::status(503).times(100),
        )
        .expect("a fault");
    let above = h.stored(&format!("false_{CHAT}_M0150")).await;
    let heads = |h: &Harness| {
        let asked = h.probe.asked();
        asked
            .iter()
            .filter(|asked| matches!(asked, Asked::Chat { chat, query } if chat == CHAT && query.timestamp_lte.is_none()))
            .count()
    };

    let page = within(
        "the older page",
        h.inbox
            .messages(h.chat(CHAT), Some(above.cursor()), Direction::Older, 20),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (30..50).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected, "what the store has");
    assert_eq!(heads(&h), 1, "one refresh, which failed");
}

/// R3: the head refresh stays off the caller's path while the store fills
/// a page above the hole a refresh that stopped short left: such a page
/// never crosses it. The newest page and an older one from above the hole
/// come at once while the refresh is held; only a page that would reach the
/// hole waits for it, then has the messages that were in it.
#[tokio::test]
async fn a_page_the_store_fills_above_a_hole_does_not_wait_for_the_refresh() {
    /// Far longer than a read of the store; far shorter than [`WAIT`].
    const AT_ONCE: Duration = Duration::from_secs(10);

    let h = Harness::start(Seed::Builtin).await;
    h.store_with_hole().await;
    let (held, release) = h.probe.hold(
        |asked| matches!(asked, Asked::Chat { chat, query } if chat == CHAT && query.timestamp_lte.is_none()),
    );
    let chat = h.chat(CHAT);
    let range = |from: usize, to: usize| -> Vec<String> {
        (from..to).map(|n| format!("M{n:04}")).collect()
    };

    let newest = timeout(
        AT_ONCE,
        h.inbox.messages(chat.clone(), None, Direction::Older, 20),
    )
    .await
    .expect("the newest page doesn't wait for the refresh")
    .expect("a page");
    assert_eq!(bares(&newest), range(180, 200));
    within("the refresh asks", held).await.expect("held");

    let older = timeout(
        AT_ONCE,
        h.inbox
            .messages(chat.clone(), newest.older, Direction::Older, 20),
    )
    .await
    .expect("an older page above the hole doesn't wait either")
    .expect("a page");
    assert_eq!(bares(&older), range(160, 180));

    // Ten stored above the hole are fewer than the page: it waits.
    let h = Arc::new(h);
    let short = {
        let (h, chat, cursor) = (Arc::clone(&h), chat.clone(), older.older);
        tokio::spawn(async move { h.inbox.messages(chat, cursor, Direction::Older, 20).await })
    };
    release.notify_one();
    let short = within("the page under the refresh", short)
        .await
        .expect("ran")
        .expect("a page");
    assert_eq!(bares(&short), range(140, 160));
}

/// The note on #71 from M3-06b, in a race: the head refresh that the
/// newest page starts stores its first page, and leaves a hole under it,
/// after the page checked for a hole and before it reads the store. The
/// page doesn't have the 50 messages above the hole and 50 under it: it
/// waits for the refresh, then reads again.
#[tokio::test]
async fn the_newest_page_read_while_its_refresh_leaves_a_hole_waits_for_it() {
    let h = Harness::start(Seed::Builtin).await;
    let all = texts(CHAT, "M", 300, START_S - 1_000);
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    // The oldest 200 are stored: the newest 100 are two pages of the head.
    h.store_history(&all[..200]).await;
    let head_page = |offset: Option<u32>| {
        move |asked: &Asked| {
            matches!(asked, Asked::Chat { chat, query }
                if chat == CHAT && query.timestamp_lte.is_none() && query.offset == offset)
        }
    };
    let (first_held, first_release) = h.probe.hold(head_page(None));
    let (checked, paused) = oneshot::channel();
    let read = Arc::new(Notify::new());
    {
        let read = Arc::clone(&read);
        h.inbox.pause_before_read(async move {
            let _ = checked.send(());
            read.notified().await;
        });
    }
    let chat = h.chat(CHAT);
    let h = Arc::new(h);
    let page = {
        let (h, chat) = (Arc::clone(&h), chat.clone());
        tokio::spawn(async move { h.inbox.messages(chat, None, Direction::Older, 100).await })
    };
    // The page checked while the refresh waited for its first page.
    within("the refresh asks", first_held).await.expect("held");
    within("the page checks", paused).await.expect("paused");
    // The refresh stores its first page, and waits for its second.
    let (second_held, second_release) = h.probe.hold(head_page(Some(50)));
    first_release.notify_one();
    within("the refresh asks again", second_held)
        .await
        .expect("held");
    read.notify_one();
    second_release.notify_one();

    let page = within("the newest page", page)
        .await
        .expect("ran")
        .expect("a page");
    let expected: Vec<String> = (200..300).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
}

/// Spec M3-08b, AC1 (R1): the head refresh that the newest page starts
/// leaves a hole under its first page before the page reads its rows, then
/// fills the hole and ends after the rows are read, where the page used to
/// read the head cursor on its own. The page doesn't skip the hole: it reads
/// the head cursor right after the rows, in one store call, so it sees the
/// hole its rows cross.
#[tokio::test]
async fn the_newest_page_read_while_its_refresh_ends_does_not_skip_the_hole() {
    let h = Harness::start(Seed::Builtin).await;
    let all = texts(CHAT, "M", 300, START_S - 1_000);
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    // The oldest 200 are stored: the newest 100 are two pages of the head.
    h.store_history(&all[..200]).await;
    let head_page = |offset: Option<u32>| {
        move |asked: &Asked| {
            matches!(asked, Asked::Chat { chat, query }
                if chat == CHAT && query.timestamp_lte.is_none() && query.offset == offset)
        }
    };
    let (first_held, first_release) = h.probe.hold(head_page(None));
    let (checked, before_read) = oneshot::channel();
    let read = Arc::new(Notify::new());
    {
        let read = Arc::clone(&read);
        h.inbox.pause_before_read(async move {
            let _ = checked.send(());
            read.notified().await;
        });
    }
    let (rows_read, after_read) = oneshot::channel();
    let go_on = Arc::new(Notify::new());
    {
        let go_on = Arc::clone(&go_on);
        h.inbox.pause_after_read(async move {
            let _ = rows_read.send(());
            go_on.notified().await;
        });
    }
    let chat = h.chat(CHAT);
    let h = Arc::new(h);
    let page = {
        let (h, chat) = (Arc::clone(&h), chat.clone());
        tokio::spawn(async move { h.inbox.messages(chat, None, Direction::Older, 100).await })
    };
    // The page checked for a hole while the refresh waited for its first
    // page: there was none.
    within("the refresh asks", first_held).await.expect("held");
    within("the page checks", before_read)
        .await
        .expect("paused");
    // The refresh stores its first page, and leaves the hole under it.
    let (second_held, second_release) = h.probe.hold(head_page(Some(50)));
    first_release.notify_one();
    within("the refresh asks again", second_held)
        .await
        .expect("held");
    // The page reads 50 rows above the hole and 50 under it.
    read.notify_one();
    within("the page reads", after_read).await.expect("paused");
    // The refresh fills the hole and ends: its head cursor is gone.
    second_release.notify_one();
    within("the refresh", h.inbox.head_settled(&chat)).await;
    go_on.notify_one();

    let page = within("the newest page", page)
        .await
        .expect("ran")
        .expect("a page");
    let expected: Vec<String> = (200..300).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
}

/// Spec M3-08b, AC3: a thread page has at most 500 messages, however many
/// are asked for, both ways.
#[tokio::test]
async fn a_thread_page_has_at_most_500_messages() {
    let h = Harness::start(Seed::Builtin).await;
    let all = texts(CHAT, "M", 600, START_S - 1_000);
    for part in all.chunks(200) {
        h.store_history(part).await;
    }
    let chat = h.chat(CHAT);
    for limit in [501, 1_000, u32::MAX] {
        let newest = within(
            "the newest page",
            h.inbox
                .messages(chat.clone(), None, Direction::Older, limit),
        )
        .await
        .expect("a page");
        let expected: Vec<String> = (100..600).map(|n| format!("M{n:04}")).collect();
        assert_eq!(bares(&newest), expected, "older, {limit}");
        let oldest = h
            .inbox
            .messages(chat.clone(), None, Direction::Newer, limit)
            .await
            .expect("a page");
        let expected: Vec<String> = (0..500).map(|n| format!("M{n:04}")).collect();
        assert_eq!(bares(&oldest), expected, "newer, {limit}");
    }
}

/// R3: an older page that the store has nothing for, and whose history
/// call WAHA fails, comes back empty short of the start, with `older` the
/// cursor it was asked from. Asked again from there once WAHA is back, the
/// next page has the older messages.
#[tokio::test]
async fn an_older_page_can_be_empty_and_says_to_ask_again_from_its_cursor() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let chat = h.chat(CHAT);
    let at = START_S - 50_000;
    let newer = text(CHAT, "NEWER", at + 1);
    let mut all = texts(CHAT, "OLD", 5, at - 10);
    all.push(newer.clone());
    h.mock.store_messages(SESSION, all).expect("stores");
    h.store_history(&[newer]).await;
    let from = h.stored(&format!("false_{CHAT}_NEWER")).await.cursor();
    h.mock
        .fault("/api/{session}/chats/{chat}/messages", Fault::status(500))
        .expect("faults");

    let empty = within(
        "a page",
        h.inbox
            .messages(chat.clone(), Some(from), Direction::Older, 20),
    )
    .await
    .expect("a page");

    assert!(empty.items.is_empty(), "{:?}", bares(&empty));
    assert_eq!(empty.older, Some(from), "ask again from here");
    let next = within(
        "the next page",
        h.inbox.messages(chat, Some(from), Direction::Older, 20),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (0..5).map(|n| format!("OLD{n:04}")).collect();
    assert_eq!(bares(&next), expected);
}

// ---- M3-06e: what paging back stores sorts under its second (R2) ---------------

/// The chat's oldest stored message, by the store's order.
async fn oldest_stored(h: &Harness, chat: &ChatRef) -> StoredMessage {
    let chat = chat.clone();
    h.store
        .read(move |conn| {
            let mut before = None;
            let mut last = None;
            loop {
                let rows = messages::older_than(conn, &chat.session, &chat.chat_id, before, 500)?;
                let Some(row) = rows.last() else {
                    return Ok(last);
                };
                before = Some(row.cursor());
                last = Some(row.clone());
            }
        })
        .await
        .expect("reads")
        .expect("a message")
}

/// Spec M3-06e, AC4 (R2, case 4): WAHA's newest page split a second of 30
/// messages: the store has 10 newer messages and the newest 5 of that
/// second, its oldest stored ones. A page around the oldest stored message
/// starts with it and says older ones may come. Paging back from there
/// sees the other 25 of that second, then the older message.
#[tokio::test]
async fn paging_back_from_around_the_oldest_stored_message_sees_the_rest_of_its_second() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let chat = h.chat(CHAT);
    let at = START_S - 50_000;
    let mut all = vec![text(CHAT, "OLDER", at - 1)];
    all.extend((0..30).map(|n| text(CHAT, &format!("SAME{n:04}"), at)));
    all.extend(texts(CHAT, "NEW", 10, at + 1));
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    let newest: Vec<Value> = all[26..].iter().rev().cloned().collect();
    h.store_history(&newest).await;
    let oldest = oldest_stored(&h, &chat).await;
    assert_eq!(oldest.message.ts, at);

    let around = h
        .inbox
        .messages_around(chat.clone(), oldest.message.id.clone(), 5)
        .await
        .expect("a page");
    assert_eq!(
        around.items.first().map(|item| &item.id),
        Some(&oldest.message.id)
    );
    let older = around.older.expect("older ones may come");
    let page = within(
        "an older page",
        h.inbox.messages(chat, Some(older), Direction::Older, 50),
    )
    .await
    .expect("a page");

    let shown: BTreeSet<String> = bares(&page).into_iter().collect();
    let mut expected: BTreeSet<String> = (0..25).map(|n| format!("SAME{n:04}")).collect();
    expected.insert("OLDER".to_owned());
    assert_eq!(shown, expected);
    assert_eq!(page.items.len(), 26, "each once");
    assert_eq!(page.items.first().map(|item| item.ts), Some(at - 1));
}

/// Spec M3-06e, AC5 (R2, case 5): the chat's oldest stored second has 150
/// of its 3,000 messages, more than a jump's page, and five older messages
/// come before it. A jump to the date of one of those reaches it: what the
/// jump stores of the crowded second sorts under what the store had, so
/// the chat's oldest stored message moves, and the jump pages on.
#[tokio::test]
async fn a_jump_to_a_date_before_a_crowded_oldest_second_reaches_it() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let chat = h.chat(CHAT);
    let at = START_S - 50_000;
    let mut all = texts(CHAT, "OLD", 5, at - 100);
    all.extend((0..3_000).map(|n| text(CHAT, &format!("SAME{n:04}"), at)));
    all.push(text(CHAT, "NEWER", at + 1));
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    let newest: Vec<Value> = all[all.len() - 151..].iter().rev().cloned().collect();
    h.store_history(&newest).await;

    let found = within("the jump", h.inbox.message_at_or_after(chat, at - 98))
        .await
        .expect("a jump")
        .expect("a message");

    assert_eq!(found.id.bare(), "OLD0002");
}

// ---- Jumps (R4, R5) ----------------------------------------------------------

/// AC3 (R4): around a middle message, `radius` on each side and the message
/// itself, oldest first, with cursors both ways; at most what is stored at
/// either end, and no cursor past the newest.
#[tokio::test]
async fn messages_around_a_middle_message_has_two_radius_and_one_items() {
    let h = Harness::start(Seed::Builtin).await;
    let all = texts(CHAT, "M", 101, START_S - 1_000);
    h.store_history(&all).await;
    let chat = h.chat(CHAT);
    let middle = MessageId::parse(&format!("false_{CHAT}_M0050")).expect("an id");

    let page = h
        .inbox
        .messages_around(chat.clone(), middle.clone(), 10)
        .await
        .expect("a page");
    let expected: Vec<String> = (40..=60).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&page), expected);
    assert!(is_oldest_first(&h, &page).await);
    assert_eq!(page.items[10].id, middle);
    let older = cursor_at(&h, page.items[0].pk).await;
    let newer = cursor_at(&h, page.items[20].pk).await;
    assert_eq!((page.older, page.newer), (Some(older), Some(newer)));

    let wide = h
        .inbox
        .messages_around(chat, middle, 70)
        .await
        .expect("a page");
    assert_eq!(wide.items.len(), 101, "what is stored");
    assert!(wide.older.is_some(), "WAHA may have older ones");
    assert_eq!(wide.newer, None, "nothing newer is stored");
}

/// Spec M3-08b, AC3 (R4): a radius over 250 counts as 250: 250 messages on
/// each side and the message itself, when more are stored both ways.
#[tokio::test]
async fn messages_around_has_at_most_250_on_each_side() {
    let h = Harness::start(Seed::Builtin).await;
    let all = texts(CHAT, "M", 601, START_S - 1_000);
    for part in all.chunks(200) {
        h.store_history(part).await;
    }
    let middle = MessageId::parse(&format!("false_{CHAT}_M0300")).expect("an id");
    for radius in [251, 1_000, u32::MAX] {
        let page = h
            .inbox
            .messages_around(h.chat(CHAT), middle.clone(), radius)
            .await
            .expect("a page");
        let expected: Vec<String> = (50..=550).map(|n| format!("M{n:04}")).collect();
        assert_eq!(bares(&page), expected, "{radius}");
        assert!(
            page.older.is_some() && page.newer.is_some(),
            "more both ways"
        );
    }
}

/// R4: a message that isn't stored, or is stored in another chat, is
/// `NotCached`.
#[tokio::test]
async fn messages_around_a_message_that_is_not_stored_is_not_cached() {
    let h = Harness::start(Seed::Builtin).await;
    h.store_history(&texts(CHAT, "M", 3, START_S - 100)).await;
    let elsewhere = MessageId::parse(&format!("false_{CHAT}_M0001")).expect("an id");
    let missing = MessageId::parse(&format!("false_{CHAT}_NOPE")).expect("an id");
    for (chat, id) in [(h.chat(CHAT), missing), (h.chat(ENGLISH_CHAT), elsewhere)] {
        let error = h
            .inbox
            .messages_around(chat, id, 5)
            .await
            .expect_err("not stored there");
        assert!(matches!(error, InboxError::NotCached), "{error:?}");
    }
}

/// AC3 (R5): a jump to a date before what the 10k chat has stored pages
/// its history back, 100 at a time, telling how far it got, until the
/// store reaches the date; then it is the first message at or after it.
/// A date the store has already asks nothing.
#[tokio::test]
async fn a_jump_to_a_date_before_the_cache_pages_history_then_finds_it() {
    let mut h = Harness::start(Seed::TenK).await;
    h.first_sync().await;
    let chat = h.chat(tenk::CHAT_ID);
    let fixture = tenk::generate(tenk::DEFAULT_SEED);
    let times: Vec<i64> = fixture
        .messages
        .iter()
        .map(|message| message["timestamp"].as_i64().expect("a time"))
        .collect();
    let target = times[9_000] - 1;
    let first_after = *times.iter().find(|ts| **ts >= target).expect("one");
    let _ = h.jump_progress(&chat);

    let found = within(
        "the jump",
        h.inbox.message_at_or_after(chat.clone(), target),
    )
    .await
    .expect("a jump")
    .expect("a message");
    let row = h.stored(&found.id.canonical_string()).await;
    assert_eq!(row.message.ts, first_after);
    assert_eq!(found.session, h.session);
    let pages = h.history_asks(tenk::CHAT_ID);
    assert!(pages >= 9, "about 950 messages back: {pages}");
    let sizes: BTreeSet<u32> = h
        .probe
        .asked()
        .iter()
        .filter(|asked| asked.is_history_of(tenk::CHAT_ID))
        .map(|asked| match asked {
            Asked::Chat { query, .. } => query.limit,
            _ => 0,
        })
        .collect();
    assert_eq!(sizes, BTreeSet::from([JUMP_PAGE]));
    let progress = h.jump_progress(&chat);
    let (done, total) = *progress.last().expect("progress");
    assert!(done > 0 && done == total, "{progress:?}");

    let again = h
        .inbox
        .message_at_or_after(chat.clone(), times[9_500])
        .await
        .expect("a jump");
    assert!(again.is_some());
    assert_eq!(h.history_asks(tenk::CHAT_ID), pages, "the store reaches it");
    assert_eq!(h.jump_progress(&chat), [], "nothing to tell");
    let future = h
        .inbox
        .message_at_or_after(chat, i64::MAX)
        .await
        .expect("a jump");
    assert_eq!(future, None);
}

/// R5: a newer jump in the same chat cancels the older one, which is
/// waiting for a page of history; the newer one answers.
#[tokio::test]
async fn a_newer_jump_in_the_chat_cancels_the_older_one() {
    let mut h = Harness::start(Seed::TenK).await;
    h.first_sync().await;
    let chat = h.chat(tenk::CHAT_ID);
    let (held, release) = h.probe.hold(|asked| asked.is_history_of(tenk::CHAT_ID));
    let h = Arc::new(h);
    let older = {
        let (h, chat) = (Arc::clone(&h), chat.clone());
        tokio::spawn(async move { h.inbox.message_at_or_after(chat, 0).await })
    };
    within("the older jump asks", held).await.expect("held");

    let oldest = h
        .inbox
        .messages(chat.clone(), None, Direction::Newer, 1)
        .await
        .expect("a page");
    let stored_ts = oldest.items[0].ts;
    let newer = within(
        "the newer jump",
        h.inbox.message_at_or_after(chat.clone(), stored_ts),
    )
    .await
    .expect("a jump");
    let older = within("the older jump", older).await.expect("ran");
    assert!(matches!(older, Err(InboxError::Cancelled)), "{older:?}");
    assert!(newer.is_some());
    release.notify_one();
}

/// Spec M3-08b, AC4 (R3): a jump in a chat with nothing stored asks WAHA for
/// the chat's newest messages. Meanwhile the chat opens: its head refresh
/// stores the newest page, and the newest page of 100 the rest, so the
/// jump's request brings nothing new. The jump still answers with the
/// message at its time, which is stored now, not `None`.
#[tokio::test]
async fn a_jump_in_an_empty_chat_whose_head_is_stored_meanwhile_finds_the_message() {
    let h = Harness::start(Seed::Builtin).await;
    let first = START_S - 1_000;
    h.mock
        .store_messages(SESSION, texts(CHAT, "M", 300, first))
        .expect("stores");
    let (held, release) = h.probe.hold(|asked| {
        matches!(asked, Asked::Chat { chat, query }
            if chat == CHAT && query.limit == JUMP_PAGE && query.timestamp_lte.is_none())
    });
    let chat = h.chat(CHAT);
    let h = Arc::new(h);
    let jump = {
        let (h, chat) = (Arc::clone(&h), chat.clone());
        tokio::spawn(async move { h.inbox.message_at_or_after(chat, first + 290).await })
    };
    within("the jump asks", held).await.expect("held");

    let newest = within(
        "the newest page",
        h.inbox.messages(chat.clone(), None, Direction::Older, 100),
    )
    .await
    .expect("a page");
    let expected: Vec<String> = (200..300).map(|n| format!("M{n:04}")).collect();
    assert_eq!(bares(&newest), expected, "the chat's newest 100 are stored");
    release.notify_one();

    let found = within("the jump", jump)
        .await
        .expect("ran")
        .expect("a jump")
        .expect("the message");
    assert_eq!(found.id.bare(), "M0290");
}

/// [`CHAT`] with 500 texts on WAHA, one a second, of which the store has
/// the newest 50; and a hold on the history page a jump to the first asks
/// for after its first 100. Returns the time of the first text.
async fn a_jump_that_pages_once(h: &Harness) -> (i64, oneshot::Receiver<()>, Arc<Notify>) {
    let first = START_S - 10_000;
    let all = texts(CHAT, "M", 500, first);
    h.mock.store_messages(SESSION, all.clone()).expect("stores");
    h.store_history(&all[450..]).await;
    // The first 100 come from two requests, from M0450 and from M0351.
    let deep = first + 300;
    let (held, release) = h.probe.hold(move |asked| {
        matches!(asked, Asked::Chat { chat, query }
            if chat == CHAT && query.timestamp_lte.is_some_and(|lte| lte <= deep))
    });
    (first, held, release)
}

/// R5 and the timing of a phase (M3-06b R3): a jump that paged, then was
/// cancelled by a newer one that the store answers, tells that it is over:
/// the chat's last progress event has `done == total`.
#[tokio::test]
async fn a_cancelled_jump_that_paged_tells_it_is_over() {
    let mut h = Harness::start(Seed::Builtin).await;
    let (first, held, _release) = a_jump_that_pages_once(&h).await;
    let chat = h.chat(CHAT);
    let _ = h.jump_progress(&chat);

    let older = {
        let older = h.inbox.message_at_or_after(chat.clone(), first);
        tokio::pin!(older);
        within("the older jump pages once", async {
            tokio::select! {
                found = &mut older => panic!("it waits for its next page: {found:?}"),
                reached = held => reached.expect("held"),
            }
        })
        .await;
        let newer = within(
            "the newer jump",
            h.inbox.message_at_or_after(chat.clone(), first + 460),
        )
        .await
        .expect("a jump");
        assert!(newer.is_some(), "the store has it");
        within("the older jump", older).await
    };
    assert!(matches!(older, Err(InboxError::Cancelled)), "{older:?}");
    let progress = h.jump_progress(&chat);
    let (done, total) = *progress.last().expect("progress");
    assert!(done >= 100 && done == total, "{progress:?}");
}

/// R5 and the timing of a phase (M3-06b R3): a jump that paged, then failed
/// (its session went), tells that it is over: the chat's last progress
/// event has `done == total`.
#[tokio::test]
async fn a_jump_that_fails_after_a_page_tells_it_is_over() {
    let mut h = Harness::start(Seed::Builtin).await;
    let (first, held, release) = a_jump_that_pages_once(&h).await;
    let chat = h.chat(CHAT);
    let _ = h.jump_progress(&chat);

    let jump = {
        let jump = h.inbox.message_at_or_after(chat.clone(), first);
        tokio::pin!(jump);
        within("the jump pages once", async {
            tokio::select! {
                found = &mut jump => panic!("it waits for its next page: {found:?}"),
                reached = held => reached.expect("held"),
            }
        })
        .await;
        let key = h.session.clone();
        h.store
            .write(move |conn| sessions_repo::delete(conn, &key))
            .await
            .expect("removes the session");
        release.notify_one();
        within("the jump", jump).await
    };
    assert!(jump.is_err(), "{jump:?}");
    let progress = h.jump_progress(&chat);
    let (done, total) = *progress.last().expect("progress");
    assert!(done >= 100 && done == total, "{progress:?}");
}

// ---- A message (R7) ----------------------------------------------------------

/// R7: a message's sender, quote, reactions and media, as stored: the
/// account's own with its name, a quote of a stored message with a
/// reference to it, one of a message that isn't stored with what the
/// payload says, and one count per emoji with the account's own marked.
#[tokio::test]
async fn a_message_has_its_sender_quote_reactions_and_media() {
    let h = Harness::start(Seed::Builtin).await;
    let at = START_S - 1_000;
    let mut quoted = text(CHAT, "FIRST", at);
    quoted["body"] = json!("the floor plan?");
    let mine = json!({
        "id": format!("true_{CHAT}_MINE"), "timestamp": at + 1, "from": ME, "fromMe": true,
        "to": CHAT, "body": "here", "hasMedia": true, "ack": -1,
        "media": { "url": format!("{}/api/files/default/MINE.pdf", h.mock.base_url()),
                   "mimetype": "application/pdf", "filename": "plan.pdf", "error": null },
        "replyTo": { "id": "FIRST", "body": "the floor plan?" }, "_data": {},
    });
    let answer = json!({
        "id": format!("false_{CHAT}_ANSWER"), "timestamp": at + 2, "from": CHAT, "fromMe": false,
        "to": ME, "body": "thanks", "hasMedia": false,
        "replyTo": { "id": "GONE", "participant": ME, "body": null, "hasMedia": true,
                     "media": { "mimetype": "image/jpeg" } },
        "_data": {},
    });
    let video = json!({
        "id": format!("false_{CHAT}_VIDEO"), "timestamp": at + 3, "from": CHAT, "fromMe": false,
        "to": ME, "body": "tour", "hasMedia": true,
        "media": { "url": null, "mimetype": "video/mp4", "filename": "tour.mp4",
                   "error": { "message": "Failed to download media" } },
        "_data": {},
    });
    h.store_history(&[quoted, mine, answer, video]).await;
    let first = h.stored(&format!("false_{CHAT}_FIRST")).await;
    let pk = first.pk;
    h.store
        .write(move |conn| {
            for (sender, emoji) in [(CHAT, "👍"), (ME, "👍"), ("15550002222@c.us", "😂")] {
                let reaction = Reaction {
                    sender_id: ChatId::parse(sender).expect("an id"),
                    emoji: emoji.to_owned(),
                    ts: Some(at + 5),
                };
                reactions::set(conn, pk, &reaction)?;
            }
            Ok(())
        })
        .await
        .expect("reacts");

    let page = h
        .inbox
        .messages(h.chat(CHAT), None, Direction::Older, 10)
        .await
        .expect("a page");
    assert_eq!(bares(&page), ["FIRST", "MINE", "ANSWER", "VIDEO"]);
    let [first, mine, answer, video] = page.items.as_slice() else {
        panic!("four");
    };

    let them = Person {
        id: ChatId::parse(CHAT).expect("an id"),
        display_name: "+55555550001".to_owned(),
    };
    assert_eq!(first.sender, Some(them.clone()));
    assert_eq!(
        first.reactions,
        [
            ReactionCount {
                emoji: "👍".to_owned(),
                count: 2,
                mine: true,
                people: vec![them.clone()],
            },
            ReactionCount {
                emoji: "😂".to_owned(),
                count: 1,
                mine: false,
                people: vec![Person {
                    id: ChatId::parse("15550002222@c.us").expect("an id"),
                    display_name: "+15550002222".to_owned(),
                }],
            },
        ]
    );

    assert!(mine.from_me);
    let me = Person {
        id: ChatId::parse(ME).expect("an id"),
        display_name: "Switchloft Mock".to_owned(),
    };
    assert_eq!(mine.sender, Some(me));
    assert_eq!((mine.ack, mine.failed), (Some(Ack::Error), true));
    assert_eq!(
        mine.quoted,
        Some(Quoted {
            msg: Some(MessageRef {
                session: h.session.clone(),
                id: first.id.clone(),
            }),
            sender_name: Some("+55555550001".to_owned()),
            body: Some("the floor plan?".to_owned()),
            kind: MessageKind::Text,
        })
    );
    assert_eq!(
        mine.media,
        Some(MediaInfo {
            mime: Some("application/pdf".to_owned()),
            filename: Some("plan.pdf".to_owned()),
            size: None,
            width: None,
            height: None,
            duration_ms: None,
            state: MediaState::NotDownloaded,
            path: None,
            thumb_path: None,
        })
    );

    assert_eq!(
        answer.quoted,
        Some(Quoted {
            msg: None,
            sender_name: Some("Switchloft Mock".to_owned()),
            body: None,
            kind: MessageKind::Image,
        })
    );
    assert_eq!(answer.media, None);
    let failed = video.media.as_ref().expect("media");
    assert_eq!(failed.state, MediaState::Failed);
    assert_eq!(failed.filename.as_deref(), Some("tour.mp4"));
}

/// Spec M3-11, R7: each emoji names the others who reacted with it, oldest
/// first, by the names the thread shows: a direct chat's name, else the
/// number, and for an `@lid` the person the aliases give it to. The account
/// is never among them: it is `mine`, also when its reaction is filed under
/// an id that the aliases give to the account.
#[tokio::test]
async fn a_reaction_names_the_others_who_reacted() {
    let h = Harness::start(Seed::Builtin).await;
    let at = START_S - 1_000;
    h.store_history(&[text(CHAT, "FIRST", at)]).await;
    let pk = h.stored(&format!("false_{CHAT}_FIRST")).await.pk;
    let session = h.session.clone();
    let id = |id: &str| ChatId::parse(id).expect("an id");
    h.store
        .write(move |conn| {
            aliases::upsert(conn, &session, &id("99990000@lid"), &id(ME))?;
            aliases::upsert(conn, &session, &id("77770000@lid"), &id("15550004444@c.us"))?;
            let mut layla = plain_chat(&session, "15550002222@c.us", at);
            layla.name = Some("Layla".to_owned());
            chats::upsert(conn, &layla)?;
            let all = [
                ("15550002222@c.us", "👍", 7),
                (CHAT, "👍", 5),
                ("99990000@lid", "👍", 6),
                ("15550003333@c.us", "😂", 8),
                ("77770000@lid", "😂", 9),
            ];
            for (sender, emoji, after) in all {
                let reaction = Reaction {
                    sender_id: id(sender),
                    emoji: emoji.to_owned(),
                    ts: Some(at + after),
                };
                reactions::set(conn, pk, &reaction)?;
            }
            Ok(())
        })
        .await
        .expect("reacts");

    let page = h
        .inbox
        .messages(h.chat(CHAT), None, Direction::Older, 10)
        .await
        .expect("a page");
    let person = |who: &str, name: &str| Person {
        id: id(who),
        display_name: name.to_owned(),
    };
    assert_eq!(
        page.items[0].reactions,
        [
            ReactionCount {
                emoji: "👍".to_owned(),
                count: 3,
                mine: true,
                people: vec![
                    person(CHAT, "+55555550001"),
                    person("15550002222@c.us", "Layla"),
                ],
            },
            ReactionCount {
                emoji: "😂".to_owned(),
                count: 2,
                mine: false,
                people: vec![
                    person("15550003333@c.us", "+15550003333"),
                    person("15550004444@c.us", "+15550004444"),
                ],
            },
        ]
    );
}

// ---- Rows of changed messages (spec M3-10, R10) ------------------------------

/// Spec M3-10, AC8 (R10): `message_rows` returns exactly the asked messages
/// of the chat, in the chat's order whatever order they were asked in, each
/// once, and each equal to what `messages` returns for it: its sender,
/// quote, reactions and media included. Another chat's message, and a row
/// id of no message, are left out; no row ids give no rows.
#[tokio::test]
async fn message_rows_are_what_messages_returns_for_the_asked_messages() {
    let h = Harness::start(Seed::Builtin).await;
    let at = START_S - 1_000;
    let mut quoted = text(CHAT, "FIRST", at);
    quoted["body"] = json!("the floor plan?");
    let mine = json!({
        "id": format!("true_{CHAT}_MINE"), "timestamp": at + 1, "from": ME, "fromMe": true,
        "to": CHAT, "body": "here", "hasMedia": true, "ack": 3,
        "media": { "url": format!("{}/api/files/default/MINE.pdf", h.mock.base_url()),
                   "mimetype": "application/pdf", "filename": "plan.pdf", "error": null },
        "replyTo": { "id": "FIRST", "body": "the floor plan?" }, "_data": {},
    });
    let mut history = vec![quoted, mine];
    history.extend(texts(CHAT, "T", 3, at + 2));
    h.store_history(&history).await;
    h.store_history(&texts(ENGLISH_CHAT, "E", 2, at)).await;
    let first = h.stored(&format!("false_{CHAT}_FIRST")).await.pk;
    h.store
        .write(move |conn| {
            let reaction = Reaction {
                sender_id: ChatId::parse(ME).expect("an id"),
                emoji: "👍".to_owned(),
                ts: Some(at + 9),
            };
            reactions::set(conn, first, &reaction)
        })
        .await
        .expect("reacts");
    let page = h
        .inbox
        .messages(h.chat(CHAT), None, Direction::Older, 10)
        .await
        .expect("a page");
    assert_eq!(bares(&page), ["FIRST", "MINE", "T0000", "T0001", "T0002"]);
    let elsewhere = h.stored(&format!("false_{ENGLISH_CHAT}_E0000")).await.pk;

    let pk = |n: usize| page.items[n].pk;
    let asked = vec![
        pk(4),
        pk(1),
        elsewhere,
        MessagePk::new(999_999),
        pk(0),
        pk(1),
    ];
    let rows = h
        .inbox
        .message_rows(h.chat(CHAT), asked)
        .await
        .expect("rows");
    let expected = vec![
        page.items[0].clone(),
        page.items[1].clone(),
        page.items[4].clone(),
    ];
    assert_eq!(rows, expected);
    assert!(!rows[0].reactions.is_empty() && rows[1].quoted.is_some());
    assert!(rows[1].media.is_some());

    let every: Vec<MessagePk> = page.items.iter().map(|item| item.pk).collect();
    let all = h.inbox.message_rows(h.chat(CHAT), every).await;
    assert_eq!(all.expect("rows"), page.items);
    let none = h.inbox.message_rows(h.chat(CHAT), Vec::new()).await;
    assert_eq!(none.expect("rows"), Vec::new());
}

/// Spec M3-10, R10: at most 200 row ids at a time; more is refused before
/// anything is read, not cut.
#[tokio::test]
async fn message_rows_reads_at_most_200_messages() {
    let h = Harness::start(Seed::Builtin).await;
    h.store_history(&texts(CHAT, "M", 3, START_S - 100)).await;
    let mut stored = Vec::new();
    for n in 0..3 {
        stored.push(h.stored(&format!("false_{CHAT}_M{n:04}")).await.pk);
    }
    // The stored ones, and made-up row ids of no message after them.
    let asked = |count: i64| -> Vec<MessagePk> {
        let made_up = (1..).map(|n| MessagePk::new(10_000_000 + n));
        stored
            .iter()
            .copied()
            .chain(made_up)
            .take(count as usize)
            .collect()
    };
    let at_most = h.inbox.message_rows(h.chat(CHAT), asked(200)).await;
    let read: Vec<MessagePk> = at_most
        .expect("200 is allowed")
        .iter()
        .map(|row| row.pk)
        .collect();
    assert_eq!(read, stored);
    let more = h.inbox.message_rows(h.chat(CHAT), asked(201)).await;
    assert!(matches!(more, Err(InboxError::TooManyMessages)), "{more:?}");
}

// ---- Mark read (R8) ----------------------------------------------------------

/// AC4 (R8): marking a chat read resets its counts every time. With the
/// setting on, or not set, it also sends `POST …/messages/read` with the
/// server's own counts; with it off, or with the session not `WORKING`,
/// nothing goes to WAHA.
#[tokio::test]
async fn mark_read_resets_and_sends_receipts_only_when_the_setting_is_on() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let chat = h.chat(ENGLISH_CHAT);
    let unread = async |h: &Harness| {
        let (key, id) = (h.session.clone(), chat.chat_id.clone());
        h.store
            .write(move |conn| chats::set_unread(conn, &key, &id, 4, 2))
            .await
            .expect("counts");
    };
    let set = async |h: &Harness, value: Option<Value>| {
        h.store
            .write(move |conn| match value {
                Some(value) => settings::set(conn, SEND_READ_RECEIPTS, &value),
                None => settings::delete(conn, SEND_READ_RECEIPTS).map(drop),
            })
            .await
            .expect("sets");
    };
    let receipts = |h: &Harness| {
        h.mock
            .requests()
            .into_iter()
            .filter(|request| request.method == "POST" && request.path.ends_with("/messages/read"))
            .map(|request| (request.path, request.query))
            .collect::<Vec<_>>()
    };

    for (setting, sends) in [
        (None, true),
        (Some(json!(true)), true),
        (Some(json!(false)), false),
    ] {
        unread(&h).await;
        set(&h, setting.clone()).await;
        let before = receipts(&h).len();
        h.inbox.mark_read(chat.clone()).await.expect("marks");
        assert_eq!(h.unread(&chat).await, (0, 0), "{setting:?}");
        let sent = receipts(&h).split_off(before);
        if sends {
            let path = format!("/api/{SESSION}/chats/22222222222%40c.us/messages/read");
            assert_eq!(sent, [(path, Vec::new())], "{setting:?}");
        } else {
            assert_eq!(sent, [], "{setting:?}");
        }
    }

    set(&h, None).await;
    let key = h.session.clone();
    h.store
        .write(move |conn| {
            let mut row = sessions_repo::get(conn, &key)?.expect("stored");
            row.status = SessionStatus::Stopped;
            sessions_repo::upsert(conn, &row)
        })
        .await
        .expect("stops");
    unread(&h).await;
    let before = receipts(&h).len();
    h.inbox.mark_read(chat.clone()).await.expect("marks");
    assert_eq!(h.unread(&chat).await, (0, 0));
    assert_eq!(receipts(&h).len(), before, "a stopped session sends none");
}

/// R8 and the capability registry (plan §7): a NOWEB session without its
/// store can't serve chats, `messages/read` among them (research receiving
/// §5.1). Marking a chat read there resets its counts and sends nothing,
/// with the setting on; with the store on, it sends the receipts.
#[tokio::test]
async fn mark_read_on_noweb_without_its_store_resets_and_sends_nothing() {
    let mut h = Harness::start(Seed::Builtin).await;
    h.first_sync().await;
    let chat = h.chat(ENGLISH_CHAT);
    let receipts = |h: &Harness| {
        h.mock
            .requests()
            .into_iter()
            .filter(|request| request.method == "POST" && request.path.ends_with("/messages/read"))
            .count()
    };
    let noweb = async |h: &Harness, store: bool| {
        let (key, id) = (h.session.clone(), chat.chat_id.clone());
        h.store
            .write(move |conn| {
                let mut server = servers_repo::get(conn, key.server)?.expect("stored");
                server.engine = Engine::Noweb;
                servers_repo::update(conn, &server)?;
                let mut row = sessions_repo::get(conn, &key)?.expect("stored");
                row.config_json =
                    Some(json!({ "noweb": { "store": { "enabled": store } } }).to_string());
                sessions_repo::upsert(conn, &row)?;
                chats::set_unread(conn, &key, &id, 4, 2)
            })
            .await
            .expect("a NOWEB session with unread messages");
    };

    noweb(&h, false).await;
    let before = receipts(&h);
    h.inbox.mark_read(chat.clone()).await.expect("marks");
    assert_eq!(h.unread(&chat).await, (0, 0), "the counts reset");
    assert_eq!(receipts(&h), before, "no store, no receipts");

    noweb(&h, true).await;
    h.inbox.mark_read(chat.clone()).await.expect("marks");
    assert_eq!(h.unread(&chat).await, (0, 0));
    assert_eq!(receipts(&h), before + 1, "with its store it sends them");
}
