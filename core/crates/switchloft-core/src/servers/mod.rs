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
//! **What comes out.** [`Servers::new`] returns the channel every socket's
//! events and signals arrive on, as [`ServerOutput`]. [`Servers::state`]
//! gives one server's connection now.

mod probe;
#[cfg(test)]
mod tests;
mod url;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::settings;
use switchloft_store::{Store, StoreError};
use switchloft_sys::secrets::{KeyRef, KeychainErrorKind, Secret, SecretError, SecretStore};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tracing::Instrument;
use waha_api::{ConfigError, SessionInfo};
use waha_types::{ChatId, Engine, ServerId, SessionKey, Tier, WahaEnvironment};
use waha_ws::{
    ApiKey, Backoff, DisconnectReason, Scope, WsClient, WsConfig, WsError, WsHandle, WsOutput,
    WsSignal,
};

use crate::caps::{self, Caps};
use probe::{Probed, Progress, Target};
use url::BaseUrl;

pub use probe::{AddServerError, ProbeStep, StepState};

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
    /// A background task or the `progress` callback of [`Servers::add`]
    /// panicked, or the app is shutting down.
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

impl From<ServersError> for UpdateServerError {
    fn from(error: ServersError) -> Self {
        Self::Rejected(error.into())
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

struct Inner {
    store: Store,
    secrets: Arc<dyn SecretStore>,
    caps: Arc<Caps>,
    outputs: mpsc::Sender<ServerOutput>,
    /// Reconnect timing for every socket.
    backoff: Backoff,
    states: Arc<States>,
    /// The running sockets. Whoever adds, moves or removes a server, or
    /// starts its socket, holds this lock while it does, so the row, the key
    /// and the socket change together. Never held while a server is probed.
    links: tokio::sync::Mutex<Links>,
    /// Held by one [`Servers::update`] at a time, from before its probe until
    /// its change is stored, so the URL and key it stores are the ones it
    /// probed together. In an `Arc` because the task that stores the change
    /// takes the guard along: its caller may be gone by then.
    updates: Arc<tokio::sync::Mutex<()>>,
}

type Links = HashMap<ServerId, Link>;

/// A socket that was started, with the channel it fills.
type Socket = (WsHandle, mpsc::Receiver<WsOutput>);

/// One server's running socket. Dropping it stops both parts.
struct Link {
    socket: WsHandle,
    /// The one task that empties the socket's channel ([`pump`]).
    pump: JoinSet<()>,
}

impl Link {
    /// Stops the socket, and waits until nothing of it runs any more.
    async fn stop(self) {
        let Self { socket, mut pump } = self;
        socket.shutdown().await;
        // Aborted, not just joined: it may be waiting for room in a channel
        // that nobody reads.
        pump.shutdown().await;
    }
}

/// Every server's [`ServerState`].
#[derive(Default)]
struct States(Mutex<HashMap<ServerId, ServerState>>);

impl States {
    /// A poisoned lock is recovered: every change is one map operation.
    fn map(&self) -> MutexGuard<'_, HashMap<ServerId, ServerState>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, server: ServerId, state: ServerState) {
        self.map().insert(server, state);
    }
}

impl Servers {
    /// The servers in `store`, with their keys in `secrets`. Nothing
    /// connects before [`Servers::connect_all`].
    ///
    /// The second value is what every socket sends, in order per server.
    /// Keep reading it: a full channel holds the sockets up. Once it is
    /// dropped, the sockets stay connected and their events are lost.
    ///
    /// `caps` forgets a server when it is removed.
    pub fn new(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        Self::with_backoff(store, secrets, caps, Backoff::default())
    }

    /// [`Servers::new`] with another reconnect timing. Tests pass one the
    /// socket client refuses, to make `Connect` fail.
    fn with_backoff(
        store: Store,
        secrets: Arc<dyn SecretStore>,
        caps: Arc<Caps>,
        backoff: Backoff,
    ) -> (Self, mpsc::Receiver<ServerOutput>) {
        let (outputs, receiver) = mpsc::channel(waha_ws::OUTPUT_CAPACITY);
        let inner = Arc::new(Inner {
            store,
            secrets,
            caps,
            outputs,
            backoff,
            states: Arc::default(),
            links: tokio::sync::Mutex::default(),
            updates: Arc::default(),
        });
        (Self { inner }, receiver)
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
        let sessions = sessions
            .into_iter()
            .map(|session| session_row(id, session))
            .collect();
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
    /// the resync after the connect brings them up to date (#35).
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
        for row in inner.store.read(servers::list).await? {
            match links.get(&row.id) {
                Some(link) => link.socket.reconnect_now(),
                None => inner.connect(&mut links, &row).await,
            }
        }
        Ok(())
    }

    /// The server's connection now. `None` for a server that nothing has
    /// tried to connect in this run, and for one whose removal didn't
    /// finish.
    pub fn state(&self, id: ServerId) -> Option<ServerState> {
        self.inner.states.map().get(&id).cloned()
    }
}

impl Inner {
    /// `SaveKey` and `Connect` of a new server. After a failure nothing of it
    /// stays (R5).
    async fn save_and_connect<P>(
        &self,
        row: Server,
        sessions: Vec<Session>,
        scope: &KeyScope,
        key: Secret,
        mut progress: Progress<P>,
    ) -> Result<Server, AddServerError>
    where
        P: FnMut(ProbeStep, StepState),
    {
        let mut links = self.links.lock().await;
        let added = async {
            let key = progress
                .step(ProbeStep::SaveKey, self.save(&row, sessions, key))
                .await?;
            progress
                .step(ProbeStep::Connect, async {
                    let socket = self.open_socket(row.id, &row.base_url, scope, &key)?;
                    self.link(&mut links, row.id, socket);
                    Ok(())
                })
                .await
        }
        .await;
        // `AlreadyAdded` comes before anything is stored.
        if !matches!(added, Ok(()) | Err(AddServerError::AlreadyAdded)) {
            self.undo_add(&mut links, row.id).await;
        }
        added.map(|()| row)
    }

    /// Stores a new server's key, then its row and sessions, and gives the
    /// key back for the socket. After a failure [`Inner::undo_add`] has to
    /// clean up.
    async fn save(
        &self,
        row: &Server,
        sessions: Vec<Session>,
        key: Secret,
    ) -> Result<Secret, AddServerError> {
        self.check_not_taken(row.id, &row.base_url, row.key_scope.as_deref())
            .await?;
        let key = self.put_key(KeyRef::for_server(&row.id), key).await?;
        let row = row.clone();
        self.store
            .write(move |conn| {
                servers::insert(conn, &row)?;
                for session in &sessions {
                    sessions::upsert(conn, session)?;
                }
                Ok(())
            })
            .await
            .map_err(ServersError::from)?;
        Ok(key)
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

    /// Stores a new name, or nothing when it is `None`.
    async fn rename(
        &self,
        id: ServerId,
        name: Option<String>,
    ) -> Result<Server, UpdateServerError> {
        self.store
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
            .await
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
        let socket = self.open_socket(id, base_url, &change.scope, &key)?;
        let stored = self
            .store_change(id, change, is_new_key.then_some(key))
            .await;
        if stored.is_ok() {
            if let Some(old) = links.remove(&id) {
                old.stop().await;
            }
            self.link(&mut links, id, socket);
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
        self.store
            .write(move |conn| {
                settings::delete(conn, &caps::learned_settings_key(id))?;
                servers::delete(conn, id)
            })
            .await?;
        tracing::info!(server = %id, "server removed");
        Ok(())
    }

    /// Starts one stored server's socket, or sets the state that says why it
    /// can't. It has no error to return: one server never stops the others.
    async fn connect(&self, links: &mut Links, row: &Server) {
        let id = row.id;
        let Some(scope) = KeyScope::of(row) else {
            tracing::warn!(server = %id, "the stored key scope is unknown");
            self.states.set(id, ServerState::Unusable);
            return;
        };
        let key = match self.read_key(row).await {
            Ok(Some(key)) => key,
            Ok(None) => {
                tracing::warn!(server = %id, "the keychain has no key for this server");
                self.states.set(id, ServerState::KeyMissing);
                return;
            }
            Err(error) => {
                tracing::warn!(server = %id, %error, "the key can't be read");
                self.states.set(id, ServerState::KeyUnavailable(error));
                return;
            }
        };
        match self.open_socket(id, &row.base_url, &scope, &key) {
            Ok(socket) => self.link(links, id, socket),
            Err(error) => {
                tracing::warn!(server = %id, %error, "the socket can't be started");
                self.states.set(id, ServerState::Unusable);
            }
        }
    }

    /// Starts a socket. It dials in the background, and what it sends waits
    /// in its channel until [`Inner::link`].
    fn open_socket(
        &self,
        id: ServerId,
        base_url: &str,
        scope: &KeyScope,
        key: &Secret,
    ) -> Result<Socket, ServersError> {
        let key = ApiKey::new(key.expose());
        let mut config = WsConfig::new(id, base_url, key, scope.socket_scope());
        config.backoff = self.backoff;
        Ok(WsClient::spawn(config)?)
    }

    /// Makes `socket` the server's running one.
    fn link(&self, links: &mut Links, id: ServerId, (socket, outputs): Socket) {
        self.states.set(id, ServerState::Connecting);
        let mut pump_task = JoinSet::new();
        pump_task.spawn(pump(
            id,
            outputs,
            self.store.clone(),
            Arc::clone(&self.states),
            self.outputs.clone(),
        ));
        links.insert(
            id,
            Link {
                socket,
                pump: pump_task,
            },
        );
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

/// Empties one socket's channel: keeps the server's state and `last_seen_at`
/// up to date, then passes every item on. So the consumer hears about a
/// connect once both are stored.
async fn pump(
    server: ServerId,
    mut socket: mpsc::Receiver<WsOutput>,
    store: Store,
    states: Arc<States>,
    outputs: mpsc::Sender<ServerOutput>,
) {
    while let Some(output) = socket.recv().await {
        if let WsOutput::Signal(signal) = &output {
            match signal {
                WsSignal::Connected { .. } | WsSignal::Reconnected { .. } => {
                    states.set(server, ServerState::Connected);
                    if let Err(error) = set_last_seen(&store, server).await {
                        tracing::warn!(%server, %error, "last_seen_at was not updated");
                    }
                }
                WsSignal::Disconnected { reason, .. } => {
                    states.set(server, ServerState::Disconnected(reason.clone()));
                }
            }
        }
        // An error means nobody reads the outputs. The state still counts.
        let _ = outputs.send(ServerOutput { server, output }).await;
    }
}

/// Stores that the server was reached now.
async fn set_last_seen(store: &Store, server: ServerId) -> Result<(), StoreError> {
    // `None` only when the clock is before 1970: the old time then stays.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_secs()).ok());
    store
        .write(move |conn| {
            let Some(mut row) = servers::get(conn, server)? else {
                return Ok(());
            };
            row.last_seen_at = now.or(row.last_seen_at);
            servers::update(conn, &row)
        })
        .await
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
/// that isn't `YYYY.M.BUILD`, it stays unknown until the first envelope says
/// more (R4, #35).
fn set_environment(row: &mut Server, environment: Option<&WahaEnvironment>) {
    row.engine = environment.map_or(Engine::Unknown, |found| found.engine);
    row.version = environment.and_then(|found| found.waha_version().ok());
    row.tier = environment.map_or(Tier::Unknown, |found| found.tier);
    row.worker_id = environment
        .and_then(|found| found.worker.as_ref())
        .and_then(|worker| worker.id.clone());
}

/// A session's row. Its config can hold secrets (a proxy password, webhook
/// keys), so neither it nor the row is ever logged.
fn session_row(server: ServerId, info: SessionInfo) -> Session {
    let chat_id = |id: &str| ChatId::parse(id).ok();
    let me = info.me.as_ref();
    let config = info.config.as_ref();
    let metadata = config.and_then(|config| config.metadata.get());
    Session {
        key: SessionKey {
            server,
            name: info.name,
        },
        status: info.status,
        status_data_json: None,
        status_at: None,
        me_id: me.and_then(|me| chat_id(&me.id)),
        me_lid: me.and_then(|me| me.lid.as_deref()).and_then(chat_id),
        me_pushname: me.and_then(|me| me.push_name.clone()),
        metadata_json: metadata.and_then(|metadata| serde_json::to_string(metadata).ok()),
        config_json: config.and_then(|config| serde_json::to_string(config).ok()),
        // No hash is defined yet: whoever first compares configs sets it.
        config_hash: None,
        color: None,
        // WAHA doesn't document the unit of `timestamps.activity` (research
        // sessions §10, item 10), and this column holds seconds.
        last_activity_at: None,
    }
}
