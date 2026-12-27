//! `ENDPOINTS` against what the endpoint functions really send (spec M1-07,
//! R2). The contract test in switchloft-core trusts this list, so each entry
//! must say no less and no more than the requests do.

mod session_support;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use session_support::{client, received, reply, server_with, source_files, tapped_client};
use waha_api::{
    CodeMethod, ContactsSortBy, ENDPOINTS, EditMessageRequest, EndpointSpec, FileInput, FileSource,
    Mention, MessagesQuery, MessagesSortBy, Presence, ReachesWhatsApp, SeenMessages,
    SendFileRequest, SendTextRequest, SendVideoRequest, SendVoiceRequest, SessionCreateRequest,
    SessionUpdateRequest, SortOrder, VideoFile, WahaClient,
};
use waha_types::{ChatId, MessageId, Model, Shape, WahaVersion};

const SESSION: &str = "default";

fn chat(id: &str) -> ChatId {
    ChatId::parse(id).expect("chat id parses")
}

fn message_id() -> MessageId {
    MessageId::parse("false_111@c.us_AAAA").expect("message id parses")
}

fn sources() -> [FileSource; 2] {
    [
        FileSource::Url("https://example.com/a.bin".to_owned()),
        FileSource::Data("AAAA".to_owned()),
    ]
}

/// A create and an update request with every field that the models know.
fn full_session_requests() -> (SessionCreateRequest, SessionUpdateRequest) {
    let config = || {
        serde_json::from_value(json!({
            "metadata": { "user.id": "123" },
            "proxy": { "server": "localhost:3128", "username": "u", "password": "p" },
            "debug": false,
            "ignore": { "status": false, "groups": false, "channels": false, "broadcast": false },
            "client": { "deviceName": "MacOS", "browserName": "Firefox" },
            "noweb": { "markOnline": true, "store": { "enabled": true, "fullSync": false } },
            "gows": { "storage": { "messages": true, "groups": true, "chats": true,
                                   "labels": true, "contacts": true, "messageSecrets": true } },
            "webjs": { "tagsEventsOn": false },
            "webhooks": [{
                "url": "https://example.com/hook",
                "events": ["message"],
                "hmac": { "key": "k" },
                "retries": { "policy": "constant", "delaySeconds": 2, "attempts": 15 },
                "customHeaders": [{ "name": "X-Header", "value": "v" }]
            }]
        }))
        .expect("the config decodes")
    };
    let apps = || {
        serde_json::from_value(json!([
            { "id": "app_1", "session": SESSION, "app": "calls", "config": {}, "enabled": true },
            { "id": "app_2", "session": SESSION, "app": "calls", "config": {} }
        ]))
        .expect("the apps decode")
    };
    let create = SessionCreateRequest {
        name: Some(SESSION.to_owned()),
        start: Some(true),
        config: Some(config()),
        apps: Some(apps()),
    };
    let update = SessionUpdateRequest {
        config: Some(config()),
        apps: Some(apps()),
    };
    (create, update)
}

async fn call_server_and_sessions(client: &WahaClient) {
    let _ = client.ping().await;
    let _ = client.server_version().await;
    let _ = client.server_status().await;
    let _ = client.health().await;
    let _ = client.server_environment(false).await;
    let (create, update) = full_session_requests();
    for flag in [false, true] {
        let _ = client.list_sessions(flag).await;
        let _ = client.get_session(SESSION, flag).await;
        let _ = client.logout(SESSION, flag).await;
    }
    for create in [&create, &SessionCreateRequest::default()] {
        let _ = client.create_session(create).await;
    }
    for update in [&update, &SessionUpdateRequest::default()] {
        let _ = client.update_session(SESSION, update).await;
    }
    let _ = client.delete_session(SESSION).await;
    let _ = client.start(SESSION).await;
    let _ = client.stop(SESSION).await;
    let _ = client.restart(SESSION).await;
    let _ = client.me(SESSION).await;
    let _ = client.timelock(SESSION).await;
    let _ = client.capping(SESSION).await;
    let _ = client.compat_start(SESSION).await;
    let _ = client.compat_stop(SESSION).await;
}

async fn call_pairing(client: &WahaClient) {
    let _ = client.qr_raw(SESSION).await;
    for method in [None, Some(CodeMethod::Sms)] {
        let _ = client.request_code(SESSION, "111", method).await;
    }
    let _ = client.passkey_challenge(SESSION).await;
    let _ = client.submit_passkey(SESSION, json!({ "id": "A" })).await;
    let _ = client.passkey_confirmation(SESSION).await;
    let _ = client.confirm_passkey(SESSION).await;
}

async fn call_chats(client: &WahaClient) {
    let chat = chat("111@c.us");
    let _ = client
        .chats_overview(SESSION, 10, 0, std::slice::from_ref(&chat))
        .await;
    let query = MessagesQuery {
        offset: Some(1),
        sort_by: Some(MessagesSortBy::Timestamp),
        sort_order: Some(SortOrder::Desc),
        timestamp_lte: Some(2),
        timestamp_gte: Some(1),
        ..MessagesQuery::new(10)
    };
    let with_media = MessagesQuery {
        download_media: true,
        ..MessagesQuery::new(10)
    };
    for query in [&query, &MessagesQuery::new(10), &with_media] {
        let _ = client.chat_messages(SESSION, &chat, query).await;
    }
    let _ = client.all_messages(SESSION, 1, 10, 0).await;
    let _ = client.message(SESSION, &chat, &message_id(), true).await;
    let _ = client.message_by_bare_id(SESSION, "AAAA").await;
    for count in [None, Some(5)] {
        let _ = client.read_chat(SESSION, &chat, count, count).await;
    }
}

async fn call_send(client: &WahaClient) {
    let chat = chat("111@c.us");
    let reply_to = Some(message_id());
    let caption = Some("caption".to_owned());
    let mentions = vec![Mention::All];
    let text = SendTextRequest {
        reply_to: reply_to.clone(),
        mentions: mentions.clone(),
        id: Some("AAAA".to_owned()),
        ..SendTextRequest::new(chat.clone(), "text")
    };
    for text in [&text, &SendTextRequest::new(chat.clone(), "text")] {
        let _ = client.send_text(SESSION, text).await;
    }
    for source in sources() {
        for filename in [None, Some("a.bin".to_owned())] {
            let file = FileInput {
                mimetype: "application/octet-stream".to_owned(),
                filename,
                source: source.clone(),
            };
            let full = SendFileRequest {
                caption: caption.clone(),
                reply_to: reply_to.clone(),
                mentions: mentions.clone(),
                ..SendFileRequest::new(chat.clone(), file.clone())
            };
            for request in [&full, &SendFileRequest::new(chat.clone(), file.clone())] {
                let _ = client.send_image(SESSION, request).await;
                let _ = client.send_file(SESSION, request).await;
            }
            let voice = SendVoiceRequest::new(chat.clone(), file, true);
            let reply = SendVoiceRequest {
                reply_to: reply_to.clone(),
                ..voice.clone()
            };
            for request in [&voice, &reply] {
                let _ = client.send_voice(SESSION, request).await;
            }
        }
        let file = VideoFile {
            mimetype: "video/mp4".to_owned(),
            filename: "a.mp4".to_owned(),
            source,
        };
        let video = SendVideoRequest::new(chat.clone(), file, false);
        let full = SendVideoRequest {
            as_note: true,
            caption: caption.clone(),
            reply_to: reply_to.clone(),
            mentions: mentions.clone(),
            ..video.clone()
        };
        for request in [&video, &full] {
            let _ = client.send_video(SESSION, request).await;
        }
    }
    let _ = client.react(SESSION, &message_id(), "x").await;
    let edit = EditMessageRequest {
        mentions,
        ..EditMessageRequest::new("text")
    };
    for edit in [&edit, &EditMessageRequest::new("text")] {
        let _ = client
            .edit_message(SESSION, &chat, &message_id(), edit)
            .await;
    }
    let _ = client.delete_message(SESSION, &chat, &message_id()).await;
    let ids = [message_id()];
    for (messages, participant) in [
        (SeenMessages::AllUnread, None),
        (SeenMessages::Only(&ids), Some(&chat)),
    ] {
        let _ = client
            .send_seen(SESSION, &chat, messages, participant)
            .await;
    }
    let _ = client.start_typing(SESSION, &chat).await;
    let _ = client.stop_typing(SESSION, &chat).await;
    let _ = client.new_message_id(SESSION).await;
}

async fn call_people_and_presence(client: &WahaClient) {
    let (contact, lid, group) = (chat("111@c.us"), chat("222@lid"), chat("333@g.us"));
    let _ = client.check_exists(SESSION, "111").await;
    let sort = (Some(ContactsSortBy::Name), Some(SortOrder::Asc));
    let _ = client.contacts_all(SESSION, 10, 0, sort.0, sort.1).await;
    let _ = client.lids(SESSION, 10, 0).await;
    let _ = client.lids_count(SESSION).await;
    let _ = client.lid_to_pn(SESSION, &lid).await;
    let _ = client.pn_to_lid(SESSION, &contact).await;
    let _ = client.groups(SESSION, 10, 0).await;
    let _ = client.group(SESSION, &group).await;
    let _ = client.group_participants(SESSION, &group).await;
    let _ = client.chat_picture(SESSION, &contact, false).await;
    let _ = client.contact_picture(SESSION, &contact, false).await;
    let _ = client.group_picture(SESSION, &group, false).await;
    for presence in [
        Presence::Online,
        Presence::Offline,
        Presence::Typing {
            chat: contact.clone(),
        },
        Presence::Recording {
            chat: contact.clone(),
        },
        Presence::Paused {
            chat: contact.clone(),
        },
    ] {
        let _ = client.set_presence(SESSION, &presence).await;
    }
    let _ = client.subscribe_presence(SESSION, &contact).await;
}

/// The entry for a request. A fixed path wins over one with a `{…}` part in
/// the same place, such as `lids/count` over `lids/{lid}`.
fn endpoint_for(method: &str, path: &str) -> Option<&'static EndpointSpec> {
    let fits = |template: &str| {
        template.split('/').count() == path.split('/').count()
            && template
                .split('/')
                .zip(path.split('/'))
                .all(|(part, sent)| part.starts_with('{') || part == sent)
    };
    ENDPOINTS
        .iter()
        .copied()
        .filter(|spec| spec.method.as_str() == method && fits(spec.path_template))
        .min_by_key(|spec| spec.path_template.matches('{').count())
}

fn name(spec: &EndpointSpec) -> String {
    format!("{} {}", spec.method, spec.path_template)
}

/// Why `body` doesn't fit `shape`: a field that the model doesn't list, or a
/// required one that isn't there.
fn misfit(shape: &Shape, body: &Value, at: &str) -> Option<String> {
    let object = |model: &Model| {
        let Some(sent) = body.as_object() else {
            return Some(format!("{at}: not an object"));
        };
        let listed = |key: &String| model.fields.iter().any(|field| field.name == *key);
        if let Some(key) = sent.keys().find(|key| !listed(key)) {
            return Some(format!("{at}{key}: sent, but {} lacks it", model.name));
        }
        model.fields.iter().find_map(|field| {
            let at = format!("{at}{}", field.name);
            match sent.get(&field.name) {
                Some(value) => misfit(&field.shape, value, &format!("{at}.")),
                None => field.required.then(|| format!("{at}: not sent")),
            }
        })
    };
    match shape {
        Shape::Leaf => None,
        Shape::Object(model) => object(model),
        Shape::OneOf(models) => {
            let misfits: Vec<String> = models.iter().map_while(&object).collect();
            (misfits.len() == models.len()).then(|| misfits.join("; "))
        }
        Shape::List(item) => {
            let items = body.as_array().map(Vec::as_slice).unwrap_or_default();
            items.iter().find_map(|value| misfit(item, value, at))
        }
    }
}

/// Every field in the model, nested ones as `file.url`.
fn listed_fields(shape: &Shape, at: &str, out: &mut BTreeSet<String>) {
    match shape {
        Shape::Leaf => {}
        Shape::List(item) => listed_fields(item, at, out),
        Shape::Object(model) => {
            for field in &model.fields {
                let path = format!("{at}{}", field.name);
                listed_fields(&field.shape, &format!("{path}."), out);
                out.insert(path);
            }
        }
        Shape::OneOf(models) => {
            for model in models {
                listed_fields(&Shape::Object(model.clone()), at, out);
            }
        }
    }
}

/// Whether some body has the field at `path`.
fn is_sent(bodies: &[Value], path: &str) -> bool {
    fn has(value: &Value, path: &str) -> bool {
        if let Value::Array(items) = value {
            return items.iter().any(|item| has(item, path));
        }
        match path.split_once('.') {
            Some((first, rest)) => value.get(first).is_some_and(|value| has(value, rest)),
            None => value.get(path).is_some(),
        }
    }
    bodies.iter().any(|body| has(body, path))
}

/// Calls every endpoint function, with everything set and with as little as
/// possible, and compares the requests with the list. `Call::send` compares
/// the response models: it panics when a function decodes one that its
/// endpoint doesn't list.
#[tokio::test]
async fn every_endpoint_lists_exactly_what_its_functions_send() {
    let server = server_with(reply(404, &json!({ "message": "no such route" }))).await;
    let client = client(&server);
    client.set_server_version(Some(WahaVersion::V2026_10_1));
    call_server_and_sessions(&client).await;
    call_pairing(&client).await;
    call_chats(&client).await;
    call_send(&client).await;
    call_people_and_presence(&client).await;

    let mut problems = BTreeSet::new();
    let mut queries: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut bodies: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for request in received(&server).await {
        let (method, path) = (request.method.as_str(), request.url.path());
        let Some(spec) = endpoint_for(method, path) else {
            problems.insert(format!("{method} {path} isn't in ENDPOINTS"));
            continue;
        };
        let name = name(spec);
        let sent = request.url.query_pairs().map(|(key, _)| key.into_owned());
        queries.entry(name.clone()).or_default().extend(sent);
        let bodies = bodies.entry(name.clone()).or_default();
        if !request.body.is_empty() {
            let body: Value = request.body_json().expect("the body is JSON");
            match spec.request {
                Some(shape) => {
                    problems.extend(misfit(&shape(), &body, "").map(|why| format!("{name}: {why}")))
                }
                None => {
                    problems.insert(format!("{name} has a body, but lists none"));
                }
            }
            bodies.push(body);
        }
    }
    for spec in ENDPOINTS.iter() {
        let name = name(spec);
        let Some(bodies) = bodies.get(&name) else {
            problems.insert(format!("{name} is listed, but nothing calls it"));
            continue;
        };
        let listed: BTreeSet<String> = spec.query.iter().map(|&name| name.to_owned()).collect();
        if queries[&name] != listed {
            problems.insert(format!("{name} sends {:?}, not {listed:?}", queries[&name]));
        }
        let mut fields = BTreeSet::new();
        if let Some(shape) = spec.request {
            listed_fields(&shape(), "", &mut fields);
            if bodies.is_empty() {
                problems.insert(format!("{name} lists a body, but sends none"));
            }
        }
        let unsent = fields.iter().filter(|field| !is_sent(bodies, field));
        problems.extend(unsent.map(|field| format!("{name} never sends {field}")));
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The endpoints whose requests make WAHA talk to WhatsApp (spec M3-19, R3):
/// sending and acting on messages, reading a chat, typing, presence, a
/// picture the user asks to refresh, messages whose media WAHA downloads
/// (spec M3-12), and the requests that research says ask WhatsApp each time.
/// Reads that WAHA answers from what it has stored are not here (spec M3-19,
/// open question).
const REACH_WHATSAPP: [&str; 22] = [
    "DELETE /api/{session}/chats/{chatId}/messages/{messageId}",
    "GET /api/contacts/check-exists",
    "GET /api/contacts/profile-picture",
    "GET /api/sessions/{session}/capping",
    "GET /api/sessions/{session}/timelock",
    "GET /api/{session}/chats/{chatId}/messages",
    "GET /api/{session}/chats/{chatId}/messages/{messageId}",
    "GET /api/{session}/chats/{chatId}/picture",
    "GET /api/{session}/groups/{id}/picture",
    "POST /api/sendFile",
    "POST /api/sendImage",
    "POST /api/sendSeen",
    "POST /api/sendText",
    "POST /api/sendVideo",
    "POST /api/sendVoice",
    "POST /api/startTyping",
    "POST /api/stopTyping",
    "POST /api/{session}/chats/{chatId}/messages/read",
    "POST /api/{session}/presence",
    "POST /api/{session}/presence/{chatId}/subscribe",
    "PUT /api/reaction",
    "PUT /api/{session}/chats/{chatId}/messages/{messageId}",
];

/// The list marks exactly [`REACH_WHATSAPP`], and the tap hears exactly the
/// requests to them, with their session, whatever WAHA answers. A picture
/// counts only with `refresh=true`, and a message or a page of messages
/// only with `downloadMedia=true`.
#[tokio::test]
async fn the_tap_hears_exactly_the_requests_that_reach_whatsapp() {
    let expected: BTreeSet<String> = REACH_WHATSAPP.map(str::to_owned).into();
    let marked: BTreeSet<String> = ENDPOINTS
        .iter()
        .filter(|spec| spec.reaches_whatsapp != ReachesWhatsApp::Never)
        .map(|spec| name(spec))
        .collect();
    assert_eq!(marked, expected, "the marks in ENDPOINTS");

    let server = server_with(reply(404, &json!({ "message": "no such route" }))).await;
    let (client, heard) = tapped_client(&server);
    client.set_server_version(Some(WahaVersion::V2026_10_1));
    call_server_and_sessions(&client).await;
    call_pairing(&client).await;
    call_chats(&client).await;
    call_send(&client).await;
    call_people_and_presence(&client).await;
    let (contact, group) = (chat("111@c.us"), chat("333@g.us"));
    let _ = client.chat_picture(SESSION, &contact, true).await;
    let _ = client.contact_picture(SESSION, &contact, true).await;
    let _ = client.group_picture(SESSION, &group, true).await;

    let heard = heard.all();
    let sessions: BTreeSet<&str> = heard.iter().map(|(session, _)| session.as_str()).collect();
    assert_eq!(sessions, BTreeSet::from([SESSION]));
    let endpoints: BTreeSet<String> = heard.into_iter().map(|(_, endpoint)| endpoint).collect();
    assert_eq!(endpoints, expected, "what the tap heard");
}

#[test]
fn every_endpoint_is_listed_once() {
    let names: BTreeSet<String> = ENDPOINTS.iter().map(|spec| name(spec)).collect();
    assert!(!names.is_empty(), "the list is empty");
    assert_eq!(names.len(), ENDPOINTS.len(), "an endpoint is listed twice");
}

/// `source` without its `endpoints! { … }` blocks. rustfmt puts both ends of a
/// block at the start of a line.
fn outside_the_lists(source: &str) -> String {
    let mut inside = false;
    let mut outside = String::new();
    for line in source.lines() {
        inside |= line.starts_with("endpoints! {");
        if !inside {
            outside.push_str(line);
            outside.push('\n');
        }
        inside &= line != "}";
    }
    outside
}

/// `every_endpoint_lists_exactly_what_its_functions_send` only sees the
/// functions that it calls. So no module may send a request that isn't built
/// from an endpoint, or declare an endpoint that isn't in `ENDPOINTS`.
#[test]
fn nothing_is_sent_except_through_the_list() {
    let mut problems = Vec::new();
    let mut declared = 0;
    for (path, text) in source_files() {
        // `WahaClient` itself, with the code that sends an endpoint's request.
        if path.starts_with("client") || path.as_os_str() == "client.rs" {
            continue;
        }
        let outside = outside_the_lists(&text);
        for raw in [".execute(", "EndpointSpec::new(", "EndpointSpec {"] {
            if outside.contains(raw) {
                problems.push(format!("{}: {raw}", path.display()));
            }
        }
        declared += text.matches("EndpointSpec::new(").count();
    }
    assert!(problems.is_empty(), "{problems:#?}");
    // Every module's block is in `ENDPOINTS`, and the scan reads them all.
    assert_eq!(declared, ENDPOINTS.len());
}
