//! The running core against `waha-mock`, a real `store.db` and keys in memory
//! (spec M1-16). Nothing here touches the OS keychain, and nothing sleeps.

use std::sync::PoisonError;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc as std_mpsc;
use std::time::Duration;

use serde_json::json;
use switchloft_store::repo::servers::{self as servers_repo, Server};
use switchloft_store::repo::sessions::{self as sessions_repo, Session};
use switchloft_store::repo::settings;
use switchloft_store::search::NORMALIZE_SETTINGS_KEY;
use switchloft_sys::secrets::MemoryStore;
use tokio::time::timeout;
use waha_mock::seed::{SESSION, STOPPED_SESSION};
use waha_mock::{DEFAULT_API_KEY, MockConfig, MockHandle, MockServer};
use waha_types::{Engine, SessionStatus, Tier};

use super::*;
use crate::caps::{Learned, LearnedSet, LearnedStore, Reason, ServerFacts, SettingsLearnedStore};
use crate::servers::{AddServer, ServerPatch, ServerState};

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop. Removal
/// errors are ignored: on Windows the store's writer thread can hold the files
/// for a moment after the store is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-app-{}-{}",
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

async fn mock() -> MockHandle {
    MockServer::start(MockConfig::default())
        .await
        .expect("the mock starts")
}

async fn start(dir: &TempDir) -> (App, mpsc::Receiver<UiEvent>) {
    start_with(dir, Keys::in_memory()).await
}

async fn start_with(dir: &TempDir, keys: Keys) -> (App, mpsc::Receiver<UiEvent>) {
    within("the core starts", App::start(&dir.0, keys))
        .await
        .expect("opens the store")
}

fn add(mock: &MockHandle) -> AddServer {
    AddServer::new(
        "req-1".to_owned(),
        None,
        mock.base_url().to_owned(),
        DEFAULT_API_KEY.to_owned(),
        None,
    )
}

fn server(n: u64) -> Server {
    Server {
        id: format!("{n:026}").parse().expect("a ULID"),
        name: format!("server {n}"),
        base_url: format!("http://127.0.0.1:{n}"),
        engine: Engine::Noweb,
        version: Some("2026.10.1".parse().expect("a version")),
        tier: Tier::Plus,
        worker_id: None,
        key_ref: None,
        key_scope: Some("admin".to_owned()),
        tls_mode: None,
        insecure_http: false,
        ssh_profile_id: None,
        last_seen_at: None,
    }
}

fn session(server: ServerId, name: &str, config: Option<Value>) -> Session {
    Session {
        key: SessionKey {
            server,
            name: name.to_owned(),
        },
        status: SessionStatus::Working,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
        me_pushname: None,
        metadata_json: None,
        config_json: config.map(|config| config.to_string()),
        config_hash: None,
        color: None,
        last_activity_at: None,
        me_jid: None,
        assigned_worker: None,
        me_restrictions_json: None,
    }
}

/// A database with these rows, closed again.
async fn seeded(servers: Vec<Server>, sessions: Vec<Session>) -> TempDir {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).await.expect("opens");
    store
        .write(move |conn| {
            for server in &servers {
                servers_repo::insert(conn, server)?;
            }
            for session in &sessions {
                sessions_repo::upsert(conn, session)?;
            }
            Ok(())
        })
        .await
        .expect("stores");
    dir
}

// ---- The keychain ------------------------------------------------------------

/// The real keychain must never be opened without a reason: an app without a
/// server has none. That is what keeps tests of the whole app away from it.
#[tokio::test]
async fn the_keychain_is_opened_for_the_first_key_and_only_once() {
    let opened = Arc::new(AtomicUsize::new(0));
    let opens = Arc::clone(&opened);
    let keys = Keys(Arc::new(OpenLater::new(move || {
        opens.fetch_add(1, Ordering::SeqCst);
        Ok(MemoryStore::default())
    })));
    let dir = TempDir::new();
    let (app, _events) = start_with(&dir, keys).await;
    app.servers().connect_all().await.expect("no server");
    assert_eq!(app.servers().list().await.expect("lists"), []);
    let bad_url = AddServer::new(
        "req-1".to_owned(),
        None,
        "http://".to_owned(),
        "key".to_owned(),
        None,
    );
    app.servers()
        .add(bad_url, |_, _| {})
        .await
        .expect_err("not a URL");
    assert_eq!(opened.load(Ordering::SeqCst), 0, "there is no key to keep");

    let mock = mock().await;
    let added = within("the add", app.servers().add(add(&mock), |_, _| {}))
        .await
        .expect("adds");
    app.servers().remove(added.id).await.expect("removes");
    assert_eq!(opened.load(Ordering::SeqCst), 1);
}

/// The bridge has the key as text for a moment, and hands it over here.
#[tokio::test]
async fn a_key_given_as_text_is_stored_in_the_keychain() {
    let store = Arc::new(MemoryStore::default());
    let stored = |id: &ServerId| {
        KeyRef::all_for_server(id)
            .iter()
            .filter_map(|key_ref| store.get(key_ref).expect("reads"))
            .map(|key| key.expose().to_owned())
            .collect::<Vec<_>>()
    };
    let dir = TempDir::new();
    let (app, _events) = start_with(&dir, Keys(Arc::clone(&store) as Arc<dyn SecretStore>)).await;
    let mock = mock().await;
    let added = within("the add", app.servers().add(add(&mock), |_, _| {}))
        .await
        .expect("adds");
    assert_eq!(stored(&added.id), [DEFAULT_API_KEY]);

    let patch = ServerPatch::new(
        Some("Office".to_owned()),
        None,
        Some(format!(" {DEFAULT_API_KEY}\n")),
    );
    let changed = within("the update", app.servers().update(added.id, patch))
        .await
        .expect("updates");
    assert_eq!(changed.name, "Office");
    assert_ne!(changed.key_ref, added.key_ref, "it is stored again");
    assert_eq!(stored(&added.id), [DEFAULT_API_KEY]);
}

// ---- Starting ------------------------------------------------------------------

/// R2: what is stored is there at once, also without a network. A session's
/// config stays inside: it can hold a proxy password.
#[tokio::test]
async fn the_stored_servers_and_sessions_are_there_after_a_start() {
    let (one, two) = (server(1), server(2));
    let config = json!({ "proxy": { "password": "PROXY-PASSWORD" } });
    let dir = seeded(
        vec![two.clone(), one.clone()],
        vec![
            session(one.id, "work", Some(config)),
            session(one.id, "default", None),
            session(two.id, "default", None),
        ],
    )
    .await;
    let (app, _events) = start(&dir).await;

    let listed = app.servers().list().await.expect("lists");
    let listed: Vec<_> = listed
        .into_iter()
        .map(|view| (view.server, view.state, view.session_count))
        .collect();
    assert_eq!(listed, [(one.clone(), None, 2), (two.clone(), None, 1)]);

    let names = async |server| {
        let sessions = app.sessions(server).await.expect("lists");
        assert!(!format!("{sessions:?}").contains("PROXY-PASSWORD"));
        sessions
            .into_iter()
            .map(|session| (session.key.server, session.key.name))
            .collect::<Vec<_>>()
    };
    let expected = [(one.id, "default"), (one.id, "work"), (two.id, "default")];
    let expected = expected.map(|(server, name)| (server, name.to_owned()));
    assert_eq!(names(None).await, expected);
    assert_eq!(names(Some(one.id)).await, expected[..2]);
    assert_eq!(names(Some(server(3).id)).await, []);
}

/// Spec M2-03b, R1: a Delete's mark lasts until the app starts again. No
/// late event of the deleted session outlives the app, and a session created
/// again under that name while the app was closed must store its events
/// before the first list arrives.
#[tokio::test]
async fn a_start_forgets_the_marks_of_deleted_sessions() {
    let one = server(1);
    let dir = seeded(vec![one.clone()], Vec::new()).await;
    let key = SessionKey {
        server: one.id,
        name: "default".to_owned(),
    };
    {
        let store = Store::open(&dir.0).await.expect("opens");
        let marked = key.clone();
        let stored = store
            .write(move |conn| {
                sessions_repo::mark_deleted(conn, &marked, 1_767_225_647_123)?;
                sessions_repo::is_deleted(conn, &marked)
            })
            .await
            .expect("marks");
        assert!(stored, "the earlier run marked it");
    }
    let (app, _events) = start(&dir).await;

    let marked = app
        .store
        .read(move |conn| sessions_repo::is_deleted(conn, &key))
        .await
        .expect("reads");
    assert!(!marked, "the mark of the earlier run is gone");
}

/// A keychain can ask the user for access and wait for the answer. What was
/// learned about a server counts before that.
#[tokio::test]
async fn what_was_learned_is_known_before_any_key_is_read() {
    struct Waits(std::sync::Mutex<std_mpsc::Receiver<()>>);
    impl SecretStore for Waits {
        fn put(&self, _: &KeyRef, _: &Secret) -> Result<(), SecretError> {
            Ok(())
        }
        fn get(&self, _: &KeyRef) -> Result<Option<Secret>, SecretError> {
            let answer = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = answer.recv_timeout(WAIT);
            Ok(None)
        }
        fn delete(&self, _: &KeyRef) -> Result<(), SecretError> {
            Ok(())
        }
    }

    let row = Server {
        key_ref: Some(KeyRef::for_server(&server(1).id).to_string()),
        ..server(1)
    };
    let facts = ServerFacts {
        id: row.id,
        engine: row.engine,
        version: row.version.clone(),
        tier: row.tier,
    };
    let dir = seeded(vec![row.clone()], vec![session(row.id, "default", None)]).await;
    let mut learned = LearnedSet::new(&facts);
    learned.insert(Action::PinMessage, Learned::Unsupported);
    let store = Store::open(&dir.0).await.expect("opens");
    SettingsLearnedStore::new(store)
        .save(row.id, learned)
        .await
        .expect("saves");

    let (answer, waits) = std_mpsc::channel();
    let keys = Keys(Arc::new(Waits(std::sync::Mutex::new(waits))));
    let (app, _events) = start_with(&dir, keys).await;
    let key = SessionKey {
        server: row.id,
        name: "default".to_owned(),
    };
    let asked = async {
        let caps = app.capabilities(key).await.expect("reads");
        // Lets the keychain answer.
        drop(answer);
        caps.expect("the session is there")
    };
    let (connected, caps) = tokio::join!(app.servers().connect_all(), asked);
    connected.expect("a key that is missing stops nothing");
    assert!(
        caps.contains(&(
            Action::PinMessage,
            Capability::No(Reason::LearnedUnsupported)
        )),
        "{caps:?}"
    );
    assert_eq!(app.servers().state(row.id), Some(ServerState::KeyMissing));
}

/// R1: one answer per action, by the server and by the session's own config.
#[tokio::test]
async fn capabilities_go_by_the_server_and_the_sessions_config() {
    let row = server(1);
    let with_store = json!({ "noweb": { "store": { "enabled": true } } });
    let dir = seeded(
        vec![row.clone()],
        vec![
            session(row.id, "with store", Some(with_store)),
            session(row.id, "without", Some(json!({}))),
        ],
    )
    .await;
    let (app, _events) = start(&dir).await;
    let caps = async |name: &str| {
        let key = SessionKey {
            server: row.id,
            name: name.to_owned(),
        };
        app.capabilities(key).await.expect("reads")
    };

    let with_store = caps("with store").await.expect("the session is there");
    let actions: Vec<_> = with_store.iter().map(|(action, _)| *action).collect();
    assert_eq!(actions, Action::ALL);
    assert_eq!(with_store[0], (Action::ChatsApi, Capability::Yes));
    let without = caps("without").await.expect("the session is there");
    assert_eq!(
        without[0],
        (Action::ChatsApi, Capability::No(Reason::SessionConfig))
    );
    assert_eq!(caps("gone").await, None);
}

// ---- Events --------------------------------------------------------------------

/// Ingest stores a socket's messages and group events and ignores the rest
/// (spec M3-04, R1); nothing uses presence events yet. A full channel would
/// hold the socket up, and with it the sessions. So more of them than the
/// channel holds go through, and the event after them still counts.
#[tokio::test]
async fn events_that_nothing_uses_yet_hold_no_socket_up() {
    let dir = TempDir::new();
    let (app, mut events) = start(&dir).await;
    let mock = mock().await;
    within("the add", app.servers().add(add(&mock), |_, _| {}))
        .await
        .expect("adds");
    let mut until = async |what: &str, found: &dyn Fn(&UiEvent) -> bool| {
        within(what, async {
            while !found(&events.recv().await.expect("the core runs")) {}
        })
        .await;
    };
    until("the socket opens", &|event| {
        matches!(event, UiEvent::ServerChanged { server }
            if server.state == Some(ServerState::Connected))
    })
    .await;

    // Nothing is stored for these, so each one goes straight to the channel.
    for _ in 0..waha_ws::OUTPUT_CAPACITY + 50 {
        mock.emit(SESSION, "presence.update", json!({}))
            .expect("emits");
        // Lets the mock send it: it drops what a slow socket doesn't take.
        tokio::task::yield_now().await;
    }
    mock.emit(SESSION, "session.status", json!({ "status": "STARTING" }))
        .expect("emits");
    until("the status after them", &|event| {
        matches!(event, UiEvent::SessionStatus { status, .. }
            if *status == SessionStatus::Starting)
    })
    .await;
    let sessions = app.sessions(None).await.expect("lists");
    let names: Vec<_> = sessions.iter().map(|session| &session.key.name).collect();
    assert_eq!(names, [SESSION, STOPPED_SESSION]);
}

/// Spec M3-04, R1: a `message.any` from a server's socket goes through ingest
/// into the store, and the UI hears about the message and its chat.
#[tokio::test]
async fn a_message_from_the_socket_lands_in_the_store() {
    use switchloft_store::repo::messages;
    use waha_mock::seed::{ENGLISH_CHAT, ME};
    use waha_types::MessageId;

    let dir = TempDir::new();
    let (app, mut events) = start(&dir).await;
    let mock = mock().await;
    let added = within("the add", app.servers().add(add(&mock), |_, _| {}))
        .await
        .expect("adds");
    let mut until = async |what: &str, found: &dyn Fn(&UiEvent) -> bool| {
        within(what, async {
            while !found(&events.recv().await.expect("the core runs")) {}
        })
        .await;
    };
    until("the socket opens", &|event| {
        matches!(event, UiEvent::ServerChanged { server }
            if server.state == Some(ServerState::Connected))
    })
    .await;

    let id = format!("false_{ENGLISH_CHAT}_3EB0LIVE0001");
    mock.emit(
        SESSION,
        "message.any",
        json!({
            "id": id, "timestamp": mock.now_ms() / 1000, "from": ENGLISH_CHAT,
            "fromMe": false, "to": ME, "body": "straight from the socket",
            "hasMedia": false, "_data": {},
        }),
    )
    .expect("emits");
    let message_id = MessageId::parse(&id).expect("an id");
    let wanted = message_id.clone();
    until("the message", &move |event| {
        matches!(event, UiEvent::MessagesUpsert { messages }
            if messages.iter().any(|row| row.message.id == wanted))
    })
    .await;
    let key = SessionKey {
        server: added.id,
        name: SESSION.to_owned(),
    };
    let stored = app
        .store
        .read(move |conn| messages::get(conn, &key, &message_id))
        .await
        .expect("reads")
        .expect("the message is stored");
    assert_eq!(
        stored.message.body.as_deref(),
        Some("straight from the socket")
    );
    assert_eq!(stored.message.kind, "text");
    assert_eq!(stored.message.chat_id.to_string(), ENGLISH_CHAT);
}

// ---- Patches (spec M3-05) -----------------------------------------------------

/// The core with a server added on a mock that runs `engine`, once the
/// server's socket is open. `before` runs on the mock before the server is
/// added: what it sends then reaches no socket, but the session's first
/// sync pages what it stores, unless the session can't serve chats. A
/// message the core must never have stored goes in after
/// [`after_first_sync`] (spec M3-05b, R1).
async fn connected_to(
    dir: &TempDir,
    engine: waha_mock::Engine,
    before: impl FnOnce(&MockHandle),
) -> (App, mpsc::Receiver<UiEvent>, MockHandle, ServerId) {
    let (app, mut events) = start(dir).await;
    let config = MockConfig {
        engine,
        ..MockConfig::default()
    };
    let mock = MockServer::start(config).await.expect("the mock starts");
    before(&mock);
    let added = within("the add", app.servers().add(add(&mock), |_, _| {}))
        .await
        .expect("adds");
    within("the socket opens", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if matches!(&event, UiEvent::ServerChanged { server }
                if server.state == Some(ServerState::Connected))
            {
                return;
            }
        }
    })
    .await;
    (app, events, mock, added.id)
}

/// Returns once the session's first sync is `Live` and no sync task runs:
/// while the socket stays open, no sync step pages what the mock gets from
/// then on (spec M3-05b, R1). The events it read meanwhile are put back:
/// the receiver it returns has them first, in order, then whatever comes
/// after. So the test also reads the first sync's `MessagesUpsert`s after
/// it goes on, as on a machine where they reach the channel late (AC1).
async fn after_first_sync(
    app: &App,
    mut events: mpsc::Receiver<UiEvent>,
    session: &SessionKey,
) -> mpsc::Receiver<UiEvent> {
    use crate::sync::SyncPhase;

    let mut held = Vec::new();
    within("the first sync", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            let is_live = matches!(&event, UiEvent::SyncProgress {
                session: synced, chat: None, phase: SyncPhase::Live, ..
            } if synced == session);
            held.push(event);
            if is_live {
                return;
            }
        }
    })
    .await;
    // A gap that a socket opened during the first sync is filled after it,
    // by the same task.
    within("the sync's tasks", app.sync().settle()).await;
    let (replay, replayed) = mpsc::channel(held.len() + 64);
    for event in held {
        replay
            .try_send(event)
            .expect("the channel has room for each");
    }
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            if replay.send(event).await.is_err() {
                return;
            }
        }
    });
    replayed
}

/// The edit of a message the core never stored: `editedMessageId` is
/// `bare`, and the edit's own id is the action's.
fn edit_of(mock: &MockHandle, bare: &str, body: &str) -> Value {
    use waha_mock::seed::{ENGLISH_CHAT, ME};
    json!({
        "id": format!("false_{ENGLISH_CHAT}_3EB0EDITACTION"), "timestamp": mock.now_ms() / 1000,
        "from": ENGLISH_CHAT, "fromMe": false, "to": ME, "body": body, "hasMedia": false,
        "editedMessageId": bare, "_data": {},
    })
}

/// The message `bare` in the mock's English chat.
fn original(mock: &MockHandle, bare: &str) -> Value {
    use waha_mock::seed::{ENGLISH_CHAT, ME};
    json!({
        "id": format!("false_{ENGLISH_CHAT}_{bare}"), "timestamp": mock.now_ms() / 1000 - 60,
        "from": ENGLISH_CHAT, "fromMe": false, "to": ME, "body": "as first sent",
        "hasMedia": false, "_data": {},
    })
}

/// Puts the message `bare` in the mock's English chat, as a message that
/// came while no socket was open: no event tells of it. Call it after
/// [`after_first_sync`], so nothing pages it (spec M3-05b, R1).
fn only_the_mock_has(mock: &MockHandle, bare: &str) {
    mock.store_messages(SESSION, vec![original(mock, bare)])
        .expect("the mock stores the message");
}

/// Whether the core stored the message `bare` of the mock's English chat.
async fn is_stored(app: &App, key: &SessionKey, bare: &str) -> bool {
    use switchloft_store::repo::messages;
    use waha_mock::seed::ENGLISH_CHAT;
    use waha_types::MessageId;

    let id = MessageId::parse(&format!("false_{ENGLISH_CHAT}_{bare}")).expect("an id");
    let key = key.clone();
    app.store
        .read(move |conn| messages::get(conn, &key, &id))
        .await
        .expect("reads")
        .is_some()
}

/// A request's method, path and query.
type Asked = (String, String, Vec<(String, String)>);

/// The requests whose path names `bare`.
fn asked_for(mock: &MockHandle, bare: &str) -> Vec<Asked> {
    mock.requests()
        .into_iter()
        .filter(|request| request.path.contains(bare))
        .map(|request| (request.method, request.path, request.query))
        .collect()
}

/// AC5 (R9): on GOWS, an edit and a reaction for a message the core never
/// stored make one `chats/all/messages/{bareId}` call, without media. The
/// message goes in, and both apply to it.
#[tokio::test]
async fn on_gows_an_uncached_edit_fetches_its_message_once_and_applies() {
    use switchloft_store::repo::{messages, reactions};
    use waha_mock::seed::{ENGLISH_CHAT, ME};
    use waha_types::MessageId;

    let bare = "3EB0UNCACHED01";
    let dir = TempDir::new();
    let (app, events, mock, server) = connected_to(&dir, waha_mock::Engine::Gows, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    let mut events = after_first_sync(&app, events, &key).await;
    only_the_mock_has(&mock, bare);
    assert!(
        !is_stored(&app, &key, bare).await,
        "the core never stored it"
    );
    let id = format!("false_{ENGLISH_CHAT}_{bare}");
    mock.emit(
        SESSION,
        "message.edited",
        edit_of(&mock, bare, "edited on the phone"),
    )
    .expect("emits");
    mock.emit(
        SESSION,
        "message.reaction",
        json!({
            "id": format!("false_{ENGLISH_CHAT}_3EB0REACTION"), "from": ENGLISH_CHAT,
            "fromMe": false, "participant": ENGLISH_CHAT, "to": ME,
            "timestamp": mock.now_ms() / 1000, "reaction": { "text": "👍", "messageId": id },
        }),
    )
    .expect("emits");

    let wanted = MessageId::parse(&id).expect("an id");
    within("both patches", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if let UiEvent::MessagePatch { message, reactions } = &event
                && message.message.id == wanted
                && message.message.body.as_deref() == Some("edited on the phone")
                && reactions.len() == 1
            {
                return;
            }
        }
    })
    .await;
    let (stored, reactions) = app
        .store
        .read(move |conn| {
            let row = messages::get(conn, &key, &wanted)?.expect("stored");
            let reactions = reactions::list(conn, row.pk)?;
            Ok((row, reactions))
        })
        .await
        .expect("reads");
    assert_eq!(stored.message.edited_at, Some(mock.now_ms() / 1000));
    assert_eq!(reactions[0].emoji, "👍");
    assert_eq!(
        asked_for(&mock, bare),
        [(
            "GET".to_owned(),
            format!("/api/{SESSION}/chats/all/messages/{bare}"),
            vec![
                ("downloadMedia".to_owned(), "false".to_owned()),
                ("merge".to_owned(), "true".to_owned())
            ],
        )]
    );
}

/// AC5 (R9): on WEBJS, an edit for a message the core never stored asks
/// nothing: WEBJS has no bare-id lookup. It applies when the message comes.
#[tokio::test]
async fn on_webjs_an_uncached_edit_waits_for_its_message_without_a_call() {
    use switchloft_store::repo::messages;
    use waha_mock::seed::ENGLISH_CHAT;
    use waha_types::MessageId;

    let bare = "3EB0UNCACHED02";
    let dir = TempDir::new();
    let (app, events, mock, server) = connected_to(&dir, waha_mock::Engine::Webjs, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    // The message comes after the edit: no page of the first sync has it.
    let mut events = after_first_sync(&app, events, &key).await;
    mock.emit(
        SESSION,
        "message.edited",
        edit_of(&mock, bare, "edited on the phone"),
    )
    .expect("emits");
    mock.emit(SESSION, "message.any", original(&mock, bare))
        .expect("emits");
    let id = MessageId::parse(&format!("false_{ENGLISH_CHAT}_{bare}")).expect("an id");
    let wanted = id.clone();
    within("the message", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if let UiEvent::MessagesUpsert { messages } = &event
                && messages.iter().any(|row| row.message.id == wanted)
            {
                return;
            }
        }
    })
    .await;
    let stored = app
        .store
        .read(move |conn| messages::get(conn, &key, &id))
        .await
        .expect("reads")
        .expect("stored");
    assert_eq!(stored.message.body.as_deref(), Some("edited on the phone"));
    assert_eq!(asked_for(&mock, bare), []);
}

/// Waits for a `MessagesUpsert` that holds the message `id`, unless `seen`
/// has it, and keeps every message the events hold in `seen`.
async fn upserted(
    events: &mut mpsc::Receiver<UiEvent>,
    seen: &mut Vec<crate::events::StoredMessage>,
    id: &waha_types::MessageId,
) {
    within("the message", async {
        while !seen.iter().any(|row| row.message.id == *id) {
            if let UiEvent::MessagesUpsert { messages } =
                events.recv().await.expect("the core runs")
            {
                seen.extend(messages);
            }
        }
    })
    .await;
}

/// Checks that the core never asks the mock for the message `bare`, which
/// the mock has and the core never stored: first by the servers' own fetch,
/// awaited, which is what ingest calls; then end to end, where an edit of
/// it waits for it and applies when it comes: the last row the events
/// showed for it (spec M3-05b, R2), and the row the store has, are edited.
async fn never_asks_for(
    app: &App,
    events: &mut mpsc::Receiver<UiEvent>,
    mock: &MockHandle,
    key: SessionKey,
    bare: &str,
) {
    use switchloft_store::repo::messages;
    use waha_mock::seed::ENGLISH_CHAT;
    use waha_types::MessageId;

    use crate::sync::patches::{Fetch, Route};

    assert!(
        !is_stored(app, &key, bare).await,
        "the core never stored it"
    );
    let fetched = app
        .servers()
        .downgrade()
        .message(key.clone(), Route::BareId(bare.to_owned()))
        .await;
    assert!(fetched.is_none(), "the registry says no");
    assert_eq!(asked_for(mock, bare), []);

    mock.emit(
        SESSION,
        "message.edited",
        edit_of(mock, bare, "edited on the phone"),
    )
    .expect("emits");
    // A message after the edit, then the one it edits: a fetch, if ingest
    // made one, would most likely show by then. Only the awaited check
    // above is sure.
    let later = original(mock, &format!("{bare}LATER"));
    let later_id = MessageId::parse(later["id"].as_str().expect("an id")).expect("an id");
    mock.emit(SESSION, "message.any", later).expect("emits");
    let mut seen = Vec::new();
    upserted(events, &mut seen, &later_id).await;
    mock.emit(SESSION, "message.any", original(mock, bare))
        .expect("emits");
    let id = MessageId::parse(&format!("false_{ENGLISH_CHAT}_{bare}")).expect("an id");
    upserted(events, &mut seen, &id).await;
    assert_eq!(asked_for(mock, bare), []);
    // The last row for it, not the first.
    let stored = seen
        .iter()
        .rev()
        .find(|row| row.message.id == id)
        .expect("seen");
    assert_eq!(stored.message.body.as_deref(), Some("edited on the phone"));
    // And as the store has it.
    let stored = app
        .store
        .read(move |conn| messages::get(conn, &key, &id))
        .await
        .expect("reads")
        .expect("stored");
    assert_eq!(stored.message.body.as_deref(), Some("edited on the phone"));
}

/// R9: on NOWEB without its store (the mock's session config doesn't turn
/// `noweb.store.enabled` on), an edit for a message the core never stored
/// asks nothing: the capability registry says the chats API isn't there,
/// though the mock would answer. It applies when the message comes.
#[tokio::test]
async fn on_noweb_without_its_store_an_uncached_edit_makes_no_call() {
    use crate::caps::{Action, Capability};

    let bare = "3EB0UNCACHED03";
    let dir = TempDir::new();
    let (app, mut events, mock, server) = connected_to(&dir, waha_mock::Engine::Noweb, |mock| {
        mock.emit(SESSION, "message.any", original(mock, bare))
            .expect("the mock stores the message");
    })
    .await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    let (server_facts, session_facts) = app
        .servers()
        .facts(key.clone())
        .await
        .expect("reads")
        .expect("the session is stored");
    assert_eq!(
        app.servers()
            .caps()
            .can(&server_facts, Some(&session_facts), Action::ChatsApi),
        Capability::No(Reason::SessionConfig),
        "the store is off"
    );
    never_asks_for(&app, &mut events, &mock, key, bare).await;
}

/// R9: on GOWS, once the registry learned that the server has no
/// `chats/all` lookup, an edit for a message the core never stored asks
/// nothing, though the chats API is there. It applies when the message
/// comes.
#[tokio::test]
async fn on_gows_without_the_bare_id_lookup_an_uncached_edit_makes_no_call() {
    use crate::caps::{Action, Capability};

    let bare = "3EB0UNCACHED05";
    let dir = TempDir::new();
    let (app, events, mock, server) = connected_to(&dir, waha_mock::Engine::Gows, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    let mut events = after_first_sync(&app, events, &key).await;
    only_the_mock_has(&mock, bare);
    let (server_facts, session_facts) = app
        .servers()
        .facts(key.clone())
        .await
        .expect("reads")
        .expect("the session is stored");
    let caps = app.servers().caps();
    caps.learn(
        &SettingsLearnedStore::new(app.store.clone()),
        &server_facts,
        Action::GapFillAllMessages,
        Learned::Unsupported,
    )
    .await
    .expect("learns");
    let can = |action| caps.can(&server_facts, Some(&session_facts), action);
    assert_eq!(can(Action::ChatsApi), Capability::Yes);
    assert_eq!(
        can(Action::GapFillAllMessages),
        Capability::No(Reason::LearnedUnsupported)
    );
    never_asks_for(&app, &mut events, &mock, key, bare).await;
}

/// AC5 (R9): on WEBJS, a reaction to a message the core never stored makes
/// one `GET /api/{session}/chats/{chat}/messages/{fullId}` call, without
/// media: the reaction names the full id. The message goes in, and the
/// reaction applies to it.
#[tokio::test]
async fn on_webjs_an_uncached_reaction_fetches_its_message_by_full_id() {
    use switchloft_store::repo::reactions;
    use waha_mock::seed::{ENGLISH_CHAT, ME};
    use waha_types::MessageId;

    let bare = "3EB0UNCACHED04";
    let dir = TempDir::new();
    let (app, events, mock, server) = connected_to(&dir, waha_mock::Engine::Webjs, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    let mut events = after_first_sync(&app, events, &key).await;
    only_the_mock_has(&mock, bare);
    assert!(
        !is_stored(&app, &key, bare).await,
        "the core never stored it"
    );
    let id = format!("false_{ENGLISH_CHAT}_{bare}");
    mock.emit(
        SESSION,
        "message.reaction",
        json!({
            "id": format!("false_{ENGLISH_CHAT}_3EB0REACTION04"), "from": ENGLISH_CHAT,
            "fromMe": false, "participant": ENGLISH_CHAT, "to": ME,
            "timestamp": mock.now_ms() / 1000, "reaction": { "text": "🎉", "messageId": id },
        }),
    )
    .expect("emits");

    let wanted = MessageId::parse(&id).expect("an id");
    let patched = within("the reaction", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if let UiEvent::MessagePatch { message, reactions } = event
                && message.message.id == wanted
                && !reactions.is_empty()
            {
                return message;
            }
        }
    })
    .await;
    let reactions = app
        .store
        .read(move |conn| reactions::list(conn, patched.pk))
        .await
        .expect("reads");
    let emojis: Vec<&str> = reactions.iter().map(|r| r.emoji.as_str()).collect();
    assert_eq!(emojis, ["🎉"]);
    let asked: Vec<Asked> = asked_for(&mock, bare)
        .into_iter()
        .map(|(method, path, query)| (method, path.replace("%40", "@"), query))
        .collect();
    assert_eq!(
        asked,
        [(
            "GET".to_owned(),
            format!("/api/{SESSION}/chats/{ENGLISH_CHAT}/messages/{id}"),
            vec![
                ("downloadMedia".to_owned(), "false".to_owned()),
                ("merge".to_owned(), "true".to_owned())
            ],
        )]
    );
}

// ---- Unread counts (spec M3-07) ---------------------------------------------------

/// Test plan (R1, R2, R4, R6, R7, R5): messages from the mock's socket while
/// the chat in view changes. One counts with nothing in view, one in the chat
/// in view doesn't, one in another chat does with its mention of the
/// account, and one in that chat counts again once the window is hidden. Each
/// change comes as the session's totals; the listed sessions and the summary
/// say the same, and a reset lowers them.
#[tokio::test]
async fn unread_counts_follow_the_chat_in_view() {
    use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, ME};
    use waha_types::MessageId;

    use crate::unread::UnreadTotals;

    let dir = TempDir::new();
    let (app, events, mock, server) = connected_to(&dir, waha_mock::Engine::Gows, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    // The first sync is over before each message comes: `emit` waits for
    // the message's `MessagesUpsert`, and a page of the first sync that
    // stored it first would bring that before its socket copy counts it
    // (spec M3-05b, AC3; M3-07b).
    let mut events = after_first_sync(&app, events, &key).await;
    let chat = |id: &str| ChatRef {
        session: key.clone(),
        chat_id: id.parse().expect("a chat id"),
    };
    let (english, arabic) = (chat(ENGLISH_CHAT), chat(ARABIC_CHAT));
    let mut emit = async |bare: &str, from: &str, body: &str| -> MessageId {
        let id = format!("false_{from}_{bare}");
        mock.emit(
            SESSION,
            "message.any",
            json!({
                "id": id, "timestamp": mock.now_ms() / 1000, "from": from, "fromMe": false,
                "to": ME, "body": body, "hasMedia": false, "_data": {},
            }),
        )
        .expect("emits");
        let id = MessageId::parse(&id).expect("an id");
        let mut seen = Vec::new();
        upserted(&mut events, &mut seen, &id).await;
        id
    };
    let totals = |chats, messages, mentions| UnreadTotals {
        chats,
        messages,
        mentions,
    };
    let counts = async |chat: &ChatRef| {
        let chat = chat.clone();
        let row = app
            .store
            .read(move |conn| {
                switchloft_store::repo::chats::get(conn, &chat.session, &chat.chat_id)
            })
            .await
            .expect("reads")
            .expect("stored");
        (row.chat.unread, row.chat.unread_mentions)
    };

    emit("3EB0UNREAD01", ENGLISH_CHAT, "nothing in view").await;
    assert_eq!(counts(&english).await, (1, 0), "nothing was in view");

    app.set_window(WindowState {
        visible: true,
        focused_chat: Some(english.clone()),
    });
    emit("3EB0UNREAD02", ENGLISH_CHAT, "in view").await;
    assert_eq!(counts(&english).await, (1, 0), "it was in view");

    emit("3EB0UNREAD03", ARABIC_CHAT, "@11111111111 look").await;
    assert_eq!(counts(&arabic).await, (1, 1), "another chat, and a mention");

    app.set_window(WindowState {
        visible: false,
        focused_chat: Some(english.clone()),
    });
    emit("3EB0UNREAD04", ENGLISH_CHAT, "hidden").await;
    assert_eq!(counts(&english).await, (2, 0), "the window was hidden");

    let expected = totals(2, 3, 1);
    let listed = app.sessions(Some(server)).await.expect("lists");
    let listed: Vec<_> = listed
        .into_iter()
        .map(|session| (session.key.name, session.unread))
        .collect();
    assert_eq!(
        listed,
        [
            (SESSION.to_owned(), expected),
            (STOPPED_SESSION.to_owned(), UnreadTotals::default())
        ]
    );
    let summary = app.unread_summary().await.expect("reads");
    assert_eq!(
        summary.per_session,
        [
            (key.clone(), expected),
            (
                SessionKey {
                    server,
                    name: STOPPED_SESSION.to_owned()
                },
                UnreadTotals::default()
            )
        ]
    );
    assert_eq!(summary.total, expected);

    assert!(app.reset_unread(english).await.expect("resets"));
    let lower = totals(1, 1, 1);
    within("the lower totals", async {
        loop {
            if let UiEvent::SessionUpsert { session } = events.recv().await.expect("the core runs")
                && session.key == key
                && session.unread == lower
            {
                return;
            }
        }
    })
    .await;
    assert_eq!(app.unread_summary().await.expect("reads").total, lower);
}

/// Every writer of the running core tells in one order (see `Changes`):
/// ingest and the resets, the sessions of every server, and merges. So a
/// snapshot of a session that one of them read never reaches the UI after a
/// newer one that another stored.
#[tokio::test]
async fn every_writer_tells_in_one_order() {
    let dir = TempDir::new();
    let (app, _events) = start(&dir).await;
    let servers = app.servers.changes();
    assert!(servers.shares_order_with(&app.changes), "the sessions'");
    let merges = app.servers.normalizer().changes();
    assert!(merges.shares_order_with(&app.changes), "the merges'");
}

// ---- Settings -------------------------------------------------------------------

/// R1: the user's settings. What the core keeps in the same table can't be
/// seen or changed.
#[tokio::test]
async fn settings_are_the_users_and_never_the_cores() {
    let dir = TempDir::new();
    let (app, _events) = start(&dir).await;
    assert_eq!(app.settings().await.expect("reads"), []);
    for value in ["light", "dark"] {
        app.set_setting("appearance.theme".to_owned(), json!(value))
            .await
            .expect("stores");
    }
    let learned = format!("caps.learned.{}", server(1).id);
    let key = learned.clone();
    app.store
        .write(move |conn| settings::set(conn, &key, &json!({ "v": 1 })))
        .await
        .expect("stores");
    let theirs = [("appearance.theme".to_owned(), "\"dark\"".to_owned())];
    assert_eq!(app.settings().await.expect("reads"), theirs);

    for key in [NORMALIZE_SETTINGS_KEY, &learned] {
        let error = app
            .set_setting(key.to_owned(), json!(null))
            .await
            .expect_err("it belongs to the core");
        assert!(matches!(error, SettingError::Reserved), "{error:?}");
        let key = key.to_owned();
        let kept = app
            .store
            .read(move |conn| settings::get(conn, &key))
            .await
            .expect("reads");
        assert!(kept.is_some_and(|value| !value.is_null()));
    }
}

/// The mark of an empty list (spec M1-15b, R1) is the core's too. Set from
/// the UI, it would make the server's next empty list a second one, and that
/// deletes every session.
#[tokio::test]
async fn the_mark_of_an_empty_list_can_be_neither_seen_nor_set() {
    let dir = TempDir::new();
    let (app, _events) = start(&dir).await;
    let key = crate::sessions::empty_list_key(server(1).id);
    let error = app
        .set_setting(key.clone(), json!(true))
        .await
        .expect_err("it belongs to the core");
    assert!(matches!(error, SettingError::Reserved), "{error:?}");
    let read = key.clone();
    let stored = app
        .store
        .read(move |conn| settings::get(conn, &read))
        .await
        .expect("reads");
    assert_eq!(stored, None, "nothing was stored");

    app.store
        .write(move |conn| settings::set(conn, &key, &json!(true)))
        .await
        .expect("stores");
    assert_eq!(app.settings().await.expect("reads"), []);
}

// ---- The window ----------------------------------------------------------------

#[tokio::test]
async fn whoever_watches_the_window_sees_each_change() {
    let dir = TempDir::new();
    let (app, _events) = start(&dir).await;
    let mut window = app.window();
    assert!(window.borrow_and_update().visible, "it starts on screen");
    let chat = ChatRef {
        session: session(server(1).id, "default", None).key,
        chat_id: "15550001111@c.us".parse().expect("an id"),
    };
    app.set_window(WindowState {
        visible: false,
        focused_chat: Some(chat.clone()),
    });
    within("the change", window.changed())
        .await
        .expect("the core runs");
    let now = window.borrow_and_update().clone();
    assert_eq!((now.visible, now.focused_chat), (false, Some(chat)));
}

/// The presence policy and sync both watch the one `Changes`: each event
/// goes to both, presence first (spec M3-19, R3; M3-06b, R4).
#[test]
fn both_watchers_hear_each_event_in_order() {
    let heard = Arc::new(std::sync::Mutex::new(Vec::new()));
    let watcher = |name: &'static str| -> Watcher {
        let heard = Arc::clone(&heard);
        Arc::new(move |_| {
            heard
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(name);
        })
    };
    let watch = both(watcher("presence"), watcher("sync"));
    let event = UiEvent::SessionRemoved {
        session: SessionKey {
            server: ServerId::new(),
            name: SESSION.to_owned(),
        },
    };
    watch(&event);
    watch(&event);
    assert_eq!(
        *heard.lock().unwrap_or_else(PoisonError::into_inner),
        ["presence", "sync", "presence", "sync"]
    );
}

/// Spec M3-08: the running core reads the inbox and a thread from what its
/// first sync stored, and marks a chat read on its server.
#[tokio::test]
async fn the_inbox_and_its_threads_read_what_the_first_sync_stored() {
    use waha_mock::seed::ENGLISH_CHAT;

    use crate::inbox::{Direction, InboxQuery};
    use crate::sync::SyncPhase;

    let dir = TempDir::new();
    let (app, mut events, mock, server) = connected_to(&dir, waha_mock::Engine::Gows, |_| {}).await;
    let key = SessionKey {
        server,
        name: SESSION.to_owned(),
    };
    within("the first sync", async {
        loop {
            if let UiEvent::SyncProgress {
                session,
                chat: None,
                phase: SyncPhase::Live,
                ..
            } = events.recv().await.expect("the core runs")
                && session == key
            {
                return;
            }
        }
    })
    .await;
    let english = ChatRef {
        session: key.clone(),
        chat_id: ENGLISH_CHAT.parse().expect("a chat id"),
    };

    let inbox = app
        .inbox(InboxQuery {
            limit: 10,
            ..InboxQuery::default()
        })
        .await
        .expect("a page");
    let row = inbox
        .items
        .iter()
        .find(|row| row.chat == english)
        .expect("the English chat");
    assert_eq!(row.display_name, "Alex Rivera");

    let page = app
        .messages(english.clone(), None, Direction::Older, 3)
        .await
        .expect("a page");
    assert_eq!(page.items.len(), 3);
    let last = page.items.last().expect("a message");
    let around = app
        .messages_around(english.clone(), last.id.clone(), 1)
        .await
        .expect("a page");
    assert_eq!(around.items.len(), 2, "one before it, none after");
    let found = app
        .message_at_or_after(english.clone(), last.ts)
        .await
        .expect("a jump");
    assert!(found.is_some());

    app.mark_read(english).await.expect("marks");
    let read = mock
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST" && request.path.ends_with("/messages/read"))
        .count();
    assert_eq!(read, 1);
}
