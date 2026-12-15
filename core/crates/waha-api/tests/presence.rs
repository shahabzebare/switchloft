//! The presence endpoints against wiremock (spec M1-06, R8; research
//! receiving §5.3).

mod support;

use serde_json::json;
use support::{Sent, Server, chat};
use waha_api::Presence;
use wiremock::ResponseTemplate;

/// `chatId` is required for typing, recording and paused, and must be left
/// out for online and offline.
#[tokio::test]
async fn set_presence_posts_a_chat_only_for_chat_presences() {
    let server = Server::answering(ResponseTemplate::new(201)).await;
    let cases = [
        (Presence::Online, json!({ "presence": "online" })),
        (Presence::Offline, json!({ "presence": "offline" })),
        (
            Presence::Typing {
                chat: chat("111@c.us"),
            },
            json!({ "presence": "typing", "chatId": "111@c.us" }),
        ),
        (
            Presence::Recording {
                chat: chat("111@g.us"),
            },
            json!({ "presence": "recording", "chatId": "111@g.us" }),
        ),
        (
            Presence::Paused {
                chat: chat("111@lid"),
            },
            json!({ "presence": "paused", "chatId": "111@lid" }),
        ),
    ];
    for (presence, _) in &cases {
        server
            .client
            .set_presence("default", presence)
            .await
            .expect("the presence is set");
    }
    let expected = cases.map(|(_, body)| Sent::new("POST", "/api/default/presence", Some(body)));
    assert_eq!(server.requests().await, expected);
}

#[tokio::test]
async fn subscribe_presence_posts_without_a_body() {
    let server = Server::answering(ResponseTemplate::new(201)).await;
    server
        .client
        .subscribe_presence("default", &chat("123@c.us"))
        .await
        .expect("subscribed");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/default/presence/123%40c.us/subscribe",
            None
        )]
    );
}
