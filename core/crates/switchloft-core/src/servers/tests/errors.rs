//! The error ring (spec M5-05, R3) over real sockets to `waha-mock`: what a
//! server's REST client and socket put in it.

use waha_types::{ChatId, MessageId};

use super::*;
use crate::diagnostics::{ErrorEntry, ErrorSource};

/// A `traceparent` as WAHA sends it, and the trace id in it.
const TRACEPARENT: &str = "00-0af7651916cd43dd8448eb211c80319c-b7ad6b7169203331-01";
const TRACE_ID: &str = "0af7651916cd43dd8448eb211c80319c";

/// A message id of [`ENGLISH_CHAT`] that the mock doesn't have.
const MESSAGE: &str = "true_22222222222@c.us_3EB0C0FFEE0000000042";

/// AC3 (R3): a failed call whose answer has a `traceparent` puts its trace id
/// in the ring, with the endpoint's template, the server and the session.
#[tokio::test]
async fn a_failed_call_puts_its_trace_id_in_the_ring() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    mock.fault(
        "/api/{session}/chats/{chat_id}/messages/read",
        Fault::status(500).traceparent(TRACEPARENT),
    )
    .expect("fault");
    let client = app.servers.client(server.id).await.expect("a client");
    let chat = ChatId::parse(ENGLISH_CHAT).expect("a chat id");
    let result = client.read_chat(SESSION, &chat, None, None).await;
    assert!(result.is_err(), "{result:?}");

    let entries = app.servers.errors().entries();
    let entry = entries
        .iter()
        .find(|entry| entry.route == "/api/{session}/chats/{chatId}/messages/read")
        .unwrap_or_else(|| panic!("the call is in the ring: {entries:?}"));
    let ErrorEntry { at_ms, .. } = entry.clone();
    assert!(at_ms > 0);
    assert_eq!(
        entry,
        &ErrorEntry {
            at_ms,
            server: server.id,
            session: Some(SESSION.to_owned()),
            source: ErrorSource::Rest,
            method: "POST",
            route: "/api/{session}/chats/{chatId}/messages/read",
            status: Some(500),
            kind: "Server",
            close_code: None,
            trace_id: Some(TRACE_ID.to_owned()),
            count: 1,
        }
    );
}

/// AC2 (R3): calls with a session, a chat and a message in their paths put
/// only their endpoints' templates in the ring: none of those ids.
#[tokio::test]
async fn the_ring_holds_route_templates_never_ids() {
    let mock = mock().await;
    let mut app = App::start().await;
    let server = app.connected(&mock).await;
    let client = app.servers.client(server.id).await.expect("a client");
    let chat = ChatId::parse(ENGLISH_CHAT).expect("a chat id");
    let message = MessageId::parse(MESSAGE).expect("a message id");
    for route in [
        "/api/{session}/chats/{chat_id}/messages/read",
        "/api/{session}/chats/{chat_id}/messages/{message_id}",
        "/api/{session}/chats/{chat_id}/messages",
    ] {
        mock.fault(route, Fault::status(404)).expect("fault");
    }
    assert!(client.read_chat(SESSION, &chat, None, None).await.is_err());
    let one = client.message(SESSION, &chat, &message, false).await;
    assert!(one.is_err(), "{one:?}");
    let page = waha_api::MessagesQuery::new(10);
    let history = client.chat_messages(SESSION, &chat, &page).await;
    assert!(history.is_err(), "{history:?}");

    let entries = app.servers.errors().entries();
    let routes: Vec<&str> = entries.iter().map(|entry| entry.route).collect();
    assert_eq!(
        routes,
        [
            "/api/{session}/chats/{chatId}/messages/read",
            "/api/{session}/chats/{chatId}/messages/{messageId}",
            "/api/{session}/chats/{chatId}/messages",
        ]
    );
    let templates: Vec<&str> = waha_api::ENDPOINTS
        .iter()
        .map(|endpoint| endpoint.path_template)
        .collect();
    for route in routes {
        assert!(templates.contains(&route), "{route}");
        for id in [SESSION, "22222222222", "c.us", "3EB0C0FFEE", "@", "%40"] {
            assert!(!route.contains(id), "{route} holds {id}");
        }
    }
}

/// R3: a socket that the server refuses is in the ring too, as the `/ws`
/// handshake with its status.
#[tokio::test]
async fn a_refused_socket_is_in_the_ring() {
    let mock = mock().await;
    mock.fault("/ws", Fault::status(503)).expect("fault");
    let mut app = App::start().await;
    let server = app.added(add_server(mock.base_url())).await;
    assert!(
        matches!(app.signal(server.id).await, WsSignal::Disconnected { .. }),
        "the socket was refused"
    );
    let entries = app.servers.errors().entries();
    let sockets: Vec<&ErrorEntry> = entries
        .iter()
        .filter(|entry| entry.source == ErrorSource::WebSocket)
        .collect();
    let [socket] = sockets.as_slice() else {
        panic!("one socket error: {entries:?}");
    };
    assert_eq!(
        (socket.server, socket.session.as_deref(), socket.method),
        (server.id, None, "GET")
    );
    assert_eq!(
        (
            socket.route,
            socket.status,
            socket.kind,
            socket.trace_id.as_deref()
        ),
        ("/ws", Some(503), "Rejected", None)
    );
}
