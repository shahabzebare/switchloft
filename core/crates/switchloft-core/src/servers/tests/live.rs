//! The session list and the connection, over real sockets to `waha-mock` and
//! with events made by hand (spec M1-15, test plan). What a list or an event
//! does to the table is in `sessions/tests.rs`.

use std::cell::RefCell;
use std::io;
use std::sync::Once;

use switchloft_store::repo::chats::{self, ChatFilter, UnreadTotals};
use waha_types::{ChatId, SessionKey, WorkerInfo};
use waha_ws::{Envelope, Event};

use super::*;
use crate::caps::{LearnedSet, LearnedStore, Reason};
use crate::events::SessionView;
use crate::servers::pump::Pump;
use crate::sessions::tests::chat_named;
use crate::sleep::tests::{FakeClock, Hands};

// ---- The harness -----------------------------------------------------------

impl App {
    /// A new app with the mock added, connected and resynced, and then
    /// started again: nothing in this run has asked the mock for anything.
    async fn second_run(mock: &MockHandle) -> (Self, Server) {
        let mut app = Self::start().await;
        let server = app.connected(mock).await;
        app.settle(mock, server.id).await;
        (app.restart(), server)
    }

    /// A new app whose UI has room for one event, and reads it only when the
    /// test does.
    async fn with_a_slow_ui() -> Self {
        let mut app = Self::start().await;
        let (sender, events) = mpsc::channel(1);
        let (servers, outputs) = Servers::new(
            app.store.clone(),
            Arc::clone(&app.secrets) as Arc<dyn SecretStore>,
            Arc::clone(&app.caps),
            app.normalizer.clone(),
            sender,
        );
        (app.servers, app.outputs, app.events) = (servers, outputs, events);
        app
    }

    /// A new app whose computer the test can put to sleep.
    async fn on_a_fake_clock() -> (Self, Arc<FakeClock>, Hands) {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens the store");
        let (clock, hands) = FakeClock::new();
        let secrets = Arc::new(TestSecrets::default());
        let on_clock = Arc::clone(&clock) as Arc<dyn Clock>;
        let app = Self::on_clock(dir, store, secrets, Backoff::default(), on_clock);
        (app, clock, hands)
    }

    /// The next [`UiEvent::ServerChanged`], for `server`: its row and state.
    async fn server_changed(&mut self, server: ServerId) -> (Server, Option<ServerState>) {
        loop {
            if let UiEvent::ServerChanged { server: view } = self.event().await
                && view.server.id == server
            {
                return (view.server, view.state);
            }
        }
    }

    /// The session counts the UI has been told about and nobody has read. No
    /// other event may come after the last one.
    fn told_counts(&mut self) -> Vec<u32> {
        let told = self.told();
        if told
            .iter()
            .any(|event| matches!(event, UiEvent::ServerChanged { .. }))
        {
            let last = told.last();
            assert!(
                matches!(last, Some(UiEvent::ServerChanged { .. })),
                "{last:?}"
            );
        }
        told.into_iter()
            .filter_map(|event| match event {
                UiEvent::ServerChanged { server } => Some(server.session_count),
                _ => None,
            })
            .collect()
    }

    /// Opens every socket again, and returns once the one of `server` is open.
    async fn reconnect(&mut self, server: ServerId) {
        self.servers.connect_all().await.expect("reconnects");
        self.reopened(server).await;
    }

    /// Returns once the socket of `server` has opened again.
    async fn reopened(&mut self, server: ServerId) {
        while !matches!(self.signal(server).await, WsSignal::Reconnected { .. }) {}
    }

    /// The socket is still the same one: the next thing it brings is the
    /// event the mock sends now, and no signal.
    async fn expect_the_same_socket(&mut self, mock: &MockHandle, what: &str) {
        let id = mock
            .emit(SESSION, "session.status", status_payload())
            .expect("emit");
        let item = within("the event arrives", self.outputs.recv())
            .await
            .expect("the channel is open");
        assert!(
            matches!(&item.output, WsOutput::Event(envelope) if envelope.id == id),
            "{what}: {item:?}"
        );
    }

    /// Everything the UI has been told and nobody has read.
    pub(super) fn told(&mut self) -> Vec<UiEvent> {
        std::iter::from_fn(|| self.events.try_recv().ok()).collect()
    }

    pub(super) async fn names(&self, server: ServerId) -> Vec<String> {
        let rows = self.sessions(server).await;
        rows.into_iter().map(|row| row.key.name).collect()
    }

    /// The `default` session.
    async fn session(&self, server: ServerId) -> Session {
        let mut rows = self.sessions(server).await;
        rows.retain(|row| row.key.name == SESSION);
        rows.pop().expect("the session is stored")
    }

    /// Stores a chat of `default`, named after whose it is.
    async fn add_chat(&self, server: ServerId, name: &str) {
        let chat = chat_named(session_key(server, SESSION), name);
        let storing = self.store.write(move |conn| chats::upsert(conn, &chat));
        storing.await.expect("stores the chat");
    }

    /// The names of the chats in the unified inbox.
    async fn chats(&self) -> Vec<String> {
        let reading = self
            .store
            .read(|conn| chats::page(conn, &ChatFilter::All, None, 100));
        let items = reading.await.expect("reads").items;
        items.into_iter().filter_map(|it| it.chat.name).collect()
    }

    /// The canonical id of the account's LID: its phone id once the two are
    /// known as one person.
    async fn canonical_me(&self, server: ServerId) -> String {
        let lid = ChatId::parse(ME_LID).expect("an id");
        self.normalizer
            .canonical(&session_key(server, SESSION), &lid)
            .await
            .expect("looks up")
            .to_string()
    }

    /// The event the mock has just sent, as the rest of the core gets it. By
    /// then it has been handled.
    pub(super) async fn handled(&mut self, id: &str) {
        within("the event arrives", async {
            loop {
                let item = self.outputs.recv().await.expect("the channel is open");
                if matches!(&item.output, WsOutput::Event(envelope) if envelope.id == id) {
                    return;
                }
            }
        })
        .await;
    }

    /// Runs SQL on a second connection.
    fn change(&self, sql: &str) {
        self.sql().execute_batch(sql).expect("runs");
    }
}

fn changed(server: Server, state: Option<ServerState>, session_count: u32) -> UiEvent {
    let server = ServerView {
        server,
        state,
        session_count,
    };
    UiEvent::ServerChanged { server }
}

fn session_key(server: ServerId, name: &str) -> SessionKey {
    let name = name.to_owned();
    SessionKey { server, name }
}

/// How often the mock was asked for every session.
fn lists(mock: &MockHandle) -> usize {
    requests(mock, "/api/sessions")
}

/// Holds the next answer to `GET /api/sessions` until [`release_list`]. A
/// request that was given up in the meantime may have arrived or not.
fn hold_next_list(mock: &MockHandle) {
    mock.fault("/api/sessions", Fault::barrier(2))
        .expect("fault");
}

/// The second request lets both through.
async fn release_list(mock: &MockHandle) {
    within("the mock answers", client(mock).list_sessions(false))
        .await
        .expect("lists");
}

fn client(mock: &MockHandle) -> WahaClient {
    let mut config = ClientConfig::new(mock.base_url().parse().expect("a URL"));
    config.api_key = Some(waha_api::ApiKey::new(DEFAULT_API_KEY));
    WahaClient::new(config).expect("a client")
}

fn status(status: &str) -> serde_json::Value {
    json!({ "status": status })
}

/// The statuses in `events`, in order.
fn statuses(events: &[UiEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            UiEvent::SessionStatus { status, .. } => Some(status.as_str().to_owned()),
            UiEvent::SessionUpsert { session } => Some(session.status.as_str().to_owned()),
            _ => None,
        })
        .collect()
}

/// Any event of `default`, with nothing but what every envelope has.
fn envelope() -> Envelope {
    Envelope {
        id: "evt_1".to_owned(),
        timestamp: 1_767_225_647_123,
        event: "presence.update".to_owned(),
        session: SESSION.to_owned(),
        metadata: None,
        me: None,
        engine: None,
        environment: None,
        payload: Event::Unknown {
            event: "presence.update".to_owned(),
            payload: serde_json::Value::Null,
        },
    }
}

/// An event of `default` that names this account.
fn event_of(me: serde_json::Value) -> WsOutput {
    WsOutput::Event(Box::new(Envelope {
        me: serde_json::from_value(me).expect("a me"),
        ..envelope()
    }))
}

/// A `session.status` event, sent `later` milliseconds after [`envelope`].
fn status_event(session: &str, later: i64, payload: serde_json::Value) -> WsOutput {
    WsOutput::Event(Box::new(Envelope {
        session: session.to_owned(),
        timestamp: envelope().timestamp + later,
        payload: Event::SessionStatus(serde_json::from_value(payload).expect("a payload")),
        ..envelope()
    }))
}

fn environment(version: &str) -> WahaEnvironment {
    WahaEnvironment {
        version: Some(version.to_owned()),
        engine: Engine::Noweb,
        tier: Tier::Plus,
        browser: None,
        platform: None,
        worker: Some(WorkerInfo {
            id: Some("worker-2".to_owned()),
        }),
    }
}

/// A stored server without a socket, and the task a socket would have. What
/// it gets to handle comes from the test.
async fn by_hand(app: &App, mock: &MockHandle) -> (Server, Pump, WahaClient) {
    let row = new_row(
        ServerId::new(),
        None,
        &BaseUrl::normalize(mock.base_url()).expect("a URL"),
        &KeyScope::Admin,
        Some(&WahaEnvironment {
            engine: Engine::Gows,
            ..environment("2026.10.1")
        }),
    );
    let server = row.clone();
    app.store
        .write(move |conn| servers::insert(conn, &server))
        .await
        .expect("stores the server");
    let client = client(mock);
    let pump = Pump::new(&app.servers.inner, &row, KeyScope::Admin, client.clone());
    (row, pump, client)
}

/// What a connect does, from the signal to the stored list.
async fn resync(pump: &mut Pump, server: ServerId) {
    pump.handle(WsOutput::Signal(WsSignal::Connected { server }))
        .await;
    within("the resync ends", pump.await_resync()).await;
}

// ---- Resyncs (R1, R10) -------------------------------------------------------

/// AC1 (R1, R10): one request per connect, and none on a timer. The blocking
/// task keeps Tokio from moving the paused clock on its own: the time that
/// passes is the 60 s the test lets pass, with the mock's pongs in between.
#[tokio::test]
async fn each_connect_asks_for_the_sessions_once_and_idle_time_never() {
    let mock = mock().await;
    let (mut app, server) = App::second_run(&mock).await;
    let before = lists(&mock);
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
    app.settle(&mock, server.id).await;
    assert_eq!(lists(&mock), before + 1, "a connect");

    mock.drop_sockets();
    assert!(matches!(
        app.signal(server.id).await,
        WsSignal::Disconnected { .. }
    ));
    // Not after the backoff, but now.
    app.reconnect(server.id).await;
    app.settle(&mock, server.id).await;
    assert_eq!(lists(&mock), before + 2, "a reconnect");

    let sent = mock.requests().len();
    let (done, waiting) = std_mpsc::channel::<()>();
    let blocking = tokio::task::spawn_blocking(move || waiting.recv());
    tokio::time::pause();
    for _ in 0..60 {
        tokio::time::advance(Duration::from_secs(1)).await;
        let id = mock
            .emit(SESSION, "presence.update", json!({ "id": ENGLISH_CHAT }))
            .expect("emit");
        app.handled(&id).await;
    }
    tokio::time::resume();
    drop(done);
    let _ = blocking.await;
    assert_eq!(mock.requests().len(), sent, "nothing in 60 s");
    assert_eq!(app.servers.state(server.id), Some(ServerState::Connected));
}

/// Spec M3-06, R4: sync hears of each resync after a connect, once its list
/// is stored, to fill the gaps after it.
#[tokio::test]
async fn each_resync_is_announced_once_its_list_is_stored() {
    let mock = mock().await;
    let mut app = App::start().await;
    let mut resynced = app.servers.resynced();
    let server = app.connected(&mock).await;
    let heard = within("a resync", resynced.recv()).await;
    assert_eq!(heard.expect("announced"), server.id);
    assert_eq!(app.names(server.id).await, [SESSION, STOPPED_SESSION]);

    app.servers.connect_all().await.expect("reconnects");
    let heard = within("the next resync", resynced.recv()).await;
    assert_eq!(heard.expect("announced"), server.id, "a reconnect");
}

/// AC2 (R1): nobody sends an event for it, so only the next connect can tell.
#[tokio::test]
async fn a_session_deleted_on_the_server_disappears_with_the_next_connect() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    mock.remove_session(STOPPED_SESSION).expect("removes");
    app.settle(&mock, server.id).await;
    assert_eq!(app.names(server.id).await, [SESSION, STOPPED_SESSION]);

    app.servers.connect_all().await.expect("reconnects");
    let removed = loop {
        if let UiEvent::SessionRemoved { session } = app.event().await {
            break session;
        }
    };
    assert_eq!(
        (removed.server, removed.name.as_str()),
        (server.id, STOPPED_SESSION)
    );
    assert_eq!(app.names(server.id).await, [SESSION]);
}

/// AC2 (R1): a scoped key asks for its own session, and the answer says
/// nothing about the others.
#[tokio::test]
async fn with_a_scoped_key_the_other_sessions_stay() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let server = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    app.expect_connected(server.id).await;
    app.change(
        "INSERT INTO sessions (server_id, name, status) SELECT id, 'old', 'STOPPED' FROM servers",
    );
    // This leaves the session WORKING, and the mock has it STOPPED.
    app.settle_with(&mock, server.id, STOPPED_SESSION).await;
    let before = requests(&mock, "/api/sessions/sales");
    app.servers.connect_all().await.expect("reconnects");
    let mut told = Vec::new();
    while statuses(&told) != ["STOPPED"] {
        told = vec![app.event().await];
    }
    assert_eq!(app.names(server.id).await, ["old", STOPPED_SESSION]);
    assert_eq!(requests(&mock, "/api/sessions/sales"), before + 1);
    // The one time is the probe, which got a 403.
    assert_eq!(lists(&mock), 1);
}

/// Note on R1: only a whole answer can say that a session is gone. 403 isn't
/// retried, so the test doesn't wait for a backoff.
#[tokio::test]
async fn an_answer_that_fails_or_does_not_decode_deletes_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    mock.remove_session(STOPPED_SESSION).expect("removes");
    mock.fault("/api/sessions", Fault::status(403))
        .expect("fault");
    app.reconnect(server.id).await;
    app.settle(&mock, server.id).await;
    assert_eq!(app.names(server.id).await, [SESSION, STOPPED_SESSION]);

    for body in [
        "",
        "{}",
        "<html>Bad gateway</html>",
        r#"[{ "name": "default", "status": "WORKING" }, { "name": "#,
        r#"[{ "name": "default", "status": "WORKING" }, { "status": "WORKING" }]"#,
    ] {
        let url = other_web_server(body).await;
        let mut config = ClientConfig::new(url.parse().expect("a URL"));
        config.api_key = Some(waha_api::ApiKey::new(DEFAULT_API_KEY));
        let client = WahaClient::new(config).expect("a client");
        let row = app.row(server.id).await;
        let mut pump = Pump::new(&app.servers.inner, &row, KeyScope::Admin, client);
        let before = app.sessions(server.id).await;
        resync(&mut pump, server.id).await;
        assert_eq!(app.sessions(server.id).await, before, "{body:?}");
    }
}

/// How many sessions the UI was told are gone.
fn removals(events: &[UiEvent]) -> usize {
    let is_removal = |event: &&UiEvent| matches!(event, UiEvent::SessionRemoved { .. });
    events.iter().filter(is_removal).count()
}

/// AC1 (M1-15b, R1): WAHA may have no sessions yet while it starts. An answer
/// that fails says nothing either way.
#[tokio::test]
async fn one_empty_list_keeps_the_sessions_and_the_next_one_deletes_them() {
    for fails_between in [false, true] {
        let mock = mock().await;
        let mut app = App::start().await;
        let (server, mut pump, _) = by_hand(&app, &mock).await;
        resync(&mut pump, server.id).await;
        for name in [SESSION, STOPPED_SESSION] {
            mock.remove_session(name).expect("removes");
        }
        let before = app.sessions(server.id).await;
        app.told();
        resync(&mut pump, server.id).await;
        assert_eq!(app.sessions(server.id).await, before, "it may be starting");
        assert_eq!(removals(&app.told()), 0);
        if fails_between {
            mock.fault("/api/sessions", Fault::status(403))
                .expect("fault");
            resync(&mut pump, server.id).await;
            assert_eq!(app.sessions(server.id).await, before, "no answer");
        }

        resync(&mut pump, server.id).await;
        assert_eq!(app.names(server.id).await, [""; 0], "it says so again");
        assert_eq!(removals(&app.told()), 2);
    }
}

/// R1 (M1-15b): a list with a session in it, or an event of one, shows that
/// the empty list wasn't the whole truth. The next empty one is a first one
/// again: otherwise the second restart of a server would delete everything.
#[tokio::test]
async fn a_sign_of_a_session_makes_the_next_empty_list_a_first_one() {
    for with_an_event in [true, false] {
        let mock = mock().await;
        let app = App::start().await;
        let (server, mut pump, client) = by_hand(&app, &mock).await;
        resync(&mut pump, server.id).await;
        for name in [SESSION, STOPPED_SESSION] {
            mock.remove_session(name).expect("removes");
        }
        resync(&mut pump, server.id).await;
        let names = app.names(server.id).await;
        if with_an_event {
            pump.handle(WsOutput::Event(Box::new(envelope()))).await;
        } else {
            let request = waha_api::SessionCreateRequest {
                name: Some("new".to_owned()),
                start: Some(false),
                ..Default::default()
            };
            client.create_session(&request).await.expect("creates");
            resync(&mut pump, server.id).await;
            assert_eq!(app.names(server.id).await, ["new"], "a whole list");
            mock.remove_session("new").expect("removes");
        }
        let kept = if with_an_event {
            names
        } else {
            vec!["new".to_owned()]
        };
        resync(&mut pump, server.id).await;
        assert_eq!(app.names(server.id).await, kept, "event: {with_an_event}");
        resync(&mut pump, server.id).await;
        assert_eq!(app.names(server.id).await, [""; 0]);
    }
}

/// R1 (M1-15b): an event that comes while an empty list is on its way may be
/// newer than the list, as when WAHA starts a session just after it answered.
/// So the next empty list is a first one again, and only the one after it
/// deletes.
#[tokio::test]
async fn an_event_while_an_empty_list_is_on_its_way_is_a_sign_of_a_session() {
    for with_a_status in [true, false] {
        let mock = mock().await;
        let app = App::start().await;
        let (server, mut pump, _) = by_hand(&app, &mock).await;
        resync(&mut pump, server.id).await;
        for name in [SESSION, STOPPED_SESSION] {
            mock.remove_session(name).expect("removes");
        }
        let names = app.names(server.id).await;
        pump.handle(WsOutput::Signal(WsSignal::Connected { server: server.id }))
            .await;
        let event = if with_a_status {
            status_event(SESSION, 1, status("STARTING"))
        } else {
            WsOutput::Event(Box::new(envelope()))
        };
        pump.handle(event).await;
        within("the resync ends", pump.await_resync()).await;
        assert_eq!(app.names(server.id).await, names, "a first empty list");

        resync(&mut pump, server.id).await;
        assert_eq!(app.names(server.id).await, names, "status: {with_a_status}");
        resync(&mut pump, server.id).await;
        assert_eq!(app.names(server.id).await, [""; 0], "nothing since");
    }
}

/// A server with no sessions behind it, and the task of its socket: its last
/// list was empty, and its rows are still there.
async fn after_one_empty_list(app: &App, mock: &MockHandle) -> (Server, Pump, WahaClient) {
    let (server, mut pump, client) = by_hand(app, mock).await;
    resync(&mut pump, server.id).await;
    for name in [SESSION, STOPPED_SESSION] {
        mock.remove_session(name).expect("removes");
    }
    resync(&mut pump, server.id).await;
    let names = app.names(server.id).await;
    assert_eq!(names, [SESSION, STOPPED_SESSION], "it may be starting");
    (server, pump, client)
}

/// R1 (M1-15b): the store remembers the empty list. So the second one deletes
/// also after the app was closed in between, or after a change of the server
/// started its socket's task again. Otherwise a server whose sessions were
/// deleted while the app was closed would show them on every start. A sign
/// of a session in between is remembered too.
#[tokio::test]
async fn an_empty_list_is_remembered_after_a_restart() {
    for (restarts, with_an_event) in [(true, false), (false, false), (true, true)] {
        let mock = mock().await;
        let mut app = App::start().await;
        let (server, mut pump, client) = after_one_empty_list(&app, &mock).await;
        if with_an_event {
            pump.handle(WsOutput::Event(Box::new(envelope()))).await;
        }
        drop(pump);
        if restarts {
            app = app.restart();
        }
        let mut pump = Pump::new(&app.servers.inner, &server, KeyScope::Admin, client);
        resync(&mut pump, server.id).await;
        if with_an_event {
            let names = app.names(server.id).await;
            assert_eq!(names, [SESSION, STOPPED_SESSION], "a sign of a session");
            resync(&mut pump, server.id).await;
        }
        assert_eq!(app.names(server.id).await, [""; 0], "restarts: {restarts}");
    }
}

/// R1 (M1-15b): an event shows a session also when the store can't delete the
/// mark. Until it can, the run itself remembers the event.
#[tokio::test]
async fn an_event_counts_when_the_mark_is_not_deleted() {
    let mock = mock().await;
    let app = App::start().await;
    let (server, mut pump, _) = after_one_empty_list(&app, &mock).await;
    app.change(
        "CREATE TRIGGER keep_settings BEFORE DELETE ON settings
         BEGIN SELECT RAISE(ABORT, 'kept'); END",
    );
    pump.handle(WsOutput::Event(Box::new(envelope()))).await;
    resync(&mut pump, server.id).await;
    let names = app.names(server.id).await;
    assert_eq!(names, [SESSION, STOPPED_SESSION], "a sign of a session");

    app.change("DROP TRIGGER keep_settings");
    resync(&mut pump, server.id).await;
    assert_eq!(app.names(server.id).await, [""; 0], "nothing since");
}

/// R1 (M1-15b): a mark that doesn't decode is no mark. It never stops a list
/// from being stored, and the list writes over it.
#[tokio::test]
async fn a_mark_that_does_not_decode_counts_as_none() {
    let mock = mock().await;
    let app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    app.change(&format!(
        "INSERT INTO settings (key, value_json) VALUES ('{}', 'not JSON')",
        crate::sessions::empty_list_key(server.id)
    ));
    for name in [SESSION, STOPPED_SESSION] {
        mock.remove_session(name).expect("removes");
    }
    resync(&mut pump, server.id).await;
    let names = app.names(server.id).await;
    assert_eq!(names, [SESSION, STOPPED_SESSION], "a first empty list");
    resync(&mut pump, server.id).await;
    assert_eq!(app.names(server.id).await, [""; 0], "it was stored");
}

/// R7 of M1-14 with R1 of M1-15b: what the store remembers about the last
/// list goes with the server.
#[tokio::test]
async fn a_removed_server_leaves_no_mark_of_an_empty_list() {
    let mock = mock().await;
    let app = App::start().await;
    let (server, pump, _) = after_one_empty_list(&app, &mock).await;
    drop(pump);
    let is_marked = |app: &App| {
        let rows = rows_about(&app.sql(), server.id);
        rows.iter().any(|(table, _)| table == "settings")
    };
    assert!(is_marked(&app), "there is something to remove");

    within("the remove finishes", app.servers.remove(server.id))
        .await
        .expect("removes");
    assert!(!is_marked(&app));
}

/// Note on M1-14: the old key saw one session, and the new one sees them all.
#[tokio::test]
async fn a_wider_key_brings_the_other_sessions() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let server = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    app.expect_connected(server.id).await;
    assert_eq!(app.names(server.id).await, [STOPPED_SESSION]);
    app.servers
        .update(
            server.id,
            ServerPatch {
                api_key: Some(secret(DEFAULT_API_KEY)),
                ..ServerPatch::default()
            },
        )
        .await
        .expect("takes the key");
    app.expect_connected(server.id).await;
    app.settle(&mock, server.id).await;
    assert_eq!(app.names(server.id).await, [SESSION, STOPPED_SESSION]);
}

// ---- Events during a resync (R2, R3) -------------------------------------------

/// AC3 (R2): the list is the older one, whenever it arrives. The metadata is
/// changed behind the app's back, so that the list has something to bring.
#[tokio::test]
async fn events_during_a_slow_resync_are_applied_after_it_in_order() {
    let mock = mock().await;
    let (mut app, server) = App::second_run(&mock).await;
    app.change("UPDATE sessions SET metadata_json = NULL");
    hold_next_list(&mock);
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
    for next in ["STOPPED", "STARTING"] {
        let id = mock
            .emit(SESSION, "session.status", status(next))
            .expect("emit");
        app.handled(&id).await;
    }
    assert_eq!(
        app.session(server.id).await.status,
        SessionStatus::Working,
        "they wait for the list"
    );
    assert_eq!(statuses(&app.told()), [""; 0]);

    release_list(&mock).await;
    let mut told = Vec::new();
    while statuses(&told).last().map(String::as_str) != Some("STARTING") {
        told.push(app.event().await);
    }
    told.retain(
        |event| !matches!(event, UiEvent::SessionUpsert { session } if session.key.name != SESSION),
    );
    assert_eq!(
        statuses(&told),
        ["WORKING", "STOPPED", "STARTING"],
        "the list, then the events"
    );
    let row = app.session(server.id).await;
    assert_eq!(row.status, SessionStatus::Starting);
    assert!(row.metadata_json.is_some(), "the list was stored");
}

/// R1 with R2: what came before a lost connection is older than the list after
/// it, also when a resync was still waiting for its answer.
#[tokio::test]
async fn a_status_from_before_a_reconnect_never_beats_the_new_list() {
    let mock = mock().await;
    let (mut app, server) = App::second_run(&mock).await;
    hold_next_list(&mock);
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
    let id = mock
        .emit(SESSION, "session.status", status("STOPPED"))
        .expect("emit");
    app.handled(&id).await;
    app.reconnect(server.id).await;
    release_list(&mock).await;
    let mut told = Vec::new();
    while statuses(&told).last().map(String::as_str) != Some("WORKING") {
        told.push(app.event().await);
    }
    assert_eq!(statuses(&told), ["STOPPED", "WORKING"]);
    assert_eq!(app.session(server.id).await.status, SessionStatus::Working);
    assert_eq!(app.session(server.id).await.status_at, None);
}

/// More events than may wait: the socket waits with the rest, while another
/// server goes on, and nothing is lost.
#[tokio::test]
async fn a_burst_during_a_slow_resync_loses_nothing() {
    let (mock, other_mock) = (mock().await, self::mock().await);
    let (mut app, server) = App::second_run(&mock).await;
    hold_next_list(&mock);
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
    let other = app.connected(&other_mock).await;
    const BURST: usize = waha_ws::OUTPUT_CAPACITY + 10;
    for n in 0..BURST {
        mock.emit(SESSION, "session.status", status(&format!("STATUS_{n}")))
            .expect("emit");
    }
    for _ in 0..waha_ws::OUTPUT_CAPACITY {
        within("the first ones are passed on", app.outputs.recv()).await;
    }
    app.expect_silence(&mock, &other_mock, other.id).await;
    release_list(&mock).await;
    let last = format!("STATUS_{}", BURST - 1);
    let mut told = Vec::new();
    let reading = async {
        while statuses(&told).last() != Some(&last) {
            tokio::select! {
                Some(event) = app.events.recv() => {
                    let about = match &event {
                        UiEvent::SessionUpsert { session } => session.key.server,
                        UiEvent::SessionStatus { session, .. } => session.server,
                        _ => continue,
                    };
                    if about == server.id {
                        told.push(event);
                    }
                }
                Some(_) = app.outputs.recv() => {}
            }
        }
    };
    tokio::time::timeout(3 * WAIT, reading)
        .await
        .expect("all of them");
    // The list comes first.
    let told = statuses(&told).split_off(1);
    assert_eq!(told.len(), BURST);
    assert!((0..BURST).all(|n| told[n] == format!("STATUS_{n}")));
}

/// AC3 (M1-15b, R3): the list is the last word about a session that is gone.
/// Its STOPPED can arrive before the list or just after it. What says that
/// there is a session again counts.
#[tokio::test]
async fn a_removed_session_does_not_come_back_with_a_late_event() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    mock.remove_session(STOPPED_SESSION).expect("removes");
    app.told();
    pump.handle(WsOutput::Signal(WsSignal::Connected { server: server.id }))
        .await;
    pump.handle(status_event(STOPPED_SESSION, 1, status("STARTING")))
        .await;
    pump.handle(status_event(STOPPED_SESSION, 2, status("STOPPED")))
        .await;
    pump.handle(status_event("new", 3, status("STARTING")))
        .await;
    within("the resync ends", pump.await_resync()).await;
    assert_eq!(app.names(server.id).await, [SESSION, "new"]);
    let of_the_removed: Vec<UiEvent> = app
        .told()
        .into_iter()
        .filter(|event| format!("{event:?}").contains(STOPPED_SESSION))
        .collect();
    assert_eq!(of_the_removed, [removed(server.id, STOPPED_SESSION)]);

    pump.handle(status_event(STOPPED_SESSION, 2, status("STOPPED")))
        .await;
    assert_eq!(app.names(server.id).await, [SESSION, "new"], "still late");
    for next in ["STARTING", "STOPPED"] {
        pump.handle(status_event(STOPPED_SESSION, 4, status(next)))
            .await;
        let names = app.names(server.id).await;
        assert_eq!(names, [SESSION, "new", STOPPED_SESSION], "{next}");
    }
}

/// AC5 (M1-15b, R6): a passkey challenge and its confirmation code expire
/// quickly. What came before a lost connection is dropped, whatever the list
/// says, and what comes after it stays.
#[tokio::test]
async fn passkey_data_from_before_a_lost_connection_is_dropped() {
    const REQUIRED: &str = r#"[{ "name": "default", "status": "PASSKEY_REQUIRED" }]"#;
    const CONFIRMATION: &str =
        r#"[{ "name": "default", "status": "PASSKEY_CONFIRMATION_REQUIRED" }]"#;
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, _, _) = by_hand(&app, &mock).await;
    let failed = json!({ "status": "FAILED", "data": { "reason": { "event": "LoggedOut" } } });
    let data = async |app: &App, name: &str| {
        let mut rows = app.sessions(server.id).await;
        rows.retain(|row| row.key.name == name);
        rows.pop().expect("the session is stored").status_data_json
    };
    for (body, status, old, new) in [
        (
            REQUIRED,
            "PASSKEY_REQUIRED",
            json!({ "challenge": "OLD", "allowCredentials": [] }),
            json!({ "challenge": "NEW", "allowCredentials": [] }),
        ),
        (
            CONFIRMATION,
            "PASSKEY_CONFIRMATION_REQUIRED",
            json!({ "code": "1111" }),
            json!({ "code": "2222" }),
        ),
    ] {
        let url = other_web_server(body).await;
        let client = WahaClient::new(ClientConfig::new(url.parse().expect("a URL")));
        let client = client.expect("a client");
        let row = app.row(server.id).await;
        let mut pump = Pump::new(&app.servers.inner, &row, KeyScope::Admin, client);
        resync(&mut pump, server.id).await;
        let event = |later, data| {
            let payload = json!({ "status": status, "data": data });
            status_event(SESSION, later, payload)
        };
        pump.handle(event(10, old)).await;
        assert!(data(&app, SESSION).await.is_some(), "{status}");
        pump.handle(status_event("banned", 10, failed.clone()))
            .await;
        app.told();

        pump.handle(WsOutput::Signal(WsSignal::Disconnected {
            server: server.id,
            reason: DisconnectReason::PingTimeout,
        }))
        .await;
        pump.handle(WsOutput::Signal(WsSignal::Reconnected {
            server: server.id,
            gap_since: 1,
        }))
        .await;
        assert_eq!(data(&app, SESSION).await, None, "{status}");
        assert!(
            data(&app, "banned").await.is_some(),
            "a reason still stands"
        );
        let told = app.told();
        assert!(
            told.iter().any(|event| matches!(event,
                UiEvent::SessionStatus { session, data: StatusData::None, .. }
                    if session.name == SESSION)),
            "{told:?}"
        );

        pump.handle(event(20, new.clone())).await;
        within("the resync ends", pump.await_resync()).await;
        let stored = data(&app, SESSION).await.expect("the new data");
        let stored: serde_json::Value = serde_json::from_str(&stored).expect("JSON");
        assert_eq!(stored, new, "{status}");
    }
}

// ---- The account (R5) ------------------------------------------------------------

/// R5, and what `normalize` needs: the account of an event is stored, and its
/// two ids are known as one person, before anybody else gets the event. Also
/// while a resync is on its way, whose list may be older.
#[tokio::test]
async fn an_events_account_is_known_before_the_event_is_passed_on() {
    let mock = mock().await;
    let (mut app, server) = App::second_run(&mock).await;
    app.change("UPDATE sessions SET me_id = '22222222222@c.us', me_lid = NULL, me_pushname = 'Old'; DELETE FROM chat_aliases");
    hold_next_list(&mock);
    app.servers.connect_all().await.expect("starts");
    app.expect_connected(server.id).await;
    let id = mock
        .emit(SESSION, "presence.update", json!({ "id": ENGLISH_CHAT }))
        .expect("emit");
    app.handled(&id).await;
    let row = app.session(server.id).await;
    let text = |id: &Option<ChatId>| id.as_ref().map(ToString::to_string);
    assert_eq!(text(&row.me_id).as_deref(), Some(ME));
    assert_eq!(text(&row.me_lid).as_deref(), Some(ME_LID));
    assert_eq!(row.me_pushname.as_deref(), Some("Switchloft Mock"));
    let canonical = app
        .normalizer
        .canonical(&row.key, &ChatId::parse(ME_LID).expect("an id"))
        .await
        .expect("looks up");
    assert_eq!(canonical.to_string(), ME);
    let upserts: Vec<SessionView> = app
        .told()
        .into_iter()
        .filter_map(|event| match event {
            UiEvent::SessionUpsert { session } => Some(session),
            _ => None,
        })
        .collect();
    assert_eq!(upserts, [SessionView::of(&row, UnreadTotals::default())]);
    release_list(&mock).await;
}

/// R5 with R2: the list can be older than an event that arrives before it.
#[tokio::test]
async fn an_account_that_arrives_before_the_list_wins() {
    let mock = mock().await;
    let app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    pump.handle(WsOutput::Signal(WsSignal::Connected { server: server.id }))
        .await;
    let new = json!({ "id": "22222222222@c.us", "pushName": "New" });
    let event = Envelope {
        me: serde_json::from_value(new).expect("a me"),
        ..envelope()
    };
    pump.handle(WsOutput::Event(Box::new(event))).await;
    within("the resync ends", pump.await_resync()).await;
    let row = app.session(server.id).await;
    assert_eq!(row.me_id, ChatId::parse("22222222222@c.us").ok());
    assert_eq!(row.me_pushname.as_deref(), Some("New"));
}

/// The same without any event: the list names the account too.
#[tokio::test]
async fn a_resync_learns_the_two_ids_of_each_account() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    let session = app.session(server.id).await.key;
    let canonical = app
        .normalizer
        .canonical(&session, &ChatId::parse(ME_LID).expect("an id"))
        .await
        .expect("looks up");
    assert_eq!(canonical.to_string(), ME);
    app.told();
    resync(&mut pump, server.id).await;
    let told = app.told();
    assert!(
        matches!(&told[..], [UiEvent::ServerChanged { .. }]),
        "the connect, and no session: {told:?}"
    );
}

/// AC5 (M1-15b, R5): without the pair the account's own LID would stay a chat
/// of its own until the next connect.
#[tokio::test]
async fn a_pair_that_was_not_stored_is_stored_with_the_next_event() {
    let mock = mock().await;
    let app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    app.change(
        "CREATE TRIGGER refuse BEFORE INSERT ON chat_aliases
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    );
    let event = || event_of(json!({ "id": ME, "lid": ME_LID, "pushName": "Me" }));
    pump.handle(event()).await;
    assert_eq!(app.canonical_me(server.id).await, ME_LID);
    app.change("DROP TRIGGER refuse");
    pump.handle(event()).await;
    assert_eq!(app.canonical_me(server.id).await, ME);
}

/// AC2 (M1-15b, R2): the rest of the core stores an event's message under the
/// session's name. By the time it gets the event, the old account's chats are
/// gone from there.
#[tokio::test]
async fn the_chats_change_before_an_event_of_another_account_is_passed_on() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    app.add_chat(server.id, "mine").await;
    while app.outputs.try_recv().is_ok() {}
    pump.handle(event_of(json!({ "id": "22222222222@c.us" })))
        .await;
    let passed_on = app.outputs.try_recv().expect("the event");
    assert!(matches!(passed_on.output, WsOutput::Event(_)));
    assert_eq!(app.chats().await, [""; 0]);
    assert!(
        app.told().iter().any(|event| matches!(event,
            UiEvent::SessionUpsert { session } if session.me_id == ChatId::parse("22222222222@c.us").ok())),
        "the UI reads the chats again"
    );
    pump.handle(event_of(json!({ "id": ME, "lid": ME_LID })))
        .await;
    assert_eq!(app.chats().await, ["mine"]);
}

/// R2 (M1-15b): a list that was made before the login must not bring the old
/// account back, not even for a moment: a message of the new one could be
/// stored among its chats just then.
#[tokio::test]
async fn an_older_list_never_brings_the_old_account_back() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    app.add_chat(server.id, "mine").await;
    pump.handle(WsOutput::Signal(WsSignal::Connected { server: server.id }))
        .await;
    pump.handle(event_of(json!({ "id": "22222222222@c.us" })))
        .await;
    app.told();
    within("the resync ends", pump.await_resync()).await;
    assert_eq!(app.chats().await, [""; 0]);
    let accounts: Vec<_> = app
        .told()
        .into_iter()
        .filter_map(|event| match event {
            UiEvent::SessionUpsert { session } => session.me_id,
            _ => None,
        })
        .map(|id| id.to_string())
        .filter(|id| id == ME)
        .collect();
    assert_eq!(accounts, [""; 0], "the UI hears nothing of the old one");
}

// ---- What the server runs (R6) ------------------------------------------------------

/// AC4 (R6): somebody updated WAHA. The row, the UI and `caps` follow, and
/// what was learned about the old version doesn't count any more.
#[tokio::test]
async fn a_new_version_updates_the_server_and_what_caps_goes_by() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    let new = ServerFacts {
        id: server.id,
        engine: Engine::Noweb,
        version: Some("2026.11.1".parse().expect("a version")),
        tier: Tier::Plus,
    };
    let mut learned = LearnedSet::new(&new);
    learned.insert(Action::CreateChannel, Learned::Unsupported);
    SettingsLearnedStore::new(app.store.clone())
        .save(server.id, learned)
        .await
        .expect("saves");

    let event = Envelope {
        engine: Some(Engine::Noweb),
        environment: Some(environment("2026.11.1")),
        ..envelope()
    };
    pump.handle(WsOutput::Event(Box::new(event.clone()))).await;
    let row = app.row(server.id).await;
    assert_eq!(
        row,
        Server {
            engine: Engine::Noweb,
            version: new.version.clone(),
            tier: Tier::Plus,
            worker_id: Some("worker-2".to_owned()),
            ..server
        }
    );
    assert_eq!(app.told(), [changed(row, None, 0)]);
    assert_eq!(
        app.caps.can(&new, None, Action::CreateChannel),
        Capability::No(Reason::LearnedUnsupported),
        "caps has loaded what belongs to the new version"
    );
    pump.handle(WsOutput::Event(Box::new(event))).await;
    assert_eq!(app.told(), [], "the same again is no news");
}

/// R6 over a real socket: the first event after a connect.
#[tokio::test]
async fn the_first_event_fills_in_what_a_scoped_key_could_not_ask() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let server = app
        .added(add_scoped(mock.base_url(), Some(STOPPED_SESSION)))
        .await;
    assert_eq!((server.engine, &server.version), (Engine::Unknown, &None));
    app.expect_connected(server.id).await;
    let id = mock
        .emit(STOPPED_SESSION, "session.status", status("STARTING"))
        .expect("emit");
    app.handled(&id).await;
    let row = app.row(server.id).await;
    assert_eq!((row.engine, row.tier), (Engine::Gows, Tier::Core));
    assert_eq!(row.version.as_ref().map(|v| v.as_str()), Some("2026.10.1"));
    assert_eq!(row.worker_id.as_deref(), Some("waha-mock"));
}

/// An event that leaves something out, as older servers do, says nothing
/// about it. A version that is there and isn't a number makes it unknown, like
/// in a probe.
#[tokio::test]
async fn what_an_event_leaves_out_stays() {
    let mock = mock().await;
    let app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    let bare = WahaEnvironment {
        version: None,
        engine: Engine::Unknown,
        tier: Tier::Unknown,
        browser: None,
        platform: None,
        worker: None,
    };
    for (engine, environment) in [(None, None), (None, Some(bare.clone()))] {
        let event = Envelope {
            engine,
            environment,
            ..envelope()
        };
        pump.handle(WsOutput::Event(Box::new(event))).await;
        assert_eq!(app.row(server.id).await, server);
    }
    let event = Envelope {
        engine: Some(Engine::Unknown),
        environment: Some(WahaEnvironment {
            version: Some("latest".to_owned()),
            ..bare
        }),
        ..envelope()
    };
    pump.handle(WsOutput::Event(Box::new(event))).await;
    assert_eq!(
        app.row(server.id).await,
        Server {
            engine: Engine::Unknown,
            version: None,
            ..server
        },
        "an engine and a version this build doesn't know"
    );
}

/// M1-14 keeps the old socket open until the new URL is stored. What it says
/// after that is about the old address.
#[tokio::test]
async fn the_socket_of_the_old_url_does_not_say_what_the_new_one_runs() {
    let mock = mock().await;
    let app = App::start().await;
    let (_, mut pump, _) = by_hand(&app, &mock).await;
    app.change("UPDATE servers SET base_url = 'https://new.example.com'");
    let before = app.rows().await;
    let event = Envelope {
        environment: Some(environment("2026.11.1")),
        ..envelope()
    };
    pump.handle(WsOutput::Event(Box::new(event))).await;
    assert_eq!(app.rows().await, before);
}

/// The client decides by the version what it may ask: the timelock from
/// 2026.8.1. It knows the stored one from the start, and each new one.
#[tokio::test]
async fn the_rest_client_knows_the_servers_version() {
    let mock = mock().await;
    let app = App::start().await;
    let (mut row, _, client) = by_hand(&app, &mock).await;
    row.version = Some("2026.7.1".parse().expect("a version"));
    let mut pump = Pump::new(&app.servers.inner, &row, KeyScope::Admin, client.clone());
    let asked = || requests(&mock, "/api/sessions/default/timelock");
    let refused = client.timelock(SESSION).await;
    assert!(
        matches!(refused, Err(waha_api::ApiError::Unsupported { .. })),
        "{refused:?}"
    );
    assert_eq!(asked(), 0, "too old, so it isn't asked");
    let event = Envelope {
        environment: Some(environment("2026.8.1")),
        ..envelope()
    };
    pump.handle(WsOutput::Event(Box::new(event))).await;
    let _ = client.timelock(SESSION).await;
    assert_eq!(asked(), 1);
}

/// `caps` hears about a server before its first socket opens, also when none
/// can: its chats are there to be read.
#[tokio::test]
async fn what_was_learned_about_a_server_is_back_after_a_restart() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    let facts = ServerFacts {
        id: server.id,
        engine: server.engine,
        version: server.version.clone(),
        tier: server.tier,
    };
    let learned = SettingsLearnedStore::new(app.store.clone());
    app.caps
        .learn(
            &learned,
            &facts,
            Action::CreateChannel,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
    for has_key in [true, false] {
        if !has_key {
            let key_ref = KeyRef::for_server(&server.id);
            app.secrets.delete(&key_ref).expect("deletes");
        }
        app = app.restart();
        assert_eq!(
            app.caps.can(&facts, None, Action::CreateChannel),
            Capability::Yes,
            "not read yet"
        );
        app.servers.connect_all().await.expect("starts");
        assert_eq!(
            app.caps.can(&facts, None, Action::CreateChannel),
            Capability::No(Reason::LearnedUnsupported),
            "with a key: {has_key}"
        );
    }
}

// ---- The connection (R7, R9) ---------------------------------------------------------

/// AC6 (R7): the state after each signal, and what the UI hears. A refused key
/// is reported with every try, and told once.
#[tokio::test]
async fn the_ui_hears_about_each_new_state_of_a_connection() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    let id = server.id;
    let dropped = |reason: DisconnectReason| WsSignal::Disconnected { server: id, reason };
    let timeout = || DisconnectReason::PingTimeout;
    let refused = || DisconnectReason::HandshakeRejected { status: 503 };
    let reconnecting = |attempt, reason| Some(ServerState::Reconnecting { attempt, reason });
    let reopened = || WsSignal::Reconnected {
        server: id,
        gap_since: 1,
    };
    for (signal, expected) in [
        (
            WsSignal::Connected { server: id },
            Some(ServerState::Connected),
        ),
        (dropped(timeout()), reconnecting(1, timeout())),
        (dropped(refused()), reconnecting(2, refused())),
        (dropped(refused()), reconnecting(3, refused())),
        (reopened(), Some(ServerState::Connected)),
        (dropped(timeout()), reconnecting(1, timeout())),
        (
            dropped(DisconnectReason::Unauthorized),
            Some(ServerState::AuthFailed),
        ),
        (dropped(DisconnectReason::Unauthorized), None),
        (dropped(DisconnectReason::Forbidden), None),
        (dropped(refused()), reconnecting(5, refused())),
    ] {
        let what = format!("{signal:?}");
        pump.handle(WsOutput::Signal(signal)).await;
        let told: Vec<_> = app
            .told()
            .into_iter()
            .map(|event| match event {
                UiEvent::ServerChanged { server } => {
                    assert_eq!(server.server.id, id);
                    server.state.expect("a state")
                }
                other => panic!("{what}: {other:?}"),
            })
            .collect();
        assert_eq!(told, Vec::from_iter(expected.clone()), "{what}");
        let now = app.servers.state(id);
        assert_eq!(now, expected.or(Some(ServerState::AuthFailed)), "{what}");
    }
    assert!(app.row(id).await.last_seen_at.is_some());
}

/// AC6 (R7, R9, R11) over real sockets: a new server, its sessions with their
/// colors, then its connection.
#[tokio::test]
async fn adding_a_server_tells_the_ui_about_it_and_its_sessions() {
    let mock = mock().await;
    mock.fault("/ws", Fault::status(401).times(2))
        .expect("fault");
    let mut app = App::start().await;
    let server = app.added(add_server(mock.base_url())).await;
    assert_eq!(
        app.event().await,
        changed(server.clone(), Some(ServerState::Connecting), 2)
    );
    for (name, color) in [(SESSION, 0), (STOPPED_SESSION, 1)] {
        let UiEvent::SessionUpsert { session } = app.event().await else {
            panic!("a session");
        };
        assert_eq!(
            (session.key.name.as_str(), session.color),
            (name, Some(color))
        );
    }
    let state = async |app: &mut App| app.server_changed(server.id).await.1;
    assert_eq!(state(&mut app).await, Some(ServerState::AuthFailed));
    app.signal(server.id).await;
    app.servers.connect_all().await.expect("tries again");
    app.signal(server.id).await;
    app.servers.connect_all().await.expect("tries again");
    let (row, state) = app.server_changed(server.id).await;
    assert_eq!(
        state,
        Some(ServerState::Connected),
        "the second 401 is no news"
    );
    assert_eq!(row, app.row(server.id).await);
    assert!(row.last_seen_at.is_some(), "it was just seen");
}

/// A failed add leaves nothing behind (M1-14, R5), so the UI hears nothing.
#[tokio::test]
async fn an_add_that_fails_tells_the_ui_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    for step in [ProbeStep::SaveKey, ProbeStep::Connect] {
        let add = app.servers.add(
            add_server(mock.base_url()),
            panics_at((step, StepState::Done)),
        );
        within("the add fails", add)
            .await
            .expect_err("the callback panicked");
        assert_eq!(app.told(), [], "{step}");
    }
}

/// R9: what the user changes reaches every window, and so does a server that
/// can't connect.
#[tokio::test]
async fn the_ui_hears_about_a_rename_and_a_missing_key() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let rename = |name: &str| ServerPatch {
        name: Some(name.to_owned()),
        ..ServerPatch::default()
    };
    let renamed = app
        .servers
        .update(server.id, rename("Office"))
        .await
        .expect("renames");
    assert_eq!(
        app.told(),
        [changed(renamed.clone(), Some(ServerState::Connected), 2)]
    );
    let new_key = ServerPatch {
        api_key: Some(secret(DEFAULT_API_KEY)),
        ..ServerPatch::default()
    };
    let moved = app
        .servers
        .update(server.id, new_key)
        .await
        .expect("takes the key");
    assert_eq!(
        app.server_changed(server.id).await,
        (moved.clone(), Some(ServerState::Connecting))
    );
    let (_, state) = app.server_changed(server.id).await;
    assert_eq!(state, Some(ServerState::Connected));
    app.settle(&mock, server.id).await;

    let key_ref = KeyRef::all_for_server(&server.id)
        .into_iter()
        .find(|key_ref| Some(key_ref.as_str()) == moved.key_ref.as_deref());
    app.secrets
        .delete(&key_ref.expect("a key"))
        .expect("deletes");
    let mut app = app.restart();
    for expected in [1, 0] {
        app.servers.connect_all().await.expect("nothing crashes");
        let told = app.told();
        assert_eq!(told.len(), expected, "{told:?}");
        for event in told {
            let UiEvent::ServerChanged { server } = event else {
                panic!("{event:?}");
            };
            assert_eq!(server.state, Some(ServerState::KeyMissing));
            assert_eq!(server.server.name, "Office");
        }
    }
}

/// The row and the state come from two places, and two changes can happen at
/// once. The last event the UI gets says how it is in the end.
#[tokio::test]
async fn the_last_event_has_the_newest_name_and_state() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    let id = server.id;
    pump.handle(WsOutput::Signal(WsSignal::Connected { server: id }))
        .await;
    let refused = WsOutput::Signal(WsSignal::Disconnected {
        server: id,
        reason: DisconnectReason::Unauthorized,
    });
    let rename = ServerPatch {
        name: Some("Office".to_owned()),
        ..ServerPatch::default()
    };
    let (renamed, ()) = tokio::join!(app.servers.update(id, rename), pump.handle(refused));
    renamed.expect("renames");
    assert_eq!(
        app.told().pop(),
        Some(changed(app.row(id).await, Some(ServerState::AuthFailed), 0))
    );
    assert_eq!(app.row(id).await.name, "Office");
}

// ---- How many sessions a server has (spec M1-16) -----------------------------

/// `ServerDto.session_count` (spec M1-16): the UI hears it whenever it
/// changes, after the sessions themselves, and not when it doesn't.
#[tokio::test]
async fn the_ui_hears_how_many_sessions_a_server_has_when_that_changes() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    assert_eq!(app.told_counts(), [0, 2], "the connect, then its list");

    let event = |session: &str, at: i64, status: &str| {
        let body = json!({ "status": status });
        WsOutput::Event(Box::new(Envelope {
            session: session.to_owned(),
            timestamp: at,
            payload: Event::SessionStatus(serde_json::from_value(body).expect("a status")),
            ..envelope()
        }))
    };
    pump.handle(event("new", 1, "STARTING")).await;
    assert_eq!(app.told_counts(), [3], "a session nobody knew");
    pump.handle(event("new", 2, "WORKING")).await;
    assert_eq!(app.told_counts(), [0; 0], "only its status");

    resync(&mut pump, server.id).await;
    assert_eq!(app.told_counts(), [3, 2], "the list doesn't have it");
}

/// `session_count` (spec M1-16) after empty lists (spec M1-15b, R1): a first
/// one deletes nothing, so the count stays. The second deletes every session,
/// and the UI hears 0 after the removals.
#[tokio::test]
async fn the_count_is_0_after_a_second_empty_list_and_unchanged_after_a_first() {
    let mock = mock().await;
    let mut app = App::start().await;
    let (server, mut pump, _) = by_hand(&app, &mock).await;
    resync(&mut pump, server.id).await;
    assert_eq!(app.sessions(server.id).await.len(), 2);
    for name in [SESSION, STOPPED_SESSION] {
        mock.remove_session(name).expect("removes");
    }

    app.told();
    resync(&mut pump, server.id).await;
    assert_eq!(
        app.told_counts(),
        [2],
        "only the connect: it may be starting"
    );
    resync(&mut pump, server.id).await;
    assert_eq!(
        app.told_counts(),
        [2, 0],
        "the connect, then the second list"
    );
    let listed = app.servers.list().await.expect("lists");
    let counts: Vec<_> = listed.iter().map(|view| view.session_count).collect();
    assert_eq!(counts, [0]);
}

/// What the UI asks for has the same parts as what it is told.
#[tokio::test]
async fn the_list_has_each_server_with_its_connection_and_its_sessions() {
    let mock = mock().await;
    let mut app = App::start().await;
    assert_eq!(app.servers.list().await.expect("lists"), []);
    let connected = app.connected(&mock).await;
    app.settle(&mock, connected.id).await;
    let other = Server {
        id: ServerId::new(),
        ..connected.clone()
    };
    let stored = other.clone();
    app.store
        .write(move |conn| servers::insert(conn, &stored))
        .await
        .expect("stores");

    let listed = app.servers.list().await.expect("lists");
    let view = |server, state, session_count| ServerView {
        server,
        state,
        session_count,
    };
    let first = view(app.row(connected.id).await, Some(ServerState::Connected), 2);
    assert_eq!(listed, [first.clone(), view(other.clone(), None, 0)]);
    assert_eq!(app.servers.view(first.server.clone()).await, first);
}

// ---- Removing a server (R9) ------------------------------------------------------------

fn removed(server: ServerId, name: &str) -> UiEvent {
    let name = name.to_owned();
    UiEvent::SessionRemoved {
        session: SessionKey { server, name },
    }
}

/// R9: the sessions go with their server, and the UI hears it about each one,
/// once it is so. It hears nothing about another server, and nothing when
/// there was nothing to remove.
#[tokio::test]
async fn a_remove_tells_the_ui_that_each_session_is_gone() {
    let (doomed_mock, kept_mock) = (mock().await, mock().await);
    let mut app = App::start().await;
    let doomed = app.connected(&doomed_mock).await;
    let kept = app.connected(&kept_mock).await;
    app.settle(&doomed_mock, doomed.id).await;
    app.settle(&kept_mock, kept.id).await;
    assert_eq!(app.names(doomed.id).await, [SESSION, STOPPED_SESSION]);

    app.servers.remove(doomed.id).await.expect("removes");
    for name in [SESSION, STOPPED_SESSION] {
        assert_eq!(app.event().await, removed(doomed.id, name));
        assert_eq!(app.names(doomed.id).await, [""; 0], "it is committed");
    }

    app.servers.remove(doomed.id).await.expect("nothing to do");
    let rename = ServerPatch {
        name: Some("Office".to_owned()),
        ..ServerPatch::default()
    };
    let server = app.servers.update(kept.id, rename).await.expect("renames");
    let state = Some(ServerState::Connected);
    assert_eq!(app.event().await, changed(server, state, 2));
    assert_eq!(app.names(kept.id).await, [SESSION, STOPPED_SESSION]);
}

/// What was stored just before the remove can still be on its way to a slow
/// UI. If it came last, the UI would show a session that is gone.
#[tokio::test]
async fn the_last_event_about_a_session_says_that_it_went_with_its_server() {
    let mock = mock().await;
    let mut app = App::with_a_slow_ui().await;
    let (server, _, client) = by_hand(&app, &mock).await;
    let id = server.id;
    let inner = &app.servers.inner;
    inner.states.tell(&inner.changes, id).await;
    // Not in the order of the names, which the remove goes by.
    let mut listed = client.list_sessions(false).await.expect("lists");
    listed.sort_by(|one, other| other.name.cmp(&one.name));
    let changes = inner.changes.clone();
    let storing = tokio::spawn(async move {
        changes
            .write(move |conn| Ok(((), sessions::reconcile(conn, id, listed, true, 0)?)))
            .await
    });
    within("the sessions are stored", async {
        while app.names(id).await.is_empty() {
            tokio::task::yield_now().await;
        }
    })
    .await;

    within("the remove finishes", app.servers.remove(id))
        .await
        .expect("removes");
    let mut told = Vec::new();
    for _ in 0..5 {
        told.push(match app.event().await {
            UiEvent::ServerChanged { .. } => "the server".to_owned(),
            UiEvent::SessionUpsert { session } => format!("{} is new", session.key.name),
            UiEvent::SessionRemoved { session } => format!("{} is gone", session.name),
            other => panic!("{other:?}"),
        });
    }
    assert_eq!(
        told,
        [
            "the server",
            "sales is new",
            "default is new",
            "default is gone",
            "sales is gone"
        ]
    );
    within("the write ends", storing)
        .await
        .expect("no panic")
        .expect("stores");
}

/// A stored session that can't be read must not keep its server in the list
/// for good.
#[tokio::test]
async fn a_server_with_a_session_that_does_not_decode_can_be_removed() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    app.change("UPDATE sessions SET me_id = 'nobody' WHERE name = 'default'");
    let id = server.id;
    let list = app
        .store
        .read(move |conn| sessions_repo::list_by_server(conn, id));
    let error = list.await.expect_err("the row doesn't decode");
    assert!(matches!(error, StoreError::Corrupt { .. }), "{error:?}");

    app.servers.remove(id).await.expect("removes");
    for name in [SESSION, STOPPED_SESSION] {
        assert_eq!(app.event().await, removed(id, name));
    }
    app.assert_nothing_stored("after the remove").await;
}

/// While the UI is slow, removing a server still works: nothing waits for the
/// UI with the list of sockets locked.
#[tokio::test]
async fn a_remove_does_not_wait_for_a_slow_ui() {
    let mock = mock().await;
    let app = App::with_a_slow_ui().await;
    let server = app.added(add_server(mock.base_url())).await;
    within("the remove finishes", app.servers.remove(server.id))
        .await
        .expect("removes");
    app.assert_nothing_stored("after the remove").await;
}

// ---- Secrets (R9) --------------------------------------------------------------------

thread_local! {
    /// What this thread has logged since [`capture_log`]. A test and the tasks
    /// it spawns run on one thread.
    static LOG: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

struct ThreadLog;

impl io::Write for ThreadLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.iter_mut().for_each(|log| log.extend(bytes)));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Keeps every line this thread logs from now on, at every level.
fn capture_log() {
    static SUBSCRIBER: Once = Once::new();
    // One for all tests: `tracing` remembers process-wide who listens.
    SUBSCRIBER.call_once(|| {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(|| ThreadLog)
            .init();
    });
    LOG.set(Some(Vec::new()));
}

fn captured_log() -> String {
    String::from_utf8(LOG.take().expect("a capture")).expect("UTF-8")
}

/// A config holds a proxy password and webhook keys, and a status a passkey
/// challenge. None of it is logged at any level, whatever goes wrong, and a
/// phone number only below `info`.
#[tokio::test]
async fn no_secret_of_a_session_is_ever_logged() {
    const LIST: &str = r#"[{ "name": "default", "status": "WORKING",
        "me": { "id": "11111111111@c.us", "lid": "100000000000001@lid" },
        "config": {
            "metadata": { "note": "METADATA-SECRET" },
            "proxy": { "server": "proxy:1", "password": "PROXY-SECRET" },
            "webhooks": [{ "url": "https://h", "hmac": { "key": "HMAC-SECRET" } }] } }]"#;
    const BROKEN: &str =
        r#"[{ "name": 5, "config": { "proxy": { "password": "PROXY-SECRET" } } }]"#;
    let mock = mock().await;
    let app = App::start().await;
    let (row, _, _) = by_hand(&app, &mock).await;
    capture_log();
    for body in [LIST, BROKEN] {
        let url = other_web_server(body).await;
        let client = WahaClient::new(ClientConfig::new(url.parse().expect("a URL")));
        let client = client.expect("a client");
        let mut pump = Pump::new(&app.servers.inner, &row, KeyScope::Admin, client);
        resync(&mut pump, row.id).await;
        let challenge = json!({ "status": "PASSKEY_REQUIRED",
                                "data": { "challenge": "CHALLENGE-SECRET" } });
        let event = || Envelope {
            me: serde_json::from_value(json!({ "id": ME, "pushName": "Me" })).expect("a me"),
            payload: Event::SessionStatus(
                serde_json::from_value(challenge.clone()).expect("a payload"),
            ),
            ..envelope()
        };
        pump.handle(WsOutput::Event(Box::new(event()))).await;
        // The next time, nothing can be stored.
        app.change(
            "CREATE TRIGGER refuse BEFORE UPDATE ON sessions
             BEGIN SELECT RAISE(ABORT, 'refused'); END;",
        );
        resync(&mut pump, row.id).await;
        let later = Envelope {
            timestamp: envelope().timestamp + 1,
            ..event()
        };
        pump.handle(WsOutput::Event(Box::new(later))).await;
        app.change("DROP TRIGGER refuse");
    }
    let log = captured_log();
    for line in [
        "the resynced sessions were not stored",
        "the sessions were not resynced",
        "what an event said was not stored",
    ] {
        assert!(log.contains(line), "{line}: {log}");
    }
    assert!(!log.contains("SECRET"), "{log}");
    for line in log.lines() {
        let is_private = line.contains("TRACE") || line.contains("DEBUG");
        assert!(is_private || !line.contains("1111111"), "{line}");
    }
}

// ---- Sleep (R8) ------------------------------------------------------------------------

/// AC5 (R8): after ten minutes every socket opens again at once. A tick that
/// is a second late does nothing.
#[tokio::test]
async fn after_a_sleep_every_socket_opens_again() {
    let mocks = [mock().await, mock().await];
    let (mut app, clock, mut hands) = App::on_a_fake_clock().await;
    let mut servers = Vec::new();
    for mock in &mocks {
        servers.push(app.connected(mock).await.id);
    }
    let sockets = || mocks.each_ref().map(|mock| requests(mock, "/ws"));
    hands.waiting().await;

    hands.tick(Duration::from_secs(6)).await;
    for (mock, server) in mocks.iter().zip(&servers) {
        app.settle(mock, *server).await;
    }
    assert_eq!(sockets(), [1, 1], "a late tick");

    hands.tick(Duration::from_secs(600)).await;
    let mut signals = Vec::new();
    while signals.len() < 4 {
        let item = within("both reconnect", app.outputs.recv())
            .await
            .expect("the channel is open");
        if let WsOutput::Signal(signal) = item.output {
            signals.push((item.server, signal));
        }
    }
    for id in servers {
        let of_server: Vec<&WsSignal> = signals
            .iter()
            .filter(|(server, _)| *server == id)
            .map(|(_, signal)| signal)
            .collect();
        assert!(
            matches!(
                of_server[..],
                [
                    WsSignal::Disconnected {
                        reason: DisconnectReason::ReconnectRequested,
                        ..
                    },
                    WsSignal::Reconnected { .. }
                ]
            ),
            "{of_server:?}"
        );
    }
    assert_eq!(sockets(), [2, 2]);

    // The OS can say so too, and sooner.
    clock.move_by(Duration::from_secs(60));
    app.servers.on_system_resume().await;
    for _ in 0..4 {
        loop {
            let item = within("both reconnect", app.outputs.recv()).await;
            if matches!(item.expect("open").output, WsOutput::Signal(_)) {
                break;
            }
        }
    }
    assert_eq!(sockets(), [3, 3]);
}

/// AC4 (M1-15b, R4): the OS and the timer notice the same wake-up, and either
/// can be first. The next one counts again.
#[tokio::test]
async fn one_wake_up_opens_each_socket_once() {
    let mock = mock().await;
    let (mut app, clock, mut hands) = App::on_a_fake_clock().await;
    let server = app.connected(&mock).await.id;
    let sockets = || requests(&mock, "/ws");
    hands.waiting().await;

    clock.move_by(Duration::from_secs(600));
    app.servers.on_system_resume().await;
    app.reopened(server).await;
    hands.tick(Duration::from_secs(5)).await;
    app.expect_the_same_socket(&mock, "the timer sees the same gap")
        .await;
    assert_eq!(sockets(), 2);

    hands.tick(Duration::from_secs(600)).await;
    app.reopened(server).await;
    app.servers.on_system_resume().await;
    app.expect_the_same_socket(&mock, "the OS is late").await;
    assert_eq!(sockets(), 3);

    clock.move_by(Duration::from_secs(600));
    app.servers.on_system_resume().await;
    app.reopened(server).await;
    assert_eq!(sockets(), 4, "it slept again");
}

/// The watch must not keep the sockets alive.
#[tokio::test]
async fn the_sleep_watch_ends_with_the_servers() {
    let mock = mock().await;
    let mut app = App::start().await;
    app.connected(&mock).await;
    let links = Arc::downgrade(&app.servers.inner.links);
    let App {
        servers,
        mut outputs,
        ..
    } = app;
    drop(servers);
    within("the channel closes", async {
        while outputs.recv().await.is_some() {}
    })
    .await;
    assert!(links.upgrade().is_none());
}
