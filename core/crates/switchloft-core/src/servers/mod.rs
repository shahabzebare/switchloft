//! WAHA servers: add, edit, remove and connect (spec M1-14; Plan §4.9,
//! §6.2, §8).
//!
//! [`Servers::add`] probes a server step by step ([`ProbeStep`]), says what
//! went wrong ([`AddServerError`]), stores the API key in the keychain and
//! the server in the database, and starts its socket. After a restart,
//! [`Servers::connect_all`] starts every socket again, without a probe.
//!
//! **The key.** It arrives once, as a [`Secret`], and is stored in the
//! keychain only, under one of two names made from the server's id. The
//! database row, the errors and the log lines never hold it. The row says
//! which name holds the key for its URL, so a new URL and key take effect in
//! one write, and an app that quits or crashes never pairs a key with another
//! server's URL (`Inner::change`).
//!
//! **Key scope.** An admin key reaches every session, and its socket asks for
//! `session=*`. A key that gets 403 on `GET /api/sessions` is taken for a
//! session-scoped one: the user names the session, and the socket asks for
//! that one only ([`KeyScope`]). What WAHA really answers to a scoped key is
//! not documented (research sessions §10, item 14).
//!
//! **Staying up to date.** Every connect is followed by one resync of the
//! server's sessions, and events do the rest (spec M1-15, `sessions`). When
//! the computer wakes up, every socket opens again ([`crate::sleep`]).
//!
//! **What comes out.** The UI hears about every change as a [`UiEvent`], but
//! for one: that a server was removed is the result of [`Servers::remove`].
//! [`Servers::new`] returns the channel every socket's events and signals
//! arrive on, as [`ServerOutput`], for the rest of the core.
//! [`Servers::state`] gives one server's connection now.

mod probe;
mod pump;
#[cfg(test)]
mod tests;
mod url;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions as stored_sessions;
use switchloft_store::repo::settings;
use switchloft_store::{Store, StoreError};
use switchloft_sys::secrets::{KeyRef, KeychainErrorKind, Secret, SecretError, SecretStore};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinSet;
use tracing::Instrument;
use waha_api::{ClientConfig, ConfigError, SessionInfo, WahaClient};
use waha_types::{Engine, ServerId, SessionKey, Tier, WahaEnvironment};
use waha_ws::{ApiKey, Backoff, Scope, WsClient, WsConfig, WsError, WsHandle, WsOutput};

use crate::caps::{self, Caps, ServerFacts, SessionFacts, SettingsLearnedStore};
use crate::diagnostics::{ErrorRing, RestErrors};
use crate::events::{Changes, ServerView, UiEvent};
use crate::normalize::Normalizer;
use crate::sessions::{self, ActionLog, Call, CallRequest, SessionAction, StartedAction};
use crate::sleep::{self, Clock, SystemClock, Wakes};
use probe::{Probed, Progress, Target};
use pump::{Pump, States};
use url::BaseUrl;

pub use probe::{AddServerError, ProbeStep, StepState};
pub use waha_api::{ApiError, NetworkKind};
pub use waha_ws::DisconnectReason;

/// What the user filled in to add a server.
///
/// It has no `Debug`: a URL as typed can hold a password or a key.
pub struct AddServer {
    /// The caller's id for this call. It names the call in the log; pass it
    /// on with the progress to match both up.
    pub request_id: String,
    /// The server's name. The URL's host when missing or blank.
    pub name: Option<String>,
    /// The URL as typed.
    pub base_url: String,
    /// The API key, as typed or pasted: the spaces around it are dropped.
    pub api_key: Secret,
    /// The one session a scoped key reaches. Only used when the server says
    /// 403 to the list of sessions; a blank name counts as none.
    pub session_name: Option<String>,
}

impl AddServer {
    /// What the user filled in, with the key as plain text: the bridge gets it
    /// that way, and must not know [`Secret`] (spec M1-12, R9). The text is
    /// moved into one at once, not copied.
    pub fn new(
        request_id: String,
        name: Option<String>,
        base_url: String,
        api_key: String,
        session_name: Option<String>,
    ) -> Self {
        Self {
            request_id,
            name,
            base_url,
            api_key: Secret::new(api_key),
            session_name,
        }
    }
}

/// What to change about a server. A part that is `None` stays as it is. Like
/// [`AddServer`], it has no `Debug`.
#[derive(Default)]
pub struct ServerPatch {
    /// The new name. A blank one resets it to the URL's host.
    pub name: Option<String>,
    /// The new URL, as typed.
    pub base_url: Option<String>,
    /// The new API key, as typed or pasted, like [`AddServer::api_key`].
    pub api_key: Option<Secret>,
}

impl ServerPatch {
    /// A change with the new key as plain text, like [`AddServer::new`].
    pub fn new(name: Option<String>, base_url: Option<String>, api_key: Option<String>) -> Self {
        Self {
            name,
            base_url,
            api_key: api_key.map(Secret::new),
        }
    }
}

/// What a server's key reaches, as stored in `servers.key_scope`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyScope {
    /// Every session. Stored as `admin`.
    Admin,
    /// One session, by its name. Stored as `session:<name>`.
    Session(String),
}

/// How [`KeyScope`] is stored. Never change these: stored rows hold them.
const ADMIN_SCOPE: &str = "admin";
const SESSION_SCOPE_PREFIX: &str = "session:";

impl KeyScope {
    /// The stored text.
    pub fn to_text(&self) -> String {
        match self {
            Self::Admin => ADMIN_SCOPE.to_owned(),
            Self::Session(name) => format!("{SESSION_SCOPE_PREFIX}{name}"),
        }
    }

    /// The scope with this stored text, or `None` when this build doesn't
    /// know it.
    pub fn parse(text: &str) -> Option<Self> {
        if text == ADMIN_SCOPE {
            return Some(Self::Admin);
        }
        text.strip_prefix(SESSION_SCOPE_PREFIX)
            .filter(|name| !name.is_empty())
            .map(|name| Self::Session(name.to_owned()))
    }

    /// A stored row's scope.
    fn of(row: &Server) -> Option<Self> {
        row.key_scope.as_deref().and_then(Self::parse)
    }

    /// The session a scoped key reaches.
    fn session_name(&self) -> Option<&str> {
        match self {
            Self::Admin => None,
            Self::Session(name) => Some(name),
        }
    }

    /// What the socket asks for.
    fn socket_scope(&self) -> Scope {
        match self {
            Self::Admin => Scope::AllSessions,
            Self::Session(name) => Scope::Session(name.clone()),
        }
    }
}

/// How many resyncs [`Servers::resynced`] keeps for a receiver that is
/// behind. One that falls further behind hears that it lagged.
const RESYNCS: usize = 64;

/// `servers.tls_mode` for a server checked against the OS trust store, the
/// only mode so far (R9). #142 adds a custom CA and pinning.
const TLS_MODE_SYSTEM: &str = "system";

/// One server's connection, for status dots and banners.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerState {
    /// The socket is opening for the first time.
    Connecting,
    /// The socket is open.
    Connected,
    /// The socket dropped or didn't open. It keeps trying, with growing
    /// pauses.
    Reconnecting {
        /// Which try in a row comes next, from 1.
        attempt: u32,
        /// Why the last one failed, or why the socket dropped.
        reason: DisconnectReason,
    },
    /// The server refused the key for the socket: 401, or 403 when the key
    /// may not open it. It needs a new one ([`Servers::update`]). The socket
    /// keeps trying, in case the server changes its mind.
    AuthFailed,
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
///
/// A connect is passed on as soon as it is stored. The resync that follows it
/// may still be waiting for the server's answer then.
///
/// While a server's URL or key changes ([`Servers::update`]), two sockets are
/// open for a moment. An event both of them get comes twice, with the same
/// envelope id.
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
    /// A background task or the `progress` callback of [`Servers::add`]
    /// panicked, or the app is shutting down.
    #[error("a background task stopped early")]
    TaskFailed,
}

/// Why a key couldn't be read or stored, for the UI. Unlike [`SecretError`],
/// it never names the keychain entry: that stays in this process (Plan §4.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum KeyProblem {
    /// The encrypted secrets file needs the user's passphrase.
    #[error("the secrets file is locked and needs its passphrase")]
    Locked,
    /// The keychain is locked, or the user or the OS refused the app.
    #[error("the keychain is locked, or it refused the app")]
    AccessDenied,
    /// This computer has no keychain the app can use.
    #[error("there is no keychain on this computer")]
    NoKeychain,
    /// Anything else, such as a damaged secrets file.
    #[error("the keychain failed")]
    Failed,
}

impl From<&SecretError> for KeyProblem {
    fn from(error: &SecretError) -> Self {
        match error {
            // A wrong passphrase leaves the file locked.
            SecretError::Locked | SecretError::WrongPassphrase => Self::Locked,
            SecretError::Keychain {
                kind: KeychainErrorKind::AccessDenied,
                ..
            } => Self::AccessDenied,
            SecretError::Unavailable
            | SecretError::Keychain {
                kind: KeychainErrorKind::NoStore,
                ..
            } => Self::NoKeychain,
            _ => Self::Failed,
        }
    }
}

impl ServersError {
    /// What was wrong with the keychain, when that was the reason.
    pub fn key_problem(&self) -> Option<KeyProblem> {
        match self {
            Self::Secrets(error) => Some(error.into()),
            _ => None,
        }
    }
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

impl From<ServersError> for UpdateServerError {
    fn from(error: ServersError) -> Self {
        Self::Rejected(error.into())
    }
}

/// How long [`Servers::hold_links`] waits for the sockets.
const LINKS_WAIT: Duration = Duration::from_millis(50);

/// The servers' sockets, held still: until it is dropped, no server is
/// added, removed or given a new socket, and no key changes. A socket may
/// still reconnect on its own, with the same key, and a rename may still
/// store a new name, which changes no key. See [`Servers::hold_links`].
pub(crate) struct HeldLinks(tokio::sync::OwnedMutexGuard<Links>);

impl HeldLinks {
    /// What masks the API key of every server that has a socket, in names
    /// the user typed, which the diagnostics report may show (spec M5-05,
    /// R5). The keys themselves never leave their clients.
    pub(crate) fn key_masker(&self) -> KeyMasker {
        KeyMasker(self.0.values().map(|link| link.client.clone()).collect())
    }
}

/// Masks the servers' API keys in text: see [`HeldLinks::key_masker`].
pub(crate) struct KeyMasker(Vec<WahaClient>);

impl KeyMasker {
    /// `text` scrubbed, with every copy of each server's key as `***`: in
    /// any ASCII case and percent-encoded too (`WahaClient::mask_key`).
    pub(crate) fn mask(&self, text: &str) -> String {
        let scrubbed = waha_types::redact::scrub(text).into_owned();
        self.0
            .iter()
            .fold(scrubbed, |text, client| client.mask_key(&text))
    }
}

/// The servers the user added, with their keys and sockets.
///
/// Clones share everything. When the last one is dropped, every socket
/// stops.
#[derive(Clone)]
pub struct Servers {
    inner: Arc<Inner>,
}

/// The servers, without keeping them running: for what they themselves keep
/// running, such as ingest's fetches (spec M3-05, R9). A strong reference
/// there would keep every socket open after the app is gone.
#[derive(Clone)]
pub(crate) struct WeakServers(Weak<Inner>);

impl WeakServers {
    /// The servers, while they still run.
    pub(crate) fn upgrade(&self) -> Option<Servers> {
        self.0.upgrade().map(|inner| Servers { inner })
    }
}

struct Inner {
    store: Store,
    /// The same store, and the UI.
    changes: Changes,
    secrets: Arc<dyn SecretStore>,
    caps: Arc<Caps>,
    normalizer: Normalizer,
    outputs: mpsc::Sender<ServerOutput>,
    /// Hears each server whose sessions were resynced after a connect.
    resyncs: broadcast::Sender<ServerId>,
    /// Shared by the sleep watch and the OS's signal.
    wakes: Arc<Wakes>,
    /// Opens every socket again after a sleep (spec M1-15, R8). It starts with
    /// the first socket.
    sleep_watch: OnceLock<JoinSet<()>>,
    /// Reconnect timing for every socket.
    backoff: Backoff,
    states: Arc<States>,
    /// The running sockets. Whoever adds, moves or removes a server, or
    /// starts its socket, holds this lock while it does, so the row, the key
    /// and the socket change together. Never held while a server is probed.
    links: Arc<tokio::sync::Mutex<Links>>,
    /// Held by one [`Servers::update`] at a time, from before its probe until
    /// its change is stored, so the URL and key it stores are the ones it
    /// probed together. In an `Arc` because the task that stores the change
    /// takes the guard along: its caller may be gone by then.
    updates: Arc<tokio::sync::Mutex<()>>,
    /// The last action started on each session (spec M2-02, R9).
    started: ActionLog,
    /// The last errors of the REST clients and the sockets (spec M5-05, R3).
    errors: Arc<ErrorRing>,
    /// The REST clients' rate limit, for tests that send many requests:
    /// `None` keeps the client's default.
    #[cfg(test)]
    rest_rate: std::sync::Mutex<Option<waha_api::RateLimit>>,
}

type Links = HashMap<ServerId, Link>;

/// A socket that was started, with the channel it fills, and the REST client
/// for the same URL and key.
struct Connection {
    socket: WsHandle,
    outputs: mpsc::Receiver<WsOutput>,
    client: WahaClient,
    scope: KeyScope,
}

/// One server's running socket. Dropping it stops both parts.
struct Link {
    socket: WsHandle,
    /// The one task that empties the socket's channel ([`Pump`]).
    pump: JoinSet<()>,
    /// Where that task takes the lifecycle requests for the server's sessions
    /// (spec M2-02).
    calls: mpsc::Sender<CallRequest>,
    /// The REST client for the socket's URL and key, which that task uses
    /// too.
    client: WahaClient,
}

impl Link {
    /// Stops the socket, and waits until nothing of it runs any more.
    async fn stop(self) {
        let Self {
            socket, mut pump, ..
        } = self;
        socket.shutdown().await;
        // Aborted, not just joined: it may be waiting for room in a channel
        // that nobody reads.
        pump.shutdown().await;
    }
}

impl Servers {
    /// The servers in `store`, with their keys in `secrets`. Nothing
    /// connects before [`Servers::connect_all`].
    ///
    /// The second value is what every socket sends, in order per server.
    /// Keep reading it: a full channel holds the sockets up, and with them
    /// the session list. Once it is dropped, the sockets stay connected, the
    /// sessions stay up to date, and the other events are lost.
    ///
    /// `events` hears about every change to a server or session, but for one:
    /// no event says that a server was removed, only that its sessions are
    /// gone. Whoever calls [`Servers::remove`] learns it from the result. Keep
    /// reading this channel too. `normalizer` learns the two ids of each
    /// account. `caps` learns what each server runs, and forgets a server when
    /// it is removed.
    pub fn new(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
        normalizer: Normalizer,
        events: mpsc::Sender<UiEvent>,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        Self::with_clock(
            store,
            secrets,
            caps,
            normalizer,
            events,
            Arc::new(SystemClock),
        )
    }

    /// [`Servers::new`] with another clock, for tests that make the computer
    /// sleep.
    pub fn with_clock(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
        normalizer: Normalizer,
        events: mpsc::Sender<UiEvent>,
        clock: Arc<dyn Clock>,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        let changes = Changes::new(store, events);
        let backoff = Backoff::default();
        Self::build(changes, secrets, caps, normalizer, clock, backoff)
    }

    /// [`Servers::new`] that writes and tells through `changes`, so the events
    /// of its sessions keep their place among those of the other writers that
    /// share it (see [`Changes`]).
    pub(crate) fn sharing(
        changes: Changes,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
        normalizer: Normalizer,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        let clock = Arc::new(SystemClock);
        Self::build(
            changes,
            secrets,
            caps,
            normalizer,
            clock,
            Backoff::default(),
        )
    }

    /// [`Servers::sharing`] with another clock and reconnect timing. Tests
    /// pass a timing the socket client refuses, to make `Connect` fail.
    fn build(
        changes: Changes,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
        normalizer: Normalizer,
        clock: Arc<dyn Clock>,
        backoff: Backoff,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        let (outputs, receiver) = mpsc::channel(waha_ws::OUTPUT_CAPACITY);
        let (resyncs, _) = broadcast::channel(RESYNCS);
        let inner = Arc::new(Inner {
            store: changes.store.clone(),
            changes,
            secrets,
            caps,
            normalizer,
            outputs,
            resyncs,
            wakes: Arc::new(Wakes::new(clock)),
            sleep_watch: OnceLock::new(),
            backoff,
            states: Arc::default(),
            links: Arc::default(),
            updates: Arc::default(),
            started: ActionLog::default(),
            errors: Arc::default(),
            #[cfg(test)]
            rest_rate: std::sync::Mutex::default(),
        });
        (Self { inner }, receiver)
    }

    /// Lets the REST clients of the servers connected from now on send as
    /// many requests as they like, for tests that send many: `waha-api`'s
    /// default is 5 a second per session.
    #[cfg(test)]
    pub(crate) fn unlimited_rest(&self) {
        let lots = std::num::NonZeroU32::new(100_000).unwrap_or(std::num::NonZeroU32::MIN);
        *self
            .inner
            .rest_rate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(waha_api::RateLimit::new(lots, lots));
    }

    /// Adds a server: probes it, stores its key and row, and starts its
    /// socket (R1). `progress` hears about every [`ProbeStep`], in order.
    ///
    /// It returns once the socket was started, not once it is open: see
    /// [`Servers::state`]. A server whose key reaches one session only needs
    /// [`AddServer::session_name`].
    ///
    /// Until the probe has passed, nothing is stored, and dropping the
    /// future stops the call. From then on it runs to the end even if
    /// nobody waits for it.
    ///
    /// # Errors
    ///
    /// [`AddServerError`]. Whatever was stored before the failure is removed
    /// again (R5). A panic in `progress` is a failure too.
    pub async fn add<P>(&self, server: AddServer, progress: P) -> Result<Server, AddServerError>
    where
        P: FnMut(ProbeStep, StepState) + Send + 'static,
    {
        let span = tracing::info_span!("add_server", request_id = %server.request_id);
        self.probe_and_add(server, Progress(progress))
            .instrument(span)
            .await
    }

    async fn probe_and_add<P>(
        &self,
        server: AddServer,
        mut progress: Progress<P>,
    ) -> Result<Server, AddServerError>
    where
        P: FnMut(ProbeStep, StepState) + Send + 'static,
    {
        let AddServer {
            request_id: _,
            name,
            base_url,
            api_key,
            session_name,
        } = server;
        let api_key = trimmed_key(&api_key);
        let target = progress
            .step(ProbeStep::Normalize, async {
                let base = BaseUrl::normalize(&base_url).map_err(AddServerError::InvalidUrl)?;
                Target::new(base, &api_key)
            })
            .await?;
        let session_name = session_name.as_deref().and_then(not_blank);
        let Probed {
            environment,
            scope,
            sessions,
        } = probe::run(&target, session_name, &mut progress).await?;

        let id = ServerId::new();
        let row = new_row(
            id,
            name.as_deref(),
            &target.base,
            &scope,
            environment.as_ref(),
        );
        let inner = Arc::clone(&self.inner);
        let row = detached(async move {
            inner
                .save_and_connect(row, sessions, &scope, api_key, progress)
                .await
        })
        .await??;
        tracing::info!(server = %row.id, "server added");
        Ok(row)
    }

    /// Changes a server's name, URL or key (R6), and returns its new row.
    ///
    /// A new name alone is stored right away. A new URL or key is probed
    /// first, like a new server, and only then replaces the old one; the
    /// socket then starts over with it. A scoped key is checked against the
    /// session the server already has. The cached sessions and chats stay:
    /// the resync after the connect brings them up to date.
    ///
    /// Until the probe has passed, nothing changes, and dropping the future
    /// stops the call. From then on it runs to the end even if nobody waits
    /// for it, and the next change of a URL or key waits until it is done.
    ///
    /// # Errors
    ///
    /// [`UpdateServerError`]. Nothing has changed then, not even the name.
    pub async fn update(
        &self,
        id: ServerId,
        patch: ServerPatch,
    ) -> Result<Server, UpdateServerError> {
        self.probe_and_change(id, patch)
            .instrument(tracing::info_span!("update_server", server = %id))
            .await
    }

    async fn probe_and_change(
        &self,
        id: ServerId,
        patch: ServerPatch,
    ) -> Result<Server, UpdateServerError> {
        let ServerPatch {
            name,
            base_url,
            api_key,
        } = patch;
        let inner = &self.inner;
        if base_url.is_none() && api_key.is_none() {
            return inner.rename(id, name).await;
        }
        let one_at_a_time = Arc::clone(&inner.updates).lock_owned().await;
        let current = inner
            .row(id)
            .await?
            .ok_or(UpdateServerError::UnknownServer)?;
        let normalize = |url: &str| BaseUrl::normalize(url).map_err(AddServerError::InvalidUrl);
        let moved_to = base_url
            .map(|typed| normalize(&typed))
            .transpose()?
            .filter(|base| base.as_str() != current.base_url);
        if moved_to.is_none() && api_key.is_none() {
            return inner.rename(id, name).await;
        }
        let base = match moved_to {
            Some(base) => base,
            None => normalize(&current.base_url)?,
        };
        let is_new_key = api_key.is_some();
        let key = match api_key {
            Some(key) => trimmed_key(&key),
            None => inner
                .read_key(&current)
                .await
                .map_err(ServersError::from)?
                .ok_or(UpdateServerError::KeyMissing)?,
        };
        let target = Target::new(base, &key)?;
        let scope = KeyScope::of(&current);
        let session_name = scope.as_ref().and_then(KeyScope::session_name);
        let probed = probe::run(&target, session_name, &mut Progress(|_, _| {})).await?;

        let change = RowChange {
            name,
            base: target.base,
            scope: probed.scope,
            environment: probed.environment,
        };
        let inner = Arc::clone(inner);
        detached(async move {
            let _one_at_a_time = one_at_a_time;
            inner.change(id, change, key, is_new_key).await
        })
        .await?
    }

    /// Removes a server: stops its socket, then deletes its key, what caps
    /// learned about it, and its row, which takes everything cached for it
    /// along (R7). Removing a server that isn't there does nothing.
    ///
    /// The UI hears [`UiEvent::SessionRemoved`] for each of its sessions (spec
    /// M1-15, R9), possibly after this has returned: a slow UI doesn't hold it
    /// up. No event says that the server itself is gone. The caller knows it
    /// from the result, and drops a [`UiEvent::ServerChanged`] that was still
    /// on its way.
    ///
    /// Once started it runs to the end, even if nobody waits for it.
    ///
    /// # Errors
    ///
    /// [`ServersError`] when the keychain or the database fails. The server
    /// is then still listed, without a connection, and the call can be
    /// tried again.
    pub async fn remove(&self, id: ServerId) -> Result<(), ServersError> {
        let inner = Arc::clone(&self.inner);
        detached(async move { inner.remove(id).await }).await?
    }

    /// Brings back what was learned about each server, for a start of the app.
    /// [`Servers::connect_all`] does it too, but one server after the other,
    /// and the keychain can make each of them wait for the user.
    pub(crate) async fn load_caps(&self) {
        let inner = &self.inner;
        match inner.store.read(servers::list).await {
            Ok(rows) => {
                for row in rows {
                    load_caps(&inner.caps, &inner.store, &row).await;
                }
            }
            Err(error) => tracing::warn!(%error, "the servers were not read"),
        }
    }

    /// Starts the socket of every server, with its stored key and without a
    /// probe (R8). One that already has a socket reconnects at once.
    ///
    /// Call it at startup, and after the keychain was unlocked. It returns
    /// once the sockets were started. A server whose key can't be read
    /// doesn't stop the others: see [`ServerState::KeyMissing`] and
    /// [`ServerState::KeyUnavailable`].
    ///
    /// # Errors
    ///
    /// [`ServersError`] when the servers can't be read from the database.
    pub async fn connect_all(&self) -> Result<(), ServersError> {
        let inner = &self.inner;
        let mut links = inner.links.lock().await;
        let mut stuck = Vec::new();
        for row in inner.store.read(servers::list).await? {
            let id = row.id;
            match links.get(&id) {
                Some(link) => link.socket.reconnect_now(),
                None => {
                    if inner.connect(&mut links, row).await {
                        stuck.push(id);
                    }
                }
            }
        }
        // Not while it is locked: the UI can be slow.
        drop(links);
        for id in stuck {
            inner.states.tell(&inner.changes, id).await;
        }
        Ok(())
    }

    /// Opens every socket again: the computer woke up (spec M1-15, R8). For
    /// the OS's own signal, which comes sooner than the timer that does the
    /// same. One wake-up counts once, also when the timer was first or the OS
    /// says it twice (spec M1-15b, R4).
    pub async fn on_system_resume(&self) {
        let Inner { wakes, links, .. } = &*self.inner;
        let at = wakes.now();
        let links = links.lock().await;
        // Nothing waits from here on. Otherwise a caller that gives up could
        // leave a wake-up that counts as handled, and the old sockets.
        if wakes.resume(at) {
            reconnect_every(&links);
        }
    }

    /// Every server, oldest first, with its connection and the number of its
    /// sessions now.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn list(&self) -> Result<Vec<ServerView>, StoreError> {
        let rows = self.inner.store.read(|conn| {
            let rows = servers::list(conn)?.into_iter();
            rows.map(|row| {
                let count = stored_sessions::count_by_server(conn, row.id)?;
                Ok((row, count))
            })
            .collect::<Result<Vec<_>, StoreError>>()
        });
        let views = rows.await?.into_iter();
        Ok(views
            .map(|(server, session_count)| self.view_with(server, session_count))
            .collect())
    }

    /// A stored server, as [`Servers::add`] and [`Servers::update`] return it,
    /// with its connection and the number of its sessions now.
    ///
    /// A number that can't be read is 0, and the log says so. What the caller
    /// asked for is done by then, so it is no reason to report a failure.
    pub async fn view(&self, server: Server) -> ServerView {
        let id = server.id;
        let count = self
            .inner
            .store
            .read(move |conn| stored_sessions::count_by_server(conn, id))
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(server = %id, %error, "the sessions were not counted");
                0
            });
        self.view_with(server, count)
    }

    fn view_with(&self, server: Server, session_count: u32) -> ServerView {
        ServerView {
            state: self.state(server.id),
            server,
            session_count,
        }
    }

    /// The server's connection now. `None` for a server that nothing has
    /// tried to connect in this run, and for one whose removal didn't
    /// finish.
    pub fn state(&self, id: ServerId) -> Option<ServerState> {
        self.inner.states.map().get(&id).cloned()
    }

    /// The last action started on the session in this run (spec M2-02, R9).
    pub fn started_action(&self, session: &SessionKey) -> Option<StartedAction> {
        self.inner.started.last(session)
    }

    /// Hears the id of each server whose sessions were resynced after a
    /// connect, once the list is stored (spec M3-06, R4): also when the
    /// request failed, and the stored sessions are as they were. Subscribe
    /// before [`Servers::connect_all`].
    pub(crate) fn resynced(&self) -> broadcast::Receiver<ServerId> {
        self.inner.resyncs.subscribe()
    }

    /// The last errors of every server's REST client and socket (spec
    /// M5-05, R3).
    pub fn errors(&self) -> &ErrorRing {
        &self.inner.errors
    }

    /// The capability registry.
    pub(crate) fn caps(&self) -> &Caps {
        &self.inner.caps
    }

    /// The servers, without keeping them running.
    pub(crate) fn downgrade(&self) -> WeakServers {
        WeakServers(Arc::downgrade(&self.inner))
    }

    /// The servers' sockets held still, for the diagnostics report to read
    /// the names and take the keys of one moment (spec M5-05, R5).
    ///
    /// It waits at most [`LINKS_WAIT`]: long enough for the moment a media
    /// download or a sync step holds them to find its client, never as long
    /// as a keychain call that asks the user, which whoever changes the
    /// sockets may hold them across. `None` then, and the report hides
    /// every name. Dropping the future stops the wait.
    pub(crate) async fn hold_links(&self) -> Option<HeldLinks> {
        let links = Arc::clone(&self.inner.links);
        tokio::time::timeout(LINKS_WAIT, links.lock_owned())
            .await
            .ok()
            .map(HeldLinks)
    }

    /// The servers' sockets held still, however long that takes, for tests.
    #[cfg(test)]
    pub(crate) async fn hold_links_now(&self) -> HeldLinks {
        HeldLinks(Arc::clone(&self.inner.links).lock_owned().await)
    }

    /// What its sessions write and tell through.
    #[cfg(test)]
    pub(crate) fn changes(&self) -> &Changes {
        &self.inner.changes
    }

    /// The normalizer it hands the account's ids to.
    #[cfg(test)]
    pub(crate) fn normalizer(&self) -> &Normalizer {
        &self.inner.normalizer
    }

    /// The REST client of the server's socket, with its URL and key. `None`
    /// when the server has no socket.
    pub(crate) async fn client(&self, server: ServerId) -> Option<WahaClient> {
        let links = self.inner.links.lock().await;
        links.get(&server).map(|link| link.client.clone())
    }

    /// What the session's server runs, and what the session's config says,
    /// for [`Caps::can`]. `None` when the server or the session isn't
    /// stored.
    pub(crate) async fn facts(
        &self,
        session: SessionKey,
    ) -> Result<Option<(ServerFacts, SessionFacts)>, StoreError> {
        let reading = self.inner.store.read(move |conn| {
            let server = servers::get(conn, session.server)?;
            let session = stored_sessions::get(conn, &session)?;
            Ok(server.zip(session).map(|(server, session)| {
                let config = session.config_json.as_deref();
                (
                    ServerFacts::of(&server),
                    SessionFacts::from_config_json(config),
                )
            }))
        });
        reading.await
    }

    /// Sends `call`, the request for `action`, for `session` through the task
    /// behind its server's socket, and waits until its answer is stored.
    ///
    /// `action` is recorded as started once that task has the request, and
    /// only then (spec M2-02, R9): an action that was never sent didn't
    /// start.
    ///
    /// `None` when the server has no socket, and nothing was sent or
    /// recorded. Also `None` when the task stopped before the answer: a
    /// server that was changed or removed in the meantime.
    pub(crate) async fn call(
        &self,
        session: &SessionKey,
        action: SessionAction,
        call: Call,
    ) -> Option<Result<(), ApiError>> {
        let calls = {
            let links = self.inner.links.lock().await;
            links.get(&session.server)?.calls.clone()
        };
        // Room in the task's queue first. Handing the request over can't fail
        // then, so the action is recorded only when it is handed over, and
        // before the task can send it.
        let permit = calls.reserve().await.ok()?;
        self.inner.started.record(session, action);
        tracing::info!(server = %session.server, ?call, "a session action starts");
        let (reply, outcome) = oneshot::channel();
        let name = session.name.clone();
        permit.send(CallRequest { name, call, reply });
        outcome.await.ok()
    }
}

impl Inner {
    /// `SaveKey` and `Connect` of a new server. After a failure nothing of it
    /// stays (R5).
    async fn save_and_connect<P>(
        &self,
        row: Server,
        sessions: Vec<SessionInfo>,
        scope: &KeyScope,
        key: Secret,
        mut progress: Progress<P>,
    ) -> Result<Server, AddServerError>
    where
        P: FnMut(ProbeStep, StepState),
    {
        let mut links = self.links.lock().await;
        let added = async {
            let (key, news) = progress
                .step(ProbeStep::SaveKey, self.save(&row, sessions, key))
                .await?;
            let connection = progress
                .step(ProbeStep::Connect, async {
                    Ok(self.open(row.id, &row.base_url, scope, &key)?)
                })
                .await?;
            Ok((connection, news))
        }
        .await;
        match added {
            Ok((connection, news)) => {
                self.link(&mut links, row.clone(), connection, news).await;
                Ok(row)
            }
            // Before anything is stored.
            Err(AddServerError::AlreadyAdded) => Err(AddServerError::AlreadyAdded),
            Err(error) => {
                self.undo_add(&mut links, row.id).await;
                Err(error)
            }
        }
    }

    /// Stores a new server's key, then its row and sessions. Gives the key
    /// back for the socket, with what the UI hears about the sessions once the
    /// server is really there. After a failure [`Inner::undo_add`] has to clean
    /// up.
    async fn save(
        &self,
        row: &Server,
        listed: Vec<SessionInfo>,
        key: Secret,
    ) -> Result<(Secret, Vec<UiEvent>), AddServerError> {
        self.check_not_taken(row.id, &row.base_url, row.key_scope.as_deref())
            .await?;
        let key = self.put_key(KeyRef::for_server(&row.id), key).await?;
        let row = row.clone();
        let now_ms = sleep::unix_ms(self.wakes.now());
        let news = self
            .store
            .write(move |conn| {
                servers::insert(conn, &row)?;
                sessions::reconcile(conn, row.id, listed, false, now_ms)
            })
            .await
            .map_err(ServersError::from)?;
        Ok((key, news))
    }

    /// Removes what a failed add may have left (R5). It tries every part
    /// whatever failed: an error can come after the work was done.
    async fn undo_add(&self, links: &mut Links, id: ServerId) {
        self.unlink(links, id).await;
        if let Err(error) = self.delete_key(KeyRef::for_server(&id)).await {
            tracing::warn!(server = %id, %error, "a failed add may have left its key behind");
        }
        let deleted = self
            .store
            .write(move |conn| servers::delete(conn, id))
            .await;
        if let Err(error) = deleted {
            tracing::warn!(server = %id, %error, "a failed add may have left its row behind");
        }
    }

    /// Fails with [`AddServerError::AlreadyAdded`] when a server other than
    /// `id` has this URL and key scope (R2). The answer holds while `links`
    /// is locked.
    async fn check_not_taken(
        &self,
        id: ServerId,
        base_url: &str,
        key_scope: Option<&str>,
    ) -> Result<(), AddServerError> {
        let rows = self
            .store
            .read(servers::list)
            .await
            .map_err(ServersError::from)?;
        let is_taken = rows.iter().any(|row| {
            row.id != id && row.base_url == base_url && row.key_scope.as_deref() == key_scope
        });
        if is_taken {
            return Err(AddServerError::AlreadyAdded);
        }
        Ok(())
    }

    /// The server's row, if it is still there.
    async fn row(&self, id: ServerId) -> Result<Option<Server>, ServersError> {
        Ok(self.store.read(move |conn| servers::get(conn, id)).await?)
    }

    /// Stores a new name, or nothing when it is `None`. The UI hears about it
    /// even if the caller stops waiting.
    async fn rename(
        self: &Arc<Self>,
        id: ServerId,
        name: Option<String>,
    ) -> Result<Server, UpdateServerError> {
        let inner = Arc::clone(self);
        let renaming = async move {
            let renamed = inner
                .store
                .write(move |conn| {
                    let Some(mut row) = servers::get(conn, id)? else {
                        return Ok(None);
                    };
                    if let Some(name) = name {
                        row.name = match (not_blank(&name), BaseUrl::normalize(&row.base_url)) {
                            (Some(name), _) => name.to_owned(),
                            (None, Ok(base)) => base.host().to_owned(),
                            (None, Err(_)) => row.name,
                        };
                        servers::update(conn, &row)?;
                    }
                    Ok(Some(row))
                })
                .await;
            inner.states.tell(&inner.changes, id).await;
            renamed
        };
        detached(renaming)
            .await?
            .map_err(ServersError::from)?
            .ok_or(UpdateServerError::UnknownServer)
    }

    /// Stores a URL or key that passed the probe, and moves the socket over.
    ///
    /// The row names the keychain entry that holds the key for its URL, so
    /// writing the row switches both at once:
    ///
    /// 1. A new key is stored under the name the row doesn't use.
    /// 2. The row gets the new URL, the new key's name and the rest, in one
    ///    write.
    /// 3. The key that the row doesn't name is deleted: the old one, or the
    ///    new one when a step failed.
    ///
    /// So if the app quits or crashes at any point, the next start finds the
    /// old URL with the old key or the new URL with the new key. It can also
    /// leave one key that no row names; the next change of the key replaces
    /// it, and a remove deletes it.
    ///
    /// A power cut is different: with `synchronous=NORMAL`, SQLite can lose
    /// the last commits. Losing one change leaves the old URL without a key
    /// ([`ServerState::KeyMissing`]). Only losing two changes of the key in a
    /// row could pair the old URL with the newest key.
    ///
    /// The new socket is started before all this, because that can fail too.
    /// The old one runs until the change is stored.
    async fn change(
        &self,
        id: ServerId,
        change: RowChange,
        key: Secret,
        is_new_key: bool,
    ) -> Result<Server, UpdateServerError> {
        let mut links = self.links.lock().await;
        let base_url = change.base.as_str();
        self.check_not_taken(id, base_url, Some(&change.scope.to_text()))
            .await?;
        let connection = self.open(id, base_url, &change.scope, &key)?;
        let stored = self
            .store_change(id, change, is_new_key.then_some(key))
            .await;
        if let Ok(row) = &stored {
            if let Some(old) = links.remove(&id) {
                old.stop().await;
            }
            self.link(&mut links, row.clone(), connection, Vec::new())
                .await;
            tracing::info!(server = %id, "server changed");
        }
        if is_new_key {
            self.delete_unused_key(id).await;
        }
        stored
    }

    /// Steps 1 and 2 of [`Inner::change`].
    async fn store_change(
        &self,
        id: ServerId,
        change: RowChange,
        new_key: Option<Secret>,
    ) -> Result<Server, UpdateServerError> {
        let mut new_ref = None;
        if let Some(key) = new_key {
            let current = self
                .row(id)
                .await?
                .ok_or(UpdateServerError::UnknownServer)?;
            let key_ref = unused_key_ref(&current);
            self.put_key(key_ref.clone(), key).await?;
            new_ref = Some(key_ref.to_string());
        }
        self.store
            .write(move |conn| {
                let Some(row) = servers::get(conn, id)? else {
                    return Ok(None);
                };
                let mut row = change.apply_to(row);
                row.key_ref = new_ref.or(row.key_ref);
                servers::update(conn, &row)?;
                Ok(Some(row))
            })
            .await
            .map_err(ServersError::from)?
            // Removed while it was probed.
            .ok_or(UpdateServerError::UnknownServer)
    }

    /// Deletes the key that the server's row doesn't name, if there is one.
    /// It goes by the row as it is, so the key in use stays whatever failed
    /// before.
    async fn delete_unused_key(&self, id: ServerId) {
        let deleted = match self.row(id).await {
            Ok(Some(row)) => self.delete_key(unused_key_ref(&row)).await,
            // A remove deletes both.
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        };
        if let Err(error) = deleted {
            tracing::warn!(server = %id, %error, "an unused key may be left in the keychain");
        }
    }

    /// See [`Servers::remove`]. The row goes last: while it is there, the
    /// user can try again, and whatever is left can still be found.
    async fn remove(&self, id: ServerId) -> Result<(), ServersError> {
        let mut links = self.links.lock().await;
        self.unlink(&mut links, id).await;
        // A crash during a change can have left a second one.
        for key_ref in KeyRef::all_for_server(&id) {
            self.delete_key(key_ref).await?;
        }
        self.caps.forget(id).await;
        let gone = self
            .store
            .write(move |conn| {
                // The cascade deletes them, and says nothing.
                let sessions = stored_sessions::keys_by_server(conn, id)?;
                settings::delete(conn, &caps::learned_settings_key(id))?;
                settings::delete(conn, &sessions::empty_list_key(id))?;
                servers::delete(conn, id)?;
                Ok(sessions)
            })
            .await?;
        // Nothing here waits for the UI, because `links` is locked.
        let removed = |session| UiEvent::SessionRemoved { session };
        self.changes
            .tell_after(gone.into_iter().map(removed).collect());
        tracing::info!(server = %id, "server removed");
        Ok(())
    }

    /// Starts one stored server's socket, or sets the state that says why it
    /// can't. It has no error to return: one server never stops the others.
    /// Returns whether the UI has to be told about a new state. A socket does
    /// that itself.
    async fn connect(&self, links: &mut Links, row: Server) -> bool {
        match self.open_stored(&row).await {
            Ok(connection) => {
                self.link(links, row, connection, Vec::new()).await;
                false
            }
            Err(state) => {
                // Its sessions and chats are still there to be shown.
                load_caps(&self.caps, &self.store, &row).await;
                self.states.set(row.id, state)
            }
        }
    }

    /// Opens the connection a stored row describes, or says why it can't.
    async fn open_stored(&self, row: &Server) -> Result<Connection, ServerState> {
        let id = row.id;
        let Some(scope) = KeyScope::of(row) else {
            tracing::warn!(server = %id, "the stored key scope is unknown");
            return Err(ServerState::Unusable);
        };
        let key = match self.read_key(row).await {
            Ok(Some(key)) => key,
            Ok(None) => {
                tracing::warn!(server = %id, "the keychain has no key for this server");
                return Err(ServerState::KeyMissing);
            }
            Err(error) => {
                tracing::warn!(server = %id, %error, "the key can't be read");
                return Err(ServerState::KeyUnavailable(error));
            }
        };
        self.open(id, &row.base_url, &scope, &key).map_err(|error| {
            tracing::warn!(server = %id, %error, "the socket can't be started");
            ServerState::Unusable
        })
    }

    /// Starts a socket. It dials in the background, and what it sends waits
    /// in its channel until [`Inner::link`].
    fn open(
        &self,
        id: ServerId,
        base_url: &str,
        scope: &KeyScope,
        key: &Secret,
    ) -> Result<Connection, ServersError> {
        let base = BaseUrl::normalize(base_url)
            .map_err(|reason| ServersError::HttpClient(ConfigError::BaseUrl(reason)))?;
        let mut rest = ClientConfig::new(base.url().clone());
        rest.api_key = Some(waha_api::ApiKey::new(key.expose()));
        let errors = RestErrors::new(Arc::clone(&self.errors), id, self.wakes.clock());
        rest.observer = Some(Arc::new(errors));
        #[cfg(test)]
        if let Some(rate) = *self
            .rest_rate
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
        {
            rest.session_rate = rate;
            rest.server_rate = rate;
        }
        let client = WahaClient::new(rest).map_err(ServersError::HttpClient)?;
        let key = ApiKey::new(key.expose());
        let mut config = WsConfig::new(id, base_url, key, scope.socket_scope());
        config.backoff = self.backoff;
        let (socket, outputs) = WsClient::spawn(config)?;
        Ok(Connection {
            socket,
            outputs,
            client,
            scope: scope.clone(),
        })
    }

    /// Makes `connection` the server's running one. The UI hears about the
    /// server, then `news`. Whatever ran before has stopped: from here on only
    /// the new [`Pump`] changes what the row says the server runs, and hands
    /// that to `caps`.
    async fn link(
        &self,
        links: &mut Links,
        row: Server,
        connection: Connection,
        news: Vec<UiEvent>,
    ) {
        let Connection {
            socket,
            outputs,
            client,
            scope,
        } = connection;
        let id = row.id;
        load_caps(&self.caps, &self.store, &row).await;
        // What the old key may not do says nothing about this one (spec M2-02,
        // R6). The old socket's task has stopped, so it can't add to it.
        self.caps.clear_forbidden(id);
        self.states.set(id, ServerState::Connecting);
        let pump = Pump::new(self, &row, scope, client.clone());
        let calls = pump.calls();
        let mut pump_task = JoinSet::new();
        pump_task.spawn(pump.run(outputs, news));
        links.insert(
            id,
            Link {
                socket,
                pump: pump_task,
                calls,
                client,
            },
        );
        self.sleep_watch.get_or_init(|| self.watch_sleep());
    }

    /// Starts the task that opens every socket again after a sleep. It ends
    /// with the last [`Servers`].
    fn watch_sleep(&self) -> JoinSet<()> {
        let (wakes, links) = (Arc::clone(&self.wakes), Arc::downgrade(&self.links));
        let mut task = JoinSet::new();
        task.spawn(sleep::watch(wakes, move || {
            let links = links.upgrade();
            async move {
                if let Some(links) = links {
                    tracing::info!("the computer was asleep: every socket opens again");
                    reconnect_every(&*links.lock().await);
                }
            }
        }));
        task
    }

    /// Stops the server's socket, if it has one, and forgets its state.
    async fn unlink(&self, links: &mut Links, id: ServerId) {
        if let Some(link) = links.remove(&id) {
            link.stop().await;
        }
        self.states.map().remove(&id);
    }

    /// Stores a key, and gives it back.
    async fn put_key(&self, key_ref: KeyRef, key: Secret) -> Result<Secret, ServersError> {
        let stored = self.with_secrets(key_ref, move |secrets, key_ref| {
            secrets.put(key_ref, &key)?;
            Ok(key)
        });
        Ok(stored.await?)
    }

    /// The key for the row's URL. `None` when the row names no key this build
    /// knows, too: another one could belong to another URL.
    async fn read_key(&self, row: &Server) -> Result<Option<Secret>, SecretError> {
        let Some(key_ref) = used_key_ref(row) else {
            return Ok(None);
        };
        self.with_secrets(key_ref, |secrets, key_ref| secrets.get(key_ref))
            .await
    }

    async fn delete_key(&self, key_ref: KeyRef) -> Result<(), ServersError> {
        let deleted = self.with_secrets(key_ref, |secrets, key_ref| secrets.delete(key_ref));
        Ok(deleted.await?)
    }

    /// Runs a keychain call for one entry on a blocking thread. It has no
    /// timeout: the OS may be asking the user for access. A panic in the call
    /// is an error of that entry like any other.
    async fn with_secrets<T: Send + 'static>(
        &self,
        key_ref: KeyRef,
        op: impl FnOnce(&dyn SecretStore, &KeyRef) -> Result<T, SecretError> + Send + 'static,
    ) -> Result<T, SecretError> {
        let secrets = Arc::clone(&self.secrets);
        let entry = key_ref.clone();
        tokio::task::spawn_blocking(move || op(&*secrets, &entry))
            .await
            .unwrap_or_else(|error| {
                if error.is_panic() {
                    // Without what it said: that could hold the key.
                    tracing::error!(%key_ref, "a keychain call panicked");
                }
                Err(SecretError::Keychain {
                    key_ref,
                    kind: KeychainErrorKind::Other,
                })
            })
    }
}

/// Runs `work` in a task of its own, so it finishes even if the caller stops
/// waiting: a key stored without its server could never be found again.
///
/// The task is outside the caller's span. The sockets it starts run for as
/// long as the app does, and their log lines must not name the call that
/// happened to start them.
async fn detached<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
) -> Result<T, ServersError> {
    tokio::spawn(work)
        .await
        .map_err(|_| ServersError::TaskFailed)
}

/// Opens every socket again, now.
fn reconnect_every(links: &Links) {
    for link in links.values() {
        link.socket.reconnect_now();
    }
}

/// Tells `caps` what a server runs, which brings back what was learned about
/// it. Call it when the row says something new, and for one server never at
/// the same time as another call: `caps` goes by the last one.
async fn load_caps(caps: &Caps, store: &Store, row: &Server) {
    let facts = ServerFacts::of(row);
    let learned = SettingsLearnedStore::new(store.clone());
    if let Err(error) = caps.load(&learned, &facts).await {
        tracing::warn!(server = %row.id, %error, "what was learned about the server was not read");
    }
}

/// `text` without the spaces around it, or `None` when nothing is left.
fn not_blank(text: &str) -> Option<&str> {
    Some(text.trim()).filter(|text| !text.is_empty())
}

/// A typed key without the spaces and line breaks around it. The probe alone
/// wouldn't notice them, because a header value loses them on the way; the
/// socket's URL keeps them, and WAHA would answer 401 there.
fn trimmed_key(typed: &Secret) -> Secret {
    Secret::new(typed.expose().trim().to_owned())
}

/// The name of the key that belongs to the row's URL, or `None` when the row
/// names none this build knows.
fn used_key_ref(row: &Server) -> Option<KeyRef> {
    KeyRef::all_for_server(&row.id)
        .into_iter()
        .find(|key_ref| row.key_ref.as_deref() == Some(key_ref.as_str()))
}

/// The name to store a new key under: one the row doesn't use.
fn unused_key_ref(row: &Server) -> KeyRef {
    let [first, second] = KeyRef::all_for_server(&row.id);
    if row.key_ref.as_deref() == Some(first.as_str()) {
        second
    } else {
        first
    }
}

/// A new URL or key for a stored server, after its probe (R6).
struct RowChange {
    name: Option<String>,
    base: BaseUrl,
    scope: KeyScope,
    environment: Option<WahaEnvironment>,
}

impl RowChange {
    /// `row` with the change made.
    fn apply_to(&self, mut row: Server) -> Server {
        if let Some(name) = &self.name {
            row.name = not_blank(name).unwrap_or(self.base.host()).to_owned();
        }
        // Without an answer, what is known stays, unless the address
        // changed: it may be another server.
        if self.environment.is_some() || row.base_url != self.base.as_str() {
            set_environment(&mut row, self.environment.as_ref());
        }
        row.base_url = self.base.as_str().to_owned();
        row.insecure_http = self.base.is_insecure_http();
        row.key_scope = Some(self.scope.to_text());
        row
    }
}

/// The row of a new server (R9).
fn new_row(
    id: ServerId,
    name: Option<&str>,
    base: &BaseUrl,
    scope: &KeyScope,
    environment: Option<&WahaEnvironment>,
) -> Server {
    let mut row = Server {
        id,
        name: name.and_then(not_blank).unwrap_or(base.host()).to_owned(),
        base_url: base.as_str().to_owned(),
        engine: Engine::Unknown,
        version: None,
        tier: Tier::Unknown,
        worker_id: None,
        key_ref: Some(KeyRef::for_server(&id).to_string()),
        key_scope: Some(scope.to_text()),
        tls_mode: Some(TLS_MODE_SYSTEM.to_owned()),
        insecure_http: base.is_insecure_http(),
        ssh_profile_id: None,
        last_seen_at: None,
    };
    set_environment(&mut row, environment);
    row
}

/// Writes what the server says it runs. Without an answer, and for a version
/// that isn't `YYYY.M.BUILD`, it stays unknown until the first event says more
/// (R4; spec M1-15, R6).
fn set_environment(row: &mut Server, environment: Option<&WahaEnvironment>) {
    row.engine = environment.map_or(Engine::Unknown, |found| found.engine);
    row.version = environment.and_then(|found| found.waha_version().ok());
    row.tier = environment.map_or(Tier::Unknown, |found| found.tier);
    row.worker_id = environment
        .and_then(|found| found.worker.as_ref())
        .and_then(|worker| worker.id.clone());
}
