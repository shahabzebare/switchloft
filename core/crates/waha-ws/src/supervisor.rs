//! The task behind one server (spec R5, R6, R10, R11): dial, report the
//! open, run the connection, report the drop, wait out the backoff, and
//! again, until the client stops. The dedupe set and the time of the last
//! frame live here, across reconnects.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tracing::Instrument;
use waha_types::ServerId;

use crate::backoff::{BackoffState, Jitter};
use crate::client::WsHandle;
use crate::clock::WallClock;
use crate::config::{Backoff, Heartbeat};
use crate::connection::{CLOSE_GRACE, ConnEnd, Link, deliver, run_connection, stopped};
use crate::dedupe::{SEEN_CAPACITY, SeenIds};
use crate::output::{DisconnectReason, WsOutput, WsSignal};
use crate::tap::FrameTap;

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
    tap: FrameTap,
) -> (WsHandle, mpsc::Receiver<WsOutput>)
where
    D: Dial,
    C: WallClock,
    J: Jitter,
{
    let (tx, rx) = mpsc::channel(settings.capacity.max(1));
    let reconnect = Arc::new(Notify::new());
    let (stop_tx, stop_rx) = watch::channel(false);
    let span = tracing::info_span!("waha_ws", server = %settings.server);
    let task = Task {
        settings,
        dial,
        clock,
        jitter,
        tap,
        tx,
        reconnect: Arc::clone(&reconnect),
        stop: stop_rx,
    };
    let task = runtime.spawn(task.run().instrument(span));
    (WsHandle::new(reconnect, stop_tx, task), rx)
}

/// Everything the task owns.
struct Task<D, C, J> {
    settings: Settings,
    dial: D,
    clock: C,
    jitter: J,
    tap: FrameTap,
    tx: mpsc::Sender<WsOutput>,
    reconnect: Arc<Notify>,
    stop: watch::Receiver<bool>,
}

/// How a dial attempt ended.
enum Attempt<S> {
    /// Boxed: the stream is large, and this enum only carries it out.
    Open(Box<WebSocketStream<S>>),
    Failed(DisconnectReason),
    /// The client is stopping.
    Stopped,
}

impl<D, C, J> Task<D, C, J>
where
    D: Dial,
    C: WallClock,
    J: Jitter,
{
    async fn run(mut self) {
        let mut backoff = BackoffState::new(self.settings.backoff);
        let mut seen = SeenIds::new(SEEN_CAPACITY);
        // Wall-clock ms of the last frame read, or of the last open if no
        // frame came since (spec R6). `None` until the first open.
        let mut last_frame_ms: Option<i64> = None;
        loop {
            let reason = match self.attempt().await {
                Attempt::Stopped => return,
                Attempt::Failed(reason) => reason,
                Attempt::Open(mut ws) => {
                    backoff.on_open(Instant::now());
                    let signal = match last_frame_ms {
                        None => WsSignal::Connected {
                            server: self.settings.server,
                        },
                        Some(gap_since) => WsSignal::Reconnected {
                            server: self.settings.server,
                            gap_since,
                        },
                    };
                    // Each open starts the gap over: anything the server
                    // sends from now on arrives on this socket. A quiet
                    // connection then reports its own open, never an older
                    // time the last `Reconnected` already covered.
                    let mut last = self.clock.now_ms();
                    last_frame_ms = Some(last);
                    tracing::info!("connected");
                    let end = if self.signal(signal).await {
                        let end = run_connection(
                            &mut ws,
                            Link {
                                tx: &self.tx,
                                seen: &mut seen,
                                tap: &self.tap,
                                last_frame_ms: &mut last,
                                clock: &self.clock,
                                heartbeat: self.settings.heartbeat,
                                reconnect: &self.reconnect,
                                stop: &mut self.stop,
                            },
                        )
                        .await;
                        last_frame_ms = Some(last);
                        end
                    } else {
                        ConnEnd::Stopped
                    };
                    backoff.on_close(Instant::now());
                    match end {
                        ConnEnd::Stopped => {
                            close_normally(&mut ws).await;
                            tracing::info!("stopped");
                            return;
                        }
                        ConnEnd::Dropped(DisconnectReason::ReconnectRequested) => {
                            close_normally(&mut ws).await;
                            drop(ws);
                            tracing::info!(reason = %DisconnectReason::ReconnectRequested, "disconnected");
                            if !self
                                .signal(WsSignal::Disconnected {
                                    server: self.settings.server,
                                    reason: DisconnectReason::ReconnectRequested,
                                })
                                .await
                            {
                                return;
                            }
                            // Redial at once, with the delay starting over.
                            backoff.reset();
                            continue;
                        }
                        ConnEnd::Dropped(reason) => reason,
                    }
                }
            };
            tracing::info!(%reason, "disconnected");
            if !self
                .signal(WsSignal::Disconnected {
                    server: self.settings.server,
                    reason,
                })
                .await
            {
                return;
            }
            let delay = backoff.next_delay(self.jitter.unit());
            tracing::debug!(?delay, "waiting before the next attempt");
            tokio::select! {
                biased;
                () = stopped(&mut self.stop) => return,
                () = self.tx.closed() => return,
                () = self.reconnect.notified() => backoff.reset(),
                () = sleep(delay) => {}
            }
        }
    }

    /// Dials until an attempt opens, fails or times out, or the client
    /// stops. A reconnect request restarts the attempt.
    async fn attempt(&mut self) -> Attempt<D::Stream> {
        loop {
            let result = tokio::select! {
                biased;
                () = stopped(&mut self.stop) => return Attempt::Stopped,
                () = self.tx.closed() => return Attempt::Stopped,
                () = self.reconnect.notified() => continue,
                result = timeout(self.settings.connect_timeout, self.dial.dial()) => result,
            };
            return match result {
                Ok(Ok(ws)) => Attempt::Open(Box::new(ws)),
                Ok(Err(reason)) => Attempt::Failed(reason),
                Err(_) => Attempt::Failed(DisconnectReason::Network {
                    message: format!(
                        "the handshake timed out after {:?}",
                        self.settings.connect_timeout
                    ),
                }),
            };
        }
    }

    /// Sends a signal, waiting for room. `false` when the client is
    /// stopping.
    async fn signal(&mut self, signal: WsSignal) -> bool {
        deliver(&self.tx, &mut self.stop, WsOutput::Signal(signal)).await
    }
}

/// Sends a normal close (1000) and gives up after [`CLOSE_GRACE`]: the
/// socket is dropped either way.
async fn close_normally<S: AsyncRead + AsyncWrite + Unpin>(ws: &mut WebSocketStream<S>) {
    let frame = CloseFrame {
        code: CloseCode::Normal,
        reason: Default::default(),
    };
    let _ = timeout(CLOSE_GRACE, ws.close(Some(frame))).await;
}

#[cfg(test)]
mod tests;
