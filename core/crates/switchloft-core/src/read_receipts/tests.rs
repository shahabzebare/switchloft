//! Read receipts against `waha-mock`, a real `store.db` and the running
//! core (spec M3-18, AC2 to AC5), and the turns of a chat's reads on their
//! own (R3).
//!
//! The clock is tokio's. It runs while the core starts, connects and makes
//! its first sync, then [`Harness::new`] pauses it: from then on only
//! `advance` moves it, by amounts that don't depend on the computer's
//! speed. A message that comes moves it past ingest's batch window, once
//! ingest has the message ([`Harness::ingested`]). Whenever a test waits, it
//! keeps the runtime busy ([`spin`]), so the paused clock never jumps to
//! the next timer by itself while a request is on its way, as in the
//! presence policy's tests. Nothing sleeps.
//!
//! The clock is paused at no particular point of tokio's 1 ms timer tick, so
//! a timer fires up to 1 ms after its deadline ([`TICK`]).

use std::future::{Future, poll_fn};
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::Poll;

use serde_json::{Value, json};
use switchloft_store::repo::messages::MessagePk;
use switchloft_store::repo::{aliases, chats, messages, servers, sessions, sync_state};
use tokio::sync::mpsc;
use waha_mock::seed::{
    ARABIC_CHAT, ENGLISH_CHAT, LID_CHAT, ME, SESSION, STOPPED_SESSION, UNKNOWN_LID,
};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer};
use waha_types::{Engine, MessageId, ServerId, SessionKey};

use super::*;
use std::sync::OnceLock;

use crate::app::{App, Keys, WindowState};
use crate::caps::Reason;
use crate::events::UiEvent;
use crate::inbox::InboxError;
use crate::servers::{AddServer, ServerState};
use crate::sync::ingest::WINDOW;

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

/// Tokio's timer tick: a timer fires on the first tick at or after its
/// deadline, and the paused clock is at no particular point of a tick.
const TICK: Duration = Duration::from_millis(1);

/// The most batch windows one message may take in ingest.
const MAX_WINDOWS: usize = 4;

/// The UI's side of the events: read, so the channel never fills.
/// Notes the id of each message the UI hears of, as the core sends them
/// after its own watchers heard of them.
fn listen(mut events: mpsc::Receiver<UiEvent>) -> Arc<Mutex<HashSet<String>>> {
    let heard = Arc::new(Mutex::new(HashSet::new()));
    let noted = Arc::clone(&heard);
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            if let UiEvent::MessagesUpsert { messages } = event {
                lock(&noted).extend(messages.iter().map(|row| row.message.id.canonical_string()));
            }
        }
    });
    heard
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
    /// The ids of the messages the UI heard of.
    heard: Arc<Mutex<HashSet<String>>>,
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
        let heard = listen(events);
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
            heard,
            _dir: dir,
        };
        // The first sync is over, on the running clock: its row is there,
        // so messages from the socket count (spec M3-07b), and it stored the
        // English chat.
        let english = harness.english();
        let key = harness.key(SESSION);
        spin("the first sync", async {
            loop {
                let key = key.clone();
                let synced = harness
                    .app
                    .store()
                    .read(move |conn| sync_state::get(conn, &key))
                    .await
                    .expect("reads");
                if synced.is_some() && harness.unread(&english).await.is_some() {
                    return;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        tokio::time::pause();
        harness
    }

    /// [`spin`] until `done` holds. Each time ingest took one more item from
    /// its queue since `seen`, the paused clock moves past that item's batch
    /// window: [`WINDOW`] and a [`TICK`]. Ingest starts the window as it
    /// takes the item, before anything else runs on this runtime, so the
    /// move always ends it. A message moves the clock by one window, at most
    /// [`MAX_WINDOWS`], whatever the computer's speed.
    async fn ingested(&self, what: &str, mut seen: usize, mut done: impl AsyncFnMut() -> bool) {
        let ingest = self.app.ingest();
        let mut windows = 0;
        spin(what, async {
            while !done().await {
                let received = ingest.received();
                if received > seen {
                    seen = received;
                    windows += 1;
                    assert!(
                        windows <= MAX_WINDOWS,
                        "{what}: more than {MAX_WINDOWS} batch windows"
                    );
                    tokio::time::advance(WINDOW + TICK).await;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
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

    /// The chat's last message, by row id and time, as the store has it.
    async fn last(&self, chat: &ChatRef) -> (Option<MessagePk>, i64) {
        let ChatRef { session, chat_id } = chat.clone();
        let row = self
            .app
            .store()
            .read(move |conn| chats::get(conn, &session, &chat_id))
            .await
            .expect("reads")
            .expect("stored");
        (row.chat.last_msg_pk, row.chat.last_ts)
    }

    /// Lets what the last change of the window set off finish.
    async fn settle(&self) {
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
        until("the reads are done", || self.app.receipts().is_idle()).await;
    }

    /// Waits until the mock got `count` reads: the watch for owed reads
    /// hears of the window on its own.
    async fn until_reads(&self, count: usize) {
        until("the reads", || reads(&self.mock).len() >= count).await;
        self.settle().await;
    }

    /// Waits until nothing is owed and the watch for owed reads ended.
    async fn until_nothing_owed(&self) {
        let receipts = self.app.receipts();
        until("nothing owed", || {
            receipts.owed() == 0 && !receipts.is_watching()
        })
        .await;
        self.settle().await;
    }

    /// Shows `chat`, marks it, a message comes, and it is marked again: the
    /// second read waits for the gap's end.
    async fn read_then_wait(&self, chat: &ChatRef) {
        self.show(Some(chat), true);
        self.mark_read(chat).await;
        self.message_comes(100).await;
        self.mark_read(chat).await;
    }

    /// [`Harness::read_then_wait`] for the English chat, then another chat
    /// shows, and the gap ends: the read that waited is owed.
    async fn owe_english(&self) {
        self.read_then_wait(&self.english()).await;
        self.show(Some(&self.chat(SESSION, ARABIC_CHAT)), true);
        self.advance(GAP).await;
        assert_eq!(
            reads(&self.mock).len(),
            1,
            "the read that waited was dropped"
        );
        assert_eq!(self.app.receipts().owed(), 1);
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
    /// brings it, and once the core stored it ([`Harness::ingested`]).
    async fn message_comes(&self, n: u32) {
        self.message_in(ENGLISH_CHAT, n).await;
    }

    /// A message from the other person in the chat `chat`, as the socket
    /// brings it, and once the core stored it ([`Harness::ingested`]).
    async fn message_in(&self, chat: &str, n: u32) {
        let ts = self.mock.now_ms() / 1000 + i64::from(n);
        self.message_at(chat, n, ts).await;
    }

    /// [`Harness::message_in`], sent at `ts`, in Unix seconds.
    async fn message_at(&self, chat: &str, n: u32, ts: i64) {
        self.emit_message(chat, n, ts, false).await;
    }

    /// A message the account sent in the chat `chat`, as the socket brings
    /// it (from another device), and once the core stored it.
    async fn own_message_in(&self, chat: &str, n: u32) {
        let ts = self.mock.now_ms() / 1000 + i64::from(n);
        self.emit_message(chat, n, ts, true).await;
    }

    /// A message in `chat` sent at `ts`, by the account when `from_me`,
    /// else by the other side, once the core stored it
    /// ([`Harness::ingested`]).
    async fn emit_message(&self, chat: &str, n: u32, ts: i64, from_me: bool) {
        let seen = self.app.ingest().received();
        let bare = format!("3EB0READ{n:04}");
        let (from, to) = if from_me { (ME, chat) } else { (chat, ME) };
        let payload = json!({
            "id": format!("{from_me}_{chat}_{bare}"),
            "timestamp": ts,
            "from": from, "fromMe": from_me, "to": to,
            "body": format!("message {n}"), "hasMedia": false, "_data": {},
        });
        self.mock
            .emit(SESSION, "message.any", payload)
            .expect("emits");
        let id = MessageId::parse(&format!("{from_me}_{chat}_{bare}")).expect("an id");
        let key = self.key(SESSION);
        // Stored, and told to the UI, as the app hears of it: the core's
        // own watchers heard of it before that.
        let id = id.canonical_string();
        self.ingested("the message is stored", seen, async || {
            lock(&self.heard).contains(&id) && {
                let (key, id) = (key.clone(), MessageId::parse(&id).expect("an id"));
                let stored = self
                    .app
                    .store()
                    .read(move |conn| messages::get(conn, &key, &id))
                    .await
                    .expect("reads");
                stored.is_some()
            }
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
    turns.stored(&english);
    assert_eq!(turns.ask(&english, at(1_000)), Asked::At(at(5_000)));
    assert_eq!(turns.ask(&english, at(4_900)), Asked::Joined);
    assert_eq!(turns.ask(&other, at(4_900)), Asked::Now, "its own turns");
    turns.went(&english, at(5_000));
    turns.stored(&english);
    assert_eq!(turns.ask(&english, at(9_999)), Asked::At(at(10_000)));
    turns.went(&english, at(10_000));
    assert_eq!(turns.ask(&english, at(15_000)), Asked::Now, "a gap later");
    assert_eq!(
        turns.chats.len(),
        1,
        "a chat read a gap ago is forgotten: {:?}",
        turns.chats
    );
    turns.stored(&english);
    assert_eq!(turns.ask(&english, at(16_000)), Asked::At(at(20_000)));
    turns.dropped(&english);
    assert_eq!(turns.ask(&english, at(20_000)), Asked::Now, "none went");
}

/// R3, R6 (reviews 4 and 5): a read asked in the gap after one went asks
/// nothing while that read covers the chat: it is on its way or succeeded,
/// and no message from the other side was stored since. A message stored,
/// or the read failing, ends that, and the gap's rules hold.
#[test]
fn a_read_asked_while_the_last_one_covers_the_chat_is_covered() {
    let english = ChatRef {
        session: SessionKey {
            server: ServerId::new(),
            name: SESSION.to_owned(),
        },
        chat_id: ChatId::parse(ENGLISH_CHAT).expect("a chat id"),
    };
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut turns = Turns::default();

    assert_eq!(turns.ask(&english, at(0)), Asked::Now);
    assert_eq!(turns.ask(&english, at(100)), Asked::Covered);
    assert_eq!(turns.ask(&english, at(4_000)), Asked::Covered);
    turns.stored(&english);
    assert_eq!(turns.ask(&english, at(4_100)), Asked::At(at(5_000)));

    let mut turns = Turns::default();
    assert_eq!(turns.ask(&english, at(0)), Asked::Now);
    turns.failed(&english);
    assert_eq!(turns.ask(&english, at(100)), Asked::At(at(5_000)), "failed");
    turns.went(&english, at(5_000));
    assert_eq!(turns.ask(&english, at(5_100)), Asked::Covered);
}

// ---- AC2 (R2, R3) ---------------------------------------------------------------

/// AC2: ten messages come into the chat that shows, one every 400 ms, and
/// the app marks it read as each comes. The count never goes up, and the
/// mock gets two reads: the first at once, the other nine as one when the
/// 5 s after the first end.
#[tokio::test]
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
    h.advance(gap_end - Instant::now() - TICK).await;
    assert_eq!(reads(&h.mock).len(), 1, "not before the 5 s end");
    // At the end, within tokio's timer tick.
    h.advance(TICK * 2).await;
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
#[tokio::test]
async fn a_waiting_read_goes_only_if_the_setting_is_still_on() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    // A new message, so the second mark isn't covered by the first read.
    h.message_comes(100).await;
    h.mark_read(&english).await;
    assert_eq!(reads(&h.mock).len(), 1);
    h.set(SEND_READ_RECEIPTS, json!(false)).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "the setting went off meanwhile");
    assert_eq!(seens(&h.mock), []);
}

/// R3, R7: a read that waits for its turn goes only if the session is still
/// WORKING when the turn comes.
#[tokio::test]
async fn a_waiting_read_is_dropped_when_the_session_stops_meanwhile() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    // A new message, so the second mark isn't covered by the first read.
    h.message_comes(100).await;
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
    // A new message, so the second mark isn't covered by the first read.
    h.message_comes(100).await;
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

#[tokio::test]
async fn a_waiting_read_is_dropped_when_another_chat_shows_meanwhile() {
    a_waiting_read_is_dropped_when(Leave::AnotherChat).await;
}

#[tokio::test]
async fn a_waiting_read_is_dropped_when_the_window_is_hidden_meanwhile() {
    a_waiting_read_is_dropped_when(Leave::Hidden).await;
}

#[tokio::test]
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
    // A new message, so the second mark isn't covered by the first read.
    h.message_comes(100).await;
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
    h.until_reads(2).await;
    let path = read_path(SESSION);
    assert_eq!(
        reads(&h.mock),
        [(path.clone(), Some(201)), (path, Some(201))],
        "{leave:?}: back in view"
    );
    h.until_nothing_owed().await;
    h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true);
    h.show(Some(&english), true);
    h.settle().await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 2, "{leave:?}: once");
}

#[tokio::test]
async fn a_read_dropped_for_another_chat_goes_once_the_chat_shows_again() {
    a_dropped_read_goes_once_the_chat_is_back_in_view(Leave::AnotherChat).await;
}

#[tokio::test]
async fn a_read_dropped_for_a_hidden_window_goes_once_it_shows_again() {
    a_dropped_read_goes_once_the_chat_is_back_in_view(Leave::Hidden).await;
}

#[tokio::test]
async fn a_read_dropped_for_a_blurred_window_goes_once_it_has_the_focus_again() {
    a_dropped_read_goes_once_the_chat_is_back_in_view(Leave::Blurred).await;
}

/// R1, review 4 (L4): owed reads are forgotten when the user turns read
/// receipts off; back in view, nothing goes, also once they are on again.
#[tokio::test]
async fn turning_read_receipts_off_forgets_the_owed_reads() {
    let h = Harness::new().await;
    h.owe_english().await;
    h.set(SEND_READ_RECEIPTS, json!(false)).await;
    assert_eq!(h.app.receipts().owed(), 0);
    h.set(SEND_READ_RECEIPTS, json!(true)).await;
    h.show(Some(&h.english()), true);
    h.until_nothing_owed().await;
    assert_eq!(reads(&h.mock).len(), 1);
    assert_eq!(seens(&h.mock), []);
}

/// Review 4 (L4): the owed reads of a session the UI hears was removed are
/// forgotten; another session's stay.
#[tokio::test]
async fn a_removed_sessions_owed_reads_are_forgotten() {
    let h = Harness::new().await;
    h.owe_english().await;
    let slot = Arc::new(OnceLock::new());
    let _ = slot.set(h.app.receipts().downgrade());
    let watcher = watcher(slot);
    watcher(&UiEvent::SessionRemoved {
        session: h.key(STOPPED_SESSION),
    });
    assert_eq!(h.app.receipts().owed(), 1, "another session's");
    watcher(&UiEvent::SessionRemoved {
        session: h.key(SESSION),
    });
    assert_eq!(h.app.receipts().owed(), 0);
}

/// Review 4 (critical): the bridge tells the window's focus synchronously,
/// on the Dart thread, outside the core's runtime. Told there, nothing
/// panics, and the owed read goes: the core's own task watches the window.
#[tokio::test]
async fn a_focus_told_off_the_runtime_sends_the_owed_read_without_a_panic() {
    let h = Harness::new().await;
    let off_the_runtime = |focused: bool| {
        std::thread::scope(|scope| {
            scope
                .spawn(|| h.app.set_window_focus(focused))
                .join()
                .expect("no panic off the runtime");
        });
    };
    h.read_then_wait(&h.english()).await;
    off_the_runtime(false);
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "dropped while blurred");
    off_the_runtime(true);
    h.until_reads(2).await;
    let shown = WindowState {
        visible: true,
        focused_chat: Some(h.english()),
    };
    std::thread::scope(|scope| {
        scope
            .spawn(|| h.app.set_window(shown))
            .join()
            .expect("no panic off the runtime");
    });
}

/// Review 4 (medium): coming back to a chat whose read is owed, after new
/// messages came, the owed read and the app's mark make one read, not a
/// second 5 s later: the app's mark finds nothing new since the owed read.
#[tokio::test]
async fn coming_back_to_a_chat_with_new_messages_makes_one_read() {
    let h = Harness::new().await;
    h.owe_english().await;
    h.message_comes(101).await;
    let english = h.english();
    h.show(Some(&english), true);
    h.mark_read(&english).await;
    h.until_reads(2).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 2);
    assert_eq!(h.unread(&english).await, Some(0));
}

/// Review 4 (L3): an owed read is kept under the chat's id as the store
/// keeps it when the read is dropped, so an alias learned during the gap
/// doesn't strand it.
#[tokio::test]
async fn an_owed_read_survives_an_alias_learned_in_the_gap() {
    let h = Harness::new().await;
    // A LID the mock can't pair: the core files it under itself.
    let lid = h.chat(SESSION, UNKNOWN_LID);
    h.show(Some(&lid), true);
    h.message_in(UNKNOWN_LID, 99).await;
    h.mark_read(&lid).await;
    h.message_in(UNKNOWN_LID, 100).await;
    h.mark_read(&lid).await;
    h.alias(UNKNOWN_LID, ENGLISH_CHAT).await;
    h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true);
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1, "dropped");
    h.show(Some(&h.english()), true);
    h.until_reads(2).await;
    assert_eq!(reads(&h.mock)[1].0, read_path(SESSION), "the phone chat");
}

/// Review 4 (reviewer L1 of review 3): the chat comes back in view while
/// its read that waited looks at the store, after it found it out of view
/// and before it is owed. Nothing else changes the window after that, and
/// the read still goes.
#[tokio::test]
async fn a_chat_back_in_view_while_its_dropped_read_looked_gets_it() {
    let h = Harness::new().await;
    let english = h.english();
    h.read_then_wait(&english).await;
    h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true);
    let (reached, release) = h.app.receipts().hold();
    tokio::time::advance(GAP).await;
    spin("the read looked", reached).await.expect("held");
    h.show(Some(&english), true);
    release.notify_one();
    h.until_reads(2).await;
    h.until_nothing_owed().await;
}

/// Review 4 (L7): a read that woke before the app went, and looks at the
/// store while it goes, sends nothing after it, and starts nothing.
#[tokio::test]
async fn nothing_goes_after_the_app_is_gone() {
    let h = Harness::new().await;
    h.read_then_wait(&h.english()).await;
    let counts = h.app.receipts().counts();
    let (reached, release) = h.app.receipts().hold();
    tokio::time::advance(GAP).await;
    spin("the read looked", reached).await.expect("held");
    let (sent, _) = counts();
    let Harness {
        app, mock, _dir, ..
    } = h;
    drop(app);
    release.notify_one();
    until("the read ended", || counts().1 == 0).await;
    assert_eq!(counts().0, sent, "nothing sent after the app went");
    assert_eq!(reads(&mock).len(), 1);
}

/// R3: a person's `@lid` chat and phone chat are one chat once the alias is
/// known: they share one turn, and the read goes to the phone chat.
#[tokio::test]
async fn a_persons_lid_and_phone_chats_share_one_turn() {
    let h = Harness::new().await;
    h.alias(LID_CHAT, ENGLISH_CHAT).await;
    let (english, lid) = (h.english(), h.chat(SESSION, LID_CHAT));
    h.show(Some(&lid), true);
    h.mark_read(&english).await;
    h.message_comes(100).await;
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
#[tokio::test]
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
#[tokio::test]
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
#[tokio::test]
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

#[tokio::test]
async fn a_404_teaches_nothing_where_only_the_engine_is_unknown() {
    a_404_teaches_nothing_with(Engine::Unknown, Some("{}")).await;
}

#[tokio::test]
async fn a_404_teaches_nothing_for_a_noweb_session_whose_config_isnt_stored() {
    a_404_teaches_nothing_with(Engine::Noweb, None).await;
}

/// R5 (lead decision, 2027-01-01): on a server whose version is known to
/// have `messages/read` (2025.4.2 and later), a 404 is about the chat, not
/// the route. That read falls back to `sendSeen`, and nothing is learned:
/// the next read asks `messages/read` again.
#[tokio::test]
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
#[tokio::test]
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
#[tokio::test]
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
#[tokio::test]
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
#[tokio::test]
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

// ---- Review 5 ---------------------------------------------------------------------

/// R6 (review 5, H1): a read that failed covered nothing: a mark in its gap,
/// with no new message, waits for the gap's end and tries again.
#[tokio::test]
async fn a_failed_read_is_tried_again_by_a_mark_in_its_gap() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    // The chat's last message is known.
    h.message_comes(1).await;
    assert!(h.last(&english).await.0.is_some());
    h.mock
        .fault(READ_ROUTE, Fault::status(500).method("POST"))
        .expect("a fault");
    h.mark_read(&english).await;
    h.advance(Duration::from_secs(1)).await;
    h.mark_read(&english).await;
    h.advance(GAP).await;
    let path = read_path(SESSION);
    assert_eq!(
        reads(&h.mock),
        [(path.clone(), Some(500)), (path, Some(201))]
    );
}

/// R3 (review 5, H1): a message stored after the read went is read, also
/// when it sorts before the chat's last message (it was sent earlier, and
/// came late), so the chat's last message doesn't change.
#[tokio::test]
async fn a_message_sorting_before_the_last_still_gets_its_read() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.message_comes(1).await;
    h.mark_read(&english).await;
    let (last, last_ts) = h.last(&english).await;
    assert!(last.is_some(), "the chat's last message is known");
    h.message_at(ENGLISH_CHAT, 200, last_ts - 3_600).await;
    assert_eq!(h.last(&english).await.0, last, "it sorts before the last");
    h.mark_read(&english).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 2);
}

/// Review 5 (L1): the chat flickers out of view while the look at its owed
/// read checks the view, and is back in view before the watch looks again:
/// the read still goes, with no other change of the window.
#[tokio::test]
async fn a_chat_that_flickers_out_of_view_during_a_look_still_gets_its_read() {
    let h = Harness::new().await;
    h.owe_english().await;
    let receipts = h.app.receipts();
    let (before, go_on) = receipts.hold_look();
    let (after, go_on_after) = receipts.hold_look();
    h.show(Some(&h.english()), true);
    spin("the look", before).await.expect("held");
    h.app.set_window_focus(false);
    go_on.notify_one();
    spin("the look", after).await.expect("held");
    h.app.set_window_focus(true);
    go_on_after.notify_one();
    h.until_reads(2).await;
}

/// Review 5 (L2): the read is owed under a LID chat, and the LID is filed
/// under the phone chat after that: the read still goes once the chat shows.
#[tokio::test]
async fn an_alias_learned_after_a_read_is_owed_does_not_strand_it() {
    let h = Harness::new().await;
    let lid = h.chat(SESSION, UNKNOWN_LID);
    h.show(Some(&lid), true);
    h.message_in(UNKNOWN_LID, 99).await;
    h.mark_read(&lid).await;
    h.message_in(UNKNOWN_LID, 100).await;
    h.mark_read(&lid).await;
    h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true);
    h.advance(GAP).await;
    assert_eq!(h.app.receipts().owed(), 1, "owed under the LID");
    h.alias(UNKNOWN_LID, ENGLISH_CHAT).await;
    h.show(Some(&h.english()), true);
    h.until_reads(2).await;
    assert_eq!(reads(&h.mock)[1].0, read_path(SESSION), "the phone chat");
}

/// Review 5 (L3): the read that waited goes for the phone chat, once the
/// LID it was asked for is filed under it: the turn is the phone chat's, so
/// a mark of it in the gap waits.
#[tokio::test]
async fn a_read_that_went_after_an_alias_was_learned_holds_the_phone_chats_turn() {
    let h = Harness::new().await;
    let lid = h.chat(SESSION, UNKNOWN_LID);
    h.show(Some(&lid), true);
    h.message_in(UNKNOWN_LID, 99).await;
    h.mark_read(&lid).await;
    h.message_in(UNKNOWN_LID, 100).await;
    h.mark_read(&lid).await;
    h.alias(UNKNOWN_LID, ENGLISH_CHAT).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 2);
    assert_eq!(reads(&h.mock)[1].0, read_path(SESSION), "the phone chat");
    h.message_comes(101).await;
    h.mark_read(&h.english()).await;
    assert_eq!(
        reads(&h.mock).len(),
        2,
        "within the gap of the read that went"
    );
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 3);
}

/// Review 5 (L4): a session deleted on the server is removed at the next
/// connect, and the running core forgets what it owed the session.
#[tokio::test]
async fn a_session_deleted_on_the_server_forgets_its_owed_reads() {
    let h = Harness::new().await;
    h.owe_english().await;
    h.mock.remove_session(SESSION).expect("removes");
    let reconnected = spin("the reconnect", h.app.servers().connect_all()).await;
    reconnected.expect("reconnects");
    let receipts = h.app.receipts();
    // The new socket's connect and first calls take real time: the clock
    // runs meanwhile, as while the harness started.
    tokio::time::resume();
    until("the session is removed", || receipts.owed() == 0).await;
    tokio::time::pause();
}

// ---- Review 6 ---------------------------------------------------------------------

/// Moves the paused clock to `at`, then waits until every read this let go
/// is answered.
async fn advance_to(h: &Harness, at: Instant) {
    h.advance(at.saturating_duration_since(Instant::now()))
        .await;
}

/// A read of the LID chat waits for its turn at `t0 + 5 s`; the LID is then
/// filed under the phone chat, and at `t0 + 1 s` a message comes into the
/// phone chat, which is marked read at once. Returns `t0`.
async fn lid_waits_then_phone_read(h: &Harness) -> Instant {
    let lid = h.chat(SESSION, UNKNOWN_LID);
    h.show(Some(&lid), true);
    h.message_in(UNKNOWN_LID, 99).await;
    let t0 = Instant::now();
    h.mark_read(&lid).await;
    h.message_in(UNKNOWN_LID, 100).await;
    h.mark_read(&lid).await;
    h.alias(UNKNOWN_LID, ENGLISH_CHAT).await;
    advance_to(h, t0 + Duration::from_secs(1)).await;
    h.message_comes(101).await;
    h.mark_read(&h.english()).await;
    assert_eq!(reads(&h.mock).len(), 2, "the LID's read, then the phone's");
    t0
}

/// R3 (review 6, M): the LID's read that waited goes for the phone chat,
/// whose own read went at `t0 + 1 s` and covers it: it asks for the phone
/// chat's turn, and nothing goes.
#[tokio::test]
async fn a_lid_read_that_waited_is_covered_by_the_phone_chats_read() {
    let h = Harness::new().await;
    let t0 = lid_waits_then_phone_read(&h).await;
    // Past the LID's turn, inside the phone chat's gap: one jump past both
    // would have the read that woke ask after the phone chat's gap ended.
    advance_to(&h, t0 + Duration::from_millis(5_500)).await;
    assert_eq!(reads(&h.mock).len(), 2, "the phone read covers the LID's");
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 2);
}

/// R3 (review 6, M a): the phone chat's own read waits for its turn at
/// `t0 + 6 s`. The LID's read that woke at `t0 + 5 s` joins it rather than
/// going inside the phone chat's gap: one read goes, at `t0 + 6 s`.
#[tokio::test]
async fn a_lid_read_that_waited_joins_the_phone_chats_waiting_read() {
    let h = Harness::new().await;
    let t0 = lid_waits_then_phone_read(&h).await;
    h.message_comes(102).await;
    h.mark_read(&h.english()).await;
    advance_to(&h, t0 + Duration::from_millis(5_500)).await;
    assert_eq!(
        reads(&h.mock).len(),
        2,
        "nothing inside the phone chat's gap"
    );
    advance_to(&h, t0 + Duration::from_secs(7)).await;
    assert_eq!(
        reads(&h.mock).len(),
        3,
        "the phone chat's read, at its turn"
    );
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 3);
}

/// R3 (review 6, M c): the LID's read that woke at `t0 + 5 s` is owed, the
/// chat out of view, while the phone chat's own read waits for `t0 + 6 s`.
/// Back in view at `t0 + 5.5 s`, the owed read joins the waiting one: one
/// read goes, at `t0 + 6 s`, not one at once and another in its gap.
#[tokio::test]
async fn an_owed_lid_read_joins_the_phone_chats_waiting_read() {
    let h = Harness::new().await;
    let t0 = lid_waits_then_phone_read(&h).await;
    h.message_comes(102).await;
    h.mark_read(&h.english()).await;
    h.show(Some(&h.chat(SESSION, ARABIC_CHAT)), true);
    advance_to(&h, t0 + Duration::from_millis(5_500)).await;
    assert_eq!(h.app.receipts().owed(), 1, "the LID's read is owed");
    h.show(Some(&h.english()), true);
    h.until_nothing_owed().await;
    assert_eq!(
        reads(&h.mock).len(),
        2,
        "nothing inside the phone chat's gap"
    );
    advance_to(&h, t0 + Duration::from_secs(7)).await;
    assert_eq!(
        reads(&h.mock).len(),
        3,
        "the phone chat's read, at its turn"
    );
}

/// R3 (review 6, L): the account's own message, sent from another device
/// and stored in the gap, leaves the last read covering the chat: a mark
/// then asks nothing.
#[tokio::test]
async fn the_accounts_own_message_leaves_the_last_read_covering_the_chat() {
    let h = Harness::new().await;
    let english = h.english();
    h.show(Some(&english), true);
    h.message_comes(1).await;
    h.mark_read(&english).await;
    h.own_message_in(ENGLISH_CHAT, 2).await;
    h.mark_read(&english).await;
    h.advance(GAP).await;
    assert_eq!(reads(&h.mock).len(), 1);
}
