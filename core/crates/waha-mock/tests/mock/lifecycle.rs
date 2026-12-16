//! Creating, changing and deleting sessions over REST (spec M2-01: R1 to R5,
//! AC1).

use serde_json::{Value, json};
use waha_mock::seed::{ME, SESSION, STOPPED_SESSION};
use waha_mock::{MockConfig, MockHandle};

use crate::common::{StatusFeed, call, get, keys, start, start_with, text};

async fn session(mock: &MockHandle, name: &str) -> Value {
    let (status, session) = get(mock, &format!("/api/sessions/{name}")).await;
    assert_eq!(status, 200, "{name}: {session}");
    session
}

/// `POST` without a body to one of the session's own routes.
async fn act(mock: &MockHandle, name: &str, action: &str) -> Value {
    let path = format!("/api/sessions/{name}/{action}");
    let (status, dto) = call(mock, "POST", &path, None).await;
    assert_eq!(status, 201, "{path}: {dto}");
    assert_eq!(keys(&dto), ["config", "name", "status"], "{path}");
    assert_eq!(dto["name"], name, "{path}");
    dto
}

async fn create(mock: &MockHandle, body: Value) -> Value {
    let (status, dto) = call(mock, "POST", "/api/sessions", Some(&body)).await;
    assert_eq!(status, 201, "{body}: {dto}");
    assert_eq!(keys(&dto), ["config", "name", "status"]);
    dto
}

async fn put(mock: &MockHandle, name: &str, body: Value) -> Value {
    let path = format!("/api/sessions/{name}");
    let (status, dto) = call(mock, "PUT", &path, Some(&body)).await;
    assert_eq!(status, 200, "{body}: {dto}");
    assert_eq!(keys(&dto), ["config", "name", "status"]);
    dto
}

fn calls_app(session: &str) -> Value {
    json!({ "id": "app_1", "session": session, "app": "calls",
            "config": { "dm": { "reject": true } }, "enabled": true })
}

// ---- R1: create -------------------------------------------------------------

#[tokio::test]
async fn a_created_session_starts_by_default_and_asks_for_a_qr_code() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let config = json!({ "metadata": { "team": "new" }, "debug": true });
    let dto = create(&mock, json!({ "name": "new", "config": config })).await;
    assert_eq!(dto["name"], "new");
    assert_eq!(dto["config"], config);
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);

    let created = session(&mock, "new").await;
    assert_eq!(created["status"], "SCAN_QR_CODE");
    assert_eq!(dto["status"], created["status"], "the answer is up to date");
    assert_eq!(created["me"], Value::Null);
    assert_eq!(created["config"], config);
    let (_, list) = get(&mock, "/api/sessions").await;
    let names: Vec<String> = list
        .as_array()
        .expect("a list")
        .iter()
        .map(|session| text(&session["name"]))
        .collect();
    assert_eq!(names, [SESSION, "new"], "listed last");
}

#[tokio::test]
async fn start_false_creates_a_stopped_session_and_sends_nothing() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let dto = create(&mock, json!({ "name": "later", "start": false })).await;
    assert_eq!(dto["status"], "STOPPED");
    assert_eq!(dto["config"], json!({}));
    assert!(feed.drain(&mock).await.is_empty());
    act(&mock, "later", "start").await;
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);
}

#[tokio::test]
async fn a_session_without_a_name_gets_one() {
    let mock = start().await;
    let first = text(&create(&mock, json!({ "start": false })).await["name"]);
    let (status, dto) = call(&mock, "POST", "/api/sessions", None).await;
    assert_eq!(status, 201, "no body at all");
    let second = text(&dto["name"]);
    assert!(first.starts_with("session_"), "{first}");
    assert!(second.starts_with("session_"), "{second}");
    assert_ne!(first, second);
    session(&mock, &first).await;
    session(&mock, &second).await;
}

#[tokio::test]
async fn creating_a_session_that_exists_gets_422_and_changes_nothing() {
    let mock = start().await;
    let before = session(&mock, SESSION).await;
    let body = json!({ "name": SESSION, "config": { "debug": true } });
    let (status, answer) = call(&mock, "POST", "/api/sessions", Some(&body)).await;
    assert_eq!(status, 422);
    assert_eq!(answer["statusCode"], 422);
    assert_eq!(session(&mock, SESSION).await, before);
}

#[tokio::test]
async fn bad_create_and_update_bodies_get_400() {
    let mock = start().await;
    for body in [
        json!(["new"]),
        json!({ "name": 5 }),
        json!({ "name": "" }),
        json!({ "name": "new", "start": "yes" }),
        json!({ "name": "new", "config": [] }),
        json!({ "name": "new", "apps": {} }),
        json!({ "name": "new", "apps": [{ "id": "app_1" }] }),
    ] {
        let (status, answer) = call(&mock, "POST", "/api/sessions", Some(&body)).await;
        assert_eq!(status, 400, "{body}: {answer}");
    }
    let (status, _) = get(&mock, "/api/sessions/new").await;
    assert_eq!(status, 404, "nothing was created");
    for body in [json!({ "config": "x" }), json!({ "apps": [7] })] {
        let (status, _) = call(&mock, "PUT", "/api/sessions/sales", Some(&body)).await;
        assert_eq!(status, 400, "{body}");
    }
}

// ---- R1: start, stop, restart, logout, delete --------------------------------

#[tokio::test]
async fn start_is_idempotent() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    assert_eq!(act(&mock, SESSION, "start").await["status"], "WORKING");
    assert!(feed.drain(&mock).await.is_empty(), "it already runs");
    act(&mock, STOPPED_SESSION, "start").await;
    act(&mock, STOPPED_SESSION, "start").await;
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);
}

#[tokio::test]
async fn stop_is_idempotent_and_keeps_the_login() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    assert_eq!(act(&mock, SESSION, "stop").await["status"], "STOPPED");
    assert_eq!(act(&mock, SESSION, "stop").await["status"], "STOPPED");
    let stopped = feed.drain(&mock).await;
    assert_eq!(stopped.len(), 1, "{stopped:?}");
    assert_eq!(stopped[0]["me"], Value::Null, "only WORKING has me");

    assert_eq!(session(&mock, SESSION).await["me"]["id"], ME);
    let (_, me) = get(&mock, "/api/sessions/default/me").await;
    assert_eq!(me, Value::Null, "/me needs a running session");

    act(&mock, SESSION, "start").await;
    let started = feed.drain(&mock).await;
    let statuses: Vec<&Value> = started.iter().map(|e| &e["payload"]["status"]).collect();
    assert_eq!(statuses, ["STARTING", "WORKING"], "no QR code needed");
    assert_eq!(started[1]["me"]["id"], ME);
}

#[tokio::test]
async fn restart_stops_a_running_session_and_starts_a_stopped_one() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    act(&mock, SESSION, "restart").await;
    assert_eq!(
        feed.statuses(&mock).await,
        ["STOPPED", "STARTING", "WORKING"]
    );
    act(&mock, STOPPED_SESSION, "restart").await;
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);
}

#[tokio::test]
async fn logout_keeps_the_config_and_restarts_a_running_session_from_scratch() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let before = session(&mock, SESSION).await;
    act(&mock, SESSION, "logout").await;
    assert_eq!(
        feed.statuses(&mock).await,
        ["STOPPED", "STARTING", "SCAN_QR_CODE"]
    );
    let after = session(&mock, SESSION).await;
    assert_eq!(after["me"], Value::Null);
    assert_eq!(after["config"], before["config"]);
}

#[tokio::test]
async fn logout_of_a_stopped_session_only_removes_the_login() {
    let mock = start().await;
    act(&mock, SESSION, "stop").await;
    let mut feed = StatusFeed::open(&mock).await;
    assert_eq!(act(&mock, SESSION, "logout").await["status"], "STOPPED");
    assert!(feed.drain(&mock).await.is_empty());
    assert_eq!(session(&mock, SESSION).await["me"], Value::Null);
    act(&mock, SESSION, "start").await;
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);
}

#[tokio::test]
async fn delete_stops_and_removes_the_session_and_is_idempotent() {
    let mock = start().await;
    create(&mock, json!({ "name": "gone" })).await;
    let mut feed = StatusFeed::open(&mock).await;
    for attempt in ["the session", "nothing"] {
        let (status, body) = call(&mock, "DELETE", "/api/sessions/gone", None).await;
        assert_eq!((status.as_u16(), body), (200, Value::Null), "{attempt}");
        let (status, _) = get(&mock, "/api/sessions/gone").await;
        assert_eq!(status, 404, "{attempt}");
    }
    assert_eq!(feed.statuses(&mock).await, ["STOPPED"]);
    let (_, list) = get(&mock, "/api/sessions?all=true").await;
    assert_eq!(list.as_array().map(Vec::len), Some(2), "the others stay");
}

#[tokio::test]
async fn me_timelock_and_capping_answer_for_an_unrestricted_session() {
    let mock = start().await;
    let (status, me) = get(&mock, "/api/sessions/default/me").await;
    assert_eq!((status.as_u16(), &me["id"]), (200, &json!(ME)));
    let (status, me) = get(&mock, "/api/sessions/sales/me").await;
    assert_eq!((status.as_u16(), me), (200, Value::Null), "not logged in");

    let (status, timelock) = get(&mock, "/api/sessions/default/timelock").await;
    assert_eq!(status, 200);
    assert_eq!(
        timelock,
        json!({ "enforcementType": "DEFAULT", "isActive": false, "timeEnforcementEnds": null })
    );
    let (status, capping) = get(&mock, "/api/sessions/default/capping").await;
    assert_eq!(status, 200);
    assert_eq!(
        capping,
        json!({ "cappingStatus": "NONE", "totalQuota": -1, "usedQuota": 0,
                "cycleStart": null, "cycleEnd": null,
                "mvStatus": "NOT_ELIGIBLE", "oteStatus": "NOT_ELIGIBLE" })
    );
}

#[tokio::test]
async fn session_routes_answer_404_for_an_unknown_session() {
    let mock = start().await;
    for (method, path) in [
        ("PUT", "/api/sessions/nobody"),
        ("POST", "/api/sessions/nobody/start"),
        ("POST", "/api/sessions/nobody/stop"),
        ("POST", "/api/sessions/nobody/restart"),
        ("POST", "/api/sessions/nobody/logout"),
        ("GET", "/api/sessions/nobody/me"),
        ("GET", "/api/sessions/nobody/timelock"),
        ("GET", "/api/sessions/nobody/capping"),
    ] {
        let (status, body) = call(&mock, method, path, None).await;
        assert_eq!(status, 404, "{method} {path}");
        assert_eq!(
            body["message"], "Session \"nobody\" does not exist",
            "{method} {path}"
        );
    }
}

// ---- R2: update ---------------------------------------------------------------

#[tokio::test]
async fn put_replaces_the_whole_config_and_restarts_into_the_previous_status() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let config =
        json!({ "metadata": { "color": "green" }, "gows": { "storage": { "chats": true } } });
    let dto = put(&mock, SESSION, json!({ "config": config })).await;
    assert_eq!(dto["config"], config);
    assert_eq!(dto["status"], "WORKING");
    let after = session(&mock, SESSION).await;
    assert_eq!(after["config"], config, "nothing of the old one is left");
    assert_eq!(after["me"]["id"], ME, "still logged in");

    let events = feed.drain(&mock).await;
    let statuses: Vec<&Value> = events.iter().map(|e| &e["payload"]["status"]).collect();
    assert_eq!(statuses, ["STOPPED", "STARTING", "WORKING"]);
    assert!(
        events.iter().all(|e| e["metadata"] == config["metadata"]),
        "envelopes carry the new metadata"
    );
}

#[tokio::test]
async fn put_on_a_stopped_session_sends_nothing() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let dto = put(
        &mock,
        STOPPED_SESSION,
        json!({ "config": { "debug": true } }),
    )
    .await;
    assert_eq!(dto["status"], "STOPPED");
    assert_eq!(dto["config"], json!({ "debug": true }));
    assert!(feed.drain(&mock).await.is_empty());
}

#[tokio::test]
async fn put_without_a_config_leaves_none_behind() {
    let mock = start().await;
    let dto = put(&mock, STOPPED_SESSION, json!({ "apps": [] })).await;
    assert_eq!(dto["config"], json!({}), "the config is replaced, not kept");
}

#[tokio::test]
async fn put_while_pairing_comes_back_to_the_same_qr_code() {
    let mock = start().await;
    create(&mock, json!({ "name": "new" })).await;
    mock.advance_clock(std::time::Duration::from_secs(60));
    let mut feed = StatusFeed::open(&mock).await;
    put(&mock, "new", json!({ "config": {} })).await;
    assert_eq!(
        feed.statuses(&mock).await,
        ["STOPPED", "STARTING", "SCAN_QR_CODE"]
    );
    let qr = "/api/new/auth/qr?format=raw";
    assert_eq!(get(&mock, qr).await.1, json!({ "value": "qr-2" }));
    mock.advance_clock(std::time::Duration::from_secs(20));
    assert_eq!(get(&mock, qr).await.1, json!({ "value": "qr-3" }));
}

// ---- R3: apps -----------------------------------------------------------------

#[tokio::test]
async fn expand_apps_shows_the_apps_a_session_was_created_with() {
    let mock = start().await;
    let app = calls_app("new");
    create(
        &mock,
        json!({ "name": "new", "start": false, "apps": [app] }),
    )
    .await;
    let (_, one) = get(&mock, "/api/sessions/new?expand=apps").await;
    assert_eq!(one["apps"], json!([app]));
    let (_, list) = get(&mock, "/api/sessions?all=true&expand=apps").await;
    assert_eq!(list[0]["apps"], json!([]), "{SESSION} has none");
    assert_eq!(list[2]["apps"], json!([app]));
    for path in ["/api/sessions/new", "/api/sessions?all=true"] {
        let (_, body) = get(&mock, path).await;
        assert!(!body.to_string().contains("\"apps\""), "{path}: {body}");
    }
}

#[tokio::test]
async fn apps_survive_a_put_without_apps_and_change_with_one() {
    let mock = start().await;
    let app = calls_app("new");
    create(
        &mock,
        json!({ "name": "new", "start": false, "apps": [app] }),
    )
    .await;
    let apps = async || get(&mock, "/api/sessions/new?expand=apps").await.1["apps"].clone();

    put(&mock, "new", json!({ "config": { "debug": true } })).await;
    assert_eq!(apps().await, json!([app]), "no apps in the body");

    let mut other = calls_app("new");
    other["id"] = json!("app_2");
    put(&mock, "new", json!({ "config": {}, "apps": [other] })).await;
    assert_eq!(apps().await, json!([other]));
    act(&mock, "new", "logout").await;
    assert_eq!(apps().await, json!([other]), "a logout keeps the apps");
    put(&mock, "new", json!({ "config": {}, "apps": [] })).await;
    assert_eq!(apps().await, json!([]));
}

#[tokio::test]
async fn only_a_logout_that_asks_for_it_records_a_purge() {
    let mock = start().await;
    let path = "/api/sessions/default/logout";
    for body in [
        json!({}),
        json!({ "apps": {} }),
        json!({ "apps": { "purge": false } }),
    ] {
        let (status, _) = call(&mock, "POST", path, Some(&body)).await;
        assert_eq!(status, 201, "{body}");
    }
    assert!(mock.purged_apps().is_empty());
    let purge = json!({ "apps": { "purge": true } });
    let (status, _) = call(&mock, "POST", path, Some(&purge)).await;
    assert_eq!(status, 201);
    assert_eq!(mock.purged_apps(), [SESSION]);
    let (status, _) = call(&mock, "POST", path, Some(&json!({ "apps": 1 }))).await;
    assert_eq!(status, 400);
}

// ---- R4: the deprecated routes --------------------------------------------------

#[tokio::test]
async fn deprecated_start_creates_or_updates_and_starts() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let path = "/api/sessions/start";
    let body = json!({ "name": "old", "config": { "debug": true } });
    let (status, dto) = call(&mock, "POST", path, Some(&body)).await;
    assert_eq!((status.as_u16(), &dto["name"]), (201, &json!("old")));
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);
    assert_eq!(
        session(&mock, "old").await["config"],
        json!({ "debug": true })
    );

    let before = session(&mock, STOPPED_SESSION).await["config"].clone();
    let body = json!({ "name": STOPPED_SESSION });
    call(&mock, "POST", path, Some(&body)).await;
    assert_eq!(feed.statuses(&mock).await, ["STARTING", "SCAN_QR_CODE"]);
    assert_eq!(session(&mock, STOPPED_SESSION).await["config"], before);

    let body = json!({ "name": "old", "config": {} });
    call(&mock, "POST", path, Some(&body)).await;
    assert_eq!(session(&mock, "old").await["config"], json!({}));
    assert!(feed.drain(&mock).await.is_empty(), "it already runs");

    let (status, _) = call(&mock, "POST", path, Some(&json!({}))).await;
    assert_eq!(status, 400, "the name is required");
}

#[tokio::test]
async fn deprecated_stop_deletes_with_logout_true_only() {
    let mock = start().await;
    let path = "/api/sessions/stop";
    for body in [
        json!({ "name": SESSION }),
        json!({ "name": SESSION, "logout": false }),
    ] {
        let (status, _) = call(&mock, "POST", path, Some(&body)).await;
        assert_eq!(status, 201, "{body}");
        let stopped = session(&mock, SESSION).await;
        assert_eq!(stopped["status"], "STOPPED");
        assert_eq!(stopped["me"]["id"], ME, "still logged in");
    }
    create(&mock, json!({ "name": "old" })).await;
    let body = json!({ "name": "old", "logout": true });
    let (status, _) = call(&mock, "POST", path, Some(&body)).await;
    assert_eq!(status, 201);
    assert_eq!(get(&mock, "/api/sessions/old").await.0, 404, "deleted");
    for body in [json!({}), json!({ "name": "old", "logout": "yes" })] {
        let (status, _) = call(&mock, "POST", path, Some(&body)).await;
        assert_eq!(status, 400, "{body}");
    }
}

#[tokio::test]
async fn deprecated_logout_deletes_the_session() {
    let mock = start().await;
    create(&mock, json!({ "name": "old" })).await;
    let mut feed = StatusFeed::open(&mock).await;
    let path = "/api/sessions/logout";
    let (status, _) = call(&mock, "POST", path, Some(&json!({ "name": "old" }))).await;
    assert_eq!(status, 201);
    assert_eq!(get(&mock, "/api/sessions/old").await.0, 404, "deleted");
    assert_eq!(feed.statuses(&mock).await, ["STOPPED"]);
    let (status, _) = call(&mock, "POST", path, None).await;
    assert_eq!(status, 400, "the name is required");
}

// ---- R5: the version gate --------------------------------------------------------

async fn start_version(version: &str) -> MockHandle {
    start_with(MockConfig {
        version: version.to_owned(),
        ..MockConfig::default()
    })
    .await
}

#[tokio::test]
async fn below_2024_9_1_the_lifecycle_routes_are_404() {
    let lifecycle = [
        ("POST", "/api/sessions"),
        ("PUT", "/api/sessions/default"),
        ("POST", "/api/sessions/default/start"),
        ("POST", "/api/sessions/default/stop"),
        ("POST", "/api/sessions/default/restart"),
        ("POST", "/api/sessions/default/logout"),
        ("DELETE", "/api/sessions/default"),
    ];
    let old = start_version("2024.8.9").await;
    let before = session(&old, SESSION).await;
    for (method, path) in lifecycle {
        let (status, body) = call(&old, method, path, Some(&json!({}))).await;
        assert_eq!(status, 404, "{method} {path}");
        assert_eq!(
            body,
            json!({ "message": "Not Found", "statusCode": 404 }),
            "{method} {path}"
        );
    }
    assert_eq!(session(&old, SESSION).await, before, "nothing changed");
    // What an app needs on such a server still answers.
    let (_, version) = get(&old, "/api/server/version").await;
    assert_eq!(version["version"], "2024.8.9");
    let body = json!({ "name": SESSION });
    let (status, _) = call(&old, "POST", "/api/sessions/stop", Some(&body)).await;
    assert_eq!(status, 201);

    let first = start_version("2024.9.1").await;
    for (method, path) in lifecycle {
        let (status, _) = call(&first, method, path, Some(&json!({}))).await;
        assert!(status.is_success(), "{method} {path}: {status}");
    }
}

#[tokio::test]
async fn restriction_and_passkey_routes_have_their_own_first_version() {
    for (path, first, before) in [
        ("/api/sessions/default/timelock", "2026.8.1", "2026.7.9"),
        ("/api/sessions/default/capping", "2026.8.1", "2026.7.9"),
        (
            "/api/default/auth/passkey/challenge",
            "2026.7.1",
            "2026.6.9",
        ),
        (
            "/api/default/auth/passkey/confirmation",
            "2026.7.1",
            "2026.6.9",
        ),
    ] {
        let (status, _) = get(&start_version(before).await, path).await;
        assert_eq!(status, 404, "{path} on {before}");
        let (status, _) = get(&start_version(first).await, path).await;
        assert_ne!(status, 404, "{path} on {first}");
    }
}

/// Express, which WAHA runs on, has no 405: a method without a route is a 404.
#[tokio::test]
async fn a_method_without_a_route_is_404() {
    let mock = start().await;
    for (method, path) in [
        ("POST", "/api/sessions/default"),
        ("DELETE", "/api/sessions"),
    ] {
        let (status, body) = call(&mock, method, path, None).await;
        assert_eq!(status, 404, "{method} {path}");
        assert_eq!(body["statusCode"], 404, "{method} {path}");
    }
}
