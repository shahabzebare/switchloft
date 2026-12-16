//! What the scoped key may do to its own session (spec M2-01: R11, AC3).
//! Research sessions §6.3: `control` (start, stop, restart, logout, pair) is
//! on by default, `delete` is off.

use serde_json::{Value, json};
use waha_mock::seed::{SESSION, STOPPED_SESSION};
use waha_mock::{MockConfig, MockHandle, ScopedActions, ScopedKey};

use crate::common::{KEY, SCOPED_KEY, call_with_key, get, start_scoped, start_with};

async fn start_allowing(control: bool, delete: bool) -> MockHandle {
    start_with(MockConfig {
        scoped_key: Some(ScopedKey {
            key: SCOPED_KEY.to_owned(),
            session: SESSION.to_owned(),
        }),
        scoped_actions: ScopedActions { control, delete },
        ..MockConfig::default()
    })
    .await
}

fn forbidden() -> Value {
    json!({ "message": "Forbidden", "statusCode": 403 })
}

/// Everything `control` covers, with a body its route accepts.
fn control_calls() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        ("POST", "/api/sessions/default/start", json!({})),
        ("POST", "/api/sessions/default/stop", json!({})),
        ("POST", "/api/sessions/default/restart", json!({})),
        ("POST", "/api/sessions/default/logout", json!({})),
        ("POST", "/api/sessions/start", json!({ "name": SESSION })),
        ("POST", "/api/sessions/stop", json!({ "name": SESSION })),
        ("GET", "/api/default/auth/qr?format=raw", Value::Null),
        (
            "POST",
            "/api/default/auth/request-code",
            json!({ "phoneNumber": "12132132130" }),
        ),
        ("GET", "/api/default/auth/passkey/challenge", Value::Null),
        ("POST", "/api/default/auth/passkey", json!({})),
        ("GET", "/api/default/auth/passkey/confirmation", Value::Null),
        ("POST", "/api/default/auth/passkey/confirm", json!({})),
    ]
}

/// Everything that deletes the session, the deprecated routes included.
fn delete_calls() -> Vec<(&'static str, &'static str, Value)> {
    vec![
        (
            "POST",
            "/api/sessions/stop",
            json!({ "name": SESSION, "logout": true }),
        ),
        ("POST", "/api/sessions/logout", json!({ "name": SESSION })),
        ("DELETE", "/api/sessions/default", Value::Null),
    ]
}

async fn scoped(mock: &MockHandle, (method, path, body): &(&str, &str, Value)) -> (u16, Value) {
    let body = Some(body).filter(|body| !body.is_null());
    let (status, answer) = call_with_key(mock, method, path, SCOPED_KEY, body).await;
    (status.as_u16(), answer)
}

#[tokio::test]
async fn without_control_the_key_cannot_run_or_pair_its_session() {
    let mock = start_allowing(false, true).await;
    let before = get(&mock, "/api/sessions/default").await;
    for call in control_calls() {
        assert_eq!(scoped(&mock, &call).await, (403, forbidden()), "{call:?}");
    }
    assert_eq!(get(&mock, "/api/sessions/default").await, before);
    // Reading and settings need neither flag.
    let read = ("GET", "/api/sessions/default", Value::Null);
    assert_eq!(scoped(&mock, &read).await.0, 200);
    let put = ("PUT", "/api/sessions/default", json!({ "config": {} }));
    assert_eq!(scoped(&mock, &put).await.0, 200);
}

#[tokio::test]
async fn by_default_the_key_controls_its_session_but_cannot_delete_it() {
    let mock = start_scoped(SESSION).await;
    for call in control_calls() {
        assert_ne!(scoped(&mock, &call).await.0, 403, "{call:?}");
    }
    for call in delete_calls() {
        assert_eq!(scoped(&mock, &call).await, (403, forbidden()), "{call:?}");
    }
    assert_eq!(get(&mock, "/api/sessions/default").await.0, 200, "it stays");
}

#[tokio::test]
async fn with_delete_the_key_deletes_its_session() {
    for call in delete_calls() {
        let mock = start_allowing(true, true).await;
        let status = scoped(&mock, &call).await.0;
        assert!((200..300).contains(&status), "{call:?}: {status}");
        assert_eq!(get(&mock, "/api/sessions/default").await.0, 404);
    }
}

/// The flags never open another session, nor the server-wide routes.
#[tokio::test]
async fn the_key_never_reaches_another_session_or_the_server() {
    let mock = start_allowing(true, true).await;
    for call in [
        ("POST", "/api/sessions/sales/start", json!({})),
        ("DELETE", "/api/sessions/sales", Value::Null),
        ("GET", "/api/sales/auth/qr?format=raw", Value::Null),
        (
            "POST",
            "/api/sessions/start",
            json!({ "name": STOPPED_SESSION }),
        ),
        (
            "POST",
            "/api/sessions/stop",
            json!({ "name": STOPPED_SESSION }),
        ),
        (
            "POST",
            "/api/sessions/logout",
            json!({ "name": STOPPED_SESSION }),
        ),
        ("POST", "/api/sessions", json!({ "name": "new" })),
        ("GET", "/api/server/environment", Value::Null),
    ] {
        assert_eq!(scoped(&mock, &call).await, (403, forbidden()), "{call:?}");
    }
    let (status, _) = call_with_key(&mock, "DELETE", "/api/sessions/sales", KEY, None).await;
    assert_eq!(status, 200, "the first key still does");
}
