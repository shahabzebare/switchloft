//! The running core: what the bridge starts once and then calls (spec M1-16;
//! Plan §4.10).
//!
//! [`App::start`] opens the database and puts the parts together: the
//! capability registry, the normalizer, ingest and the servers with their
//! sockets, whose events ingest stores (spec M3-04), and whom ingest asks for
//! the messages that patches wait for (spec M3-05). Ingest counts unread
//! messages as it stores them, by what the window shows (spec M3-07). The
//! sync engine hears every socket's signals and each resync, and fills each
//! session's history through ingest (spec M3-06). The inbox reads the chats
//! and their threads, and pages history through sync (spec M3-08). The
//! presence policy keeps the user's phone notifying while the app isn't
//! used (spec M3-19). The media service downloads what ingest stores into
//! the cache, and hands out local files (spec M3-12); Settings › Storage
//! counts and clears it (spec M3-13). The avatars fetch the profile pictures
//! the UI shows into the same cache (spec M3-17). It returns the one channel
//! that says what changed ([`UiEvent`]).
//!
//! **Secrets.** [`Keys`] says where the API keys are kept, and nothing here
//! gives one back. A session's stored config, which can hold a proxy password,
//! is only read for its flags ([`App::capabilities`]).

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde_json::Value;
use switchloft_store::repo::media as media_repo;
use switchloft_store::repo::{servers, sessions, settings};
use switchloft_store::search::NORMALIZE_SETTINGS_KEY;
use switchloft_store::{Store, StoreError};
use switchloft_sys::secrets::{KeyRef, Secret, SecretError, SecretStore};
use tokio::sync::{mpsc, watch};
use tracing::Instrument;
use waha_types::{MessageId, ServerId, SessionKey};
use waha_ws::WsOutput;

use crate::avatars::{AvatarError, Avatars};
use crate::caps::{Action, Capability, Caps, LEARNED_SETTINGS_PREFIX};
use crate::events::{Changes, ChatRef, SessionView, UiEvent, Watcher};
use crate::inbox::{
    ChatPage, Direction, Inbox, InboxError, InboxQuery, MessagePage, MessageRef, SEND_READ_RECEIPTS,
};
use crate::media::{
    CACHE_MAX_BYTES, Media, MediaError, MediaFile, MediaLookup, MediaVariant, cache_max,
};
use crate::normalize::Normalizer;
use crate::presence::{PresencePolicy, Signals};
use crate::read_receipts::{self, Screen};
use crate::servers::{ServerOutput, Servers, Taps};
use crate::sessions::{
    ActionError, EMPTY_LIST_PREFIX, SessionAction, SessionDetail, StartedAction,
};
use crate::sleep::{Clock, SystemClock};
use crate::storage::{self, Cleared, StorageUsage};
use crate::sync::engine::{LastEventTs, SyncEngine, forget_removed};
use crate::sync::ingest::{Ingest, TxHook};
use crate::sync::patches::Fetch;
use crate::sync::remote::{Remote, ServersRemote};
use crate::sync::{HistoryPage, MessageCursor, SyncError};
use crate::unread::{self, ChatCounters, UnreadSummary};

/// How many events may wait for the UI's side of the channel.
const EVENT_CAPACITY: usize = 1024;

/// Where the API keys are kept.
pub struct Keys(Arc<dyn SecretStore>);

impl Keys {
    /// This computer's keychain, or where there is none on Linux, the
    /// encrypted file in `data_dir` (spec M1-12).
    ///
    /// It is opened when a key is needed for the first time, so an app
    /// without a server never touches it.
    pub fn of_this_computer(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self(Arc::new(OpenLater::new(move || {
            switchloft_sys::secrets::open(&data_dir)
        })))
    }

    /// Keys in memory, for tests: the real keychain is never touched.
    #[cfg(any(test, feature = "test-util"))]
    pub fn in_memory() -> Self {
        Self(Arc::new(switchloft_sys::secrets::MemoryStore::default()))
    }

    /// A keychain that refuses every call, for tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn refused() -> Self {
        Self(Arc::new(Refused))
    }
}

/// See [`Keys::refused`].
#[cfg(any(test, feature = "test-util"))]
struct Refused;

#[cfg(any(test, feature = "test-util"))]
impl Refused {
    fn error(key_ref: &KeyRef) -> SecretError {
        SecretError::Keychain {
            key_ref: key_ref.clone(),
            kind: switchloft_sys::secrets::KeychainErrorKind::AccessDenied,
        }
    }
}

#[cfg(any(test, feature = "test-util"))]
impl SecretStore for Refused {
    fn put(&self, key_ref: &KeyRef, _secret: &Secret) -> Result<(), SecretError> {
        Err(Self::error(key_ref))
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        Err(Self::error(key_ref))
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        Err(Self::error(key_ref))
    }
}

/// A key store that is opened by the first call that needs it.
///
/// [`SecretStore`] is only called from threads that may block, so opening it
/// there is fine too. An error holds for the rest of the run, as it does for
/// `secrets::open` itself.
struct OpenLater<S, F> {
    open: F,
    opened: OnceLock<Result<S, SecretError>>,
}

impl<S, F: Fn() -> Result<S, SecretError>> OpenLater<S, F> {
    fn new(open: F) -> Self {
        Self {
            open,
            opened: OnceLock::new(),
        }
    }

    fn store(&self) -> Result<&S, SecretError> {
        let opened = self.opened.get_or_init(&self.open);
        opened.as_ref().map_err(SecretError::clone)
    }
}

impl<S, F> SecretStore for OpenLater<S, F>
where
    S: SecretStore,
    F: Fn() -> Result<S, SecretError> + Send + Sync,
{
    fn put(&self, key_ref: &KeyRef, secret: &Secret) -> Result<(), SecretError> {
        self.store()?.put(key_ref, secret)
    }

    fn get(&self, key_ref: &KeyRef) -> Result<Option<Secret>, SecretError> {
        self.store()?.get(key_ref)
    }

    fn delete(&self, key_ref: &KeyRef) -> Result<(), SecretError> {
        self.store()?.delete(key_ref)
    }
}

/// What the app window shows now.
#[derive(Clone, PartialEq, Eq)]
pub struct WindowState {
    /// Whether the window is on screen. Hidden means in the tray or minimized.
    pub visible: bool,
    /// The chat the user is looking at. For unread counts (#70) and
    /// notifications (#82).
    pub focused_chat: Option<ChatRef>,
}

impl Default for WindowState {
    /// A visible window without a chat, as the app starts.
    fn default() -> Self {
        Self {
            visible: true,
            focused_chat: None,
        }
    }
}

/// Why [`App::set_setting`] stored nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SettingError {
    /// The core keeps a value of its own under this key.
    #[error("this setting belongs to the core")]
    Reserved,
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// The running core. When it is dropped, every socket and the sync of every
/// session stop.
pub struct App {
    store: Store,
    /// Where `store.db` is.
    data_dir: PathBuf,
    /// The store, for changes the UI hears about.
    changes: Changes,
    servers: Servers,
    caps: Arc<Caps>,
    window: watch::Sender<WindowState>,
    presence: PresencePolicy,
    sync: SyncEngine,
    inbox: Inbox,
    media: Media,
    avatars: Avatars,
    /// Ingest, for tests that move a paused clock past its window.
    #[cfg(test)]
    ingest: Ingest,
}

impl Drop for App {
    fn drop(&mut self) {
        self.sync.stop();
    }
}

impl App {
    /// [`App::start_with`], with the media cache in `data_dir/cache`.
    ///
    /// # Errors
    ///
    /// Like [`App::start_with`].
    pub async fn start(
        data_dir: &Path,
        keys: Keys,
    ) -> Result<(Self, mpsc::Receiver<UiEvent>), StoreError> {
        Self::start_with(data_dir, &data_dir.join("cache"), keys).await
    }

    /// Opens `store.db` in `data_dir`, and reads what is known about each
    /// server. Nothing goes over the network, and no key is read, before
    /// [`Servers::connect_all`]. Media files go in `cache_dir/media` (spec
    /// M3-12).
    ///
    /// The second value is every change the UI shows. Keep reading it, also
    /// while nobody looks: a full channel holds the sockets up.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be opened, or the marks of
    /// deleted sessions can't be forgotten.
    pub async fn start_with(
        data_dir: &Path,
        cache_dir: &Path,
        keys: Keys,
    ) -> Result<(Self, mpsc::Receiver<UiEvent>), StoreError> {
        Self::start_inner(data_dir, cache_dir, keys, Arc::new(SystemClock)).await
    }

    /// [`App::start_with`], with the media service and the avatars reading
    /// the time from `clock`, and REST clients that send as many requests as
    /// they like.
    #[cfg(test)]
    pub(crate) async fn start_with_clock(
        data_dir: &Path,
        cache_dir: &Path,
        keys: Keys,
        clock: Arc<dyn Clock>,
    ) -> Result<(Self, mpsc::Receiver<UiEvent>), StoreError> {
        let started = Self::start_inner(data_dir, cache_dir, keys, clock).await?;
        started.0.servers.unlimited_rest();
        Ok(started)
    }

    /// See [`App::start_with`]. The media service and the avatars read the
    /// time from `clock`.
    async fn start_inner(
        data_dir: &Path,
        cache_dir: &Path,
        keys: Keys,
        clock: Arc<dyn Clock>,
    ) -> Result<(Self, mpsc::Receiver<UiEvent>), StoreError> {
        let store = Store::open(data_dir).await?;
        // A Delete's mark lasts until the app starts again (spec M2-03b, R1).
        let forgotten = store.write(sessions::forget_deleted_marks).await?;
        tracing::debug!(forgotten, "the marks of deleted sessions are forgotten");
        let caps = Arc::new(Caps::new());
        let (sender, events) = mpsc::channel(EVENT_CAPACITY);
        // The presence policy hears which sessions are WORKING from the
        // events, and each request that reaches WhatsApp from the clients'
        // taps (spec M3-19).
        let signals = Signals::new();
        // Sync stops the work of each session the UI hears was removed (spec
        // M3-06b, R4), and the read receipts forget what they owe it and
        // hear which chats got messages (spec M3-18). Both start below,
        // after the `Changes` that tell.
        let sync_slot = Arc::new(OnceLock::new());
        let receipts_slot = Arc::new(OnceLock::new());
        // One order for the events of every writer (see `Changes`): ingest
        // and the resets, merges, and the sessions of every server. Each
        // event goes to the presence policy, then to sync and the read
        // receipts, before the UI.
        let changes = Changes::watched(
            store.clone(),
            sender,
            both(
                signals.watcher(),
                both(
                    forget_removed(Arc::clone(&sync_slot)),
                    read_receipts::watcher(Arc::clone(&receipts_slot)),
                ),
            ),
        );
        let normalizer = Normalizer::with_changes(changes.clone());
        let taps: Taps = {
            let signals = Arc::clone(&signals);
            Arc::new(move |server| signals.tap(server))
        };
        let (servers, outputs) = Servers::sharing(
            changes.clone(),
            keys.0,
            Arc::clone(&caps),
            normalizer.clone(),
            taps,
        );
        // The counters go by what the window shows (spec M3-07). Ingest asks
        // the servers for the messages that patches wait for (spec M3-05).
        let window = watch::Sender::default();
        let counters: Arc<dyn TxHook> = Arc::new(ChatCounters::new(window.subscribe()));
        // Sync keeps each session's last event time with what it stores
        // (spec M3-06, R5).
        let last_event: Arc<dyn TxHook> = Arc::new(LastEventTs);
        let fetch: Arc<dyn Fetch> = Arc::new(servers.downgrade());
        let ingest = Ingest::start_with(
            changes.clone(),
            normalizer,
            vec![counters, last_event],
            Some(fetch),
            Arc::new(SystemClock),
        );
        #[cfg(test)]
        let ingest_for_tests = ingest.clone();
        // Subscribed before anything is fed to ingest, so no message is
        // missed (spec M3-12, R3).
        let media_lookup = MediaLookup::new(
            switchloft_media::cache::MediaCache::new(cache_dir),
            Arc::clone(&caps),
        );
        let media = Media::start(
            changes.clone(),
            servers.downgrade(),
            media_lookup.clone(),
            Arc::clone(&clock),
            ingest.subscribe(),
        )
        .await;
        let avatars = Avatars::new(changes.clone(), media.pictures(), clock);
        let remote: Arc<dyn Remote> = Arc::new(ServersRemote::new(servers.downgrade()));
        let sync = SyncEngine::start(
            changes.clone(),
            ingest.clone(),
            Arc::clone(&caps),
            Arc::clone(&remote),
            Arc::new(SystemClock),
        );
        // The focus is the presence policy's (spec M3-19, R1).
        let screen = Screen::new(window.subscribe(), signals.window());
        let inbox = Inbox::new(
            changes.clone(),
            sync.clone(),
            Arc::clone(&caps),
            remote,
            screen,
            Arc::new(SystemClock),
            media_lookup,
        );
        // Set once: nothing else sets it.
        let _ = sync_slot.set(sync.downgrade());
        let _ = receipts_slot.set(inbox.receipts_handle());
        tokio::spawn(sync.clone().listen(servers.resynced()).in_current_span());
        tokio::spawn(feed(outputs, ingest, sync.clone()).in_current_span());
        servers.load_caps().await;
        let presence = PresencePolicy::start(signals, store.clone(), servers.downgrade());
        let app = Self {
            store,
            data_dir: data_dir.to_path_buf(),
            changes,
            servers,
            caps,
            window,
            presence,
            sync,
            inbox,
            media,
            avatars,
            #[cfg(test)]
            ingest: ingest_for_tests,
        };
        Ok((app, events))
    }

    /// The servers the user added.
    pub fn servers(&self) -> &Servers {
        &self.servers
    }

    /// The stored sessions: of one server by name, or of every server.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn sessions(&self, server: Option<ServerId>) -> Result<Vec<SessionView>, StoreError> {
        self.store
            .read(move |conn| {
                let servers = match server {
                    Some(server) => vec![server],
                    None => servers::list(conn)?.into_iter().map(|row| row.id).collect(),
                };
                let mut views = Vec::new();
                for server in servers {
                    for row in sessions::list_by_server(conn, server)? {
                        views.push(SessionView::read(conn, &row)?);
                    }
                }
                Ok(views)
            })
            .await
    }

    /// What can be done with a session, for every [`Action`] in the order of
    /// [`Action::ALL`]. `None` when there is no such session.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn capabilities(
        &self,
        session: SessionKey,
    ) -> Result<Option<Vec<(Action, Capability)>>, StoreError> {
        let facts = self.servers.facts(session).await?;
        Ok(facts.map(|(server, session)| {
            Action::ALL
                .map(|action| (action, self.caps.can(&server, Some(&session), action)))
                .to_vec()
        }))
    }

    /// Starts, stops, restarts, logs out or deletes a session (spec M2-02),
    /// and returns once the server's answer is stored. Later changes come
    /// over the socket, as [`UiEvent`]s.
    ///
    /// # Errors
    ///
    /// [`ActionError`]. A `NotAllowed` one sent nothing.
    pub async fn session_action(
        &self,
        session: &SessionKey,
        action: SessionAction,
    ) -> Result<(), ActionError> {
        crate::sessions::action(&self.servers, session, action).await
    }

    /// The last action started on the session in this run, and when.
    pub fn started_action(&self, session: &SessionKey) -> Option<StartedAction> {
        self.servers.started_action(session)
    }

    /// Everything the detail panel shows of a session (spec M2-03, R6), as
    /// it is stored: nothing is asked of the server. `None` when there is no
    /// such session.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn session_detail(
        &self,
        session: &SessionKey,
    ) -> Result<Option<SessionDetail>, StoreError> {
        let session = session.clone();
        self.store
            .read(move |conn| crate::sessions::detail(conn, &session))
            .await
    }

    /// Every setting of the user by key, with its value as JSON text. A value
    /// the core keeps for itself isn't there.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn settings(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut settings = self.store.read(settings::list).await?;
        settings.retain(|(key, _)| !is_reserved(key));
        Ok(settings)
    }

    /// Stores a setting of the user. A new limit of the media cache
    /// ([`CACHE_MAX_BYTES`]) evicts down to it before this returns, the
    /// least recently used files first (spec M3-13, R4). When that fails,
    /// the limit is stored all the same, and the next download evicts.
    ///
    /// # Errors
    ///
    /// [`SettingError`]. Nothing has changed then.
    pub async fn set_setting(&self, key: String, value: Value) -> Result<(), SettingError> {
        if is_reserved(&key) {
            return Err(SettingError::Reserved);
        }
        let limit = key == CACHE_MAX_BYTES;
        // Read receipts held back for a chat out of view are forgotten when
        // the user turns them off (spec M3-18).
        let receipts_off = key == SEND_READ_RECEIPTS && value != Value::Bool(true);
        self.store
            .write(move |conn| settings::set(conn, &key, &value))
            .await?;
        if receipts_off {
            self.inbox.read_receipts_off();
        }
        if limit && let Err(error) = self.media.trim().await {
            tracing::debug!(%error, "the media cache wasn't evicted to its new limit");
        }
        Ok(())
    }

    /// How much disk Switchloft uses (spec M3-13, R1): the media cache by
    /// its rows, never by walking its folder, the database by the sizes of
    /// `store.db` and its WAL, and the cache's limit.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn storage_usage(&self) -> Result<StorageUsage, StoreError> {
        let read = self.store.read(|conn| {
            let usage = media_repo::usage(conn)?;
            let max = settings::get(conn, CACHE_MAX_BYTES)?;
            Ok((usage, max))
        });
        let (usage, max) = read.await?;
        Ok(StorageUsage {
            media_bytes: u64::try_from(usage.bytes).unwrap_or(0),
            media_files: u64::try_from(usage.files).unwrap_or(0),
            db_bytes: storage::db_bytes(&self.data_dir).await,
            cap_bytes: cache_max(max.as_ref()),
        })
    }

    /// Deletes every file of the media cache with its row (spec M3-13, R6):
    /// messages, settings and the rest of `store.db` stay (R8). Messages
    /// whose file went read as not downloaded, and download again when
    /// asked for; avatars whose file went are forgotten, so they load again.
    /// Each chat with a message whose file went hears
    /// [`UiEvent::ThreadChanged`], and the chats whose avatar went
    /// [`UiEvent::ChatsUpsert`]. A file the OS won't delete now stays, with
    /// its row, and is counted in [`Cleared::skipped_files`] (R7).
    ///
    /// # Errors
    ///
    /// [`MediaError::Store`] when the database fails: what was cleared
    /// before stays cleared.
    pub async fn clear_media_cache(&self) -> Result<Cleared, MediaError> {
        self.media.clear().await
    }

    /// Every session's unread counts, and their sums, as they are stored
    /// (spec M3-07, R7). Later changes come with each
    /// [`UiEvent::SessionUpsert`].
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database can't be read.
    pub async fn unread_summary(&self) -> Result<UnreadSummary, StoreError> {
        self.store.read(unread::summary).await
    }

    /// Sets the chat's unread messages and mentions to 0 (spec M3-07, R5).
    /// The UI hears about the chat and its session's totals. Returns whether
    /// they changed.
    ///
    /// # Errors
    ///
    /// [`StoreError`]. Nothing has changed then.
    pub async fn reset_unread(&self, chat: ChatRef) -> Result<bool, StoreError> {
        unread::reset(&self.changes, chat).await
    }

    /// One page of the chat's history, newest first: what comes before
    /// `before`, where a message sorts, or the newest with `None` (spec
    /// M3-06, R6). The store answers first; WAHA is asked only for what it
    /// doesn't have, and what comes is stored under what the store has of
    /// its second (spec M3-06e, R1). To page back, pass the oldest message
    /// of the last page, or the same `before` again after an empty page
    /// that isn't at the start, as when WAHA can't be reached. `limit` is
    /// capped at 500, and so is the page (spec M3-06b, R2).
    ///
    /// # Errors
    ///
    /// [`SyncError`]. A call to WAHA that fails is no error: the page has
    /// what the store has, and says so ([`HistoryPage::incomplete`]).
    pub async fn history_page(
        &self,
        chat: ChatRef,
        before: Option<MessageCursor>,
        limit: u32,
    ) -> Result<HistoryPage, SyncError> {
        self.sync.history_page(chat, before, limit).await
    }

    /// Brings the newest messages of a chat that opens (spec M3-06, R7). The
    /// UI hears about them as they are stored. One call brings at most 500
    /// (spec M3-06b, R1): it returns whether it stopped before it reached
    /// the stored messages, and the next call goes on from there.
    ///
    /// # Errors
    ///
    /// [`SyncError`]. The pages before the error are stored, and the next
    /// call goes on after them.
    pub async fn refresh_head(&self, chat: ChatRef) -> Result<bool, SyncError> {
        self.sync.refresh_head(chat).await
    }

    /// One page of the inbox, newest first, as the store has it (spec
    /// M3-08, R2, R6): see [`InboxQuery`].
    ///
    /// # Errors
    ///
    /// [`InboxError`] when the database can't be read.
    pub async fn inbox(&self, query: InboxQuery) -> Result<ChatPage, InboxError> {
        self.inbox.inbox(query).await
    }

    /// The rows of `chats` that [`Self::inbox`] lists for `query`, on any
    /// page, in its order (spec M3-09, R11): for a list that places a
    /// changed chat without reading it all again. A chat that isn't listed,
    /// or that is gone, is left out.
    ///
    /// # Errors
    ///
    /// [`InboxError::TooManyChats`] for more than
    /// [`MAX_INBOX_LIMIT`](crate::inbox::MAX_INBOX_LIMIT) chats, or an
    /// [`InboxError`] when the database can't be read.
    pub async fn chat_rows(
        &self,
        query: InboxQuery,
        chats: Vec<ChatRef>,
    ) -> Result<Vec<crate::inbox::ChatRow>, InboxError> {
        self.inbox.chat_rows(query, chats).await
    }

    /// One page of a chat's messages, oldest first (spec M3-08, R3): older
    /// than `cursor`, or newer, from the store. An older page that the store
    /// has only part of asks WAHA for history first. The newest page, older
    /// without a cursor, also starts bringing the chat's newest messages in
    /// the background: they come as events. `limit` is 1 to 500.
    ///
    /// # Errors
    ///
    /// [`InboxError`]: the session isn't stored, or the database failed. A
    /// call to WAHA that fails is no error: the page has what the store has.
    pub async fn messages(
        &self,
        chat: ChatRef,
        cursor: Option<crate::inbox::MessageCursor>,
        direction: Direction,
        limit: u32,
    ) -> Result<MessagePage, InboxError> {
        self.inbox.messages(chat, cursor, direction, limit).await
    }

    /// The messages of `pks` stored in `chat`, each as [`Self::messages`]
    /// has it, in the chat's order (spec M3-10, R10): for a thread that reads
    /// again only the messages an event names. A row id of another chat, or
    /// of no message, is left out.
    ///
    /// # Errors
    ///
    /// [`InboxError::TooManyMessages`] for more than
    /// [`MAX_MESSAGE_ROWS`](crate::inbox::MAX_MESSAGE_ROWS) row ids, or an
    /// [`InboxError`] when the database can't be read.
    pub async fn message_rows(
        &self,
        chat: ChatRef,
        pks: Vec<crate::inbox::MessagePk>,
    ) -> Result<Vec<crate::inbox::MessageView>, InboxError> {
        self.inbox.message_rows(chat, pks).await
    }

    /// Up to `radius` stored messages on each side of `id`, and the message
    /// itself, oldest first (spec M3-08, R4). `radius` is capped at
    /// [`MAX_RADIUS`](crate::inbox::MAX_RADIUS).
    ///
    /// # Errors
    ///
    /// [`InboxError::NotCached`] when the chat has no such stored message.
    pub async fn messages_around(
        &self,
        chat: ChatRef,
        id: MessageId,
        radius: u32,
    ) -> Result<MessagePage, InboxError> {
        self.inbox.messages_around(chat, id, radius).await
    }

    /// The chat's first message sent at or after `ts`, in Unix seconds
    /// (spec M3-08, R5). When the store doesn't reach back that far, it
    /// pages the chat's history back first, telling how far it got.
    ///
    /// # Errors
    ///
    /// [`InboxError::Cancelled`] when a newer call for the same chat took
    /// over, or another [`InboxError`].
    pub async fn message_at_or_after(
        &self,
        chat: ChatRef,
        ts: i64,
    ) -> Result<Option<MessageRef>, InboxError> {
        self.inbox.message_at_or_after(chat, ts).await
    }

    /// Marks a chat read (spec M3-08, R8): its counts go to 0, and read
    /// receipts go to WhatsApp when the user lets them, the session is
    /// `WORKING` and the chat isn't a status or a channel, at most once in
    /// 5 s per chat (spec M3-18, R3, R7). The app calls it while the chat
    /// shows in a focused window (R2, R3). A call while the last read covers
    /// the chat (it is on its way or succeeded, and no message from the other
    /// side was stored since) asks nothing. A read that fails is logged and
    /// covers nothing: the next call tries again, at once or when its 5 s
    /// end (R6).
    ///
    /// # Errors
    ///
    /// [`InboxError`] when the database failed. The counts were reset
    /// unless the reset failed.
    pub async fn mark_read(&self, chat: ChatRef) -> Result<(), InboxError> {
        self.inbox.mark_read(chat).await
    }

    /// The user's "Mark as read on phone" (spec M3-18, R4): read receipts go
    /// to WhatsApp now, whatever the user's setting says. Returns whether
    /// they went: `false` when the session isn't `WORKING`, the chat is a
    /// status or a channel (R7), or the session or its server isn't stored.
    ///
    /// # Errors
    ///
    /// [`InboxError`]: `Remote` when WAHA failed, `Store` when the database
    /// did.
    pub async fn mark_read_on_phone(&self, chat: ChatRef) -> Result<bool, InboxError> {
        self.inbox.mark_read_on_phone(chat).await
    }

    /// The message's media file, or its thumbnail or preview, on this
    /// computer (spec M3-12, R8). One that isn't here is downloaded first,
    /// with no limit but the cache's; a thumbnail or preview is made from
    /// the original. Reading it counts as a use for the cache's eviction.
    /// [`UiEvent::MediaReady`] tells of each file that is new.
    ///
    /// # Errors
    ///
    /// [`MediaError`]: `NotCached` for a message that isn't stored,
    /// `NoVariant` for a thumbnail of what isn't an image or a sticker,
    /// `Unavailable` when the server can't download media, or the message
    /// has no working link and its session can't read messages to ask for
    /// one, and the download's own errors, after which the message's media
    /// is `Failed` until a call succeeds.
    pub async fn ensure_media(
        &self,
        msg: MessageRef,
        variant: MediaVariant,
    ) -> Result<MediaFile, MediaError> {
        self.media.ensure(msg, variant).await
    }

    /// Fetches the avatars of `chats`, what a list shows now, in the
    /// background (spec M3-17, R1 to R6): see [`crate::avatars`]. The UI
    /// hears each one that changed as [`UiEvent::ChatsUpsert`].
    pub fn ensure_avatars(&self, chats: Vec<ChatRef>) {
        self.avatars.ensure(chats);
    }

    /// Asks WAHA for the chat's new picture, skipping its 24 h cache, and
    /// stores it (spec M3-17, R7).
    ///
    /// # Errors
    ///
    /// [`AvatarError::Cooldown`] within 10 minutes of the chat's last
    /// refresh, when nothing is asked; [`AvatarError::NoAvatar`] for a chat
    /// that has none; or the fetch's own error.
    pub async fn refresh_avatar(&self, chat: ChatRef) -> Result<(), AvatarError> {
        self.avatars.refresh(chat).await
    }

    /// Says what the window shows now. A chat whose read receipts were held
    /// back while it was out of view gets them once it shows (spec M3-18):
    /// the core watches this on its own runtime. It only sets a watch, so
    /// it may be called from any thread.
    pub fn set_window(&self, state: WindowState) {
        self.window.send_replace(state);
    }

    /// What the window shows, now and after each change.
    pub fn window(&self) -> watch::Receiver<WindowState> {
        self.window.subscribe()
    }

    /// Says that the window got (`true`) or lost the keyboard focus, for the
    /// presence policy (spec M3-19, R1) and the read receipts (spec M3-18: a
    /// read that waited goes only for a chat in view). It only sets a watch,
    /// so it may be called from any thread, as the bridge's synchronous call
    /// does.
    pub fn set_window_focus(&self, focused: bool) {
        self.presence.focus(focused);
    }

    /// Says that the user typed, clicked or scrolled in the window, for the
    /// presence policy (spec M3-19, R1). The app calls it at most once every
    /// 5 s.
    pub fn note_user_input(&self) {
        self.presence.input();
    }

    /// The presence policy.
    #[cfg(test)]
    pub(crate) fn presence(&self) -> &PresencePolicy {
        &self.presence
    }

    /// Ingest.
    #[cfg(test)]
    pub(crate) fn ingest(&self) -> &Ingest {
        &self.ingest
    }

    /// What WAHA hears when a chat is marked read.
    #[cfg(test)]
    pub(crate) fn receipts(&self) -> &crate::read_receipts::ReadReceipts {
        self.inbox.receipts()
    }

    /// The sync engine.
    #[cfg(test)]
    pub(crate) fn sync(&self) -> &SyncEngine {
        &self.sync
    }

    /// The media service.
    #[cfg(test)]
    pub(crate) fn media(&self) -> &Media {
        &self.media
    }

    /// The avatars.
    #[cfg(test)]
    pub(crate) fn avatars(&self) -> &Avatars {
        &self.avatars
    }

    /// The store.
    #[cfg(test)]
    pub(crate) fn store(&self) -> &Store {
        &self.store
    }
}

/// Hands what every socket sends to sync, then its events to ingest, in
/// order (spec M3-04, R1). Sync opens the gaps of a socket that opened or
/// dropped before the next event is queued (spec M3-06, R5). Ingest takes
/// the events it stores and ignores the rest. It ends with the sockets.
async fn feed(mut outputs: mpsc::Receiver<ServerOutput>, ingest: Ingest, sync: SyncEngine) {
    while let Some(ServerOutput { server, output }) = outputs.recv().await {
        sync.on_output(server, &output).await;
        if let WsOutput::Event(envelope) = output {
            ingest.event(server, *envelope).await;
        }
    }
}

/// One watcher that hands each event to `first`, then to `second`.
/// [`Changes`] has room for one, and both the presence policy (spec M3-19,
/// R3) and sync (spec M3-06b, R4) watch it.
fn both(first: Watcher, second: Watcher) -> Watcher {
    Arc::new(move |event| {
        first(event);
        second(event);
    })
}

/// Whether the core keeps a value of its own under `key`.
fn is_reserved(key: &str) -> bool {
    key == NORMALIZE_SETTINGS_KEY
        || key.starts_with(LEARNED_SETTINGS_PREFIX)
        || key.starts_with(EMPTY_LIST_PREFIX)
}
