//! One open socket (spec R4, R7, R9–R11): read frames, decode and dedupe
//! them, wait for room in the output channel, and ping on a timer, until the
//! socket drops, a reconnect is asked for, or the client stops.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior, interval_at, sleep_until, timeout, timeout_at};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::{self, Message};
use waha_types::redact::scrub;

use crate::clock::WallClock;
use crate::config::Heartbeat;
use crate::dedupe::SeenIds;
use crate::envelope::decode;
use crate::output::{DisconnectReason, WsOutput};
use crate::tap::FrameTap;

/// What one connection shares with the supervisor.
pub(crate) struct Link<'a, C> {
    pub(crate) tx: &'a mpsc::Sender<WsOutput>,
    pub(crate) seen: &'a mut SeenIds,
    pub(crate) tap: &'a FrameTap,
    /// Wall-clock ms when the last frame of any kind was read (spec R6).
    /// The supervisor sets it at the open.
    pub(crate) last_frame_ms: &'a mut i64,
    pub(crate) clock: &'a C,
    pub(crate) heartbeat: Heartbeat,
    pub(crate) reconnect: &'a Notify,
    pub(crate) stop: &'a mut watch::Receiver<bool>,
}

/// How a connection ended.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ConnEnd {
    /// The socket is gone; the supervisor reports it and reconnects.
    Dropped(DisconnectReason),
    /// The client is stopping: shutdown, the handle or the receiver dropped.
    Stopped,
}

/// Runs one open socket until it ends.
///
/// Every branch of the `select!` is cancel-safe: the stop and reconnect
/// signals, the idle deadline, the ping timer and the next frame. Work that
/// must not be cut short (sending a ping, waiting for room in the channel)
/// runs in the branch bodies.
pub(crate) async fn run_connection<S, C>(ws: &mut WebSocketStream<S>, link: Link<'_, C>) -> ConnEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
    C: WallClock,
{
    let Link {
        tx,
        seen,
        tap,
        last_frame_ms,
        clock,
        heartbeat,
        reconnect,
        stop,
    } = link;
    let mut idle_deadline = Instant::now() + heartbeat.idle_timeout;
    let mut pings = interval_at(Instant::now() + heartbeat.ping_every, heartbeat.ping_every);
    pings.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        let frame = tokio::select! {
            biased;
            () = stopped(stop) => return ConnEnd::Stopped,
            () = tx.closed() => return ConnEnd::Stopped,
            () = reconnect.notified() => {
                return ConnEnd::Dropped(DisconnectReason::ReconnectRequested);
            }
            () = sleep_until(idle_deadline) => {
                return ConnEnd::Dropped(DisconnectReason::PingTimeout);
            }
            _ = pings.tick() => {
                // A write that can't finish before the idle deadline means
                // the peer is gone as surely as a missing pong.
                match timeout_at(idle_deadline, ws.send(Message::Ping(Default::default()))).await {
                    Ok(Ok(())) => continue,
                    Ok(Err(error)) => return ConnEnd::Dropped(network(&error)),
                    Err(_) => return ConnEnd::Dropped(DisconnectReason::PingTimeout),
                }
            }
            frame = ws.next() => frame,
        };
        let message = match frame {
            Some(Ok(message)) => message,
            Some(Err(error)) => return ConnEnd::Dropped(network(&error)),
            None => {
                return ConnEnd::Dropped(DisconnectReason::Network {
                    message: "the connection ended".to_owned(),
                });
            }
        };
        // Any frame shows the server is there: text, binary, ping, pong or
        // close. TCP keeps order, so everything it sent before this frame
        // has arrived: the gap starts no earlier than now (spec R6).
        *last_frame_ms = clock.now_ms();
        idle_deadline = Instant::now() + heartbeat.idle_timeout;
        match message {
            Message::Text(text) => {
                let envelope = match decode(text.as_str()) {
                    Ok(envelope) => envelope,
                    Err(error) => {
                        tracing::warn!(why = error.as_str(), "dropped a frame");
                        continue;
                    }
                };
                if seen.seen(&envelope.id) {
                    tracing::debug!(
                        id = %envelope.id,
                        event = %envelope.event,
                        "dropped an event already delivered"
                    );
                    continue;
                }
                let id = envelope.id.clone();
                tap.send(text.as_str());
                if !deliver(tx, stop, WsOutput::Event(Box::new(envelope))).await {
                    return ConnEnd::Stopped;
                }
                // Only a delivered event counts as seen.
                seen.record(&id);
                // Time spent waiting for the consumer is not the server's.
                idle_deadline = Instant::now() + heartbeat.idle_timeout;
            }
            Message::Binary(_) => tracing::warn!("dropped a binary frame"),
            Message::Close(frame) => {
                // Sends the close reply tungstenite queued, if it can.
                let _ = timeout(CLOSE_GRACE, ws.flush()).await;
                return ConnEnd::Dropped(closed(frame));
            }
            // tungstenite answers pings itself.
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => {}
        }
    }
}

/// How long a close frame may take to go out.
pub(crate) const CLOSE_GRACE: Duration = Duration::from_secs(1);

/// Sends `output`, waiting for room in the channel for as long as it takes.
/// Only the client stopping ends the wait, never a reconnect: an event that
/// was read is delivered. Returns `false` when the client is stopping or the
/// receiver is gone.
pub(crate) async fn deliver(
    tx: &mpsc::Sender<WsOutput>,
    stop: &mut watch::Receiver<bool>,
    output: WsOutput,
) -> bool {
    tokio::select! {
        biased;
        () = stopped(stop) => false,
        permit = tx.reserve() => match permit {
            Ok(permit) => {
                permit.send(output);
                true
            }
            Err(_) => false,
        },
    }
}

/// A socket error as a reason, with any key scrubbed from its text.
pub(crate) fn network(error: &tungstenite::Error) -> DisconnectReason {
    DisconnectReason::Network {
        message: scrub(&error.to_string()).into_owned(),
    }
}

/// A close frame as a reason: its code (1005 when it had none) and its
/// reason, scrubbed.
fn closed(frame: Option<CloseFrame>) -> DisconnectReason {
    match frame {
        Some(frame) => DisconnectReason::Closed {
            code: frame.code.into(),
            reason: scrub(frame.reason.as_str()).into_owned(),
        },
        None => DisconnectReason::Closed {
            code: u16::from(CloseCode::Status),
            reason: String::new(),
        },
    }
}

/// Resolves once the client is stopping: `true` was sent, or the handle (the
/// sender) is gone.
pub(crate) async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopping| *stopping).await;
}
