//! Canonical ids and alias merging against a real `store.db` and `waha-mock`
//! (spec M3-03, test plan). Nothing sleeps: the clock of the 24 h rule is
//! Tokio's, paused and moved by hand.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use proptest::prelude::*;
use switchloft_core::events::{ChatRef, UiEvent};
use switchloft_core::normalize::{
    AliasSource, MergeOutcome, NormalizeError, Normalizer, merge_param,
};
use switchloft_store::repo::chats::{self, Chat, ChatFilter, StoredChat};
use switchloft_store::repo::messages::{self, Message};
use switchloft_store::repo::reactions::{self, Reaction};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::{Direction, aliases};
use switchloft_store::search::{self, SearchQuery};
use switchloft_store::{Store, StoreError, WriteConn};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use waha_api::{ApiKey, ClientConfig, MessagesQuery, RetryPolicy, Url, WahaClient};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, LID_CHAT, ME, ME_LID, SESSION, STOPPED_SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer, RequestRecord};
use waha_types::{ChatId, Engine, MessageId, ServerId, SessionKey, SessionStatus, Tier};

// ---- The harness -----------------------------------------------------------

const PN: &str = "15550001111@c.us";
const LID: &str = "100000000000077@lid";

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, never in the repo, removed
/// on drop. Removal errors are ignored: on Windows the store's writer thread
/// can hold the files for a moment after the store is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-normalize-{}-{}",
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

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

fn id(text: &str) -> ChatId {
    ChatId::parse(text).expect("a valid chat id")
}

/// A store with one server and the mock's `default` session, and a
/// normalizer over it.
struct App {
    store: Store,
    normalizer: Normalizer,
    events: mpsc::Receiver<UiEvent>,
    session: SessionKey,
    _dir: TempDir,
}

impl App {
    async fn new() -> Self {
        Self::with_event_capacity(1024).await
    }

    async fn with_event_capacity(capacity: usize) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let session = SessionKey {
            server: ServerId::new(),
            name: SESSION.to_owned(),
        };
        let row = server(session.server);
        store
            .write(move |conn| servers::insert(conn, &row))
            .await
            .expect("stores the server");
        let (sender, events) = mpsc::channel(capacity);
        Self {
            normalizer: Normalizer::new(store.clone(), sender),
            store,
            events,
            session,
            _dir: dir,
        }
    }

    async fn canonical(&self, text: &str) -> String {
        self.normalizer
            .canonical(&self.session, &id(text))
            .await
            .expect("looks up")
            .to_string()
    }

    async fn resolve(&self, client: &WahaClient, text: &str) -> Result<ChatId, NormalizeError> {
        self.normalizer
            .resolve(client, &self.session, &id(text))
            .await
    }

    /// Learns a pair from a payload. Returns whether that changed anything:
    /// a chat row merged, or only a thread (spec M3-03b).
    async fn learn(&self, lid: &str, pn: &str) -> bool {
        self.normalizer
            .learn_alias(&self.session, id(lid), id(pn), AliasSource::Payload)
            .await
            .expect("learns")
            .is_some()
    }

    /// Delivers messages of one chat, oldest first.
    async fn deliver(&self, chat: &str, bare_ids: &[&str]) {
        for (n, bare) in bare_ids.iter().enumerate() {
            let delivery = Delivery::new(chat, bare, 100 + i64::try_from(n).expect("small"));
            let session = self.session.clone();
            self.store
                .write(move |conn| ingest(conn, &session, &delivery))
                .await
                .expect("stores");
        }
    }

    /// Files a message under `chat` and leaves the chats table alone, so
    /// the chat can have no row (spec M3-03b).
    async fn file_without_a_row(&self, chat: &str, bare: &str, ts: i64, body: Option<&str>) {
        let message = Message {
            session: self.session.clone(),
            chat_id: id(chat),
            id: MessageId::parse(&format!("false_{chat}_{bare}")).expect("a valid message id"),
            temp_id: None,
            sender_id: Some(id(chat)),
            ts,
            kind: "text".to_owned(),
            body: body.map(str::to_owned),
            has_media: false,
            media_hash: None,
            quoted_msg_id: None,
            quoted_body: None,
            ack: None,
            edited_at: None,
            revoked: false,
            source: None,
            extra_json: None,
            raw_json: None,
        };
        self.store
            .write(move |conn| {
                let pk = messages::upsert(conn, &message)?;
                search::index_message(conn, pk, message.body.as_deref(), None)
            })
            .await
            .expect("stores");
    }

    /// Every chat of the session, newest first.
    async fn chats(&self) -> Vec<StoredChat> {
        let filter = ChatFilter::Session(self.session.clone());
        self.store
            .read(move |conn| chats::page(conn, &filter, None, 500))
            .await
            .expect("reads")
            .items
    }

    async fn chat_ids(&self) -> Vec<String> {
        let chats = self.chats().await;
        chats.iter().map(|c| c.chat.chat_id.to_string()).collect()
    }

    /// The bare ids filed under a chat, oldest first.
    async fn thread(&self, chat: &str) -> Vec<String> {
        let (session, chat) = (self.session.clone(), id(chat));
        self.store
            .read(move |conn| messages::page(conn, &session, &chat, None, Direction::Newer, 500))
            .await
            .expect("reads")
            .items
            .iter()
            .map(|m| m.message.id.bare().to_owned())
            .collect()
    }

    async fn search(&self, text: &'static str) -> usize {
        self.store
            .read(move |conn| search::search(conn, &SearchQuery::new(text, 100)))
            .await
            .expect("searches")
            .items
            .len()
    }

    /// The events sent so far.
    fn sent(&mut self) -> Vec<UiEvent> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }

    fn chat_ref(&self, text: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: id(text),
        }
    }

    /// Stores the session with the mock's account.
    async fn store_account(&self) {
        let row = Session {
            me_id: Some(id(ME)),
            me_lid: Some(id(ME_LID)),
            ..session_row(self.session.clone())
        };
        self.store
            .write(move |conn| sessions::upsert(conn, &row))
            .await
            .expect("stores the session");
    }
}

fn server(id: ServerId) -> Server {
    Server {
        id,
        name: "Test".to_owned(),
        base_url: "http://localhost:3000".to_owned(),
        engine: Engine::Gows,
        version: None,
        tier: Tier::Core,
        worker_id: None,
        key_ref: None,
        key_scope: None,
        tls_mode: None,
        insecure_http: false,
        ssh_profile_id: None,
        last_seen_at: None,
    }
}

fn session_row(key: SessionKey) -> Session {
    Session {
        key,
        status: SessionStatus::Working,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
        me_pushname: None,
        metadata_json: None,
        config_json: None,
        config_hash: None,
        color: None,
        last_activity_at: None,
        me_jid: None,
        assigned_worker: None,
        me_restrictions_json: None,
    }
}

/// One message as WAHA delivers it, under one of the person's ids.
#[derive(Debug, Clone)]
struct Delivery {
    chat: ChatId,
    bare: String,
    ts: i64,
    incoming: bool,
    /// `false` for a placeholder: the text comes with another delivery.
    with_text: bool,
}

impl Delivery {
    fn new(chat: &str, bare: &str, ts: i64) -> Self {
        Self {
            chat: id(chat),
            bare: bare.to_owned(),
            ts,
            incoming: true,
            with_text: true,
        }
    }

    fn body(&self) -> Option<String> {
        self.with_text.then(|| format!("hello {}", self.bare))
    }
}

/// Files a message the way ingest (#67) will: the canonical chat and the
/// duplicate check are read in the write operation that stores it. A
/// placeholder never wipes a text that is already there.
fn ingest(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    delivery: &Delivery,
) -> Result<(), StoreError> {
    let chat_id = aliases::canonical(conn, session, &delivery.chat)?;
    let stored = messages::find_by_short_id(conn, session, &delivery.bare)?
        .into_iter()
        .find(|stored| stored.message.chat_id == chat_id);
    let is_new = stored.is_none();
    let full_id = format!("{}_{}_{}", !delivery.incoming, delivery.chat, delivery.bare);
    let (id, stored_body) = match stored {
        Some(stored) => (stored.message.id, stored.message.body),
        None => (
            MessageId::parse(&full_id).expect("a valid message id"),
            None,
        ),
    };
    let body = delivery.body().or(stored_body);
    let message = Message {
        session: session.clone(),
        chat_id: chat_id.clone(),
        id,
        temp_id: None,
        sender_id: Some(delivery.chat.clone()),
        ts: delivery.ts,
        kind: "text".to_owned(),
        body: body.clone(),
        has_media: false,
        media_hash: None,
        quoted_msg_id: None,
        quoted_body: None,
        ack: None,
        edited_at: None,
        revoked: false,
        source: None,
        extra_json: None,
        raw_json: None,
    };
    let pk = messages::upsert(conn, &message)?;
    search::index_message(conn, pk, body.as_deref(), None)?;

    let mut chat = match chats::get(conn, session, &chat_id)? {
        Some(stored) => stored.chat,
        None => Chat {
            session: session.clone(),
            chat_id: chat_id.clone(),
            name: None,
            avatar_media: None,
            last_msg_pk: None,
            last_ts: 0,
            unread: 0,
            unread_mentions: 0,
            archived: false,
            pinned: false,
            muted_until: None,
            draft: None,
            raw_json: None,
        },
    };
    if delivery.ts >= chat.last_ts {
        chat.last_ts = delivery.ts;
        chat.last_msg_pk = Some(pk);
    }
    chats::upsert(conn, &chat)?;
    if is_new && delivery.incoming {
        chats::set_unread(
            conn,
            session,
            &chat_id,
            chat.unread + 1,
            chat.unread_mentions,
        )?;
    }
    Ok(())
}

// ---- The mock ----------------------------------------------------------------

async fn mock(version: &str) -> MockHandle {
    MockServer::start(MockConfig {
        version: version.to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts")
}

/// A client without retries, so one call is one request.
fn client(mock: &MockHandle) -> WahaClient {
    let mut config = ClientConfig::new(Url::parse(mock.base_url()).expect("a URL"));
    config.api_key = Some(ApiKey::new(DEFAULT_API_KEY));
    config.retry = RetryPolicy {
        max_retries: 0,
        ..RetryPolicy::default()
    };
    WahaClient::new(config).expect("builds")
}

/// The requests to the LID endpoints so far, oldest first.
fn lid_requests(mock: &MockHandle) -> Vec<RequestRecord> {
    let mut requests = mock.requests();
    requests.retain(|request| request.path.starts_with("/api/default/lids"));
    requests
}

fn param<'a>(request: &'a RequestRecord, name: &str) -> Vec<&'a str> {
    request
        .query
        .iter()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

// ---- AC1: canonical ids --------------------------------------------------------

/// AC1 (R1, R2): every kind of id, before and after the pair is learned.
#[tokio::test]
async fn canonical_ids_before_and_after_an_alias_is_learned() {
    let app = App::new().await;
    let ids = [
        (PN, PN),
        (LID, LID),
        ("15550001111@s.whatsapp.net", PN),
        ("100000000000088@lid", "100000000000088@lid"),
        (GROUP_CHAT, GROUP_CHAT),
        (
            "120363000000000003@newsletter",
            "120363000000000003@newsletter",
        ),
        ("status@broadcast", "status@broadcast"),
    ];
    for (input, expected) in ids {
        assert_eq!(app.canonical(input).await, expected, "before");
    }
    assert!(!app.learn(LID, PN).await, "there was no thread to merge");
    for (input, expected) in ids {
        let expected = if input == LID { PN } else { expected };
        assert_eq!(app.canonical(input).await, expected, "after");
    }
    // R1: per session. The other session hasn't learned it.
    let other = SessionKey {
        name: "sales".to_owned(),
        ..app.session.clone()
    };
    let canonical = app.normalizer.canonical(&other, &id(LID)).await;
    assert_eq!(canonical.expect("looks up"), id(LID));
}

/// R3: JIDs inside engine data carry a device number (research contacts §2).
/// The pair is the person's, whatever device sent the message.
#[tokio::test]
async fn a_pair_is_learned_without_its_device_numbers() {
    let app = App::new().await;
    app.learn("100000000000077:4@lid", "15550001111:12@s.whatsapp.net")
        .await;
    assert_eq!(app.canonical(LID).await, PN);
}

/// R3: two ids that aren't a `@lid` and a phone id are no pair, so they link
/// nothing.
#[tokio::test]
async fn ids_that_are_not_a_pair_are_not_learned() {
    let app = App::new().await;
    app.deliver(LID, &["AAAA"]).await;
    app.deliver(GROUP_CHAT, &["BBBB"]).await;
    for (lid, pn) in [(PN, LID), (LID, GROUP_CHAT), (LID, LID), (GROUP_CHAT, PN)] {
        assert!(!app.learn(lid, pn).await, "{lid} and {pn}");
    }
    assert_eq!(app.canonical(LID).await, LID);
    assert_eq!(app.chat_ids().await.len(), 2);
}

// ---- AC2: merging --------------------------------------------------------------

/// AC2 (R4, R5): two threads of one person with a message in both. One chat
/// row is left, the message is stored once, unread counts add up, and the UI
/// hears that one chat is gone and the other changed.
#[tokio::test]
async fn learning_an_alias_merges_two_threads_and_tells_the_ui() {
    let mut app = App::new().await;
    app.deliver(PN, &["AAAA", "BBBB"]).await;
    app.deliver(LID, &["BBBB", "CCCC", "DDDD"]).await;
    assert_eq!(app.chats().await.len(), 2);
    assert_eq!(app.sent(), [], "nothing merged yet");

    let outcome = app
        .normalizer
        .learn_alias(&app.session, id(LID), id(PN), AliasSource::Payload)
        .await
        .expect("learns")
        .expect("two threads merged");

    let chats = app.chats().await;
    assert_eq!(chats.len(), 1, "one chat row");
    let survivor = chats[0].clone();
    assert_eq!(survivor.chat.chat_id, id(PN));
    assert_eq!(survivor.chat.unread, 5, "2 + 3");
    assert_eq!(survivor.chat.last_ts, 102);
    assert_eq!(app.thread(PN).await, ["AAAA", "BBBB", "CCCC", "DDDD"]);
    assert_eq!(app.thread(LID).await, [""; 0]);
    assert_eq!(app.search("hello").await, 4, "each message is found once");

    assert_eq!(
        outcome,
        MergeOutcome::ChatMerged {
            removed: app.chat_ref(LID),
            survivor: survivor.clone(),
        }
    );
    assert_eq!(
        app.sent(),
        [
            UiEvent::ChatRemoved {
                chat: app.chat_ref(LID),
                merged_into: Some(app.chat_ref(PN)),
            },
            UiEvent::ChatsUpsert {
                chats: vec![survivor],
            },
        ]
    );
}

/// Design notes, rekeying: the thread was only known by its LID. Its row
/// becomes the phone id's, and to the UI that is a merge as well.
#[tokio::test]
async fn learning_the_phone_id_rekeys_a_lid_only_thread() {
    let mut app = App::new().await;
    app.deliver(LID, &["AAAA"]).await;
    let before = app.chats().await;
    assert!(app.learn(LID, PN).await);
    let after = app.chats().await;
    assert_eq!(app.chat_ids().await, [PN]);
    assert_eq!(after[0].pk, before[0].pk, "the same row");
    assert_eq!(app.thread(PN).await, ["AAAA"]);
    assert_eq!(
        app.sent(),
        [
            UiEvent::ChatRemoved {
                chat: app.chat_ref(LID),
                merged_into: Some(app.chat_ref(PN)),
            },
            UiEvent::ChatsUpsert { chats: after },
        ]
    );
    // From now on the thread grows under either id.
    app.deliver(LID, &["BBBB"]).await;
    assert_eq!(app.chat_ids().await, [PN]);
    assert_eq!(app.thread(PN).await.len(), 2);
}

/// R5: without a thread under the LID nothing disappears, so the UI hears
/// nothing, however often the pair comes in. Nothing of the phone id's
/// thread changed either (spec M3-03b, R3, AC2).
#[tokio::test]
async fn a_pair_that_merges_nothing_sends_no_events() {
    let mut app = App::new().await;
    app.deliver(PN, &["AAAA"]).await;
    for _ in 0..3 {
        assert!(!app.learn(LID, PN).await);
    }
    assert_eq!(app.canonical(LID).await, PN);
    assert_eq!(app.sent(), []);
}

/// Spec M3-03b, AC1 (R1, R2): messages filed under the LID without a chat
/// row move into the phone id's thread. No chat is gone, but the UI hears
/// that the survivor's row and its thread changed.
#[tokio::test]
async fn messages_moved_without_a_lid_chat_row_reach_the_ui() {
    let mut app = App::new().await;
    app.deliver(PN, &["AAAA"]).await;
    app.file_without_a_row(LID, "BBBB", 200, Some("hello BBBB"))
        .await;
    assert_eq!(app.chat_ids().await, [PN]);

    let outcome = app
        .normalizer
        .learn_alias(&app.session, id(LID), id(PN), AliasSource::Payload)
        .await
        .expect("learns")
        .expect("the thread changed");

    assert_eq!(app.thread(PN).await, ["AAAA", "BBBB"]);
    let chats = app.chats().await;
    let [survivor] = <[StoredChat; 1]>::try_from(chats).expect("one chat row");
    assert_eq!(survivor.chat.last_ts, 200, "the moved message is the last");
    assert_eq!(
        outcome,
        MergeOutcome::ThreadChanged {
            chat: app.chat_ref(PN),
            survivor: Some(survivor.clone()),
        }
    );
    assert_eq!(
        app.sent(),
        [
            UiEvent::ChatsUpsert {
                chats: vec![survivor],
            },
            UiEvent::ThreadChanged {
                chat: app.chat_ref(PN),
            },
        ]
    );
    // R3: learned once, the pair has nothing left to move.
    assert!(!app.learn(LID, PN).await);
    assert_eq!(app.sent(), []);
}

/// Spec M3-03b, AC3: the LID has no chat row and no message moves, but its
/// copy of a message the phone id's thread has brings the text that the
/// placeholder there lacked. The UI hears of it as in AC1.
#[tokio::test]
async fn a_copy_folded_in_without_a_lid_chat_row_reaches_the_ui() {
    let mut app = App::new().await;
    let placeholder = Delivery {
        with_text: false,
        ..Delivery::new(PN, "AAAA", 100)
    };
    let session = app.session.clone();
    app.store
        .write(move |conn| ingest(conn, &session, &placeholder))
        .await
        .expect("stores");
    app.file_without_a_row(LID, "AAAA", 100, Some("hello AAAA"))
        .await;
    assert_eq!(app.search("hello").await, 1, "only the copy has text");

    let outcome = app
        .normalizer
        .learn_alias(&app.session, id(LID), id(PN), AliasSource::Payload)
        .await
        .expect("learns")
        .expect("the thread changed");

    assert_eq!(app.thread(PN).await, ["AAAA"]);
    assert_eq!(
        app.search("hello").await,
        1,
        "the kept message has the text"
    );
    let chats = app.chats().await;
    let [survivor] = <[StoredChat; 1]>::try_from(chats).expect("one chat row");
    assert_eq!(
        outcome,
        MergeOutcome::ThreadChanged {
            chat: app.chat_ref(PN),
            survivor: Some(survivor.clone()),
        }
    );
    assert_eq!(
        app.sent(),
        [
            UiEvent::ChatsUpsert {
                chats: vec![survivor],
            },
            UiEvent::ThreadChanged {
                chat: app.chat_ref(PN),
            },
        ]
    );
}

/// Spec M3-03b, AC3 (review M1): nothing is filed under the LID but its
/// reaction to a message of the phone id's thread. Filed under the phone
/// id, it changed that thread, and the UI hears of it as in AC1.
#[tokio::test]
async fn a_reaction_refiled_without_a_lid_chat_row_reaches_the_ui() {
    let mut app = App::new().await;
    app.deliver(PN, &["AAAA"]).await;
    let session = app.session.clone();
    let stored = app
        .store
        .write(move |conn| {
            let message = messages::find_by_short_id(conn, &session, "AAAA")?
                .pop()
                .expect("the message is stored");
            let by_lid = Reaction {
                sender_id: id(LID),
                emoji: "👍".to_owned(),
                ts: Some(150),
            };
            reactions::set(conn, message.pk, &by_lid)
        })
        .await
        .expect("stores");
    assert!(stored, "the reaction is stored under the LID");

    let outcome = app
        .normalizer
        .learn_alias(&app.session, id(LID), id(PN), AliasSource::Payload)
        .await
        .expect("learns")
        .expect("the thread changed");

    let chats = app.chats().await;
    let [survivor] = <[StoredChat; 1]>::try_from(chats).expect("one chat row");
    assert_eq!(
        outcome,
        MergeOutcome::ThreadChanged {
            chat: app.chat_ref(PN),
            survivor: Some(survivor.clone()),
        }
    );
    assert_eq!(
        app.sent(),
        [
            UiEvent::ChatsUpsert {
                chats: vec![survivor],
            },
            UiEvent::ThreadChanged {
                chat: app.chat_ref(PN),
            },
        ]
    );
}

/// Spec M3-03b, R1, R2 (review L3): neither id has a chat row, and a
/// message filed under the LID moves. There is no row to tell, but the
/// thread changed.
#[tokio::test]
async fn messages_moved_without_any_chat_row_tell_only_the_thread() {
    let mut app = App::new().await;
    app.file_without_a_row(LID, "AAAA", 100, Some("hello AAAA"))
        .await;

    let outcome = app
        .normalizer
        .learn_alias(&app.session, id(LID), id(PN), AliasSource::Payload)
        .await
        .expect("learns")
        .expect("the thread changed");

    assert_eq!(app.thread(PN).await, ["AAAA"]);
    assert_eq!(app.chats().await, []);
    assert_eq!(
        outcome,
        MergeOutcome::ThreadChanged {
            chat: app.chat_ref(PN),
            survivor: None,
        }
    );
    assert_eq!(
        app.sent(),
        [UiEvent::ThreadChanged {
            chat: app.chat_ref(PN),
        }]
    );
}

/// R5: ten callers learn one pair at once, as ten messages of one person
/// would. One of them merges the threads, and the UI hears of it once.
#[tokio::test]
async fn callers_that_learn_one_pair_at_once_merge_once() {
    let mut app = App::new().await;
    app.deliver(PN, &["AAAA"]).await;
    app.deliver(LID, &["BBBB"]).await;
    let mut calls = JoinSet::new();
    for _ in 0..10 {
        let (normalizer, session) = (app.normalizer.clone(), app.session.clone());
        calls.spawn(async move {
            normalizer
                .learn_alias(&session, id(LID), id(PN), AliasSource::Payload)
                .await
        });
    }
    let outcomes = calls.join_all().await;
    let merges = outcomes
        .into_iter()
        .filter_map(|outcome| outcome.expect("learns"))
        .count();
    assert_eq!(merges, 1);
    assert_eq!(app.sent().len(), 2, "one chat gone, one changed");
    assert_eq!(app.chats().await[0].chat.unread, 2, "added up once");
}

/// A thread filed under the LID although the pair is known (say, by a caller
/// that looked the id up before the pair was learned) is merged when the
/// pair comes in again.
#[tokio::test]
async fn a_stray_thread_of_a_known_alias_is_merged_later() {
    let mut app = App::new().await;
    app.deliver(PN, &["AAAA"]).await;
    app.learn(LID, PN).await;
    let stray = Chat {
        chat_id: id(LID),
        ..app.chats().await[0].chat.clone()
    };
    app.store
        .write(move |conn| chats::upsert(conn, &stray))
        .await
        .expect("stores");
    assert_eq!(app.chats().await.len(), 2);
    assert!(app.learn(LID, PN).await);
    assert_eq!(app.chat_ids().await, [PN]);
    assert_eq!(app.sent().len(), 2);
}

/// R5: events follow a commit. A write that fails sends none, and the caller
/// hears about it.
#[tokio::test]
async fn a_pair_that_cannot_be_stored_is_an_error_without_events() {
    let mut app = App::new().await;
    let nowhere = SessionKey {
        server: ServerId::new(),
        ..app.session.clone()
    };
    let error = app
        .normalizer
        .learn_alias(&nowhere, id(LID), id(PN), AliasSource::Payload)
        .await
        .expect_err("no such server");
    assert!(matches!(error, NormalizeError::Store(_)), "{error:?}");
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(!text.contains("15550001111"), "{text}");
    }
    assert_eq!(app.sent(), []);
}

/// R5: a caller that stops waiting (a `select!`, a timeout) doesn't cancel a
/// merge that is under way, so its events must come too. Otherwise the UI
/// keeps showing a chat that is gone.
#[tokio::test]
async fn a_caller_that_stops_waiting_does_not_lose_the_events() {
    // Room for one event: the call can't finish before this test reads.
    let mut app = App::with_event_capacity(1).await;
    app.deliver(LID, &["AAAA"]).await;
    let (normalizer, session) = (app.normalizer.clone(), app.session.clone());
    let call = tokio::spawn(async move {
        normalizer
            .learn_alias(&session, id(LID), id(PN), AliasSource::Payload)
            .await
    });
    within("the merge commits", async {
        while app.chat_ids().await != [PN] {
            tokio::task::yield_now().await;
        }
    })
    .await;
    call.abort();
    assert!(call.await.expect_err("stopped").is_cancelled());
    let events = within("both events", async {
        [app.events.recv().await, app.events.recv().await]
    })
    .await;
    assert!(
        matches!(
            events,
            [
                Some(UiEvent::ChatRemoved { .. }),
                Some(UiEvent::ChatsUpsert { .. })
            ]
        ),
        "{events:?}"
    );
}

/// Nobody has to listen: without a receiver, learning and merging work.
#[tokio::test]
async fn learning_works_without_a_listener() {
    let mut app = App::new().await;
    app.events.close();
    app.deliver(LID, &["AAAA"]).await;
    assert!(app.learn(LID, PN).await);
    assert_eq!(app.chat_ids().await, [PN]);
}

// ---- The account's own ids ------------------------------------------------------

/// GOWS before 2026.10.1 returned the account's own number for some LIDs
/// (research contacts §3.2). Learning that pair would pour a stranger's
/// thread into the chat with oneself, so a pair with one of the account's
/// ids counts only when both are its own.
#[tokio::test]
async fn a_pair_that_contradicts_the_own_account_is_ignored() {
    let app = App::new().await;
    app.store_account().await;
    app.deliver(LID, &["AAAA"]).await;
    assert!(!app.learn(LID, ME).await, "someone else's LID, own number");
    assert!(
        !app.learn(ME_LID, PN).await,
        "own LID, someone else's number"
    );
    assert_eq!(app.canonical(LID).await, LID);
    assert_eq!(app.canonical(ME_LID).await, ME_LID);
    assert_eq!(app.chat_ids().await, [LID]);
    app.learn(ME_LID, ME).await;
    assert_eq!(app.canonical(ME_LID).await, ME);
}

/// R3: `me` itself is always right, also before the session row has it.
#[tokio::test]
async fn the_pair_in_me_is_learned_before_the_session_knows_its_lid() {
    let app = App::new().await;
    let row = Session {
        me_id: Some(id(ME)),
        ..session_row(app.session.clone())
    };
    app.store
        .write(move |conn| sessions::upsert(conn, &row))
        .await
        .expect("stores");
    app.normalizer
        .learn_alias(&app.session, id(ME_LID), id(ME), AliasSource::Me)
        .await
        .expect("learns");
    assert_eq!(app.canonical(ME_LID).await, ME);
}

// ---- AC3: any order ------------------------------------------------------------

/// What happens in one session: a message comes in, or a pair is learned.
#[derive(Debug, Clone)]
enum Step {
    Deliver(Delivery),
    Learn { lid: String, pn: String },
}

/// One message of a person, and whether they wrote it.
#[derive(Debug, Clone)]
struct Sent {
    incoming: bool,
    /// More than one: WAHA delivers it again.
    copies: Vec<SentCopy>,
}

/// One delivery of a message: under which of the person's ids, and whether
/// it has the text or is a placeholder.
#[derive(Debug, Clone)]
struct SentCopy {
    under_lid: bool,
    with_text: bool,
}

/// A person, and how often their pair is learned. With 0 they are only ever
/// seen under their LID.
#[derive(Debug, Clone)]
struct Person {
    sent: Vec<Sent>,
    facts: usize,
}

fn arb_person() -> impl Strategy<Value = Person> {
    let copy = any::<(bool, bool)>().prop_map(|(under_lid, with_text)| SentCopy {
        under_lid,
        with_text,
    });
    let sent = (any::<bool>(), proptest::collection::vec(copy, 1..3))
        .prop_map(|(incoming, copies)| Sent { incoming, copies });
    (proptest::collection::vec(sent, 0..5), 0_usize..3)
        .prop_map(|(sent, facts)| Person { sent, facts })
}

/// What is stored for one chat, without row ids and without which of its two
/// full ids a message is stored under: those depend on what came first.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Thread {
    last_ts: i64,
    last_message: String,
    /// `None` when a message came under both ids: R4 sums the two counts, so
    /// it counts twice when the pair is learned after both copies.
    unread: Option<u32>,
    /// `(ts, bare id, body, incoming)`, oldest first. The body is there when
    /// any delivery had it.
    messages: Vec<(i64, String, Option<String>, bool)>,
    /// How many of them search finds by their text.
    found: usize,
}

/// The state a session must end in: a function of what happened, not of the
/// order it happened in.
type State = BTreeMap<String, Thread>;

fn person_lid(n: usize) -> String {
    format!("10000000000000{n}@lid")
}

fn person_pn(n: usize) -> String {
    format!("1555000000{n}@c.us")
}

fn steps_of(people: &[Person]) -> Vec<Step> {
    let mut steps = Vec::new();
    for (n, person) in people.iter().enumerate() {
        let (lid, pn) = (person_lid(n), person_pn(n));
        for (m, sent) in person.sent.iter().enumerate() {
            for copy in &sent.copies {
                let chat = if copy.under_lid || person.facts == 0 {
                    &lid
                } else {
                    &pn
                };
                let ts = 1_000 + i64::try_from(m).expect("small");
                steps.push(Step::Deliver(Delivery {
                    incoming: sent.incoming,
                    with_text: copy.with_text,
                    ..Delivery::new(chat, &format!("P{n}M{m}"), ts)
                }));
            }
        }
        for _ in 0..person.facts {
            let (lid, pn) = (lid.clone(), pn.clone());
            steps.push(Step::Learn { lid, pn });
        }
    }
    steps
}

/// The end state, worked out from `steps` without the code under test.
fn expected_state(people: &[Person]) -> State {
    let mut state = State::new();
    for (n, person) in people.iter().enumerate() {
        let chat = if person.facts == 0 {
            person_lid(n)
        } else {
            person_pn(n)
        };
        let messages: Vec<_> = (1_000..)
            .zip(&person.sent)
            .enumerate()
            .map(|(m, (ts, sent))| {
                let bare = format!("P{n}M{m}");
                let has_text = sent.copies.iter().any(|copy| copy.with_text);
                let body = has_text.then(|| format!("hello {bare}"));
                (ts, bare, body, sent.incoming)
            })
            .collect();
        let Some((last_ts, last_message, ..)) = messages.last().cloned() else {
            continue;
        };
        state.insert(
            chat,
            Thread {
                last_ts,
                last_message,
                unread: unread_is_exact(person).then(|| {
                    let incoming = person.sent.iter().filter(|sent| sent.incoming);
                    u32::try_from(incoming.count()).expect("small")
                }),
                found: messages.iter().filter(|m| m.2.is_some()).count(),
                messages,
            },
        );
    }
    state
}

/// Whether no message of the person came under both ids.
fn unread_is_exact(person: &Person) -> bool {
    person.facts == 0
        || person.sent.iter().all(|sent| {
            let mut pairs = sent.copies.windows(2);
            pairs.all(|pair| pair[0].under_lid == pair[1].under_lid)
        })
}

/// What the store holds for the session.
async fn read_state(store: &Store, session: &SessionKey, people: &[Person]) -> State {
    let exact: BTreeMap<String, bool> = people
        .iter()
        .enumerate()
        .flat_map(|(n, person)| {
            let exact = unread_is_exact(person);
            [(person_lid(n), exact), (person_pn(n), exact)]
        })
        .collect();
    let session = session.clone();
    store
        .read(move |conn| {
            let filter = ChatFilter::Session(session.clone());
            let mut state = State::new();
            for stored in chats::page(conn, &filter, None, 500)?.items {
                let chat = stored.chat;
                let page =
                    messages::page(conn, &session, &chat.chat_id, None, Direction::Newer, 500)?;
                let last = page
                    .items
                    .iter()
                    .find(|m| Some(m.pk) == chat.last_msg_pk)
                    .map(|m| m.message.id.bare().to_owned());
                let name = chat.chat_id.to_string();
                let by_text = SearchQuery {
                    sessions: vec![session.clone()],
                    chat: Some(chat.chat_id.clone()),
                    ..SearchQuery::new("hello", 500)
                };
                let thread = Thread {
                    last_ts: chat.last_ts,
                    last_message: last.unwrap_or_default(),
                    unread: exact[&name].then_some(chat.unread),
                    messages: page
                        .items
                        .into_iter()
                        .map(|m| {
                            (
                                m.message.ts,
                                m.message.id.bare().to_owned(),
                                m.message.body,
                                !m.message.id.from_me(),
                            )
                        })
                        .collect(),
                    found: search::search(conn, &by_text)?.items.len(),
                };
                state.insert(name, thread);
            }
            Ok(state)
        })
        .await
        .expect("reads")
}

/// How many orders of the same steps run per case, each in its own session.
const ORDERS: usize = 6;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    /// AC3 (R1, R2, R4): messages under either id and pairs, in any order,
    /// repeated or not, with their text or as a placeholder. Every order ends
    /// in the same state: one chat row per person, one message per bare id,
    /// filed under the canonical id, with its text when any delivery had it.
    #[test]
    fn prop_any_order_of_messages_and_pairs_gives_one_thread_per_person(
        (people, orders) in proptest::collection::vec(arb_person(), 1..4).prop_flat_map(|people| {
            let steps = Just(steps_of(&people)).prop_shuffle();
            (Just(people), proptest::collection::vec(steps, ORDERS))
        }),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        let states: Vec<(Vec<Step>, State, Vec<String>)> = runtime.block_on(async {
            let app = App::new().await;
            // Side by side, so their writes share batches.
            let mut runs = JoinSet::new();
            for (n, steps) in orders.into_iter().enumerate() {
                let session = SessionKey {
                    name: format!("order-{n}"),
                    ..app.session.clone()
                };
                let (store, normalizer) = (app.store.clone(), app.normalizer.clone());
                let people = people.clone();
                runs.spawn(async move {
                    for step in steps.clone() {
                        let session = session.clone();
                        match step {
                            Step::Deliver(delivery) => store
                                .write(move |conn| ingest(conn, &session, &delivery))
                                .await
                                .expect("stores"),
                            Step::Learn { lid, pn } => {
                                normalizer
                                    .learn_alias(&session, id(&lid), id(&pn), AliasSource::Payload)
                                    .await
                                    .expect("learns");
                            }
                        }
                    }
                    let state = read_state(&store, &session, &people).await;
                    let mut canonical = Vec::new();
                    for n in 0..people.len() {
                        for text in [person_lid(n), person_pn(n)] {
                            let found = normalizer.canonical(&session, &id(&text)).await;
                            canonical.push(found.expect("looks up").to_string());
                        }
                    }
                    (steps, state, canonical)
                });
            }
            runs.join_all().await
        });

        let expected = expected_state(&people);
        let expected_canonical: Vec<String> = people
            .iter()
            .enumerate()
            .flat_map(|(n, person)| {
                let of_lid = if person.facts == 0 { person_lid(n) } else { person_pn(n) };
                [of_lid, person_pn(n)]
            })
            .collect();
        prop_assert_eq!(states.len(), ORDERS);
        for (steps, state, canonical) in states {
            prop_assert_eq!(&state, &expected, "after {:#?}", steps);
            prop_assert_eq!(&canonical, &expected_canonical, "after {:#?}", steps);
        }
    }
}

// ---- AC4: the merge param --------------------------------------------------------

/// AC4 (R6).
#[test]
fn merge_param_is_true_from_2026_3_1_on() {
    let param = |text: &str| merge_param(&text.parse().expect("a version"));
    for old in ["2025.12.9", "2026.2.0", "2026.2.2", "2026.3.0"] {
        assert_eq!(param(old), None, "{old}");
    }
    for new in ["2026.3.1", "2026.4.3", "2026.10.1", "2027.1.0"] {
        assert_eq!(param(new), Some(true), "{new}");
    }
}

/// AC4 (R6): the core reads chats and messages only through `WahaClient`,
/// which applies [`merge_param`] to the version the server reported. The
/// mock's log shows it on every overview and messages call.
#[tokio::test]
async fn every_overview_and_messages_call_asks_for_merged_chats() {
    for (version, expected) in [
        ("2026.10.1", vec!["true"]),
        ("2026.3.1", vec!["true"]),
        ("2026.2.2", vec![]),
    ] {
        let mock = mock(version).await;
        let client = client(&mock);
        let reported = client.server_version().await.expect("answers");
        client.set_server_version(reported.waha_version().ok());

        let rows = client.chats_overview(SESSION, 50, 0, &[]).await;
        assert!(!rows.expect("answers").is_empty());
        let chat = id(ENGLISH_CHAT);
        let history = client
            .chat_messages(SESSION, &chat, &MessagesQuery::new(5))
            .await
            .expect("answers");
        let message = MessageId::parse(&history[0].id).expect("a full id");
        client
            .message(SESSION, &chat, &message, false)
            .await
            .expect("answers");
        client
            .all_messages(SESSION, 0, 5, 0)
            .await
            .expect("answers");
        client
            .message_by_bare_id(SESSION, message.bare())
            .await
            .expect("answers");

        let mut reads = mock.requests();
        reads.retain(|request| request.path.starts_with("/api/default/chats/"));
        assert_eq!(reads.len(), 5);
        for request in &reads {
            assert_eq!(
                param(request, "merge"),
                expected,
                "{version}: {}",
                request.path
            );
        }
    }
}

// ---- AC5: the LID endpoints -------------------------------------------------------

/// AC5 (R3): `/lids` is read in pages of 100 until a short one, and every
/// pair is learned. A thread under a listed LID merges on the way.
#[tokio::test]
async fn sync_lids_pages_until_a_short_page_and_learns_every_pair() {
    // The seed has 3 pairs. A last page that is full means one more request.
    for (added, offsets) in [(250, vec!["0", "100", "200"]), (97, vec!["0", "100"])] {
        let mut app = App::new().await;
        let mock = mock("2026.10.1").await;
        let pair = |n: usize| {
            (
                format!("2000000000{n:05}@lid"),
                format!("155510{n:05}@c.us"),
            )
        };
        mock.add_lid_pairs(SESSION, (0..added).map(pair).collect())
            .expect("adds");
        app.deliver(&pair(96).0, &["AAAA"]).await;

        app.normalizer
            .sync_lids(&client(&mock), &app.session)
            .await
            .expect("syncs");

        let requests = lid_requests(&mock);
        let sent: Vec<&str> = requests
            .iter()
            .flat_map(|request| param(request, "offset"))
            .collect();
        assert_eq!(sent, offsets);
        for request in &requests {
            assert_eq!(request.path, "/api/default/lids");
            assert_eq!(param(request, "limit"), ["100"]);
        }
        for n in [0, 96, added - 1] {
            let (lid, pn) = pair(n);
            assert_eq!(app.canonical(&lid).await, pn);
        }
        assert_eq!(app.canonical(LID_CHAT).await, ENGLISH_CHAT, "from the seed");
        assert_eq!(app.chat_ids().await, [pair(96).1]);
        assert_eq!(app.sent().len(), 2, "one merge");
    }
}

/// Reads the pairs of a mock session that has only these, and returns the
/// offsets that were asked for.
async fn sync_offsets(app: &App, pairs: Vec<(String, String)>) -> Vec<String> {
    let mock = mock("2026.10.1").await;
    mock.add_lid_pairs(STOPPED_SESSION, pairs).expect("adds");
    let session = SessionKey {
        name: STOPPED_SESSION.to_owned(),
        ..app.session.clone()
    };
    app.normalizer
        .sync_lids(&client(&mock), &session)
        .await
        .expect("syncs");
    let mut requests = mock.requests();
    requests.retain(|request| request.path == format!("/api/{STOPPED_SESSION}/lids"));
    requests
        .iter()
        .flat_map(|request| param(request, "offset"))
        .map(str::to_owned)
        .collect()
}

/// R3: a server that ignores `offset` gives the same full page every time,
/// and there is never a short one. The sync ends at the first page that
/// brings nothing new.
#[tokio::test]
async fn sync_lids_stops_at_a_page_that_brings_nothing_new() {
    let app = App::new().await;
    let pages: Vec<(String, String)> = (0..20 * 100)
        .map(|row| {
            let n = row % 100;
            (
                format!("2000000000{n:05}@lid"),
                format!("155510{n:05}@c.us"),
            )
        })
        .collect();
    let offsets = within("the sync ends", sync_offsets(&app, pages)).await;
    assert_eq!(offsets, ["0", "100"]);
}

/// R3: a full page without one usable pair is no reason to stop. The next
/// page can have one.
#[tokio::test]
async fn sync_lids_reads_on_after_a_page_without_usable_pairs() {
    let app = App::new().await;
    let mut pairs: Vec<(String, String)> = (0..100)
        .map(|n| (format!("2000000000{n:05}@lid"), String::new()))
        .collect();
    pairs.push((LID.to_owned(), PN.to_owned()));
    assert_eq!(sync_offsets(&app, pairs).await, ["0", "100"]);
    let session = SessionKey {
        name: STOPPED_SESSION.to_owned(),
        ..app.session.clone()
    };
    let canonical = app.normalizer.canonical(&session, &id(LID)).await;
    assert_eq!(canonical.expect("looks up"), id(PN));
}

/// R3, R7: ten lookups of one LID at once send one request. All of them get
/// the phone id, the pair is learned, and nobody asks again.
#[tokio::test]
async fn concurrent_lookups_of_a_lid_share_one_request() {
    let mut app = App::new().await;
    let mock = mock("2026.10.1").await;
    app.deliver(LID_CHAT, &["AAAA"]).await;
    let client = client(&mock);
    let mut lookups = JoinSet::new();
    for _ in 0..10 {
        let (normalizer, client, session) =
            (app.normalizer.clone(), client.clone(), app.session.clone());
        lookups.spawn(async move { normalizer.resolve(&client, &session, &id(LID_CHAT)).await });
    }
    for found in lookups.join_all().await {
        assert_eq!(found.expect("resolves"), id(ENGLISH_CHAT));
    }
    let again = app.resolve(&client, LID_CHAT).await;
    assert_eq!(again.expect("resolves"), id(ENGLISH_CHAT));

    let paths: Vec<String> = lid_requests(&mock).into_iter().map(|r| r.path).collect();
    assert_eq!(paths, ["/api/default/lids/100000000000022%40lid"]);
    assert_eq!(app.canonical(LID_CHAT).await, ENGLISH_CHAT);
    assert_eq!(app.chat_ids().await, [ENGLISH_CHAT]);
    assert_eq!(app.sent().len(), 2, "one merge");
}

/// Looks an unknown LID up and returns how many requests that took.
async fn requests_for_unknown_lid(
    app: &App,
    mock: &MockHandle,
    client: &WahaClient,
    lookups: usize,
) -> usize {
    let before = lid_requests(mock).len();
    let mut calls = JoinSet::new();
    for _ in 0..lookups {
        let (normalizer, client, session) =
            (app.normalizer.clone(), client.clone(), app.session.clone());
        calls.spawn(async move { normalizer.resolve(&client, &session, &id(LID)).await });
    }
    for found in calls.join_all().await {
        assert_eq!(found.expect("answers"), id(LID), "still unknown");
    }
    lid_requests(mock).len() - before
}

/// AC5 (R7): ten lookups of an unknown LID at once send one request. WAHA
/// answers `null`, and for 24 h nobody asks again.
#[tokio::test]
async fn an_unknown_lid_is_asked_once_a_day() {
    let app = App::new().await;
    let mock = mock("2026.10.1").await;
    let client = client(&mock);
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 10).await, 1);

    tokio::time::pause();
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 10).await, 0);
    tokio::time::advance(Duration::from_secs(23 * 3600)).await;
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 10).await, 0);
    tokio::time::advance(Duration::from_secs(3600)).await;
    // The clock runs again: the request needs real time.
    tokio::time::resume();
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 10).await, 1);
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 10).await, 0);
}

/// R7: what another source learned counts at once, also while the server's
/// `null` is still remembered.
#[tokio::test]
async fn a_pair_learned_elsewhere_beats_a_remembered_null() {
    let app = App::new().await;
    let mock = mock("2026.10.1").await;
    let client = client(&mock);
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 1).await, 1);
    app.learn(LID, PN).await;
    let found = app.resolve(&client, LID).await;
    assert_eq!(found.expect("resolves"), id(PN));
    assert_eq!(lid_requests(&mock).len(), 1);
}

/// R7 caches only a `null`: after a failure the next lookup asks again.
#[tokio::test]
async fn a_failed_lookup_is_an_error_and_is_not_remembered() {
    let app = App::new().await;
    let mock = mock("2026.10.1").await;
    let client = client(&mock);
    mock.fault("/api/{session}/lids/{lid}", Fault::status(500))
        .expect("a valid fault");
    let error = app
        .resolve(&client, LID_CHAT)
        .await
        .expect_err("the server failed");
    assert!(matches!(error, NormalizeError::Api(_)), "{error:?}");
    let found = app.resolve(&client, LID_CHAT).await;
    assert_eq!(found.expect("resolves"), id(ENGLISH_CHAT));
    assert_eq!(lid_requests(&mock).len(), 2);
}

/// R7: two sessions are two lookups. The answer can differ: a LID is known
/// through contacts and groups, which each account has its own of.
#[tokio::test]
async fn a_remembered_null_holds_for_one_session() {
    let app = App::new().await;
    let mock = mock("2026.10.1").await;
    let client = client(&mock);
    let sales = SessionKey {
        name: "sales".to_owned(),
        ..app.session.clone()
    };
    let unknown = app.normalizer.resolve(&client, &sales, &id(LID_CHAT)).await;
    assert_eq!(unknown.expect("answers"), id(LID_CHAT));
    let found = app.resolve(&client, LID_CHAT).await;
    assert_eq!(found.expect("resolves"), id(ENGLISH_CHAT));
    assert_eq!(app.canonical(LID_CHAT).await, ENGLISH_CHAT);
    let other = app.normalizer.canonical(&sales, &id(LID_CHAT)).await;
    assert_eq!(other.expect("looks up"), id(LID_CHAT));
}

/// Only a LID is worth a question: every other id is its own answer.
#[tokio::test]
async fn resolving_other_ids_sends_nothing() {
    let app = App::new().await;
    let mock = mock("2026.10.1").await;
    let client = client(&mock);
    for text in [PN, GROUP_CHAT, "status@broadcast"] {
        let found = app.resolve(&client, text).await;
        assert_eq!(found.expect("resolves"), id(text));
    }
    assert_eq!(mock.requests(), []);
}

/// The server's answer passes the same check as every pair: GOWS before
/// 2026.10.1 can answer with the account's own number (research contacts
/// §3.2). That counts as unknown.
#[tokio::test]
async fn an_answer_with_the_own_number_counts_as_unknown() {
    let app = App::new().await;
    app.store_account().await;
    let mock = mock("2026.8.1").await;
    mock.add_lid_pairs(SESSION, vec![(LID.to_owned(), ME.to_owned())])
        .expect("adds");
    let client = client(&mock);
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 3).await, 1);
    assert_eq!(requests_for_unknown_lid(&app, &mock, &client, 3).await, 0);
    assert_eq!(app.canonical(LID).await, LID);
}
