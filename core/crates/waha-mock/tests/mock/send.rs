//! Sending a text (spec M4-01, design notes): `POST /api/sendText`, with a
//! pre-generated id from `GET /api/{session}/new-message-id`, and the
//! `message.any` echo of what was sent.

use serde_json::{Value, json};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, ME, SESSION};
use waha_mock::{Fault, MockConfig};

use crate::common::{KEY, encoded, get, next_event, post_json, start, start_with, ws};

async fn send(mock: &waha_mock::MockHandle, body: &Value) -> (u16, Value) {
    let (status, answer) = post_json(mock, "/api/sendText", Some(KEY), body).await;
    (status.as_u16(), answer)
}

async fn new_id(mock: &waha_mock::MockHandle) -> (u16, Value) {
    let (status, answer) = get(mock, &format!("/api/{SESSION}/new-message-id")).await;
    (status.as_u16(), answer)
}

/// Each call gives a new bare id, from the seeded counter.
#[tokio::test]
async fn new_message_id_gives_a_new_bare_id_each_time() {
    let mock = start().await;
    let (status, first) = new_id(&mock).await;
    assert_eq!(status, 200);
    let (_, second) = new_id(&mock).await;
    let first = first["id"].as_str().expect("an id");
    let second = second["id"].as_str().expect("an id");
    assert!(first.starts_with("3EB0"), "{first}");
    assert_ne!(first, second);
    assert!(!first.contains(['_', '@']), "a bare id: {first}");

    let (status, _) = get(&mock, "/api/nobody/new-message-id").await;
    assert_eq!(status.as_u16(), 404, "no such session");
}

/// Research sending §2.1: the route came with 2026.4.3.
#[tokio::test]
async fn new_message_id_is_missing_before_2026_4_3() {
    let mock = start_with(MockConfig {
        version: "2026.4.2".to_owned(),
        ..MockConfig::default()
    })
    .await;
    assert_eq!(new_id(&mock).await.0, 404);
}

/// The answer is the `WAMessage` of the new message, with the id that was
/// sent; the socket gets it as `message.any` from the API, and a read finds
/// it by that id.
#[tokio::test]
async fn send_text_answers_with_the_message_and_echoes_it() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=message.any").await;
    let body = json!({
        "session": SESSION,
        "chatId": ENGLISH_CHAT,
        "text": "Hi there",
        "linkPreview": false,
        "id": "3EB0PREGENERATED",
    });
    let (status, sent) = send(&mock, &body).await;
    assert_eq!(status, 201);
    let full = format!("true_{ENGLISH_CHAT}_3EB0PREGENERATED");
    assert_eq!(sent["id"], json!(full));
    assert_eq!(sent["fromMe"], json!(true));
    assert_eq!(sent["from"], json!(ME));
    assert_eq!(sent["to"], json!(ENGLISH_CHAT));
    assert_eq!(sent["body"], json!("Hi there"));
    assert_eq!(sent["ack"], json!(1));
    assert_eq!(sent["source"], json!("api"));
    assert_eq!(sent["timestamp"], json!(mock.now_ms() / 1000));

    let echo = next_event(&mut socket).await;
    assert_eq!(echo["event"], json!("message.any"));
    assert_eq!(echo["payload"], sent);

    let path = format!(
        "/api/{SESSION}/chats/{}/messages/3EB0PREGENERATED?downloadMedia=false",
        encoded(ENGLISH_CHAT)
    );
    let (status, found) = get(&mock, &path).await;
    assert_eq!(status.as_u16(), 200);
    assert_eq!(found["id"], json!(full));
}

/// Without an `id` the mock makes one; in a group the id names the sender.
#[tokio::test]
async fn send_text_makes_an_id_and_names_the_sender_in_a_group() {
    let mock = start().await;
    let body = json!({ "session": SESSION, "chatId": GROUP_CHAT, "text": "All of you" });
    let (status, sent) = send(&mock, &body).await;
    assert_eq!(status, 201);
    let id = sent["id"].as_str().expect("an id");
    let prefix = format!("true_{GROUP_CHAT}_3EB0");
    assert!(id.starts_with(&prefix), "{id}");
    assert!(id.ends_with(&format!("_{ME}")), "{id}");
}

/// A body without what a send needs is a 400; an unknown session a 404.
#[tokio::test]
async fn send_text_refuses_a_bad_body_or_an_unknown_session() {
    let mock = start().await;
    for body in [
        json!({ "chatId": ENGLISH_CHAT, "text": "hi" }),
        json!({ "session": SESSION, "text": "hi" }),
        json!({ "session": SESSION, "chatId": ENGLISH_CHAT }),
        json!({ "session": SESSION, "chatId": ENGLISH_CHAT, "text": 5 }),
        json!({ "session": SESSION, "chatId": ENGLISH_CHAT, "text": "hi", "id": 5 }),
    ] {
        assert_eq!(send(&mock, &body).await.0, 400, "{body}");
    }
    let body = json!({ "session": "nobody", "chatId": ENGLISH_CHAT, "text": "hi" });
    assert_eq!(send(&mock, &body).await.0, 404);
}

/// The faults a send must handle (research sending §8): a timelock answers
/// with research's text, and the send stores and echoes nothing.
#[tokio::test]
async fn a_faulted_send_stores_nothing() {
    let mock = start().await;
    mock.fault("/api/sendText", Fault::status(463))
        .expect("a valid fault");
    let body = json!({
        "session": SESSION,
        "chatId": ENGLISH_CHAT,
        "text": "hi",
        "id": "3EB0LOCKED",
    });
    let (status, answer) = send(&mock, &body).await;
    assert_eq!(status, 463);
    assert_eq!(answer["message"], json!("server returned error 463"));
    let path = format!(
        "/api/{SESSION}/chats/{}/messages/3EB0LOCKED",
        encoded(ENGLISH_CHAT)
    );
    assert_eq!(get(&mock, &path).await.0.as_u16(), 404);
}
