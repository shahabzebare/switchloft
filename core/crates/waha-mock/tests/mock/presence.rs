//! `POST /api/{session}/presence` (M3-02: R5, AC3).

use serde_json::{Value, json};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, SESSION};

use crate::common::{ENGINES, KEY, post_json, post_raw, start, start_engine};

fn presence_path(session: &str) -> String {
    format!("/api/{session}/presence")
}

async fn set(mock: &waha_mock::MockHandle, body: &Value) -> (u16, Value) {
    let (status, answer) = post_json(mock, &presence_path(SESSION), Some(KEY), body).await;
    (status.as_u16(), answer)
}

#[tokio::test]
async fn presence_accepts_online_and_offline_without_a_chat_id() {
    for engine in ENGINES {
        let mock = start_engine(engine).await;
        for presence in ["online", "offline"] {
            let (status, answer) = set(&mock, &json!({ "presence": presence })).await;
            assert_eq!(status, 201, "{engine}: {presence}");
            assert_eq!(answer, json!({}), "{engine}");
        }
    }
}

#[tokio::test]
async fn presence_accepts_typing_with_a_chat_id() {
    let mock = start().await;
    for presence in ["typing", "recording", "paused"] {
        for chat in [ENGLISH_CHAT, GROUP_CHAT] {
            let body = json!({ "presence": presence, "chatId": chat });
            assert_eq!(set(&mock, &body).await.0, 201, "{presence} in {chat}");
        }
    }
}

#[tokio::test]
async fn a_null_chat_id_counts_as_absent() {
    let mock = start().await;
    let body = json!({ "presence": "offline", "chatId": null });
    assert_eq!(set(&mock, &body).await.0, 201);
    let body = json!({ "presence": "typing", "chatId": null });
    assert_eq!(set(&mock, &body).await.0, 400);
}

#[tokio::test]
async fn presence_rejects_an_unknown_value_or_a_wrong_chat_id() {
    let mock = start().await;
    for body in [
        json!({ "presence": "away" }),
        json!({}),
        json!({ "presence": 1 }),
        json!({ "presence": "typing" }),
        json!({ "presence": "online", "chatId": ENGLISH_CHAT }),
        json!({ "presence": "paused", "chatId": 5 }),
    ] {
        let (status, answer) = set(&mock, &body).await;
        assert_eq!(status, 400, "{body}");
        assert_eq!(answer["statusCode"], 400, "{body}");
    }
    let (status, _) = post_raw(
        &mock,
        &presence_path(SESSION),
        Some("application/json"),
        "{",
    )
    .await;
    assert_eq!(status, 400, "broken JSON");
}

#[tokio::test]
async fn presence_on_an_unknown_session_is_404() {
    let mock = start().await;
    let body = json!({ "presence": "offline" });
    let (status, answer) = post_json(&mock, &presence_path("nobody"), Some(KEY), &body).await;
    assert_eq!(status, 404);
    assert_eq!(answer["statusCode"], 404);
}

#[tokio::test]
async fn presence_needs_the_key() {
    let mock = start().await;
    let body = json!({ "presence": "offline" });
    let (status, _) = post_json(&mock, &presence_path(SESSION), None, &body).await;
    assert_eq!(status, 401);
}
