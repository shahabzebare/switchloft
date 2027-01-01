//! Ingest on a real `store.db`, and against `waha-mock` for REST pages (spec
//! M3-04, test plan). Nothing sleeps: the test of the batch window runs on
//! Tokio's paused clock.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};
use switchloft_store::repo::chats::{self, ChatFilter, StoredChat};
use switchloft_store::repo::messages::{self, Message};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self as sessions_repo, Session};
use switchloft_store::repo::{Direction, settings};
use switchloft_store::search::{self, SearchQuery};
use switchloft_store::{ReadConn, Store};
use tokio::time::timeout;
use waha_api::{ApiKey, ClientConfig, MessagesQuery, RetryPolicy, Url, WahaClient};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, SESSION};
use waha_mock::{DEFAULT_API_KEY, MockConfig, MockHandle, MockServer};
use waha_types::{Ack, ChatId, MeInfo, MessageId, SessionStatus, Tier, WaMessage, WahaEnvironment};
use waha_ws::{Event, GroupJoin, GroupUpdate};

use super::*;
use crate::events::UiEvent;
use crate::normalize::AliasSource;

/// The account of the session in these tests.
const ME: &str = "11111111111@c.us";
/// The other person of a direct chat.
const CONTACT: &str = "22222222222@c.us";
/// A group.
const GROUP: &str = "120363000000000001@g.us";

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

// ---- The harness -----------------------------------------------------------

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop. Removal errors
/// are ignored: on Windows the store can hold the files for a moment after it
/// is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-ingest-{}-{}",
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

/// A store with one server, and ingest over it.
struct Harness {
    store: Store,
    server: ServerId,
    normalizer: Normalizer,
    ingest: Ingest,
    events: mpsc::Receiver<crate::events::UiEvent>,
    signals: broadcast::Receiver<Ingested>,
    _dir: TempDir,
}

impl Harness {
    async fn new() -> Self {
        Self::with_hooks(Vec::new()).await
    }

    async fn with_hooks(hooks: Vec<Arc<dyn TxHook>>) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let server = ServerId::new();
        let row = Server {
            id: server,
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
        };
        store
            .write(move |conn| servers::insert(conn, &row))
            .await
            .expect("stores the server");
        let (sender, events) = mpsc::channel(4096);
        let normalizer = Normalizer::new(store.clone(), sender.clone());
        let ingest = Ingest::start(
            Changes::new(store.clone(), sender),
            normalizer.clone(),
            hooks,
        );
        let signals = ingest.subscribe();
        Self {
            store,
            server,
            normalizer,
            ingest,
            events,
            signals,
            _dir: dir,
        }
    }

    fn session(&self) -> SessionKey {
        SessionKey {
            server: self.server,
            name: "default".to_owned(),
        }
    }

    /// Queues an event of the session, as GOWS sends it.
    async fn live(&self, payload: Event) {
        self.live_as(Engine::Gows, None, payload).await;
    }

    async fn live_as(&self, engine: Engine, me: Option<MeInfo>, payload: Event) {
        let envelope = envelope(engine, me, payload);
        self.ingest.event(self.server, envelope).await;
    }

    /// Waits until everything queued so far is committed: an empty page goes
    /// after it.
    async fn settle(&self) {
        within("the queue", self.settle_unguarded()).await;
    }

    /// [`Harness::settle`] without the guard, for a test on the paused clock:
    /// while the runtime waits for the store's writer, which keeps real time,
    /// the clock jumps to the guard's end.
    async fn settle_unguarded(&self) {
        let page = self
            .ingest
            .page(self.session(), Engine::Gows, Origin::History, Vec::new());
        page.await.expect("ingest runs");
    }

    async fn page(&self, origin: Origin, messages: Vec<WaMessage>) -> Vec<Ingested> {
        let page = self
            .ingest
            .page(self.session(), Engine::Gows, origin, messages);
        within("the page", page).await.expect("stores the page")
    }

    /// Every signal so far.
    fn signals(&mut self) -> Vec<Ingested> {
        let mut out = Vec::new();
        while let Ok(signal) = self.signals.try_recv() {
            out.push(signal);
        }
        out
    }

    /// Every event so far.
    fn events(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }

    async fn read<T: Send + 'static>(
        &self,
        op: impl FnOnce(&ReadConn<'_>) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        self.store.read(op).await.expect("reads")
    }

    /// The session's chats, newest first.
    async fn chats(&self) -> Vec<StoredChat> {
        let filter = ChatFilter::Session(self.session());
        self.read(move |conn| Ok(chats::page(conn, &filter, None, 500)?.items))
            .await
    }

    async fn chat(&self, id: &str) -> Option<StoredChat> {
        let (session, id) = (self.session(), chat_id(id));
        self.read(move |conn| chats::get(conn, &session, &id)).await
    }

    /// Every message of the session, by chat and then oldest first.
    async fn messages(&self) -> Vec<StoredMessage> {
        let session = self.session();
        let chats = self.chats().await;
        self.read(move |conn| {
            let mut out = Vec::new();
            for chat in chats {
                let page = messages::page(
                    conn,
                    &session,
                    &chat.chat.chat_id,
                    None,
                    Direction::Newer,
                    500,
                )?;
                out.extend(page.items);
            }
            Ok(out)
        })
        .await
    }

    async fn message(&self, id: &str) -> Option<StoredMessage> {
        let (session, id) = (self.session(), message_id(id));
        self.read(move |conn| messages::get(conn, &session, &id))
            .await
    }

    /// The messages whose text has every word of `text`.
    async fn found(&self, text: &str) -> Vec<MessagePk> {
        let query = SearchQuery::new(text, 50);
        self.read(move |conn| Ok(search::search(conn, &query)?.items))
            .await
            .into_iter()
            .map(|hit| hit.pk)
            .collect()
    }

    /// Changes a stored message as `change` says, outside ingest: what #68
    /// will do for edits, revokes and acks.
    async fn change(&self, id: &str, change: impl FnOnce(&mut Message) + Send + 'static) {
        let (session, id) = (self.session(), message_id(id));
        self.store
            .write(move |conn| {
                let mut stored = messages::get(conn, &session, &id)?.ok_or(StoreError::NotFound)?;
                change(&mut stored.message);
                let pk = messages::upsert(conn, &stored.message)?;
                search::index_message(conn, pk, stored.message.body.as_deref(), None)
            })
            .await
            .expect("changes the message");
    }
}

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

fn chat_id(text: &str) -> ChatId {
    ChatId::parse(text).expect("a chat id")
}

fn message_id(text: &str) -> MessageId {
    MessageId::parse(text).expect("a message id")
}

fn me(id: &str) -> MeInfo {
    serde_json::from_value(json!({ "id": id, "pushName": "Me" })).expect("a MeInfo")
}

fn envelope(engine: Engine, me: Option<MeInfo>, payload: Event) -> Envelope {
    Envelope {
        id: "evt_01kdvdpqwrhfh8nqntnn13rf99".to_owned(),
        timestamp: 1_767_225_600_000,
        event: payload.name().to_owned(),
        session: "default".to_owned(),
        metadata: None,
        me,
        engine: Some(engine),
        environment: None,
        payload,
    }
}

fn wa_message(fields: Value) -> WaMessage {
    let mut message = json!({
        "from": CONTACT, "fromMe": false, "to": ME, "body": "Hi", "hasMedia": false,
        "ack": 2, "ackName": "DEVICE", "_data": {},
    });
    let object = message.as_object_mut().expect("an object");
    for (name, value) in fields.as_object().expect("an object") {
        object.insert(name.clone(), value.clone());
    }
    serde_json::from_value(message).expect("a message")
}

/// An incoming text in the direct chat.
fn text(bare: &str, ts: i64, body: &str) -> WaMessage {
    wa_message(json!({ "id": format!("false_{CONTACT}_{bare}"), "timestamp": ts, "body": body }))
}

fn any(message: WaMessage) -> Event {
    Event::MessageAny(Box::new(message))
}

/// Puts the payload of a mock builder into an event.
fn group_event<T: serde::de::DeserializeOwned>(payload: Value, event: fn(T) -> Event) -> Event {
    event(serde_json::from_value(payload).expect("a group event"))
}

// ---- AC1: the fixtures -----------------------------------------------------

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/events")
}

/// Every `message.any` fixture of an engine: `(case, envelope, payload)`,
/// sorted by case.
fn fixtures(engine: &str) -> Vec<(String, Envelope, WaMessage)> {
    let dir = fixtures_dir().join(engine).join("message.any");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("lists the fixtures") {
        let path = entry.expect("an entry").path();
        let case = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("a name")
            .to_owned();
        let text = std::fs::read_to_string(&path).expect("reads a fixture");
        let json: Value = serde_json::from_str(&text).expect("JSON");
        let decode = |field: &str| json[field].clone();
        let payload: WaMessage = serde_json::from_value(decode("payload")).expect("a message");
        let envelope = Envelope {
            id: decode("id").as_str().expect("an id").to_owned(),
            timestamp: decode("timestamp").as_i64().expect("a time"),
            event: "message.any".to_owned(),
            session: decode("session").as_str().expect("a session").to_owned(),
            metadata: None,
            me: serde_json::from_value(decode("me")).ok(),
            engine: serde_json::from_value(decode("engine")).ok(),
            environment: serde_json::from_value::<WahaEnvironment>(decode("environment")).ok(),
            payload: Event::MessageAny(Box::new(payload.clone())),
        };
        out.push((case, envelope, payload));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// The stored rows as text, for a snapshot: each chat, then each message by
/// the name of its case.
fn render(
    chats: &[StoredChat],
    rows: &[StoredMessage],
    cases: &BTreeMap<String, String>,
) -> String {
    let name = |id: &MessageId| {
        cases
            .get(&id.canonical_string())
            .cloned()
            .unwrap_or_else(|| id.canonical_string())
    };
    let by_pk: BTreeMap<MessagePk, &StoredMessage> = rows.iter().map(|row| (row.pk, row)).collect();
    let mut out = String::new();
    for chat in chats {
        let chat = &chat.chat;
        let last = chat
            .last_msg_pk
            .and_then(|pk| by_pk.get(&pk))
            .map(|row| name(&row.message.id));
        let _ = writeln!(
            out,
            "chat {}: name {:?}, last_ts {}, last message {:?}",
            chat.chat_id, chat.name, chat.last_ts, last
        );
    }
    let mut rows: Vec<_> = rows.iter().collect();
    rows.sort_by_key(|row| name(&row.message.id));
    for row in rows {
        let message = &row.message;
        let _ = writeln!(out, "\n{}:", name(&message.id));
        let _ = writeln!(out, "  msg_id: {}", message.id.canonical_string());
        let _ = writeln!(out, "  short_id: {}", message.id.bare());
        let _ = writeln!(out, "  chat_id: {}", message.chat_id);
        let sender = message.sender_id.as_ref().map(ToString::to_string);
        let _ = writeln!(out, "  sender_id: {sender:?}");
        let _ = writeln!(out, "  from_me: {}", message.id.from_me());
        let _ = writeln!(out, "  ts: {}", message.ts);
        let _ = writeln!(out, "  kind: {}", message.kind);
        let _ = writeln!(out, "  body: {:?}", message.body);
        let _ = writeln!(out, "  has_media: {}", message.has_media);
        let _ = writeln!(out, "  quoted_msg_id: {:?}", message.quoted_msg_id);
        let _ = writeln!(out, "  quoted_body: {:?}", message.quoted_body);
        let _ = writeln!(out, "  ack: {:?}", message.ack);
        let _ = writeln!(out, "  edited_at: {:?}", message.edited_at);
        let _ = writeln!(out, "  revoked: {}", message.revoked);
        let _ = writeln!(out, "  source: {:?}", message.source);
        let _ = writeln!(out, "  extra_json: {:?}", message.extra_json);
    }
    out
}

/// AC1 (R1, R2, R3, R5): the rows each engine's synthetic fixtures give, from
/// the socket. A sticker isn't there: research doesn't document how a
/// received one is marked (#210).
#[tokio::test]
async fn the_rows_of_every_engines_fixtures_match_their_snapshots() {
    for engine in ["webjs", "noweb", "gows"] {
        let h = Harness::new().await;
        let fixtures = fixtures(engine);
        let mut cases = BTreeMap::new();
        let mut payloads = BTreeMap::new();
        for (case, envelope, payload) in fixtures {
            let id = message_id(&payload.id).canonical_string();
            cases.insert(id.clone(), case);
            payloads.insert(id, payload);
            h.ingest.event(h.server, envelope).await;
        }
        h.settle().await;
        let (chats, rows) = (h.chats().await, h.messages().await);
        assert_eq!(rows.len(), payloads.len(), "{engine}: one row per fixture");
        for row in &rows {
            let id = row.message.id.canonical_string();
            let raw = row
                .message
                .raw_json
                .as_deref()
                .expect("the payload is kept");
            let raw: WaMessage = serde_json::from_str(raw).expect("the payload decodes");
            assert_eq!(Some(&raw), payloads.get(&id), "{engine}: raw_json of {id}");
        }
        let kinds: BTreeMap<&str, &str> = rows
            .iter()
            .map(|row| {
                (
                    cases[&row.message.id.canonical_string()].as_str(),
                    row.message.kind.as_str(),
                )
            })
            .collect();
        let expected = BTreeMap::from([
            ("document", "document"),
            ("formatted-text", "text"),
            ("group-text", "text"),
            ("image", "image"),
            ("location", "location"),
            ("own-api", "text"),
            ("reply", "text"),
            ("reply-no-id", "text"),
            ("text", "text"),
            ("vcard", "vcard"),
            ("video", "video"),
            ("voice", "voice"),
        ]);
        assert_eq!(kinds, expected, "{engine}");
        insta::assert_snapshot!(format!("ingest_{engine}"), render(&chats, &rows, &cases));
    }
}

/// R5: the quote is kept by its bare id when there is one, and always by its
/// text, so it renders without its target.
#[tokio::test]
async fn a_reply_keeps_the_quoted_id_when_there_is_one_and_always_the_text() {
    let h = Harness::new().await;
    let with_id = wa_message(json!({
        "id": format!("false_{CONTACT}_R1"), "timestamp": 10,
        "replyTo": { "id": "TARGET1", "body": "quoted text" },
    }));
    let without = wa_message(json!({
        "id": format!("false_{CONTACT}_R2"), "timestamp": 11,
        "replyTo": { "participant": ME, "body": "no id here" },
    }));
    let nothing = wa_message(
        json!({ "id": format!("false_{CONTACT}_R3"), "timestamp": 12, "replyTo": null }),
    );
    h.page(Origin::History, vec![with_id, without, nothing])
        .await;
    let quote = async |bare: &str| {
        let row = h
            .message(&format!("false_{CONTACT}_{bare}"))
            .await
            .expect("stored");
        (row.message.quoted_msg_id, row.message.quoted_body)
    };
    assert_eq!(
        quote("R1").await,
        (Some("TARGET1".to_owned()), Some("quoted text".to_owned()))
    );
    assert_eq!(quote("R2").await, (None, Some("no id here".to_owned())));
    assert_eq!(quote("R3").await, (None, None));
}

// ---- R2: chats, senders and ids --------------------------------------------

/// R2: the chat comes from the full id, the group sender from `participant`,
/// else `author`, else the id; an incoming direct message's sender is its
/// chat, and one's own message has none. Device numbers are cut off.
#[tokio::test]
async fn the_chat_comes_from_the_id_and_the_sender_from_participant_then_author() {
    let h = Harness::new().await;
    let group = |bare: &str, mut fields: Value| {
        fields["id"] = json!(format!("false_{GROUP}_{bare}"));
        fields["timestamp"] = json!(20);
        fields["from"] = json!(GROUP);
        wa_message(fields)
    };
    let messages = vec![
        group(
            "P1",
            json!({ "participant": "100000000000044@lid", "author": "44444444444@c.us" }),
        ),
        group(
            "P2",
            json!({ "participant": null, "author": "44444444444@c.us" }),
        ),
        group("P3", json!({ "participant": "100000000000044:7@lid" })),
        wa_message(json!({
            "id": format!("false_{GROUP}_P4_44444444444@c.us"), "timestamp": 20, "from": GROUP,
        })),
        text("D1", 21, "incoming"),
        wa_message(json!({
            "id": format!("true_{CONTACT}_D2"), "timestamp": 22, "from": ME, "fromMe": true,
            "to": CONTACT, "source": "app",
        })),
        // `from` says otherwise, but the id names the chat.
        wa_message(
            json!({ "id": format!("false_{CONTACT}_D3"), "timestamp": 23, "from": "33333333333@c.us" }),
        ),
    ];
    h.page(Origin::History, messages).await;
    let row = async |id: String| {
        let row = h.message(&id).await.expect("stored").message;
        (
            row.chat_id.to_string(),
            row.sender_id.map(|id| id.to_string()),
        )
    };
    let sender = |id: &str| Some(id.to_owned());
    assert_eq!(
        row(format!("false_{GROUP}_P1")).await,
        (GROUP.to_owned(), sender("100000000000044@lid"))
    );
    assert_eq!(
        row(format!("false_{GROUP}_P2")).await,
        (GROUP.to_owned(), sender("44444444444@c.us"))
    );
    assert_eq!(
        row(format!("false_{GROUP}_P3")).await,
        (GROUP.to_owned(), sender("100000000000044@lid"))
    );
    assert_eq!(
        row(format!("false_{GROUP}_P4_44444444444@c.us")).await,
        (GROUP.to_owned(), sender("44444444444@c.us"))
    );
    assert_eq!(
        row(format!("false_{CONTACT}_D1")).await,
        (CONTACT.to_owned(), sender(CONTACT))
    );
    assert_eq!(
        row(format!("true_{CONTACT}_D2")).await,
        (CONTACT.to_owned(), None)
    );
    assert_eq!(
        row(format!("false_{CONTACT}_D3")).await,
        (CONTACT.to_owned(), sender(CONTACT))
    );
}

/// R2: when nothing names the sender of an incoming message, it is the chat
/// only where research says so: a direct chat, and a channel, whose posts
/// have no `participant` or `author` (research channels §3.5). A group or
/// status message without one has no sender; a status poster is the end of
/// the id (research channels, gotcha 27).
#[tokio::test]
async fn an_unnamed_sender_is_the_chat_only_in_a_direct_chat_or_a_channel() {
    let h = Harness::new().await;
    const CHANNEL: &str = "123123@newsletter";
    const STATUS: &str = "status@broadcast";
    let incoming = |id: String, from: &str| {
        wa_message(json!({ "id": id, "timestamp": 25, "from": from, "participant": null }))
    };
    let messages = vec![
        incoming(format!("false_{GROUP}_U1"), GROUP),
        incoming(format!("false_{STATUS}_U2"), STATUS),
        incoming(format!("false_{STATUS}_U3_{CONTACT}"), STATUS),
        incoming(format!("false_{CHANNEL}_U4"), CHANNEL),
    ];
    h.page(Origin::History, messages).await;
    let sender = async |id: String| {
        let row = h.message(&id).await.expect("stored").message;
        row.sender_id.map(|id| id.to_string())
    };
    assert_eq!(sender(format!("false_{GROUP}_U1")).await, None, "a group");
    assert_eq!(sender(format!("false_{STATUS}_U2")).await, None, "a status");
    assert_eq!(
        sender(format!("false_{STATUS}_U3_{CONTACT}")).await,
        Some(CONTACT.to_owned()),
        "a status names its poster at the end of its id"
    );
    assert_eq!(
        sender(format!("false_{CHANNEL}_U4")).await,
        Some(CHANNEL.to_owned()),
        "a channel"
    );
}

/// R2: an id that is only the bare id falls back to `fromMe ? to : from`. An
/// id that can't name a message is skipped, and the rest still goes in.
#[tokio::test]
async fn a_bare_id_falls_back_to_to_or_from_and_an_unusable_one_is_skipped() {
    let h = Harness::new().await;
    let messages = vec![
        wa_message(
            json!({ "id": "3EB0OWN", "timestamp": 30, "from": ME, "fromMe": true, "to": CONTACT }),
        ),
        wa_message(json!({ "id": "3EB0THEIRS", "timestamp": 31 })),
        wa_message(json!({ "id": "not an id", "timestamp": 32 })),
        wa_message(json!({ "id": "3EB0NOFROMME", "timestamp": 33, "fromMe": null })),
        text("KEPT", 34, "after the bad ones"),
    ];
    let stored = h.page(Origin::History, messages).await;
    assert_eq!(stored.len(), 3);
    let ids: Vec<String> = h
        .messages()
        .await
        .into_iter()
        .map(|row| row.message.id.canonical_string())
        .collect();
    assert_eq!(
        ids,
        [
            format!("true_{CONTACT}_3EB0OWN"),
            format!("false_{CONTACT}_3EB0THEIRS"),
            format!("false_{CONTACT}_KEPT"),
        ]
    );
}

/// R2 with #66: a `@lid` whose phone number is known files the chat and the
/// sender under the phone id.
#[tokio::test]
async fn a_known_lid_is_filed_under_its_phone_id() {
    let h = Harness::new().await;
    h.normalizer
        .learn_alias(
            &h.session(),
            chat_id("100000000000022@lid"),
            chat_id(CONTACT),
            AliasSource::LidList,
        )
        .await
        .expect("learns");
    let message = wa_message(json!({
        "id": "false_100000000000022@lid_L1", "timestamp": 40, "from": "100000000000022@lid",
    }));
    h.page(Origin::History, vec![message]).await;
    let row = h
        .message("false_100000000000022@lid_L1")
        .await
        .expect("stored")
        .message;
    assert_eq!(row.chat_id, chat_id(CONTACT));
    assert_eq!(row.sender_id, Some(chat_id(CONTACT)));
    assert_eq!(h.chats().await.len(), 1);
}

/// R2 with #66: GOWS names the sender's other id in
/// `_data.Info.SenderAlt`. Ingest learns the pair before it files the
/// message, so the thread is the phone id's.
#[tokio::test]
async fn a_gows_sender_alt_is_learned_before_the_message_is_filed() {
    let h = Harness::new().await;
    let message = wa_message(json!({
        "id": "false_100000000000022@lid_S1", "timestamp": 41, "from": "100000000000022@lid",
        "_data": { "Info": { "SenderAlt": "22222222222@s.whatsapp.net" } },
    }));
    h.live(any(message)).await;
    h.settle().await;
    let row = h
        .message("false_100000000000022@lid_S1")
        .await
        .expect("stored")
        .message;
    assert_eq!(row.chat_id, chat_id(CONTACT));
    let chats: Vec<String> = h
        .chats()
        .await
        .into_iter()
        .map(|chat| chat.chat.chat_id.to_string())
        .collect();
    assert_eq!(chats, [CONTACT]);
}

/// R2 with #66, Plan §4.5: the new pairs a batch carries are learned in one
/// write for the session, not one each. Every write waits for the store's
/// 16 ms window, and live events wait behind it.
#[tokio::test]
async fn the_new_pairs_of_a_batch_are_learned_in_one_write() {
    let h = Harness::new().await;
    let from = |n: u32, bare: &str| {
        wa_message(json!({
            "id": format!("false_{GROUP}_{bare}"), "timestamp": 42, "from": GROUP,
            "participant": format!("10000000000005{n}@lid"),
            "_data": { "Info": { "SenderAlt": format!("5555555555{n}@s.whatsapp.net") } },
        }))
    };
    let messages = vec![
        from(1, "SA1"),
        from(2, "SA2"),
        from(3, "SA3"),
        from(1, "SA4"),
    ];
    h.page(Origin::History, messages).await;
    assert_eq!(h.normalizer.writes(), 1, "one write for three new pairs");
    for (n, bare) in [(1, "SA1"), (2, "SA2"), (3, "SA3"), (1, "SA4")] {
        let row = h
            .message(&format!("false_{GROUP}_{bare}"))
            .await
            .expect("stored")
            .message;
        let phone = chat_id(&format!("5555555555{n}@c.us"));
        assert_eq!(row.sender_id, Some(phone), "{bare} under the phone id");
    }
}

/// R2: messages, the chat's last message and the search index are written
/// together. The chat points at its newest message: an older one from
/// history doesn't move it back.
#[tokio::test]
async fn the_chat_points_at_its_newest_message_and_the_text_is_found() {
    let h = Harness::new().await;
    h.page(Origin::Initial, vec![text("T10", 10, "tenth hour")])
        .await;
    h.page(Origin::History, vec![text("T05", 5, "fifth hour")])
        .await;
    let chat = h.chat(CONTACT).await.expect("the chat").chat;
    let t10 = h
        .message(&format!("false_{CONTACT}_T10"))
        .await
        .expect("stored");
    assert_eq!((chat.last_ts, chat.last_msg_pk), (10, Some(t10.pk)));
    h.page(Origin::GapFill, vec![text("T20", 20, "twentieth hour")])
        .await;
    let chat = h.chat(CONTACT).await.expect("the chat").chat;
    let t20 = h
        .message(&format!("false_{CONTACT}_T20"))
        .await
        .expect("stored");
    assert_eq!((chat.last_ts, chat.last_msg_pk), (20, Some(t20.pk)));
    assert_eq!(h.found("fifth").await.len(), 1);
    assert_eq!(h.found("hour").await.len(), 3);
}

/// R1: only the four events add messages and chats. Others, a payload that
/// didn't decode, and an edit of a message that isn't stored (it waits for
/// the message, spec M3-05) add none.
#[tokio::test]
async fn other_events_are_ignored() {
    let h = Harness::new().await;
    for payload in [
        Event::Unknown {
            event: "message.any".to_owned(),
            payload: json!({ "id": 5 }),
        },
        Event::PresenceUpdate(serde_json::from_value(json!({ "id": CONTACT })).expect("decodes")),
        Event::MessageEdited(Box::new(
            serde_json::from_value(json!({
                "id": format!("false_{CONTACT}_E1"), "timestamp": 1, "body": "edited",
                "editedMessageId": "X",
            }))
            .expect("decodes"),
        )),
    ] {
        h.live(payload).await;
    }
    h.settle().await;
    assert_eq!(h.messages().await, []);
    assert_eq!(h.chats().await, []);
}

/// What was received for an earlier account of the session must not be
/// filed under the account it has now (spec M1-15b, R2; `accounts`).
#[tokio::test]
async fn an_event_of_another_account_than_the_sessions_is_not_stored() {
    let h = Harness::new().await;
    let session = Session {
        key: h.session(),
        status: SessionStatus::Working,
        status_data_json: None,
        status_at: None,
        me_id: Some(chat_id(ME)),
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
    };
    h.store
        .write(move |conn| sessions_repo::upsert(conn, &session))
        .await
        .expect("stores the session");
    h.live_as(
        Engine::Gows,
        Some(me("99999999999@c.us")),
        any(text("OLD", 50, "old account")),
    )
    .await;
    h.live_as(
        Engine::Gows,
        Some(me(ME)),
        any(text("NEW", 51, "this account")),
    )
    .await;
    h.live_as(Engine::Gows, None, any(text("NOME", 52, "no me")))
        .await;
    h.settle().await;
    let ids: Vec<String> = h
        .messages()
        .await
        .into_iter()
        .map(|row| row.message.id.bare().to_owned())
        .collect();
    assert_eq!(ids, ["NEW", "NOME"]);
}

// ---- AC2 (R4): what an upsert never undoes ---------------------------------

/// AC2: a history page after a revoke, an edit and a higher ack leaves all
/// three as they are, and the search still finds the edited text only.
#[tokio::test]
async fn a_history_upsert_keeps_a_revoke_an_edit_and_a_higher_ack() {
    let h = Harness::new().await;
    let original = vec![
        text("REVOKED", 60, "gone soon"),
        text("EDITED", 61, "first draft"),
        text("ACKED", 62, "read me"),
    ];
    h.live(any(original[0].clone())).await;
    h.live(any(original[1].clone())).await;
    h.live(any(original[2].clone())).await;
    h.settle().await;
    let id = |bare: &str| format!("false_{CONTACT}_{bare}");
    h.change(&id("REVOKED"), |message| {
        message.revoked = true;
        message.body = None;
    })
    .await;
    h.change(&id("EDITED"), |message| {
        message.body = Some("final words".to_owned());
        message.edited_at = Some(70);
    })
    .await;
    h.change(&id("ACKED"), |message| message.ack = Some(Ack::Read))
        .await;

    // History brings them again as they were sent, with a lower ack.
    let again: Vec<WaMessage> = original
        .into_iter()
        .map(|message| WaMessage {
            ack: Some(Ack::Server),
            ..message
        })
        .collect();
    h.page(Origin::History, again).await;
    let revoked = h.message(&id("REVOKED")).await.expect("stored").message;
    assert!(revoked.revoked, "still revoked");
    assert_eq!(revoked.body, None, "its text stays gone");
    let edited = h.message(&id("EDITED")).await.expect("stored").message;
    assert_eq!(
        (edited.body.as_deref(), edited.edited_at),
        (Some("final words"), Some(70))
    );
    let acked = h.message(&id("ACKED")).await.expect("stored").message;
    assert_eq!(acked.ack, Some(Ack::Read));
    assert_eq!(h.found("draft").await, []);
    assert_eq!(h.found("final").await.len(), 1);
}

/// R4: a body that changed without an edit the app knows about is newer
/// than nothing, so it replaces the stored one, and the search follows it.
#[tokio::test]
async fn a_new_body_without_a_known_edit_replaces_the_old_one() {
    let h = Harness::new().await;
    h.page(Origin::Initial, vec![text("B1", 80, "before")])
        .await;
    h.page(Origin::History, vec![text("B1", 80, "after")]).await;
    let row = h
        .message(&format!("false_{CONTACT}_B1"))
        .await
        .expect("stored")
        .message;
    assert_eq!(row.body.as_deref(), Some("after"));
    assert_eq!(h.found("before").await, []);
    assert_eq!(
        h.found("after").await,
        [h.message(&format!("false_{CONTACT}_B1"))
            .await
            .expect("stored")
            .pk]
    );
}

/// R4: a copy without a body leaves the text out, so the stored text stays
/// and is still found. Removing text is an edit or a revoke (#68).
#[tokio::test]
async fn a_copy_without_a_body_keeps_the_stored_text() {
    let h = Harness::new().await;
    let id = format!("false_{CONTACT}_NB1");
    h.page(Origin::Initial, vec![text("NB1", 81, "kept words")])
        .await;
    let copy = WaMessage {
        body: None,
        ack: Some(Ack::Read),
        ..text("NB1", 81, "kept words")
    };
    h.page(Origin::History, vec![copy]).await;
    let row = h.message(&id).await.expect("stored");
    assert_eq!(row.message.ack, Some(Ack::Read), "the ack rises");
    assert_eq!(row.message.body.as_deref(), Some("kept words"));
    assert_eq!(h.found("kept").await, [row.pk]);
}

/// R3, R4: a REST page fetched without `downloadMedia` (servers before
/// 2026.8.2, research apps-integrations-releases) says `hasMedia: true` and
/// has no `media`. Alone it is stored as `unknown` with media. It never
/// replaces the kind a socket copy gave, nor clears the media flag.
#[tokio::test]
async fn a_page_with_media_but_no_media_object_keeps_a_known_kind() {
    let h = Harness::new().await;
    let alone = format!("false_{CONTACT}_HM1");
    let bare = |id: &str, ts: i64| {
        wa_message(json!({
            "id": id, "timestamp": ts, "body": null, "hasMedia": true,
            "ack": 3, "ackName": "READ",
        }))
    };
    h.page(Origin::History, vec![bare(&alone, 90)]).await;
    let row = h.message(&alone).await.expect("stored").message;
    assert_eq!(row.kind, "unknown");
    assert!(row.has_media);

    let known = format!("false_{CONTACT}_HM2");
    h.live(any(wa_message(json!({
        "id": known, "timestamp": 91, "body": null, "hasMedia": true,
        "media": { "url": null, "mimetype": "image/jpeg" },
    }))))
    .await;
    h.settle().await;
    assert_eq!(
        h.message(&known).await.expect("stored").message.kind,
        "image"
    );
    h.page(Origin::History, vec![bare(&known, 91)]).await;
    let row = h.message(&known).await.expect("stored").message;
    assert_eq!(row.kind, "image", "unknown never replaces a known kind");
    assert!(row.has_media);
    assert_eq!(row.ack, Some(Ack::Read), "the ack rises");
}

/// R4, as M3-03 does when two chats merge (`fold_messages`): a message
/// deleted for everyone whose text is gone gets none of its content back
/// from a later copy. Not its text (in `raw_json`), its quote, its location
/// or its media: only the ack rises.
#[tokio::test]
async fn a_revoked_message_without_text_gets_no_content_back_from_a_copy() {
    let h = Harness::new().await;
    let id = format!("false_{CONTACT}_RV1");
    h.live(any(text("RV1", 64, "secret words"))).await;
    h.settle().await;
    h.change(&id, |message| {
        message.revoked = true;
        message.body = None;
        message.raw_json = None;
    })
    .await;
    let before = h.message(&id).await.expect("stored").message;

    let copy = wa_message(json!({
        "id": id, "timestamp": 64, "body": "secret words", "ack": 3, "ackName": "READ",
        "hasMedia": true, "media": { "url": null, "mimetype": "image/jpeg" },
        "replyTo": { "id": "TARGET9", "body": "quoted secret" },
        "location": { "latitude": "38.89372", "longitude": "-77.09697", "name": "Secret place" },
    }));
    h.page(Origin::History, vec![copy]).await;
    let after = h.message(&id).await.expect("stored").message;
    assert_eq!(
        after,
        Message {
            ack: Some(Ack::Read),
            ..before
        }
    );
    assert_eq!(h.found("secret").await, []);
}

/// R4: an edited message keeps the payload it has when an older copy comes
/// with a higher ack: the copy's payload holds the text from before the
/// edit.
#[tokio::test]
async fn an_edited_message_keeps_its_payload_when_an_older_copy_comes() {
    let h = Harness::new().await;
    let id = format!("false_{CONTACT}_ED1");
    h.live(any(text("ED1", 65, "first draft"))).await;
    h.settle().await;
    let edited = r#"{"body":"final words"}"#;
    h.change(&id, |message| {
        message.body = Some("final words".to_owned());
        message.edited_at = Some(70);
        message.raw_json = Some(edited.to_owned());
    })
    .await;

    let copy = WaMessage {
        ack: Some(Ack::Read),
        ..text("ED1", 65, "first draft")
    };
    h.page(Origin::History, vec![copy]).await;
    let row = h.message(&id).await.expect("stored").message;
    assert_eq!(row.ack, Some(Ack::Read), "the ack rises");
    assert_eq!(
        (row.body.as_deref(), row.raw_json.as_deref()),
        (Some("final words"), Some(edited))
    );
}

// ---- AC3 (R6): groups ------------------------------------------------------

/// A system row: its kind, time, `extra_json`, `from_me` and sender.
type SystemRow = (String, i64, Option<String>, bool, Option<String>);

/// AC3: a join names the group; a repeated join of one's own id is one
/// system row; a promote is another; a subject change renames the chat. A
/// change of a kind this build doesn't know is no row.
#[tokio::test]
async fn group_events_name_the_chat_and_write_one_system_row_each() {
    use waha_mock::builders::{self, GroupInfo, Participant, ParticipantsChange, Role};
    let h = Harness::new().await;
    let engine = waha_mock::Engine::Gows;
    let me = Participant {
        id: "100000000000001@lid".to_owned(),
        pn: Some(ME.to_owned()),
        role: Role::Participant,
    };
    let other = Participant {
        id: "100000000000044@lid".to_owned(),
        pn: None,
        role: Role::Admin,
    };
    let info = GroupInfo {
        id: GROUP.to_owned(),
        subject: "Old name".to_owned(),
        description: String::new(),
        invite: None,
        members_can_add_new_member: true,
        members_can_send_messages: true,
        new_members_approval_required: false,
        participants: vec![me.clone(), other.clone()],
    };
    let joined = builders::group_v2_participants(
        engine,
        GROUP,
        ParticipantsChange::Join,
        std::slice::from_ref(&me),
        1_767_225_700,
    );
    let promoted = builders::group_v2_participants(
        engine,
        GROUP,
        ParticipantsChange::Promote,
        std::slice::from_ref(&other),
        1_767_225_800,
    );
    let mut kicked = builders::group_v2_participants(
        engine,
        GROUP,
        ParticipantsChange::Leave,
        std::slice::from_ref(&other),
        1_767_225_850,
    );
    kicked["type"] = json!("kick");
    let mut subject = serde_json::Map::new();
    subject.insert("subject".to_owned(), json!("New name"));
    let renamed = builders::group_v2_update(engine, GROUP, &subject, 1_767_225_900);
    let mut described = serde_json::Map::new();
    described.insert("description".to_owned(), json!("Only the description"));
    let described = builders::group_v2_update(engine, GROUP, &described, 1_767_225_950);

    h.live(group_event(
        builders::group_v2_join(engine, &info, 1_767_225_650),
        |join: GroupJoin| Event::GroupJoin(Box::new(join)),
    ))
    .await;
    h.settle().await;
    assert_eq!(
        h.chat(GROUP).await.expect("the group").chat.name.as_deref(),
        Some("Old name")
    );
    for payload in [joined.clone(), joined, promoted, kicked] {
        h.live(group_event(payload, Event::GroupParticipants)).await;
    }
    h.live(group_event(renamed, |update: GroupUpdate| {
        Event::GroupUpdate(Box::new(update))
    }))
    .await;
    h.live(group_event(described, |update: GroupUpdate| {
        Event::GroupUpdate(Box::new(update))
    }))
    .await;
    h.settle().await;

    let chat = h.chat(GROUP).await.expect("the group").chat;
    assert_eq!(chat.name.as_deref(), Some("New name"));
    let rows: Vec<SystemRow> = h
        .messages()
        .await
        .into_iter()
        .map(|row| {
            let message = row.message;
            (
                message.kind,
                message.ts,
                message.extra_json,
                message.id.from_me(),
                message.sender_id.map(|id| id.to_string()),
            )
        })
        .collect();
    let extra = |action: &str, id: &str, pn: Option<&str>| {
        Some(json!({ "action": action, "participants": [{ "id": id, "pn": pn }] }).to_string())
    };
    assert_eq!(
        rows,
        [
            (
                "system".to_owned(),
                1_767_225_700,
                extra("join", "100000000000001@lid", Some(ME)),
                false,
                None
            ),
            (
                "system".to_owned(),
                1_767_225_800,
                extra("promote", "100000000000044@lid", None),
                false,
                None
            ),
        ]
    );
    assert_eq!(
        chat.last_ts, 1_767_225_800,
        "a system row is the chat's last message"
    );
}

// ---- Spec M3-22, AC2 (R4): the group cache ------------------------------------

/// The account's `@lid` in these tests.
const ME_LID: &str = "100000000000001@lid";

mod cache {
    //! The group events of spec M3-22 (R4, R8): each sequence ends in the
    //! expected cache, with the group's chat told.
    use switchloft_store::repo::aliases;
    use switchloft_store::repo::groups as stored;
    use waha_mock::builders::{self, GroupInfo, Participant, ParticipantsChange, Role};
    use waha_ws::{GroupJoin, GroupLeave, GroupUpdate};

    use super::*;

    const ENGINE: waha_mock::Engine = waha_mock::Engine::Gows;

    fn member(id: &str, pn: Option<&str>, role: Role) -> Participant {
        Participant {
            id: id.to_owned(),
            pn: pn.map(str::to_owned),
            role,
        }
    }

    fn me() -> Participant {
        member(ME_LID, Some(ME), Role::Superadmin)
    }

    fn info() -> GroupInfo {
        GroupInfo {
            id: GROUP.to_owned(),
            subject: "Team".to_owned(),
            description: "Plans".to_owned(),
            invite: Some("https://chat.whatsapp.com/X".to_owned()),
            members_can_add_new_member: false,
            members_can_send_messages: true,
            new_members_approval_required: true,
            participants: vec![
                me(),
                member("100000000000044@lid", Some("44444444444@c.us"), Role::Admin),
            ],
        }
    }

    fn join(at: i64) -> Event {
        group_event(
            builders::group_v2_join(ENGINE, &info(), at),
            |join: GroupJoin| Event::GroupJoin(Box::new(join)),
        )
    }

    fn leave(at: i64) -> Event {
        group_event(
            builders::group_v2_leave(ENGINE, GROUP, at),
            Event::GroupLeave as fn(GroupLeave) -> Event,
        )
    }

    fn update(changes: Value, at: i64) -> Event {
        let changes = changes.as_object().expect("an object").clone();
        group_event(
            builders::group_v2_update(ENGINE, GROUP, &changes, at),
            |update: GroupUpdate| Event::GroupUpdate(Box::new(update)),
        )
    }

    fn members(change: ParticipantsChange, who: &[Participant], at: i64) -> Event {
        group_event(
            builders::group_v2_participants(ENGINE, GROUP, change, who, at),
            Event::GroupParticipants,
        )
    }

    impl Harness {
        /// The session's row, with its account's two ids.
        async fn with_account(self) -> Self {
            let mut row = Session {
                key: self.session(),
                ..sessions_repo_session(self.session())
            };
            row.me_id = Some(chat_id(ME));
            row.me_lid = Some(chat_id(ME_LID));
            self.store
                .write(move |conn| sessions_repo::upsert(conn, &row))
                .await
                .expect("stores the session");
            self
        }

        /// The group's cache as text: its row, then each member.
        async fn group_cache(&self) -> String {
            let (session, id) = (self.session(), chat_id(GROUP));
            let (group, members) = self
                .read(move |conn| {
                    Ok((
                        stored::get(conn, &session, &id)?,
                        stored::participants(conn, &session, &id)?,
                    ))
                })
                .await;
            let mut text = format!("{group:#?}\n");
            for member in members {
                let _ = writeln!(
                    text,
                    "{} pn={:?} role={:?}",
                    member.id, member.pn, member.role
                );
            }
            text
        }

        /// Whether the events so far told the group's chat.
        fn told_the_group(&mut self) -> bool {
            self.events().iter().any(|event| {
                matches!(event, UiEvent::ChatsUpsert { chats }
                    if chats.iter().any(|stored| stored.chat.chat_id.to_string() == GROUP))
            })
        }
    }

    /// A session row with only its key.
    fn sessions_repo_session(key: SessionKey) -> Session {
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

    /// AC2: a join stores the whole group; members join, are promoted,
    /// demoted and leave, each event twice, and the cache ends as if each
    /// came once. The group's chat is told, and the members' pairs are
    /// learned.
    #[tokio::test]
    async fn a_join_then_member_changes_end_in_the_expected_cache() {
        let mut h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        h.settle().await;
        assert!(h.told_the_group());
        let (session, lid) = (h.session(), chat_id("100000000000044@lid"));
        let learned = h
            .read(move |conn| aliases::canonical(conn, &session, &lid))
            .await;
        assert_eq!(learned.to_string(), "44444444444@c.us");

        let newcomer = member(
            "100000000000055@lid",
            Some("55555555555@c.us"),
            Role::Participant,
        );
        for (change, at) in [
            (ParticipantsChange::Join, 1_767_225_700),
            (ParticipantsChange::Promote, 1_767_225_800),
            (ParticipantsChange::Demote, 1_767_225_900),
        ] {
            for _ in 0..2 {
                h.live(members(change, std::slice::from_ref(&newcomer), at))
                    .await;
            }
        }
        h.settle().await;
        assert!(h.told_the_group());
        insta::assert_snapshot!(
            "group_cache_after_join_promote_demote",
            h.group_cache().await
        );

        for _ in 0..2 {
            h.live(members(
                ParticipantsChange::Leave,
                std::slice::from_ref(&newcomer),
                1_767_226_000,
            ))
            .await;
        }
        h.settle().await;
        insta::assert_snapshot!("group_cache_after_the_member_left", h.group_cache().await);
    }

    /// AC2, R8, gotcha 13: the account's own leave, sent twice in
    /// `group.v2.participants`, sets `left_at` once and drops it from the
    /// members; its own join, twice, clears it and adds it back.
    #[tokio::test]
    async fn a_repeated_own_join_and_leave_is_applied_once() {
        let mut h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        let own = member(ME_LID, None, Role::Participant);
        for _ in 0..2 {
            h.live(members(
                ParticipantsChange::Leave,
                std::slice::from_ref(&own),
                1_767_226_100,
            ))
            .await;
        }
        h.settle().await;
        assert!(h.told_the_group());
        insta::assert_snapshot!(
            "group_cache_after_an_own_leave_twice",
            h.group_cache().await
        );
        for _ in 0..2 {
            h.live(members(
                ParticipantsChange::Join,
                std::slice::from_ref(&own),
                1_767_226_200,
            ))
            .await;
        }
        h.settle().await;
        insta::assert_snapshot!("group_cache_after_an_own_join_twice", h.group_cache().await);
    }

    /// AC2, gotcha 13: an update that carries only the description keeps
    /// the subject and the settings; one that carries a setting changes only
    /// that one. Each tells the group's chat.
    #[tokio::test]
    async fn a_partial_update_changes_only_what_it_carries() {
        let mut h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        h.settle().await;
        h.events();
        h.live(update(json!({ "description": "New plans" }), 1_767_225_700))
            .await;
        h.settle().await;
        assert!(h.told_the_group(), "a description-only update is told");
        h.live(update(
            json!({ "membersCanSendMessages": false }),
            1_767_225_800,
        ))
        .await;
        h.settle().await;
        insta::assert_snapshot!("group_cache_after_partial_updates", h.group_cache().await);
        assert_eq!(
            h.chat(GROUP).await.expect("the group").chat.name.as_deref(),
            Some("Team"),
            "the chat keeps its name"
        );
    }

    /// Fix round 2, M2: a join is the whole group: what it doesn't carry
    /// goes.
    #[tokio::test]
    async fn a_join_replaces_what_the_group_no_longer_has() {
        let h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        h.settle().await;
        let bare = json!({
            "timestamp": 1_767_225_700,
            "group": { "id": GROUP, "subject": "Team" },
            "_data": {},
        });
        h.live(group_event(bare, |join: GroupJoin| {
            Event::GroupJoin(Box::new(join))
        }))
        .await;
        h.settle().await;
        let (session, id) = (h.session(), chat_id(GROUP));
        let group = h
            .read(move |conn| stored::get(conn, &session, &id))
            .await
            .expect("stored");
        assert_eq!(group.fields.subject.as_deref(), Some("Team"));
        assert_eq!(group.fields.description, None);
        assert_eq!(group.fields.invite, None);
        assert_eq!(group.fields.settings, stored::GroupSettings::default());
    }

    /// Review of fix round 2, Medium 1: an own join that comes as `left`
    /// says the account is out, so it doesn't clear `left_at`.
    #[tokio::test]
    async fn an_own_join_as_left_keeps_the_account_out() {
        let h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        h.live(leave(1_767_226_300)).await;
        let own = member(ME_LID, Some(ME), Role::Left);
        h.live(members(
            ParticipantsChange::Join,
            std::slice::from_ref(&own),
            1_767_226_400,
        ))
        .await;
        h.settle().await;
        let cache = h.group_cache().await;
        assert!(cache.contains("1767226300"), "{cache}");
        assert!(!cache.contains(ME_LID), "no row of the account: {cache}");
        h.live(members(
            ParticipantsChange::Join,
            std::slice::from_ref(&own),
            1_767_226_400,
        ))
        .await;
        h.settle().await;
        assert_eq!(h.group_cache().await, cache, "a repeat changes nothing");
    }

    /// Review of fix round 3, L-4: the account's own leave in
    /// `group.v2.participants` drops its stored row also when that row
    /// names it by its other id, which neither its `pn` nor the alias table
    /// ties to the event's.
    #[tokio::test]
    async fn an_own_leave_drops_the_accounts_row_by_either_id() {
        // No join: its members would teach the pair of the account's ids.
        let h = Harness::new().await.with_account().await;
        let (session, id) = (h.session(), chat_id(GROUP));
        h.store
            .write(move |conn| {
                let by_phone = stored::Participant {
                    id: ME.to_owned(),
                    pn: None,
                    role: Some("admin".to_owned()),
                };
                stored::replace_participants(conn, &session, &id, &[by_phone])
            })
            .await
            .expect("stores the account by its phone id");
        let by_lid = member(ME_LID, None, Role::Participant);
        h.live(members(
            ParticipantsChange::Leave,
            std::slice::from_ref(&by_lid),
            1_767_226_100,
        ))
        .await;
        h.settle().await;
        let cache = h.group_cache().await;
        assert!(cache.contains("1767226100"), "{cache}");
        assert!(!cache.contains(ME), "no row of the account: {cache}");
    }

    /// Fix round 3, M1: an own join that comes as `left`, with no leave
    /// stored before, records one at its time; a repeat, also a later one,
    /// keeps the first time, and the account has no row.
    #[tokio::test]
    async fn an_own_join_as_left_marks_the_account_out() {
        let h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        let own = member(ME_LID, Some(ME), Role::Left);
        for at in [1_767_226_400, 1_767_226_400, 1_767_226_500] {
            h.live(members(
                ParticipantsChange::Join,
                std::slice::from_ref(&own),
                at,
            ))
            .await;
        }
        h.settle().await;
        let (session, id) = (h.session(), chat_id(GROUP));
        let group = h
            .read(move |conn| stored::get(conn, &session, &id))
            .await
            .expect("stored");
        assert_eq!(group.left_at, Some(1_767_226_400));
        let cache = h.group_cache().await;
        assert!(!cache.contains(ME_LID), "no row of the account: {cache}");
    }

    /// Review of fix round 2, Low 2: a join without a subject isn't a
    /// whole group: it keeps what it doesn't carry.
    #[tokio::test]
    async fn a_join_without_a_subject_keeps_what_is_known() {
        let h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        let bare = json!({
            "timestamp": 1_767_225_700,
            "group": { "id": GROUP },
            "_data": {},
        });
        h.live(group_event(bare, |join: GroupJoin| {
            Event::GroupJoin(Box::new(join))
        }))
        .await;
        h.settle().await;
        let (session, id) = (h.session(), chat_id(GROUP));
        let group = h
            .read(move |conn| stored::get(conn, &session, &id))
            .await
            .expect("stored");
        assert_eq!(group.fields.subject.as_deref(), Some("Team"));
        assert_eq!(group.fields.description.as_deref(), Some("Plans"));
        assert_eq!(
            group.fields.invite.as_deref(),
            Some("https://chat.whatsapp.com/X")
        );
    }

    /// AC2, R8: `group.v2.leave` sets `left_at` to its time and tells the
    /// group's chat; a join clears it.
    #[tokio::test]
    async fn an_own_leave_is_stored_and_a_join_clears_it() {
        let mut h = Harness::new().await.with_account().await;
        h.live(join(1_767_225_650)).await;
        h.settle().await;
        h.events();
        h.live(leave(1_767_226_300)).await;
        h.settle().await;
        assert!(h.told_the_group());
        insta::assert_snapshot!("group_cache_after_group_v2_leave", h.group_cache().await);
        h.live(join(1_767_226_400)).await;
        h.settle().await;
        insta::assert_snapshot!("group_cache_after_joining_again", h.group_cache().await);
    }
}

// ---- AC4 (R7, R8): hooks and signals ---------------------------------------

/// One call of a hook: which hook, the message's bare id, `inserted` and the
/// origin.
type Call = (&'static str, String, bool, Origin);

/// Writes down what it is called with, and checks that the row is there in
/// the transaction it runs in.
struct Recorder {
    name: &'static str,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl TxHook for Recorder {
    fn after_upsert(
        &self,
        conn: &WriteConn<'_>,
        row: &StoredMessage,
        inserted: bool,
        origin: Origin,
    ) -> Result<bool, StoreError> {
        let stored = messages::get(conn, &row.message.session, &row.message.id)?;
        assert_eq!(stored.as_ref(), Some(row), "the hook sees the stored row");
        let chat = chats::get(conn, &row.message.session, &row.message.chat_id)?;
        assert!(chat.is_some(), "and its chat");
        let mut calls = self.calls.lock().unwrap_or_else(PoisonError::into_inner);
        calls.push((
            self.name,
            row.message.id.bare().to_owned(),
            inserted,
            origin,
        ));
        Ok(false)
    }
}

/// AC4: each hook, in order, sees `inserted = true` for a new row and `false`
/// for its duplicate. One signal is published per new row; a duplicate that
/// changes nothing has none.
#[tokio::test]
async fn hooks_see_inserted_once_and_one_signal_comes_per_new_row() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let first = Recorder {
        name: "first",
        calls: Arc::clone(&calls),
    };
    let second = Recorder {
        name: "second",
        calls: Arc::clone(&calls),
    };
    let mut h = Harness::with_hooks(vec![Arc::new(first), Arc::new(second)]).await;
    h.live(any(text("H1", 90, "hello"))).await;
    h.settle().await;
    h.live(any(text("H1", 90, "hello"))).await;
    h.settle().await;
    h.page(Origin::GapFill, vec![text("H2", 91, "again")]).await;

    let calls = calls.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(
        calls,
        [
            ("first", "H1".to_owned(), true, Origin::Live),
            ("second", "H1".to_owned(), true, Origin::Live),
            ("first", "H1".to_owned(), false, Origin::Live),
            ("second", "H1".to_owned(), false, Origin::Live),
            ("first", "H2".to_owned(), true, Origin::GapFill),
            ("second", "H2".to_owned(), true, Origin::GapFill),
        ]
    );
    let signals: Vec<(String, bool, Origin)> = h
        .signals()
        .into_iter()
        .map(|signal| {
            (
                signal.chat.chat_id.to_string(),
                signal.inserted,
                signal.origin,
            )
        })
        .collect();
    assert_eq!(
        signals,
        [
            (CONTACT.to_owned(), true, Origin::Live),
            (CONTACT.to_owned(), true, Origin::GapFill),
        ]
    );
}

/// R8: a copy that differs only in its payload, such as the REST copy of a
/// message that came over the socket (REST has no `source`), changes no row:
/// nothing is published, and the payload stored first stays.
#[tokio::test]
async fn a_copy_that_differs_only_in_its_payload_changes_nothing() {
    let mut h = Harness::new().await;
    let live = wa_message(json!({
        "id": format!("false_{CONTACT}_Q1"), "timestamp": 96, "source": "app",
        "_data": { "Info": { "ServerID": 105 } },
    }));
    h.live(any(live.clone())).await;
    h.settle().await;
    let _ = (h.signals(), h.events());
    let from_rest = WaMessage {
        source: None,
        data: json!({ "key": { "server_id": "101" } }),
        ..live.clone()
    };
    assert_eq!(h.page(Origin::GapFill, vec![from_rest]).await, []);
    assert_eq!(h.signals(), []);
    assert_eq!(upserts(h.events()), (Vec::new(), Vec::new()));
    let stored = h
        .message(&format!("false_{CONTACT}_Q1"))
        .await
        .expect("stored")
        .message;
    let raw: WaMessage =
        serde_json::from_str(stored.raw_json.as_deref().expect("kept")).expect("decodes");
    assert_eq!(raw, live, "the first payload stays");
    assert_eq!(stored.source.as_deref(), Some("app"));
}

/// R8: a stored message that changes, here by a higher ack, is published
/// with `inserted = false`, and the UI hears about it.
#[tokio::test]
async fn a_changed_row_is_published_as_not_inserted() {
    let mut h = Harness::new().await;
    h.page(Origin::Initial, vec![text("C1", 95, "hi")]).await;
    let _ = (h.signals(), h.events());
    let read = WaMessage {
        ack: Some(Ack::Read),
        ..text("C1", 95, "hi")
    };
    let changed = h.page(Origin::History, vec![read]).await;
    let pk = h
        .message(&format!("false_{CONTACT}_C1"))
        .await
        .expect("stored")
        .pk;
    let expected = Ingested {
        pk,
        chat: ChatRef {
            session: h.session(),
            chat_id: chat_id(CONTACT),
        },
        inserted: false,
        origin: Origin::History,
    };
    assert_eq!(changed, std::slice::from_ref(&expected));
    assert_eq!(h.signals(), [expected]);
    let upserted: Vec<_> = h
        .events()
        .into_iter()
        .filter_map(|event| match event {
            UiEvent::MessagesUpsert { messages } => Some(messages),
            _ => None,
        })
        .collect();
    assert_eq!(upserted.len(), 1);
    assert_eq!(
        upserted[0]
            .iter()
            .map(|row| (row.pk, row.message.ack))
            .collect::<Vec<_>>(),
        [(pk, Some(Ack::Read))]
    );
}

/// Refuses one message.
struct Refuses(&'static str);

impl TxHook for Refuses {
    fn after_upsert(
        &self,
        _conn: &WriteConn<'_>,
        row: &StoredMessage,
        _inserted: bool,
        _origin: Origin,
    ) -> Result<bool, StoreError> {
        if row.message.id.bare() == self.0 {
            return Err(StoreError::NotFound);
        }
        Ok(false)
    }
}

/// A row that fails rolls back only its own event or page: each has a
/// savepoint of its own in the batch's transaction, so the others still go
/// in. A page with such a row is stored not at all, and says why.
#[tokio::test]
async fn one_failing_event_does_not_take_its_batch_along() {
    let mut h = Harness::with_hooks(vec![Arc::new(Refuses("BAD"))]).await;
    for bare in ["GOOD1", "BAD", "GOOD2"] {
        h.live(any(text(bare, 100, "x"))).await;
    }
    h.settle().await;
    let ids: Vec<String> = h
        .messages()
        .await
        .into_iter()
        .map(|row| row.message.id.bare().to_owned())
        .collect();
    assert_eq!(ids, ["GOOD1", "GOOD2"]);
    assert_eq!(h.signals().len(), 2);
    let page = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![text("BAD", 101, "y")],
        )
        .await;
    assert!(
        matches!(&page, Err(IngestError::Store(error)) if matches!(**error, StoreError::NotFound)),
        "{page:?}"
    );
}

/// R7: what a hook writes commits with the batch.
#[tokio::test]
async fn what_a_hook_writes_is_in_the_batch() {
    struct Counts;
    impl TxHook for Counts {
        fn after_upsert(
            &self,
            conn: &WriteConn<'_>,
            _row: &StoredMessage,
            inserted: bool,
            _origin: Origin,
        ) -> Result<bool, StoreError> {
            let count = settings::get(conn, "test.count")?
                .and_then(|value| value.as_i64())
                .unwrap_or(0);
            settings::set(conn, "test.count", &json!(count + i64::from(inserted)))?;
            Ok(false)
        }
    }
    let h = Harness::with_hooks(vec![Arc::new(Counts)]).await;
    h.page(
        Origin::Initial,
        vec![text("K1", 1, "a"), text("K2", 2, "b"), text("K1", 1, "a")],
    )
    .await;
    let count = h.read(|conn| settings::get(conn, "test.count")).await;
    assert_eq!(count, Some(json!(2)));
}

/// Spec M3-07: a hook ends each batch once, in its transaction, after every
/// message of it, and what it tells comes after the batch's own events. A
/// batch whose only event failed ends too.
#[tokio::test]
async fn a_hook_ends_each_batch_once_after_its_rows() {
    struct Ends {
        upserts: Arc<Mutex<usize>>,
        ends: Arc<Mutex<Vec<usize>>>,
    }
    impl TxHook for Ends {
        fn after_upsert(
            &self,
            _conn: &WriteConn<'_>,
            row: &StoredMessage,
            _inserted: bool,
            _origin: Origin,
        ) -> Result<bool, StoreError> {
            if row.message.id.bare() == "BAD" {
                return Err(StoreError::NotFound);
            }
            *self.upserts.lock().unwrap_or_else(PoisonError::into_inner) += 1;
            Ok(false)
        }

        fn after_batch(&self, conn: &WriteConn<'_>) -> Result<Vec<UiEvent>, StoreError> {
            let seen = *self.upserts.lock().unwrap_or_else(PoisonError::into_inner);
            self.ends
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(seen);
            settings::set(conn, "test.ended", &json!(seen))?;
            let session = SessionKey {
                server: ServerId::new(),
                name: format!("after {seen}"),
            };
            Ok(vec![UiEvent::SessionRemoved { session }])
        }
    }
    let (upserts, ends) = (Arc::default(), Arc::default());
    let hook = Ends {
        upserts: Arc::clone(&upserts),
        ends: Arc::clone(&ends),
    };
    let mut h = Harness::with_hooks(vec![Arc::new(hook)]).await;
    h.page(
        Origin::GapFill,
        vec![text("E1", 1, "a"), text("E2", 2, "b"), text("E3", 3, "c")],
    )
    .await;
    let ended = ends.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(ended, [3], "once, after the batch's three rows");
    let committed = h.read(|conn| settings::get(conn, "test.ended")).await;
    assert_eq!(committed, Some(json!(3)), "in the batch's transaction");
    let events = h.events();
    let names: Vec<&str> = events
        .iter()
        .map(|event| match event {
            UiEvent::MessagesUpsert { .. } => "messages",
            UiEvent::ChatsUpsert { .. } => "chats",
            UiEvent::SessionRemoved { session } if session.name == "after 3" => "the hook's",
            _ => "something else",
        })
        .collect();
    assert_eq!(names, ["messages", "chats", "the hook's"]);

    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::GapFill,
            vec![text("BAD", 4, "d")],
        )
        .await;
    assert!(failed.is_err(), "{failed:?}");
    let ended = ends.lock().unwrap_or_else(PoisonError::into_inner).clone();
    assert_eq!(ended, [3, 3], "a batch that stored nothing ends too");
}

/// #229: a hook that changes a message's chat says so, and the batch's
/// `ChatsUpsert` has the chat as the batch leaves it, also when the message
/// itself changed nothing, as when a copy the same as the stored row counts
/// as unread. A duplicate whose hooks changed no chat tells nothing, and nor
/// does one whose event was rolled back after a hook changed its chat.
#[tokio::test]
async fn a_chat_a_hook_changes_is_told_when_its_message_changed_nothing() {
    /// Adds one unread message to the chat of each copy of a stored message,
    /// except `QUIET`'s, and fails after it for `UNDONE`.
    struct Bumps;
    impl TxHook for Bumps {
        fn after_upsert(
            &self,
            conn: &WriteConn<'_>,
            row: &StoredMessage,
            inserted: bool,
            _origin: Origin,
        ) -> Result<bool, StoreError> {
            let bare = row.message.id.bare();
            if inserted || bare == "QUIET" {
                return Ok(false);
            }
            chats::add_unread(conn, &row.message.session, &row.message.chat_id, false)?;
            if bare == "UNDONE" {
                return Err(StoreError::NotFound);
            }
            Ok(true)
        }
    }
    let mut h = Harness::with_hooks(vec![Arc::new(Bumps)]).await;
    let messages = [
        text("QUIET", 1, "a"),
        text("UNDONE", 2, "b"),
        text("TOLD", 3, "c"),
    ];
    h.page(Origin::Initial, messages.to_vec()).await;
    let _ = h.events();

    let [quiet, undone, told] = messages;
    h.live(any(quiet)).await;
    h.live(any(undone)).await;
    h.settle().await;
    assert_eq!(
        upserts(h.events()),
        (Vec::new(), Vec::new()),
        "nothing told"
    );
    let unread = h.chat(CONTACT).await.map(|row| row.chat.unread);
    assert_eq!(unread, Some(0), "the rolled-back count");

    h.live(any(told)).await;
    h.settle().await;
    let (chats, messages) = upserts(h.events());
    assert_eq!(
        messages,
        Vec::<Vec<StoredMessage>>::new(),
        "no message changed"
    );
    let chats: Vec<(ChatId, u32)> = chats
        .into_iter()
        .flatten()
        .map(|row| (row.chat.chat_id, row.chat.unread))
        .collect();
    assert_eq!(chats, [(chat_id(CONTACT), 1)], "the chat, with its count");
    assert_eq!(h.signals().len(), 3, "only the page's rows are published");
}

// ---- AC5 (R8): the batch window --------------------------------------------

/// AC5: 300 `message.any` for one chat within 16 ms are one `ChatsUpsert`
/// with the chat once, and one `MessagesUpsert` with each message once. What
/// comes after the window is the next batch.
#[tokio::test(start_paused = true)]
async fn a_burst_for_one_chat_within_the_window_is_one_chats_upsert() {
    let mut h = Harness::new().await;
    for n in 0..300 {
        h.live(any(text(&format!("BURST{n:03}"), 1_000 + n, "burst")))
            .await;
        // 300 events in 15 ms: the window is 16 ms from the first.
        tokio::time::advance(Duration::from_micros(50)).await;
    }
    h.settle_unguarded().await;
    let (chats, messages) = upserts(h.events());
    assert_eq!(chats.len(), 1, "one ChatsUpsert");
    let ids: Vec<ChatId> = chats[0]
        .iter()
        .map(|chat| chat.chat.chat_id.clone())
        .collect();
    assert_eq!(ids, [chat_id(CONTACT)]);
    assert_eq!(messages.len(), 1, "one MessagesUpsert");
    assert_eq!(messages[0].len(), 300);
    assert_eq!(h.signals().len(), 300);

    tokio::time::advance(WINDOW).await;
    h.live(any(text("LATER", 2_000, "after the window"))).await;
    h.settle_unguarded().await;
    let (chats, messages) = upserts(h.events());
    assert_eq!((chats.len(), messages.len()), (1, 1), "the next batch");
}

/// The rows of every `ChatsUpsert` and `MessagesUpsert`, in order.
fn upserts(events: Vec<UiEvent>) -> (Vec<Vec<StoredChat>>, Vec<Vec<StoredMessage>>) {
    let (mut chats, mut messages) = (Vec::new(), Vec::new());
    for event in events {
        match event {
            UiEvent::ChatsUpsert { chats: rows } => chats.push(rows),
            UiEvent::MessagesUpsert { messages: rows } => messages.push(rows),
            _ => {}
        }
    }
    (chats, messages)
}

// ---- R1: REST pages from the mock -------------------------------------------

fn client(mock: &MockHandle) -> WahaClient {
    let mut config = ClientConfig::new(Url::parse(mock.base_url()).expect("a URL"));
    config.api_key = Some(ApiKey::new(DEFAULT_API_KEY));
    config.retry = RetryPolicy {
        max_retries: 0,
        ..RetryPolicy::default()
    };
    WahaClient::new(config).expect("builds")
}

/// R1: pages from REST go in with the origin they are tagged with, and a
/// page that brings nothing new publishes nothing.
#[tokio::test]
async fn rest_pages_from_the_mock_are_stored_with_their_origin() {
    let mock = MockServer::start(MockConfig::default())
        .await
        .expect("the mock starts");
    let client = client(&mock);
    let mut h = Harness::new().await;
    assert_eq!(h.session().name, SESSION);
    let fetch = async |chat: &str, gte: Option<i64>| {
        let query = MessagesQuery {
            timestamp_gte: gte,
            ..MessagesQuery::new(100)
        };
        client
            .chat_messages(SESSION, &chat_id(chat), &query)
            .await
            .expect("a page")
    };
    let origins = |stored: &[Ingested]| {
        stored
            .iter()
            .map(|row| (row.inserted, row.origin))
            .collect::<Vec<_>>()
    };

    let first = fetch(ENGLISH_CHAT, None).await;
    assert!(!first.is_empty(), "the seed has messages");
    let initial = h.page(Origin::Initial, first.clone()).await;
    assert_eq!(
        origins(&initial),
        vec![(true, Origin::Initial); first.len()]
    );
    assert_eq!(h.page(Origin::GapFill, first).await, [], "nothing new");

    let sent_at = mock.now_ms() / 1000;
    let new_id = format!("false_{ENGLISH_CHAT}_3EB0MOCKGAP");
    mock.emit(
        SESSION,
        "message.any",
        json!({
            "id": new_id, "timestamp": sent_at, "from": ENGLISH_CHAT, "fromMe": false,
            "to": ME, "body": "while the socket was down", "hasMedia": false, "_data": {},
        }),
    )
    .expect("the mock stores it");
    let gap = h
        .page(Origin::GapFill, fetch(ENGLISH_CHAT, Some(sent_at)).await)
        .await;
    assert_eq!(origins(&gap), [(true, Origin::GapFill)]);
    assert_eq!(gap[0].pk, h.message(&new_id).await.expect("stored").pk);

    let older = fetch(GROUP_CHAT, None).await;
    let history = h.page(Origin::History, older.clone()).await;
    assert_eq!(
        origins(&history),
        vec![(true, Origin::History); older.len()]
    );

    let published: Vec<_> = h
        .signals()
        .into_iter()
        .map(|signal| signal.origin)
        .collect();
    let returned: Vec<_> = initial
        .iter()
        .chain(&gap)
        .chain(&history)
        .map(|row| row.origin)
        .collect();
    assert_eq!(published, returned);
}

// ---- M3-07c: a write in order with the queue ------------------------------

/// Spec M3-07c, R1: a write in order with the queue runs after the events
/// queued before it, and sees their rows.
#[tokio::test]
async fn a_write_in_order_runs_after_the_events_queued_before_it() {
    let h = Harness::new().await;
    h.live(any(text("BEFORE", 100, "before"))).await;
    let (session, id) = (h.session(), message_id(&format!("false_{CONTACT}_BEFORE")));
    let saw = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&saw);

    let write = h.ingest.write_in_order(h.session(), move |conn| {
        let stored = messages::get(conn, &session, &id)?.is_some();
        *seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(stored);
        Ok(())
    });
    let ran = within("the write", write).await.expect("runs");

    assert!(ran);
    let saw = *saw.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(saw, Some(true), "the event before it is stored");
}

/// Spec M3-07c, R1: a write in order with the queue runs before the events
/// queued after it: it doesn't see their rows. The write is queued first, as
/// `join!` polls it first and the queue has room; both usually share a
/// batch.
#[tokio::test]
async fn a_write_in_order_runs_before_the_events_queued_after_it() {
    let h = Harness::new().await;
    let (session, id) = (h.session(), message_id(&format!("false_{CONTACT}_AFTER")));
    let saw = Arc::new(Mutex::new(None));
    let seen = Arc::clone(&saw);

    let write = h.ingest.write_in_order(h.session(), move |conn| {
        let stored = messages::get(conn, &session, &id)?.is_some();
        *seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(stored);
        Ok(())
    });
    let (ran, ()) = within("the write and the event", async {
        tokio::join!(write, h.live(any(text("AFTER", 101, "after"))))
    })
    .await;
    h.settle().await;

    assert!(ran.expect("runs"));
    let saw = *saw.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(saw, Some(false), "the event after it isn't stored yet");
    let id = format!("false_{CONTACT}_AFTER");
    assert!(h.message(&id).await.is_some(), "then it is");
}

/// Spec M3-07c: a write in order that fails is rolled back alone, and its
/// caller hears of it. The events around it are stored.
#[tokio::test]
async fn a_write_in_order_that_fails_is_rolled_back_alone() {
    let h = Harness::new().await;
    h.live(any(text("BEFORE", 100, "before"))).await;

    let write = h.ingest.write_in_order(h.session(), |conn| {
        settings::set(conn, "m3-07c", &json!(true))?;
        Err(StoreError::NotFound)
    });
    let failed = within("the write", write).await;
    h.live(any(text("AFTER", 101, "after"))).await;
    h.settle().await;

    assert!(matches!(failed, Err(IngestError::Store(_))), "{failed:?}");
    let kept = h.read(|conn| settings::get(conn, "m3-07c")).await;
    assert_eq!(kept, None, "rolled back");
    for bare in ["BEFORE", "AFTER"] {
        let id = format!("false_{CONTACT}_{bare}");
        assert!(h.message(&id).await.is_some(), "{bare}");
    }
}

/// Spec M3-07c, with spec M2-03b: a write in order for a session that was
/// deleted doesn't run, and says so.
#[tokio::test]
async fn a_write_in_order_for_a_deleted_session_does_not_run() {
    let h = Harness::new().await;
    let key = h.session();
    h.store
        .write(move |conn| sessions_repo::mark_deleted(conn, &key, 1))
        .await
        .expect("marks it deleted");
    let called = Arc::new(Mutex::new(false));
    let call = Arc::clone(&called);

    let write = h.ingest.write_in_order(h.session(), move |_| {
        *call.lock().unwrap_or_else(PoisonError::into_inner) = true;
        Ok(())
    });
    let ran = within("the write", write).await.expect("answers");

    assert!(!ran);
    assert!(!*called.lock().unwrap_or_else(PoisonError::into_inner));
}

// ---- Late events after a Delete (spec M2-03b) ------------------------------

impl Harness {
    /// A second server in the same store.
    async fn add_server(&self) -> ServerId {
        let id = ServerId::new();
        let row = Server {
            id,
            name: "Other".to_owned(),
            base_url: "http://localhost:3001".to_owned(),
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
        };
        self.store
            .write(move |conn| servers::insert(conn, &row))
            .await
            .expect("stores the server");
        id
    }

    /// Stores what a list of the server's sessions says about these names.
    async fn list(&self, server: ServerId, names: &[&str]) {
        let listed: Vec<Value> = names
            .iter()
            .map(|name| json!({ "name": name, "status": "WORKING", "me": null }))
            .collect();
        let listed = serde_json::from_value(Value::Array(listed)).expect("a list");
        self.store
            .write(move |conn| crate::sessions::reconcile(conn, server, listed, false, 1))
            .await
            .expect("stores the list");
    }

    /// Stores the answer to a Delete of the session `name`, as the socket's
    /// task stores it.
    async fn delete(&self, name: &str) {
        let key = SessionKey {
            server: self.server,
            name: name.to_owned(),
        };
        self.store
            .write(move |conn| crate::sessions::forget_session(conn, key, 1))
            .await
            .expect("deletes the session");
    }

    /// Queues an event of the session `name` of `server`, as GOWS sends it.
    async fn live_in(&self, server: ServerId, name: &str, payload: Event) {
        let envelope = Envelope {
            session: name.to_owned(),
            ..envelope(Engine::Gows, None, payload)
        };
        self.ingest.event(server, envelope).await;
    }

    /// The bare ids of the messages stored for the session `name` of
    /// `server`.
    async fn ids_in(&self, server: ServerId, name: &str) -> Vec<String> {
        let session = SessionKey {
            server,
            name: name.to_owned(),
        };
        let filter = ChatFilter::Session(session.clone());
        self.read(move |conn| {
            let mut ids = Vec::new();
            for chat in chats::page(conn, &filter, None, 500)?.items {
                let page = messages::page(
                    conn,
                    &session,
                    &chat.chat.chat_id,
                    None,
                    Direction::Newer,
                    500,
                )?;
                let bare = page
                    .items
                    .iter()
                    .map(|row| row.message.id.bare().to_owned());
                ids.extend(bare);
            }
            Ok(ids)
        })
        .await
    }
}

/// AC1 (R1, R2): a `message.any` that waits in ingest's window while the
/// Delete's answer is stored, and one that comes after it, store nothing for
/// the name: no chat, no message, nothing the search finds and no pair of
/// ids. Neither do a group's event and a page from REST that come late.
/// Ingest checks in its own write, which runs after the Delete's. The clock
/// is paused, so the window stays open until the Delete's write is queued.
#[tokio::test(start_paused = true)]
async fn messages_queued_before_a_delete_and_sent_after_it_store_nothing() {
    let mut h = Harness::new().await;
    h.list(h.server, &["default"]).await;
    let lid = "100000000000022@lid";
    h.live(any(text("QUEUED", 60, "queued before the delete")))
        .await;
    h.live(any(wa_message(json!({
        "id": format!("false_{lid}_PAIR"), "timestamp": 61, "from": lid,
        "body": "a pair before the delete",
        "_data": { "Info": { "SenderAlt": "22222222222@s.whatsapp.net" } },
    }))))
    .await;
    h.delete("default").await;

    h.live(any(text("LATE", 62, "sent after the delete"))).await;
    h.live(group_event(
        json!({ "timestamp": 63, "group": { "id": GROUP, "subject": "Late" } }),
        |join: GroupJoin| Event::GroupJoin(Box::new(join)),
    ))
    .await;
    let page = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::GapFill,
            vec![text("PAGE", 64, "a page after the delete")],
        )
        .await
        .expect("ingest runs");
    h.settle_unguarded().await;

    assert_eq!(h.ids_in(h.server, "default").await, [""; 0]);
    assert_eq!(h.messages().await, []);
    assert_eq!(h.chats().await, []);
    assert_eq!(page, []);
    assert_eq!(h.found("delete").await, []);
    let session = h.session();
    let canonical = h
        .read(move |conn| aliases::canonical(conn, &session, &chat_id(lid)))
        .await;
    assert_eq!(canonical, chat_id(lid), "no pair");
    assert_eq!(upserts(h.events()), (Vec::new(), Vec::new()));
    assert_eq!(h.signals(), []);
}

/// AC3 (R1): a session that a list brings back under the name after a Delete
/// stores its events again.
#[tokio::test]
async fn a_session_that_comes_back_after_a_delete_stores_its_events_again() {
    let h = Harness::new().await;
    h.list(h.server, &["default"]).await;
    h.delete("default").await;
    h.list(h.server, &["default"]).await;
    h.live(any(text("BACK", 70, "back again"))).await;
    h.settle().await;
    assert_eq!(h.ids_in(h.server, "default").await, ["BACK"]);
    assert_eq!(h.found("back").await.len(), 1);
}

/// AC3 (R3): the events of a session that has no row yet, as before the
/// first list after a connect, are stored as they always were.
#[tokio::test]
async fn a_session_without_a_row_yet_still_stores_its_events() {
    let h = Harness::new().await;
    let session = h.session();
    let row = h.read(move |conn| sessions_repo::get(conn, &session)).await;
    assert_eq!(row, None, "no list has come");
    h.live(any(text("EARLY", 75, "before the first list")))
        .await;
    h.settle().await;
    assert_eq!(h.ids_in(h.server, "default").await, ["EARLY"]);
}

/// AC4 (R4): a Delete of one session leaves the server's other sessions, and
/// the session of the same name on another server, as they were.
#[tokio::test]
async fn a_delete_leaves_other_sessions_and_servers_alone() {
    let h = Harness::new().await;
    let elsewhere = h.add_server().await;
    h.list(h.server, &["default", "work"]).await;
    h.list(elsewhere, &["default"]).await;
    h.delete("default").await;

    h.live_in(h.server, "work", any(text("WORK", 80, "work")))
        .await;
    h.live_in(
        elsewhere,
        "default",
        any(text("ELSEWHERE", 81, "elsewhere")),
    )
    .await;
    h.live(any(text("GONE", 82, "gone"))).await;
    h.settle().await;
    assert_eq!(h.ids_in(h.server, "work").await, ["WORK"]);
    assert_eq!(h.ids_in(elsewhere, "default").await, ["ELSEWHERE"]);
    assert_eq!(h.ids_in(h.server, "default").await, [""; 0]);
}
