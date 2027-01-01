//! Received media (spec M3-12; Plan §4.6, §2 principle 6): the files of
//! messages, downloaded into the content-addressed cache of
//! `switchloft-media`, so the UI shows local files and never a URL.
//!
//! **What comes at once** (R3). A message from the socket or a gap-fill
//! ([`Origin::Live`], [`Origin::GapFill`]) with a media link is downloaded
//! as soon as it is stored when it is an image, a sticker, a voice note or
//! a document of at most 5 MiB. A larger one stays `NotDownloaded`. Video
//! waits for [`App::ensure_media`], unless the user's
//! [`AUTO_DOWNLOAD_VIDEO`] setting is on, and then has no 5 MiB limit. A
//! message whose payload has `media.error` is `Failed`, and nothing is
//! fetched. Gap-fill and history pages ask WAHA without media
//! (`downloadMedia=false`), so their links are null: their media comes
//! through [`App::ensure_media`].
//!
//! **On demand** (R8). [`App::ensure_media`] returns a message's file, or its
//! thumbnail or preview (R9), and downloads it first when it isn't here,
//! with no limit but the cache's.
//!
//! **How a file is fetched.** The link goes through `url_rules` (R5), and
//! `waha-api` fetches it with the key only on the server's own origin. When
//! the link is null, or the file answers 404 or 410, the message is asked
//! for again with `downloadMedia=true`, and the new link is fetched once
//! (R6). A retry of a failed download asks for a new link first, and falls
//! back to the payload's link when that fails on the server's side (R7). A
//! session that can't read its messages, by sync's own rule (no `ChatsApi`,
//! or its store off, as NOWEB without its store or GOWS with its message
//! storage off), is never asked: its payload's link is all there is, and
//! without one, or with a dead one, its media is `Unavailable`. A server
//! runs at most [`DOWNLOADS_PER_SERVER`] downloads at once, fallback
//! included (R4), and one message is never fetched twice at once.
//!
//! **What is stored** (R1, R2). The file's row in `media`, and the message's
//! `media_hash`. After each download the cache evicts the least recently
//! used files while it holds more than [`CACHE_MAX_BYTES`]: the totals are
//! of originals, whose variants go with them. A file the OS won't delete
//! now is skipped, and tried again after the next download. A message whose
//! row is gone reads as not downloaded.
//!
//! **A lower limit and clearing** (spec M3-13). A limit that was just
//! lowered evicts down to it at once ([`Media::trim`]), and clearing deletes
//! every file ([`Media::clear`]). Both go in batches of files,
//! each file holding its lock, with one store write for their rows, and tell
//! each chat with a message whose file went: [`UiEvent::ThreadChanged`]. A
//! file the OS won't delete now stays with its row.
//!
//! **Failed** (R7). A download that fails is remembered in memory for the
//! rest of the run, with the payload's `media.error`: a restart forgets it,
//! and [`App::ensure_media`] tries again whenever it is asked. A link found
//! dead where the session can't ask for a new one is remembered the same
//! way, as `Unavailable` instead, and clears `Failed`; a later success
//! clears both. Each change of these comes with the message's patch.
//!
//! **What the UI hears** (R10). For an original, the message's
//! [`UiEvent::MessagePatch`] and then [`UiEvent::MediaReady`]; for a
//! variant, [`UiEvent::MediaReady`]; for a failure, a patch alone.
//!
//! **Secrets** (R11). No key, link or WAHA file name goes into an event, an
//! error or a log line. The link is kept in `media.source_url` only. Logs
//! name a file by the first digits of its hash, at `debug`.
//!
//! [`App::ensure_media`]: crate::app::App::ensure_media
//! [`Origin::Live`]: crate::sync::ingest::Origin::Live
//! [`Origin::GapFill`]: crate::sync::ingest::Origin::GapFill

#[cfg(test)]
mod storage_tests;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use serde_json::Value;
use switchloft_media::cache::{CacheError, ContentHash, MediaCache, Sealed, Variant};
use switchloft_media::download::{self, Eager, MediaKind};
use switchloft_media::{thumbs, url_rules};
use switchloft_store::repo::chats as chats_repo;
use switchloft_store::repo::media::{self as media_repo, MediaRow};
use switchloft_store::repo::servers as stored_servers;
use switchloft_store::repo::sessions as stored_sessions;
use switchloft_store::repo::{messages, reactions, settings};
use switchloft_store::{ReadConn, StoreError};
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore, broadcast};
use tokio::task::{AbortHandle, JoinSet};
use tracing::Instrument;
use waha_api::{ApiError, Url, WahaClient};
use waha_types::{MessageId, ServerId, SessionKey, WaMedia, WaMessage};

use crate::caps::{Action, Capability, Caps, Reason, ServerFacts};
use crate::events::{Changes, ChatRef, StoredMessage, UiEvent};
use crate::inbox::MessageRef;
use crate::servers::WeakServers;
use crate::sleep::{Clock, unix_ms};
use crate::storage::Cleared;
use crate::sync::engine::{Unavailable, messages_unreadable};
use crate::sync::ingest::{Ingested, Origin};
use crate::sync::kinds::MessageKind;

/// The setting with the most bytes the media cache holds: a JSON integer
/// (R2). [`DEFAULT_CACHE_MAX_BYTES`] when it isn't set, or isn't one.
pub const CACHE_MAX_BYTES: &str = "storage.media_cache_max_bytes";

/// The cache's size limit when [`CACHE_MAX_BYTES`] isn't set: 2 GiB.
pub const DEFAULT_CACHE_MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The setting that lets video download as soon as it comes: a JSON bool,
/// `false` when it isn't set (R3).
pub const AUTO_DOWNLOAD_VIDEO: &str = "media.auto_download_video";

/// How many downloads one server runs at once (R4). Avatars share them
/// (spec M3-17, R6).
pub const DOWNLOADS_PER_SERVER: usize = 4;

/// The most bytes a profile picture may have (spec M3-17): WhatsApp's are
/// small JPEGs.
const PICTURE_MAX_BYTES: u64 = 5 * 1024 * 1024;

/// How many thumbnails and previews are made at once: each decodes a whole
/// image.
const THUMBS_AT_ONCE: usize = 2;

/// The most new messages the listener looks at in one store read.
const EAGER_BATCH: usize = 256;

/// How many files a lowered limit or a clear deletes in one go, with one
/// store write for their rows (spec M3-13).
const REMOVE_BATCH: usize = 128;

/// How many locks a map of locks holds before it sweeps those that nobody
/// holds or waits for.
const SWEEP_AT: usize = 64;

/// Which file of a message's media.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaVariant {
    /// The file as it was sent.
    Original,
    /// About 32 pixels on its long edge, for the blur-up. Images and
    /// stickers only.
    Thumb,
    /// About 480 pixels on its long edge. Images and stickers only.
    Preview,
}

/// A media file on this computer (R8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFile {
    /// Where it is: an absolute path.
    pub path: String,
    /// The original's width in pixels, for an image or a sticker, also for
    /// a variant: what the bubble is laid out by.
    pub width: Option<u32>,
    /// The original's height in pixels, like `width`.
    pub height: Option<u32>,
    /// How many bytes this file has.
    pub bytes: i64,
    /// What this file is: the original's MIME type, or the variant's
    /// (`image/jpeg` or `image/png`).
    pub mime: Option<String>,
}

/// Why a message's media file isn't here.
///
/// No case repeats a link, a key or the server's words.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MediaError {
    /// The message isn't stored.
    #[error("the message isn't cached")]
    NotCached,
    /// The message has no media.
    #[error("the message has no media")]
    NoMedia,
    /// Only images and stickers have a thumbnail and a preview.
    #[error("only images and stickers have a thumbnail and a preview")]
    NoVariant,
    /// The file can't be fetched here, and trying again won't change that:
    /// the server can't download media (the capability registry says so),
    /// or the message has no working link and its session can't read
    /// messages to ask for a new one, as NOWEB without its store.
    #[error("this media can't be downloaded here: {0}")]
    Unavailable(Reason),
    /// The server isn't connected.
    #[error("the server isn't connected")]
    NotConnected,
    /// A picture's link answered a file that isn't a picture, as an HTML
    /// page (spec M3-17).
    #[error("the file isn't a picture")]
    NotAPicture,
    /// The server couldn't download the media: its payload has
    /// `media.error`, or asking for the message again brought no link.
    #[error("the server couldn't download the media")]
    Failed,
    /// The media link can't be fetched: it isn't an http or https URL.
    #[error("the media link can't be fetched")]
    BadLink,
    /// The file has more bytes than the media cache may hold.
    #[error("the file is larger than the media cache may hold")]
    TooLarge,
    /// The download failed. The text has the status or what failed on the
    /// network, never the server's words.
    #[error("the download failed: {}", describe(.0))]
    Api(ApiError),
    /// The media cache couldn't read or write a file.
    #[error("the media cache failed")]
    Cache(#[source] CacheError),
    /// A thumbnail or preview couldn't be made.
    #[error("the thumbnail couldn't be made")]
    Thumb(#[source] thumbs::ThumbError),
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl MediaError {
    /// Whether the server's side failed, which makes the media `Failed`
    /// (R7): a download error, a bad link, or a fallback without a file.
    fn is_failure(&self) -> bool {
        matches!(self, Self::Failed | Self::BadLink | Self::Api(_))
    }
}

/// A download error in words: its status, or what failed on the network.
fn describe(error: &ApiError) -> String {
    match (error, error.status()) {
        (ApiError::Network { kind, .. }, _) => kind.to_string(),
        (_, Some(status)) => format!("status {status}"),
        (error, None) => error.to_string(),
    }
}

impl From<CacheError> for MediaError {
    fn from(error: CacheError) -> Self {
        match error {
            CacheError::TooLarge { .. } => Self::TooLarge,
            error => Self::Cache(error),
        }
    }
}

/// A message, by its session and full id.
type MessageKey = (SessionKey, MessageId);

/// Messages marked in memory for the rest of the run: those whose download
/// failed (R7), and those whose link is dead with no way to ask for a new
/// one. Shared by the media service, which marks them, and the inbox, which
/// shows them. A restart forgets them.
#[derive(Debug, Default)]
pub(crate) struct MarkedMessages(Mutex<HashSet<MessageKey>>);

impl MarkedMessages {
    fn set(&self) -> MutexGuard<'_, HashSet<MessageKey>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the message is marked.
    pub(crate) fn contains(&self, session: &SessionKey, id: &MessageId) -> bool {
        self.set().contains(&(session.clone(), id.clone()))
    }

    fn insert(&self, msg: &MessageRef) {
        self.set().insert((msg.session.clone(), msg.id.clone()));
    }

    fn remove(&self, msg: &MessageRef) {
        self.set().remove(&(msg.session.clone(), msg.id.clone()));
    }
}

/// What the inbox needs to tell a message's media state: the cache, the
/// capability registry, the failed downloads and the dead links.
#[derive(Clone)]
pub(crate) struct MediaLookup {
    pub(crate) cache: MediaCache,
    pub(crate) caps: Arc<Caps>,
    /// Downloads that failed on the server's side: `Failed`, which a retry
    /// may fix.
    pub(crate) failed: Arc<MarkedMessages>,
    /// Links found dead (404 or 410) where the session can't ask for a new
    /// one: `Unavailable` while that holds.
    pub(crate) dead: Arc<MarkedMessages>,
}

impl MediaLookup {
    pub(crate) fn new(cache: MediaCache, caps: Arc<Caps>) -> Self {
        Self {
            cache,
            caps,
            failed: Arc::default(),
            dead: Arc::default(),
        }
    }

    /// Where the cache has the file with this hash: its row is stored and
    /// the file is there (spec M3-17, R4), for an avatar of an inbox row or
    /// of a group's member (spec M3-22). A read thread: the check may block.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`] of the row's read.
    pub(crate) fn cached_file(
        &self,
        conn: &ReadConn<'_>,
        hash: Option<&str>,
    ) -> Result<Option<String>, StoreError> {
        let Some(hash) = hash.and_then(ContentHash::parse) else {
            return Ok(None);
        };
        if media_repo::get(conn, hash.as_str())?.is_none() {
            return Ok(None);
        }
        let path = self.cache.path(&hash);
        Ok(path.exists().then(|| path.to_string_lossy().into_owned()))
    }

    /// Whether a server with these facts can download media: anything but
    /// a definite no.
    pub(crate) fn can_download(&self, facts: &ServerFacts) -> Result<(), Reason> {
        match self.caps.can(facts, None, Action::DownloadMedia) {
            Capability::No(reason) => Err(reason),
            Capability::Yes | Capability::Unknown => Ok(()),
        }
    }

    /// Whether a session can read its messages, which asking for a new
    /// link does (`GET …/chats/{chat}/messages/{id}`): by sync's own rule,
    /// [`messages_unreadable`], so NOWEB without its store and GOWS with its
    /// chat or message storage off can't. A store setting is
    /// `Reason::SessionConfig`.
    pub(crate) fn can_read_messages(
        &self,
        server: &ServerFacts,
        config_json: Option<&str>,
    ) -> Result<(), Reason> {
        match messages_unreadable(&self.caps, server, config_json) {
            None => Ok(()),
            Some(Unavailable::Capability(reason)) => Err(reason),
            Some(Unavailable::NowebStore | Unavailable::GowsStorage) => Err(Reason::SessionConfig),
        }
    }
}

/// How one download that nobody asked for ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing was fetched: no media, no link, it waits to be asked for, or
    /// the server isn't connected.
    Skipped,
    /// It had more bytes than it may: it waits to be asked for.
    TooLarge,
    /// The file is here.
    Ready,
    /// The server couldn't download it.
    Failed,
    /// The server can't download media.
    Unavailable,
}

/// The media service. See the module docs. Dropping it stops the downloads
/// that nobody asked for, those that run too.
pub(crate) struct Media {
    inner: Arc<Inner>,
    listener: AbortHandle,
}

impl Drop for Media {
    fn drop(&mut self) {
        // Its downloads go with it: they are in its task's `JoinSet`.
        self.listener.abort();
    }
}

struct Inner {
    changes: Changes,
    servers: WeakServers,
    lookup: MediaLookup,
    clock: Arc<dyn Clock>,
    /// Each server's turns: [`DOWNLOADS_PER_SERVER`] at once.
    turns: Mutex<HashMap<ServerId, Arc<Semaphore>>>,
    /// One fetch of a message at a time.
    messages: Locks<MessageKey>,
    /// One task at a time reads, stores, makes variants of or evicts a file:
    /// a path handed out was there as it was handed out.
    files: Locks<ContentHash>,
    /// The thumbnails and previews made at once.
    thumbs: Arc<Semaphore>,
    /// One eviction at a time.
    evicting: tokio::sync::Mutex<()>,
    /// Each server's downloads now, and the most at once.
    #[cfg(test)]
    in_flight: Mutex<HashMap<ServerId, (usize, usize)>>,
    #[cfg(test)]
    outcomes: broadcast::Sender<(MessageRef, Outcome)>,
    /// How many download tasks the listener started.
    #[cfg(test)]
    eager_tasks: std::sync::atomic::AtomicUsize,
    /// How many thumbnails and previews were made.
    #[cfg(test)]
    variants_made: std::sync::atomic::AtomicUsize,
    /// What the next eviction waits for once it has picked what to evict.
    #[cfg(test)]
    evict_hold: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
}

/// A poisoned lock is recovered: every change is a few map writes.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Async locks by key. A key's lock leaves the map once nobody holds or
/// waits for it.
struct Locks<K> {
    map: Mutex<HashMap<K, Arc<tokio::sync::Mutex<()>>>>,
}

impl<K: Eq + Hash + Clone> Locks<K> {
    fn new() -> Self {
        Self {
            map: Mutex::default(),
        }
    }

    /// Waits for `key`'s lock.
    async fn lock(&self, key: K) -> Held<'_, K> {
        let mutex = {
            let mut map = lock(&self.map);
            // A waiter that was cancelled can leave its lock behind: swept
            // once the map has grown, so a burst doesn't sweep each time.
            if map.len() >= SWEEP_AT {
                map.retain(|_, mutex| Arc::strong_count(mutex) > 1);
            }
            Arc::clone(map.entry(key.clone()).or_default())
        };
        let guard = mutex.lock_owned().await;
        Held {
            locks: self,
            key,
            guard: Some(guard),
        }
    }

    /// How many keys are held or waited for.
    #[cfg(test)]
    fn len(&self) -> usize {
        lock(&self.map).len()
    }
}

/// A key's lock, until it is dropped.
struct Held<'a, K: Eq + Hash> {
    locks: &'a Locks<K>,
    key: K,
    guard: Option<OwnedMutexGuard<()>>,
}

impl<K: Eq + Hash> Drop for Held<'_, K> {
    fn drop(&mut self) {
        let mut map = lock(&self.locks.map);
        drop(self.guard.take());
        // Nobody else holds or waits for it: it goes. A waiter clones it
        // under the map's lock, which is held here.
        if map
            .get(&self.key)
            .is_some_and(|mutex| Arc::strong_count(mutex) == 1)
        {
            map.remove(&self.key);
        }
    }
}

impl Media {
    /// Starts the service: it downloads what `ingested` says came, through
    /// the clients of `servers`, writes through `changes`, and reads the
    /// time from `clock`. What a crash left in the cache's temp folder goes
    /// first.
    pub(crate) async fn start(
        changes: Changes,
        servers: WeakServers,
        lookup: MediaLookup,
        clock: Arc<dyn Clock>,
        ingested: broadcast::Receiver<Ingested>,
    ) -> Self {
        match lookup.cache.clear_temp().await {
            Ok(0) => {}
            Ok(cleared) => tracing::debug!(cleared, "temp files of the media cache were deleted"),
            Err(error) => tracing::debug!(%error, "the media cache's temp folder wasn't cleared"),
        }
        let inner = Arc::new(Inner {
            changes,
            servers,
            lookup,
            clock,
            turns: Mutex::default(),
            messages: Locks::new(),
            files: Locks::new(),
            thumbs: Arc::new(Semaphore::new(THUMBS_AT_ONCE)),
            evicting: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            in_flight: Mutex::default(),
            #[cfg(test)]
            outcomes: broadcast::channel(1024).0,
            #[cfg(test)]
            eager_tasks: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            variants_made: std::sync::atomic::AtomicUsize::new(0),
            #[cfg(test)]
            evict_hold: Mutex::default(),
        });
        let listener = tokio::spawn(listen(Arc::downgrade(&inner), ingested).in_current_span());
        Self {
            inner,
            listener: listener.abort_handle(),
        }
    }

    /// The message's media file, or its `variant`, downloaded first when it
    /// isn't here (R8, R9). Reading it counts as a use, for the cache's
    /// eviction.
    ///
    /// # Errors
    ///
    /// [`MediaError`]: `NotCached` for a message that isn't stored,
    /// `Unavailable` when the server can't download media, or the message
    /// has no working link and its session can't ask for one, and the
    /// download's own errors. A failed download marks the message `Failed`.
    pub(crate) async fn ensure(
        &self,
        msg: MessageRef,
        variant: MediaVariant,
    ) -> Result<MediaFile, MediaError> {
        let span = tracing::debug_span!("media", server = %msg.session.server);
        self.inner.ensure(msg, variant).instrument(span).await
    }

    /// What the avatars share with the downloads (spec M3-17, R4, R6).
    pub(crate) fn pictures(&self) -> Pictures {
        Pictures(Arc::clone(&self.inner))
    }

    /// Evicts the least recently used files while the cache holds more
    /// than its limit, many at a time (spec M3-13, R4): for a limit that
    /// was just lowered.
    ///
    /// # Errors
    ///
    /// [`MediaError::Store`] when the database fails.
    pub(crate) async fn trim(&self) -> Result<(), MediaError> {
        let span = tracing::debug_span!("media");
        self.inner.trim().instrument(span).await
    }

    /// Deletes every cached file with its row (spec M3-13, R6, R7): see
    /// [`App::clear_media_cache`].
    ///
    /// # Errors
    ///
    /// [`MediaError::Store`] when the database fails.
    ///
    /// [`App::clear_media_cache`]: crate::app::App::clear_media_cache
    pub(crate) async fn clear(&self) -> Result<Cleared, MediaError> {
        let span = tracing::debug_span!("media");
        self.inner.clear().instrument(span).await
    }

    /// How each download that nobody asked for ends, from now on.
    #[cfg(test)]
    pub(crate) fn outcomes(&self) -> broadcast::Receiver<(MessageRef, Outcome)> {
        self.inner.outcomes.subscribe()
    }

    /// How many download tasks the listener started so far.
    #[cfg(test)]
    pub(crate) fn eager_tasks(&self) -> usize {
        self.inner
            .eager_tasks
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How many thumbnails and previews were made so far.
    #[cfg(test)]
    pub(crate) fn variants_made(&self) -> usize {
        self.inner
            .variants_made
            .load(std::sync::atomic::Ordering::SeqCst)
    }

    /// How many messages are locked for a fetch now.
    #[cfg(test)]
    pub(crate) fn messages_locked(&self) -> usize {
        self.inner.messages.len()
    }

    /// Holds the next eviction once it has picked what to evict: `held`
    /// fires then, and it goes on when `release` fires or is dropped.
    #[cfg(test)]
    pub(crate) fn hold_next_eviction(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (held, is_held) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *lock(&self.inner.evict_hold) = Some((held, released));
        (is_held, release)
    }

    /// Takes every one of the server's download turns, so its downloads and
    /// avatars wait until the permits are dropped.
    #[cfg(test)]
    pub(crate) async fn hold_turns(&self, server: ServerId) -> Vec<OwnedSemaphorePermit> {
        let mut held = Vec::new();
        for _ in 0..DOWNLOADS_PER_SERVER {
            held.extend(self.inner.turn(server).await.ok());
        }
        held
    }

    /// The most downloads `server` ran at once so far.
    #[cfg(test)]
    pub(crate) fn peak_in_flight(&self, server: ServerId) -> usize {
        lock(&self.inner.in_flight)
            .get(&server)
            .map_or(0, |(_, peak)| *peak)
    }
}

/// Looks at each new message from the socket or a gap-fill (R3), in
/// batches of what came meanwhile, one store read each, and starts a
/// download only for those whose file comes at once. The downloads are its
/// own: they stop with it. It ends with the service or ingest.
async fn listen(inner: Weak<Inner>, mut ingested: broadcast::Receiver<Ingested>) {
    let mut downloads = JoinSet::new();
    loop {
        let received = tokio::select! {
            received = ingested.recv() => received,
            // A download that ended goes from the set.
            Some(_) = downloads.join_next() => continue,
        };
        let mut batch = match received {
            Ok(signal) => vec![signal],
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                tracing::debug!(
                    missed,
                    "media missed new messages: they load when asked for"
                );
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => return,
        };
        while batch.len() < EAGER_BATCH {
            match ingested.try_recv() {
                Ok(signal) => batch.push(signal),
                Err(broadcast::error::TryRecvError::Lagged(missed)) => {
                    tracing::debug!(
                        missed,
                        "media missed new messages: they load when asked for"
                    );
                }
                Err(_) => break,
            }
        }
        batch.retain(|signal| {
            signal.inserted && matches!(signal.origin, Origin::Live | Origin::GapFill)
        });
        if batch.is_empty() {
            continue;
        }
        let Some(inner) = inner.upgrade() else {
            return;
        };
        for (msg, work) in inner.sort(batch).await {
            let cap = match work {
                Ok(cap) => cap,
                Err(outcome) => {
                    inner.tell_outcome(msg, outcome);
                    continue;
                }
            };
            #[cfg(test)]
            inner
                .eager_tasks
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let task_inner = Arc::clone(&inner);
            let span = tracing::debug_span!("media", server = %msg.session.server);
            downloads.spawn(
                async move {
                    let outcome = task_inner.eager_fetch(&msg, cap).await;
                    task_inner.tell_outcome(msg, outcome);
                }
                .instrument(span),
            );
        }
    }
}

/// A message's file that is in the cache, with its row.
struct Here {
    hash: ContentHash,
    row: MediaRow,
}

/// A file that was downloaded, not placed yet, and where from.
struct Fetched {
    sealed: Sealed,
    /// The response's `Content-Type`.
    content_type: Option<String>,
    /// The payload's MIME type, from the fallback's when it ran.
    mime: Option<String>,
    /// The URL it came from: for `media.source_url` only.
    source: Url,
}

/// A new message, as the listener reads it.
struct Arrived {
    msg: MessageRef,
    has_media: bool,
    kind: MessageKind,
    media: Option<WaMedia>,
}

/// One download of a server in flight, for the tests' peak.
#[cfg(test)]
struct InFlight<'a> {
    inner: &'a Inner,
    server: ServerId,
}

#[cfg(test)]
impl<'a> InFlight<'a> {
    fn enter(inner: &'a Inner, server: ServerId) -> Self {
        let mut counts = lock(&inner.in_flight);
        let (now, peak) = counts.entry(server).or_default();
        *now += 1;
        *peak = (*peak).max(*now);
        Self { inner, server }
    }
}

#[cfg(test)]
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if let Some((now, _)) = lock(&self.inner.in_flight).get_mut(&self.server) {
            *now = now.saturating_sub(1);
        }
    }
}

/// The query param WAHA takes a key in.
const KEY_PARAM: &str = "x-api-key";

/// The link as `media.source_url` keeps it: without any key in its query
/// (CLAUDE.md: keys never go into the database).
fn stored_link(url: &Url) -> String {
    let has_key = url
        .query_pairs()
        .any(|(name, _)| name.eq_ignore_ascii_case(KEY_PARAM));
    if !has_key {
        return url.to_string();
    }
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(name, _)| !name.eq_ignore_ascii_case(KEY_PARAM))
        .map(|(name, value)| (name.into_owned(), value.into_owned()))
        .collect();
    let mut url = url.clone();
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept);
    }
    url.to_string()
}

/// The kind of media a stored message's kind is.
fn media_kind(kind: MessageKind) -> MediaKind {
    match kind {
        MessageKind::Image => MediaKind::Image,
        MessageKind::Sticker => MediaKind::Sticker,
        MessageKind::Voice => MediaKind::Voice,
        MessageKind::Audio => MediaKind::Audio,
        MessageKind::Video => MediaKind::Video,
        MessageKind::Document => MediaKind::Document,
        _ => MediaKind::Other,
    }
}

/// Whether a kind has a thumbnail and a preview, and a size in pixels.
fn is_picture(kind: MessageKind) -> bool {
    matches!(kind, MessageKind::Image | MessageKind::Sticker)
}

/// The stored payload's media. On a store thread: the payload can be big.
fn payload_media(message: &StoredMessage) -> Option<WaMedia> {
    let raw = message.message.raw_json.as_deref()?;
    serde_json::from_str::<WaMessage>(raw).ok()?.media
}

/// Whether a download failed because its link is dead: 404 or 410.
fn is_dead(error: &MediaError) -> bool {
    matches!(error, MediaError::Api(error) if matches!(error.status(), Some(404 | 410)))
}

/// Whether `media` says that the server's download failed.
fn has_error(media: &WaMedia) -> bool {
    media.error.as_ref().is_some_and(|error| !error.is_null())
}

/// The cache's size limit, by the setting.
pub(crate) fn cache_max(setting: Option<&Value>) -> u64 {
    setting
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_CACHE_MAX_BYTES)
}

/// A path as the UI gets it.
fn shown(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

impl Inner {
    /// The time now, in Unix seconds.
    fn now(&self) -> i64 {
        unix_ms(self.clock.now()) / 1000
    }

    /// Logs how a download that nobody asked for ended, and tells the tests.
    fn tell_outcome(&self, msg: MessageRef, outcome: Outcome) {
        tracing::debug!(?outcome, "a download that nobody asked for ended");
        #[cfg(test)]
        let _ = self.outcomes.send((msg, outcome));
        #[cfg(not(test))]
        let _ = msg;
    }

    /// What to do with each new message of a batch (R3): the most bytes to
    /// fetch, or how it ended without a fetch. One store read for the batch.
    async fn sort(&self, batch: Vec<Ingested>) -> Vec<(MessageRef, Result<u64, Outcome>)> {
        let pks: Vec<_> = batch.iter().map(|signal| signal.pk).collect();
        let read = self.changes.store.read(move |conn| {
            let mut arrived = Vec::with_capacity(pks.len());
            for pk in pks {
                let row = match messages::get_by_pk(conn, pk) {
                    Ok(row) => row,
                    // Gone since, as with its session.
                    Err(StoreError::NotFound) => continue,
                    Err(error) => return Err(error),
                };
                let media = if row.message.has_media {
                    payload_media(&row)
                } else {
                    None
                };
                arrived.push(Arrived {
                    msg: MessageRef {
                        session: row.message.session.clone(),
                        id: row.message.id.clone(),
                    },
                    has_media: row.message.has_media,
                    kind: MessageKind::from_stored(&row.message.kind),
                    media,
                });
            }
            let auto_video = settings::get(conn, AUTO_DOWNLOAD_VIDEO)? == Some(Value::Bool(true));
            let max = cache_max(settings::get(conn, CACHE_MAX_BYTES)?.as_ref());
            Ok((arrived, auto_video, max))
        });
        let (arrived, auto_video, max) = match read.await {
            Ok(read) => read,
            Err(error) => {
                tracing::debug!(%error, "new messages' media wasn't read");
                return Vec::new();
            }
        };
        let mut can = HashMap::new();
        let mut sorted = Vec::with_capacity(arrived.len());
        for arrived in arrived {
            let work = match eager_cap(&arrived, auto_video, max) {
                Err(outcome) => Err(outcome),
                Ok(cap) => {
                    let session = arrived.msg.session.clone();
                    if !can.contains_key(&session) {
                        let answer = self.can_download(&session).await;
                        can.insert(session.clone(), answer.map(|answer| answer.is_ok()));
                    }
                    match can.get(&session) {
                        Some(Ok(true)) => Ok(cap),
                        Some(Ok(false)) => Err(Outcome::Unavailable),
                        _ => Err(Outcome::Skipped),
                    }
                }
            };
            sorted.push((arrived.msg, work));
        }
        sorted
    }

    /// Fetches a new message's file, at most `cap` bytes, and says how it
    /// ended.
    async fn eager_fetch(&self, msg: &MessageRef, cap: u64) -> Outcome {
        match self.obtain(msg, Some(cap), false).await {
            Ok(_) => Outcome::Ready,
            Err(MediaError::TooLarge) => Outcome::TooLarge,
            Err(MediaError::Unavailable(_)) => Outcome::Unavailable,
            Err(error) if error.is_failure() => Outcome::Failed,
            Err(error) => {
                tracing::debug!(%error, "a new message's media wasn't downloaded");
                Outcome::Skipped
            }
        }
    }

    /// Whether the session's server can download media: `Err` from the
    /// store, `Ok(Err(reason))` when it can't.
    async fn can_download(&self, session: &SessionKey) -> Result<Result<(), Reason>, MediaError> {
        let Some(servers) = self.servers.upgrade() else {
            return Err(MediaError::NotConnected);
        };
        let facts = servers.facts(session.clone()).await?;
        Ok(match facts {
            Some((server, _)) => self.lookup.can_download(&server),
            // Not stored: nothing says it can't.
            None => Ok(()),
        })
    }

    async fn ensure(
        &self,
        msg: MessageRef,
        variant: MediaVariant,
    ) -> Result<MediaFile, MediaError> {
        // Once fetched, the file is there, unless an eviction took it at
        // once: then it is fetched once more.
        for _ in 0..3 {
            let (stored, media) = self.message(&msg).await?.ok_or(MediaError::NotCached)?;
            if !stored.message.has_media {
                return Err(MediaError::NoMedia);
            }
            let kind = MessageKind::from_stored(&stored.message.kind);
            if variant != MediaVariant::Original && !is_picture(kind) {
                return Err(MediaError::NoVariant);
            }
            if let Some(hash) = stored
                .message
                .media_hash
                .as_deref()
                .and_then(ContentHash::parse)
            {
                let file = self.files.lock(hash.clone()).await;
                if let Some(here) = self.here(&hash, &file).await? {
                    let (key, now) = (hash.to_string(), self.now());
                    self.changes
                        .store
                        .write(move |conn| media_repo::touch(conn, &key, now))
                        .await?;
                    return match variant {
                        MediaVariant::Original => Ok(self.original(&here)),
                        MediaVariant::Thumb => {
                            self.variant(&msg, &here, Variant::Thumb, &file).await
                        }
                        MediaVariant::Preview => {
                            self.variant(&msg, &here, Variant::Preview, &file).await
                        }
                    };
                }
            }
            if let Err(reason) = self.can_download(&msg.session).await? {
                return Err(MediaError::Unavailable(reason));
            }
            // A retry asks for a new link (R7): the old one can be dead for
            // good, as an S3 link that expired answers 403.
            let fresh = self.lookup.failed.contains(&msg.session, &msg.id)
                || media.as_ref().is_some_and(has_error);
            self.obtain(&msg, None, fresh).await?;
        }
        Err(MediaError::Cache(CacheError::Io(std::io::Error::other(
            "the file was evicted as it came",
        ))))
    }

    /// The original as the UI gets it: where the cache has it now.
    fn original(&self, here: &Here) -> MediaFile {
        MediaFile {
            path: shown(&self.lookup.cache.path(&here.hash)),
            width: here.row.width,
            height: here.row.height,
            bytes: here.row.bytes.unwrap_or_default(),
            mime: here.row.mime.clone(),
        }
    }

    /// The stored message, if any, and its payload's media, read on a store
    /// thread.
    async fn message(
        &self,
        msg: &MessageRef,
    ) -> Result<Option<(StoredMessage, Option<WaMedia>)>, MediaError> {
        let (session, id) = (msg.session.clone(), msg.id.clone());
        Ok(self
            .changes
            .store
            .read(move |conn| {
                Ok(messages::get(conn, &session, &id)?.map(|stored| {
                    let media = payload_media(&stored);
                    (stored, media)
                }))
            })
            .await?)
    }

    /// The file with this hash, when its row is stored and the file is
    /// there. `_file` is the file's lock, which the caller holds.
    async fn here(
        &self,
        hash: &ContentHash,
        _file: &Held<'_, ContentHash>,
    ) -> Result<Option<Here>, MediaError> {
        let key = hash.to_string();
        let row = self
            .changes
            .store
            .read(move |conn| media_repo::get(conn, &key))
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        // Deleted behind the cache's back: it is fetched again.
        if !tokio::fs::try_exists(self.lookup.cache.path(hash))
            .await
            .unwrap_or(false)
        {
            return Ok(None);
        }
        Ok(Some(Here {
            hash: hash.clone(),
            row,
        }))
    }

    /// Makes sure the message's file is here, fetching it with at most `cap`
    /// bytes (and the cache's limit), or asking for a new link first when
    /// `fresh`. One message is fetched once at a time: whoever waited finds
    /// the file. A failure on the server's side makes the media `Failed`,
    /// with a patch (R7).
    async fn obtain(
        &self,
        msg: &MessageRef,
        cap: Option<u64>,
        fresh: bool,
    ) -> Result<(), MediaError> {
        let _message = self
            .messages
            .lock((msg.session.clone(), msg.id.clone()))
            .await;
        let session = msg.session.clone();
        let (key, id) = (session.clone(), msg.id.clone());
        let read = self.changes.store.read(move |conn| {
            let stored = messages::get(conn, &key, &id)?.map(|stored| {
                let media = payload_media(&stored);
                (stored, media)
            });
            let max = settings::get(conn, CACHE_MAX_BYTES)?;
            Ok((stored, cache_max(max.as_ref())))
        });
        let (stored, max) = read.await?;
        let (stored, media) = stored.ok_or(MediaError::NotCached)?;
        // A download that failed while this one waited for the lock makes
        // this one a retry, which asks for a new link.
        let fresh = fresh || self.lookup.failed.contains(&msg.session, &msg.id);
        if let Some(hash) = stored
            .message
            .media_hash
            .as_deref()
            .and_then(ContentHash::parse)
        {
            let file = self.files.lock(hash.clone()).await;
            if self.here(&hash, &file).await?.is_some() {
                return Ok(());
            }
        }
        let limit = cap.map_or(max, |cap| cap.min(max));
        let fetched = {
            let _turn = self.turn(session.server).await?;
            #[cfg(test)]
            let _flight = InFlight::enter(self, session.server);
            self.fetch(msg, media.as_ref(), limit, fresh).await
        };
        match fetched {
            Ok(fetched) => {
                let kind = MessageKind::from_stored(&stored.message.kind);
                let hash = self.store(msg, kind, fetched).await?;
                self.lookup.failed.remove(msg);
                self.lookup.dead.remove(msg);
                if let Err(error) = self.evict(&hash).await {
                    tracing::debug!(%error, "the media cache wasn't evicted");
                }
                Ok(())
            }
            Err(error) => {
                if error.is_failure() {
                    self.lookup.failed.insert(msg);
                    self.tell_patch(msg).await;
                } else if matches!(error, MediaError::Unavailable(_)) {
                    // Nothing can fetch it now: not a failure a retry fixes.
                    self.lookup.failed.remove(msg);
                    self.lookup.dead.insert(msg);
                    self.tell_patch(msg).await;
                }
                Err(error)
            }
        }
    }

    /// Waits for one of the server's [`DOWNLOADS_PER_SERVER`] turns.
    async fn turn(&self, server: ServerId) -> Result<OwnedSemaphorePermit, MediaError> {
        let turns = Arc::clone(
            lock(&self.turns)
                .entry(server)
                .or_insert_with(|| Arc::new(Semaphore::new(DOWNLOADS_PER_SERVER))),
        );
        // Never closed: the semaphore is only ever dropped.
        turns
            .acquire_owned()
            .await
            .map_err(|_| MediaError::NotConnected)
    }

    /// Downloads the file (R6, R7):
    ///
    /// - First, the payload's link. Only when it is dead (404 or 410) is the
    ///   session asked whether it can read messages, and then a new link
    ///   asked for. A session that can't has nothing else: `Unavailable`.
    /// - Without a link, or for a retry (`fresh`), a new link is asked for
    ///   when the session can read messages. When it can't, the payload's
    ///   link is all there is, and without one, or with a dead one, the
    ///   media is `Unavailable`.
    /// - A retry whose ask failed on the server's side tries the payload's
    ///   link once more. One whose ask brought a link that failed doesn't:
    ///   it is likely the same link.
    async fn fetch(
        &self,
        msg: &MessageRef,
        media: Option<&WaMedia>,
        limit: u64,
        fresh: bool,
    ) -> Result<Fetched, MediaError> {
        let client = self.client(msg.session.server).await?;
        let mime = media.and_then(|media| media.mimetype.clone());
        let link = media.and_then(|media| media.url.as_deref());
        let with_mime = |fetched: Fetched, mime: Option<String>| Fetched { mime, ..fetched };
        match (fresh, link) {
            (false, Some(link)) => match self.download(&client, link, limit).await {
                Err(error) if is_dead(&error) => {
                    if let Err(reason) = self.can_read_messages(&msg.session).await? {
                        return Err(MediaError::Unavailable(reason));
                    }
                    tracing::debug!("the media link expired: asking for it again");
                    let (new_link, new_mime) = self.new_link(&client, msg).await?;
                    let fetched = self.download(&client, &new_link, limit).await?;
                    Ok(with_mime(fetched, new_mime.or(mime)))
                }
                result => result.map(|fetched| with_mime(fetched, mime)),
            },
            (_, link) => {
                if let Err(reason) = self.can_read_messages(&msg.session).await? {
                    let Some(link) = link else {
                        return Err(MediaError::Unavailable(reason));
                    };
                    return match self.download(&client, link, limit).await {
                        Err(error) if is_dead(&error) => Err(MediaError::Unavailable(reason)),
                        result => result.map(|fetched| with_mime(fetched, mime)),
                    };
                }
                match (self.new_link(&client, msg).await, link) {
                    (Ok((new_link, new_mime)), _) => {
                        let fetched = self.download(&client, &new_link, limit).await?;
                        Ok(with_mime(fetched, new_mime.or(mime)))
                    }
                    // The ask failed on the server's side: the payload's
                    // link is worth one more try.
                    (Err(asked), Some(link)) if asked.is_failure() => {
                        tracing::debug!("asking for a new link failed: trying the old one");
                        match self.download(&client, link, limit).await {
                            Ok(fetched) => Ok(with_mime(fetched, mime)),
                            Err(error) if error.is_failure() => Err(asked),
                            Err(error) => {
                                tracing::debug!(%error, "the old link failed too");
                                Err(error)
                            }
                        }
                    }
                    (Err(asked), _) => Err(asked),
                }
            }
        }
    }

    /// Whether the session can read its messages: see
    /// [`MediaLookup::can_read_messages`]. `Ok(Ok(()))` too for a session
    /// that isn't stored.
    async fn can_read_messages(
        &self,
        session: &SessionKey,
    ) -> Result<Result<(), Reason>, MediaError> {
        let key = session.clone();
        let read = self.changes.store.read(move |conn| {
            let server = stored_servers::get(conn, key.server)?;
            let row = stored_sessions::get(conn, &key)?;
            Ok(server.zip(row))
        });
        Ok(match read.await? {
            Some((server, row)) => self
                .lookup
                .can_read_messages(&ServerFacts::of(&server), row.config_json.as_deref()),
            None => Ok(()),
        })
    }

    /// The fallback (R6): asks for the message again with its media, which
    /// WAHA downloads first, and returns its new link and MIME type. An
    /// error here is the ask's: the server's answer, its `media.error`, or
    /// no link in it.
    async fn new_link(
        &self,
        client: &WahaClient,
        msg: &MessageRef,
    ) -> Result<(String, Option<String>), MediaError> {
        let again = client
            .message(&msg.session.name, msg.id.chat(), &msg.id, true)
            .await
            .map_err(MediaError::Api)?;
        let media = again.media.ok_or(MediaError::Failed)?;
        if has_error(&media) {
            return Err(MediaError::Failed);
        }
        let link = media.url.ok_or(MediaError::Failed)?;
        Ok((link, media.mimetype))
    }

    /// The server's client, while it is connected.
    async fn client(&self, server: ServerId) -> Result<WahaClient, MediaError> {
        let servers = self.servers.upgrade().ok_or(MediaError::NotConnected)?;
        servers.client(server).await.ok_or(MediaError::NotConnected)
    }

    /// Downloads `link` into a temp file of the cache, with at most `limit`
    /// bytes.
    async fn download(
        &self,
        client: &WahaClient,
        link: &str,
        limit: u64,
    ) -> Result<Fetched, MediaError> {
        let resolved =
            url_rules::resolve(client.base_url(), link).map_err(|_| MediaError::BadLink)?;
        let source = resolved.url.clone();
        let mut body = client
            .get_file(resolved.url)
            .await
            .map_err(MediaError::Api)?;
        if body.content_length().is_some_and(|length| length > limit) {
            return Err(MediaError::TooLarge);
        }
        let content_type = body.content_type().map(str::to_owned);
        let mut incoming = self.lookup.cache.incoming(Some(limit)).await?;
        while let Some(chunk) = body.chunk().await.map_err(MediaError::Api)? {
            incoming.write(&chunk).await?;
        }
        let sealed = incoming.seal().await?;
        tracing::debug!(
            hash = sealed.hash().short(),
            bytes = sealed.bytes(),
            same_origin = resolved.same_origin,
            "a media file came"
        );
        Ok(Fetched {
            sealed,
            content_type,
            mime: None,
            source,
        })
    }

    /// Puts the file in the cache under its hash, stores its row and links
    /// the message to it, holding the file's lock, then tells the UI: the
    /// message's patch and `MediaReady` (R1, R10). A new file whose row
    /// couldn't be stored is deleted again.
    async fn store(
        &self,
        msg: &MessageRef,
        kind: MessageKind,
        fetched: Fetched,
    ) -> Result<ContentHash, MediaError> {
        let Fetched {
            sealed,
            content_type,
            mime,
            source,
        } = fetched;
        let hash = sealed.hash().clone();
        let _file = self.files.lock(hash.clone()).await;
        let stored = sealed.place().await?;
        let (width, height) = if is_picture(kind) {
            let path = stored.path.clone();
            match tokio::task::spawn_blocking(move || thumbs::dimensions(&path)).await {
                Ok(Ok((width, height))) => (Some(width), Some(height)),
                _ => (None, None),
            }
        } else {
            (None, None)
        };
        let path = shown(&stored.path);
        let now = self.now();
        let row = MediaRow {
            hash: hash.to_string(),
            mime: mime.or(content_type),
            bytes: Some(i64::try_from(stored.bytes).unwrap_or(i64::MAX)),
            path: Some(path.clone()),
            width,
            height,
            duration_ms: None,
            source_url: Some(stored_link(&source)),
            last_access_at: Some(now),
        };
        let ready = UiEvent::MediaReady {
            msg: msg.clone(),
            variant: MediaVariant::Original,
            path,
            width,
            height,
        };
        let (session, id) = (msg.session.clone(), msg.id.clone());
        let written = self
            .changes
            .write(move |conn| {
                media_repo::upsert(conn, &row)?;
                // The most recently used, also among the rows of its second.
                media_repo::touch(conn, &row.hash, now)?;
                messages::set_media_hash(conn, &session, &id, Some(row.hash.as_str()))?;
                let message = messages::get(conn, &session, &id)?.ok_or(StoreError::NotFound)?;
                let reactions = reactions::list(conn, message.pk)?;
                // The patch first: once the UI hears of the file, the
                // message says it is ready.
                Ok((
                    (),
                    vec![UiEvent::MessagePatch { message, reactions }, ready],
                ))
            })
            .await;
        if let Err(error) = written {
            // No row would ever count or evict it.
            if stored.new {
                let _ = tokio::fs::remove_file(&stored.path).await;
            }
            return Err(error.into());
        }
        Ok(hash)
    }

    /// Puts a picture in the cache under its hash and stores its row, the
    /// most recently used, holding the file's lock (spec M3-17, R4). No
    /// message links it, and the UI hears nothing here: the avatar's owner
    /// does. A new file whose row couldn't be stored, or that isn't a
    /// picture ([`MediaError::NotAPicture`]), is deleted again. Then the
    /// cache evicts to its limit.
    async fn store_picture(&self, fetched: Fetched) -> Result<String, MediaError> {
        let Fetched {
            sealed,
            content_type,
            mime,
            source,
        } = fetched;
        let hash = sealed.hash().clone();
        {
            let _file = self.files.lock(hash.clone()).await;
            let stored = sealed.place().await?;
            let path = stored.path.clone();
            let (width, height) =
                match tokio::task::spawn_blocking(move || thumbs::dimensions(&path)).await {
                    Ok(Ok((width, height))) => (Some(width), Some(height)),
                    // Not the avatar, or not known to be one: the caller
                    // tries the next link (PR #251 review). A check that
                    // stopped is the cache's own failure.
                    checked => {
                        if stored.new {
                            let _ = tokio::fs::remove_file(&stored.path).await;
                        }
                        return Err(match checked {
                            Ok(_) => MediaError::NotAPicture,
                            Err(_) => MediaError::Cache(CacheError::Io(std::io::Error::other(
                                "the picture check stopped",
                            ))),
                        });
                    }
                };
            let now = self.now();
            let row = MediaRow {
                hash: hash.to_string(),
                mime: mime.or(content_type),
                bytes: Some(i64::try_from(stored.bytes).unwrap_or(i64::MAX)),
                path: Some(shown(&stored.path)),
                width,
                height,
                duration_ms: None,
                source_url: Some(stored_link(&source)),
                last_access_at: Some(now),
            };
            let written = self
                .changes
                .store
                .write(move |conn| {
                    media_repo::upsert(conn, &row)?;
                    media_repo::touch(conn, &row.hash, now)?;
                    Ok(())
                })
                .await;
            if let Err(error) = written {
                // No row would ever count or evict it.
                if stored.new {
                    let _ = tokio::fs::remove_file(&stored.path).await;
                }
                return Err(error.into());
            }
        }
        if let Err(error) = self.evict(&hash).await {
            tracing::debug!(%error, "the media cache wasn't evicted");
        }
        Ok(hash.to_string())
    }

    /// Tells the UI the message as it is stored now, for a failure (R10).
    async fn tell_patch(&self, msg: &MessageRef) {
        let (session, id) = (msg.session.clone(), msg.id.clone());
        let read = self.changes.store.read(move |conn| {
            let Some(message) = messages::get(conn, &session, &id)? else {
                return Ok(None);
            };
            let reactions = reactions::list(conn, message.pk)?;
            Ok(Some(UiEvent::MessagePatch { message, reactions }))
        });
        match read.await {
            Ok(Some(patch)) => self.changes.tell_after(vec![patch]),
            Ok(None) => {}
            Err(error) => tracing::debug!(%error, "a failed download's message wasn't read"),
        }
    }

    /// The file's `variant`, made when it isn't there (R9), with the
    /// original's size. A new one is told as `MediaReady`. `_file` is the
    /// file's lock, which the caller holds: two messages with the same bytes
    /// share it.
    async fn variant(
        &self,
        msg: &MessageRef,
        here: &Here,
        variant: Variant,
        _file: &Held<'_, ContentHash>,
    ) -> Result<MediaFile, MediaError> {
        let path = self.lookup.cache.variant_path(&here.hash, variant);
        let (width, height) = (here.row.width, here.row.height);
        if let Ok(metadata) = tokio::fs::metadata(&path).await {
            return Ok(MediaFile {
                mime: Some(sniff(&path).await.mime().to_owned()),
                path: shown(&path),
                width,
                height,
                bytes: i64::try_from(metadata.len()).unwrap_or(i64::MAX),
            });
        }
        // A whole image is decoded for it: a few at a time (review M4). The
        // decode holds its turn, also when this call is cancelled.
        let turn = Arc::clone(&self.thumbs)
            .acquire_owned()
            .await
            .map_err(|_| MediaError::NotConnected)?;
        let temp = self.lookup.cache.temp_path().await?;
        let (source, made_at) = (self.lookup.cache.path(&here.hash), temp.clone());
        let made = tokio::task::spawn_blocking(move || {
            let made = thumbs::make(&source, &made_at, variant);
            drop(turn);
            made
        })
        .await
        .map_err(|_| {
            MediaError::Cache(CacheError::Io(std::io::Error::other(
                "the thumbnail task stopped",
            )))
        })?
        .map_err(MediaError::Thumb)?;
        #[cfg(test)]
        self.variants_made
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.lookup
            .cache
            .place_variant(&temp, &here.hash, variant)
            .await?;
        let bytes = tokio::fs::metadata(&path)
            .await
            .map_err(|error| MediaError::Cache(CacheError::Io(error)))?
            .len();
        // The original's size, when the download couldn't read it.
        let (width, height) = match (width, height) {
            (Some(width), Some(height)) => (Some(width), Some(height)),
            _ => (Some(made.width), Some(made.height)),
        };
        let file = MediaFile {
            path: shown(&path),
            width,
            height,
            bytes: i64::try_from(bytes).unwrap_or(i64::MAX),
            mime: Some(made.format.mime().to_owned()),
        };
        tracing::debug!(
            hash = here.hash.short(),
            ?variant,
            bytes,
            "a media variant was made"
        );
        self.changes.tell_after(vec![UiEvent::MediaReady {
            msg: msg.clone(),
            variant: match variant {
                Variant::Thumb => MediaVariant::Thumb,
                Variant::Preview => MediaVariant::Preview,
            },
            path: file.path.clone(),
            width,
            height,
        }]);
        Ok(file)
    }

    /// The least recently used row that isn't `skipped`, while the cache
    /// holds more than its limit.
    async fn over_the_limit(
        &self,
        skipped: &HashSet<String>,
    ) -> Result<Option<MediaRow>, MediaError> {
        let page = skipped.len() + 1;
        let read = self.changes.store.read(move |conn| {
            let max = cache_max(settings::get(conn, CACHE_MAX_BYTES)?.as_ref());
            let total = media_repo::total_bytes(conn)?;
            let oldest = media_repo::oldest(conn, page)?;
            Ok((max, total, oldest))
        });
        let (max, total, oldest) = read.await?;
        if total <= i64::try_from(max).unwrap_or(i64::MAX) {
            return Ok(None);
        }
        Ok(oldest.into_iter().find(|row| !skipped.contains(&row.hash)))
    }

    /// Deletes the least recently used files, with their rows, one at a
    /// time while the cache holds more than its limit (R2). `keep` was just
    /// written, and a file the OS won't delete now stays until the next
    /// time. Each file goes holding its lock, and only while it is still the
    /// least recently used: one that was used meanwhile stays.
    async fn evict(&self, keep: &ContentHash) -> Result<(), MediaError> {
        let _one = self.evicting.lock().await;
        let mut skipped: HashSet<String> = HashSet::from([keep.to_string()]);
        while let Some(picked) = self.over_the_limit(&skipped).await? {
            #[cfg(test)]
            self.hold_eviction().await;
            let Some(hash) = ContentHash::parse(&picked.hash) else {
                // Not a name the cache gave: there is no file to delete.
                let key = picked.hash.clone();
                self.changes
                    .store
                    .write(move |conn| media_repo::delete(conn, &key))
                    .await?;
                continue;
            };
            let _file = self.files.lock(hash.clone()).await;
            let still = self.over_the_limit(&skipped).await?;
            if still.is_none_or(|row| row.hash != picked.hash) {
                continue;
            }
            if let Err(error) = self.lookup.cache.remove(&hash).await {
                tracing::debug!(%error, "a cached file stays for now");
                skipped.insert(picked.hash);
                continue;
            }
            let key = picked.hash.clone();
            self.changes
                .store
                .write(move |conn| media_repo::delete(conn, &key))
                .await?;
            tracing::debug!(
                hash = hash.short(),
                bytes = picked.bytes,
                "a cached file was evicted"
            );
        }
        Ok(())
    }
}

/// What the avatars share with the media service (spec M3-17): each
/// server's [`DOWNLOADS_PER_SERVER`] turns and client, and the cache, with
/// its URL rules: the key goes to the server's own origin only.
#[derive(Clone)]
pub(crate) struct Pictures(Arc<Inner>);

impl Pictures {
    /// Waits for one of the server's turns, which downloads use too (R6).
    pub(crate) async fn turn(&self, server: ServerId) -> Result<OwnedSemaphorePermit, MediaError> {
        self.0.turn(server).await
    }

    /// The server's client, while it is connected.
    pub(crate) async fn client(&self, server: ServerId) -> Result<WahaClient, MediaError> {
        self.0.client(server).await
    }

    /// Whether the cache's file with this hash is there (spec M3-17, review
    /// N3).
    pub(crate) async fn exists(&self, hash: &str) -> bool {
        let Some(hash) = ContentHash::parse(hash) else {
            return false;
        };
        tokio::fs::try_exists(self.0.lookup.cache.path(&hash))
            .await
            .unwrap_or(false)
    }

    /// Downloads the picture at `link` with `client`, at most
    /// [`PICTURE_MAX_BYTES`], into the cache, and stores its row: the most
    /// recently used. `turn` is one of the server's turns: it goes once the
    /// bytes are here, as storing them takes none (review L4). Returns its
    /// hash. The cache then evicts to its limit, as after any download.
    pub(crate) async fn download(
        &self,
        client: &WahaClient,
        link: &str,
        turn: OwnedSemaphorePermit,
    ) -> Result<String, MediaError> {
        let fetched = self.0.download(client, link, PICTURE_MAX_BYTES).await;
        drop(turn);
        self.0.store_picture(fetched?).await
    }
}

/// What [`Inner::remove_files`] did.
#[derive(Default)]
struct Removed {
    /// The deleted files' sizes, summed.
    freed_bytes: u64,
    /// The files the OS wouldn't delete now: they stay with their rows.
    skipped: Vec<String>,
}

impl Inner {
    /// Waits while a test holds the eviction that has picked what to evict:
    /// see [`Media::hold_next_eviction`].
    #[cfg(test)]
    async fn hold_eviction(&self) {
        let hold = lock(&self.evict_hold).take();
        if let Some((held, release)) = hold {
            let _ = held.send(());
            let _ = release.await;
        }
    }

    /// The least recently used rows, at most [`REMOVE_BATCH`], whose files
    /// take the cache down to its limit, but for `skipped`. Empty while it
    /// holds no more than its limit.
    async fn over_by(&self, skipped: &HashSet<String>) -> Result<Vec<MediaRow>, MediaError> {
        let page = skipped.len() + REMOVE_BATCH;
        let read = self.changes.store.read(move |conn| {
            let max = cache_max(settings::get(conn, CACHE_MAX_BYTES)?.as_ref());
            let total = media_repo::total_bytes(conn)?;
            let oldest = media_repo::oldest(conn, page)?;
            Ok((max, total, oldest))
        });
        let (max, total, oldest) = read.await?;
        let mut over = total.saturating_sub(i64::try_from(max).unwrap_or(i64::MAX));
        let mut picked = Vec::new();
        for row in oldest {
            if over <= 0 || picked.len() == REMOVE_BATCH {
                break;
            }
            if skipped.contains(&row.hash) {
                continue;
            }
            over = over.saturating_sub(row.bytes.unwrap_or(0));
            picked.push(row);
        }
        Ok(picked)
    }

    /// Evicts the least recently used files while the cache holds more than
    /// its limit, [`REMOVE_BATCH`] at a time (spec M3-13, R4). A file used
    /// after it was picked, and before its lock was taken, is the most
    /// recently used now: it stays. One the OS won't delete now stays with
    /// its row, until the next eviction.
    async fn trim(&self) -> Result<(), MediaError> {
        let _one = self.evicting.lock().await;
        let mut skipped = HashSet::new();
        let mut freed = 0;
        loop {
            let picked = self.over_by(&skipped).await?;
            if picked.is_empty() {
                break;
            }
            #[cfg(test)]
            self.hold_eviction().await;
            let files = self.lock_files(&picked).await;
            // No file is used while its lock is held: what is still picked
            // now goes.
            let still: HashSet<String> = self
                .over_by(&skipped)
                .await?
                .into_iter()
                .map(|row| row.hash)
                .collect();
            let picked = picked
                .into_iter()
                .filter(|row| still.contains(&row.hash))
                .collect();
            let removed = self.remove_files(picked, files).await?;
            freed += removed.freed_bytes;
            skipped.extend(removed.skipped);
        }
        tracing::debug!(
            freed,
            skipped = skipped.len(),
            "the media cache was evicted to its limit"
        );
        Ok(())
    }

    /// Deletes every cached file with its row, [`REMOVE_BATCH`] at a time
    /// (spec M3-13, R6, R7), then forgets the avatars whose file went. A
    /// file that comes meanwhile goes too. One the OS won't delete now stays
    /// with its row, and is counted.
    async fn clear(&self) -> Result<Cleared, MediaError> {
        let _one = self.evicting.lock().await;
        let mut skipped: HashSet<String> = HashSet::new();
        let mut cleared = Cleared::default();
        loop {
            let page = skipped.len() + REMOVE_BATCH;
            let oldest = self
                .changes
                .store
                .read(move |conn| media_repo::oldest(conn, page))
                .await?;
            let batch: Vec<MediaRow> = oldest
                .into_iter()
                .filter(|row| !skipped.contains(&row.hash))
                .take(REMOVE_BATCH)
                .collect();
            if batch.is_empty() {
                break;
            }
            let files = self.lock_files(&batch).await;
            let removed = self.remove_files(batch, files).await?;
            cleared.freed_bytes += removed.freed_bytes;
            cleared.skipped_files += u64::try_from(removed.skipped.len()).unwrap_or(u64::MAX);
            skipped.extend(removed.skipped);
        }
        // So they load again (R6).
        self.changes
            .write(|conn| {
                let mut chats = Vec::new();
                for (session, chat_id) in media_repo::forget_lost_avatars(conn)? {
                    chats.extend(chats_repo::get(conn, &session, &chat_id)?);
                }
                let events = if chats.is_empty() {
                    Vec::new()
                } else {
                    vec![UiEvent::ChatsUpsert { chats }]
                };
                Ok(((), events))
            })
            .await?;
        tracing::debug!(
            freed = cleared.freed_bytes,
            skipped = cleared.skipped_files,
            "the media cache was cleared"
        );
        Ok(cleared)
    }

    /// Each row's file lock, in the rows' order. Nothing that holds a file's
    /// lock waits for another's but [`Inner::trim`] and [`Inner::clear`],
    /// one at a time, so taking many can't deadlock.
    async fn lock_files(&self, rows: &[MediaRow]) -> Vec<Held<'_, ContentHash>> {
        let mut files = Vec::with_capacity(rows.len());
        for row in rows {
            if let Some(hash) = ContentHash::parse(&row.hash) {
                files.push(self.files.lock(hash).await);
            }
        }
        files
    }

    /// Deletes the rows' files, holding `files`, their locks, then the rows
    /// in one write. A file the OS won't delete now stays with its row, and
    /// is in [`Removed::skipped`]. Each chat with a message whose file went
    /// hears that its thread changed: its messages read as not downloaded.
    async fn remove_files(
        &self,
        rows: Vec<MediaRow>,
        files: Vec<Held<'_, ContentHash>>,
    ) -> Result<Removed, MediaError> {
        let mut removed = Removed::default();
        let mut gone = Vec::with_capacity(rows.len());
        for row in rows {
            // A row whose hash isn't a name the cache gave has no file.
            if let Some(hash) = ContentHash::parse(&row.hash)
                && let Err(error) = self.lookup.cache.remove(&hash).await
            {
                tracing::debug!(%error, hash = hash.short(), "a cached file stays for now");
                removed.skipped.push(row.hash);
                continue;
            }
            removed.freed_bytes += row
                .bytes
                .and_then(|bytes| u64::try_from(bytes).ok())
                .unwrap_or(0);
            gone.push(row.hash);
        }
        if !gone.is_empty() {
            self.changes
                .write(move |conn| {
                    let mut seen = HashSet::new();
                    let mut events = Vec::new();
                    for hash in &gone {
                        media_repo::delete(conn, hash)?;
                        for (session, chat_id) in messages::chats_with_file(conn, hash)? {
                            let chat = ChatRef { session, chat_id };
                            if seen.insert(chat.clone()) {
                                events.push(UiEvent::ThreadChanged { chat });
                            }
                        }
                    }
                    Ok(((), events))
                })
                .await?;
        }
        drop(files);
        Ok(removed)
    }
}

/// When a new message's file comes at once (R3): the most bytes it may
/// have, or how it ended without a fetch.
fn eager_cap(arrived: &Arrived, auto_video: bool, max: u64) -> Result<u64, Outcome> {
    let Some(media) = arrived.media.as_ref().filter(|_| arrived.has_media) else {
        return Err(Outcome::Skipped);
    };
    if has_error(media) {
        return Err(Outcome::Failed);
    }
    if media.url.is_none() {
        return Err(Outcome::Skipped);
    }
    match download::eager(
        media_kind(arrived.kind),
        media.mimetype.as_deref(),
        auto_video,
    ) {
        Eager::No => Err(Outcome::Skipped),
        Eager::Capped(cap) => Ok(cap.min(max)),
        Eager::Uncapped => Ok(max),
    }
}

/// What a variant's file is, by its first bytes.
async fn sniff(path: &Path) -> thumbs::Format {
    use tokio::io::AsyncReadExt;

    const PNG: [u8; 4] = [0x89, b'P', b'N', b'G'];
    let mut start = [0; 4];
    let read = async {
        let mut file = tokio::fs::File::open(path).await?;
        file.read_exact(&mut start).await
    };
    match read.await {
        Ok(_) if start == PNG => thumbs::Format::Png,
        _ => thumbs::Format::Jpeg,
    }
}
