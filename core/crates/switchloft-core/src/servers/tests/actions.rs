//! Session actions against `waha-mock`, over a real socket and `store.db`
//! (spec M2-02, test plan). What an answer does to the table is in
//! `sessions/tests.rs`.

use serde_json::Value;
use switchloft_store::repo::chats::{self, ChatFilter};
use switchloft_store::repo::status_history::{self, StatusChange};
use waha_api::{ApiKey as RestKey, ClientConfig as RestConfig, WahaClient as Rest};
use waha_mock::RequestRecord;
use waha_types::{SessionKey, WahaVersion};

use super::*;
use crate::caps::Reason;
use crate::sessions::{ActionError, SessionAction, SessionDetail};

impl App {
    /// Does `action` to the session `name` of `server`.
    async fn act(
        &self,
        server: ServerId,
        name: &str,
        action: SessionAction,
    ) -> Result<(), ActionError> {
        let session = key(server, name);
        within(
            "the action",
            sessions::action(&self.servers, &session, action),
        )
        .await
    }

    /// Returns once the socket's task has stored every event the mock has
    /// sent so far: the events of one socket are handled in order.
    async fn caught_up(&mut self, mock: &MockHandle) {
        let marker = json!({ "id": ENGLISH_CHAT });
        let id = mock.emit(SESSION, "presence.update", marker).expect("emit");
        self.handled(&id).await;
    }

    /// What the registry says now about `action` on `server`.
    async fn can(&self, server: ServerId, action: Action) -> Capability {
        let facts = ServerFacts::of(&self.row(server).await);
        self.caps.can(&facts, None, action)
    }

    /// The stored row of a session, its status history, its detail and the
    /// names of its chats.
    async fn stored(
        &self,
        session: &SessionKey,
    ) -> (
        Option<Session>,
        Vec<StatusChange>,
        Option<SessionDetail>,
        Vec<String>,
    ) {
        let session = session.clone();
        let reading = self.store.read(move |conn| {
            let filter = ChatFilter::Session(session.clone());
            let chats = chats::page(conn, &filter, None, 100)?.items;
            Ok((
                sessions_repo::get(conn, &session)?,
                status_history::newest(conn, &session, usize::MAX)?,
                sessions::detail(conn, &session)?,
                chats.into_iter().filter_map(|c| c.chat.name).collect(),
            ))
        });
        reading.await.expect("reads")
    }
}

fn key(server: ServerId, name: &str) -> SessionKey {
    SessionKey {
        server,
        name: name.to_owned(),
    }
}

/// A mock that says it runs `version`.
async fn mock_on(version: &str) -> MockHandle {
    MockServer::start(MockConfig {
        version: version.to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts")
}

/// The requests the mock got since `before` that change something: every
/// one but a `GET`.
fn changes_since(mock: &MockHandle, before: usize) -> Vec<(String, String, Option<Value>)> {
    let records: Vec<RequestRecord> = mock.requests().into_iter().skip(before).collect();
    records
        .into_iter()
        .filter(|record| record.method != "GET")
        .map(|record| (record.method, record.path, record.body))
        .collect()
}

/// What the mock says the session's status is now, asked with a client of
/// the test's own.
async fn status_on(mock: &MockHandle, name: &str) -> SessionStatus {
    let mut config = RestConfig::new(mock.base_url().parse().expect("a URL"));
    config.api_key = Some(RestKey::new(DEFAULT_API_KEY));
    let client = Rest::new(config).expect("a client");
    let session = client.get_session(name, false).await.expect("the session");
    session.status
}

/// The statuses of the `SessionUpsert`s of `name` in `told`.
fn upserted(told: &[UiEvent], name: &str) -> Vec<SessionStatus> {
    let upserts = told.iter().filter_map(|event| match event {
        UiEvent::SessionUpsert { session } if session.key.name == name => {
            Some(session.status.clone())
        }
        _ => None,
    });
    upserts.collect()
}

fn too_old(min: WahaVersion) -> Reason {
    Reason::VersionTooOld { min }
}

fn now_ms() -> i64 {
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_millis()).expect("in range")
}

/// AC1 (R1, R2, R7): each action sends its one request, and the answer is
/// stored with its config, and told as a `SessionUpsert`. AC5 (R8): a
/// deleted session is no longer listed.
#[tokio::test]
async fn each_action_sends_its_request_and_stores_the_answer() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let purge = Some(json!({ "apps": { "purge": true } }));
    let cases = [
        (STOPPED_SESSION, SessionAction::Start, "start", None),
        (SESSION, SessionAction::Stop, "stop", None),
        (SESSION, SessionAction::Restart, "restart", None),
        (
            SESSION,
            SessionAction::Logout { purge_apps: false },
            "logout",
            None,
        ),
        (
            SESSION,
            SessionAction::Logout { purge_apps: true },
            "logout",
            purge,
        ),
    ];
    for (name, action, route, body) in cases {
        app.told();
        let before = mock.requests().len();
        app.act(server.id, name, action).await.expect("done");
        let path = format!("/api/sessions/{name}/{route}");
        assert_eq!(
            changes_since(&mock, before),
            [("POST".to_owned(), path, body)],
            "{action:?}"
        );
        // The answer is stored and told by the time the call returns. Its
        // status may be older than an event that came meanwhile.
        let told = app.told();
        assert!(!upserted(&told, name).is_empty(), "{action:?}: {told:?}");
        // With every event of the action stored, the status is the server's.
        app.caught_up(&mock).await;
        let stored = app.sessions(server.id).await;
        let row = stored.iter().find(|row| row.key.name == name);
        let row = row.expect("the session is stored");
        assert_eq!(row.status, status_on(&mock, name).await, "{action:?}");
        assert!(row.config_hash.is_some(), "{action:?}");
    }
    assert_eq!(mock.purged_apps(), [SESSION]);

    app.told();
    let before = mock.requests().len();
    app.act(server.id, STOPPED_SESSION, SessionAction::Delete)
        .await
        .expect("deleted");
    let path = format!("/api/sessions/{STOPPED_SESSION}");
    assert_eq!(
        changes_since(&mock, before),
        [("DELETE".to_owned(), path, None)]
    );
    assert_eq!(app.names(server.id).await, [SESSION]);
    let counts = app.told().into_iter().filter_map(|event| match event {
        UiEvent::ServerChanged { server } => Some(server.session_count),
        _ => None,
    });
    assert_eq!(counts.collect::<Vec<_>>(), [1], "one session is left");
}

/// AC2 (R3, R4): a server before 2024.9.1 starts and stops through the
/// deprecated routes, never with `logout: true`, and can't restart, log out
/// or delete. Nothing ever asks for `POST /api/sessions/logout`.
#[tokio::test]
async fn an_old_server_starts_and_stops_through_the_deprecated_routes() {
    let mock = mock_on("2024.8.0").await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    assert_eq!(
        app.row(server.id).await.version.map(|v| v.to_string()),
        Some("2024.8.0".to_owned())
    );

    let before = mock.requests().len();
    app.act(server.id, STOPPED_SESSION, SessionAction::Start)
        .await
        .expect("started");
    app.act(server.id, SESSION, SessionAction::Stop)
        .await
        .expect("stopped");
    assert_eq!(
        changes_since(&mock, before),
        [
            (
                "POST".to_owned(),
                "/api/sessions/start".to_owned(),
                Some(json!({ "name": STOPPED_SESSION }))
            ),
            (
                "POST".to_owned(),
                "/api/sessions/stop".to_owned(),
                Some(json!({ "name": SESSION, "logout": false }))
            ),
        ]
    );

    let before = mock.requests().len();
    for action in [
        SessionAction::Restart,
        SessionAction::Logout { purge_apps: false },
        SessionAction::Logout { purge_apps: true },
        SessionAction::Delete,
    ] {
        let error = app.act(server.id, SESSION, action).await.expect_err("old");
        assert!(
            matches!(&error, ActionError::NotAllowed(reason)
                if *reason == too_old(WahaVersion::V2024_9_1)),
            "{action:?}: {error:?}"
        );
    }
    assert_eq!(changes_since(&mock, before), []);
    let logouts = mock.requests().into_iter().filter(|record| {
        record.path == "/api/sessions/logout"
            || record.body.as_ref().and_then(|body| body.get("logout")) == Some(&json!(true))
    });
    assert_eq!(logouts.count(), 0);
}

/// AC3 (R5, R6): a 403 is `Forbidden`. The next try is `NotAllowed`, and
/// sends nothing. Only that action is forbidden.
#[tokio::test]
async fn a_403_is_forbidden_and_the_next_try_sends_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    mock.fault("/api/sessions/{session}/stop", Fault::status(403))
        .expect("fault");
    let path = format!("/api/sessions/{SESSION}/stop");

    let error = app.act(server.id, SESSION, SessionAction::Stop).await;
    assert!(matches!(error, Err(ActionError::Forbidden(_))), "{error:?}");
    assert_eq!(requests(&mock, &path), 1);
    let error = app.act(server.id, SESSION, SessionAction::Stop).await;
    assert!(
        matches!(error, Err(ActionError::NotAllowed(Reason::KeyScope))),
        "{error:?}"
    );
    assert_eq!(requests(&mock, &path), 1, "nothing was sent");
    assert_eq!(
        app.can(server.id, Action::StopSession).await,
        Capability::No(Reason::KeyScope)
    );
    app.act(server.id, SESSION, SessionAction::Restart)
        .await
        .expect("restarts");
}

/// R6: a key without the `delete` scope (the default for a session key,
/// research sessions §6.3) gets 403 for Delete, and may still stop. A new
/// key may try again.
#[tokio::test]
async fn a_key_without_the_delete_scope_may_delete_once_it_is_replaced() {
    let mock = scoped_mock().await;
    let mut app = App::start().await;
    let added = app.add(add_scoped(mock.base_url(), Some(STOPPED_SESSION)));
    let server = added.await.0.expect("adds");
    app.expect_connected(server.id).await;
    app.settle_with(&mock, server.id, STOPPED_SESSION).await;

    let error = app
        .act(server.id, STOPPED_SESSION, SessionAction::Delete)
        .await;
    assert!(matches!(error, Err(ActionError::Forbidden(_))), "{error:?}");
    let error = app
        .act(server.id, STOPPED_SESSION, SessionAction::Delete)
        .await;
    assert!(
        matches!(error, Err(ActionError::NotAllowed(Reason::KeyScope))),
        "{error:?}"
    );
    app.act(server.id, STOPPED_SESSION, SessionAction::Stop)
        .await
        .expect("may stop");

    let patch = ServerPatch {
        api_key: Some(secret(DEFAULT_API_KEY)),
        ..ServerPatch::default()
    };
    within("the update", app.servers.update(server.id, patch))
        .await
        .expect("takes the new key");
    assert_ne!(
        app.can(server.id, Action::DeleteSession).await,
        Capability::No(Reason::KeyScope)
    );
    app.act(server.id, STOPPED_SESSION, SessionAction::Delete)
        .await
        .expect("deleted");
}

/// AC4 (R5): purging the apps' data needs 2026.8.2. The logout itself
/// doesn't.
#[tokio::test]
async fn a_purging_logout_needs_2026_8_2() {
    let mock = mock_on("2026.8.1").await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let before = mock.requests().len();
    let purge = SessionAction::Logout { purge_apps: true };
    let error = app.act(server.id, SESSION, purge).await;
    assert!(
        matches!(&error, Err(ActionError::NotAllowed(reason))
            if *reason == too_old(WahaVersion::V2026_8_2)),
        "{error:?}"
    );
    assert_eq!(changes_since(&mock, before), []);
    app.act(
        server.id,
        SESSION,
        SessionAction::Logout { purge_apps: false },
    )
    .await
    .expect("logs out");
    let path = format!("/api/sessions/{SESSION}/logout");
    assert_eq!(
        changes_since(&mock, before),
        [("POST".to_owned(), path, None)]
    );
    assert_eq!(mock.purged_apps(), [""; 0]);
}

/// R9: every action that is sent is recorded, with the time it was sent.
/// One that isn't allowed isn't.
#[tokio::test]
async fn each_action_that_starts_is_recorded_with_its_time() {
    let mock = mock_on("2026.8.1").await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let session = key(server.id, SESSION);
    assert_eq!(app.servers.started_action(&session), None);

    let before = now_ms();
    app.act(server.id, SESSION, SessionAction::Stop)
        .await
        .expect("stops");
    let after = now_ms();
    let started = app.servers.started_action(&session).expect("recorded");
    assert_eq!(started.action, SessionAction::Stop);
    assert!((before..=after).contains(&started.at_ms), "{started:?}");

    let purge = SessionAction::Logout { purge_apps: true };
    app.act(server.id, SESSION, purge)
        .await
        .expect_err("too old");
    assert_eq!(app.servers.started_action(&session), Some(started));
    let other = key(server.id, STOPPED_SESSION);
    assert_eq!(app.servers.started_action(&other), None);
}

/// R5: a session that isn't stored is refused before anything is sent: a
/// deprecated start would create it.
#[tokio::test]
async fn an_unknown_session_or_server_sends_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let before = mock.requests().len();
    for (server, name) in [(server.id, "nobody"), (ServerId::new(), SESSION)] {
        let error = app.act(server, name, SessionAction::Start).await;
        assert!(
            matches!(error, Err(ActionError::UnknownSession)),
            "{error:?}"
        );
    }
    assert_eq!(changes_since(&mock, before), []);
}

/// A server without a running connection can't be asked. R9: an action that
/// was never sent isn't recorded as started.
#[tokio::test]
async fn a_server_without_a_connection_sends_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    // Started again, but not connected.
    let app = app.restart();
    let before = mock.requests().len();
    let error = app.act(server.id, SESSION, SessionAction::Stop).await;
    assert!(matches!(error, Err(ActionError::NoConnection)), "{error:?}");
    assert_eq!(changes_since(&mock, before), []);
    let session = key(server.id, SESSION);
    assert_eq!(app.servers.started_action(&session), None);
}

/// A server whose socket's task has stopped, as when its socket's channel
/// closes, still has its link, but nothing takes the request: the task's
/// queue closed with it, so `reserve` fails. R9: nothing is sent, and
/// nothing is recorded.
#[tokio::test]
async fn a_server_whose_socket_task_has_stopped_sends_nothing() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    {
        let mut links = app.servers.inner.links.lock().await;
        let link = links.get_mut(&server.id).expect("the server's link");
        within("the task stops", link.pump.shutdown()).await;
    }
    let before = mock.requests().len();
    let error = app.act(server.id, SESSION, SessionAction::Stop).await;
    assert!(matches!(error, Err(ActionError::NoConnection)), "{error:?}");
    assert_eq!(changes_since(&mock, before), []);
    let session = key(server.id, SESSION);
    assert_eq!(app.servers.started_action(&session), None);
}

/// Spec M2-03, AC2 (R5): after a Delete, the store has nothing of the session
/// to read: no row, no status history, no detail and no chat. The UI hears
/// once that it is gone, and the STOPPED the server sends as it deletes a
/// running session brings nothing back.
#[tokio::test]
async fn a_deleted_session_leaves_nothing_and_the_ui_hears_it_once() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    app.settle(&mock, server.id).await;
    let session = key(server.id, SESSION);
    let chat = crate::sessions::tests::chat_named(session.clone(), "mine");
    let storing = app.store.write(move |conn| chats::upsert(conn, &chat));
    storing.await.expect("stores a chat");
    let (row, history, detail, chats) = app.stored(&session).await;
    assert!(row.is_some() && detail.is_some());
    assert_eq!(chats, ["mine"]);
    assert!(
        history.len() >= 2,
        "the first list and the event: {history:?}"
    );
    app.told();

    app.act(server.id, SESSION, SessionAction::Delete)
        .await
        .expect("deleted");
    let marker = json!({ "id": ENGLISH_CHAT });
    let id = mock
        .emit(STOPPED_SESSION, "presence.update", marker)
        .expect("emit");
    app.handled(&id).await;

    let (row, history, detail, chats) = app.stored(&session).await;
    assert_eq!((row, history, detail), (None, Vec::new(), None));
    assert_eq!(chats, [""; 0]);
    let removed = UiEvent::SessionRemoved { session };
    let told = app.told();
    let removals = told.iter().filter(|event| **event == removed).count();
    assert_eq!(removals, 1, "{told:?}");
}
