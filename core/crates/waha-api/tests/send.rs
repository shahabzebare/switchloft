//! The send endpoints and message actions against wiremock (spec M1-06,
//! R1–R5). Payloads follow the examples of research sending §5.

mod support;

use serde_json::{Value, json};
use support::{Sent, Server, chat};
use waha_api::{
    ApiError, EditMessageRequest, FileInput, FileSource, Mention, SeenMessages, SendFileRequest,
    SendResult, SendTextRequest, SendVideoRequest, SendVoiceRequest, VideoFile,
};
use waha_types::{Ack, MessageId, WahaVersion};
use wiremock::ResponseTemplate;

const DATA: &str = "/9j/4AAQSkZJRg==";
const LINK: &str = "https://example.com/photo.jpg";

fn message_id(id: &str) -> MessageId {
    MessageId::parse(id).expect("message id parses")
}

fn file(mimetype: &str, filename: &str, source: FileSource) -> FileInput {
    FileInput {
        mimetype: mimetype.to_owned(),
        filename: Some(filename.to_owned()),
        source,
    }
}

fn created(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(body)
}

// ---- R1: sends ----------------------------------------------------------------

#[tokio::test]
async fn send_text_posts_every_field_and_returns_the_message() {
    let server = Server::answering(created(json!({
        "id": "true_123@g.us_BBBBBBBBBBBBBBBBB",
        "timestamp": 1_666_943_582,
        "from": "11111111111@c.us",
        "fromMe": true,
        "to": "123@g.us",
        "body": "Hi @2132132130, see https://github.com/",
        "hasMedia": false,
        "ack": 1,
        "ackName": "SERVER",
        "replyTo": { "id": "AAAAAAAAAAAAAAAAAAAA", "participant": "2132132130@c.us" },
        "_data": {}
    })))
    .await;
    let request = SendTextRequest {
        reply_to: Some(message_id(
            "false_123@g.us_AAAAAAAAAAAAAAAAAAAA_2132132130@c.us",
        )),
        mentions: vec![Mention::User(chat("2132132130@c.us")), Mention::All],
        link_preview: false,
        link_preview_high_quality: true,
        id: Some("BBBBBBBBBBBBBBBBB".to_owned()),
        ..SendTextRequest::new(chat("123@g.us"), "Hi @2132132130, see https://github.com/")
    };
    let message = server
        .client
        .send_text("default", &request)
        .await
        .expect("the text is sent");
    assert_eq!(message.id, "true_123@g.us_BBBBBBBBBBBBBBBBB");
    assert_eq!(message.ack, Some(Ack::Server));
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/sendText",
            Some(json!({
                "session": "default",
                "chatId": "123@g.us",
                "text": "Hi @2132132130, see https://github.com/",
                "reply_to": "false_123@g.us_AAAAAAAAAAAAAAAAAAAA_2132132130@c.us",
                "mentions": ["2132132130@c.us", "all"],
                "linkPreview": false,
                "linkPreviewHighQuality": true,
                "id": "BBBBBBBBBBBBBBBBB"
            }))
        )]
    );
}

/// The optional fields are left out, not sent as `null` or `[]`; the two
/// preview flags are always there.
#[tokio::test]
async fn send_text_omits_the_fields_that_are_not_set() {
    let server = Server::answering(created(
        json!({ "id": "true_111@c.us_AAAA", "timestamp": 1, "_data": {} }),
    ))
    .await;
    server
        .client
        .send_text("sales", &SendTextRequest::new(chat("111@c.us"), "Hello"))
        .await
        .expect("the text is sent");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/sendText",
            Some(json!({
                "session": "sales",
                "chatId": "111@c.us",
                "text": "Hello",
                "linkPreview": true,
                "linkPreviewHighQuality": false
            }))
        )]
    );
}

/// With `data`, and every optional field.
#[tokio::test]
async fn send_image_posts_base64_data_with_caption_reply_and_mentions() {
    let server = Server::answering(created(json!({}))).await;
    let image = file("image/jpeg", "photo.jpg", FileSource::Data(DATA.to_owned()));
    let request = SendFileRequest {
        caption: Some("Look, @333".to_owned()),
        reply_to: Some(message_id("false_111@g.us_AAAA_333@c.us")),
        mentions: vec![Mention::User(chat("333@c.us"))],
        ..SendFileRequest::new(chat("111@g.us"), image)
    };
    server
        .client
        .send_image("default", &request)
        .await
        .expect("the image is sent");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/sendImage",
            Some(json!({
                "session": "default",
                "chatId": "111@g.us",
                "file": { "mimetype": "image/jpeg", "filename": "photo.jpg", "data": DATA },
                "caption": "Look, @333",
                "reply_to": "false_111@g.us_AAAA_333@c.us",
                "mentions": ["333@c.us"]
            }))
        )]
    );
}

/// With `url`, and nothing optional.
#[tokio::test]
async fn send_file_posts_a_url() {
    let server = Server::answering(created(json!({}))).await;
    let document = file(
        "application/pdf",
        "doc.pdf",
        FileSource::Url(LINK.to_owned()),
    );
    server
        .client
        .send_file("default", &SendFileRequest::new(chat("111@c.us"), document))
        .await
        .expect("the file is sent");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/sendFile",
            Some(json!({
                "session": "default",
                "chatId": "111@c.us",
                "file": { "mimetype": "application/pdf", "filename": "doc.pdf", "url": LINK }
            }))
        )]
    );
}

/// `convert` is sent when it is `false` too; `asNote` only when it is set.
#[tokio::test]
async fn send_video_always_posts_convert_and_the_file_name() {
    let server = Server::answering(ResponseTemplate::new(201)).await;
    let video = VideoFile {
        mimetype: "video/mp4".to_owned(),
        filename: "video.mp4".to_owned(),
        source: FileSource::Data(DATA.to_owned()),
    };
    let plain = SendVideoRequest::new(chat("111@c.us"), video.clone(), false);
    let note = SendVideoRequest {
        as_note: true,
        caption: Some("Watch, @all".to_owned()),
        reply_to: Some(message_id("false_111@g.us_AAAA_333@lid")),
        mentions: vec![Mention::All],
        ..SendVideoRequest::new(chat("111@g.us"), video, true)
    };
    for request in [&plain, &note] {
        server
            .client
            .send_video("default", request)
            .await
            .expect("the video is sent");
    }
    let file = json!({ "mimetype": "video/mp4", "filename": "video.mp4", "data": DATA });
    assert_eq!(
        server.requests().await,
        [
            Sent::new(
                "POST",
                "/api/sendVideo",
                Some(json!({
                    "session": "default",
                    "chatId": "111@c.us",
                    "file": file,
                    "convert": false
                }))
            ),
            Sent::new(
                "POST",
                "/api/sendVideo",
                Some(json!({
                    "session": "default",
                    "chatId": "111@g.us",
                    "file": file,
                    "convert": true,
                    "asNote": true,
                    "caption": "Watch, @all",
                    "reply_to": "false_111@g.us_AAAA_333@lid",
                    "mentions": ["all"]
                }))
            ),
        ]
    );
}

#[tokio::test]
async fn send_voice_always_posts_convert() {
    let server = Server::answering(created(json!({}))).await;
    let recording = FileInput {
        mimetype: "audio/ogg; codecs=opus".to_owned(),
        filename: None,
        source: FileSource::Url("https://example.com/x.opus".to_owned()),
    };
    let plain = SendVoiceRequest::new(chat("111@c.us"), recording.clone(), false);
    let reply = SendVoiceRequest {
        reply_to: Some(message_id("false_111@c.us_AAAA")),
        ..SendVoiceRequest::new(chat("111@c.us"), recording, true)
    };
    for request in [&plain, &reply] {
        server
            .client
            .send_voice("default", request)
            .await
            .expect("the voice note is sent");
    }
    let file = json!({ "mimetype": "audio/ogg; codecs=opus", "url": "https://example.com/x.opus" });
    assert_eq!(
        server.requests().await,
        [
            Sent::new(
                "POST",
                "/api/sendVoice",
                Some(json!({
                    "session": "default",
                    "chatId": "111@c.us",
                    "file": file,
                    "convert": false
                }))
            ),
            Sent::new(
                "POST",
                "/api/sendVoice",
                Some(json!({
                    "session": "default",
                    "chatId": "111@c.us",
                    "file": file,
                    "convert": true,
                    "reply_to": "false_111@c.us_AAAA"
                }))
            ),
        ]
    );
}

// ---- R2 (AC2): media responses ------------------------------------------------

async fn send_image_answered(response: ResponseTemplate) -> SendResult {
    let server = Server::answering(response).await;
    let image = file("image/jpeg", "a.jpg", FileSource::Data(DATA.to_owned()));
    server
        .client
        .send_image("default", &SendFileRequest::new(chat("111@c.us"), image))
        .await
        .expect("a 201 is a success")
}

#[tokio::test]
async fn send_image_with_an_empty_201_body_is_ok() {
    let result = send_image_answered(ResponseTemplate::new(201)).await;
    assert_eq!(
        result,
        SendResult {
            id: None,
            raw: None
        }
    );
}

#[tokio::test]
async fn send_image_with_an_id_in_the_201_body_returns_it() {
    let body = json!({ "id": "true_111@c.us_AAAA" });
    let result = send_image_answered(created(body.clone())).await;
    assert_eq!(
        result,
        SendResult {
            id: Some("true_111@c.us_AAAA".to_owned()),
            raw: Some(body),
        }
    );
}

// ---- R4: actions --------------------------------------------------------------

#[tokio::test]
async fn react_puts_the_reaction_and_an_empty_one_removes_it() {
    let server = Server::answering(ResponseTemplate::new(200).set_body_json(json!({}))).await;
    let message = message_id("false_111@c.us_AAAA");
    for reaction in ["👍", ""] {
        server
            .client
            .react("default", &message, reaction)
            .await
            .expect("the reaction is set");
    }
    let expected = ["👍", ""].map(|reaction| {
        Sent::new(
            "PUT",
            "/api/reaction",
            Some(json!({
                "session": "default",
                "messageId": "false_111@c.us_AAAA",
                "reaction": reaction
            })),
        )
    });
    assert_eq!(server.requests().await, expected);
}

#[tokio::test]
async fn edit_message_puts_the_text_to_the_message_path() {
    let server = Server::answering(ResponseTemplate::new(200).set_body_json(json!({}))).await;
    let message = message_id("true_111@c.us_AAA");
    let mention = EditMessageRequest {
        mentions: vec![Mention::User(chat("333@c.us"))],
        link_preview: false,
        link_preview_high_quality: true,
        ..EditMessageRequest::new("Hello @333")
    };
    for request in [&EditMessageRequest::new("Hello (edited)"), &mention] {
        server
            .client
            .edit_message("default", &chat("111@c.us"), &message, request)
            .await
            .expect("the message is edited");
    }
    let target = "/api/default/chats/111%40c.us/messages/true_111%40c.us_AAA";
    assert_eq!(
        server.requests().await,
        [
            Sent::new(
                "PUT",
                target,
                Some(json!({
                    "text": "Hello (edited)",
                    "linkPreview": true,
                    "linkPreviewHighQuality": false
                }))
            ),
            Sent::new(
                "PUT",
                target,
                Some(json!({
                    "text": "Hello @333",
                    "mentions": ["333@c.us"],
                    "linkPreview": false,
                    "linkPreviewHighQuality": true
                }))
            ),
        ]
    );
}

#[tokio::test]
async fn delete_message_deletes_the_message_path_without_a_body() {
    let server = Server::answering(ResponseTemplate::new(200)).await;
    server
        .client
        .delete_message(
            "my session",
            &chat("111@g.us"),
            &message_id("true_111@g.us_4CC5AAAA_9999@lid"),
        )
        .await
        .expect("the message is deleted");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "DELETE",
            "/api/my%20session/chats/111%40g.us/messages/true_111%40g.us_4CC5AAAA_9999%40lid",
            None
        )]
    );
}

/// The whole chat, then single messages of a group member (research sending
/// §5.10).
#[tokio::test]
async fn send_seen_posts_message_ids_and_participant_only_when_given() {
    let server = Server::answering(created(json!({}))).await;
    server
        .client
        .send_seen("default", &chat("111@c.us"), SeenMessages::AllUnread, None)
        .await
        .expect("the chat is seen");
    server
        .client
        .send_seen(
            "default",
            &chat("111@g.us"),
            SeenMessages::Only(&[
                message_id("false_111@g.us_AAAA_333@c.us"),
                message_id("false_111@g.us_BBBB_333@c.us"),
            ]),
            Some(&chat("333@c.us")),
        )
        .await
        .expect("the messages are seen");
    assert_eq!(
        server.requests().await,
        [
            Sent::new(
                "POST",
                "/api/sendSeen",
                Some(json!({ "session": "default", "chatId": "111@c.us" }))
            ),
            Sent::new(
                "POST",
                "/api/sendSeen",
                Some(json!({
                    "session": "default",
                    "chatId": "111@g.us",
                    "messageIds": [
                        "false_111@g.us_AAAA_333@c.us",
                        "false_111@g.us_BBBB_333@c.us"
                    ],
                    "participant": "333@c.us"
                }))
            ),
        ]
    );
}

/// WAHA reads a request without ids as "every unread message", so a list that
/// a caller filtered down to nothing must not become one (M1-06b, R5).
#[tokio::test]
async fn send_seen_with_an_empty_list_sends_nothing() {
    let server = Server::answering(created(json!({}))).await;
    for participant in [None, Some(&chat("333@c.us"))] {
        server
            .client
            .send_seen(
                "default",
                &chat("111@g.us"),
                SeenMessages::Only(&[]),
                participant,
            )
            .await
            .expect("there is nothing to mark");
    }
    assert_eq!(server.requests().await, []);
}

#[tokio::test]
async fn start_typing_posts_session_and_chat() {
    let server = Server::answering(ResponseTemplate::new(201)).await;
    server
        .client
        .start_typing("default", &chat("111@c.us"))
        .await
        .expect("typing starts");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/startTyping",
            Some(json!({ "session": "default", "chatId": "111@c.us" }))
        )]
    );
}

#[tokio::test]
async fn stop_typing_posts_session_and_chat() {
    let server = Server::answering(ResponseTemplate::new(201)).await;
    server
        .client
        .stop_typing("default", &chat("111@c.us"))
        .await
        .expect("typing stops");
    assert_eq!(
        server.requests().await,
        [Sent::new(
            "POST",
            "/api/stopTyping",
            Some(json!({ "session": "default", "chatId": "111@c.us" }))
        )]
    );
}

/// `@s.whatsapp.net` is never sent (research receiving §6): message ids go
/// out in their canonical form, in a body as well as in a path.
#[tokio::test]
async fn message_ids_in_bodies_never_hold_s_whatsapp_net() {
    let server = Server::answering(created(
        json!({ "id": "true_1@g.us_B", "timestamp": 1, "_data": {} }),
    ))
    .await;
    let raw = message_id("false_1@g.us_AAAA_2@s.whatsapp.net");
    let client = &server.client;
    client
        .react("default", &raw, "👍")
        .await
        .expect("the reaction is set");
    client
        .send_seen(
            "default",
            &chat("1@g.us"),
            SeenMessages::Only(std::slice::from_ref(&raw)),
            None,
        )
        .await
        .expect("the message is seen");
    let reply = SendTextRequest {
        reply_to: Some(raw),
        ..SendTextRequest::new(chat("1@g.us"), "Hi")
    };
    client
        .send_text("default", &reply)
        .await
        .expect("the reply is sent");
    let ids: Vec<Value> = server
        .requests()
        .await
        .into_iter()
        .filter_map(|request| request.body)
        .map(|body| {
            ["messageId", "messageIds", "reply_to"]
                .iter()
                .filter_map(|name| body.get(name))
                .cloned()
                .collect()
        })
        .collect();
    let canonical = "false_1@g.us_AAAA_2@c.us";
    assert_eq!(
        ids,
        [json!([canonical]), json!([[canonical]]), json!([canonical])]
    );
}

// ---- R4 and R5 (AC3): the pre-generated id ------------------------------------

async fn new_message_id_on(version: Option<&str>) -> (Result<String, ApiError>, Vec<Sent>) {
    let server = Server::answering(
        ResponseTemplate::new(200).set_body_json(json!({ "id": "BBBBBBBBBBBBBBBBB" })),
    )
    .await;
    let version = version.map(|text| WahaVersion::parse(text).expect("version parses"));
    server.client.set_server_version(version);
    let result = server.client.new_message_id("default").await;
    (result.map(|answer| answer.id), server.requests().await)
}

#[tokio::test]
async fn new_message_id_gets_an_id_from_2026_4_3() {
    for version in ["2026.4.3", "2026.10.1"] {
        let (id, requests) = new_message_id_on(Some(version)).await;
        assert_eq!(id.expect("supported"), "BBBBBBBBBBBBBBBBB", "{version}");
        assert_eq!(
            requests,
            [Sent::new("GET", "/api/default/new-message-id", None)],
            "{version}"
        );
    }
}

#[tokio::test]
async fn new_message_id_before_2026_4_3_is_unsupported_and_sends_nothing() {
    let (id, requests) = new_message_id_on(Some("2026.4.2")).await;
    assert!(matches!(id, Err(ApiError::Unsupported { .. })), "{id:?}");
    assert_eq!(requests, []);
}

/// R5 applies only to a known version.
#[tokio::test]
async fn new_message_id_with_an_unknown_version_is_sent() {
    let (id, requests) = new_message_id_on(None).await;
    assert_eq!(id.expect("sent"), "BBBBBBBBBBBBBBBBB");
    assert_eq!(requests.len(), 1);
}
