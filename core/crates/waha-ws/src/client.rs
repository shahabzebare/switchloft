//! The public entry point: [`WsClient::spawn`] and the [`WsHandle`] it
//! returns, plus the real network dialer.

use std::sync::Arc;

use tokio::net::TcpStream;
use tokio::runtime::Handle;
use tokio::sync::{Notify, mpsc, watch};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::{self, client::IntoClientRequest};
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
};

use crate::backoff::StdJitter;
use crate::clock::SystemClock;
use crate::config::WsConfig;
use crate::connection::network;
use crate::error::WsError;
use crate::output::{DisconnectReason, OUTPUT_CAPACITY, WsOutput};
use crate::supervisor::{self, Dial, Settings};
use crate::tap::FrameTap;
use crate::tls;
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
        Self::spawn_with_tap(config, FrameTap::default())
    }

    /// [`WsClient::spawn`], with every delivered event's frame also sent to
    /// `tap`.
    pub(crate) fn spawn_with_tap(
        config: WsConfig,
        tap: FrameTap,
    ) -> Result<(WsHandle, mpsc::Receiver<WsOutput>), WsError> {
        config.validate()?;
        let url = WsUrl::build(
            &config.base_url,
            &config.api_key,
            &config.scope,
            &config.events,
        )?;
        let runtime = Handle::try_current().map_err(|_| WsError::NoRuntime)?;
        let settings = Settings {
            server: config.server,
            backoff: config.backoff,
            heartbeat: config.heartbeat,
            connect_timeout: config.connect_timeout,
            capacity: OUTPUT_CAPACITY,
        };
        Ok(supervisor::start(
            &runtime,
            settings,
            NetDial::new(url),
            SystemClock,
            StdJitter::new(),
            tap,
        ))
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
        self.reconnect.notify_one();
    }

    /// Stops the client: an open socket gets a normal close (1000), the
    /// task ends, and the receiver yields `None` once drained. Returns when
    /// the task has ended.
    pub async fn shutdown(mut self) {
        self.stop.send_replace(true);
        if let Some(task) = self.task.take() {
            // The task never panics; a cancelled runtime is the only error.
            let _ = task.await;
        }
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

/// A failed handshake as a reason: 401 and 403 by name, another HTTP status
/// by number, anything else as a network error.
fn handshake_error(error: &tungstenite::Error) -> DisconnectReason {
    match error {
        tungstenite::Error::Http(response) => match response.status().as_u16() {
            401 => DisconnectReason::Unauthorized,
            403 => DisconnectReason::Forbidden,
            status => DisconnectReason::HandshakeRejected { status },
        },
        other => network(other),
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
        tracing::debug!(url = %self.url, "opening the socket");
        let connector = if self.url.is_tls() {
            let config = match &self.tls {
                Some(config) => Arc::clone(config),
                None => {
                    let config = tls::client_config()
                        .await
                        .map_err(|message| DisconnectReason::Network { message })?;
                    self.tls = Some(Arc::clone(&config));
                    config
                }
            };
            Connector::Rustls(config)
        } else {
            Connector::Plain
        };
        let request = self
            .url
            .expose()
            .into_client_request()
            .map_err(|error| network(&error))?;
        let (ws, _response) = connect_async_tls_with_config(request, None, false, Some(connector))
            .await
            .map_err(|error| handshake_error(&error))?;
        Ok(ws)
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

    /// An idle timeout of `Duration::MAX` ("never time out") is refused at
    /// spawn, before the task could overflow the clock and panic.
    #[tokio::test]
    async fn spawn_rejects_a_heartbeat_too_long_for_the_clock() {
        let mut never = config("http://127.0.0.1:9");
        never.heartbeat.idle_timeout = std::time::Duration::MAX;
        assert!(matches!(
            WsClient::spawn(never).err(),
            Some(WsError::InvalidHeartbeat(_))
        ));
    }

    #[tokio::test]
    async fn spawn_returns_a_running_client() {
        let (handle, _outputs) = WsClient::spawn(config("http://127.0.0.1:9")).expect("spawns");
        assert!(!handle.is_finished());
        handle.shutdown().await;
    }
}
