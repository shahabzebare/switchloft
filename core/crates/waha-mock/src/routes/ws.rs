//! `GET /ws`: the live event feed (research chats §1.1, R4).
//!
//! Query params: `x-api-key` (lowercase), `session` (a name or `*`) and
//! repeatable `events` (names or `*`; `*` leaves out `engine.event`). If
//! `session` or `events` is missing, the mock treats it as `*`.
//!
//! Two test hooks (spec M1-09): [`crate::MockHandle::drop_sockets`] ends
//! every socket task at once, so the connection closes with no close frame,
//! and [`crate::MockHandle::set_ignore_pings`] stops the tasks from reading
//! the socket, so a ping gets no pong while events are still sent.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade, close_code};
use axum::extract::{Query, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use tokio::sync::broadcast::{self, error::RecvError};
use tokio::sync::watch;
use tokio::time::timeout;

use super::auth::{KEY_PARAM, forbidden, unauthorized};
use crate::state::{Access, Frame, SocketHooks, State};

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

/// Checks the key before upgrading: a bad key gets 401 and no socket, and
/// the scoped key gets 403 unless it asks for its own session (spec M1-14).
pub(crate) async fn upgrade(
    Shared(state): Shared<Arc<State>>,
    Query(params): Query<Vec<(String, String)>>,
    upgrade: Result<WebSocketUpgrade, axum::extract::ws::rejection::WebSocketUpgradeRejection>,
) -> Response {
    let key = params
        .iter()
        .find_map(|(name, value)| (name == KEY_PARAM).then_some(value));
    let subscription = Subscription::from_params(&params);
    match key.and_then(|key| state.access(key)) {
        None => return unauthorized(),
        Some(Access::Session(own)) if subscription.session.as_deref() != Some(own) => {
            return forbidden();
        }
        Some(Access::Full | Access::Session(_)) => {}
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    let Some((guard, stop)) = state.open_socket() else {
        return super::error(StatusCode::SERVICE_UNAVAILABLE, "Server is shutting down");
    };
    // Subscribe before answering, so no event emitted after the handshake is missed.
    let events = state.events.subscribe();
    let hooks = state.socket_hooks();
    upgrade.on_upgrade(move |socket| async move {
        forward(socket, events, stop, hooks, subscription).await;
        // Shutdown waits until every socket task has dropped its guard.
        drop(guard);
    })
}

/// How long one frame may take to reach a client before the mock gives up on it.
const SEND_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the mock waits for a client to answer its close frame.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

/// Sends matching envelopes until either side goes away or the server stops.
/// Reading the socket lets the WebSocket layer answer pings and close frames.
///
/// Branches are polled in order: the stop signal and the hooks come first,
/// so a drop or an ignore-pings change that is ready always wins over a
/// frame waiting to be read or sent.
async fn forward(
    mut socket: WebSocket,
    mut events: broadcast::Receiver<Arc<Frame>>,
    mut stop: watch::Receiver<bool>,
    hooks: SocketHooks,
    subscription: Subscription,
) {
    let SocketHooks {
        mut drops,
        mut ignore_pings,
    } = hooks;
    let mut ignoring = *ignore_pings.borrow_and_update();
    // A hook whose sender is gone (the mock is going away) is no longer polled.
    let (mut drops_open, mut ignore_open) = (true, true);
    loop {
        tokio::select! {
            biased;
            // The async block drops the watch `Ref` (not `Send`) right away.
            () = async { let _ = stop.wait_for(|stopping| *stopping).await; } => {
                close_going_away(&mut socket).await;
                return;
            }
            // Dropping the socket without a close frame, like a network drop.
            changed = drops.changed(), if drops_open => match changed {
                Ok(()) => return,
                Err(_) => drops_open = false,
            },
            changed = ignore_pings.changed(), if ignore_open => match changed {
                Ok(()) => ignoring = *ignore_pings.borrow_and_update(),
                Err(_) => ignore_open = false,
            },
            incoming = socket.recv(), if !ignoring => match incoming {
                // The client is closing. Read once more right away: that read
                // sends the reply and ends the stream. Going back to the
                // loop could pick an event instead, whose send fails after a
                // close and would drop the socket without a reply.
                Some(Ok(Message::Close(_))) => {
                    finish_close(&mut socket).await;
                    return;
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => return,
            },
            frame = events.recv() => match frame {
                Ok(frame) => {
                    if subscription.matches(&frame.session, &frame.event) {
                        let text = Message::Text(frame.json.clone());
                        // A client that stopped reading must not hold the task forever.
                        match timeout(SEND_TIMEOUT, socket.send(text)).await {
                            Ok(Ok(())) => {}
                            Ok(Err(_)) | Err(_) => return,
                        }
                    }
                }
                // Like WAHA, no replay: a socket that falls behind misses events.
                Err(RecvError::Lagged(_)) => {}
                // The server is gone (on a multi-thread runtime this can win
                // the race against the stop signal): still say goodbye.
                Err(RecvError::Closed) => {
                    close_going_away(&mut socket).await;
                    return;
                }
            },
        }
    }
}

/// Sends "going away" (1001), then waits briefly for the client's reply so
/// the close handshake completes.
async fn close_going_away(socket: &mut WebSocket) {
    let frame = CloseFrame {
        code: close_code::AWAY,
        reason: "waha-mock is shutting down".into(),
    };
    // If the client closed at the same moment, this send fails; the reads
    // below still send the reply to its close.
    let _ = timeout(CLOSE_TIMEOUT, socket.send(Message::Close(Some(frame)))).await;
    finish_close(socket).await;
}

/// Reads until the stream ends (at most [`CLOSE_TIMEOUT`]). Reading is what
/// makes the WebSocket layer send a pending close reply.
async fn finish_close(socket: &mut WebSocket) {
    let _ = timeout(CLOSE_TIMEOUT, async {
        while let Some(Ok(_)) = socket.recv().await {}
    })
    .await;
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
