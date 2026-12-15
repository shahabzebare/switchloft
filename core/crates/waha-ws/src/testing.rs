//! Test helpers: a scripted dialer over in-memory pipes, a server end that
//! answers or ignores pings, a wall clock tied to Tokio's paused clock,
//! fixed jitter, and log capture.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, Once, PoisonError};

use futures_util::{SinkExt, StreamExt};
use tokio::io::{DuplexStream, duplex};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::Role;

use crate::backoff::Jitter;
use crate::clock::WallClock;
use crate::output::DisconnectReason;
use crate::supervisor::Dial;

/// What the next dial does.
pub(crate) enum Script {
    /// Fails with this reason.
    Fail(DisconnectReason),
    /// Opens a pipe; the server end goes to the test.
    Accept,
    /// Never finishes (a stalled handshake).
    Hang,
}

/// The server ends of the pipes a [`FakeDial`] opens.
pub(crate) type ServerEnds = mpsc::UnboundedReceiver<WebSocketStream<DuplexStream>>;

/// When each dial started.
pub(crate) type DialTimes = Arc<Mutex<Vec<Instant>>>;

/// A dialer that follows a script. Once the script runs out it hangs.
pub(crate) struct FakeDial {
    script: VecDeque<Script>,
    servers: mpsc::UnboundedSender<WebSocketStream<DuplexStream>>,
    dials: DialTimes,
}

impl FakeDial {
    /// The dialer, the server ends it opens, and when each dial started.
    pub(crate) fn new(script: Vec<Script>) -> (Self, ServerEnds, DialTimes) {
        let (servers, server_ends) = mpsc::unbounded_channel();
        let dials = Arc::new(Mutex::new(Vec::new()));
        let dial = Self {
            script: script.into(),
            servers,
            dials: Arc::clone(&dials),
        };
        (dial, server_ends, dials)
    }
}

impl Dial for FakeDial {
    type Stream = DuplexStream;

    async fn dial(&mut self) -> Result<WebSocketStream<DuplexStream>, DisconnectReason> {
        self.dials
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Instant::now());
        match self.script.pop_front() {
            Some(Script::Fail(reason)) => Err(reason),
            Some(Script::Accept) => {
                let (client, server) = duplex(1 << 20);
                let client = WebSocketStream::from_raw_socket(client, Role::Client, None).await;
                let server = WebSocketStream::from_raw_socket(server, Role::Server, None).await;
                let _ = self.servers.send(server);
                Ok(client)
            }
            Some(Script::Hang) | None => std::future::pending().await,
        }
    }
}

/// The server end of one pipe, run by its own task. Dropping it drops the
/// connection with no close frame.
pub(crate) struct Peer {
    sends: mpsc::UnboundedSender<Message>,
    /// What the client sent, with when it arrived. Only filled while the
    /// peer reads.
    pub(crate) received: mpsc::UnboundedReceiver<(Instant, Message)>,
}

impl Peer {
    /// Runs the server end. With `read` the peer reads the socket, which
    /// also answers pings; without it the client's pings get no pong.
    pub(crate) fn spawn(mut ws: WebSocketStream<DuplexStream>, read: bool) -> Self {
        let (sends, mut to_send) = mpsc::unbounded_channel::<Message>();
        let (got, received) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    message = to_send.recv() => match message {
                        Some(message) => {
                            if ws.send(message).await.is_err() {
                                return;
                            }
                        }
                        None => return,
                    },
                    incoming = ws.next(), if read => match incoming {
                        Some(Ok(message)) => {
                            let _ = got.send((Instant::now(), message));
                        }
                        Some(Err(_)) | None => return,
                    },
                }
            }
        });
        Self { sends, received }
    }

    /// Sends a frame to the client.
    pub(crate) fn send(&self, message: Message) {
        let _ = self.sends.send(message);
    }

    /// Sends a text frame to the client.
    pub(crate) fn send_text(&self, text: impl Into<String>) {
        self.send(Message::text(text.into()));
    }
}

/// Unix milliseconds that move with Tokio's (paused) clock, from `base_ms`.
pub(crate) struct TokioWallClock {
    base_ms: i64,
    start: Instant,
}

impl TokioWallClock {
    pub(crate) fn new(base_ms: i64) -> Self {
        Self {
            base_ms,
            start: Instant::now(),
        }
    }
}

impl WallClock for TokioWallClock {
    fn now_ms(&self) -> i64 {
        let elapsed = i64::try_from(self.start.elapsed().as_millis()).unwrap_or(i64::MAX);
        self.base_ms.saturating_add(elapsed)
    }
}

/// The same jitter every time.
pub(crate) struct FixedJitter(pub(crate) f64);

impl Jitter for FixedJitter {
    fn unit(&mut self) -> f64 {
        self.0
    }
}

/// Collects formatted log lines.
#[derive(Clone, Default)]
pub(crate) struct Logs(Arc<Mutex<Vec<u8>>>);

thread_local! {
    /// Where this thread's log lines go while a capture is on.
    static CAPTURE: RefCell<Option<Logs>> = const { RefCell::new(None) };
}

/// Ends a capture on this thread when dropped.
pub(crate) struct CaptureGuard;

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        CAPTURE.with(|capture| capture.borrow_mut().take());
    }
}

/// Writes to the capture of the thread the event happened on, if any.
struct ThreadWriter;

impl io::Write for ThreadWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        CAPTURE.with(|capture| {
            if let Some(logs) = capture.borrow().as_ref() {
                logs.0
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend_from_slice(bytes);
            }
        });
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Logs {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }

    /// Captures every event at TRACE on this thread until the guard drops.
    /// A current-thread test runtime runs spawned tasks on this thread, so
    /// their logs are captured too.
    ///
    /// One global subscriber at TRACE serves every test, writing to the
    /// capture of the event's thread. A per-thread subscriber
    /// (`set_default`) would be flaky here: tracing caches each callsite's
    /// interest and the global max level process-wide, so another test's
    /// thread, with no subscriber, can switch the captured events off.
    pub(crate) fn capture() -> (Self, CaptureGuard) {
        static GLOBAL: Once = Once::new();
        GLOBAL.call_once(|| {
            let subscriber = tracing_subscriber::fmt()
                .with_max_level(tracing::Level::TRACE)
                .with_writer(|| ThreadWriter)
                .finish();
            // Only this helper sets one; if something else did, the
            // assertions on the captured text fail loudly.
            let _ = tracing::subscriber::set_global_default(subscriber);
        });
        let logs = Self::default();
        CAPTURE.with(|capture| *capture.borrow_mut() = Some(logs.clone()));
        (logs, CaptureGuard)
    }
}

/// Runs `f` with every log event captured, and returns the formatted lines.
pub(crate) fn capture_logs<R>(f: impl FnOnce() -> R) -> (R, String) {
    let (logs, guard) = Logs::capture();
    let result = f();
    drop(guard);
    (result, logs.text())
}
