//! The second, session-scoped key (spec M1-14, design notes). What a real WAHA
//! answers here is not documented; these tests fix what the mock assumes.

use std::sync::{Arc, Mutex};

use serde_json::json;
use waha_mock::seed::{ENGLISH_CHAT, SESSION, STOPPED_SESSION};
use waha_mock::{Fault, MockConfig, ScopedKey};

use crate::common::{
    KEY, SCOPED_KEY, encoded, get, get_bytes, get_with_key, next_event, post_json, post_raw,
    start_scoped, start_with, ws, ws_connect,
};

#[tokio::test]
async fn a_scoped_key_gets_403_on_server_wide_routes() {
    let mock = start_scoped(SESSION).await;
    for path in ["/api/sessions?all=true", "/api/server/version"] {
        let (status, body) = get_with_key(&mock, path, Some(SCOPED_KEY)).await;
        assert_eq!(status, 403, "{path}");
        assert_eq!(
            body,
            json!({ "message": "Forbidden", "statusCode": 403 }),
            "{path}"
        );
    }
    let (status, _) = get_with_key(&mock, "/ping", None).await;
    assert_eq!(status, 200, "/ping needs no key");
}

#[tokio::test]
async fn a_scoped_key_reaches_its_own_session_and_no_other() {
    let mock = start_scoped(STOPPED_SESSION).await;
    let cases = [
        (format!("/api/sessions/{STOPPED_SESSION}"), 200),
        (format!("/api/{STOPPED_SESSION}/chats/overview"), 200),
        (format!("/api/sessions/{SESSION}"), 403),
        (format!("/api/{SESSION}/chats/overview"), 403),
        // An unknown session looks like any other foreign one.
        ("/api/sessions/nobody".to_owned(), 403),
    ];
    for (path, expected) in cases {
        let (status, _) = get_with_key(&mock, &path, Some(SCOPED_KEY)).await;
        assert_eq!(status, expected, "{path}");
    }
    let (_, session) = get_with_key(
        &mock,
        &format!("/api/sessions/{STOPPED_SESSION}"),
        Some(SCOPED_KEY),
    )
    .await;
    assert_eq!(session["name"], STOPPED_SESSION);
}

/// A percent-encoded name is the same session, as in the routes.
#[tokio::test]
async fn a_scoped_key_reaches_its_session_under_an_encoded_name() {
    let mock = start_scoped(SESSION).await;
    let (status, _) = get_with_key(&mock, "/api/sessions/%64efault", Some(SCOPED_KEY)).await;
    assert_eq!(status, 200);
}

/// A session key reads contacts and sends by default (research sessions
/// §6.3). Those routes name the session in the query or the body.
#[tokio::test]
async fn a_scoped_key_reaches_its_session_named_in_the_query_or_the_body() {
    let mock = start_scoped(SESSION).await;
    let contact = encoded(ENGLISH_CHAT);
    for (session, expected) in [(SESSION, 200), (STOPPED_SESSION, 403), ("nobody", 403)] {
        for path in [
            format!("/api/contacts/all?session={session}"),
            format!("/api/contacts/check-exists?phone=22222222222&session={session}"),
            format!("/api/contacts/profile-picture?contactId={contact}&session={session}"),
        ] {
            let (status, body) = get_with_key(&mock, &path, Some(SCOPED_KEY)).await;
            assert_eq!(status, expected, "{path}: {body}");
        }
    }
    for (session, expected) in [(SESSION, 201), (STOPPED_SESSION, 403), ("nobody", 403)] {
        let body = json!({ "session": session, "chatId": ENGLISH_CHAT });
        let (status, answer) = post_json(&mock, "/api/sendSeen", Some(SCOPED_KEY), &body).await;
        assert_eq!(status, expected, "{body}: {answer}");
    }
}

/// A session's key downloads media (research engines-config §3.4).
#[tokio::test]
async fn a_scoped_key_downloads_media() {
    let mock = start_scoped(SESSION).await;
    let path = format!(
        "/api/{SESSION}/chats/{}/messages?limit=100&downloadMedia=true",
        encoded(ENGLISH_CHAT)
    );
    let (_, messages) = get_with_key(&mock, &path, Some(SCOPED_KEY)).await;
    let url = messages
        .as_array()
        .expect("a list")
        .iter()
        .find_map(|message| message["media"]["url"].as_str())
        .expect("a message with media");
    assert_eq!(get_bytes(url, Some(SCOPED_KEY)).await.status, 200, "{url}");
}

/// A request about no session at all is not about a foreign one: the key
/// makes no difference to the answer.
#[tokio::test]
async fn a_scoped_key_gets_the_usual_error_where_no_session_is_named() {
    let mock = start_scoped(SESSION).await;
    for (path, expected) in [
        ("/api/contacts/all", 400),
        ("/api/files/nope.jpg", 404),
        ("/api/no/such/route", 404),
    ] {
        let first = get(&mock, path).await;
        assert_eq!(first.0, expected, "{path}");
        assert_eq!(
            get_with_key(&mock, path, Some(SCOPED_KEY)).await,
            first,
            "{path}"
        );
    }
    let no_session = json!({ "chatId": ENGLISH_CHAT });
    for body in [no_session, json!({ "session": 7 }), json!([SESSION])] {
        let first = post_raw(&mock, "/api/sendSeen", None, &body.to_string()).await;
        assert_eq!(first.0, 400, "{body}");
        let scoped = post_json(&mock, "/api/sendSeen", Some(SCOPED_KEY), &body).await;
        assert_eq!(scoped, first, "{body}");
    }
}

#[tokio::test]
async fn a_scoped_key_opens_the_socket_for_its_session_only() {
    let mock = start_scoped(SESSION).await;
    let key = format!("x-api-key={SCOPED_KEY}");
    for session in ["&session=*", "", "&session=sales", "&session=nobody"] {
        let query = format!("{key}{session}&events=session.status");
        assert_eq!(ws_connect(&mock, &query).await.err(), Some(403), "{query}");
    }
    let query = format!("{key}&session={SESSION}&events=session.status");
    let mut socket = ws(&mock, &query).await;
    let id = mock
        .emit(SESSION, "session.status", json!({ "status": "WORKING" }))
        .expect("emit");
    assert_eq!(next_event(&mut socket).await["id"], id.as_str());
}

#[tokio::test]
async fn the_first_key_still_reaches_everything() {
    let mock = start_scoped(SESSION).await;
    for path in [
        "/api/sessions?all=true",
        "/api/server/version",
        "/api/sessions/sales",
    ] {
        let (status, _) = get(&mock, path).await;
        assert_eq!(status, 200, "{path}");
    }
    ws(
        &mock,
        &format!("x-api-key={KEY}&session=*&events=session.status"),
    )
    .await;
    let (status, _) = get_with_key(&mock, "/api/sessions", Some("wrong")).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn control_routes_do_not_know_the_scoped_key() {
    let mock = start_scoped(SESSION).await;
    let body = json!({ "session": SESSION, "event": "session.status", "payload": {} });
    let (status, _) = post_json(&mock, "/_mock/emit", Some(SCOPED_KEY), &body).await;
    assert_eq!(status, 401);
}

/// A fault applies to a call with either key, and a 401 never uses it up.
#[tokio::test]
async fn faults_apply_to_the_scoped_key_too() {
    let mock = start_scoped(SESSION).await;
    let path = format!("/api/sessions/{SESSION}");
    mock.fault("/api/sessions/{name}", Fault::status(404))
        .expect("fault");
    let (status, _) = get_with_key(&mock, &path, Some("wrong")).await;
    assert_eq!(status, 401);
    let (status, _) = get_with_key(&mock, &path, Some(SCOPED_KEY)).await;
    assert_eq!(status, 404, "the fault");
    let (status, _) = get_with_key(&mock, &path, Some(SCOPED_KEY)).await;
    assert_eq!(status, 200, "the fault is used up");
}

/// The scoped key is masked in the request log and the log lines like the
/// first one, although it starts with it.
#[tokio::test]
async fn the_scoped_key_never_reaches_a_log() {
    let lines = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&lines);
    let mock = start_with(MockConfig {
        scoped_key: Some(ScopedKey {
            key: SCOPED_KEY.to_owned(),
            session: SESSION.to_owned(),
        }),
        log: Some(Arc::new(move |line: &str| {
            sink.lock().expect("no panic").push(line.to_owned());
        })),
        ..MockConfig::default()
    })
    .await;
    let encoded = SCOPED_KEY.replace('-', "%2D");
    let path = format!("/api/{SCOPED_KEY}/{encoded}?x-api-key={SCOPED_KEY}&next=/a/{SCOPED_KEY}");
    get_with_key(&mock, &path, None).await;

    let logged = format!(
        "{:?} {:?}",
        mock.requests(),
        lines.lock().expect("no panic")
    );
    assert!(logged.contains("/api/***/***"), "{logged}");
    for part in [SCOPED_KEY, &encoded, "scoped-5f2c", "scoped%2D5f2c"] {
        assert!(!logged.contains(part), "{part} in {logged}");
    }
}
