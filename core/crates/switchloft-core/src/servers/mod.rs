//! WAHA servers: add, edit, remove and connect (spec M1-14; Plan §4.9,
//! §6.2, §8).
//!
//! [`Servers::add`] probes a server step by step ([`ProbeStep`]), says what
//! went wrong ([`AddServerError`]), stores the API key in the keychain and
//! the server in the database, and starts its socket. After a restart,
//! [`Servers::connect_all`] starts every socket again, without a probe.
//!
//! **The key.** It arrives once, as a [`Secret`], and is stored in the
//! keychain only, under a name made from the server's id. The database row,
//! the errors and the log lines never hold it.
//!
//! **Key scope.** An admin key reaches every session, and its socket asks for
//! `session=*`. A key that gets 403 on `GET /api/sessions` is taken for a
//! session-scoped one: the user names the session, and the socket asks for
//! that one only ([`KeyScope`]). What WAHA really answers to a scoped key is
//! not documented (research sessions §10, item 14).
//!
//! **What comes out.** [`Servers::new`] returns the channel every socket's
//! events and signals arrive on, as [`ServerOutput`]. [`Servers::state`]
//! gives one server's connection now.

mod probe;
#[cfg(test)]
mod tests;
mod url;

use std::sync::Arc;

use switchloft_store::repo::servers::Server;
use switchloft_store::{Store, StoreError};
use switchloft_sys::secrets::{Secret, SecretError, SecretStore};
use tokio::sync::mpsc;
use waha_api::ConfigError;
use waha_types::ServerId;
use waha_ws::{Backoff, DisconnectReason, WsError, WsOutput};

use crate::caps::Caps;

pub use probe::{AddServerError, ProbeStep, StepState};

/// What the user filled in to add a server.
pub struct AddServer {
    /// The caller's id for this call. It names the call in the log; pass it
    /// on with the progress to match both up.
    pub request_id: String,
    /// The server's name. The URL's host when missing or blank.
    pub name: Option<String>,
    /// The URL as typed.
    pub base_url: String,
    /// The API key.
    pub api_key: Secret,
    /// The one session a scoped key reaches. Only used when the server says
    /// 403 to the list of sessions; a blank name counts as none.
    pub session_name: Option<String>,
}

/// What to change about a server. A part that is `None` stays as it is.
#[derive(Default)]
pub struct ServerPatch {
    /// The new name. A blank one resets it to the URL's host.
    pub name: Option<String>,
    /// The new URL, as typed.
    pub base_url: Option<String>,
    /// The new API key.
    pub api_key: Option<Secret>,
}

/// What a server's key reaches, as stored in `servers.key_scope`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyScope {
    /// Every session. Stored as `admin`.
    Admin,
    /// One session, by its name. Stored as `session:<name>`.
    Session(String),
}

impl KeyScope {
    /// The stored text.
    pub fn to_text(&self) -> String {
        String::new()
    }

    /// The scope with this stored text, or `None` when this build doesn't
    /// know it.
    pub fn parse(_text: &str) -> Option<Self> {
        None
    }
}

/// One server's connection, for status dots and banners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerState {
    /// The socket is opening for the first time.
    Connecting,
    /// The socket is open.
    Connected,
    /// The socket dropped or didn't open. It keeps trying, with growing
    /// pauses, whatever the reason: after a 401 it needs a new key
    /// ([`Servers::update`]), and until then every attempt reports
    /// `Unauthorized` again.
    Disconnected(DisconnectReason),
    /// The keychain has no key for this server: ask for it again
    /// ([`Servers::update`]).
    KeyMissing,
    /// The keychain couldn't be read, for example because it is locked. The
    /// key may well be there: unlock it, then call [`Servers::connect_all`].
    KeyUnavailable(SecretError),
    /// The stored row can't be used: its key scope or URL isn't one this
    /// build understands.
    Unusable,
}

/// One item from a server's socket, in the order things happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerOutput {
    /// The server it came from. One that was just removed can still have
    /// items in the channel.
    pub server: ServerId,
    /// The event or signal.
    pub output: WsOutput,
}

/// Why something on this machine failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ServersError {
    /// The keychain refused.
    #[error(transparent)]
    Secrets(#[from] SecretError),
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The socket couldn't be started.
    #[error(transparent)]
    Socket(#[from] WsError),
    /// The HTTP client couldn't be built.
    #[error(transparent)]
    HttpClient(ConfigError),
    /// A background task panicked, or the app is shutting down.
    #[error("a background task stopped early")]
    TaskFailed,
}

/// Why [`Servers::update`] changed nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum UpdateServerError {
    /// No server has this id.
    #[error("no such server")]
    UnknownServer,
    /// The URL is new, the key isn't, and the keychain has no key to try it
    /// with.
    #[error("the keychain has no API key for this server")]
    KeyMissing,
    /// The new URL or key failed the probe, or couldn't be stored.
    #[error(transparent)]
    Rejected(#[from] AddServerError),
}

/// The servers the user added, with their keys and sockets.
///
/// Clones share everything. When the last one is dropped, every socket
/// stops.
#[derive(Clone)]
pub struct Servers {
    inner: Arc<Inner>,
}

struct Inner {
    store: Store,
    secrets: Arc<dyn SecretStore>,
    caps: Arc<Caps>,
    outputs: mpsc::Sender<ServerOutput>,
    backoff: Backoff,
}

impl Servers {
    /// The servers in `store`, with their keys in `secrets`. Nothing
    /// connects before [`Servers::connect_all`].
    pub fn new(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        Self::with_backoff(store, secrets, caps, Backoff::default())
    }

    /// [`Servers::new`] with another reconnect timing, for tests.
    fn with_backoff(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
        backoff: Backoff,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        let (outputs, receiver) = mpsc::channel(waha_ws::OUTPUT_CAPACITY);
        let inner = Inner {
            store,
            secrets,
            caps,
            outputs,
            backoff,
        };
        (
            Self {
                inner: Arc::new(inner),
            },
            receiver,
        )
    }

    /// Adds a server.
    pub async fn add<P>(&self, _server: AddServer, _progress: P) -> Result<Server, AddServerError>
    where
        P: FnMut(ProbeStep, StepState) + Send + 'static,
    {
        let _ = (&self.inner.secrets, &self.inner.caps, &self.inner.outputs);
        let _ = (&self.inner.store, &self.inner.backoff);
        Err(ServersError::TaskFailed.into())
    }

    /// Changes a server.
    pub async fn update(
        &self,
        _id: ServerId,
        _patch: ServerPatch,
    ) -> Result<Server, UpdateServerError> {
        Err(UpdateServerError::UnknownServer)
    }

    /// Removes a server.
    pub async fn remove(&self, _id: ServerId) -> Result<(), ServersError> {
        Err(ServersError::TaskFailed)
    }

    /// Starts every server's socket.
    pub async fn connect_all(&self) -> Result<(), ServersError> {
        Err(ServersError::TaskFailed)
    }

    /// The server's connection now.
    pub fn state(&self, _id: ServerId) -> Option<ServerState> {
        None
    }
}

/// The row of a new server.
fn new_row(
    id: ServerId,
    _name: Option<String>,
    base: &url::BaseUrl,
    _scope: &KeyScope,
    _environment: Option<&waha_types::WahaEnvironment>,
) -> Server {
    Server {
        id,
        name: String::new(),
        base_url: base.as_str().to_owned(),
        engine: waha_types::Engine::Unknown,
        version: None,
        tier: waha_types::Tier::Unknown,
        worker_id: None,
        key_ref: None,
        key_scope: None,
        tls_mode: None,
        insecure_http: base.is_insecure_http(),
        ssh_profile_id: None,
        last_seen_at: None,
    }
}
