//! The presence policy against two `waha-mock` servers, a real `store.db` and
//! keys in memory (spec M3-19, AC1 to AC5).
//!
//! The clock is tokio's, paused from the start: only `advance` moves it.
//! Whenever the test waits, also while it sets up, it keeps the runtime busy
//! ([`spin`]), so the paused clock never jumps to the next timer by itself
//! while a request is on its way. Paused from the start, every instant falls
//! on tokio's 1 ms timer tick, so a deadline 60 s away fires after exactly
//! 60 s of `advance`. Nothing sleeps.

use std::future::{Future, poll_fn};
use std::io;
use std::path::PathBuf;
use std::pin::pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use serde_json::{Value, json};
use switchloft_store::STORE_FILE_NAME;
use tokio::sync::mpsc;
use tracing_subscriber::fmt::MakeWriter;
use waha_api::NetworkKind;
use waha_mock::seed::{ENGLISH_CHAT, SESSION, STOPPED_SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer, Scenario};
use waha_types::{ChatId, ServerId, StatusData};

use super::*;
use crate::app::{App, Keys};
use crate::events::UiEvent;
use crate::servers::{AddServer, ServerState};
use crate::sessions::SessionAction;

/// Upper bound, in real time, for one wait, so a bug fails the test instead
/// of hanging it.
const WAIT: Duration = Duration::from_secs(10);

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-presence-{}-{}",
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

/// Moves the paused clock forward, then lets everything that this sets off
/// finish.
async fn advance(app: &App, by: Duration) {
    tokio::time::advance(by).await;
    settle(app).await;
}

/// Lets the tasks that a timer or a call woke run, then waits until the
/// policy has decided and its calls are answered.
async fn settle(app: &App) {
    for _ in 0..32 {
        tokio::task::yield_now().await;
    }
    until("the policy is idle", || !app.presence().is_busy()).await;
}

/// One presence call the mock got: the session, the body and the status.
type Call = (String, Value, Option<u16>);

/// Every presence call the mock got, oldest first.
fn calls(mock: &MockHandle) -> Vec<Call> {
    mock.requests()
        .into_iter()
        .filter(|request| request.method == "POST")
        .filter_map(|request| {
            let rest = request.path.strip_prefix("/api/")?;
            let session = rest.strip_suffix("/presence")?;
            Some((session.to_owned(), request.body?, request.status))
        })
        .collect()
}

fn offline(session: &str) -> Call {
    (
        session.to_owned(),
        json!({ "presence": "offline" }),
        Some(201),
    )
}

fn online(session: &str) -> Call {
    (
        session.to_owned(),
        json!({ "presence": "online" }),
        Some(201),
    )
}

fn chat(id: &str) -> ChatId {
    ChatId::parse(id).expect("a chat id")
}

/// The core with two servers. Each has the mock's seeded sessions: `default`
/// is WORKING and `sales` is STOPPED.
struct Harness {
    app: App,
    mocks: [MockHandle; 2],
    servers: [ServerId; 2],
    _dir: TempDir,
}

impl Harness {
    /// The core and its servers, connected. The test's clock must be paused
    /// from its start.
    async fn new() -> Self {
        let dir = TempDir::new();
        let started = spin("the core starts", App::start(&dir.0, Keys::in_memory())).await;
        let (app, events) = started.expect("starts");
        drain(events);
        let mocks = [spin("a mock", mock()).await, spin("a mock", mock()).await];
        let mut servers = Vec::new();
        for mock in &mocks {
            let add = AddServer::new(
                "req-1".to_owned(),
                None,
                mock.base_url().to_owned(),
                DEFAULT_API_KEY.to_owned(),
                None,
            );
            let added = spin("the add", app.servers().add(add, |_, _| {})).await;
            servers.push(added.expect("adds").id);
        }
        let servers: [ServerId; 2] = servers.try_into().expect("two servers");
        for server in servers {
            let connected = || app.servers().state(server) == Some(ServerState::Connected);
            until("the socket", connected).await;
        }
        // The minute starts now.
        app.set_window_focus(true);
        let harness = Self {
            app,
            mocks,
            servers,
            _dir: dir,
        };
        settle(&harness.app).await;
        harness
    }

    /// Blurs the window and waits the minute: each WORKING session gets its
    /// offline.
    async fn go_idle(&self) {
        let before = self.mocks.each_ref().map(|mock| calls(mock).len());
        self.app.set_window_focus(false);
        advance(&self.app, IDLE).await;
        let [first, second] = &self.mocks;
        until("an offline for each WORKING session", || {
            calls(first).len() > before[0] && calls(second).len() > before[1]
        })
        .await;
        settle(&self.app).await;
    }

    /// Waits until the socket of the server at `index` is open again, and
    /// the server has answered the resync that follows, after a jump of the
    /// paused clock longer than the socket's idle timeout (20 s): the socket
    /// heard nothing for that long, so it drops, and opens again after a
    /// pause. The clock moves on in steps of 100 ms meanwhile. Only call it
    /// while the app is idle, when the policy has no deadline.
    async fn reconnect(&self, index: usize) {
        let (server, mock) = (self.servers[index], &self.mocks[index]);
        let sockets = || mock.requests().iter().filter(|r| r.path == "/ws").count();
        let before = sockets();
        // The list after the new socket's upgrade has its answer.
        let resynced = || {
            let requests = mock.requests();
            let upgrades = requests.iter().filter(|r| r.path == "/ws").count();
            let last = requests.iter().rposition(|r| r.path == "/ws");
            let after = last.map_or(&requests[..0], |last| &requests[last..]);
            upgrades > before
                && after
                    .iter()
                    .any(|r| r.path == "/api/sessions" && r.status.is_some())
        };
        let connected = || self.app.servers().state(server) == Some(ServerState::Connected);
        until("the socket drops", || !connected()).await;
        spin("the socket opens again", async {
            while !connected() {
                for _ in 0..64 {
                    tokio::task::yield_now().await;
                }
                if !connected() {
                    tokio::time::advance(Duration::from_millis(100)).await;
                }
            }
        })
        .await;
        until("the resync", resynced).await;
        settle(&self.app).await;
    }

    /// Marks a chat of `default` read through the core's client for the
    /// server at `index`, as a caller that knows nothing of presence would.
    async fn read(&self, index: usize) {
        self.read_in(index, SESSION).await;
    }

    /// Marks a chat of `session` read through the core's client for the
    /// server at `index`. The tap hears it as the read ends, and the policy
    /// doesn't run before this returns: nothing here waits after that.
    async fn read_in(&self, index: usize, session: &str) {
        let client = self.app.servers().client(self.servers[index]);
        let client = spin("the client", client).await.expect("a client");
        let chat = chat(ENGLISH_CHAT);
        let read = client.read_chat(session, &chat, None, None);
        spin("the read", read).await.expect("read");
    }

    /// The session `name` of the server at `index`.
    fn key(&self, index: usize, name: &str) -> SessionKey {
        SessionKey {
            server: self.servers[index],
            name: name.to_owned(),
        }
    }

    async fn set(&self, key: &str, value: bool) {
        let stored = self.app.set_setting(key.to_owned(), json!(value));
        spin("the setting", stored).await.expect("stored");
    }

    /// A second connection to the core's `store.db`.
    fn sql(&self) -> rusqlite::Connection {
        let conn = rusqlite::Connection::open(self._dir.0.join(STORE_FILE_NAME)).expect("opens");
        conn.busy_timeout(WAIT).expect("sets the timeout");
        conn
    }
}

/// The UI's side of the events: read, so the channel never fills.
fn drain(mut events: mpsc::Receiver<UiEvent>) {
    tokio::spawn(async move { while events.recv().await.is_some() {} });
}

async fn mock() -> MockHandle {
    MockServer::start(MockConfig::default())
        .await
        .expect("the mock starts")
}

// ---- The window ---------------------------------------------------------------

/// R2: the minute starts again with each focus, and each input while
/// focused, and ends a minute after whichever came last. A blur doesn't
/// move it: the app is not in use once the window has been blurred, or has
/// had no input, for a minute, whichever comes first.
#[tokio::test(start_paused = true)]
async fn the_minute_counts_from_the_last_focus_or_input_and_a_blur_does_not_move_it() {
    let start = Instant::now();
    let later = |seconds| start + Duration::from_secs(seconds);
    // Focused at 0 s, no input, blurred at 50 s: idle at 60 s.
    let mut window = Window::new(start);
    window.focus(false, later(50));
    assert_eq!(window.idle_at(), later(60), "the blur doesn't move it");

    let mut window = Window::new(start);
    assert_eq!(window.idle_at(), start + IDLE);
    assert!(window.input(later(50)));
    assert_eq!(window.idle_at(), later(110));
    window.focus(false, later(70));
    assert_eq!(window.idle_at(), later(110), "the blur doesn't move it");
    window.focus(true, later(80));
    assert_eq!(window.idle_at(), later(140));
}

/// R2: a window that was blurred for a minute is not in use, even when the
/// pointer scrolls it from the background in the meantime.
#[tokio::test(start_paused = true)]
async fn input_while_blurred_does_not_keep_the_app_in_use() {
    let start = Instant::now();
    let mut window = Window::new(start);
    window.focus(false, start);
    assert!(!window.input(start + Duration::from_secs(30)));
    assert_eq!(window.idle_at(), start + IDLE);
}

// ---- AC1 to AC5, against two servers ---------------------------------------------

/// AC1 (R1, R2, R5): blurred for 59 s, nothing; at 60 s one offline for each
/// WORKING session; then nothing for half an hour. The policy's own calls
/// don't set it off again.
#[tokio::test(start_paused = true)]
async fn a_blurred_window_sends_offline_once_after_a_minute() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.app.set_window_focus(false);
    advance(&harness.app, Duration::from_secs(59)).await;
    assert_eq!(calls(first), []);
    assert_eq!(calls(second), []);

    advance(&harness.app, Duration::from_secs(1)).await;
    until("an offline for each WORKING session", || {
        calls(first).len() == 1 && calls(second).len() == 1
    })
    .await;
    advance(&harness.app, Duration::from_secs(30 * 60)).await;
    assert_eq!(calls(first), [offline(SESSION)]);
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// R2: focused at the start with no input, then blurred at 50 s: the window
/// has had no input for a minute at 60 s, so each WORKING session gets its
/// offline then, not a minute after the blur.
#[tokio::test(start_paused = true)]
async fn a_blur_does_not_put_off_the_offline_of_a_window_without_input() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    advance(&harness.app, Duration::from_secs(50)).await;
    harness.app.set_window_focus(false);
    advance(&harness.app, Duration::from_secs(9)).await;
    assert_eq!(calls(first), []);
    assert_eq!(calls(second), []);

    advance(&harness.app, Duration::from_secs(1)).await;
    assert_eq!(calls(first), [offline(SESSION)], "at 60 s");
    assert_eq!(calls(second), [offline(SESSION)], "at 60 s");
}

/// AC2 (R2): input at 50 s starts the minute again, so nothing goes at
/// 60 s, and the offline goes at 110 s. A STOPPED session gets none.
#[tokio::test(start_paused = true)]
async fn input_starts_the_minute_again_and_a_stopped_session_gets_nothing() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    advance(&harness.app, Duration::from_secs(50)).await;
    harness.app.note_user_input();
    advance(&harness.app, Duration::from_secs(59)).await;
    assert_eq!(calls(first), [], "the minute started again at 50 s");
    assert_eq!(calls(second), []);

    advance(&harness.app, Duration::from_secs(1)).await;
    until("the offline calls", || {
        calls(first).len() == 1 && calls(second).len() == 1
    })
    .await;
    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION)], "not to {STOPPED_SESSION}");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// AC3 (R3): while the app is not in use, a read for a session of the first
/// server is followed by one offline for that session only.
#[tokio::test(start_paused = true)]
async fn while_idle_a_read_is_followed_by_one_offline_for_its_session_only() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    harness.read(0).await;

    until("the offline after the read", || calls(first).len() == 2).await;
    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION), offline(SESSION)]);
    assert_eq!(calls(second), [offline(SESSION)], "the other server");
}

/// R3 ("after any core call"): the policy merges only what it hears between
/// two of its wake-ups. Reads heard one by one while the app is not in use
/// each get their own offline, so a burst of media fallbacks (M3-12) that
/// end at different times costs one offline each, within the session's rate
/// limit (review M2 of the main merge).
#[tokio::test(start_paused = true)]
async fn while_idle_each_read_heard_on_its_own_gets_its_own_offline() {
    let harness = Harness::new().await;
    let [first, _] = &harness.mocks;
    harness.go_idle().await;
    for reads in 1..=3 {
        harness.read(0).await;
        until("the offline after the read", || {
            calls(first).len() == reads + 1
        })
        .await;
        settle(&harness.app).await;
        advance(&harness.app, Duration::from_secs(1)).await;
    }
    assert_eq!(
        calls(first),
        vec![offline(SESSION); 4],
        "one for R2, one per read"
    );
}

/// R3: what the policy hears before it wakes is merged. Two requests of one
/// session heard together while the app is not in use get one offline.
#[tokio::test(start_paused = true)]
async fn while_idle_two_reads_heard_before_the_policy_wakes_get_one_offline() {
    let harness = Harness::new().await;
    let [first, _] = &harness.mocks;
    harness.go_idle().await;
    let signals = &harness.app.presence().signals;
    signals.reached(harness.key(0, SESSION));
    signals.reached(harness.key(0, SESSION));
    until("the offline after the reads", || calls(first).len() == 2).await;
    settle(&harness.app).await;
    advance(&harness.app, Duration::from_secs(1)).await;
    assert_eq!(calls(first), [offline(SESSION), offline(SESSION)]);
}

/// R3, R5: while the app is in use (focused, with recent input), a request
/// that reaches WhatsApp is followed by nothing: the user is there.
#[tokio::test(start_paused = true)]
async fn while_in_use_a_read_is_followed_by_nothing() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    advance(&harness.app, Duration::from_secs(30)).await;
    harness.app.note_user_input();
    harness.read(0).await;

    settle(&harness.app).await;
    advance(&harness.app, Duration::from_secs(30)).await;
    assert_eq!(calls(first), [], "the minute started again at 30 s");
    assert_eq!(calls(second), []);
}

/// R2, R3: only a WORKING session is ever told. While the app is not in use,
/// a request for a STOPPED session, which WAHA turns down, is followed by
/// nothing.
#[tokio::test(start_paused = true)]
async fn while_idle_a_request_for_a_session_that_is_not_working_is_followed_by_nothing() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    harness.read_in(0, STOPPED_SESSION).await;

    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION)], "not to {STOPPED_SESSION}");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// R2, R3: a request for a session, and the news that it stopped, heard
/// before the policy looks: the session is not WORKING, so it gets nothing.
#[tokio::test(start_paused = true)]
async fn a_request_heard_with_the_stop_of_its_session_is_followed_by_nothing() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    harness.read(0).await;
    // Before the policy runs: the store's event that `default` stopped.
    let stopped = UiEvent::SessionStatus {
        session: harness.key(0, SESSION),
        status: SessionStatus::Stopped,
        data: StatusData::None,
        status_at: None,
    };
    (harness.app.presence().signals.watcher())(&stopped);

    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION)], "nothing after the read");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// The store's event that `session` has `status` now.
fn status_event(session: SessionKey, status: SessionStatus) -> UiEvent {
    UiEvent::SessionStatus {
        session,
        status,
        data: StatusData::None,
        status_at: None,
    }
}

/// R3: a session that fails and turns WORKING again before the policy
/// looks still turned WORKING while the app was not in use: it gets one
/// offline.
#[tokio::test(start_paused = true)]
async fn a_session_that_fails_and_works_again_before_the_policy_looks_gets_one_offline() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    // Both before the policy runs.
    let watcher = harness.app.presence().signals.watcher();
    let session = harness.key(0, SESSION);
    watcher(&status_event(session.clone(), SessionStatus::Failed));
    watcher(&status_event(session, SessionStatus::Working));

    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION), offline(SESSION)]);
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// R2, R3: a session that turns WORKING and stops again before the policy
/// looks is not WORKING: it gets nothing.
#[tokio::test(start_paused = true)]
async fn a_session_that_works_and_stops_again_before_the_policy_looks_gets_nothing() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    // Both before the policy runs.
    let watcher = harness.app.presence().signals.watcher();
    let session = harness.key(0, STOPPED_SESSION);
    watcher(&status_event(session.clone(), SessionStatus::Working));
    watcher(&status_event(session, SessionStatus::Stopped));

    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION)], "not to {STOPPED_SESSION}");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// AC3 (R3, R5): a session that turns WORKING while the app is not in use
/// gets one offline. WAHA says WORKING again when a restriction changes:
/// that is not a new trigger.
#[tokio::test(start_paused = true)]
async fn a_session_that_turns_working_while_idle_gets_one_offline() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    harness.reconnect(1).await;
    second
        .start_scenario(STOPPED_SESSION, Scenario::Restricted)
        .expect("starts");
    until("the offline of the new session", || {
        calls(second).len() == 2
    })
    .await;
    settle(&harness.app).await;
    assert_eq!(calls(second), [offline(SESSION), offline(STOPPED_SESSION)]);

    // 60 s later by the mock's clock: WORKING again, now with message capping.
    second.advance_clock(Duration::from_secs(60));
    let server = harness.servers[1];
    let has_capping = || async {
        let sessions = harness.app.sessions(Some(server)).await.expect("reads");
        sessions.iter().any(|session| {
            session.key.name == STOPPED_SESSION
                && matches!(
                    &session.data,
                    StatusData::Working {
                        message_capping: Some(_),
                        ..
                    }
                )
        })
    };
    spin("the capping is stored", async {
        while !has_capping().await {
            tokio::task::yield_now().await;
        }
    })
    .await;
    settle(&harness.app).await;
    assert_eq!(calls(second), [offline(SESSION), offline(STOPPED_SESSION)]);
    assert_eq!(calls(first), [offline(SESSION)]);
}

/// AC4 (R4): back from idle, the window's focus sends online only once the
/// setting is on. Input after idle does the same.
#[tokio::test(start_paused = true)]
async fn focus_sends_online_only_when_the_setting_is_on() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.go_idle().await;
    harness.app.set_window_focus(true);
    settle(&harness.app).await;
    assert_eq!(calls(first), [offline(SESSION)], "off when never stored");
    assert_eq!(calls(second), [offline(SESSION)]);

    harness.go_idle().await;
    harness.set(ONLINE_ON_FOCUS, true).await;
    harness.app.set_window_focus(true);
    until("the online calls", || {
        calls(first).len() == 3 && calls(second).len() == 3
    })
    .await;
    settle(&harness.app).await;
    let expected = [offline(SESSION), offline(SESSION), online(SESSION)];
    assert_eq!(calls(first), expected);
    assert_eq!(calls(second), expected);

    // Focused, idle for a minute, then input.
    advance(&harness.app, IDLE).await;
    until("the offline calls", || calls(first).len() == 4).await;
    harness.app.note_user_input();
    until("the online after input", || calls(first).len() == 5).await;
    settle(&harness.app).await;
    assert_eq!(calls(first)[3..], [offline(SESSION), online(SESSION)]);
}

/// R2, R3: with the setting off nothing is sent, also after a read. The
/// stored value counts at once, without a restart.
#[tokio::test(start_paused = true)]
async fn nothing_is_sent_while_phone_notifications_are_not_kept() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    harness.set(KEEP_PHONE_NOTIFICATIONS, false).await;
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    harness.read(0).await;
    settle(&harness.app).await;
    assert_eq!(calls(first), []);
    assert_eq!(calls(second), []);

    harness.set(KEEP_PHONE_NOTIFICATIONS, true).await;
    harness.app.set_window_focus(true);
    harness.go_idle().await;
    assert_eq!(calls(first), [offline(SESSION)]);
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// AC5 (R6): a mock that answers 500, then 201, gets exactly two requests,
/// the second 5 s after the first.
#[tokio::test(start_paused = true)]
async fn a_failed_presence_call_is_tried_again_once_after_five_seconds() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    first
        .fault("/api/{session}/presence", Fault::status(500))
        .expect("a fault");
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    until("the first calls", || {
        calls(first).len() == 1 && calls(second).len() == 1
    })
    .await;
    advance(&harness.app, Duration::from_secs(4)).await;
    assert_eq!(calls(first).len(), 1, "not before 5 s");

    advance(&harness.app, Duration::from_secs(1)).await;
    until("the retry", || calls(first).len() == 2).await;
    advance(&harness.app, Duration::from_secs(30 * 60)).await;
    let statuses: Vec<_> = calls(first)
        .into_iter()
        .map(|(_, _, status)| status)
        .collect();
    assert_eq!(statuses, [Some(500), Some(201)]);
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// R6: a presence call that the server turns down with `status`, once,
/// then would answer 201, gets no retry: exactly one request.
async fn a_call_turned_down_with(status: u16) {
    a_call_answered(Fault::status(status), status).await;
}

/// R6: a presence call that `fault` answers with `status`, once, then would
/// answer 201, gets no retry: exactly one request.
async fn a_call_answered(fault: Fault, status: u16) {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    first
        .fault("/api/{session}/presence", fault)
        .expect("a fault");
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    until("the first calls", || {
        calls(first).len() == 1 && calls(second).len() == 1
    })
    .await;
    advance(&harness.app, RETRY_AFTER).await;
    advance(&harness.app, Duration::from_secs(30 * 60)).await;
    let statuses: Vec<_> = calls(first)
        .into_iter()
        .map(|(_, _, status)| status)
        .collect();
    assert_eq!(statuses, [Some(status)], "no retry after {status}");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// R6: only a failure that can pass within 5 s is tried again. A client
/// error, such as 422, gets the same answer again: no retry.
#[tokio::test(start_paused = true)]
async fn a_presence_call_answered_422_is_not_tried_again() {
    a_call_turned_down_with(422).await;
}

/// R6: 429 is a client error too: no retry.
#[tokio::test(start_paused = true)]
async fn a_presence_call_answered_429_is_not_tried_again() {
    a_call_turned_down_with(429).await;
}

/// R6: WhatsApp's reach-out timelock is never retried automatically
/// (CLAUDE.md, WAHA pitfalls).
#[tokio::test(start_paused = true)]
async fn a_presence_call_answered_463_is_not_tried_again() {
    a_call_turned_down_with(463).await;
}

/// R6: WhatsApp's message capping is never retried automatically
/// (CLAUDE.md, WAHA pitfalls).
#[tokio::test(start_paused = true)]
async fn a_presence_call_answered_475_is_not_tried_again() {
    a_call_turned_down_with(475).await;
}

/// R4, R6: an offline that waits for its retry has no point once the user
/// is back: it is dropped. With online on focus off, the focus sends
/// nothing either.
#[tokio::test(start_paused = true)]
async fn a_retry_that_waits_when_the_user_comes_back_is_dropped() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    first
        .fault("/api/{session}/presence", Fault::status(500))
        .expect("a fault");
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    until("the first calls", || {
        calls(first).len() == 1 && calls(second).len() == 1
    })
    .await;
    advance(&harness.app, Duration::from_secs(2)).await;
    harness.app.set_window_focus(true);
    settle(&harness.app).await;

    // Past the retry's 5 s, and short of the next minute.
    advance(&harness.app, RETRY_AFTER).await;
    let statuses: Vec<_> = calls(first)
        .into_iter()
        .map(|(_, _, status)| status)
        .collect();
    assert_eq!(statuses, [Some(500)], "no retry once the user is back");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// WAHA's error body for `status`, with WhatsApp's own error in its
/// message.
fn whatsapp_error(status: u16, whatsapp: u16) -> Value {
    json!({
        "statusCode": status,
        "message": format!("Error: server returned error {whatsapp}"),
        "error": "Internal Server Error",
    })
}

/// R6: the reach-out timelock is never retried automatically, also when
/// WAHA reports it with a server error.
#[tokio::test(start_paused = true)]
async fn a_timelock_answered_as_a_server_error_is_not_tried_again() {
    let fault = Fault::status(500).body(whatsapp_error(500, 463));
    a_call_answered(fault, 500).await;
}

/// R6: message capping is never retried automatically, also when WAHA
/// reports it with a server error.
#[tokio::test(start_paused = true)]
async fn message_capping_answered_as_a_server_error_is_not_tried_again() {
    let fault = Fault::status(503).body(whatsapp_error(503, 475));
    a_call_answered(fault, 503).await;
}

/// R6: of every kind of error, only a network error (a timeout too) and a
/// server error can pass within 5 s, and get the retry. WhatsApp's 463 and
/// 475 never do, whatever their status, and a 501 means the server doesn't
/// do this.
#[test]
fn only_network_and_server_errors_are_worth_a_retry() {
    let network = |kind| ApiError::Network {
        kind,
        trace_id: None,
    };
    let server = |status| ApiError::Server {
        status,
        message: None,
        trace_id: None,
    };
    let timelock = |status| ApiError::ReachoutTimelock {
        status,
        message: None,
        trace_id: None,
    };
    let capped = |status| ApiError::MessageCapped {
        status,
        message: None,
        trace_id: None,
    };
    let cases = [
        (network(NetworkKind::Timeout), true),
        (network(NetworkKind::Connect), true),
        (network(NetworkKind::Dns), true),
        (network(NetworkKind::Tls), true),
        (network(NetworkKind::Other), true),
        (server(500), true),
        (server(503), true),
        (timelock(463), false),
        (timelock(500), false),
        (capped(475), false),
        (capped(503), false),
        (
            ApiError::Unauthorized {
                message: None,
                trace_id: None,
            },
            false,
        ),
        (
            ApiError::Forbidden {
                message: None,
                trace_id: None,
            },
            false,
        ),
        (
            ApiError::NotFound {
                message: None,
                trace_id: None,
            },
            false,
        ),
        (
            ApiError::Unsupported {
                message: None,
                trace_id: None,
            },
            false,
        ),
        (
            ApiError::RateLimited {
                message: None,
                trace_id: None,
            },
            false,
        ),
        (
            ApiError::Rejected {
                status: 422,
                message: None,
                trace_id: None,
            },
            false,
        ),
        (
            ApiError::Decode {
                status: 201,
                message: None,
                trace_id: None,
            },
            false,
        ),
        (ApiError::InvalidRequest { reason: "a test" }, false),
    ];
    for (error, is_worth) in cases {
        assert_eq!(is_worth_a_retry(&error), is_worth, "{error:?}");
    }
}

/// R2, R6: a session that stops while its offline waits for the retry is
/// not called again: only a WORKING session is ever told.
#[tokio::test(start_paused = true)]
async fn a_failed_presence_call_is_not_tried_again_once_its_session_stopped() {
    let harness = Harness::new().await;
    let [first, second] = &harness.mocks;
    first
        .fault("/api/{session}/presence", Fault::status(500))
        .expect("a fault");
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    until("the first calls", || {
        calls(first).len() == 1 && calls(second).len() == 1
    })
    .await;
    let session = harness.key(0, SESSION);
    let stop = harness.app.session_action(&session, SessionAction::Stop);
    spin("the stop", stop).await.expect("stopped");
    settle(&harness.app).await;

    advance(&harness.app, RETRY_AFTER).await;
    advance(&harness.app, Duration::from_secs(30 * 60)).await;
    let statuses: Vec<_> = calls(first)
        .into_iter()
        .map(|(_, _, status)| status)
        .collect();
    assert_eq!(statuses, [Some(500)], "no retry for a STOPPED session");
    assert_eq!(calls(second), [offline(SESSION)]);
}

/// R6: after the retry fails too, the policy gives up and says so in the
/// log, once, with the server.
#[tokio::test(start_paused = true)]
async fn a_presence_call_that_fails_twice_is_given_up_and_logged() {
    let log = Log::default();
    let _logging = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_writer(log.clone())
            .finish(),
    );
    let harness = Harness::new().await;
    let [first, _] = &harness.mocks;
    first
        .fault("/api/{session}/presence", Fault::status(500).times(2))
        .expect("a fault");
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    until("the first call", || calls(first).len() == 1).await;
    advance(&harness.app, RETRY_AFTER).await;
    until("the retry", || calls(first).len() == 2).await;
    advance(&harness.app, Duration::from_secs(30 * 60)).await;
    let statuses: Vec<_> = calls(first)
        .into_iter()
        .map(|(_, _, status)| status)
        .collect();
    assert_eq!(statuses, [Some(500), Some(500)]);

    let text = log.text();
    let given_up: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("the presence was not set"))
        .collect();
    assert_eq!(given_up.len(), 1, "{text}");
    assert!(given_up[0].contains("WARN"), "{text}");
    assert!(
        given_up[0].contains(&harness.servers[0].to_string()),
        "{text}"
    );
}

/// R2, R6: when the store can't say whether the session is still WORKING,
/// the retry doesn't go, and the log says so, with the server.
#[tokio::test(start_paused = true)]
async fn a_retry_whose_session_cannot_be_read_is_dropped_and_logged_with_the_server() {
    let log = Log::default();
    let _logging = tracing::subscriber::set_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::WARN)
            .with_writer(log.clone())
            .finish(),
    );
    let harness = Harness::new().await;
    let [first, _] = &harness.mocks;
    first
        .fault("/api/{session}/presence", Fault::status(500))
        .expect("a fault");
    harness.app.set_window_focus(false);
    advance(&harness.app, IDLE).await;
    until("the first call", || calls(first).len() == 1).await;
    // The store can't read the sessions any more.
    harness
        .sql()
        .execute_batch("ALTER TABLE sessions RENAME TO sessions_away")
        .expect("renames");
    advance(&harness.app, RETRY_AFTER).await;
    let statuses: Vec<_> = calls(first)
        .into_iter()
        .map(|(_, _, status)| status)
        .collect();
    assert_eq!(statuses, [Some(500)], "no retry");

    let text = log.text();
    let unread: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("the session was not read"))
        .collect();
    assert_eq!(unread.len(), 1, "{text}");
    assert!(
        unread[0].contains(&harness.servers[0].to_string()),
        "{text}"
    );
}

/// What a test logged, at `warn` and above.
#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Log {
    fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8(bytes.clone()).expect("UTF-8")
    }
}

impl io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut log = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        log.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Log {
    type Writer = Self;

    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}
