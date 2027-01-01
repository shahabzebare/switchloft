//! Read receipts against `waha-mock`, a real `store.db` and the running
//! core (spec M3-18, AC2 to AC5), and the turns of a chat's reads on their
//! own (R3).
//!
//! The clock is tokio's, paused from the start: only `advance` moves it.
//! Whenever a test waits, it keeps the runtime busy ([`spin`]), so the paused
//! clock never jumps to the next timer by itself while a request is on its
//! way, as in the presence policy's tests. Nothing sleeps.

use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Poll;

use serde_json::{Value, json};
use switchloft_store::repo::{aliases, chats, messages, servers, sessions, sync_state};
use tokio::sync::mpsc;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, LID_CHAT, ME, SESSION, STOPPED_SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer};
use waha_types::{Engine, MessageId, ServerId, SessionKey};

use super::*;
use crate::app::{App, Keys, WindowState};
use crate::caps::Reason;
use crate::events::UiEvent;
use crate::inbox::InboxError;
use crate::servers::{AddServer, ServerState};

/// Upper bound, in real time, for one wait, so a bug fails the test instead
/// of hanging it.
const WAIT: Duration = Duration::from_secs(10);

/// The route of `messages/read`, for faults.
const READ_ROUTE: &str = "/api/{session}/chats/{chat}/messages/read";

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-read-receipts-{}-{}",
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

/// Drives `future` to its end while the runtime never parks, so the paused
/// clock stays where it is: tokio moves a paused clock to the next timer
/// whenever the runtime has nothing to run, also while a socket waits.
async fn spin<T>(what: &str, future: impl Future<Output = T>) -> T {
    let mut future = pin!(future);
    let started = std::time::Instant::now();
    loop {
        let polled = poll_fn(|cx| Poll::Ready(future.as_mut().poll(cx))).await;
        if let Poll::Ready(value) = polled {
            return value;
        }
        assert!(started.elapsed() < WAIT, "timed out: {what}");
        tokio::task::yield_now().await;
    }
}

/// [`spin`] until `done` holds.
async fn until(what: &str, mut done: impl FnMut() -> bool) {
    spin(what, async {
        while !done() {
            tokio::task::yield_now().await;
        }
    })
    .await;
}

/// The most virtual time [`Harness::new`] may move the clock for the first
/// sync.
const FIRST_SYNC_BUDGET: Duration = Duration::from_secs(1);

/// The most virtual time [`Harness::message_comes`] may move the clock for
/// one message.
const MESSAGE_BUDGET: Duration = Duration::from_millis(250);

/// [`spin`] until `done` holds, moving the paused clock 1 ms after every 32
/// turns of the runtime while it doesn't: ingest gathers what comes for
/// 16 ms before it stores it. How far the clock moves depends on how fast
/// the computer is, so more than `budget` fails at once: the clock must
/// never get near the socket's heartbeat (10 s and 20 s), the REST timeout
/// (30 s) or the presence policy's minute.
async fn step_until(what: &str, budget: Duration, mut done: impl AsyncFnMut() -> bool) {
    let started = Instant::now();
    spin(what, async {
        while !done().await {
            for _ in 0..32 {
                tokio::task::yield_now().await;
            }
            let stepped = Instant::now() - started;
            assert!(
                stepped < budget,
                "{what}: the clock moved {stepped:?}, more than {budget:?}"
            );
            tokio::time::advance(Duration::from_millis(1)).await;
        }
    })
    .await;
}

/// The UI's side of the events: read, so the channel never fills.
fn drain(mut events: mpsc::Receiver<UiEvent>) {
    tokio::spawn(async move { while events.recv().await.is_some() {} });
}

/// Every `messages/read` the mock got: the chat's path and the status.
fn reads(mock: &MockHandle) -> Vec<(String, Option<u16>)> {
    mock.requests()
        .into_iter()
        .filter(|request| request.method == "POST" && request.path.ends_with("/messages/read"))
        .map(|request| (request.path, request.status))
        .collect()
}

/// Every `sendSeen` the mock got: the body and the status.
fn seens(mock: &MockHandle) -> Vec<(Option<Value>, Option<u16>)> {
    mock.requests()
        .into_iter()
        .filter(|request| request.method == "POST" && request.path == "/api/sendSeen")
        .map(|request| (request.body, request.status))
        .collect()
}

fn chat_id(id: &str) -> ChatId {
    ChatId::parse(id).expect("a chat id")
}

/// The path of a `messages/read` of the English chat of `session`.
fn read_path(session: &str) -> String {
    format!("/api/{session}/chats/22222222222%40c.us/messages/read")
}

/// The body of a `sendSeen` of the English chat of `session`.
fn seen_body(session: &str) -> Option<Value> {
    Some(json!({ "session": session, "chatId": ENGLISH_CHAT }))
}

/// The core with the mock's server, connected, its first sync done. The
/// test's clock must be paused from its start.
struct Harness {
    app: App,
    mock: MockHandle,
    server: ServerId,
    _dir: TempDir,
}

impl Harness {
    async fn new() -> Self {
        Self::with(MockConfig::default()).await
    }

    /// The core with a mock set up by `config`.
    async fn with(config: MockConfig) -> Self {
        let dir = TempDir::new();
        let started = spin("the core starts", App::start(&dir.0, Keys::in_memory())).await;
        let (app, events) = started.expect("starts");
        drain(events);
        let mock = spin("the mock", MockServer::start(config))
            .await
            .expect("the mock starts");
        let add = AddServer::new(
            "req-1".to_owned(),
            None,
            mock.base_url().to_owned(),
            DEFAULT_API_KEY.to_owned(),
            None,
        );
        let added = spin("the add", app.servers().add(add, |_, _| {})).await;
        let server = added.expect("adds").id;
        let connected = || app.servers().state(server) == Some(ServerState::Connected);
        until("the socket", connected).await;
        let harness = Self {
            app,
            mock,
            server,
            _dir: dir,
        };
        // The first sync is over: its row is there, so messages from the
        // socket count (spec M3-07b), and it stored the English chat.
        let english = harness.english();
        let key = harness.key(SESSION);
        step_until("the first sync", FIRST_SYNC_BUDGET, async || {
            let key = key.clone();
            let synced = harness
                .app
                .store()
                .read(move |conn| sync_state::get(conn, &key))
                .await
                .expect("reads");
            synced.is_some() && harness.unread(&english).await.is_some()
        })
        .await;
        harness
    }

    fn key(&self, name: &str) -> SessionKey {
        SessionKey {
            server: self.server,
            name: name.to_owned(),
        }
    }

    fn chat(&self, session: &str, id: &str) -> ChatRef {
        ChatRef {
            session: self.key(session),
            chat_id: ChatId::parse(id).expect("a chat id"),
        }
    }

    /// The English chat of `default`, WORKING.
    fn english(&self) -> ChatRef {
        self.chat(SESSION, ENGLISH_CHAT)
    }

    /// The chat's unread count, if it is stored.
    async fn unread(&self, chat: &ChatRef) -> Option<u32> {
        let ChatRef { session, chat_id } = chat.clone();
        let row = self
            .app
            .store()
            .read(move |conn| chats::get(conn, &session, &chat_id))
            .await
            .expect("reads");
        row.map(|row| row.chat.unread)
    }

    /// Gives the chat `count` unread messages.
    async fn set_unread(&self, chat: &ChatRef, count: u32) {
        let ChatRef { session, chat_id } = chat.clone();
        let stored = self
            .app
            .store()
            .write(move |conn| chats::set_unread(conn, &session, &chat_id, count, 0));
        spin("the count", stored).await.expect("stored");
    }

    /// The window shows `chat`'s thread, or no thread, visible or not.
    fn show(&self, chat: Option<&ChatRef>, visible: bool) {
        self.app.set_window(WindowState {
            visible,
            focused_chat: chat.cloned(),
        });
    }

    /// Sets the session's status in the store, as its events would.
    async fn set_status(&self, session: &str, status: SessionStatus) {
        let key = self.key(session);
        let stored = self.app.store().write(move |conn| {
            let mut row = sessions::get(conn, &key)?.expect("stored");
            row.status = status;
            sessions::upsert(conn, &row)
        });
        spin("the status", stored).await.expect("stored");
    }

    /// Sets what the store says of the server's engine, and of the
    /// session's config.
    async fn set_facts(&self, engine: Engine, config_json: Option<String>) {
        let key = self.key(SESSION);
        let stored = self.app.store().write(move |conn| {
            let mut server = servers::get(conn, key.server)?.expect("stored");
            server.engine = engine;
            servers::update(conn, &server)?;
            let mut row = sessions::get(conn, &key)?.expect("stored");
            row.config_json = config_json;
            sessions::upsert(conn, &row)
        });
        spin("the facts", stored).await.expect("stored");
    }

    /// Lets what the last change of the window set off finish.
    async fn settle(&self) {
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
        until("the reads are done", || self.app.receipts().is_idle()).await;
    }

    /// Files `alias` under `chat` in the session's alias table.
    async fn alias(&self, alias: &str, chat: &str) {
        let key = self.key(SESSION);
        let (alias, chat) = (chat_id(alias), chat_id(chat));
        let stored = self
            .app
            .store()
            .write(move |conn| aliases::upsert(conn, &key, &alias, &chat));
        spin("the alias", stored).await.expect("stored");
    }

    /// What the capability registry says of `messages/read` for `default`.
    async fn can_read_messages(&self) -> Option<Capability> {
        let caps = spin("the caps", self.app.capabilities(self.key(SESSION)))
            .await
            .expect("reads")
            .expect("a session");
        caps.into_iter()
            .find(|(action, _)| *action == Action::ReadMessages)
            .map(|(_, can)| can)
    }

    async fn set(&self, key: &str, value: Value) {
        let stored = self.app.set_setting(key.to_owned(), value);
        spin("the setting", stored).await.expect("stored");
    }

    /// The app marks `chat` read, as while it shows in a focused window.
    async fn mark_read(&self, chat: &ChatRef) {
        spin("mark read", self.app.mark_read(chat.clone()))
            .await
            .expect("marks");
    }

    /// The user's "Mark as read on phone".
    async fn mark_on_phone(&self, chat: &ChatRef) -> Result<bool, InboxError> {
        spin("mark on phone", self.app.mark_read_on_phone(chat.clone())).await
    }

    /// Moves the paused clock forward, then waits until every read that
    /// this let go is answered.
    async fn advance(&self, by: Duration) {
        tokio::time::advance(by).await;
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
        until("the reads are done", || self.app.receipts().is_idle()).await;
    }

    /// A message from the other person in the English chat, as the socket
    /// brings it, and once the core stored it ([`step_until`]).
    async fn message_comes(&self, n: u32) {
        let bare = format!("3EB0READ{n:04}");
        let payload = json!({
            "id": format!("false_{ENGLISH_CHAT}_{bare}"),
            "timestamp": self.mock.now_ms() / 1000 + i64::from(n),
            "from": ENGLISH_CHAT, "fromMe": false, "to": ME,
            "body": format!("message {n}"), "hasMedia": false, "_data": {},
        });
        self.mock
            .emit(SESSION, "message.any", payload)
            .expect("emits");
        let id = MessageId::parse(&format!("false_{ENGLISH_CHAT}_{bare}")).expect("an id");
        let key = self.key(SESSION);
        step_until("the message is stored", MESSAGE_BUDGET, async || {
            let (key, id) = (key.clone(), id.clone());
            let stored = self
                .app
                .store()
                .read(move |conn| messages::get(conn, &key, &id))
                .await
                .expect("reads");
            stored.is_some()
        })
        .await;
    }
}

// ---- R3: a chat's turns ----------------------------------------------------------

/// R3: the first read of a chat goes at once; what is asked in the 5 s after
/// it waits for their end and goes as one read (the trailing edge); a gap
/// counts from the last read that went, and a read that waited and didn't go
/// starts none; each chat has its own turns.
#[tokio::test(start_paused = true)]
async fn a_chat_is_read_at_most_once_in_five_seconds_the_last_ask_at_the_gaps_end() {
    let chat = |id: &str| ChatRef {
        session: SessionKey {
            server: ServerId::new(),
            name: SESSION.to_owned(),
        },
        chat_id: ChatId::parse(id).expect("a chat id"),
    };
    let (english, other) = (chat(ENGLISH_CHAT), chat("33333333333@c.us"));
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut turns = Turns::default();

    assert_eq!(turns.ask(&english, at(0)), Asked::Now);
    assert_eq!(turns.ask(&english, at(1_000)), Asked::At(at(5_000)));
    assert_eq!(turns.ask(&english, at(4_900)), Asked::Joined);
    assert_eq!(turns.ask(&other, at(4_900)), Asked::Now, "its own turns");
    turns.went(&english, at(5_000));
    assert_eq!(turns.ask(&english, at(9_999)), Asked::At(at(10_000)));
    turns.went(&english, at(10_000));
    assert_eq!(turns.ask(&english, at(15_000)), Asked::Now, "a gap later");
    assert_eq!(
        turns.chats.len(),
        1,
        "a chat read a gap ago is forgotten: {:?}",
        turns.chats
    );
    assert_eq!(turns.ask(&english, at(16_000)), Asked::At(at(20_000)));
    turns.dropped(&english);
    assert_eq!(turns.ask(&english, at(20_000)), Asked::Now, "none went");
}

// ---- AC2 (R2, R3) ---------------------------------------------------------------

/// AC2: ten messages come into the chat that shows, one every 400 ms, and
/// the app marks it read as each comes. The count never goes up, and the
/// mock gets two reads: the first at once, the other nine as one when the
/// 5 s after the first end.
#[tokio::test(start_paused = true)]
async fn ten_messages_in_four_seconds_into_a_shown_chat_make_two_reads() {
    let h = Harness::new().await;
    let english = h.english();
    h.app.set_window(WindowState {
        visible: true,
        focused_chat: Some(english.clone()),
    });
    let start = Instant::now();
    let mut first = None;
    for n in 0..10 {
        h.message_comes(n).await;
        first.get_or_insert_with(Instant::now);
        h.mark_read(&english).await;
        assert_eq!(h.unread(&english).await, Some(0), "message {n}");
        assert_eq!(reads(&h.mock).len(), 1, "message {n}");
        let next = start + Duration::from_millis(400) * (n + 1);
        if n < 9 {
            h.advance(next - Instant::now()).await;
        }
    }
    let first = first.expect("the first mark");
    assert!(Instant::now() - start < Duration::from_secs(4), "over 4 s");
    let gap_end = first + GAP;
    h.advance(gap_end - Instant::now() - Duration::from_millis(1))
        .await;
    assert_eq!(reads(&h.mock).len(), 1, "not before the 5 s end");
    h.advance(Duration::from_millis(1)).await;
    let path = read_path(SESSION);
    assert_eq!(
        reads(&h.mock),
        [(path.clone(), Some(201)), (path, Some(201))]
    );
    h.advance(Duration::from_secs(10)).await;
    assert_eq!(reads(&h.mock).len(), 2, "nothing waits");
    assert_eq!(seens(&h.mock), []);
}

/// R3: a read that waits for its turn goes only if the setting is still on
/// when the turn comes.
#[tokio::test(start_paused = true)]
async fn a_waiting_read_goes_only_if_the_setting_is_still_on() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    h.mark_read(&english).await;
    assert_eq!(reads(&h.mock).len(), 1);
    h.set(SEND_READ_RECEIPTS, json!(false)).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "the setting went off meanwhile");
    assert_eq!(seens(&h.mock), []);
}

/// R3, R7: a read that waits for its turn goes only if the session is still
/// WORKING when the turn comes.
#[tokio::test(start_paused = true)]
async fn a_waiting_read_is_dropped_when_the_session_stops_meanwhile() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    h.mark_read(&english).await;
    h.set_status(SESSION, SessionStatus::Stopped).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "the session stopped meanwhile");
    assert_eq!(seens(&h.mock), []);
}

/// How the English chat leaves the user's view while its read waits.
#[derive(Debug, Clone, Copy)]
enum Leave {
    /// Another chat's thread shows.
    AnotherChat,
    /// The window is hidden.
    Hidden,
    /// The window loses the focus.
    Blurred,
}

/// R2, R3: a read that waits for its turn goes only if the chat still shows
/// in a visible window that has the focus when the turn comes: otherwise
/// `messages/read` would mark read what came meanwhile, which the user
/// never saw. What happens once the chat is back in view is
/// [`a_dropped_read_goes_once_the_chat_is_back_in_view`]'s.
async fn a_waiting_read_is_dropped_when(leave: Leave) {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    h.mark_read(&english).await;
    match leave {
        Leave::AnotherChat => h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true),
        Leave::Hidden => h.show(Some(&english), false),
        Leave::Blurred => h.app.set_window_focus(false),
    }
    h.message_comes(1).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "{leave:?}");
    // The counts go by what a visible window shows, focused or not (spec
    // M3-07, R2): in a blurred window the message doesn't count.
    let counted = u32::from(!matches!(leave, Leave::Blurred));
    assert_eq!(h.unread(&english).await, Some(counted), "{leave:?}");
}

#[tokio::test(start_paused = true)]
async fn a_waiting_read_is_dropped_when_another_chat_shows_meanwhile() {
    a_waiting_read_is_dropped_when(Leave::AnotherChat).await;
}

#[tokio::test(start_paused = true)]
async fn a_waiting_read_is_dropped_when_the_window_is_hidden_meanwhile() {
    a_waiting_read_is_dropped_when(Leave::Hidden).await;
}

#[tokio::test(start_paused = true)]
async fn a_waiting_read_is_dropped_when_the_window_is_blurred_meanwhile() {
    a_waiting_read_is_dropped_when(Leave::Blurred).await;
}

/// R2, R3: a read that waited and was dropped because its chat left the
/// user's view is owed: it goes, once, as soon as the chat is back in view,
/// with no new message and no new mark from the app. Only the core knows
/// that it was dropped (lead decision, review 3). It goes at once: the read
/// that didn't go started no gap.
async fn a_dropped_read_goes_once_the_chat_is_back_in_view(leave: Leave) {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    h.mark_read(&english).await;
    match leave {
        Leave::AnotherChat => h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true),
        Leave::Hidden => h.show(Some(&english), false),
        Leave::Blurred => h.app.set_window_focus(false),
    }
    h.settle().await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "{leave:?}: dropped");

    match leave {
        Leave::AnotherChat | Leave::Hidden => h.show(Some(&english), true),
        Leave::Blurred => h.app.set_window_focus(true),
    }
    h.settle().await;
    let path = read_path(SESSION);
    assert_eq!(
        reads(&h.mock),
        [(path.clone(), Some(201)), (path, Some(201))],
        "{leave:?}: back in view"
    );
    h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true);
    h.settle().await;
    h.show(Some(&english), true);
    h.settle().await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 2, "{leave:?}: once");
}

#[tokio::test(start_paused = true)]
async fn a_read_dropped_for_another_chat_goes_once_the_chat_shows_again() {
    a_dropped_read_goes_once_the_chat_is_back_in_view(Leave::AnotherChat).await;
}

#[tokio::test(start_paused = true)]
async fn a_read_dropped_for_a_hidden_window_goes_once_it_shows_again() {
    a_dropped_read_goes_once_the_chat_is_back_in_view(Leave::Hidden).await;
}

#[tokio::test(start_paused = true)]
async fn a_read_dropped_for_a_blurred_window_goes_once_it_has_the_focus_again() {
    a_dropped_read_goes_once_the_chat_is_back_in_view(Leave::Blurred).await;
}

/// R1, R7: an owed read still goes only with the setting on: turned off
/// meanwhile, nothing goes when the chat is back in view.
#[tokio::test(start_paused = true)]
async fn an_owed_read_goes_only_with_the_setting_on() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    h.mark_read(&english).await;
    h.show(None, true);
    h.settle().await;
    h.advance(GAP).await;
    h.set(SEND_READ_RECEIPTS, json!(false)).await;
    h.show(Some(&english), true);
    h.settle().await;
    assert_eq!(reads(&h.mock).len(), 1);
    assert_eq!(seens(&h.mock), []);
}

/// R3: a person's `@lid` chat and phone chat are one chat once the alias is
/// known: they share one turn, and the read goes to the phone chat.
#[tokio::test(start_paused = true)]
async fn a_persons_lid_and_phone_chats_share_one_turn() {
    let h = Harness::new().await;
    h.alias(LID_CHAT, ENGLISH_CHAT).await;
    let (english, lid) = (h.english(), h.chat(SESSION, LID_CHAT));
    h.show(Some(&lid), true);
    h.mark_read(&english).await;
    h.mark_read(&lid).await;
    assert_eq!(
        reads(&h.mock).len(),
        1,
        "the lid waits for the phone's turn"
    );
    h.advance(GAP).await;
    let path = read_path(SESSION);
    assert_eq!(
        reads(&h.mock),
        [(path.clone(), Some(201)), (path, Some(201))]
    );
}

// ---- AC3 (R1, R4) ---------------------------------------------------------------

/// AC3: with the setting off, marking the chat read clears its count and
/// sends nothing; "Mark as read on phone" sends exactly one read.
#[tokio::test(start_paused = true)]
async fn with_the_setting_off_the_count_clears_and_only_mark_on_phone_reads() {
    let h = Harness::new().await;
    let english = h.english();
    h.set(SEND_READ_RECEIPTS, json!(false)).await;
    h.set_unread(&english, 3).await;
    h.mark_read(&english).await;
    h.advance(GAP).await;
    assert_eq!(h.unread(&english).await, Some(0));
    assert_eq!(reads(&h.mock), []);
    assert_eq!(seens(&h.mock), []);

    let went = h.mark_on_phone(&english).await.expect("reads");
    assert!(went);
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock), [(read_path(SESSION), Some(201))]);
    assert_eq!(seens(&h.mock), []);
}

// ---- AC4 (R5) ---------------------------------------------------------------------

/// AC4: the mock answers `messages/read` with 501. The core sends `sendSeen`
/// with the session and chat, the registry learns it, and the later reads,
/// the app's and the user's, go straight to `sendSeen`.
#[tokio::test(start_paused = true)]
async fn after_a_501_for_messages_read_the_reads_go_to_send_seen() {
    let h = Harness::new().await;
    let english = h.english();
    h.mock
        .fault(READ_ROUTE, Fault::status(501).method("POST"))
        .expect("a fault");
    h.mark_read(&english).await;
    assert_eq!(reads(&h.mock), [(read_path(SESSION), Some(501))]);
    assert_eq!(seens(&h.mock), [(seen_body(SESSION), Some(201))]);
    let caps = spin("the caps", h.app.capabilities(h.key(SESSION)))
        .await
        .expect("reads")
        .expect("a session");
    let read = caps
        .iter()
        .find(|(action, _)| *action == Action::ReadMessages)
        .map(|(_, can)| can.clone());
    assert_eq!(read, Some(Capability::No(Reason::LearnedUnsupported)));

    h.advance(GAP).await;
    h.mark_read(&english).await;
    assert!(h.mark_on_phone(&english).await.expect("reads"));
    assert_eq!(reads(&h.mock).len(), 1, "never again");
    assert_eq!(seens(&h.mock).len(), 3);
}

/// R5: on a server whose version isn't known, a 404 from `messages/read`
/// falls back to `sendSeen` too, and once `sendSeen` answered, the registry
/// learns it: the route is missing (research apps §8.2, item 3).
#[tokio::test(start_paused = true)]
async fn after_a_404_for_messages_read_the_reads_go_to_send_seen() {
    let h = Harness::with(MockConfig {
        version: "latest".to_owned(),
        ..MockConfig::default()
    })
    .await;
    assert_eq!(h.can_read_messages().await, Some(Capability::Unknown));
    let english = h.english();
    h.mock
        .fault(READ_ROUTE, Fault::status(404).method("POST"))
        .expect("a fault");
    h.mark_read(&english).await;
    assert_eq!(reads(&h.mock), [(read_path(SESSION), Some(404))]);
    assert_eq!(seens(&h.mock), [(seen_body(SESSION), Some(201))]);

    assert_eq!(
        h.can_read_messages().await,
        Some(Capability::No(Reason::LearnedUnsupported))
    );
    h.advance(GAP).await;
    h.mark_read(&english).await;
    assert_eq!(reads(&h.mock).len(), 1, "never again");
    assert_eq!(seens(&h.mock).len(), 2);
}

/// R5 (lead decision, 2027-01-01, review 3): a 404 teaches the registry
/// only where the server's version isn't known. An unknown engine, or a
/// NOWEB session whose config isn't stored, make `can` Unknown too, with
/// the version known: there the 404 falls back for that read and teaches
/// nothing (and a failure the session's config may explain must not be
/// learned for the whole server: `Caps::learn`).
async fn a_404_teaches_nothing_with(engine: Engine, config: Option<&str>) {
    let h = Harness::new().await;
    h.set_facts(engine, config.map(str::to_owned)).await;
    assert_eq!(
        h.can_read_messages().await,
        Some(Capability::Unknown),
        "{engine:?}"
    );
    h.mock
        .fault(READ_ROUTE, Fault::status(404).method("POST"))
        .expect("a fault");
    h.mark_read(&h.english()).await;
    assert_eq!(seens(&h.mock).len(), 1, "{engine:?}: it fell back");
    assert_eq!(
        h.can_read_messages().await,
        Some(Capability::Unknown),
        "{engine:?}: nothing learned"
    );
}

#[tokio::test(start_paused = true)]
async fn a_404_teaches_nothing_where_only_the_engine_is_unknown() {
    a_404_teaches_nothing_with(Engine::Unknown, Some("{}")).await;
}

#[tokio::test(start_paused = true)]
async fn a_404_teaches_nothing_for_a_noweb_session_whose_config_isnt_stored() {
    a_404_teaches_nothing_with(Engine::Noweb, None).await;
}

/// R5 (lead decision, 2027-01-01): on a server whose version is known to
/// have `messages/read` (2025.4.2 and later), a 404 is about the chat, not
/// the route. That read falls back to `sendSeen`, and nothing is learned:
/// the next read asks `messages/read` again.
#[tokio::test(start_paused = true)]
async fn on_a_server_known_to_have_messages_read_a_404_teaches_nothing() {
    let h = Harness::new().await;
    assert_eq!(h.can_read_messages().await, Some(Capability::Yes));
    let english = h.english();
    h.mock
        .fault(READ_ROUTE, Fault::status(404).method("POST"))
        .expect("a fault");
    h.mark_read(&english).await;
    assert_eq!(reads(&h.mock), [(read_path(SESSION), Some(404))]);
    assert_eq!(seens(&h.mock), [(seen_body(SESSION), Some(201))]);
    assert_eq!(h.can_read_messages().await, Some(Capability::Yes));

    h.advance(GAP).await;
    h.mark_read(&english).await;
    assert_eq!(
        reads(&h.mock),
        [
            (read_path(SESSION), Some(404)),
            (read_path(SESSION), Some(201))
        ]
    );
    assert_eq!(seens(&h.mock).len(), 1);
}

/// R5: a 404 from `messages/read` and from `sendSeen` too says nothing about
/// the route: the session may be gone. Nothing is learned, and the next
/// read asks `messages/read` again.
#[tokio::test(start_paused = true)]
async fn a_404_from_both_calls_teaches_nothing() {
    let h = Harness::new().await;
    let english = h.english();
    h.mock
        .fault(READ_ROUTE, Fault::status(404).method("POST"))
        .expect("a fault");
    h.mock
        .fault("/api/sendSeen", Fault::status(404))
        .expect("a fault");
    h.mark_read(&english).await;
    assert_eq!(seens(&h.mock), [(seen_body(SESSION), Some(404))]);
    h.advance(GAP).await;
    h.mark_read(&english).await;
    assert_eq!(
        reads(&h.mock),
        [
            (read_path(SESSION), Some(404)),
            (read_path(SESSION), Some(201))
        ]
    );
}

// ---- AC5 (R6, R7) -----------------------------------------------------------------

/// AC5 (R7): no read goes for a session that isn't WORKING, for status
/// updates or for a channel, neither the app's nor the user's.
#[tokio::test(start_paused = true)]
async fn no_read_goes_for_a_stopped_session_a_status_or_a_channel() {
    let h = Harness::new().await;
    let stopped = h.chat(STOPPED_SESSION, ENGLISH_CHAT);
    let status = h.chat(SESSION, "status@broadcast");
    let channel = h.chat(SESSION, "120363000000000077@newsletter");
    for chat in [&stopped, &status, &channel] {
        h.mark_read(chat).await;
        assert!(
            !h.mark_on_phone(chat).await.expect("no error"),
            "{}",
            chat.chat_id
        );
    }
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock), []);
    assert_eq!(seens(&h.mock), []);
}

/// AC5 (R6): a read that fails leaves the count at 0, and isn't tried again
/// by itself; the next mark tries again.
#[tokio::test(start_paused = true)]
async fn a_failed_read_leaves_the_count_at_0_and_the_next_mark_tries_again() {
    let h = Harness::new().await;
    let english = h.english();
    h.set_unread(&english, 3).await;
    h.mock
        .fault(READ_ROUTE, Fault::status(500).method("POST"))
        .expect("a fault");
    h.mark_read(&english).await;
    assert_eq!(h.unread(&english).await, Some(0));
    assert_eq!(reads(&h.mock), [(read_path(SESSION), Some(500))]);
    h.advance(Duration::from_secs(60)).await;
    assert_eq!(reads(&h.mock).len(), 1, "no retry by itself");
    assert_eq!(seens(&h.mock), [], "a 500 is no reason for sendSeen");

    h.mark_read(&english).await;
    assert_eq!(
        reads(&h.mock),
        [
            (read_path(SESSION), Some(500)),
            (read_path(SESSION), Some(201))
        ]
    );
    assert_eq!(h.unread(&english).await, Some(0));
}

/// R4 and R6: "Mark as read on phone" returns what failed.
#[tokio::test(start_paused = true)]
async fn mark_on_phone_returns_its_failure() {
    let h = Harness::new().await;
    h.mock
        .fault(READ_ROUTE, Fault::status(500).method("POST"))
        .expect("a fault");
    let failed = h.mark_on_phone(&h.english()).await;
    assert!(
        matches!(
            failed,
            Err(InboxError::Remote(RemoteError::Api(ApiError::Server {
                status: 500,
                ..
            })))
        ),
        "{failed:?}"
    );
}
