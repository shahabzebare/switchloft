//! The tap that hears requests that reach WhatsApp (spec M3-19, R3 and R5):
//! when it hears one, and which client it doesn't hear.

mod session_support;

use std::time::{Duration, Instant};

use serde_json::json;
use session_support::{received, reply, server_with, tapped_client};
use waha_api::{MessagesQuery, Presence, SeenMessages};
use waha_types::{ChatId, MessageId};
use wiremock::MockServer;

const SESSION: &str = "default";

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

fn chat(id: &str) -> ChatId {
    ChatId::parse(id).expect("chat id parses")
}

async fn created() -> MockServer {
    server_with(reply(201, &json!({}))).await
}

/// A picture counts as reaching WhatsApp whether or not it is refreshed.
/// With `refresh=true` WAHA always asks WhatsApp. Without it, WAHA answers
/// from its 24 h cache (research contacts §7, item 3); a picture that isn't
/// in it, a new contact's for one, is assumed to be fetched from WhatsApp,
/// and whether that shows the account online isn't documented (spec M3-19,
/// open question). The avatars fetch pictures with `refresh=false` on their
/// own, also while the app isn't in use (spec M3-17). So the policy hears
/// every picture request: at worst, one `offline` more than needed per
/// picture request.
#[tokio::test]
async fn a_picture_counts_as_reaching_whatsapp_refreshed_or_not() {
    let server = server_with(reply(200, &json!({ "url": null }))).await;
    let (client, heard) = tapped_client(&server);
    let (contact, group) = (chat("111@c.us"), chat("333@g.us"));
    let pictures = [
        "GET /api/{session}/chats/{chatId}/picture",
        "GET /api/contacts/profile-picture",
        "GET /api/{session}/groups/{id}/picture",
    ];
    for refresh in [false, true] {
        let _ = client.chat_picture(SESSION, &contact, refresh).await;
        let _ = client.contact_picture(SESSION, &contact, refresh).await;
        let _ = client.group_picture(SESSION, &group, refresh).await;
        let got = heard.take();
        let sessions: Vec<&str> = got.iter().map(|(session, _)| session.as_str()).collect();
        assert_eq!(sessions, [SESSION; 3], "refresh={refresh}");
        let endpoints: Vec<&str> = got.iter().map(|(_, name)| name.as_str()).collect();
        assert_eq!(endpoints, pictures, "refresh={refresh}");
    }
}

/// A message read is answered from what WAHA has stored, except when it asks
/// for the media: then WAHA downloads the file from WhatsApp before it
/// answers (spec M3-12). That is how the media cache gets a file whose link
/// has expired, in the background.
#[tokio::test]
async fn a_message_reaches_whatsapp_only_when_its_media_is_downloaded() {
    let server = server_with(reply(404, &json!({ "message": "no such message" }))).await;
    let (client, heard) = tapped_client(&server);
    let contact = chat("111@c.us");
    let id = MessageId::parse("false_111@c.us_AAAA").expect("message id parses");
    let _ = client.message(SESSION, &contact, &id, false).await;
    assert_eq!(heard.take(), [], "from what WAHA has stored");

    let _ = client.message(SESSION, &contact, &id, true).await;
    assert_eq!(
        heard.take(),
        [(
            SESSION.to_owned(),
            "GET /api/{session}/chats/{chatId}/messages/{messageId}".to_owned()
        )]
    );
}

/// A page of a chat's history is answered from what WAHA has stored, except
/// when it asks for the media: then WAHA downloads each message's file from
/// WhatsApp before it answers.
#[tokio::test]
async fn a_history_page_reaches_whatsapp_only_when_its_media_is_downloaded() {
    let server = server_with(reply(200, &json!([]))).await;
    let (client, heard) = tapped_client(&server);
    let contact = chat("111@c.us");
    let _ = client
        .chat_messages(SESSION, &contact, &MessagesQuery::new(10))
        .await;
    let _ = client.all_messages(SESSION, 1, 10, 0).await;
    assert_eq!(heard.take(), [], "from what WAHA has stored");

    let with_media = MessagesQuery {
        download_media: true,
        ..MessagesQuery::new(10)
    };
    let _ = client.chat_messages(SESSION, &contact, &with_media).await;
    assert_eq!(
        heard.take(),
        [(
            SESSION.to_owned(),
            "GET /api/{session}/chats/{chatId}/messages".to_owned()
        )]
    );
}

/// R5: the presence policy sends its own calls through a client without the
/// tap, so they never set it off again. The client it came from still has
/// it.
#[tokio::test]
async fn a_client_without_the_tap_is_not_heard() {
    let server = created().await;
    let (client, heard) = tapped_client(&server);
    let quiet = client.without_tap();
    quiet
        .set_presence(SESSION, &Presence::Offline)
        .await
        .expect("sent");
    quiet
        .send_seen(SESSION, &chat("111@c.us"), SeenMessages::AllUnread, None)
        .await
        .expect("sent");
    assert_eq!(received(&server).await.len(), 2, "both were sent");
    assert_eq!(heard.take(), []);

    client
        .set_presence(SESSION, &Presence::Offline)
        .await
        .expect("sent");
    let heard = heard.take();
    assert_eq!(
        heard,
        [(
            SESSION.to_owned(),
            "POST /api/{session}/presence".to_owned()
        )]
    );
}

/// R3: the tap hears a request once it is over, so whatever the policy sends
/// then comes after it. A request whose caller stops waiting may have reached
/// WhatsApp all the same, so it is heard when it is dropped.
#[tokio::test]
async fn a_request_is_heard_when_it_is_over_also_when_its_caller_gives_up() {
    let server = MockServer::start().await;
    let held = reply(201, &json!({})).set_delay(Duration::from_secs(3600));
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(held)
        .mount(&server)
        .await;
    let (client, heard) = tapped_client(&server);
    let call = tokio::spawn(async move {
        client
            .send_seen(SESSION, &chat("111@c.us"), SeenMessages::AllUnread, None)
            .await
    });
    let started = Instant::now();
    while received(&server).await.is_empty() {
        assert!(started.elapsed() < WAIT, "timed out: the request");
        tokio::task::yield_now().await;
    }
    assert_eq!(heard.all(), [], "it has no answer yet");

    call.abort();
    let _ = call.await;
    assert_eq!(
        heard.take(),
        [(SESSION.to_owned(), "POST /api/sendSeen".to_owned())]
    );
}
