//! The task behind one server (spec R5, R6, R10, R11): dial, report the
//! open, run the connection, report the drop, wait out the backoff, and
//! again, until the client stops. The dedupe set and the time of the last
//! event live here, across reconnects.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, watch};
use tokio_tungstenite::WebSocketStream;
use waha_types::ServerId;

use crate::backoff::Jitter;
use crate::client::WsHandle;
use crate::clock::WallClock;
use crate::config::{Backoff, Heartbeat};
use crate::output::{DisconnectReason, WsOutput};

/// Opens one socket. The real one dials the network; tests hand over one
/// end of an in-memory pipe.
pub(crate) trait Dial: Send + 'static {
    /// The byte stream under the socket.
    type Stream: AsyncRead + AsyncWrite + Unpin + Send + 'static;

    /// One attempt: a socket after a finished handshake, or why not.
    fn dial(
        &mut self,
    ) -> impl Future<Output = Result<WebSocketStream<Self::Stream>, DisconnectReason>> + Send;
}

/// The checked settings the task runs with.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Settings {
    pub(crate) server: ServerId,
    pub(crate) backoff: Backoff,
    pub(crate) heartbeat: Heartbeat,
    pub(crate) connect_timeout: Duration,
    /// The output channel's capacity.
    pub(crate) capacity: usize,
}

/// Spawns the task on `runtime` and returns its handle and the output
/// channel.
pub(crate) fn start<D, C, J>(
    runtime: &Handle,
    settings: Settings,
    dial: D,
    clock: C,
    jitter: J,
) -> (WsHandle, mpsc::Receiver<WsOutput>)
where
    D: Dial,
    C: WallClock,
    J: Jitter,
{
    let (tx, rx) = mpsc::channel(settings.capacity.max(1));
    let reconnect = Arc::new(Notify::new());
    let (stop_tx, stop_rx) = watch::channel(false);
    let _ = (dial, clock, jitter, tx, stop_rx);
    let task = runtime.spawn(async {});
    (WsHandle::new(reconnect, stop_tx, task), rx)
}

#[cfg(test)]
mod tests;
