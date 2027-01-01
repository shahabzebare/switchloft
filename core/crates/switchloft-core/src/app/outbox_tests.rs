//! The outbox in the running core, against `waha-mock` (spec M4-01, AC2,
//! AC4 to AC6): a real `store.db`, a real socket and REST client, keys in
//! memory. Nothing here sleeps, and nothing touches the OS keychain.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use switchloft_store::repo::messages::{self, StoredMessage};
use switchloft_store::repo::outbox::{self, OutboxEntry, OutboxState};
use switchloft_sys::secrets::MemoryStore;
use tokio::time::timeout;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer, RequestRecord};
use waha_types::{Ack, ChatId, SessionStatus};

use super::*;
use crate::caps::{Reason, ServerFacts};
use crate::outbox::Restriction;
use crate::servers::{AddServer, ServerState};
use crate::sleep::SystemClock;
use crate::sync::SyncPhase;

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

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
            "switchloft-core-outbox-live-{}-{}",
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

/// The core with the mock's server, its socket open and its first sync
/// done. Every event goes to a channel without a limit.
struct Live {
    app: App,
    events: mpsc::UnboundedReceiver<UiEvent>,
    mock: MockHandle,
    session: SessionKey,
    _dir: TempDir,
}

fn text(body: &str) -> OutgoingDraft {
    OutgoingDraft::Text {
        body: body.to_owned(),
        reply_to: None,
        mentions: Vec::new(),
        link_preview: false,
    }
}

impl Live {
    async fn start() -> Self {
        Self::start_with(MockConfig::default()).await
    }

    /// [`Live::start`] with a mock of this config.
    async fn start_with(config: MockConfig) -> Self {
        let dir = TempDir::new();
        let (app, mut core_events) = within(
            "the core starts",
            App::start_with_clock(
                &dir.0.join("data"),
                &dir.0.join("cache"),
                Keys::in_memory(),
                Arc::new(SystemClock),
            ),
        )
        .await
        .expect("opens the store");
        app.outbox().set_backoff(Duration::ZERO);
        app.outbox().set_grace(Duration::ZERO);
        let mock = MockServer::start(config).await.expect("the mock starts");
        let add = AddServer::new(
            "req-1".to_owned(),
            None,
            mock.base_url().to_owned(),
            DEFAULT_API_KEY.to_owned(),
            None,
        );
        let added = within("the add", app.servers().add(add, |_, _| {}))
            .await
            .expect("adds");
        let session = SessionKey {
            server: added.id,
            name: SESSION.to_owned(),
        };
        let (mut connected, mut live) = (false, false);
        within("the socket and the first sync", async {
            while !(connected && live) {
                let event = core_events.recv().await.expect("the core runs");
                connected |= matches!(&event, UiEvent::ServerChanged { server }
                    if server.state == Some(ServerState::Connected));
                live |= matches!(&event, UiEvent::SyncProgress {
                    session: synced, chat: None, phase: SyncPhase::Live, ..
                } if *synced == session);
            }
        })
        .await;
        within("the sync's tasks", app.sync().settle()).await;
        let (sender, events) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(event) = core_events.recv().await {
                if sender.send(event).is_err() {
                    return;
                }
            }
        });
        Self {
            app,
            events,
            mock,
            session,
            _dir: dir,
        }
    }

    fn chat(&self, id: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: ChatId::parse(id).expect("a chat id"),
        }
    }

    async fn send_to(&self, chat: &str, body: &str) -> TempId {
        let send = self.app.send(self.chat(chat), text(body));
        within("the send", send).await.expect("queues")
    }

    async fn settled(&self) {
        within("the outbox", self.app.outbox().settled(&self.session)).await;
    }

    async fn entry(&self, temp: TempId) -> OutboxEntry {
        let read = self.app.store().read(move |conn| outbox::get(conn, &temp));
        read.await.expect("reads").expect("the send").entry
    }

    /// The messages the session has under this bare id.
    async fn by_bare(&self, bare: &str) -> Vec<StoredMessage> {
        let (session, bare) = (self.session.clone(), bare.to_owned());
        let read = self
            .app
            .store()
            .read(move |conn| messages::find_by_short_id(conn, &session, &bare));
        read.await.expect("reads")
    }

    /// The `POST /api/sendText` requests so far, with their bodies.
    fn sends(&self) -> Vec<Value> {
        self.mock
            .requests()
            .into_iter()
            .filter(|request| request.method == "POST" && request.path == "/api/sendText")
            .filter_map(|request| request.body)
            .collect()
    }

    /// The lookups of a message by its bare id so far: in a chat, or in
    /// every chat.
    fn lookups(&self) -> Vec<String> {
        self.mock
            .requests()
            .into_iter()
            .filter(|request| request.method == "GET" && request.path.contains("/messages/3EB0"))
            .map(|request| request.path)
            .collect()
    }

    /// Every event so far.
    fn events(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }

    /// Waits for an event that `found` picks, and returns it.
    async fn wait_for<T>(&mut self, what: &str, mut found: impl FnMut(&UiEvent) -> Option<T>) -> T {
        within(what, async {
            loop {
                let event = self.events.recv().await.expect("the core runs");
                if let Some(found) = found(&event) {
                    return found;
                }
            }
        })
        .await
    }

    async fn facts(&self) -> ServerFacts {
        let server = self.session.server;
        let read = self
            .app
            .store()
            .read(move |conn| servers::get(conn, server));
        ServerFacts::of(&read.await.expect("reads").expect("the server"))
    }
}

fn restricted(events: &[UiEvent]) -> Vec<Restriction> {
    events
        .iter()
        .filter_map(|event| match event {
            UiEvent::SendRestricted { restriction, .. } => Some(*restriction),
            _ => None,
        })
        .collect()
}

/// AC2 (R2, R3): the text goes with the id WAHA pre-generated for it, and
/// the chat has one message for it, at SERVER or higher, whichever of the
/// answer and the echo came first.
#[tokio::test]
async fn outbox_text_pregenerated_id() {
    let mut h = Live::start().await;
    let temp = h.send_to(ENGLISH_CHAT, "Hello from the outbox").await;
    // The echo from the socket is stored over the send's row.
    let echoed = h
        .wait_for("the echo", |event| match event {
            UiEvent::MessagesUpsert { messages } => messages
                .iter()
                .find(|row| {
                    row.message.temp_id == Some(temp.to_string())
                        && !row.message.id.bare().starts_with("sl-out-")
                })
                .cloned(),
            _ => None,
        })
        .await;
    h.settled().await;

    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Sent);
    let minted = crate::outbox::Payload::parse(&entry.payload_json)
        .and_then(|payload| payload.id)
        .expect("a pre-generated id");
    let asked: Vec<RequestRecord> = h
        .mock
        .requests()
        .into_iter()
        .filter(|request| {
            request.path == format!("/api/{SESSION}/new-message-id")
                || request.path == "/api/sendText"
        })
        .collect();
    let asked: Vec<(&str, &str)> = asked
        .iter()
        .map(|request| (request.method.as_str(), request.path.as_str()))
        .collect();
    assert_eq!(
        asked,
        [
            ("GET", "/api/default/new-message-id"),
            ("POST", "/api/sendText")
        ]
    );
    let sends = h.sends();
    assert_eq!(sends.len(), 1);
    assert_eq!(
        sends[0]["id"],
        json!(minted),
        "the request's id is the minted one"
    );
    assert_eq!(sends[0]["chatId"], json!(ENGLISH_CHAT));
    assert_eq!(sends[0]["text"], json!("Hello from the outbox"));
    assert_eq!(sends[0]["session"], json!(SESSION));

    let stored = h.by_bare(&minted).await;
    assert_eq!(stored.len(), 1, "one message: {stored:?}");
    let placeholder = format!("sl-out-{temp}");
    assert!(h.by_bare(&placeholder).await.is_empty(), "no second row");
    let message = &stored[0];
    assert_eq!(message.pk, echoed.pk, "the send's row");
    assert!(
        message
            .message
            .ack
            .is_some_and(|ack| ack != Ack::Pending && ack != Ack::Error),
        "{:?}",
        message.message.ack
    );
    assert_eq!(
        entry.server_msg_id,
        Some(format!("true_{ENGLISH_CHAT}_{minted}"))
    );
}

/// AC4 (R9): while the session is stopped, three sends stay QUEUED and
/// nothing goes to WAHA; once it is WORKING again they go, in order.
#[tokio::test]
async fn sends_wait_for_a_stopped_session_then_go_in_order() {
    let mut h = Live::start().await;
    let stop = h.app.session_action(&h.session, SessionAction::Stop);
    within("the stop", stop).await.expect("stops");
    let session = h.session.clone();
    h.wait_for("the stop is stored", |event| match event {
        UiEvent::SessionStatus {
            session: stopped,
            status: SessionStatus::Stopped,
            ..
        } if *stopped == session => Some(()),
        UiEvent::SessionUpsert { session: view }
            if view.key == session && view.status == SessionStatus::Stopped =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    let temps = [
        h.send_to(ENGLISH_CHAT, "a1").await,
        h.send_to(ARABIC_CHAT, "b1").await,
        h.send_to(ENGLISH_CHAT, "a2").await,
    ];
    h.settled().await;
    assert!(h.sends().is_empty(), "{:?}", h.sends());
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Queued);
    }

    let start = h.app.session_action(&h.session, SessionAction::Start);
    within("the start", start).await.expect("starts");
    within("the three sends", async {
        while h.sends().len() < 3 {
            tokio::task::yield_now().await;
        }
    })
    .await;
    h.settled().await;
    let texts: Vec<Value> = h
        .sends()
        .into_iter()
        .map(|body| body["text"].clone())
        .collect();
    assert_eq!(texts, [json!("a1"), json!("b1"), json!("a2")]);
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    }
}

/// AC4 (R5, R9), review M5: while the server's socket is down, three sends
/// stay QUEUED and nothing goes to WAHA. Once it is back, the resync after
/// the reconnect wakes the outbox, and they go in order per chat.
#[tokio::test]
async fn sends_wait_while_the_socket_is_down_then_go_in_order() {
    let mut h = Live::start().await;
    // The first reconnect is refused, so the socket stays down a while.
    h.mock
        .fault("/ws", Fault::status(503))
        .expect("a valid fault");
    h.mock.drop_sockets();
    let server = h.session.server;
    h.wait_for("the socket drops", |event| match event {
        UiEvent::ServerChanged { server: view }
            if view.server.id == server
                && matches!(view.state, Some(ServerState::Reconnecting { .. })) =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    let temps = [
        h.send_to(ENGLISH_CHAT, "a1").await,
        h.send_to(ARABIC_CHAT, "b1").await,
        h.send_to(ENGLISH_CHAT, "a2").await,
    ];
    h.settled().await;
    assert!(h.sends().is_empty(), "{:?}", h.sends());
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Queued);
    }

    let texts: Vec<String> = temps.iter().map(TempId::to_string).collect();
    let mut sent = std::collections::HashSet::new();
    while sent.len() < temps.len() {
        let went = h
            .wait_for("the three sends", |event| match event {
                UiEvent::MessagePatch { message, .. }
                    if message.message.ack == Some(Ack::Server)
                        && message
                            .message
                            .temp_id
                            .as_ref()
                            .is_some_and(|temp| texts.contains(temp)) =>
                {
                    message.message.temp_id.clone()
                }
                _ => None,
            })
            .await;
        sent.insert(went);
    }
    let bodies: Vec<Value> = h
        .sends()
        .into_iter()
        .map(|body| body["text"].clone())
        .collect();
    assert_eq!(bodies, [json!("a1"), json!("b1"), json!("a2")]);
    for temp in temps {
        assert_eq!(h.entry(temp).await.state, OutboxState::Sent);
    }
}

/// AC5 (R6 to R8; design notes, 463 and 475): each answer ends as the spec says. 500 four times is
/// three retries, then FAILED; 463 and 475, also as the text of a 500, fail
/// at once with one restriction event; 400 and 501 fail at once, and the 501
/// downgrades the pre-generated id.
#[tokio::test]
async fn failures_end_as_the_spec_says() {
    let mut h = Live::start().await;
    let timelock_in_500 = Fault::status(500).body(json!({
        "statusCode": 500,
        "message": "Failed to send: server returned error 463",
    }));
    // (fault, attempts, requests, restriction). 501 goes last: it changes
    // what the next sends ask. 500 four times: with a pre-generated id each
    // try is looked up before the next (review 2, H1).
    let cases = [
        (Fault::status(500).times(4), 4, 4, None),
        (
            Fault::status(463),
            1,
            1,
            Some(Restriction::ReachoutTimelock),
        ),
        (Fault::status(475), 1, 1, Some(Restriction::MessageCapping)),
        (timelock_in_500, 1, 1, Some(Restriction::ReachoutTimelock)),
        (Fault::status(400), 1, 1, None),
        (Fault::status(501), 1, 1, None),
    ];
    for (index, (fault, attempts, requests, restriction)) in cases.into_iter().enumerate() {
        h.mock
            .fault("/api/sendText", fault.method("POST"))
            .expect("a valid fault");
        let before = h.sends().len();
        let looked_before = h.lookups().len();
        h.events();
        let temp = h.send_to(ENGLISH_CHAT, &format!("case {index}")).await;
        h.settled().await;
        let entry = h.entry(temp).await;
        assert_eq!(entry.state, OutboxState::Failed, "case {index}");
        assert_eq!(entry.attempts, attempts, "case {index}");
        assert_eq!(h.sends().len() - before, requests, "case {index}: no retry");
        // In its chat, then in every chat, after each of the four 500s.
        let lookups = if index == 0 { 8 } else { 0 };
        assert_eq!(h.lookups().len() - looked_before, lookups, "case {index}");
        let events = h.events();
        assert_eq!(
            restricted(&events),
            restriction.into_iter().collect::<Vec<_>>(),
            "case {index}"
        );
    }
    let facts = h.facts().await;
    assert_eq!(
        h.app.caps.can(&facts, None, Action::PregeneratedMessageId),
        Capability::No(Reason::LearnedUnsupported)
    );

    // Without an id now: a 500 may have gone out, and can't be looked up.
    // One POST, then FAILED as "may have been sent" once the grace is over.
    h.mock
        .fault("/api/sendText", Fault::status(500).method("POST"))
        .expect("a valid fault");
    let before = h.sends().len();
    let temp = h.send_to(ENGLISH_CHAT, "without an id").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(h.sends().len() - before, 1, "one POST");
    assert_eq!(h.sends().last().and_then(|body| body.get("id")), None);
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(
        entry.last_error.as_deref(),
        Some(crate::outbox::MAY_HAVE_BEEN_SENT)
    );
}

/// Review 2, H1: on WEBJS a send can't be looked up by its id. A 500 may
/// have reached WhatsApp, so the request log has exactly one POST, and the
/// send fails as "may have been sent" once the grace for its echo is over.
#[tokio::test]
async fn a_server_error_on_webjs_is_sent_once_and_fails_after_the_grace() {
    let h = Live::start_with(MockConfig {
        engine: waha_mock::Engine::Webjs,
        ..MockConfig::default()
    })
    .await;
    h.mock
        .fault("/api/sendText", Fault::status(500).method("POST"))
        .expect("a valid fault");
    let temp = h.send_to(ENGLISH_CHAT, "once").await;
    h.settled().await;
    assert_eq!(h.sends().len(), 1, "exactly one POST");
    assert!(h.lookups().is_empty(), "no lookup on WEBJS");
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    assert_eq!(
        entry.last_error.as_deref(),
        Some(crate::outbox::MAY_HAVE_BEEN_SENT)
    );
}

/// AC6 (R12): what is stored of a failure names its kind and status, never
/// the key or the server's words, though the server repeated both.
#[tokio::test]
async fn a_failed_sends_error_has_no_key_and_no_body() {
    let h = Live::start().await;
    let fault = Fault::status(422).method("POST").body(json!({
        "statusCode": 422,
        "message": format!("bad request for x-api-key={DEFAULT_API_KEY}: Hello Sara"),
    }));
    h.mock.fault("/api/sendText", fault).expect("a valid fault");
    let temp = h.send_to(ENGLISH_CHAT, "Hello Sara").await;
    h.settled().await;
    let entry = h.entry(temp).await;
    assert_eq!(entry.state, OutboxState::Failed);
    let error = entry.last_error.expect("an error");
    assert!(error.starts_with("kind=rejected status=422"), "{error}");
    for secret in [DEFAULT_API_KEY, "x-api-key", "Sara", "bad request"] {
        assert!(!error.contains(secret), "{error}");
    }
}

/// R11 end to end: the last run left two sends on their way, with ids WAHA
/// pre-generated. The one WAHA has is SENT; the other goes out again with
/// the same id.
#[tokio::test]
async fn a_restart_checks_the_sends_on_their_way_with_the_server() {
    let keys: Arc<MemoryStore> = Arc::default();
    let dir = TempDir::new();
    let data = dir.0.join("data");
    let mock = MockServer::start(MockConfig::default())
        .await
        .expect("the mock starts");
    let (session, found, gone) = {
        let (app, _events) = App::start_with_clock(
            &data,
            &dir.0.join("cache"),
            Keys(Arc::clone(&keys) as Arc<dyn SecretStore>),
            Arc::new(SystemClock),
        )
        .await
        .expect("starts");
        let add = AddServer::new(
            "req-1".to_owned(),
            None,
            mock.base_url().to_owned(),
            DEFAULT_API_KEY.to_owned(),
            None,
        );
        let added = within("the add", app.servers().add(add, |_, _| {}))
            .await
            .expect("adds");
        let session = SessionKey {
            server: added.id,
            name: SESSION.to_owned(),
        };
        // The sends can't go: the app has no socket for the server.
        app.outbox().stop();
        let chat = ChatRef {
            session: session.clone(),
            chat_id: ChatId::parse(ENGLISH_CHAT).expect("a chat id"),
        };
        let found = app.send(chat.clone(), text("found")).await.expect("queues");
        let gone = app.send(chat, text("gone")).await.expect("queues");
        for (temp, id) in [(found, "3EB0FOUND"), (gone, "3EB0GONE")] {
            app.store()
                .write(move |conn| {
                    let mut entry = outbox::get(conn, &temp)?.expect("the send").entry;
                    let mut payload =
                        crate::outbox::Payload::parse(&entry.payload_json).expect("a payload");
                    payload.id = Some(id.to_owned());
                    entry.payload_json = payload.to_json();
                    entry.state = OutboxState::Sending;
                    outbox::update(conn, &entry)
                })
                .await
                .expect("stores");
        }
        (session, found, gone)
    };
    mock.store_messages(
        SESSION,
        vec![json!({
            "id": format!("true_{ENGLISH_CHAT}_3EB0FOUND"),
            "timestamp": mock.now_ms() / 1000,
            "from": waha_mock::seed::ME,
            "fromMe": true,
            "to": ENGLISH_CHAT,
            "body": "found",
            "hasMedia": false,
            "ack": 2,
        })],
    )
    .expect("stores the message WAHA has");

    let (app, _events) = App::start_with_clock(
        &data,
        &dir.0.join("cache"),
        Keys(Arc::clone(&keys) as Arc<dyn SecretStore>),
        Arc::new(SystemClock),
    )
    .await
    .expect("starts again");
    app.outbox().set_backoff(Duration::ZERO);
    app.outbox().set_grace(Duration::ZERO);
    app.servers().connect_all().await.expect("connects");
    let sent = async |temp| {
        let read = app.store().read(move |conn| outbox::get(conn, &temp));
        read.await.expect("reads").map(|stored| stored.entry.state)
    };
    within("both sends", async {
        while sent(found).await != Some(OutboxState::Sent)
            || sent(gone).await != Some(OutboxState::Sent)
        {
            tokio::task::yield_now().await;
        }
    })
    .await;
    let sends: Vec<Value> = mock
        .requests()
        .into_iter()
        .filter(|request| request.path == "/api/sendText")
        .filter_map(|request| request.body)
        .collect();
    assert_eq!(sends.len(), 1, "only the one WAHA didn't have: {sends:?}");
    assert_eq!(sends[0]["id"], json!("3EB0GONE"));
    let looked_up: Vec<String> = mock
        .requests()
        .into_iter()
        .filter(|request| request.path.contains("/messages/3EB0"))
        .map(|request| request.path)
        .collect();
    // FOUND in its chat; GONE in its chat, then in every chat (review 2, L6).
    assert_eq!(
        looked_up,
        [
            format!("/api/{SESSION}/chats/22222222222%40c.us/messages/3EB0FOUND"),
            format!("/api/{SESSION}/chats/22222222222%40c.us/messages/3EB0GONE"),
            format!("/api/{SESSION}/chats/all/messages/3EB0GONE"),
        ]
    );
    let read = app
        .store()
        .read(move |conn| messages::find_by_short_id(conn, &session, "3EB0FOUND"));
    let stored = read.await.expect("reads");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].message.ack, Some(Ack::Device));
}
