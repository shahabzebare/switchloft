//! The outbox on a real `store.db`, with ingest, and a fake transport that
//! stands in for WAHA (spec M4-01). Nothing here sleeps: each wait is
//! bounded, and the backoff is set where a test needs it.

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::time::{Duration, SystemTime};

use serde_json::json;
use switchloft_store::repo::Direction;
use switchloft_store::repo::messages::StoredMessage;
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self as sessions_repo, Session};
use switchloft_store::{ReadConn, Store};
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use waha_api::{ApiError, NetworkKind, SendTextRequest};
use waha_types::{Engine, SessionStatusBody, StatusData, Tier, WaMessage};
use waha_ws::Envelope;

use super::*;
use crate::caps::{Action, Capability, Learned, Reason, ServerFacts, SettingsLearnedStore};
use crate::normalize::Normalizer;
use crate::sync::RemoteError;
use crate::sync::ingest::{Ingest, Origin};
use crate::sync::remote::Call;

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

const CHAT: &str = "15550001111@c.us";
const OTHER_CHAT: &str = "15550002222@c.us";
const ME: &str = "15559990000@c.us";
/// The time of the fixed clock, in Unix seconds.
const NOW: i64 = 1_767_225_600;

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-outbox-{}-{}",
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

/// A clock that stays at [`NOW`].
struct Fixed;

impl Clock for Fixed {
    fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(NOW as u64)
    }

    fn sleep(&self, duration: Duration) -> Pin<Box<dyn Future<Output = ()> + Send + '_>> {
        Box::pin(tokio::time::sleep(duration))
    }
}

fn chat_id(id: &str) -> ChatId {
    ChatId::parse(id).expect("a chat id")
}

/// What the log keeps, in order: the events the UI heard, and the calls
/// the transport got.
type Log = Arc<Mutex<Vec<String>>>;

// ---- The fake WAHA -------------------------------------------------------------

/// How the fake answers one call.
enum Answer {
    /// The message, with the id the send named or one it makes.
    Ok,
    /// The message, with this bare id whatever the send named.
    Id(&'static str),
    /// This error.
    Err(Box<dyn FnOnce() -> RemoteError + Send>),
}

fn fails(make: impl FnOnce() -> ApiError + Send + 'static) -> Answer {
    Answer::Err(Box::new(move || RemoteError::Api(make())))
}

fn server_error(status: u16) -> Answer {
    fails(move || ApiError::Server {
        status,
        message: None,
        trace_id: None,
    })
}

fn network_error() -> Answer {
    fails(|| ApiError::Network {
        kind: NetworkKind::Connect,
        trace_id: None,
    })
}

fn timed_out() -> Answer {
    fails(|| ApiError::Network {
        kind: NetworkKind::Timeout,
        trace_id: None,
    })
}

fn not_found() -> Answer {
    fails(|| ApiError::NotFound {
        message: None,
        trace_id: None,
    })
}

fn unsupported() -> Answer {
    fails(|| ApiError::Unsupported {
        message: None,
        trace_id: None,
    })
}

fn rejected(status: u16) -> Answer {
    fails(move || ApiError::Rejected {
        status,
        message: None,
        trace_id: None,
    })
}

/// A 2xx whose body doesn't decode, as an empty one doesn't.
fn undecodable() -> Answer {
    fails(|| ApiError::Decode {
        status: 200,
        message: None,
        trace_id: None,
    })
}

/// A send that holds until the test lets it go.
struct Hold {
    reached: oneshot::Sender<()>,
    release: oneshot::Receiver<()>,
}

#[derive(Default)]
struct Fake {
    connected: AtomicBool,
    log: Log,
    /// Every send, in order.
    sent: Mutex<Vec<SendTextRequest>>,
    /// When each send and each lookup came, on Tokio's clock.
    sent_at: Mutex<Vec<tokio::time::Instant>>,
    looked_up_at: Mutex<Vec<tokio::time::Instant>>,
    /// How many ids were asked for.
    ids_asked: AtomicUsize,
    /// Every lookup: chat and bare id.
    /// Every lookup: the chat (`None` for every chat) and the bare id.
    looked_up: Mutex<Vec<(Option<ChatId>, String)>>,
    sends: Mutex<VecDeque<Answer>>,
    ids: Mutex<VecDeque<Answer>>,
    lookups: Mutex<VecDeque<Answer>>,
    hold: Mutex<Option<Hold>>,
    /// Bumped with each call, so a test can wait for one.
    calls: tokio::sync::watch::Sender<usize>,
}

impl Fake {
    fn new(log: Log) -> Arc<Self> {
        Arc::new(Self {
            connected: AtomicBool::new(true),
            log,
            ..Self::default()
        })
    }

    fn called(&self, what: String) {
        lock(&self.log).push(what);
        self.calls.send_modify(|calls| *calls += 1);
    }

    fn answer_sends(&self, answers: impl IntoIterator<Item = Answer>) {
        lock(&self.sends).extend(answers);
    }

    fn answer_ids(&self, answers: impl IntoIterator<Item = Answer>) {
        lock(&self.ids).extend(answers);
    }

    fn answer_lookups(&self, answers: impl IntoIterator<Item = Answer>) {
        lock(&self.lookups).extend(answers);
    }

    /// Holds the next send until the second value is sent or dropped. The
    /// first says that it is held.
    fn hold_next_send(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (reached, is_reached) = oneshot::channel();
        let (release, released) = oneshot::channel();
        *lock(&self.hold) = Some(Hold {
            reached,
            release: released,
        });
        (is_reached, release)
    }

    fn sent(&self) -> Vec<SendTextRequest> {
        lock(&self.sent).clone()
    }

    /// Waits until the fake has had `count` calls.
    async fn wait_calls(&self, count: usize) {
        let mut calls = self.calls.subscribe();
        within("the calls", calls.wait_for(|calls| *calls >= count))
            .await
            .expect("the fake is there");
    }
}

/// The message WAHA answers a send with.
fn answered(request: &SendTextRequest, bare: &str) -> WaMessage {
    serde_json::from_value(json!({
        "id": format!("true_{}_{bare}", request.chat),
        "timestamp": NOW + 1,
        "from": ME,
        "fromMe": true,
        "to": request.chat.to_string(),
        "body": request.text,
        "hasMedia": false,
        "ack": 1,
        "ackName": "SERVER",
    }))
    .expect("a message")
}

impl Transport for Fake {
    fn connected(&self, _server: ServerId) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    fn new_message_id(&self, _session: &SessionKey) -> Call<String> {
        let asked = self.ids_asked.fetch_add(1, Ordering::SeqCst) + 1;
        let answer = lock(&self.ids).pop_front().unwrap_or(Answer::Ok);
        self.called("new-message-id".to_owned());
        let result = match answer {
            Answer::Ok => Ok(format!("3EB0PRE{asked}")),
            Answer::Id(id) => Ok(id.to_owned()),
            Answer::Err(error) => Err(error()),
        };
        Box::pin(async move { result })
    }

    fn send_text(&self, _session: &SessionKey, request: SendTextRequest) -> Call<WaMessage> {
        lock(&self.sent_at).push(tokio::time::Instant::now());
        let count = {
            let mut sent = lock(&self.sent);
            sent.push(request.clone());
            sent.len()
        };
        let answer = lock(&self.sends).pop_front().unwrap_or(Answer::Ok);
        let hold = lock(&self.hold).take();
        self.called(format!("send:{}", request.text));
        let result = match answer {
            Answer::Ok => {
                let bare = request
                    .id
                    .clone()
                    .unwrap_or_else(|| format!("3EB0AUTO{count}"));
                Ok(answered(&request, &bare))
            }
            Answer::Id(bare) => Ok(answered(&request, bare)),
            Answer::Err(error) => Err(error()),
        };
        Box::pin(async move {
            if let Some(hold) = hold {
                let _ = hold.reached.send(());
                let _ = hold.release.await;
            }
            result
        })
    }

    fn message(&self, _session: &SessionKey, chat: &ChatId, bare: &str) -> Call<WaMessage> {
        lock(&self.looked_up).push((Some(chat.clone()), bare.to_owned()));
        lock(&self.looked_up_at).push(tokio::time::Instant::now());
        self.called(format!("lookup:{bare}"));
        self.found(chat, bare)
    }

    fn message_anywhere(&self, _session: &SessionKey, bare: &str) -> Call<WaMessage> {
        lock(&self.looked_up).push((None, bare.to_owned()));
        lock(&self.looked_up_at).push(tokio::time::Instant::now());
        self.called(format!("lookup-all:{bare}"));
        self.found(&chat_id(CHAT), bare)
    }
}

impl Fake {
    /// The next lookup's answer.
    fn found(&self, chat: &ChatId, bare: &str) -> Call<WaMessage> {
        let answer = lock(&self.lookups).pop_front().unwrap_or(Answer::Ok);
        let request = SendTextRequest::new(chat.clone(), "found");
        let result = match answer {
            Answer::Ok => Ok(answered(&request, bare)),
            Answer::Id(id) => Ok(answered(&request, id)),
            Answer::Err(error) => Err(error()),
        };
        Box::pin(async move { result })
    }
}

// ---- The harness -----------------------------------------------------------------

struct Harness {
    store: Store,
    caps: Arc<Caps>,
    outbox: Outbox,
    ingest: Ingest,
    fake: Arc<Fake>,
    events: mpsc::Receiver<UiEvent>,
    log: Log,
    session: SessionKey,
    _dir: TempDir,
}

fn server_row(id: ServerId) -> Server {
    Server {
        id,
        name: "Test".to_owned(),
        base_url: "http://localhost:3000".to_owned(),
        engine: Engine::Gows,
        version: Some("2026.10.1".parse().expect("a version")),
        tier: Tier::Plus,
        worker_id: None,
        key_ref: None,
        key_scope: None,
        tls_mode: None,
        insecure_http: false,
        ssh_profile_id: None,
        last_seen_at: None,
    }
}

fn session_row(key: SessionKey, status_data_json: Option<String>) -> Session {
    Session {
        key,
        status: SessionStatus::Working,
        status_data_json,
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
    }
}

impl Harness {
    async fn new() -> Self {
        Self::with_data(None).await
    }

    /// A harness whose session is `WORKING` with this `data`.
    async fn with_data(status_data_json: Option<String>) -> Self {
        Self::with(Engine::Gows, None, status_data_json).await
    }

    /// A harness whose server runs `engine` and whose session has this
    /// config and status data.
    async fn with(
        engine: Engine,
        config_json: Option<String>,
        status_data_json: Option<String>,
    ) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let server = ServerId::new();
        let session = SessionKey {
            server,
            name: "default".to_owned(),
        };
        let row = Session {
            config_json,
            ..session_row(session.clone(), status_data_json)
        };
        store
            .write(move |conn| {
                servers::insert(
                    conn,
                    &Server {
                        engine,
                        ..server_row(server)
                    },
                )?;
                sessions_repo::upsert(conn, &row)
            })
            .await
            .expect("stores the server and session");
        Self::on(dir, store, session)
    }

    /// A new run of the app over the same store, with a fresh fake: the last
    /// run's outbox is gone.
    fn restart(self) -> Self {
        let Self {
            store,
            session,
            _dir,
            ..
        } = self;
        Self::on(_dir, store, session)
    }

    fn on(dir: TempDir, store: Store, session: SessionKey) -> Self {
        let log: Log = Arc::default();
        let (sender, events) = mpsc::channel(4096);
        let heard = Arc::clone(&log);
        let changes = Changes::watched(
            store.clone(),
            sender,
            Arc::new(move |event: &UiEvent| {
                let name = match event {
                    UiEvent::MessagesUpsert { .. } => "upsert",
                    UiEvent::MessagePatch { .. } => "patch",
                    UiEvent::MessageRemoved { .. } => "removed",
                    UiEvent::SendRestricted { .. } => "restricted",
                    _ => "other",
                };
                lock(&heard).push(format!("event:{name}"));
            }),
        );
        let caps = Arc::new(Caps::new());
        let fake = Fake::new(Arc::clone(&log));
        let transport: Arc<dyn Transport> = fake.clone();
        let outbox = Outbox::new(
            changes.clone(),
            Arc::clone(&caps),
            transport,
            Arc::new(Fixed),
        );
        outbox.set_backoff(Duration::ZERO);
        outbox.set_grace(Duration::ZERO);
        let normalizer = Normalizer::with_changes(changes.clone());
        let ingest = Ingest::start(changes.clone(), normalizer, Vec::new());
        Self {
            store,
            caps,
            outbox,
            ingest,
            fake,
            events,
            log,
            session,
            _dir: dir,
        }
    }

    fn chat(&self, id: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: chat_id(id),
        }
    }

    fn text(body: &str) -> OutgoingDraft {
        OutgoingDraft::Text {
            body: body.to_owned(),
            reply_to: None,
            mentions: Vec::new(),
            link_preview: true,
        }
    }

    async fn send_to(&self, chat: &str, body: &str) -> TempId {
        let send = self.outbox.send(self.chat(chat), Self::text(body));
        within("the send", send).await.expect("queues")
    }

    async fn send(&self, body: &str) -> TempId {
        self.send_to(CHAT, body).await
    }

    async fn settled(&self) {
        within("the worker", self.outbox.settled(&self.session)).await;
    }

    async fn read<T: Send + 'static>(
        &self,
        op: impl FnOnce(&ReadConn<'_>) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        self.store.read(op).await.expect("reads")
    }

    async fn entry(&self, temp: TempId) -> OutboxEntry {
        self.read(move |conn| outbox::get(conn, &temp))
            .await
            .expect("the send is stored")
            .entry
    }

    async fn has_entry(&self, temp: TempId) -> bool {
        self.read(move |conn| outbox::get(conn, &temp))
            .await
            .is_some()
    }

    /// The send's message, by the row id its payload names.
    async fn message(&self, temp: TempId) -> StoredMessage {
        let entry = self.entry(temp).await;
        let payload = Payload::parse(&entry.payload_json).expect("a payload");
        self.read(move |conn| messages::get_by_pk(conn, payload.message_pk))
            .await
    }

    /// Every message of the chat, oldest first.
    async fn thread(&self, chat: &str) -> Vec<StoredMessage> {
        let (session, chat) = (self.session.clone(), chat_id(chat));
        let mut rows = self
            .read(move |conn| messages::page(conn, &session, &chat, None, Direction::Older, 100))
            .await
            .items;
        rows.reverse();
        rows
    }

    /// Every event so far.
    fn events(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }

    fn log(&self) -> Vec<String> {
        lock(&self.log).clone()
    }

    /// Stores an event of the session as GOWS sends it, and waits until it is
    /// committed.
    async fn live(&self, payload: Event) {
        let envelope = Envelope {
            id: format!("evt_{}", TempId::new()).to_ascii_lowercase(),
            timestamp: NOW * 1000,
            event: payload.name().to_owned(),
            session: self.session.name.clone(),
            metadata: None,
            me: None,
            engine: Some(Engine::Gows),
            environment: None,
            payload,
        };
        self.ingest.event(self.session.server, envelope).await;
        let settle = self.ingest.page(
            self.session.clone(),
            Engine::Gows,
            Origin::History,
            Vec::new(),
        );
        within("ingest", settle).await.expect("ingest runs");
    }

    /// The `message.any` of one of the account's own texts.
    async fn echo(&self, chat: &str, bare: &str, body: &str, source: &str, ack: i64) {
        let message: WaMessage = serde_json::from_value(json!({
            "id": format!("true_{chat}_{bare}"),
            "timestamp": NOW + 2,
            "from": ME,
            "fromMe": true,
            "source": source,
            "to": chat,
            "body": body,
            "hasMedia": false,
            "ack": ack,
        }))
        .expect("a message");
        self.live(Event::MessageAny(Box::new(message))).await;
    }

    /// Tells the outbox that the session has `status`, as the socket would,
    /// and stores nothing.
    fn set_status_event(&self, status: SessionStatus) {
        let body = SessionStatusBody {
            name: Some(self.session.name.clone()),
            status,
            statuses: Vec::new(),
            data: StatusData::None,
        };
        let envelope = Envelope {
            id: "evt_01kdvdpqwrhfh8nqntnn13rf98".to_owned(),
            timestamp: NOW * 1000,
            event: "session.status".to_owned(),
            session: self.session.name.clone(),
            metadata: None,
            me: None,
            engine: Some(Engine::Gows),
            environment: None,
            payload: Event::SessionStatus(Box::new(body)),
        };
        self.outbox
            .on_output(self.session.server, &WsOutput::Event(Box::new(envelope)));
    }

    /// Stores the session's status, and tells the outbox as the socket would.
    async fn set_status(&self, status: SessionStatus) {
        let (key, stored) = (self.session.clone(), status.clone());
        self.store
            .write(move |conn| {
                let mut row = sessions_repo::get(conn, &key)?.expect("the session");
                row.status = stored;
                sessions_repo::upsert(conn, &row)
            })
            .await
            .expect("stores");
        self.set_status_event(status);
    }

    async fn facts(&self) -> ServerFacts {
        let server = self.session.server;
        let row = self.read(move |conn| servers::get(conn, server)).await;
        ServerFacts::of(&row.expect("the server"))
    }

    async fn can_pregenerate(&self) -> Capability {
        let facts = self.facts().await;
        self.caps.can(&facts, None, Action::PregeneratedMessageId)
    }
}

fn restricted(events: &[UiEvent]) -> Vec<(Restriction, Option<i64>)> {
    events
        .iter()
        .filter_map(|event| match event {
            UiEvent::SendRestricted {
                restriction,
                resets_at,
                ..
            } => Some((*restriction, *resets_at)),
            _ => None,
        })
        .collect()
}

fn patched(events: &[UiEvent]) -> Vec<StoredMessage> {
    events
        .iter()
        .filter_map(|event| match event {
            UiEvent::MessagePatch { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

// ---- R1: at once -----------------------------------------------------------------

/// R1, AC1: the send and its message are stored in one write, and the UI
/// hears the message, PENDING, before any request goes to WAHA.
#[tokio::test]
async fn send_tells_the_pending_message_before_any_request() {
    let mut h = Harness::new().await;
    let temp = h.send("Hi there").await;
    h.fake.wait_calls(1).await;
    let log = h.log();
    assert_eq!(
        log.first().map(String::as_str),
        Some("event:upsert"),
        "{log:?}"
    );
    assert_eq!(
        log.get(1).map(String::as_str),
        Some("new-message-id"),
        "{log:?}"
    );

    let events = h.events();
    let Some(UiEvent::MessagesUpsert { messages }) = events.first() else {
        panic!("the first event is the upsert: {events:?}");
    };
    let [told] = messages.as_slice() else {
        panic!("one message: {messages:?}");
    };
    let message = &told.message;
    assert_eq!(message.temp_id, Some(temp.to_string()));
    assert!(message.id.from_me());
    assert_eq!(
        message.id.canonical_string(),
        format!("true_{CHAT}_sl-out-{temp}")
    );
    assert_eq!(message.ack, Some(Ack::Pending));
    assert_eq!(message.source.as_deref(), Some("api"));
    assert_eq!(message.kind, "text");
    assert_eq!(message.body.as_deref(), Some("Hi there"));
    assert_eq!(message.ts, NOW);
    assert_eq!(message.chat_id, chat_id(CHAT));
    let entry = h.entry(temp).await;
    assert_eq!(entry.session, h.session);
    assert_eq!(entry.chat_id, chat_id(CHAT));
    assert_eq!(entry.kind, "text");
    assert_eq!(entry.created_at, NOW);
    assert_eq!(h.message(temp).await.pk, told.pk, "the payload names it");
}

/// R1: a send of a session that isn't stored, or with a mention that isn't
/// one, stores nothing.
#[tokio::test]
async fn a_send_that_cannot_be_queued_stores_nothing() {
    let h = Harness::new().await;
    let elsewhere = ChatRef {
        session: SessionKey {
            server: h.session.server,
            name: "nobody".to_owned(),
        },
        chat_id: chat_id(CHAT),
    };
    let error = h
        .outbox
        .send(elsewhere, Harness::text("Hi"))
        .await
        .expect_err("no such session");
    assert!(matches!(error, OutboxError::UnknownSession), "{error:?}");
    let draft = OutgoingDraft::Text {
        body: "Hi @1".to_owned(),
        reply_to: None,
        mentions: vec!["1@g.us".to_owned()],
        link_preview: false,
    };
    let error = h
        .outbox
        .send(h.chat(CHAT), draft)
        .await
        .expect_err("a group isn't a user");
    assert!(matches!(error, OutboxError::InvalidMention), "{error:?}");
    assert!(h.thread(CHAT).await.is_empty());
    assert!(h.fake.sent().is_empty());
}

// ---- R2: the pre-generated id ----------------------------------------------------

/// R2: the id WAHA pre-generates is the message's bare id, goes in the
/// request, and the same one goes again on the next try; it is asked once.
/// Mentions, the quote and the link preview go as the draft has them.
#[tokio::test]
async fn a_pregenerated_id_is_kept_and_sent_again_on_each_try() {
    let h = Harness::new().await;
    h.fake.answer_sends([server_error(500)]);
    // Looked up before it goes again (review 2, H1): not there.
    h.fake.answer_lookups([not_found(), not_found()]);
    let quoted = format!("false_{CHAT}_3EB0QUOTED");
    let draft = OutgoingDraft::Text {
        body: "Hi @15550003333".to_owned(),
        reply_to: Some(MessageId::parse(&quoted).expect("an id")),
        mentions: vec!["15550003333@c.us".to_owned(), "all".to_owned()],
        link_preview: false,
    };
    let temp = within("the send", h.outbox.send(h.chat(CHAT), draft))
        .await
        .expect("queues");
    h.settled().await;

    assert_eq!(h.fake.ids_asked.load(Ordering::SeqCst), 1);
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2, "one failed try, one more");
    for request in &sent {
        assert_eq!(request.id.as_deref(), Some("3EB0PRE1"));
        assert_eq!(request.chat, chat_id(CHAT));
        assert_eq!(request.text, "Hi @15550003333");
        assert_eq!(
            request.reply_to.as_ref().map(MessageId::canonical_string),
            Some(quoted.clone())
        );
        assert_eq!(
            request.mentions,
            [Mention::User(chat_id("15550003333@c.us")), Mention::All]
        );
        assert!(!request.link_preview);
    }
    let message = h.message(temp).await;
    assert_eq!(message.message.id.bare(), "3EB0PRE1");
    assert_eq!(message.message.quoted_msg_id.as_deref(), Some("3EB0QUOTED"));
}

/// R2, design notes: a server that answers 404 or 501 for an id teaches the registry
/// that it has none, and the send goes without one. The next send doesn't
/// ask.
#[tokio::test]
async fn an_id_refused_with_404_or_501_is_learned_and_the_send_goes_without() {
    for refusal in [not_found as fn() -> Answer, unsupported] {
        let h = Harness::new().await;
        assert_eq!(h.can_pregenerate().await, Capability::Yes);
        h.fake.answer_ids([refusal()]);
        let first = h.send("one").await;
        h.settled().await;
        assert_eq!(
            h.can_pregenerate().await,
            Capability::No(Reason::LearnedUnsupported)
        );
        h.send("two").await;
        h.settled().await;
        assert_eq!(h.fake.ids_asked.load(Ordering::SeqCst), 1, "asked once");
        let sent = h.fake.sent();
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|request| request.id.is_none()), "{sent:?}");
        assert_eq!(h.entry(first).await.state, OutboxState::Sent);
    }
}

// ---- R3: the answer ----------------------------------------------------------------

/// R3: a 2xx with an id names the message, raises its ack to SERVER, marks
/// the send SENT, and the UI hears a patch of that row.
#[tokio::test]
async fn an_answer_names_the_message_raises_its_ack_and_marks_the_send_sent() {
    let mut h = Harness::new().await;
    let temp = h.send("Hi").await;
    h.settled().await;
    let events = h.events();
    let told = match events.first() {
        Some(UiEvent::MessagesUpsert { messages }) => messages[0].pk,
        other => panic!("the upsert first: {other:?}"),
    };

    let entry = h.entry(temp).await;
    let named = format!("true_{CHAT}_3EB0PRE1");
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.server_msg_id.as_deref(), Some(named.as_str()));
    assert_eq!(entry.attempts, 0);
    let message = h.message(temp).await;
    assert_eq!(message.pk, told, "the same row");
    assert_eq!(message.message.id.canonical_string(), named);
    assert_eq!(message.message.ack, Some(Ack::Server));
    let patches = patched(&events);
    let last = patches.last().expect("a patch");
    assert_eq!(last.pk, told);
    assert_eq!(last.message.ack, Some(Ack::Server));
    assert_eq!(h.thread(CHAT).await.len(), 1);
}

// ---- R4: reconciliation ----------------------------------------------------------

/// R4, AC3: the echo comes while the send waits for its answer. The send's
/// row takes its id in place: one row, the same row id, confirmed; the
/// answer that comes after changes nothing of that.
#[tokio::test]
async fn an_echo_before_the_answer_leaves_one_row() {
    let h = Harness::new().await;
    let (held, release) = h.fake.hold_next_send();
    let temp = h.send("Hi").await;
    within("the send", held).await.expect("held");
    let pk = h.message(temp).await.pk;

    h.echo(CHAT, "3EB0PRE1", "Hi", "api", 1).await;
    let thread = h.thread(CHAT).await;
    assert_eq!(thread.len(), 1, "{thread:?}");
    assert_eq!(thread[0].pk, pk);
    assert_eq!(
        thread[0].message.id.canonical_string(),
        format!("true_{CHAT}_3EB0PRE1")
    );
    assert_eq!(thread[0].message.temp_id, Some(temp.to_string()));
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent, "the echo confirms it");

    drop(release);
    h.settled().await;
    let thread = h.thread(CHAT).await;
    assert_eq!(thread.len(), 1, "{thread:?}");
    assert_eq!(thread[0].pk, pk);
    assert_eq!(thread[0].message.ack, Some(Ack::Server));
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
}

/// R4, AC3: the echo comes after the answer: it updates the same row.
#[tokio::test]
async fn an_echo_after_the_answer_leaves_one_row() {
    let h = Harness::new().await;
    let temp = h.send("Hi").await;
    h.settled().await;
    let pk = h.message(temp).await.pk;

    h.echo(CHAT, "3EB0PRE1", "Hi", "api", 2).await;
    let thread = h.thread(CHAT).await;
    assert_eq!(thread.len(), 1, "{thread:?}");
    assert_eq!(thread[0].pk, pk);
    assert_eq!(thread[0].message.ack, Some(Ack::Device));
    assert_eq!(thread[0].message.temp_id, Some(temp.to_string()));
}

/// R4: without a pre-generated id, the echo matches the oldest send of the
/// chat that went out and WAHA hasn't named, with the same kind and text.
/// A send that never went out is never taken for it.
#[tokio::test]
async fn an_echo_without_a_known_id_matches_the_oldest_unconfirmed_send_by_text() {
    let h = Harness::new().await;
    let facts = h.facts().await;
    h.caps
        .learn(
            &SettingsLearnedStore::new(h.store.clone()),
            &facts,
            Action::PregeneratedMessageId,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
    h.fake.answer_sends([Answer::Id("3EB0ECHO")]);
    let (held, release) = h.fake.hold_next_send();
    let first = h.send("same").await;
    within("the send", held).await.expect("held");
    let second = h.send("same").await;
    let (first_pk, second_pk) = (h.message(first).await.pk, h.message(second).await.pk);

    h.echo(CHAT, "3EB0ECHO", "same", "api", 1).await;
    let thread = h.thread(CHAT).await;
    assert_eq!(thread.len(), 2, "{thread:?}");
    let first_row = h.message(first).await;
    assert_eq!(first_row.pk, first_pk);
    assert_eq!(first_row.message.id.bare(), "3EB0ECHO");
    let second_row = h.message(second).await;
    assert_eq!(second_row.pk, second_pk);
    assert!(
        second_row.message.id.bare().starts_with("sl-out-"),
        "untouched"
    );

    drop(release);
    h.settled().await;
    assert_eq!(h.thread(CHAT).await.len(), 2, "no third row");
    assert_eq!(h.entry(first).await.state, OutboxState::Sent);
    assert_eq!(h.entry(second).await.state, OutboxState::Sent);
}

/// R4: the account's own message from the phone is never taken for a send,
/// nor is one with another text.
#[tokio::test]
async fn a_message_from_the_phone_or_with_other_text_is_not_adopted() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    let pk = h.message(temp).await.pk;
    h.echo(CHAT, "3EB0PHONE", "Hi", "app", 1).await;
    h.echo(CHAT, "3EB0OTHER", "Bye", "api", 1).await;
    let thread = h.thread(CHAT).await;
    assert_eq!(thread.len(), 3, "{thread:?}");
    let message = h.message(temp).await;
    assert_eq!(message.pk, pk);
    assert!(message.message.id.bare().starts_with("sl-out-"));
    assert_eq!(h.entry(temp).await.state, OutboxState::Queued);
}

// ---- R5, R6: retries ---------------------------------------------------------------

/// R5: a network error puts the send back in the queue without counting it,
/// and it goes again after the pause.
#[tokio::test]
async fn a_network_error_requeues_without_counting_and_the_send_goes_again() {
    let h = Harness::new().await;
    h.fake.answer_sends([network_error(), network_error()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 3);
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.attempts, 0, "network errors don't count");
}

/// R5, Plan §2 principle 7: while a send waits for its next try it stays QUEUED, nothing else
/// goes to WAHA, and the worker has nothing to do until then.
#[tokio::test]
async fn a_send_that_waits_for_its_next_try_stays_queued() {
    let h = Harness::new().await;
    h.outbox.set_backoff(Duration::from_secs(3600));
    h.fake.answer_sends([network_error()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 1);
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Queued);
    assert_eq!(entry.attempts, 0);
    assert_eq!(
        entry.last_error.as_deref(),
        Some("kind=network network=Connect")
    );
}

/// R6: a server error or 429 counts; three retries, then FAILED with ack
/// ERROR.
#[tokio::test]
async fn server_errors_are_retried_three_times_then_the_send_fails() {
    let mut h = Harness::new().await;
    h.fake.answer_sends([500, 502, 503, 500].map(server_error));
    // Each try is looked up before the next (review 2, H1): not there.
    h.fake
        .answer_lookups(std::iter::repeat_with(not_found).take(8));
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 4);
    assert_eq!(
        lock(&h.fake.looked_up).len(),
        8,
        "in the chat, then in every chat"
    );
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(entry.attempts, 4);
    assert_eq!(entry.last_error.as_deref(), Some("kind=server status=500"));
    let message = h.message(temp).await;
    assert_eq!(message.message.ack, Some(Ack::Error));
    let events = h.events();
    assert_eq!(
        patched(&events).last().map(|row| row.message.ack),
        Some(Some(Ack::Error))
    );

    let h = Harness::new().await;
    let rate_limited = fails(|| ApiError::RateLimited {
        message: None,
        trace_id: None,
    });
    h.fake
        .answer_sends([server_error(500), rate_limited, server_error(503)]);
    h.fake
        .answer_lookups(std::iter::repeat_with(not_found).take(4));
    let temp = h.send("Hi").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent, "the fourth try went");
    assert_eq!(entry.attempts, 3);
    assert_eq!(h.fake.sent().len(), 4);
}

// ---- R7, R8: refusals -----------------------------------------------------------

/// R7: a timelock or capping fails the send at once, with one restriction
/// event that has the reset time the session's data gives, and no retry. A
/// timelock that comes as a 500 is no server error (design notes).
#[tokio::test]
async fn a_restriction_fails_the_send_at_once_with_one_event() {
    let data = json!({
        "reachoutTimelock": {
            "enforcementType": "RESTRICT_ALL_COMPANIONS",
            "isActive": true,
            "timeEnforcementEnds": 1_784_477_333_i64,
        },
        "messageCapping": {
            "cappingStatus": "CAPPED",
            "totalQuota": 10,
            "usedQuota": 10,
            "cycleStart": 1_782_874_800_i64,
            "cycleEnd": 1_785_553_199_i64,
        },
    });
    let timelock = |status| {
        fails(move || ApiError::ReachoutTimelock {
            status,
            message: None,
            trace_id: None,
        })
    };
    let capped = || {
        fails(|| ApiError::MessageCapped {
            status: 475,
            message: None,
            trace_id: None,
        })
    };
    let cases = [
        (timelock(463), Restriction::ReachoutTimelock, 1_784_477_333),
        (timelock(500), Restriction::ReachoutTimelock, 1_784_477_333),
        (capped(), Restriction::MessageCapping, 1_785_553_199),
    ];
    for (answer, restriction, resets_at) in cases {
        let mut h = Harness::with_data(Some(data.to_string())).await;
        h.fake.answer_sends([answer]);
        let temp = h.send("Hi").await;
        h.settled().await;
        assert_eq!(h.fake.sent().len(), 1, "{restriction:?}: never again");
        let entry = h.entry(temp).await;
        assert_eq!(entry.state, OutboxState::Failed);
        assert_eq!(entry.attempts, 1);
        assert_eq!(h.message(temp).await.message.ack, Some(Ack::Error));
        let events = h.events();
        assert_eq!(restricted(&events), [(restriction, Some(resets_at))]);
    }

    // Without stored data, no reset time.
    let mut h = Harness::new().await;
    h.fake.answer_sends([timelock(463)]);
    h.send("Hi").await;
    h.settled().await;
    let events = h.events();
    assert_eq!(restricted(&events), [(Restriction::ReachoutTimelock, None)]);
}

/// R8: another 4xx fails the send at once. A 404 or 501 to a send with a
/// pre-generated id also downgrades that capability.
#[tokio::test]
async fn a_refusal_fails_at_once_and_404_or_501_downgrades_the_capability() {
    let h = Harness::new().await;
    h.fake.answer_sends([fails(|| ApiError::Rejected {
        status: 400,
        message: None,
        trace_id: None,
    })]);
    let temp = h.send("Hi").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(entry.attempts, 1);
    assert_eq!(
        entry.last_error.as_deref(),
        Some("kind=rejected status=400")
    );
    assert_eq!(h.can_pregenerate().await, Capability::Yes);

    // A 404 names no missing route here: every WAHA has `sendText`. It
    // fails the send, and the capability stays (review M3).
    for (refusal, learned) in [
        (not_found as fn() -> Answer, Capability::Yes),
        (unsupported, Capability::No(Reason::LearnedUnsupported)),
    ] {
        let h = Harness::new().await;
        h.fake.answer_sends([refusal()]);
        let temp = h.send("Hi").await;
        h.settled().await;
        assert_eq!(h.fake.sent().len(), 1);
        assert_eq!(h.entry(temp).await.state, OutboxState::Failed);
        assert_eq!(h.can_pregenerate().await, learned);
    }
}

/// Review M2: a send refused with 501 for its pre-generated id goes without
/// one when it is retried, and out.
#[tokio::test]
async fn a_retry_after_a_refused_id_goes_without_it() {
    let h = Harness::new().await;
    h.fake.answer_sends([unsupported()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Failed);
    within("the retry", h.outbox.retry(temp))
        .await
        .expect("retries");
    h.settled().await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].id.as_deref(), Some("3EB0PRE1"));
    assert_eq!(sent[1].id, None, "the refused id stays behind");
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
}

// ---- R9: waiting -------------------------------------------------------------------

/// R9, AC4: while the server's socket is down, sends stay QUEUED; once it is
/// back they go, in order per chat.
#[tokio::test]
async fn sends_wait_while_the_server_is_down_then_go_in_order() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temps = [
        h.send_to(CHAT, "a1").await,
        h.send_to(OTHER_CHAT, "b1").await,
        h.send_to(CHAT, "a2").await,
    ];
    h.settled().await;
    assert!(h.fake.sent().is_empty());
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Queued);
    }

    h.fake.connected.store(true, Ordering::SeqCst);
    h.set_status(SessionStatus::Working).await;
    h.settled().await;
    let texts: Vec<String> = h.fake.sent().into_iter().map(|r| r.text).collect();
    assert_eq!(texts, ["a1", "b1", "a2"]);
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    }
}

/// R9, AC4: the same while the session isn't WORKING.
#[tokio::test]
async fn sends_wait_while_the_session_is_not_working_then_go_in_order() {
    let h = Harness::new().await;
    h.set_status(SessionStatus::Stopped).await;
    let temps = [
        h.send_to(CHAT, "a1").await,
        h.send_to(CHAT, "a2").await,
        h.send_to(CHAT, "a3").await,
    ];
    h.settled().await;
    assert!(h.fake.sent().is_empty());
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Queued);
    }
    h.set_status(SessionStatus::Working).await;
    h.settled().await;
    let texts: Vec<String> = h.fake.sent().into_iter().map(|r| r.text).collect();
    assert_eq!(texts, ["a1", "a2", "a3"]);
}

/// R9: a chat's next send waits for the one before it, which waits for its
/// next try; another chat's goes meanwhile.
#[tokio::test]
async fn a_send_that_waits_holds_up_its_chat_only() {
    let h = Harness::new().await;
    h.outbox.set_backoff(Duration::from_secs(3600));
    h.fake.answer_sends([network_error()]);
    h.send_to(CHAT, "a1").await;
    h.send_to(CHAT, "a2").await;
    h.send_to(OTHER_CHAT, "b1").await;
    h.settled().await;
    let texts: Vec<String> = h.fake.sent().into_iter().map(|r| r.text).collect();
    assert_eq!(texts, ["a1", "b1"]);
}

// ---- R10: retry and cancel ---------------------------------------------------------

/// R10: a failed send goes back to QUEUED and PENDING, and then out.
#[tokio::test]
async fn retry_sends_a_failed_send_again() {
    let mut h = Harness::new().await;
    h.fake.answer_sends([fails(|| ApiError::Rejected {
        status: 400,
        message: None,
        trace_id: None,
    })]);
    let (held, release) = {
        let temp = h.send("Hi").await;
        h.settled().await;
        assert_eq!(h.entry(temp).await.state, OutboxState::Failed);
        h.events();
        let hold = h.fake.hold_next_send();
        within("the retry", h.outbox.retry(temp))
            .await
            .expect("retries");
        (temp, hold)
    };
    let temp = held;
    let (reached, release_send) = release;
    within("the send", reached).await.expect("held");
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sending);
    assert_eq!(entry.attempts, 0, "a retry starts again");
    let events = h.events();
    assert_eq!(
        patched(&events).first().map(|row| row.message.ack),
        Some(Some(Ack::Pending))
    );
    drop(release_send);
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(h.message(temp).await.message.ack, Some(Ack::Server));

    let error = h.outbox.retry(temp).await.expect_err("it went");
    assert!(
        matches!(error, OutboxError::WrongState(OutboxState::Sent)),
        "{error:?}"
    );
    let error = h
        .outbox
        .retry(TempId::new())
        .await
        .expect_err("no such send");
    assert!(matches!(error, OutboxError::UnknownSend), "{error:?}");
}

/// R10: a queued or failed send goes, with its message, and the UI hears
/// that the message is gone. One that went can't be cancelled.
#[tokio::test]
async fn cancel_drops_a_queued_or_failed_send_and_its_message() {
    let mut h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let queued = h.send("queued").await;
    h.settled().await;
    let pk = h.message(queued).await.pk;
    h.events();
    within("the cancel", h.outbox.cancel(queued))
        .await
        .expect("cancels");
    assert!(!h.has_entry(queued).await);
    assert!(h.thread(CHAT).await.is_empty());
    let events = h.events();
    assert!(
        events.contains(&UiEvent::MessageRemoved {
            chat: h.chat(CHAT),
            pk
        }),
        "{events:?}"
    );

    h.fake.connected.store(true, Ordering::SeqCst);
    h.fake.answer_sends([fails(|| ApiError::Rejected {
        status: 400,
        message: None,
        trace_id: None,
    })]);
    let failed = h.send("failed").await;
    h.settled().await;
    assert_eq!(h.entry(failed).await.state, OutboxState::Failed);
    h.outbox.cancel(failed).await.expect("cancels");
    assert!(h.thread(CHAT).await.is_empty());

    let sent = h.send("sent").await;
    h.settled().await;
    let error = h.outbox.cancel(sent).await.expect_err("it went");
    assert!(
        matches!(error, OutboxError::WrongState(OutboxState::Sent)),
        "{error:?}"
    );
    assert_eq!(h.thread(CHAT).await.len(), 1);
    let error = h.outbox.cancel(failed).await.expect_err("gone");
    assert!(matches!(error, OutboxError::UnknownSend), "{error:?}");
}

// ---- R11: a restart ----------------------------------------------------------------

/// Marks the send as the last run left it: on its way, with this
/// pre-generated id or none.
async fn interrupt(h: &Harness, temp: TempId, id: Option<&str>) {
    let id = id.map(str::to_owned);
    h.store
        .write(move |conn| {
            let mut entry = outbox::get(conn, &temp)?.expect("the send").entry;
            let mut payload = Payload::parse(&entry.payload_json).expect("a payload");
            if let Some(id) = &id {
                let message = messages::get_by_pk(conn, payload.message_pk)?;
                let named = MessageId::parse(&format!("true_{}_{id}", message.message.chat_id))
                    .expect("an id");
                messages::set_id(conn, payload.message_pk, &named)?;
            }
            payload.id = id;
            entry.payload_json = payload.to_json();
            entry.state = OutboxState::Sending;
            outbox::update(conn, &entry)
        })
        .await
        .expect("stores");
}

/// R11: after a restart, a send that was on its way with a pre-generated id
/// is looked up: found, it is SENT; not found, it goes back in the queue and
/// out again with the same id. One without such an id fails: it may have
/// gone out.
#[tokio::test]
async fn a_restart_checks_the_sends_that_were_on_their_way() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let found = h.send("found").await;
    let gone = h.send("gone").await;
    let unnamed = h.send("unnamed").await;
    h.settled().await;
    interrupt(&h, found, Some("3EB0FOUND")).await;
    interrupt(&h, gone, Some("3EB0GONE")).await;
    interrupt(&h, unnamed, None).await;

    let mut h = h.restart();
    h.fake
        .answer_lookups([Answer::Ok, not_found(), not_found()]);
    within("the recovery", h.outbox.recover())
        .await
        .expect("recovers");
    let unnamed_entry = h.entry(unnamed).await;
    assert_eq!(unnamed_entry.state, OutboxState::Failed);
    assert_eq!(
        unnamed_entry.last_error.as_deref(),
        Some(state::MAY_HAVE_BEEN_SENT)
    );
    assert_eq!(h.message(unnamed).await.message.ack, Some(Ack::Error));
    h.settled().await;

    let looked_up = lock(&h.fake.looked_up).clone();
    assert_eq!(
        looked_up,
        [
            (Some(chat_id(CHAT)), "3EB0FOUND".to_owned()),
            (Some(chat_id(CHAT)), "3EB0GONE".to_owned()),
            (None, "3EB0GONE".to_owned()),
        ]
    );
    let entry = h.entry(found).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.server_msg_id, Some(format!("true_{CHAT}_3EB0FOUND")));
    assert_eq!(h.message(found).await.message.ack, Some(Ack::Server));
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 1, "only the one that wasn't found");
    assert_eq!(sent[0].id.as_deref(), Some("3EB0GONE"));
    assert_eq!(h.entry(gone).await.state, OutboxState::Sent);
    assert_eq!(
        h.entry(unnamed).await.state,
        OutboxState::Failed,
        "not sent"
    );
    let events = h.events();
    assert!(!patched(&events).is_empty());
}

/// R11: the confirmed sends of the last run are forgotten at a start; their
/// messages stay.
#[tokio::test]
async fn a_restart_forgets_the_confirmed_sends() {
    let h = Harness::new().await;
    let temp = h.send("Hi").await;
    h.settled().await;
    let h = h.restart();
    h.outbox.recover().await.expect("recovers");
    assert!(!h.has_entry(temp).await);
    assert_eq!(h.thread(CHAT).await.len(), 1);
}

// ---- R12: no keys or bodies -----------------------------------------------------

/// R12, AC6: `last_error` has the kind, status and trace id; never the
/// server's message, a key or the text.
#[tokio::test]
async fn last_error_has_no_key_and_no_body() {
    let h = Harness::new().await;
    h.fake.answer_sends([fails(|| ApiError::Rejected {
        status: 422,
        message: Some("x-api-key=SECRET-KEY rejected: Hi there Sara".to_owned()),
        trace_id: Some("0af7651916cd43dd8448eb211c80319c".to_owned()),
    })]);
    let temp = h.send("Hi there Sara").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    let error = entry.last_error.expect("an error");
    assert_eq!(
        error,
        "kind=rejected status=422 traceparent=0af7651916cd43dd8448eb211c80319c"
    );
    for secret in ["SECRET-KEY", "x-api-key", "Sara", "rejected:"] {
        assert!(!error.contains(secret), "{error}");
    }
}

// ---- The review's findings ----------------------------------------------------

/// Review H1 (R11): where the server can't look a message up by its bare id
/// (WEBJS, WPP), or can't read messages at all (NOWEB without its store), a
/// send the last run left on its way fails as "may have been sent": it is
/// neither looked up nor sent again.
#[tokio::test]
async fn a_restart_fails_a_send_the_server_cannot_look_up() {
    let no_store = json!({ "noweb": { "store": { "enabled": false } } }).to_string();
    for (engine, config) in [
        (Engine::Webjs, None),
        (Engine::Wpp, None),
        (Engine::Noweb, Some(no_store)),
    ] {
        let h = Harness::with(engine, config, None).await;
        h.fake.connected.store(false, Ordering::SeqCst);
        let temp = h.send("Hi").await;
        h.settled().await;
        interrupt(&h, temp, Some("3EB0SENDING")).await;
        let h = h.restart();
        within("the recovery", h.outbox.recover())
            .await
            .expect("recovers");
        h.settled().await;
        let entry = h.entry(temp).await;
        assert_eq!(entry.state, OutboxState::Failed, "{engine:?}");
        assert_eq!(entry.last_error.as_deref(), Some(state::MAY_HAVE_BEEN_SENT));
        assert!(lock(&h.fake.looked_up).is_empty(), "{engine:?}: no lookup");
        assert!(h.fake.sent().is_empty(), "{engine:?}: not sent again");
    }
}

/// Review M1: a reply to a send that WAHA hasn't named yet goes with the id
/// WAHA gave that send; a reply to one that failed goes without a quote.
/// The app's own ids never reach WAHA.
#[tokio::test]
async fn a_reply_to_a_pending_send_quotes_it_by_the_id_waha_gave_it() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let first = h.send("first").await;
    let quoted = h.message(first).await.message.id;
    let reply = OutgoingDraft::Text {
        body: "reply".to_owned(),
        reply_to: Some(quoted),
        mentions: Vec::new(),
        link_preview: true,
    };
    let send = h.outbox.send(h.chat(CHAT), reply.clone());
    within("the reply", send).await.expect("queues");
    h.fake.connected.store(true, Ordering::SeqCst);
    h.set_status(SessionStatus::Working).await;
    h.settled().await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].reply_to.as_ref().map(MessageId::canonical_string),
        Some(format!("true_{CHAT}_3EB0PRE1"))
    );

    // A quoted send that failed has no id WAHA knows.
    let h = Harness::new().await;
    h.fake.answer_sends([fails(|| ApiError::Rejected {
        status: 400,
        message: None,
        trace_id: None,
    })]);
    h.outbox.set_backoff(Duration::ZERO);
    let failed = h.send("failed").await;
    h.settled().await;
    assert_eq!(h.entry(failed).await.state, OutboxState::Failed);
    let quoted = h.message(failed).await.message.id;
    let reply = OutgoingDraft::Text {
        body: "reply".to_owned(),
        reply_to: Some(quoted),
        mentions: Vec::new(),
        link_preview: true,
    };
    within("the reply", h.outbox.send(h.chat(CHAT), reply))
        .await
        .expect("queues");
    h.settled().await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[1].reply_to, None,
        "the failed send has an id, but WhatsApp has no such message"
    );
    for request in &sent {
        let quoted = request.reply_to.as_ref().map(MessageId::bare);
        assert!(
            !quoted.is_some_and(|bare| bare.starts_with("sl-out-")),
            "{quoted:?}"
        );
    }
}

/// Review M1: a quoted send that never got an id from WAHA is left out of
/// the request.
#[tokio::test]
async fn a_reply_to_a_send_without_a_waha_id_goes_without_a_quote() {
    let h = Harness::new().await;
    let facts = h.facts().await;
    h.caps
        .learn(
            &SettingsLearnedStore::new(h.store.clone()),
            &facts,
            Action::PregeneratedMessageId,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
    h.fake.answer_sends([fails(|| ApiError::Rejected {
        status: 400,
        message: None,
        trace_id: None,
    })]);
    let failed = h.send("failed").await;
    h.settled().await;
    let quoted = h.message(failed).await.message.id;
    assert!(quoted.bare().starts_with("sl-out-"));
    let reply = OutgoingDraft::Text {
        body: "reply".to_owned(),
        reply_to: Some(quoted),
        mentions: Vec::new(),
        link_preview: true,
    };
    within("the reply", h.outbox.send(h.chat(CHAT), reply))
        .await
        .expect("queues");
    h.settled().await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].reply_to, None);
}

/// Review M4: an echo of a send that failed, but went out after all, makes
/// it SENT and its message no longer ERROR, whether the echo comes under its
/// pre-generated id or is matched by its text, and whatever ack it has.
#[tokio::test]
async fn an_echo_of_a_failed_send_clears_its_error() {
    let refused = || {
        fails(|| ApiError::Server {
            status: 500,
            message: None,
            trace_id: None,
        })
    };
    // Under its pre-generated id.
    let mut h = Harness::new().await;
    h.fake
        .answer_sends([refused(), refused(), refused(), refused()]);
    h.fake
        .answer_lookups(std::iter::repeat_with(not_found).take(8));
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Failed);
    let pk = h.message(temp).await.pk;
    h.events();
    h.echo(CHAT, "3EB0PRE1", "Hi", "api", 0).await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    let message = h.message(temp).await;
    assert_eq!(message.pk, pk);
    assert_eq!(message.message.ack, Some(Ack::Server));
    let events = h.events();
    let told = events.iter().any(|event| match event {
        UiEvent::MessagesUpsert { messages } => messages
            .iter()
            .any(|row| row.pk == pk && row.message.ack == Some(Ack::Server)),
        _ => false,
    });
    assert!(told, "the UI hears it: {events:?}");

    // Matched by its text.
    let h = Harness::new().await;
    let facts = h.facts().await;
    h.caps
        .learn(
            &SettingsLearnedStore::new(h.store.clone()),
            &facts,
            Action::PregeneratedMessageId,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
    h.fake.answer_sends([refused()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    // Without an id it isn't sent again: it failed as "may have been sent".
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(h.entry(temp).await.state, OutboxState::Failed);
    let pk = h.message(temp).await.pk;
    h.echo(CHAT, "3EB0ECHO", "Hi", "api", 0).await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    let message = h.message(temp).await;
    assert_eq!(message.pk, pk);
    assert_eq!(message.message.ack, Some(Ack::Server));
    assert_eq!(h.thread(CHAT).await.len(), 1);
}

/// Review M6: the echo of a send on its way is taken for it, not for an
/// older send of the same text that WAHA refused for good.
#[tokio::test]
async fn an_echo_is_not_taken_for_a_send_waha_refused() {
    let h = Harness::new().await;
    let facts = h.facts().await;
    h.caps
        .learn(
            &SettingsLearnedStore::new(h.store.clone()),
            &facts,
            Action::PregeneratedMessageId,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
    h.fake.answer_sends([
        fails(|| ApiError::Rejected {
            status: 400,
            message: None,
            trace_id: None,
        }),
        Answer::Id("3EB0ECHO"),
    ]);
    let refused = h.send("ok").await;
    h.settled().await;
    assert_eq!(h.entry(refused).await.state, OutboxState::Failed);
    let (held, release) = h.fake.hold_next_send();
    let sending = h.send("ok").await;
    within("the send", held).await.expect("held");
    let (refused_pk, sending_pk) = (h.message(refused).await.pk, h.message(sending).await.pk);

    h.echo(CHAT, "3EB0ECHO", "ok", "api", 1).await;
    assert_eq!(h.message(sending).await.message.id.bare(), "3EB0ECHO");
    assert!(
        h.message(refused)
            .await
            .message
            .id
            .bare()
            .starts_with("sl-out-")
    );
    drop(release);
    h.settled().await;
    assert_eq!(h.message(sending).await.pk, sending_pk, "the same row");
    assert_eq!(h.message(refused).await.pk, refused_pk);
    assert_eq!(h.entry(sending).await.state, OutboxState::Sent);
    assert_eq!(h.entry(refused).await.state, OutboxState::Failed);
    assert_eq!(h.thread(CHAT).await.len(), 2);
}

// ---- Review 2 -----------------------------------------------------------------

/// Learns that the harness's server has no pre-generated ids.
async fn without_ids(h: &Harness) {
    let facts = h.facts().await;
    h.caps
        .learn(
            &SettingsLearnedStore::new(h.store.clone()),
            &facts,
            Action::PregeneratedMessageId,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
}

/// H1: a send without an id that timed out may have reached WhatsApp. It
/// isn't sent again: after the grace for its echo it fails as "may have
/// been sent", and the user decides.
#[tokio::test]
async fn a_timeout_without_an_id_is_not_sent_again() {
    let h = Harness::new().await;
    without_ids(&h).await;
    h.fake.answer_sends([timed_out()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 1, "one POST");
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(entry.last_error.as_deref(), Some(state::MAY_HAVE_BEEN_SENT));
    assert_eq!(h.message(temp).await.message.ack, Some(Ack::Error));
    assert!(lock(&h.fake.looked_up).is_empty());
}

/// H1: within the grace, the send stays on its way, and its echo makes it
/// SENT.
#[tokio::test]
async fn a_send_in_doubt_waits_for_its_echo() {
    let h = Harness::new().await;
    without_ids(&h).await;
    h.outbox.set_grace(Duration::from_secs(3600));
    h.fake.answer_sends([server_error(502)]);
    let temp = h.send("Hi").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sending, "in doubt");
    assert_eq!(entry.attempts, 1);
    h.echo(CHAT, "3EB0ECHO", "Hi", "api", 1).await;
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(h.fake.sent().len(), 1);
    assert_eq!(h.thread(CHAT).await.len(), 1);
}

/// H1: a send with a pre-generated id that got a 502 is looked up before it
/// goes again: found, it is SENT; not there (in its chat or any), it goes
/// again with the same id.
#[tokio::test]
async fn a_502_with_an_id_is_looked_up_before_it_goes_again() {
    let h = Harness::new().await;
    h.fake.answer_sends([server_error(502)]);
    h.fake.answer_lookups([not_found(), not_found()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    let calls: Vec<String> = h
        .log()
        .into_iter()
        .filter(|call| !call.starts_with("event:"))
        .collect();
    assert_eq!(
        calls,
        [
            "new-message-id",
            "send:Hi",
            "lookup:3EB0PRE1",
            "lookup-all:3EB0PRE1",
            "send:Hi"
        ]
    );
    let sent = h.fake.sent();
    assert!(
        sent.iter()
            .all(|request| request.id.as_deref() == Some("3EB0PRE1"))
    );
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.attempts, 1);

    let h = Harness::new().await;
    h.fake.answer_sends([server_error(502)]);
    h.fake.answer_lookups([Answer::Ok]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 1, "it went the first time");
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(h.message(temp).await.message.ack, Some(Ack::Server));
}

/// H1, review 2 L6: a lookup that misses the send's chat asks every chat
/// (WAHA can file it under the person's other id) before it says "not
/// there".
#[tokio::test]
async fn a_lookup_that_misses_the_chat_asks_every_chat() {
    let h = Harness::new().await;
    h.fake.answer_sends([timed_out()]);
    h.fake.answer_lookups([not_found(), Answer::Ok]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 1, "never sent twice");
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(
        lock(&h.fake.looked_up).clone(),
        [
            (Some(chat_id(CHAT)), "3EB0PRE1".to_owned()),
            (None, "3EB0PRE1".to_owned())
        ]
    );
}

/// H1: where a send can't be looked up (WEBJS), one that may have gone out
/// isn't sent again, id or not.
#[tokio::test]
async fn a_timeout_where_no_lookup_is_possible_is_not_sent_again() {
    let h = Harness::with(Engine::Webjs, None, None).await;
    h.fake.answer_sends([timed_out()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 1);
    assert!(lock(&h.fake.looked_up).is_empty());
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(entry.last_error.as_deref(), Some(state::MAY_HAVE_BEEN_SENT));
}

/// H1, R5: a connection that failed before the request went is sent again,
/// and doesn't count.
#[tokio::test]
async fn a_connect_error_is_sent_again() {
    let h = Harness::new().await;
    without_ids(&h).await;
    h.fake.answer_sends([network_error()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.sent().len(), 2);
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.attempts, 0);
}

/// M1: a send SENT under one id (its echo, matched by text) keeps that row
/// when WAHA's answer names another: the row is neither renamed nor
/// deleted, whether the other id is stored already or not.
#[tokio::test]
async fn a_second_delivery_never_removes_the_first_row() {
    for second_echo_first in [false, true] {
        let h = Harness::new().await;
        without_ids(&h).await;
        h.fake.answer_sends([Answer::Id("3EB0TWO")]);
        let (held, release) = h.fake.hold_next_send();
        let temp = h.send("Hi").await;
        within("the send", held).await.expect("held");
        let pk = h.message(temp).await.pk;
        h.echo(CHAT, "3EB0ONE", "Hi", "api", 1).await;
        assert_eq!(h.message(temp).await.message.id.bare(), "3EB0ONE");
        if second_echo_first {
            h.echo(CHAT, "3EB0TWO", "Hi", "api", 1).await;
        }
        drop(release);
        h.settled().await;
        let thread = h.thread(CHAT).await;
        let one = thread
            .iter()
            .find(|row| row.message.id.bare() == "3EB0ONE")
            .expect("the first delivery's row stays");
        assert_eq!(one.pk, pk, "{second_echo_first}");
        let entry = h.entry(temp).await;
        assert_eq!(entry.state, OutboxState::Sent);
        assert_eq!(
            entry.server_msg_id,
            Some(format!("true_{CHAT}_3EB0ONE")),
            "{second_echo_first}"
        );
        assert_eq!(
            thread.len(),
            if second_echo_first { 2 } else { 1 },
            "{second_echo_first}: {thread:?}"
        );
    }
}

/// M2: a send whose `new-message-id` failed on the network never went: an
/// echo of the same text (another client of the session) isn't taken for
/// it.
#[tokio::test]
async fn an_echo_is_not_taken_for_a_send_whose_id_request_failed() {
    let h = Harness::new().await;
    h.outbox.set_backoff(Duration::from_secs(3600));
    h.fake.answer_ids([timed_out()]);
    let temp = h.send("ok").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Queued);
    assert!(entry.last_error.is_some());
    assert!(h.fake.sent().is_empty());
    h.echo(CHAT, "3EB0OTHER", "ok", "api", 1).await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Queued);
    assert!(
        h.message(temp)
            .await
            .message
            .id
            .bare()
            .starts_with("sl-out-")
    );
    assert_eq!(h.thread(CHAT).await.len(), 2);
}

/// L1: a worker that stopped (a panic, an abort) starts again on the next
/// wake-up.
#[tokio::test]
async fn a_worker_that_stopped_starts_again() {
    let h = Harness::new().await;
    h.send("one").await;
    h.settled().await;
    h.outbox.abort_worker(&h.session);
    let temp = h.send("two").await;
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(h.fake.sent().len(), 2);
}

/// L1: the worker of a session that is gone, with no sends left, ends, and
/// is forgotten.
#[tokio::test]
async fn the_worker_of_a_session_that_is_gone_ends() {
    // Its sends went: nothing holds it (review 4, M-B).
    let h = Harness::new().await;
    h.send("Hi").await;
    h.settled().await;
    assert!(h.outbox.has_worker(&h.session));
    let path = h._dir.0.join(switchloft_store::STORE_FILE_NAME);
    let conn = rusqlite::Connection::open(path).expect("opens");
    conn.execute("DELETE FROM sessions", [])
        .expect("the session is gone");
    h.set_status_event(SessionStatus::Working);
    h.settled().await;
    assert!(!h.outbox.has_worker(&h.session));
}

/// L2: a queued send this build can't read (here its chat id) holds up
/// nothing: the other sends go, and it stays as it is.
#[tokio::test]
async fn a_send_that_does_not_decode_holds_up_nothing() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let stuck = h.send("stuck").await;
    h.settled().await;
    let path = h._dir.0.join(switchloft_store::STORE_FILE_NAME);
    let conn = rusqlite::Connection::open(path).expect("opens");
    conn.execute(
        "UPDATE outbox SET chat_id = 'broken' WHERE temp_id = ?1",
        [stuck.to_string()],
    )
    .expect("plants a chat id that doesn't decode");
    h.fake.connected.store(true, Ordering::SeqCst);
    let temp = h.send_to(OTHER_CHAT, "next").await;
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    let state: String = conn
        .query_row(
            "SELECT state FROM outbox WHERE temp_id = ?1",
            [stuck.to_string()],
            |row| row.get(0),
        )
        .expect("reads");
    assert_eq!(state, "QUEUED", "untouched");
}

/// L4: every SENT send of the last run is forgotten at a start, also one
/// whose answer didn't name its message.
#[tokio::test]
async fn a_restart_forgets_a_sent_send_without_a_name() {
    let h = Harness::new().await;
    h.fake.answer_sends([fails(|| ApiError::Decode {
        status: 201,
        message: None,
        trace_id: None,
    })]);
    let temp = h.send("Hi").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.server_msg_id, None);
    let h = h.restart();
    h.outbox.recover().await.expect("recovers");
    assert!(!h.has_entry(temp).await);
}

/// L9: no text, or a status or channel chat, is refused before anything is
/// stored.
#[tokio::test]
async fn a_send_without_text_or_to_a_status_or_channel_is_refused() {
    let h = Harness::new().await;
    for body in ["", "  \n\t "] {
        let error = h
            .outbox
            .send(h.chat(CHAT), Harness::text(body))
            .await
            .expect_err("no text");
        assert!(
            matches!(error, OutboxError::EmptyText),
            "{body:?}: {error:?}"
        );
    }
    for chat in ["status@broadcast", "120363000000000003@newsletter"] {
        let error = h
            .outbox
            .send(h.chat(chat), Harness::text("Hi"))
            .await
            .expect_err("not a chat to send to");
        assert!(
            matches!(error, OutboxError::UnusableChat),
            "{chat}: {error:?}"
        );
    }
    assert!(h.fake.sent().is_empty());
    assert!(h.thread(CHAT).await.is_empty());
}

// ---- Review 3 ----------------------------------------------------------------
//
// The paused-clock tests never wrap a wait in `within`: while the runtime
// waits for the store's writer thread, the clock jumps to the next timer,
// which could be a guard's. Time passes only at the worker's own timers.

/// Moves the paused clock a second at a time until `done` holds, at most
/// `limit` long, and says how long that took. Before each look, the worker
/// has dealt with every wake-up, its timers' too.
async fn until_paused(
    h: &Harness,
    limit: Duration,
    mut done: impl AsyncFnMut() -> bool,
) -> Option<Duration> {
    let start = tokio::time::Instant::now();
    while start.elapsed() <= limit {
        h.outbox.settled(&h.session).await;
        if done().await {
            return Some(start.elapsed());
        }
        tokio::time::advance(Duration::from_secs(1)).await;
    }
    None
}

/// M-2: after a try that may have gone out (a timeout), the first lookup
/// waits the grace: WAHA stores the message once it went, which can be
/// after the client gave up.
#[tokio::test(start_paused = true)]
async fn the_first_lookup_after_a_timeout_waits_for_the_grace() {
    let h = Harness::new().await;
    h.outbox.set_grace(state::GRACE);
    h.fake.answer_sends([timed_out()]);
    h.fake.answer_lookups([Answer::Ok]);
    let temp = h
        .outbox
        .send(h.chat(CHAT), Harness::text("Hi"))
        .await
        .expect("queues");
    let sent = until_paused(&h, Duration::from_secs(600), async || {
        h.entry(temp).await.state == OutboxState::Sent
    })
    .await;
    assert!(sent.is_some(), "the lookup found it");
    let sent_at = lock(&h.fake.sent_at)[0];
    let looked_up_at = lock(&h.fake.looked_up_at)[0];
    assert!(
        looked_up_at.duration_since(sent_at) >= state::GRACE,
        "{:?}",
        looked_up_at.duration_since(sent_at)
    );
    assert_eq!(h.fake.sent().len(), 1);
}

/// M-1: a lookup that keeps failing doesn't keep the send on its way for
/// ever: at its deadline it fails as "may have been sent".
#[tokio::test(start_paused = true)]
async fn a_lookup_that_keeps_failing_ends_the_doubt() {
    let h = Harness::new().await;
    h.outbox.set_grace(state::GRACE);
    h.outbox.set_backoff(Duration::from_secs(5));
    h.fake.answer_sends([server_error(500)]);
    h.fake
        .answer_lookups(std::iter::repeat_with(|| server_error(500)).take(1000));
    let temp = h
        .outbox
        .send(h.chat(CHAT), Harness::text("Hi"))
        .await
        .expect("queues");
    let limit = state::GRACE + state::LOOKUPS + Duration::from_secs(5);
    let failed = until_paused(&h, Duration::from_secs(900), async || {
        h.entry(temp).await.state == OutboxState::Failed
    })
    .await
    .expect("the doubt ends");
    assert!(failed <= limit, "{failed:?}");
    let entry = h.entry(temp).await;
    assert_eq!(entry.last_error.as_deref(), Some(state::MAY_HAVE_BEEN_SENT));
    assert_eq!(h.fake.sent().len(), 1, "never sent again");
    assert!(lock(&h.fake.looked_up).len() > 1, "it kept asking");
}

/// M-1: a send in doubt fails at its deadline also while the socket is
/// down: that takes only a write to the store.
#[tokio::test(start_paused = true)]
async fn a_doubt_ends_at_its_deadline_while_the_socket_is_down() {
    let h = Harness::new().await;
    without_ids(&h).await;
    h.outbox.set_grace(state::GRACE);
    h.fake.answer_sends([server_error(502)]);
    let temp = h
        .outbox
        .send(h.chat(CHAT), Harness::text("Hi"))
        .await
        .expect("queues");
    h.outbox.settled(&h.session).await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sending);
    h.fake.connected.store(false, Ordering::SeqCst);
    h.set_status_event(SessionStatus::Working);
    let failed = until_paused(&h, Duration::from_secs(300), async || {
        h.entry(temp).await.state == OutboxState::Failed
    })
    .await
    .expect("the doubt ends without the socket");
    assert!(
        failed <= state::GRACE + Duration::from_secs(2),
        "{failed:?}"
    );
    assert_eq!(
        h.entry(temp).await.last_error.as_deref(),
        Some(state::MAY_HAVE_BEEN_SENT)
    );
}

/// L-1: a worker that found its session gone, but was woken meanwhile,
/// stays: the wake-up may be a send of the session, which came back.
#[tokio::test]
async fn a_worker_woken_as_it_ends_stays() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    h.send("Hi").await;
    h.settled().await;
    let (task, seen) = {
        let workers = lock(&h.outbox.shared.workers);
        let handle = workers.get(&h.session).expect("a worker");
        (handle.task.id(), handle.wanted.load(Ordering::Acquire))
    };
    Shared::wake_running(&h.outbox.shared, &h.session);
    assert!(
        !h.outbox.shared.forget_worker(&h.session, task, seen),
        "woken since"
    );
    assert!(h.outbox.has_worker(&h.session));
    let seen = seen + 1;
    assert!(h.outbox.shared.forget_worker(&h.session, task, seen));
    assert!(!h.outbox.has_worker(&h.session));
}

/// L-2: a session that becomes WORKING starts its worker again when the
/// worker ended.
#[tokio::test]
async fn a_working_status_starts_a_worker_that_ended() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    h.outbox.abort_worker(&h.session);
    within("the abort", async {
        while h.outbox.worker_runs(&h.session) {
            tokio::task::yield_now().await;
        }
    })
    .await;
    h.fake.connected.store(true, Ordering::SeqCst);
    h.set_status_event(SessionStatus::Working);
    assert!(h.outbox.worker_runs(&h.session));
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
}

/// L-7: a 5xx or 429 from `new-message-id` doesn't make the send go
/// without an id, which could never be sent again safely: it waits, and
/// asks again. None counts in the send's attempts: it was never POSTed
/// (review 4, L-B; review 5, L-1).
#[tokio::test]
async fn a_transient_error_of_the_id_request_asks_again() {
    let h = Harness::new().await;
    h.fake.answer_ids([
        server_error(503),
        fails(|| ApiError::RateLimited {
            message: None,
            trace_id: None,
        }),
    ]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.fake.ids_asked.load(Ordering::SeqCst), 3);
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].id.as_deref(), Some("3EB0PRE3"));
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.attempts, 0);
}

// ---- Review 4 ----------------------------------------------------------------

/// The last run left this send on its way with the id `id`, and this is a
/// new run over the same store, with the outbox's sends recovered.
async fn restarted_with(h: Harness, temp: TempId, id: &str) -> Harness {
    interrupt(&h, temp, Some(id)).await;
    let h = h.restart();
    h.outbox.set_grace(state::GRACE);
    h.outbox.recover().await.expect("recovers");
    h
}

/// M-A: a send the last run left on its way isn't looked up at once: WAHA
/// may not have it yet. It waits the grace first, like any doubt.
#[tokio::test(start_paused = true)]
async fn a_restarted_doubt_is_not_looked_up_before_the_grace() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h
        .outbox
        .send(h.chat(CHAT), Harness::text("Hi"))
        .await
        .expect("queues");
    h.outbox.settled(&h.session).await;
    let h = restarted_with(h, temp, "3EB0SENDING").await;
    let started = tokio::time::Instant::now();
    h.fake.answer_lookups([Answer::Ok]);
    let sent = until_paused(&h, Duration::from_secs(600), async || {
        h.entry(temp).await.state == OutboxState::Sent
    })
    .await;
    assert!(sent.is_some(), "found at last");
    let looked_up_at = lock(&h.fake.looked_up_at)[0];
    assert!(
        looked_up_at.duration_since(started) >= state::GRACE,
        "{:?}",
        looked_up_at.duration_since(started)
    );
    assert!(h.fake.sent().is_empty(), "never sent again");
}

/// L-G: a restarted doubt whose lookups keep failing ends at its deadline:
/// the grace, then the lookups' time.
#[tokio::test(start_paused = true)]
async fn a_restarted_doubt_whose_lookups_fail_ends_at_its_deadline() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h
        .outbox
        .send(h.chat(CHAT), Harness::text("Hi"))
        .await
        .expect("queues");
    h.outbox.settled(&h.session).await;
    let h = restarted_with(h, temp, "3EB0SENDING").await;
    h.outbox.set_backoff(Duration::from_secs(5));
    h.fake
        .answer_lookups(std::iter::repeat_with(|| server_error(500)).take(1000));
    let failed = until_paused(&h, Duration::from_secs(900), async || {
        h.entry(temp).await.state == OutboxState::Failed
    })
    .await
    .expect("the doubt ends");
    assert!(
        failed <= state::GRACE + state::LOOKUPS + Duration::from_secs(5),
        "{failed:?}"
    );
    assert!(failed >= state::GRACE, "{failed:?}");
    assert_eq!(
        h.entry(temp).await.last_error.as_deref(),
        Some(state::MAY_HAVE_BEEN_SENT)
    );
    assert!(h.fake.sent().is_empty());
}

/// M-B: a session whose row went (a resync that didn't list it) keeps its
/// worker while it has sends to do; listed again and WORKING, they go.
#[tokio::test]
async fn a_send_of_a_session_listed_again_goes_out() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    let path = h._dir.0.join(switchloft_store::STORE_FILE_NAME);
    let conn = rusqlite::Connection::open(path).expect("opens");
    conn.execute("DELETE FROM sessions", [])
        .expect("a resync didn't list it");
    h.set_status_event(SessionStatus::Working);
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Queued);

    let row = session_row(h.session.clone(), None);
    h.store
        .write(move |conn| sessions_repo::upsert(conn, &row))
        .await
        .expect("listed again");
    h.fake.connected.store(true, Ordering::SeqCst);
    h.set_status_event(SessionStatus::Working);
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
}

/// L-G, L-1 through the worker's loop: a worker that read its session gone
/// but was woken before it ended goes on, and sends what the wake-up was
/// for.
#[tokio::test]
async fn a_worker_woken_as_its_session_went_goes_on_and_sends() {
    let h = Harness::new().await;
    h.send("first").await;
    h.settled().await;
    let path = h._dir.0.join(switchloft_store::STORE_FILE_NAME);
    let conn = rusqlite::Connection::open(path).expect("opens");
    conn.execute("DELETE FROM sessions", [])
        .expect("the session went");
    let (held, release) = h.outbox.hold_when_gone();
    h.set_status_event(SessionStatus::Working);
    within("the worker reads it gone", held)
        .await
        .expect("held");
    let row = session_row(h.session.clone(), None);
    h.store
        .write(move |conn| sessions_repo::upsert(conn, &row))
        .await
        .expect("it came back");
    let temp = h.send("second").await;
    drop(release);
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert!(h.outbox.has_worker(&h.session));
}

/// L-A: while the session can't send, the worker waits for the deadline of
/// a send in doubt only: a wait of another send never makes it spin.
#[test]
fn only_a_send_in_doubt_sets_the_deadline_of_a_session_that_cannot_send() {
    let now = tokio::time::Instant::now();
    let (doubt, other) = (TempId::new(), TempId::new());
    let entry = |temp| OutboxEntry {
        temp_id: temp,
        session: SessionKey {
            server: ServerId::new(),
            name: "default".to_owned(),
        },
        chat_id: chat_id(CHAT),
        kind: "text".to_owned(),
        payload_json: String::new(),
        file_path: None,
        state: OutboxState::Sending,
        attempts: 0,
        last_error: None,
        server_msg_id: None,
        created_at: NOW,
    };
    let waits = HashMap::from([
        (
            doubt,
            worker::Wait::doubt(
                now + Duration::from_secs(60),
                now + Duration::from_secs(180),
            ),
        ),
        (other, worker::Wait::doubt(now, now)),
    ]);
    assert_eq!(
        worker::doubt_deadline(&[entry(doubt)], &waits),
        Some(now + Duration::from_secs(180))
    );
    assert_eq!(worker::doubt_deadline(&[], &waits), None);
}

/// L-B: an id request WAHA refuses (a 4xx, a restriction) fails the send,
/// which never went: no POST, and no echo is taken for it.
#[tokio::test]
async fn an_id_request_refused_fails_the_send() {
    let forbidden = || {
        fails(|| ApiError::Forbidden {
            message: None,
            trace_id: None,
        })
    };
    let timelock = || {
        fails(|| ApiError::ReachoutTimelock {
            status: 463,
            message: None,
            trace_id: None,
        })
    };
    for (answer, restricted_too) in [(forbidden(), false), (timelock(), true)] {
        let mut h = Harness::new().await;
        h.fake.answer_ids([answer]);
        let temp = h.send("ok").await;
        h.settled().await;
        assert!(h.fake.sent().is_empty(), "no POST");
        let entry = h.entry(temp).await;
        assert_eq!(entry.state, OutboxState::Failed);
        let error = entry.last_error.expect("an error");
        assert!(error.ends_with(" stage=id"), "{error}");
        let events = h.events();
        assert_eq!(restricted(&events).len(), usize::from(restricted_too));
        h.echo(CHAT, "3EB0OTHER", "ok", "api", 1).await;
        assert_eq!(h.entry(temp).await.state, OutboxState::Failed, "not taken");
    }
}

/// L-B: an id request that keeps failing with a server error fails the
/// send after three retries, as a send would, with no attempt counted
/// (review 5, L-1); one whose answer doesn't decode is asked again.
#[tokio::test]
async fn an_id_request_that_keeps_failing_fails_the_send() {
    let h = Harness::new().await;
    h.fake
        .answer_ids(std::iter::repeat_with(|| server_error(500)).take(4));
    let temp = h.send("ok").await;
    h.settled().await;
    assert_eq!(h.fake.ids_asked.load(Ordering::SeqCst), 4);
    assert!(h.fake.sent().is_empty());
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(entry.attempts, 0);
    assert_eq!(
        entry.last_error.as_deref(),
        Some("kind=server status=500 stage=id")
    );
    h.echo(CHAT, "3EB0OTHER", "ok", "api", 1).await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Failed, "not taken");

    let h = Harness::new().await;
    h.fake.answer_ids([fails(|| ApiError::Decode {
        status: 200,
        message: None,
        trace_id: None,
    })]);
    let temp = h.send("ok").await;
    h.settled().await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].id.as_deref(), Some("3EB0PRE2"));
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
}

/// L-E, review 5 L-2: a lookup whose 2xx answer doesn't decode is asked
/// again, as a failed lookup is: `waha-api` reads an empty body as `null`,
/// so such an answer may be an empty one, which a server or proxy can give
/// for a message it doesn't have (spec, open questions). Found later, the
/// send is SENT.
#[tokio::test]
async fn a_lookup_whose_answer_does_not_decode_asks_again() {
    let h = Harness::new().await;
    h.fake.answer_sends([server_error(502)]);
    // In its chat, then in every chat (review 6, L-1), then again.
    h.fake
        .answer_lookups([undecodable(), undecodable(), Answer::Ok]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(lock(&h.fake.looked_up).len(), 3, "asked again");
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(h.fake.sent().len(), 1);
}

// ---- Review 5 ----------------------------------------------------------------

/// M-1: a send on its way whose wait is a retry's, as when the write after
/// its try failed, starts a doubt: it isn't looked up before the grace.
#[tokio::test]
async fn a_send_on_its_way_with_a_retry_wait_waits_the_grace() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    interrupt(&h, temp, Some("3EB0SENDING")).await;
    // A run whose only worker is the one this test steps.
    let h = h.restart();
    h.outbox.set_grace(state::GRACE);
    let now = tokio::time::Instant::now();
    let mut waits = HashMap::from([(temp, worker::Wait::retry(now))]);
    let mut failures = 0;
    let step = h
        .outbox
        .shared
        .step(&h.session, &mut waits, &mut failures)
        .await;
    assert!(lock(&h.fake.looked_up).is_empty(), "not looked up yet");
    let worker::Step::Until(at) = step else {
        panic!("it waits for the grace");
    };
    assert!(at >= now + state::GRACE);
    assert_eq!(h.entry(temp).await.state, OutboxState::Sending);
}

/// M-2 (R11): a send the last run left on its way waits for its session to
/// be able to send, with no deadline meanwhile. Then it waits the grace,
/// and is looked up: found, it is SENT.
#[tokio::test(start_paused = true)]
async fn a_restarted_doubt_waits_for_its_session_to_send() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h
        .outbox
        .send(h.chat(CHAT), Harness::text("Hi"))
        .await
        .expect("queues");
    h.outbox.settled(&h.session).await;
    interrupt(&h, temp, Some("3EB0SENDING")).await;
    let h = h.restart();
    h.fake.connected.store(false, Ordering::SeqCst);
    h.outbox.set_grace(state::GRACE);
    h.outbox.recover().await.expect("recovers");
    h.fake.answer_lookups([Answer::Ok]);
    let offline = state::GRACE + state::LOOKUPS + Duration::from_secs(120);
    let settled = until_paused(&h, offline, async || {
        h.entry(temp).await.state != OutboxState::Sending
    })
    .await;
    assert_eq!(settled, None, "still on its way");
    assert!(lock(&h.fake.looked_up).is_empty(), "not looked up offline");

    let connected = tokio::time::Instant::now();
    h.fake.connected.store(true, Ordering::SeqCst);
    h.set_status_event(SessionStatus::Working);
    let sent = until_paused(&h, Duration::from_secs(600), async || {
        h.entry(temp).await.state == OutboxState::Sent
    })
    .await;
    assert!(sent.is_some(), "found");
    let looked_up_at = lock(&h.fake.looked_up_at)[0];
    assert!(
        looked_up_at.duration_since(connected) >= state::GRACE,
        "{:?}",
        looked_up_at.duration_since(connected)
    );
    assert!(h.fake.sent().is_empty(), "never sent again");
}

/// L-1 (R6): troubles of `new-message-id` don't count in the send's
/// attempts, which R6 keeps for its POSTs: after three, a POST that failed
/// and that a lookup didn't find still goes again.
#[tokio::test]
async fn id_troubles_leave_the_retries_of_the_send() {
    let h = Harness::new().await;
    h.fake
        .answer_ids(std::iter::repeat_with(|| server_error(500)).take(3));
    h.fake.answer_sends([server_error(500)]);
    h.fake.answer_lookups([not_found(), not_found()]);
    let temp = h.send("Hi").await;
    h.settled().await;
    let sent = h.fake.sent();
    assert_eq!(sent.len(), 2, "it went again");
    assert!(
        sent.iter()
            .all(|request| request.id.as_deref() == Some("3EB0PRE4")),
        "{sent:?}"
    );
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    assert_eq!(entry.attempts, 1);
}

/// L-2, review 6: a 4xx from `new-message-id` other than 401, 403, 429,
/// 463 and 475, and than the "not now" ones (408, 409, 422, 425), makes
/// this send go without an id: no status is documented for an engine
/// without ids (spec, open questions). Nothing is learned, as a 4xx doesn't
/// say that the route is missing (`Caps::learn`): the next send asks again.
#[tokio::test]
async fn an_id_request_refused_with_another_4xx_goes_without_an_id() {
    for status in [400, 405] {
        let h = Harness::new().await;
        h.fake.answer_ids([rejected(status)]);
        let first = h.send("one").await;
        h.settled().await;
        assert_eq!(
            h.can_pregenerate().await,
            Capability::Yes,
            "{status}: nothing learned"
        );
        let second = h.send("two").await;
        h.settled().await;
        assert_eq!(
            h.fake.ids_asked.load(Ordering::SeqCst),
            2,
            "{status}: asked again"
        );
        let sent = h.fake.sent();
        assert_eq!(sent.len(), 2, "{status}");
        assert_eq!(sent[0].id, None, "{status}");
        assert_eq!(sent[1].id.as_deref(), Some("3EB0PRE2"), "{status}");
        assert_eq!(h.entry(first).await.state, OutboxState::Sent, "{status}");
        assert_eq!(h.entry(second).await.state, OutboxState::Sent, "{status}");
    }
}

/// L-4: cancelling the last send of a session whose row went ends its
/// worker, which nothing else would wake.
#[tokio::test]
async fn cancelling_the_last_send_of_a_session_that_went_ends_its_worker() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    let path = h._dir.0.join(switchloft_store::STORE_FILE_NAME);
    let conn = rusqlite::Connection::open(path).expect("opens");
    conn.execute("DELETE FROM sessions", [])
        .expect("a resync didn't list it");
    h.set_status_event(SessionStatus::Working);
    h.settled().await;
    assert!(h.outbox.has_worker(&h.session), "it has a send");
    within("the cancel", h.outbox.cancel(temp))
        .await
        .expect("cancels");
    h.settled().await;
    assert!(!h.outbox.has_worker(&h.session), "nothing left");
}

/// M-2: a worker that ends forgets the sends the last run left on their way
/// for its session, which went with its server.
#[tokio::test]
async fn a_worker_that_ends_forgets_the_sends_the_last_run_left() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    interrupt(&h, temp, Some("3EB0SENDING")).await;
    let h = h.restart();
    h.fake.connected.store(false, Ordering::SeqCst);
    within("the recovery", h.outbox.recover())
        .await
        .expect("recovers");
    h.settled().await;
    assert!(lock(&h.outbox.shared.recovered).contains_key(&h.session));
    let server = h.session.server;
    h.store
        .write(move |conn| servers::delete(conn, server))
        .await
        .expect("the server went");
    h.set_status_event(SessionStatus::Working);
    h.settled().await;
    assert!(!h.outbox.has_worker(&h.session));
    assert!(lock(&h.outbox.shared.recovered).is_empty(), "forgotten");
}

// ---- Review 6 ----------------------------------------------------------------

/// M: 408, 409, 422 and 425 from `new-message-id` say "not now" (422: the
/// session isn't running, or a precondition failed; research
/// apps-integrations-releases §8.2). The send waits and asks again, counted
/// in its wait, and nothing is learned.
#[tokio::test]
async fn a_not_now_4xx_from_the_id_request_asks_again() {
    for status in [408, 409, 422, 425] {
        let h = Harness::new().await;
        h.fake.answer_ids([rejected(status)]);
        let temp = h.send("Hi").await;
        h.settled().await;
        assert_eq!(h.fake.ids_asked.load(Ordering::SeqCst), 2, "{status}");
        let sent = h.fake.sent();
        assert_eq!(sent.len(), 1, "{status}");
        assert_eq!(sent[0].id.as_deref(), Some("3EB0PRE2"), "{status}");
        let entry = h.entry(temp).await;
        assert_eq!(entry.state, OutboxState::Sent, "{status}");
        assert_eq!(entry.attempts, 0, "{status}");
        assert_eq!(h.can_pregenerate().await, Capability::Yes, "{status}");
    }
}

/// L-1: a chat lookup whose 2xx answer doesn't decode may be an empty one
/// for a message WAHA filed under the chat's other id: every chat is asked
/// too. Unclear in its chat and not found elsewhere, it is asked again,
/// never sent again.
#[tokio::test]
async fn a_chat_lookup_that_does_not_decode_asks_every_chat_too() {
    let h = Harness::new().await;
    h.fake.answer_sends([server_error(502)]);
    h.fake
        .answer_lookups([undecodable(), not_found(), Answer::Ok]);
    let temp = h.send("Hi").await;
    h.settled().await;
    let id = "3EB0PRE1".to_owned();
    assert_eq!(
        *lock(&h.fake.looked_up),
        [
            (Some(chat_id(CHAT)), id.clone()),
            (None, id.clone()),
            (Some(chat_id(CHAT)), id),
        ]
    );
    assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    assert_eq!(h.fake.sent().len(), 1, "never sent again");
}

/// L-2 (R10): a send the last run left on its way, still waiting for its
/// session to be able to send, has no request in flight: it can be
/// cancelled, with its message. An echo that comes later is an ordinary
/// message.
#[tokio::test]
async fn a_send_the_last_run_left_can_be_cancelled_while_its_session_cannot_send() {
    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    interrupt(&h, temp, Some("3EB0SENDING")).await;
    let mut h = h.restart();
    h.fake.connected.store(false, Ordering::SeqCst);
    within("the recovery", h.outbox.recover())
        .await
        .expect("recovers");
    h.settled().await;
    let pk = h.message(temp).await.pk;
    h.events();
    within("the cancel", h.outbox.cancel(temp))
        .await
        .expect("cancels");
    assert!(!h.has_entry(temp).await);
    assert!(h.thread(CHAT).await.is_empty());
    let events = h.events();
    let removed = UiEvent::MessageRemoved {
        chat: h.chat(CHAT),
        pk,
    };
    assert!(events.contains(&removed), "{events:?}");
    assert!(lock(&h.outbox.shared.recovered).is_empty());

    h.echo(CHAT, "3EB0SENDING", "Hi", "api", 1).await;
    let thread = h.thread(CHAT).await;
    assert_eq!(thread.len(), 1);
    assert_eq!(thread[0].message.id.bare(), "3EB0SENDING");
    assert_eq!(thread[0].message.temp_id, None);
    assert!(lock(&h.fake.looked_up).is_empty());
    assert!(h.fake.sent().is_empty());
}

/// L-2: a send in a live doubt can't be cancelled: its POST may be in
/// flight or have just gone out. Nor can one the last run left, once its
/// session could send and its doubt started.
#[tokio::test]
async fn a_send_in_doubt_cannot_be_cancelled() {
    let h = Harness::new().await;
    h.outbox.set_grace(state::GRACE);
    h.fake.answer_sends([server_error(502)]);
    let temp = h.send("Hi").await;
    h.settled().await;
    assert_eq!(h.entry(temp).await.state, OutboxState::Sending);
    let error = h.outbox.cancel(temp).await.expect_err("in doubt");
    assert!(
        matches!(error, OutboxError::WrongState(OutboxState::Sending)),
        "{error:?}"
    );

    let h = Harness::new().await;
    h.fake.connected.store(false, Ordering::SeqCst);
    let temp = h.send("Hi").await;
    h.settled().await;
    interrupt(&h, temp, Some("3EB0SENDING")).await;
    let h = h.restart();
    h.outbox.set_grace(state::GRACE);
    within("the recovery", h.outbox.recover())
        .await
        .expect("recovers");
    h.settled().await;
    let error = h.outbox.cancel(temp).await.expect_err("in doubt");
    assert!(
        matches!(error, OutboxError::WrongState(OutboxState::Sending)),
        "{error:?}"
    );
    assert_eq!(h.entry(temp).await.state, OutboxState::Sending);
}
