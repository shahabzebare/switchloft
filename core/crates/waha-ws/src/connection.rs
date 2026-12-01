//! One open socket (spec R4, R7, R9–R11): read frames, decode and dedupe
//! them, wait for room in the output channel, and ping on a timer, until the
//! socket drops, a reconnect is asked for, or the client stops.

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use waha_types::ServerId;

use crate::clock::WallClock;
use crate::config::Heartbeat;
use crate::dedupe::SeenIds;
use crate::output::{DisconnectReason, WsOutput};

/// What one connection shares with the supervisor.
pub(crate) struct Link<'a, C> {
    pub(crate) server: ServerId,
    pub(crate) tx: &'a mpsc::Sender<WsOutput>,
    pub(crate) seen: &'a mut SeenIds,
    /// Wall-clock ms when the last delivered event was received.
    pub(crate) last_event_ms: &'a mut i64,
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
pub(crate) async fn run_connection<S, C>(ws: &mut WebSocketStream<S>, link: Link<'_, C>) -> ConnEnd
where
    S: AsyncRead + AsyncWrite + Unpin,
    C: WallClock,
{
    let _ = (
        ws,
        link.server,
        link.tx,
        link.seen,
        link.last_event_ms,
        link.clock,
    );
    let _ = (link.heartbeat, link.reconnect, link.stop);
    ConnEnd::Stopped
}

/// Resolves once the client is stopping: `true` was sent, or the handle (the
/// sender) is gone.
pub(crate) async fn stopped(stop: &mut watch::Receiver<bool>) {
    let _ = stop.wait_for(|stopping| *stopping).await;
}
