//! API keys and unknown sessions (R3, AC2).

use serde_json::json;
use waha_mock::seed::ENGLISH_CHAT;

use crate::common::{get, get_with_key, post_json, start};

fn unauthorized() -> serde_json::Value {
    json!({ "message": "Unauthorized", "statusCode": 401 })
}

#[tokio::test]
async fn a_missing_key_gets_401() {
    let mock = start().await;
    let (status, body) = get_with_key(&mock, "/api/sessions", None).await;
    assert_eq!(status, 401);
    assert_eq!(body, unauthorized());
}

#[tokio::test]
async fn a_wrong_key_gets_401() {
    let mock = start().await;
    let (status, body) = get_with_key(&mock, "/api/sessions", Some("not-the-key")).await;
    assert_eq!(status, 401);
    assert_eq!(body, unauthorized());
}

#[tokio::test]
async fn the_key_works_as_a_lowercase_query_param() {
    let mock = start().await;
    let (status, _) = get_with_key(&mock, "/api/sessions?x-api-key=dev-key", None).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn the_query_param_must_be_lowercase() {
    let mock = start().await;
    let (status, _) = get_with_key(&mock, "/api/sessions?X-Api-Key=dev-key", None).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn every_api_path_needs_a_key_even_unknown_ones() {
    let mock = start().await;
    let (status, _) = get_with_key(&mock, "/api/no/such/route", None).await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn ping_needs_no_key() {
    let mock = start().await;
    let (status, _) = get_with_key(&mock, "/ping", None).await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn an_unknown_session_gets_404() {
    let mock = start().await;
    let (status, _) = get(&mock, "/api/nobody/chats/overview").await;
    assert_eq!(status, 404);
    let path = format!(
        "/api/nobody/chats/{}/messages",
        ENGLISH_CHAT.replace('@', "%40")
    );
    let (status, _) = get(&mock, &path).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_emit_hook_needs_a_key() {
    let mock = start().await;
    let body = json!({ "session": "default", "event": "message.any", "payload": {} });
    let (status, _) = post_json(&mock, "/_mock/emit", None, &body).await;
    assert_eq!(status, 401);
}
