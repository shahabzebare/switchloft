//! Two runs of one scenario give byte-identical JSON (R5, AC5).

use std::time::Duration;

use serde_json::{Value, json};
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, SESSION};

use crate::common::{get, incoming_text, next_event, start, ws};

/// Starts a fresh mock, drives it through REST, events and the clock, and
/// returns everything it answered. The random port is replaced by `{base}`.
async fn run_scenario() -> String {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    let mut transcript = Vec::new();

    for path in [
        "/api/server/version".to_owned(),
        "/api/sessions?all=true".to_owned(),
        format!("/api/{SESSION}/chats/overview"),
    ] {
        transcript.push(json!({ "get": path, "body": get(&mock, &path).await.1 }));
    }
    for chat in [ENGLISH_CHAT, ARABIC_CHAT, GROUP_CHAT] {
        let path = format!(
            "/api/{SESSION}/chats/{}/messages?limit=100",
            chat.replace('@', "%40")
        );
        transcript.push(json!({ "get": path, "body": get(&mock, &path).await.1 }));
    }

    let message = incoming_text(ENGLISH_CHAT, "SCENARIO", 1_767_225_600, "scenario");
    mock.emit(SESSION, "message.any", message).expect("emit");
    mock.advance_clock(Duration::from_millis(250));
    let status = json!({ "name": SESSION, "status": "WORKING", "statuses": [], "data": null });
    mock.emit(SESSION, "session.status", status).expect("emit");
    transcript.push(json!({ "frame": next_event(&mut socket).await }));
    transcript.push(json!({ "frame": next_event(&mut socket).await }));

    let path = format!("/api/{SESSION}/chats/overview?limit=1");
    transcript.push(json!({ "get": path, "body": get(&mock, &path).await.1 }));

    // Sorted, so the snapshot doesn't depend on serde_json's `preserve_order`
    // feature, which any crate in the workspace could turn on.
    let mut transcript = Value::Array(transcript);
    transcript.sort_all_objects();
    let text = serde_json::to_string_pretty(&transcript).expect("JSON");
    text.replace(mock.base_url(), "{base}")
}

#[tokio::test]
async fn two_runs_of_a_scenario_are_identical() {
    let first = run_scenario().await;
    let second = run_scenario().await;
    assert_eq!(first, second, "two runs differ");
    insta::assert_snapshot!("scenario", first);
}
