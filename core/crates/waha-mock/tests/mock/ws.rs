//! `/ws`, the event envelope and the emit hook (R4, R5, R6, AC4).

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use waha_mock::seed::{ENGLISH_CHAT, ME, SESSION, STOPPED_SESSION};
use waha_mock::{CLOCK_START_MS, MockError};

use crate::common::{
    KEY, WAIT, client, ends_cleanly, get, incoming_text, next_event, next_frame, post_json, start,
    ws, ws_connect,
};

fn status_payload() -> Value {
    json!({ "name": SESSION, "status": "WORKING", "statuses": [], "data": null })
}

/// True for `evt_` plus a 26-character lowercase ULID.
fn is_event_id(id: &str) -> bool {
    id.strip_prefix("evt_").is_some_and(|ulid| {
        ulid.len() == 26
            && ulid
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    })
}

#[tokio::test]
async fn sockets_get_only_the_events_they_subscribed_to() {
    let mock = start().await;
    let mut all_sessions = ws(&mock, "x-api-key=dev-key&session=*&events=message.any").await;
    let mut sales_only = ws(&mock, "x-api-key=dev-key&session=sales&events=message.any").await;

    let first = incoming_text(ENGLISH_CHAT, "FIRST", 1_767_225_000, "first");
    mock.emit(SESSION, "message.any", first.clone())
        .expect("emit");
    mock.emit(SESSION, "session.status", status_payload())
        .expect("emit");
    // A marker both sockets match. Frames arrive in order, so whatever a socket
    // reads before the marker is everything it got from the two events above.
    let marker = incoming_text(ENGLISH_CHAT, "MARKER", 1_767_225_001, "marker");
    mock.emit(STOPPED_SESSION, "message.any", marker.clone())
        .expect("emit");

    let got = next_event(&mut all_sessions).await;
    assert_eq!(got["event"], "message.any");
    assert_eq!(got["payload"], first);
    let got = next_event(&mut all_sessions).await;
    assert_eq!(got["payload"], marker, "session.status was filtered out");

    let got = next_event(&mut sales_only).await;
    assert_eq!(got["payload"], marker, "nothing from `default` reached it");
}

#[tokio::test]
async fn the_envelope_has_every_field() {
    let mock = start().await;
    let mut socket = ws(
        &mock,
        "x-api-key=dev-key&session=default&events=message.any",
    )
    .await;
    let payload = incoming_text(ENGLISH_CHAT, "ENVELOPE", 1_767_225_000, "hello");
    let id = mock
        .emit(SESSION, "message.any", payload.clone())
        .expect("emit");

    let envelope = next_event(&mut socket).await;
    let (_, sessions) = get(&mock, "/api/sessions").await;
    let (_, environment) = get(&mock, "/api/server/version").await;
    assert_eq!(envelope["id"], id.as_str());
    assert!(is_event_id(&id), "{id}");
    assert_eq!(envelope["timestamp"], CLOCK_START_MS);
    assert_eq!(envelope["event"], "message.any");
    assert_eq!(envelope["session"], SESSION);
    assert_eq!(envelope["metadata"], sessions[0]["config"]["metadata"]);
    assert_eq!(envelope["me"], sessions[0]["me"]);
    assert_eq!(envelope["me"]["id"], ME);
    assert_eq!(envelope["payload"], payload);
    assert_eq!(envelope["engine"], "GOWS");
    assert_eq!(envelope["environment"], environment);
}

#[tokio::test]
async fn event_ids_are_unique_and_increasing() {
    let mock = start().await;
    let first = mock
        .emit(SESSION, "session.status", status_payload())
        .expect("emit");
    let second = mock
        .emit(SESSION, "session.status", status_payload())
        .expect("emit");
    assert!(is_event_id(&first) && is_event_id(&second));
    assert!(second > first, "{second} > {first}");
}

#[tokio::test]
async fn only_advancing_the_clock_moves_timestamps() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=session.status").await;
    assert_eq!(mock.now_ms(), CLOCK_START_MS);
    mock.emit(SESSION, "session.status", status_payload())
        .expect("emit");
    mock.advance_clock(Duration::from_millis(1500));
    mock.emit(SESSION, "session.status", status_payload())
        .expect("emit");
    assert_eq!(next_event(&mut socket).await["timestamp"], CLOCK_START_MS);
    assert_eq!(
        next_event(&mut socket).await["timestamp"],
        CLOCK_START_MS + 1500
    );
    assert_eq!(mock.now_ms(), CLOCK_START_MS + 1500);
}

#[tokio::test]
async fn events_star_leaves_out_engine_event() {
    let mock = start().await;
    let mut everything = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    let mut engine = ws(&mock, "x-api-key=dev-key&session=*&events=engine.event").await;
    mock.emit(SESSION, "engine.event", json!({ "raw": true }))
        .expect("emit");
    mock.emit(SESSION, "session.status", status_payload())
        .expect("emit");

    assert_eq!(next_event(&mut everything).await["event"], "session.status");
    assert_eq!(next_event(&mut engine).await["event"], "engine.event");
}

#[tokio::test]
async fn several_events_params_are_all_honoured() {
    let mock = start().await;
    let mut socket = ws(
        &mock,
        "x-api-key=dev-key&session=*&events=session.status&events=message.any",
    )
    .await;
    mock.emit(SESSION, "session.status", status_payload())
        .expect("emit");
    let message = incoming_text(ENGLISH_CHAT, "BOTH", 1_767_225_000, "both");
    mock.emit(SESSION, "message.any", message).expect("emit");
    assert_eq!(next_event(&mut socket).await["event"], "session.status");
    assert_eq!(next_event(&mut socket).await["event"], "message.any");
}

#[tokio::test]
async fn a_bad_key_is_refused_before_the_upgrade() {
    let mock = start().await;
    let refused = ws_connect(&mock, "x-api-key=wrong&session=*&events=*").await;
    assert_eq!(refused.err(), Some(401));
    let refused = ws_connect(&mock, "session=*&events=*").await;
    assert_eq!(refused.err(), Some(401), "no key at all");
}

#[tokio::test]
async fn the_socket_answers_pings() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    tokio::time::timeout(
        WAIT,
        socket.send(Message::Ping(b"are you there".to_vec().into())),
    )
    .await
    .expect("ping sent in time")
    .expect("ping sent");
    match next_frame(&mut socket).await {
        Message::Pong(data) => assert_eq!(data.as_ref(), b"are you there"),
        other => panic!("expected a pong, got {other:?}"),
    }
}

#[tokio::test]
async fn an_emitted_message_is_stored_for_rest() {
    let mock = start().await;
    let newest = incoming_text(ENGLISH_CHAT, "STORED", CLOCK_START_MS / 1000, "stored");
    mock.emit(SESSION, "message.any", newest.clone())
        .expect("emit");

    let path = format!(
        "/api/{SESSION}/chats/{}/messages?limit=1",
        ENGLISH_CHAT.replace('@', "%40")
    );
    let (_, page) = get(&mock, &path).await;
    assert_eq!(page[0]["id"], newest["id"]);
    let (_, chats) = get(&mock, &format!("/api/{SESSION}/chats/overview")).await;
    assert_eq!(chats[0]["id"], ENGLISH_CHAT);
    assert_eq!(chats[0]["lastMessage"]["id"], newest["id"]);
}

#[tokio::test]
async fn a_message_to_a_new_chat_creates_the_chat() {
    let mock = start().await;
    let chat = "77777777777@c.us";
    let mine = json!({
        "id": format!("true_{chat}_NEWCHAT"),
        "timestamp": CLOCK_START_MS / 1000,
        "from": ME,
        "fromMe": true,
        "to": chat,
        "body": "hello, new chat",
        "hasMedia": false,
        "media": null,
        "ack": 1,
        "ackName": "SERVER",
    });
    mock.emit(SESSION, "message.any", mine).expect("emit");
    let (_, chats) = get(&mock, &format!("/api/{SESSION}/chats/overview")).await;
    assert_eq!(chats[0]["id"], chat, "an own message files under `to`");
}

#[tokio::test]
async fn emitting_to_an_unknown_session_fails() {
    let mock = start().await;
    assert_eq!(
        mock.emit("nobody", "session.status", status_payload()),
        Err(MockError::UnknownSession("nobody".to_owned()))
    );
}

#[tokio::test]
async fn the_emit_hook_sends_an_event_over_http() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=session.status").await;
    let body =
        json!({ "session": SESSION, "event": "session.status", "payload": status_payload() });
    let (status, reply) = post_json(&mock, "/_mock/emit", Some(KEY), &body).await;
    assert_eq!(status, 200);
    let envelope = next_event(&mut socket).await;
    assert_eq!(envelope["id"], reply["id"]);
    assert_eq!(envelope["payload"], status_payload());

    let unknown = json!({ "session": "nobody", "event": "session.status", "payload": {} });
    let (status, _) = post_json(&mock, "/_mock/emit", Some(KEY), &unknown).await;
    assert_eq!(status, 404);

    let no_id =
        json!({ "session": SESSION, "event": "message.any", "payload": { "fromMe": false } });
    let (status, body) = post_json(&mock, "/_mock/emit", Some(KEY), &no_id).await;
    assert_eq!(status, 422);
    assert_eq!(body["statusCode"], 422);
}

/// Expects a Close frame with "going away" (1001), then a clean end.
async fn closed_as_going_away(socket: &mut crate::common::Ws) {
    match next_frame(socket).await {
        Message::Close(Some(frame)) => assert_eq!(frame.code, CloseCode::Away),
        other => panic!("expected a close frame, got {other:?}"),
    }
    assert_eq!(ends_cleanly(socket).await, Ok(()));
}

#[tokio::test]
async fn a_client_close_gets_a_close_reply() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    close(&mut socket).await;
    assert_eq!(ends_cleanly(&mut socket).await, Ok(()));
}

async fn close(socket: &mut crate::common::Ws) {
    tokio::time::timeout(WAIT, socket.close(None))
        .await
        .expect("close sent in time")
        .expect("close sent");
}

/// The close reply must not be lost when events are still queued for the
/// socket. Repeated, because which branch the server polls first is random.
#[tokio::test]
async fn a_client_close_gets_a_reply_while_events_are_queued() {
    let mock = start().await;
    for round in 0..20 {
        let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
        for _ in 0..200 {
            mock.emit(SESSION, "session.status", status_payload())
                .expect("emit");
        }
        close(&mut socket).await;
        assert_eq!(ends_cleanly(&mut socket).await, Ok(()), "round {round}");
    }
}

#[tokio::test]
async fn shutdown_closes_open_sockets_and_waits_for_them() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    let shutdown = tokio::spawn(mock.shutdown());
    closed_as_going_away(&mut socket).await;
    tokio::time::timeout(WAIT, shutdown)
        .await
        .expect("shutdown finishes in time")
        .expect("shutdown doesn't panic");
}

#[tokio::test]
async fn dropping_the_handle_closes_open_sockets() {
    let mock = start().await;
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    drop(mock);
    closed_as_going_away(&mut socket).await;
}

/// On a multi-thread runtime the server can finish (and drop the event
/// channel) before the socket task sees the stop signal. Repeated, because
/// that ordering is a race.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn dropping_the_handle_closes_sockets_on_a_multi_thread_runtime() {
    for round in 0..20 {
        let mock = start().await;
        let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
        drop(mock);
        match next_frame(&mut socket).await {
            Message::Close(Some(frame)) => assert_eq!(frame.code, CloseCode::Away, "round {round}"),
            other => panic!("round {round}: expected a close frame, got {other:?}"),
        }
    }
}

/// Envelopes reach a socket in id order even when several threads emit at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_emits_arrive_in_id_order() {
    let mock = std::sync::Arc::new(start().await);
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=session.status").await;
    let emitters: Vec<_> = (0..4)
        .map(|_| {
            let mock = std::sync::Arc::clone(&mock);
            std::thread::spawn(move || {
                for _ in 0..100 {
                    mock.emit(SESSION, "session.status", status_payload())
                        .expect("emit");
                }
            })
        })
        .collect();
    for emitter in emitters {
        emitter.join().expect("the emitter finishes");
    }
    let mut previous = String::new();
    for _ in 0..400 {
        let id = next_event(&mut socket).await["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        assert!(id > previous, "{id} arrived after {previous}");
        previous = id;
    }
}

#[tokio::test]
async fn shutdown_finishes_even_if_a_client_never_answers() {
    let mock = start().await;
    // This socket is never read, so it never answers the close.
    let _silent = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    tokio::time::timeout(WAIT, mock.shutdown())
        .await
        .expect("shutdown finishes in time");
}

#[tokio::test]
async fn requests_after_shutdown_are_refused() {
    let mock = start().await;
    let ping = format!("{}/ping", mock.base_url());
    tokio::time::timeout(WAIT, mock.shutdown())
        .await
        .expect("shutdown finishes in time");
    assert!(client().get(ping).send().await.is_err());
}

/// Reads until the socket ends. Panics if a close frame arrives or the socket
/// stays open past [`WAIT`].
async fn ends_without_a_close_frame(socket: &mut crate::common::Ws) {
    loop {
        match tokio::time::timeout(WAIT, socket.next()).await {
            Err(_) => panic!("the socket stayed open"),
            Ok(None | Some(Err(_))) => return,
            Ok(Some(Ok(Message::Close(frame)))) => panic!("expected no close frame, got {frame:?}"),
            Ok(Some(Ok(_))) => {}
        }
    }
}

/// AC4 of M1-09: the drop hook cuts every socket like a network drop.
#[tokio::test]
async fn drop_sockets_cuts_every_socket_without_a_close_frame() {
    let mock = start().await;
    let mut first = ws(&mock, "x-api-key=dev-key&session=*&events=*").await;
    let mut second = ws(&mock, "x-api-key=dev-key&session=sales&events=*").await;
    mock.drop_sockets();
    ends_without_a_close_frame(&mut first).await;
    ends_without_a_close_frame(&mut second).await;
}

#[tokio::test]
async fn a_socket_can_reconnect_after_drop_sockets() {
    let mock = start().await;
    let mut old = ws(&mock, "x-api-key=dev-key&session=*&events=session.status").await;
    mock.drop_sockets();
    ends_without_a_close_frame(&mut old).await;
    let mut fresh = ws(&mock, "x-api-key=dev-key&session=*&events=session.status").await;
    mock.emit(SESSION, "session.status", status_payload())
        .expect("emit");
    assert_eq!(next_event(&mut fresh).await["event"], "session.status");
}

/// AC5 of M1-09: while pings are ignored the socket sends events but no
/// pong; turning it off answers the ping that waited.
///
/// A socket that reads the ping sends its pong ahead of the next event it
/// writes, so twenty events with no pong between them show the ping was
/// never read (a socket that reads picks the client's frame long before).
#[tokio::test]
async fn ignoring_pings_sends_no_pong_until_turned_off() {
    let mock = start().await;
    mock.set_ignore_pings(true);
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=session.status").await;
    tokio::time::timeout(WAIT, socket.send(Message::Ping(b"anyone".to_vec().into())))
        .await
        .expect("ping sent in time")
        .expect("ping sent");
    for round in 0..20 {
        mock.emit(SESSION, "session.status", status_payload())
            .expect("emit");
        match next_frame(&mut socket).await {
            Message::Text(_) => {}
            other => panic!("round {round}: expected the event and no pong, got {other:?}"),
        }
    }
    mock.set_ignore_pings(false);
    match next_frame(&mut socket).await {
        Message::Pong(data) => assert_eq!(data.as_ref(), b"anyone"),
        other => panic!("expected the pong, got {other:?}"),
    }
}
