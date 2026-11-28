//! `GET /ws`: the live event feed (research chats §1.1, R4).
//!
//! Query params: `x-api-key` (lowercase), `session` (a name or `*`) and
//! repeatable `events` (names or `*`; `*` leaves out `engine.event`). If
//! `session` or `events` is missing, the mock treats it as `*`.

use std::collections::HashSet;
use std::sync::Arc;

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State as Shared};
use axum::response::{IntoResponse, Response};
use tokio::sync::broadcast::{self, error::RecvError};

use super::auth::{KEY_PARAM, unauthorized};
use crate::state::{Frame, State};

/// The event that `events=*` leaves out (research chats §9, item 2).
const ENGINE_EVENT: &str = "engine.event";

/// Which events one socket gets.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Subscription {
    /// `None` means every session (`session=*`).
    session: Option<String>,
    /// `events=*`: every event except `engine.event`.
    all_events: bool,
    /// Events named explicitly.
    events: HashSet<String>,
}

impl Subscription {
    pub(crate) fn from_params(params: &[(String, String)]) -> Self {
        let session = params
            .iter()
            .find_map(|(name, value)| (name == "session").then_some(value.as_str()))
            .filter(|value| *value != "*")
            .map(str::to_owned);
        let mut events: HashSet<String> = params
            .iter()
            .filter(|(name, _)| name == "events")
            .map(|(_, value)| value.clone())
            .collect();
        let all_events = events.is_empty() || events.remove("*");
        Self {
            session,
            all_events,
            events,
        }
    }

    pub(crate) fn matches(&self, session: &str, event: &str) -> bool {
        let session_ok = self
            .session
            .as_deref()
            .is_none_or(|wanted| wanted == session);
        let event_ok = self.events.contains(event) || (self.all_events && event != ENGINE_EVENT);
        session_ok && event_ok
    }
}

/// Checks the key before upgrading: a bad key gets 401 and no socket.
pub(crate) async fn upgrade(
    Shared(state): Shared<Arc<State>>,
    Query(params): Query<Vec<(String, String)>>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let key = params
        .iter()
        .find_map(|(name, value)| (name == KEY_PARAM).then_some(value));
    if key != Some(&state.api_key) {
        return unauthorized();
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let subscription = Subscription::from_params(&params);
    // Subscribe before answering, so no event emitted after the handshake is missed.
    let events = state.events.subscribe();
    upgrade.on_upgrade(move |socket| forward(socket, events, subscription))
}

/// Sends matching envelopes until either side goes away. Reading the socket
/// also lets the WebSocket layer answer the client's pings.
async fn forward(
    mut socket: WebSocket,
    mut events: broadcast::Receiver<Arc<Frame>>,
    subscription: Subscription,
) {
    loop {
        tokio::select! {
            frame = events.recv() => match frame {
                Ok(frame) => {
                    if subscription.matches(&frame.session, &frame.event)
                        && socket.send(Message::Text(frame.json.clone().into())).await.is_err()
                    {
                        break;
                    }
                }
                // Like WAHA, no replay: a socket that falls behind misses events.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn subscription(query: &[(&str, &str)]) -> Subscription {
        let params: Vec<(String, String)> = query
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        Subscription::from_params(&params)
    }

    #[test]
    fn star_events_leave_out_engine_event() {
        let all = subscription(&[("session", "*"), ("events", "*")]);
        assert!(all.matches("default", "message.any"));
        assert!(all.matches("sales", "session.status"));
        assert!(!all.matches("default", "engine.event"));
    }

    #[test]
    fn engine_event_can_be_named_explicitly() {
        let both = subscription(&[("events", "*"), ("events", "engine.event")]);
        assert!(both.matches("default", "engine.event"));
        assert!(both.matches("default", "message.any"));
    }

    #[test]
    fn named_events_and_session_filter_exactly() {
        let sub = subscription(&[("session", "sales"), ("events", "message.any")]);
        assert!(sub.matches("sales", "message.any"));
        assert!(!sub.matches("default", "message.any"));
        assert!(!sub.matches("sales", "message.ack"));
    }

    #[test]
    fn missing_params_mean_star() {
        let sub = subscription(&[]);
        assert!(sub.matches("any-session", "message.any"));
        assert!(!sub.matches("any-session", "engine.event"));
    }
}
