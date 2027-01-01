//! The chats and messages read endpoints against wiremock (spec M1-05).
//! Payloads come from research receiving §4.2 and §5.1. Ids and names are
//! made up.

use std::num::NonZeroU32;
use std::time::Duration;

use serde_json::{Value, json};
use waha_api::{
    ApiError, ChatSummary, ClientConfig, MessagesQuery, MessagesSortBy, RateLimit, RetryPolicy,
    SortOrder, Url, WahaClient,
};
use waha_types::{ChatId, MessageId, WaMessage, WahaVersion};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const CHAT: &str = "11111111111@c.us";
const BARE_ID: &str = "AAAAAAAAAAAAAAAAAAAA";
const FULL_ID: &str = "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA";
/// [`FULL_ID`] as a path segment.
const FULL_ID_ESCAPED: &str = "false_11111111111%40c.us_AAAAAAAAAAAAAAAAAAAA";

/// A server that gives every request the same answer, and a client for it
/// that retries without delay and is never rate limited in practice.
async fn answering(response: ResponseTemplate) -> (MockServer, WahaClient) {
    let server = MockServer::start().await;
    Mock::given(any())
        .respond_with(response)
        .mount(&server)
        .await;
    let mut config = ClientConfig::new(Url::parse(&server.uri()).expect("mock URL parses"));
    let lots = NonZeroU32::new(10_000).expect("non-zero");
    config.session_rate = RateLimit::new(lots, lots);
    config.retry = RetryPolicy {
        max_retries: 1,
        min_delay: Duration::ZERO,
    };
    let client = WahaClient::new(config).expect("client builds");
    (server, client)
}

async fn answering_json(status: u16, body: Value) -> (MockServer, WahaClient) {
    answering(ResponseTemplate::new(status).set_body_json(body)).await
}

/// An error in the shape NestJS sends.
fn refusal(status: u16) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "statusCode": status, "message": "no" }))
}

/// The requests the server got, in order.
async fn received(server: &MockServer) -> Vec<Request> {
    server
        .received_requests()
        .await
        .expect("request recording is on")
}

/// The one request the server got, as `(method, path, query)`. The path and
/// query are as they went over the wire, still percent-encoded, but with the
/// params in name order (see [`by_name`]).
async fn sent(server: &MockServer) -> (String, String, Option<String>) {
    let requests = received(server).await;
    assert_eq!(requests.len(), 1, "one request: {requests:?}");
    let request = &requests[0];
    (
        request.method.to_string(),
        request.url.path().to_owned(),
        request.url.query().map(by_name),
    )
}

/// What [`sent`] gives for a request with a query.
fn request(method: &str, path: &str, query: &str) -> (String, String, Option<String>) {
    (method.to_owned(), path.to_owned(), Some(by_name(query)))
}

/// The query with its params in name order: the order of different params
/// means nothing, but params with the same name keep theirs.
fn by_name(query: &str) -> String {
    let mut params: Vec<&str> = query.split('&').collect();
    params.sort_by_key(|param| param.split('=').next());
    params.join("&")
}

fn chat(id: &str) -> ChatId {
    ChatId::parse(id).expect("chat id parses")
}

fn message_id(id: &str) -> MessageId {
    MessageId::parse(id).expect("message id parses")
}

/// A message like the one in research receiving §4.2.
fn message_json(media: Value) -> Value {
    json!({
        "id": FULL_ID,
        "timestamp": 1_666_943_582,
        "from": CHAT,
        "fromMe": false,
        "to": "22222222222@c.us",
        "body": "Hi there!",
        "hasMedia": !media.is_null(),
        "media": media,
        "ack": 1,
        "ackName": "SERVER",
        "replyTo": null,
        "_data": { "engine": "specific" }
    })
}

/// The decoded form of `json`, as `WaMessage` itself reads it.
fn decoded(json: Value) -> WaMessage {
    serde_json::from_value(json).expect("message decodes")
}

// ---- R1: the overview ---------------------------------------------------------

#[tokio::test]
async fn chats_overview_gets_one_page_of_summaries() {
    let last_message = message_json(Value::Null);
    let (server, client) = answering_json(
        200,
        json!([{
            "id": CHAT,
            "name": "Jane Doe",
            "picture": "https://pps.whatsapp.net/v/picture.jpg",
            "lastMessage": last_message,
            "_chat": { "id": CHAT, "unreadCount": 2 },
            "aNewField": true
        }]),
    )
    .await;
    let chats = client
        .chats_overview("default", 50, 100, &[])
        .await
        .expect("a page");
    assert_eq!(
        sent(&server).await,
        request("GET", "/api/default/chats/overview", "limit=50&offset=100")
    );
    assert_eq!(
        chats,
        [ChatSummary {
            id: CHAT.to_owned(),
            name: Some("Jane Doe".to_owned()),
            picture: Some("https://pps.whatsapp.net/v/picture.jpg".to_owned()),
            last_message: Some(last_message),
            chat: Some(json!({ "id": CHAT, "unreadCount": 2 })),
        }]
    );

    let (_server, client) = answering(refusal(404)).await;
    let missing = client.chats_overview("gone", 50, 0, &[]).await;
    assert!(
        matches!(missing, Err(ApiError::NotFound { .. })),
        "{missing:?}"
    );
}

/// AC2: `ids` is repeated, once per id, in the order given.
#[tokio::test]
async fn chats_overview_sends_one_ids_param_per_id() {
    let (server, client) = answering_json(200, json!([])).await;
    let ids = [
        chat("11111111111@c.us"),
        chat("22222222222@lid"),
        chat("33333333333@g.us"),
    ];
    let chats = client
        .chats_overview("default", 20, 0, &ids)
        .await
        .expect("an empty page");
    assert_eq!(chats, []);
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            "/api/default/chats/overview",
            "limit=20&offset=0\
             &ids=11111111111%40c.us&ids=22222222222%40lid&ids=33333333333%40g.us"
        )
    );
}

/// AC5: `null` and missing fields decode, and don't fail the page.
#[tokio::test]
async fn chat_summary_with_null_and_missing_fields_decodes() {
    let (_server, client) = answering_json(
        200,
        json!([
            { "id": CHAT, "name": null, "picture": null, "_chat": {} },
            { "id": "22222222222@lid", "lastMessage": null, "_chat": null }
        ]),
    )
    .await;
    let chats = client
        .chats_overview("default", 20, 0, &[])
        .await
        .expect("both rows decode");
    let empty = ChatSummary {
        id: CHAT.to_owned(),
        name: None,
        picture: None,
        last_message: None,
        chat: Some(json!({})),
    };
    assert_eq!(
        chats,
        [
            empty.clone(),
            ChatSummary {
                id: "22222222222@lid".to_owned(),
                chat: None,
                ..empty
            }
        ]
    );
}

// ---- R2: message history ------------------------------------------------------

#[tokio::test]
async fn chat_messages_sends_every_param_that_is_set() {
    let message = message_json(Value::Null);
    let (server, client) = answering_json(200, json!([message])).await;
    let query = MessagesQuery {
        offset: Some(100),
        sort_by: Some(MessagesSortBy::MessageTimestamp),
        sort_order: Some(SortOrder::Desc),
        timestamp_lte: Some(1_666_943_582),
        timestamp_gte: Some(1_666_000_000),
        download_media: true,
        ..MessagesQuery::new(50)
    };
    let messages = client
        .chat_messages("default", &chat(CHAT), &query)
        .await
        .expect("a page");
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            "/api/default/chats/11111111111%40c.us/messages",
            "limit=50&offset=100&sortBy=messageTimestamp&sortOrder=desc\
             &filter.timestamp.lte=1666943582&filter.timestamp.gte=1666000000\
             &downloadMedia=true"
        )
    );
    assert_eq!(messages, [decoded(message)]);

    let (_server, client) = answering(refusal(501)).await;
    let unsupported = client
        .chat_messages("default", &chat(CHAT), &MessagesQuery::new(50))
        .await;
    assert!(
        matches!(unsupported, Err(ApiError::Unsupported { .. })),
        "{unsupported:?}"
    );
}

/// AC3: `limit` is always there, and media is not downloaded unless asked.
#[tokio::test]
async fn chat_messages_sends_only_limit_and_no_media_download_by_default() {
    let (server, client) = answering_json(200, json!([])).await;
    client
        .chat_messages("default", &chat("1-2@g.us"), &MessagesQuery::new(10))
        .await
        .expect("an empty page");
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            "/api/default/chats/1-2%40g.us/messages",
            "limit=10&downloadMedia=false"
        )
    );
}

#[tokio::test]
async fn chat_messages_spells_the_other_sort_values_like_the_api() {
    let (server, client) = answering_json(200, json!([])).await;
    let query = MessagesQuery {
        sort_by: Some(MessagesSortBy::Timestamp),
        sort_order: Some(SortOrder::Asc),
        ..MessagesQuery::new(10)
    };
    client
        .chat_messages("default", &chat(CHAT), &query)
        .await
        .expect("an empty page");
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            "/api/default/chats/11111111111%40c.us/messages",
            "limit=10&sortBy=timestamp&sortOrder=asc&downloadMedia=false"
        )
    );
}

// ---- R3: one message ----------------------------------------------------------

#[tokio::test]
async fn message_gets_one_message_by_its_full_id() {
    let json = message_json(json!({
        "url": format!("http://localhost:3000/api/files/{FULL_ID}.jpg"),
        "mimetype": "image/jpeg",
        "filename": null,
        "error": null
    }));
    let path = format!("/api/default/chats/11111111111%40c.us/messages/{FULL_ID_ESCAPED}");
    for (download_media, query) in [(true, "downloadMedia=true"), (false, "downloadMedia=false")] {
        let (server, client) = answering_json(200, json.clone()).await;
        let message = client
            .message("default", &chat(CHAT), &message_id(FULL_ID), download_media)
            .await
            .expect("the message");
        assert_eq!(sent(&server).await, request("GET", &path, query));
        assert_eq!(message, decoded(json.clone()));
    }

    let (_server, client) = answering(refusal(404)).await;
    let missing = client
        .message("default", &chat(CHAT), &message_id(FULL_ID), false)
        .await;
    assert!(
        matches!(missing, Err(ApiError::NotFound { .. })),
        "{missing:?}"
    );
}

/// R7: every `@` is escaped, the participant's in a group id too, and an
/// `@s.whatsapp.net` chat is sent as `@c.us` (research receiving §6).
#[tokio::test]
async fn message_escapes_the_participant_and_never_sends_whatsapp_net() {
    for (chat_id, id, path) in [
        (
            "1-2@g.us",
            "false_1-2@g.us_AAA_33333333333@lid",
            "/api/default/chats/1-2%40g.us/messages/false_1-2%40g.us_AAA_33333333333%40lid",
        ),
        (
            "1@s.whatsapp.net",
            "true_1@s.whatsapp.net_AAA",
            "/api/default/chats/1%40c.us/messages/true_1%40c.us_AAA",
        ),
    ] {
        let (server, client) = answering_json(200, message_json(Value::Null)).await;
        client
            .message("default", &chat(chat_id), &message_id(id), false)
            .await
            .expect("the message");
        assert_eq!(
            sent(&server).await,
            request("GET", path, "downloadMedia=false")
        );
    }
}

/// AC5: media that wasn't downloaded has no URL (research receiving §9,
/// item 7).
#[tokio::test]
async fn message_with_media_but_no_media_url_decodes() {
    let json = message_json(json!({ "url": null, "mimetype": "image/jpeg", "filename": null }));
    let (_server, client) = answering_json(200, json).await;
    let message = client
        .message("default", &chat(CHAT), &message_id(FULL_ID), false)
        .await
        .expect("the message decodes");
    assert!(message.has_media);
    let media = message.media.expect("the media object is kept");
    assert_eq!(media.url, None);
    assert_eq!(media.mimetype.as_deref(), Some("image/jpeg"));
}

// ---- R4: every chat at once ---------------------------------------------------

/// Oldest first (spec M3-06, R4): with a fixed `filter.timestamp.gte`, what
/// arrives meanwhile comes at the end, so the offsets of a gap-fill's pages
/// stay where they are (research receiving §7.2).
#[tokio::test]
async fn all_messages_gets_every_chats_messages_since_a_time() {
    let message = message_json(Value::Null);
    let (server, client) = answering_json(200, json!([message])).await;
    let messages = client
        .all_messages("default", 1_666_000_000, 100, 200)
        .await
        .expect("a page");
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            "/api/default/chats/all/messages",
            "filter.timestamp.gte=1666000000&limit=100&offset=200&sortOrder=asc&downloadMedia=false"
        )
    );
    assert_eq!(messages, [decoded(message)]);

    let (_server, client) = answering(refusal(501)).await;
    let unsupported = client.all_messages("default", 0, 100, 0).await;
    assert!(
        matches!(unsupported, Err(ApiError::Unsupported { .. })),
        "{unsupported:?}"
    );
}

/// The server's own default is to download media (research receiving §5.6),
/// so the param is always sent (M1-06b, R1).
#[tokio::test]
async fn message_by_bare_id_looks_in_every_chat_without_downloading_media() {
    let json = message_json(Value::Null);
    let (server, client) = answering_json(200, json.clone()).await;
    let message = client
        .message_by_bare_id("default", BARE_ID)
        .await
        .expect("the message");
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            &format!("/api/default/chats/all/messages/{BARE_ID}"),
            "downloadMedia=false"
        )
    );
    assert_eq!(message, decoded(json));

    let (_server, client) = answering(refusal(404)).await;
    let missing = client.message_by_bare_id("default", BARE_ID).await;
    assert!(
        matches!(missing, Err(ApiError::NotFound { .. })),
        "{missing:?}"
    );
}

/// Spec M4-01, R11: a send's pre-generated id is looked up in its chat,
/// without the media.
#[tokio::test]
async fn message_in_chat_by_bare_id_asks_the_chat_without_downloading_media() {
    let json = message_json(Value::Null);
    let (server, client) = answering_json(200, json.clone()).await;
    let message = client
        .message_in_chat_by_bare_id("default", &chat(CHAT), BARE_ID)
        .await
        .expect("the message");
    assert_eq!(
        sent(&server).await,
        request(
            "GET",
            &format!("/api/default/chats/11111111111%40c.us/messages/{BARE_ID}"),
            "downloadMedia=false"
        )
    );
    assert_eq!(message, decoded(json));

    let (_server, client) = answering(refusal(404)).await;
    let missing = client
        .message_in_chat_by_bare_id("default", &chat(CHAT), BARE_ID)
        .await;
    assert!(
        matches!(missing, Err(ApiError::NotFound { .. })),
        "{missing:?}"
    );
    let (server, client) = answering_json(200, json!([])).await;
    let refused = client
        .message_in_chat_by_bare_id("default", &chat(CHAT), "..")
        .await;
    assert!(
        matches!(refused, Err(ApiError::InvalidRequest { .. })),
        "{refused:?}"
    );
    assert!(received(&server).await.is_empty(), "nothing was sent");
}

/// R7: the session name and the bare id are plain text from outside, so they
/// are escaped too, and an id that can't be a path segment sends nothing.
#[tokio::test]
async fn session_name_and_bare_id_are_escaped() {
    let (server, client) = answering_json(200, message_json(Value::Null)).await;
    client
        .message_by_bare_id("my session", "A/B?C@D")
        .await
        .expect("the message");
    let (_, path, _) = sent(&server).await;
    assert_eq!(path, "/api/my%20session/chats/all/messages/A%2FB%3FC%40D");

    let (server, client) = answering_json(200, json!([])).await;
    for bare_id in ["", ".."] {
        let refused = client.message_by_bare_id("default", bare_id).await;
        assert!(
            matches!(refused, Err(ApiError::InvalidRequest { .. })),
            "{bare_id:?}: {refused:?}"
        );
    }
    assert!(received(&server).await.is_empty(), "nothing was sent");
}

// ---- R5: read receipts --------------------------------------------------------

#[tokio::test]
async fn read_chat_posts_the_counts_as_query_params() {
    let path = "/api/default/chats/11111111111%40c.us/messages/read";
    for (messages, days, query) in [
        (Some(30), Some(7), Some("messages=30&days=7")),
        (Some(30), None, Some("messages=30")),
        (None, Some(7), Some("days=7")),
        (None, None, None),
    ] {
        let (server, client) = answering_json(201, json!({ "ids": [FULL_ID] })).await;
        let read = client
            .read_chat("default", &chat(CHAT), messages, days)
            .await
            .expect("201 is a success");
        assert_eq!(read.ids, [FULL_ID]);
        assert_eq!(
            sent(&server).await,
            ("POST".to_owned(), path.to_owned(), query.map(by_name))
        );
        // The pinned spec has no body here (research receiving §9, item 13).
        assert!(received(&server).await[0].body.is_empty());
    }

    // A read receipt is not retried: only `GET`s are.
    let (server, client) = answering(refusal(503)).await;
    let failed = client.read_chat("default", &chat(CHAT), None, None).await;
    assert!(
        matches!(failed, Err(ApiError::Server { status: 503, .. })),
        "{failed:?}"
    );
    assert_eq!(received(&server).await.len(), 1);
}

/// Go writes an empty list as `null`, so a GOWS answer with nothing to mark
/// must not turn a success into an error.
#[tokio::test]
async fn read_chat_with_nothing_to_mark_gives_no_ids() {
    for body in [
        json!({ "ids": [] }),
        json!({ "ids": null }),
        json!({ "more": 1 }),
    ] {
        let (_server, client) = answering_json(201, body.clone()).await;
        let read = client
            .read_chat("default", &chat(CHAT), None, None)
            .await
            .unwrap_or_else(|err| panic!("{body} decodes: {err}"));
        assert!(read.ids.is_empty(), "{body}");
    }
}

/// The receipts are already sent, so a missing body must not look like a
/// failure (M1-06b, R6).
#[tokio::test]
async fn read_chat_with_an_empty_201_body_is_ok() {
    let (server, client) = answering(ResponseTemplate::new(201)).await;
    let read = client
        .read_chat("default", &chat(CHAT), None, None)
        .await
        .expect("201 is a success");
    assert!(read.ids.is_empty(), "{read:?}");
    assert_eq!(received(&server).await.len(), 1);
}

// ---- R6: the merge rule -------------------------------------------------------

/// The `merge` params of one request per function of R1 to R4, then of one
/// `read_chat`, from a client that knows `version`.
async fn merge_params(version: Option<&str>) -> Vec<(String, Vec<String>)> {
    let server = MockServer::start().await;
    let one_message = message_json(Value::Null);
    let session = "/api/default/chats";
    let single = format!("{session}/11111111111%40c.us/messages/{FULL_ID_ESCAPED}");
    let by_bare_id = format!("{session}/all/messages/{BARE_ID}");
    for path in [single, by_bare_id] {
        Mock::given(wiremock::matchers::path(path))
            .respond_with(ResponseTemplate::new(200).set_body_json(&one_message))
            .mount(&server)
            .await;
    }
    Mock::given(wiremock::matchers::method("POST"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "ids": [] })))
        .mount(&server)
        .await;
    Mock::given(any())
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&server)
        .await;
    let base_url = Url::parse(&server.uri()).expect("mock URL parses");
    let client = WahaClient::new(ClientConfig::new(base_url)).expect("client builds");
    client.set_server_version(
        version.map(|version| WahaVersion::parse(version).expect("version parses")),
    );

    let chat = chat(CHAT);
    let overview = client.chats_overview("default", 20, 0, &[]).await;
    overview.expect("overview");
    let history = client
        .chat_messages("default", &chat, &MessagesQuery::new(10))
        .await;
    history.expect("history");
    let single = client
        .message("default", &chat, &message_id(FULL_ID), false)
        .await;
    single.expect("one message");
    let all = client.all_messages("default", 0, 10, 0).await;
    all.expect("all messages");
    let by_bare_id = client.message_by_bare_id("default", BARE_ID).await;
    by_bare_id.expect("one message by its bare id");
    let read = client.read_chat("default", &chat, None, None).await;
    read.expect("read");

    received(&server)
        .await
        .iter()
        .map(|request| {
            let merge = request
                .url
                .query_pairs()
                .filter(|(name, _)| name == "merge")
                .map(|(_, value)| value.into_owned())
                .collect();
            (request.method.to_string(), merge)
        })
        .collect()
}

/// AC4: from 2026.3.1 on, every read of R1 to R4 asks for merged chats.
/// `messages/read` has no such param.
#[tokio::test]
async fn merge_true_is_sent_from_2026_3_1_on() {
    let get = || ("GET".to_owned(), vec!["true".to_owned()]);
    let post = ("POST".to_owned(), vec![]);
    for version in ["2026.3.1", "2026.3.2", "2026.10.1"] {
        assert_eq!(
            merge_params(Some(version)).await,
            [get(), get(), get(), get(), get(), post.clone()],
            "{version}"
        );
    }
}

/// AC4: an older server doesn't know the param, and an unknown one may not.
#[tokio::test]
async fn merge_is_omitted_before_2026_3_1_and_when_the_version_is_unknown() {
    let get = || ("GET".to_owned(), vec![]);
    let post = ("POST".to_owned(), vec![]);
    for version in [Some("2026.2.1"), Some("2026.2.99"), Some("2025.12.2"), None] {
        assert_eq!(
            merge_params(version).await,
            [get(), get(), get(), get(), get(), post.clone()],
            "{version:?}"
        );
    }
}

// ---- A message with its media (spec M3-12, review M1) --------------------------------

/// A task that wakes every millisecond of the paused clock, until dropped:
/// while a socket's readiness is on its way from the kernel, the runtime has
/// nothing to do, and a paused clock would jump straight to the next
/// timeout. With it, those jumps are 1 ms.
struct FineSteps(tokio::task::JoinHandle<()>);

impl Drop for FineSteps {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn fine_steps() -> FineSteps {
    FineSteps(tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }))
}

/// A server on a raw socket, on a 127.0.0.1 literal, in the test's runtime:
/// it takes one connection, reads the request's head, says so, waits for
/// `release`, then answers 200 with `body`. Returns its base URL, and what
/// fires once the request's head is in.
async fn holding_server(
    body: Value,
    release: tokio::sync::oneshot::Receiver<()>,
) -> (String, tokio::sync::oneshot::Receiver<()>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("binds");
    let base = format!("http://{}", listener.local_addr().expect("an address"));
    let (arrived, head_in) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("a connection");
        let mut head = Vec::new();
        let mut byte = [0; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).await.expect("reads") == 0 {
                return;
            }
            head.push(byte[0]);
        }
        let _ = arrived.send(());
        // Held for as long as the sender lives: for ever, when it's kept.
        let _ = release.await;
        let body = body.to_string();
        let answer = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(answer.as_bytes()).await.expect("writes");
        stream.flush().await.expect("flushes");
        std::future::pending::<()>().await;
    });
    (base, head_in)
}

/// An hour of the paused clock at most, so a call that never ends fails
/// the test.
async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(3600), future)
        .await
        .unwrap_or_else(|_| panic!("{what} never came"))
}

/// A client of `base` with the client's default request timeout (30 s),
/// no retry, and a connect timeout past every timeout under test.
fn paused_client(base: &str) -> WahaClient {
    let mut config = ClientConfig::new(Url::parse(base).expect("a URL"));
    let lots = NonZeroU32::new(10_000).expect("non-zero");
    config.session_rate = RateLimit::new(lots, lots);
    config.timeouts.connect = Duration::from_secs(300);
    config.retry = RetryPolicy {
        max_retries: 0,
        min_delay: Duration::ZERO,
    };
    WahaClient::new(config).expect("client builds")
}

/// Review M1 (and H1, on a paused clock): with `downloadMedia=true` WAHA
/// downloads the file before it answers, so that call waits past the
/// client's 30 s request timeout, for [`waha_api::MEDIA_MESSAGE_TIMEOUT`].
#[tokio::test(start_paused = true)]
async fn a_message_with_its_media_waits_past_the_request_timeout() {
    assert_eq!(waha_api::MEDIA_MESSAGE_TIMEOUT, Duration::from_secs(600));
    let _steps = fine_steps();
    let (release, held) = tokio::sync::oneshot::channel();
    let (base, head_in) = holding_server(message_json(Value::Null), held).await;
    let client = paused_client(&base);
    let call = tokio::spawn(async move {
        client
            .message("default", &chat(CHAT), &message_id(FULL_ID), true)
            .await
    });
    // The request is at the server, so only the server holds the answer up.
    soon("the request", head_in)
        .await
        .expect("the server reads it");
    tokio::time::sleep(Duration::from_secs(31)).await;
    assert!(!call.is_finished(), "it waits past the client's 30 s");
    release.send(()).expect("the server waits");
    let message = tokio::time::timeout(Duration::from_secs(3600), call)
        .await
        .expect("it answers")
        .expect("the task ends");
    message.expect("the message");
}

/// Review M1 (and H1): without media, the client's 30 s request timeout
/// holds.
#[tokio::test(start_paused = true)]
async fn a_message_without_its_media_times_out_after_the_request_timeout() {
    let _steps = fine_steps();
    let (_release, held) = tokio::sync::oneshot::channel();
    let (base, _head_in) = holding_server(message_json(Value::Null), held).await;
    let client = paused_client(&base);
    let start = tokio::time::Instant::now();
    let error = tokio::time::timeout(
        Duration::from_secs(3600),
        client.message("default", &chat(CHAT), &message_id(FULL_ID), false),
    )
    .await
    .expect("the client's own timeout fires first")
    .expect_err("the client's timeout");
    let waited = start.elapsed();
    assert!(
        matches!(
            error,
            ApiError::Network {
                kind: waha_api::NetworkKind::Timeout,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(
        waited >= Duration::from_secs(30) && waited < Duration::from_secs(31),
        "{waited:?}"
    );
}

/// Review 5, L3: a message with its media still times out, after
/// [`waha_api::MEDIA_MESSAGE_TIMEOUT`] and not before.
#[tokio::test(start_paused = true)]
async fn a_message_with_its_media_times_out_after_the_media_timeout() {
    let steps = fine_steps();
    let (_release, held) = tokio::sync::oneshot::channel();
    let (base, head_in) = holding_server(message_json(Value::Null), held).await;
    let client = paused_client(&base);
    let start = tokio::time::Instant::now();
    let call = tokio::spawn(async move {
        client
            .message("default", &chat(CHAT), &message_id(FULL_ID), true)
            .await
    });
    soon("the request", head_in)
        .await
        .expect("the server reads it");
    // Nothing more goes over the socket: the clock may jump straight to the
    // timeout now, instead of 600,000 steps of 1 ms.
    drop(steps);
    let error = soon("the media timeout", call)
        .await
        .expect("the task ends")
        .expect_err("the media timeout");
    let waited = start.elapsed();
    assert!(
        matches!(
            error,
            ApiError::Network {
                kind: waha_api::NetworkKind::Timeout,
                ..
            }
        ),
        "{error:?}"
    );
    assert!(
        waited >= Duration::from_secs(600) && waited < Duration::from_secs(601),
        "{waited:?}"
    );
}

/// Review M1: a message with its media is asked for once, also after a 5xx:
/// WAHA downloaded the file for it. Without media, a `GET` is retried as
/// usual.
#[tokio::test]
async fn a_message_with_its_media_is_asked_for_once() {
    let (server, client) = answering(refusal(500)).await;
    let error = client
        .message("default", &chat(CHAT), &message_id(FULL_ID), true)
        .await
        .expect_err("a server error");
    assert_eq!(error.status(), Some(500));
    assert_eq!(received(&server).await.len(), 1, "sent once");
    client
        .message("default", &chat(CHAT), &message_id(FULL_ID), false)
        .await
        .expect_err("a server error");
    assert_eq!(received(&server).await.len(), 3, "retried once");
}
