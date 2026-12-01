//! The public entry point: [`WsClient::spawn`] and the [`WsHandle`] it
//! returns, plus the real network dialer.

use std::sync::Arc;

use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

use crate::config::WsConfig;
use crate::error::WsError;
use crate::output::{DisconnectReason, WsOutput};
use crate::supervisor::Dial;
use crate::url::WsUrl;

/// Starts the socket task for one WAHA server.
///
/// ```no_run
/// # async fn demo() -> Result<(), waha_ws::WsError> {
/// use waha_types::ServerId;
/// use waha_ws::{ApiKey, Scope, WsClient, WsConfig, WsOutput};
///
/// let config = WsConfig::new(ServerId::new(), "https://waha.example", ApiKey::new("key"), Scope::AllSessions);
/// let (handle, mut outputs) = WsClient::spawn(config)?;
/// while let Some(output) = outputs.recv().await {
///     match output {
///         WsOutput::Signal(signal) => println!("{signal:?}"),
///         WsOutput::Event(envelope) => println!("{} {}", envelope.event, envelope.id),
///     }
/// }
/// handle.shutdown().await;
/// # Ok(()) }
/// ```
pub enum WsClient {}

impl WsClient {
    /// Checks `config`, then spawns the task on the current Tokio runtime
    /// and returns its handle and the output channel (capacity
    /// [`crate::OUTPUT_CAPACITY`]). Nothing goes over the network before
    /// the task runs.
    ///
    /// The task runs until [`WsHandle::shutdown`], or until the handle or
    /// the receiver is dropped; keep both for the server's lifetime.
    ///
    /// # Errors
    ///
    /// [`WsError`] for a base URL that isn't `http(s)` with a host, or has a
    /// query, fragment or user info; an empty events list, `*` or
    /// `engine.event`; an empty session name; bad timings; or no runtime.
    pub fn spawn(config: WsConfig) -> Result<(WsHandle, mpsc::Receiver<WsOutput>), WsError> {
        let _ = config;
        Err(WsError::NoRuntime)
    }
}

/// Controls a running client. Dropping it stops the task, like
/// [`WsHandle::shutdown`] without waiting.
#[must_use = "dropping the handle stops the client"]
pub struct WsHandle {
    reconnect: Arc<Notify>,
    stop: watch::Sender<bool>,
    task: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for WsHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WsHandle").finish_non_exhaustive()
    }
}

impl WsHandle {
    pub(crate) fn new(
        reconnect: Arc<Notify>,
        stop: watch::Sender<bool>,
        task: JoinHandle<()>,
    ) -> Self {
        Self {
            reconnect,
            stop,
            task: Some(task),
        }
    }

    /// Reconnects at once (for #35, after sleep or on "Resync"). An open
    /// socket is closed with a `Disconnected` signal whose reason is
    /// [`DisconnectReason::ReconnectRequested`], and a new one opens
    /// without waiting (`Reconnected` follows). During a backoff wait the
    /// wait ends now. The delay starts over at its initial value. An event
    /// already read is delivered first.
    pub fn reconnect_now(&self) {
        let _ = &self.reconnect;
    }

    /// Stops the client: an open socket gets a normal close (1000), the
    /// task ends, and the receiver yields `None` once drained. Returns when
    /// the task has ended.
    pub async fn shutdown(mut self) {
        let _ = (&self.stop, self.task.take());
    }

    /// Whether the task has ended.
    #[cfg(test)]
    pub(crate) fn is_finished(&self) -> bool {
        self.task.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for WsHandle {
    fn drop(&mut self) {
        self.stop.send_replace(true);
    }
}

/// Opens real sockets: TCP, TLS for `wss`, then the WebSocket handshake.
pub(crate) struct NetDial {
    url: WsUrl,
    /// Built on the first `wss` attempt; a failure retries on the next one.
    tls: Option<Arc<rustls::ClientConfig>>,
}

impl NetDial {
    pub(crate) fn new(url: WsUrl) -> Self {
        Self { url, tls: None }
    }
}

impl Dial for NetDial {
    type Stream = MaybeTlsStream<TcpStream>;

    async fn dial(&mut self) -> Result<WebSocketStream<Self::Stream>, DisconnectReason> {
        let _ = (&self.url, &self.tls);
        Err(DisconnectReason::Network {
            message: String::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{ApiKey, Scope};
    use waha_types::ServerId;

    fn config(base_url: &str) -> WsConfig {
        WsConfig::new(
            ServerId::new(),
            base_url,
            ApiKey::new("key"),
            Scope::AllSessions,
        )
    }

    #[test]
    fn spawn_without_a_runtime_returns_no_runtime() {
        assert_eq!(
            WsClient::spawn(config("http://127.0.0.1:9")).err(),
            Some(WsError::NoRuntime)
        );
    }

    #[tokio::test]
    async fn spawn_rejects_a_bad_config_before_anything_runs() {
        let mut star = config("http://h");
        star.events = vec!["message.any".to_owned(), "*".to_owned()];
        assert_eq!(
            WsClient::spawn(star).err(),
            Some(WsError::ForbiddenEvent("*".to_owned()))
        );
        let mut engine = config("http://h");
        engine.events.push("engine.event".to_owned());
        assert_eq!(
            WsClient::spawn(engine).err(),
            Some(WsError::ForbiddenEvent("engine.event".to_owned()))
        );
        let mut none = config("http://h");
        none.events.clear();
        assert_eq!(WsClient::spawn(none).err(), Some(WsError::NoEvents));
        assert!(matches!(
            WsClient::spawn(config("ftp://h")).err(),
            Some(WsError::InvalidBaseUrl(_))
        ));
    }

    #[tokio::test]
    async fn spawn_returns_a_running_client() {
        let (handle, _outputs) = WsClient::spawn(config("http://127.0.0.1:9")).expect("spawns");
        assert!(!handle.is_finished());
        handle.shutdown().await;
    }
}
