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
//! (R6). A server runs at most [`DOWNLOADS_PER_SERVER`] downloads at once,
//! fallback included (R4), and one message is never fetched twice at once.
//!
//! **What is stored** (R1, R2). The file's row in `media`, and the message's
//! `media_hash`. After each download the cache evicts the least recently
//! used files while it holds more than [`CACHE_MAX_BYTES`]: the totals are
//! of originals, whose variants go with them. A file the OS won't delete
//! now is skipped, and tried again after the next download. A message whose
//! row is gone reads as not downloaded.
//!
//! **Failed** (R7). A download that fails is remembered in memory for the
//! rest of the run, with the payload's `media.error`: a restart forgets it,
//! and [`App::ensure_media`] tries again whenever it is asked.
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
mod tests;

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use serde_json::Value;
use switchloft_media::cache::{CacheError, ContentHash, MediaCache, Stored, Variant};
use switchloft_media::download::{self, Eager, MediaKind};
use switchloft_media::{thumbs, url_rules};
use switchloft_store::StoreError;
use switchloft_store::repo::media::{self as media_repo, MediaRow};
use switchloft_store::repo::{messages, reactions, settings};
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore, broadcast};
use tokio::task::AbortHandle;
use tracing::Instrument;
use waha_api::{ApiError, Url, WahaClient};
use waha_types::{MessageId, ServerId, SessionKey, WaMedia, WaMessage};

use crate::caps::{Action, Capability, Caps, Reason, ServerFacts};
use crate::events::{Changes, StoredMessage, UiEvent};
use crate::inbox::MessageRef;
use crate::servers::WeakServers;
use crate::sleep::{Clock, unix_ms};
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

/// How many downloads one server runs at once (R4).
pub const DOWNLOADS_PER_SERVER: usize = 4;

/// How many of the least recently used rows eviction reads at a time.
const EVICT_PAGE: usize = 64;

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
    /// The server can't download media (the capability registry says so).
    /// Nothing was fetched.
    #[error("this server can't download media: {0}")]
    Unavailable(Reason),
    /// The server isn't connected.
    #[error("the server isn't connected")]
    NotConnected,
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
        (error, None) => format!("{error:?}"),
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

/// The messages whose download failed in this run (R7). Shared by the
/// media service, which fills it, and the inbox, which shows it.
#[derive(Debug, Default)]
pub(crate) struct FailedMedia(Mutex<HashSet<MessageKey>>);

impl FailedMedia {
    fn set(&self) -> MutexGuard<'_, HashSet<MessageKey>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the message's download failed.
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
/// capability registry and the failed downloads.
#[derive(Clone)]
pub(crate) struct MediaLookup {
    pub(crate) cache: MediaCache,
    pub(crate) caps: Arc<Caps>,
    pub(crate) failed: Arc<FailedMedia>,
}

impl MediaLookup {
    pub(crate) fn new(cache: MediaCache, caps: Arc<Caps>) -> Self {
        Self {
            cache,
            caps,
            failed: Arc::default(),
        }
    }

    /// Whether a server with these facts can download media: anything but
    /// a definite no.
    pub(crate) fn can_download(&self, facts: &ServerFacts) -> Result<(), Reason> {
        match self.caps.can(facts, None, Action::DownloadMedia) {
            Capability::No(reason) => Err(reason),
            Capability::Yes | Capability::Unknown => Ok(()),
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
/// that would start, not the ones that run.
pub(crate) struct Media {
    inner: Arc<Inner>,
    listener: AbortHandle,
}

impl Drop for Media {
    fn drop(&mut self) {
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
    /// A lock for each message whose file is being fetched or made.
    fetching: Mutex<HashMap<MessageKey, Arc<tokio::sync::Mutex<()>>>>,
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
            fetching: Mutex::default(),
            evicting: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            in_flight: Mutex::default(),
            #[cfg(test)]
            outcomes: broadcast::channel(1024).0,
            #[cfg(test)]
            eager_tasks: std::sync::atomic::AtomicUsize::new(0),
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
    /// `Unavailable` when the server can't download media, and the
    /// download's own errors. A failed download marks the message `Failed`.
    pub(crate) async fn ensure(
        &self,
        msg: MessageRef,
        variant: MediaVariant,
    ) -> Result<MediaFile, MediaError> {
        let span = tracing::debug_span!("media", server = %msg.session.server);
        self.inner.ensure(msg, variant).instrument(span).await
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

    /// How many messages are locked for a fetch now.
    #[cfg(test)]
    pub(crate) fn messages_locked(&self) -> usize {
        lock(&self.inner.fetching).len()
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

    /// The most downloads `server` ran at once so far.
    #[cfg(test)]
    pub(crate) fn peak_in_flight(&self, server: ServerId) -> usize {
        lock(&self.inner.in_flight)
            .get(&server)
            .map_or(0, |(_, peak)| *peak)
    }
}

/// Starts a download for each new message from the socket or a gap-fill
/// (R3), until the service or ingest is gone.
async fn listen(inner: Weak<Inner>, mut ingested: broadcast::Receiver<Ingested>) {
    loop {
        let signal = match ingested.recv().await {
            Ok(signal) => signal,
            Err(broadcast::error::RecvError::Lagged(missed)) => {
                tracing::debug!(
                    missed,
                    "media missed new messages: they load when asked for"
                );
                continue;
            }
            Err(broadcast::error::RecvError::Closed) => return,
        };
        if !signal.inserted || !matches!(signal.origin, Origin::Live | Origin::GapFill) {
            continue;
        }
        let Some(inner) = inner.upgrade() else {
            return;
        };
        let span = tracing::debug_span!("media", server = %signal.chat.session.server);
        #[cfg(test)]
        inner
            .eager_tasks
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        tokio::spawn(async move { inner.eager(signal).await }.instrument(span));
    }
}

/// A message's file that is in the cache, with its row.
struct Here {
    hash: ContentHash,
    row: MediaRow,
}

/// A file that was downloaded, and where from.
struct Fetched {
    stored: Stored,
    /// The response's `Content-Type`.
    content_type: Option<String>,
    /// The payload's MIME type, from the fallback's when it ran.
    mime: Option<String>,
    /// The URL it came from: for `media.source_url` only.
    source: Url,
}

/// One message's lock, until it is dropped.
struct MessageLock<'a> {
    inner: &'a Inner,
    key: MessageKey,
    guard: Option<OwnedMutexGuard<()>>,
}

impl Drop for MessageLock<'_> {
    fn drop(&mut self) {
        let mut fetching = lock(&self.inner.fetching);
        drop(self.guard.take());
        // Nobody else holds or waits for it: it goes. A waiter clones it
        // under the map's lock, which is held here.
        if fetching
            .get(&self.key)
            .is_some_and(|mutex| Arc::strong_count(mutex) == 1)
        {
            fetching.remove(&self.key);
        }
    }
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

/// The link as `media.source_url` keeps it.
fn stored_link(url: &Url) -> String {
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

/// The stored payload's media.
fn payload_media(message: &StoredMessage) -> Option<WaMedia> {
    let raw = message.message.raw_json.as_deref()?;
    serde_json::from_str::<WaMessage>(raw).ok()?.media
}

/// Whether `media` says that the server's download failed.
fn has_error(media: &WaMedia) -> bool {
    media.error.as_ref().is_some_and(|error| !error.is_null())
}

/// The cache's size limit, by the setting.
fn cache_max(setting: Option<&Value>) -> u64 {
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

    /// Downloads a new message's media if it comes at once (R3), and tells
    /// the tests how that ended.
    async fn eager(&self, signal: Ingested) {
        let (msg, outcome) = self.try_eager(&signal).await;
        tracing::debug!(?outcome, "a download that nobody asked for ended");
        #[cfg(test)]
        if let Some(msg) = msg {
            let _ = self.outcomes.send((msg, outcome));
        }
        #[cfg(not(test))]
        let _ = msg;
    }

    async fn try_eager(&self, signal: &Ingested) -> (Option<MessageRef>, Outcome) {
        let pk = signal.pk;
        let read = self.changes.store.read(move |conn| {
            let row = match messages::get_by_pk(conn, pk) {
                Ok(row) => Some(row),
                Err(StoreError::NotFound) => None,
                Err(error) => return Err(error),
            };
            let auto_video = settings::get(conn, AUTO_DOWNLOAD_VIDEO)?;
            let max = settings::get(conn, CACHE_MAX_BYTES)?;
            Ok((
                row,
                auto_video == Some(Value::Bool(true)),
                cache_max(max.as_ref()),
            ))
        });
        let (stored, auto_video, max) = match read.await {
            Ok((Some(stored), auto_video, max)) => (stored, auto_video, max),
            Ok((None, ..)) => return (None, Outcome::Skipped),
            Err(error) => {
                tracing::debug!(%error, "a new message's media wasn't read");
                return (None, Outcome::Skipped);
            }
        };
        let msg = MessageRef {
            session: stored.message.session.clone(),
            id: stored.message.id.clone(),
        };
        let outcome = self.eager_outcome(&msg, &stored, auto_video, max).await;
        (Some(msg), outcome)
    }

    async fn eager_outcome(
        &self,
        msg: &MessageRef,
        stored: &StoredMessage,
        auto_video: bool,
        max: u64,
    ) -> Outcome {
        let media = match payload_media(stored) {
            Some(media) if stored.message.has_media => media,
            _ => return Outcome::Skipped,
        };
        if has_error(&media) {
            return Outcome::Failed;
        }
        if media.url.is_none() {
            return Outcome::Skipped;
        }
        let kind = media_kind(MessageKind::from_stored(&stored.message.kind));
        let cap = match download::eager(kind, media.mimetype.as_deref(), auto_video) {
            Eager::No => return Outcome::Skipped,
            Eager::Capped(cap) => cap.min(max),
            Eager::Uncapped => max,
        };
        match self.can_download(&msg.session).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) => return Outcome::Unavailable,
            Err(error) => {
                tracing::debug!(%error, "the server's facts weren't read");
                return Outcome::Skipped;
            }
        }
        match self.obtain(msg, Some(cap)).await {
            Ok(_) => Outcome::Ready,
            Err(MediaError::TooLarge) => Outcome::TooLarge,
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
        let stored = self.message(&msg).await?.ok_or(MediaError::NotCached)?;
        if !stored.message.has_media {
            return Err(MediaError::NoMedia);
        }
        let kind = MessageKind::from_stored(&stored.message.kind);
        if variant != MediaVariant::Original && !is_picture(kind) {
            return Err(MediaError::NoVariant);
        }
        let here = match self.here(&stored).await? {
            Some(here) => here,
            None => {
                if let Err(reason) = self.can_download(&msg.session).await? {
                    return Err(MediaError::Unavailable(reason));
                }
                self.obtain(&msg, None).await?
            }
        };
        let file = match variant {
            // Where `here` found it: the row's path is from when it was
            // stored, and the cache folder can have moved since.
            MediaVariant::Original => MediaFile {
                path: shown(&self.lookup.cache.path(&here.hash)),
                width: here.row.width,
                height: here.row.height,
                bytes: here.row.bytes.unwrap_or_default(),
                mime: here.row.mime.clone(),
            },
            MediaVariant::Thumb => self.variant(&msg, &here, Variant::Thumb).await?,
            MediaVariant::Preview => self.variant(&msg, &here, Variant::Preview).await?,
        };
        let (hash, now) = (here.hash.to_string(), self.now());
        self.changes
            .store
            .write(move |conn| media_repo::touch(conn, &hash, now))
            .await?;
        Ok(file)
    }

    /// The stored message, if any.
    async fn message(&self, msg: &MessageRef) -> Result<Option<StoredMessage>, MediaError> {
        let (session, id) = (msg.session.clone(), msg.id.clone());
        Ok(self
            .changes
            .store
            .read(move |conn| messages::get(conn, &session, &id))
            .await?)
    }

    /// The message's file, when its row is stored and the file is there.
    async fn here(&self, stored: &StoredMessage) -> Result<Option<Here>, MediaError> {
        let Some(hash) = stored
            .message
            .media_hash
            .as_deref()
            .and_then(ContentHash::parse)
        else {
            return Ok(None);
        };
        let key = hash.to_string();
        let row = self
            .changes
            .store
            .read(move |conn| media_repo::get(conn, &key))
            .await?;
        let Some(row) = row else {
            return Ok(None);
        };
        let path = self.lookup.cache.path(&hash);
        // Deleted behind the cache's back: it is fetched again.
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return Ok(None);
        }
        Ok(Some(Here { hash, row }))
    }

    /// The message's file, fetched when it isn't here, with at most `cap`
    /// bytes (and the cache's limit). One message is fetched once at a time:
    /// whoever waited finds the file. A failure on the server's side makes
    /// the media `Failed`, with a patch (R7).
    async fn obtain(&self, msg: &MessageRef, cap: Option<u64>) -> Result<Here, MediaError> {
        let _lock = self.lock(msg).await;
        let session = msg.session.clone();
        let (key, id) = (session.clone(), msg.id.clone());
        let read = self.changes.store.read(move |conn| {
            let stored = messages::get(conn, &key, &id)?;
            let max = settings::get(conn, CACHE_MAX_BYTES)?;
            Ok((stored, cache_max(max.as_ref())))
        });
        let (stored, max) = read.await?;
        let stored = stored.ok_or(MediaError::NotCached)?;
        if let Some(here) = self.here(&stored).await? {
            return Ok(here);
        }
        let limit = cap.map_or(max, |cap| cap.min(max));
        let payload = payload_media(&stored);
        let fetched = {
            let _turn = self.turn(session.server).await?;
            #[cfg(test)]
            let _flight = InFlight::enter(self, session.server);
            self.fetch(msg, payload.as_ref(), limit).await
        };
        match fetched {
            Ok(fetched) => {
                let kind = MessageKind::from_stored(&stored.message.kind);
                let here = self.store(msg, kind, fetched).await?;
                self.lookup.failed.remove(msg);
                if let Err(error) = self.evict(&here.hash).await {
                    tracing::debug!(%error, "the media cache wasn't evicted");
                }
                Ok(here)
            }
            Err(error) => {
                if error.is_failure() {
                    self.lookup.failed.insert(msg);
                    self.tell_patch(msg).await;
                }
                Err(error)
            }
        }
    }

    /// Waits for the message's lock.
    async fn lock(&self, msg: &MessageRef) -> MessageLock<'_> {
        let key = (msg.session.clone(), msg.id.clone());
        let mutex = Arc::clone(lock(&self.fetching).entry(key.clone()).or_default());
        let guard = mutex.lock_owned().await;
        MessageLock {
            inner: self,
            key,
            guard: Some(guard),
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

    /// Downloads the payload's link, and when there is none, or it answers
    /// 404 or 410, asks for the message again with its media and downloads
    /// the new link once (R6).
    async fn fetch(
        &self,
        msg: &MessageRef,
        media: Option<&WaMedia>,
        limit: u64,
    ) -> Result<Fetched, MediaError> {
        let client = self.client(msg.session.server).await?;
        let mime = media.and_then(|media| media.mimetype.clone());
        if let Some(link) = media.and_then(|media| media.url.as_deref()) {
            match self.download(&client, link, limit).await {
                Err(MediaError::Api(error)) if matches!(error.status(), Some(404 | 410)) => {
                    tracing::debug!(
                        status = error.status(),
                        "the media link expired: asking for it again"
                    );
                }
                result => return result.map(|fetched| Fetched { mime, ..fetched }),
            }
        }
        let again = client
            .message(&msg.session.name, msg.id.chat(), &msg.id, true)
            .await
            .map_err(MediaError::Api)?;
        let media = again.media.ok_or(MediaError::Failed)?;
        if has_error(&media) {
            return Err(MediaError::Failed);
        }
        let link = media.url.as_deref().ok_or(MediaError::Failed)?;
        let fetched = self.download(&client, link, limit).await?;
        Ok(Fetched {
            mime: media.mimetype.clone().or(mime),
            ..fetched
        })
    }

    /// The server's client, while it is connected.
    async fn client(&self, server: ServerId) -> Result<WahaClient, MediaError> {
        let servers = self.servers.upgrade().ok_or(MediaError::NotConnected)?;
        servers.client(server).await.ok_or(MediaError::NotConnected)
    }

    /// Downloads `link` into the cache, with at most `limit` bytes.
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
        let stored = incoming.finish().await?;
        tracing::debug!(
            hash = stored.hash.short(),
            bytes = stored.bytes,
            same_origin = resolved.same_origin,
            new = stored.new,
            "a media file is in the cache"
        );
        Ok(Fetched {
            stored,
            content_type,
            mime: None,
            source,
        })
    }

    /// Stores the file's row and links the message to it, then tells the
    /// UI: `MediaReady` and the message's patch (R1, R10).
    async fn store(
        &self,
        msg: &MessageRef,
        kind: MessageKind,
        fetched: Fetched,
    ) -> Result<Here, MediaError> {
        let Fetched {
            stored,
            content_type,
            mime,
            source,
        } = fetched;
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
        let row = MediaRow {
            hash: stored.hash.to_string(),
            mime: mime.or(content_type),
            bytes: Some(i64::try_from(stored.bytes).unwrap_or(i64::MAX)),
            path: Some(path.clone()),
            width,
            height,
            duration_ms: None,
            source_url: Some(stored_link(&source)),
            last_access_at: Some(self.now()),
        };
        let ready = UiEvent::MediaReady {
            msg: msg.clone(),
            variant: MediaVariant::Original,
            path,
            width,
            height,
        };
        let (session, id) = (msg.session.clone(), msg.id.clone());
        let written = row.clone();
        let hash = stored.hash.clone();
        self.changes
            .write(move |conn| {
                media_repo::upsert(conn, &written)?;
                messages::set_media_hash(conn, &session, &id, Some(written.hash.as_str()))?;
                let message = messages::get(conn, &session, &id)?.ok_or(StoreError::NotFound)?;
                let reactions = reactions::list(conn, message.pk)?;
                // The patch first: once the UI hears of the file, the
                // message says it is ready.
                Ok((
                    (),
                    vec![UiEvent::MessagePatch { message, reactions }, ready],
                ))
            })
            .await?;
        Ok(Here { hash, row })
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
    /// original's size. A new one is told as `MediaReady`.
    async fn variant(
        &self,
        msg: &MessageRef,
        here: &Here,
        variant: Variant,
    ) -> Result<MediaFile, MediaError> {
        // Two calls never write the same variant at once.
        let _lock = self.lock(msg).await;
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
        let (source, dest) = (self.lookup.cache.path(&here.hash), path.clone());
        let made = tokio::task::spawn_blocking(move || thumbs::make(&source, &dest, variant))
            .await
            .map_err(|_| {
                MediaError::Cache(CacheError::Io(std::io::Error::other(
                    "the thumbnail task stopped",
                )))
            })?
            .map_err(MediaError::Thumb)?;
        // The original's size, when the download couldn't read it.
        let (width, height) = match (width, height) {
            (Some(width), Some(height)) => (Some(width), Some(height)),
            _ => (Some(made.width), Some(made.height)),
        };
        let file = MediaFile {
            path: shown(&path),
            width,
            height,
            bytes: i64::try_from(made.bytes).unwrap_or(i64::MAX),
            mime: Some(made.format.mime().to_owned()),
        };
        tracing::debug!(
            hash = here.hash.short(),
            ?variant,
            bytes = made.bytes,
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

    /// Deletes the least recently used files, with their rows, while the
    /// cache holds more than its limit (R2). `keep` was just written, and a
    /// file the OS won't delete now stays until the next time.
    async fn evict(&self, keep: &ContentHash) -> Result<(), MediaError> {
        let _one = self.evicting.lock().await;
        let mut skipped: HashSet<String> = HashSet::from([keep.to_string()]);
        loop {
            let page = skipped.len() + EVICT_PAGE;
            let read = self.changes.store.read(move |conn| {
                let max = settings::get(conn, CACHE_MAX_BYTES)?;
                let total = media_repo::total_bytes(conn)?;
                let oldest = media_repo::oldest(conn, page)?;
                Ok((cache_max(max.as_ref()), total, oldest))
            });
            let (max, mut total, oldest) = read.await?;
            #[cfg(test)]
            {
                let hold = lock(&self.evict_hold).take();
                if let Some((held, release)) = hold {
                    let _ = held.send(());
                    let _ = release.await;
                }
            }
            let max = i64::try_from(max).unwrap_or(i64::MAX);
            if total <= max {
                return Ok(());
            }
            let candidates: Vec<MediaRow> = oldest
                .into_iter()
                .filter(|row| !skipped.contains(&row.hash))
                .collect();
            if candidates.is_empty() {
                return Ok(());
            }
            for row in candidates {
                if total <= max {
                    return Ok(());
                }
                let removed = match ContentHash::parse(&row.hash) {
                    Some(hash) => self.lookup.cache.remove(&hash).await,
                    // Not a name the cache gave: there is no file to delete.
                    None => Ok(()),
                };
                if let Err(error) = removed {
                    tracing::debug!(%error, "a cached file stays for now");
                    skipped.insert(row.hash);
                    continue;
                }
                let hash = row.hash.clone();
                self.changes
                    .store
                    .write(move |conn| media_repo::delete(conn, &hash))
                    .await?;
                total = total.saturating_sub(row.bytes.unwrap_or_default());
                tracing::debug!(
                    hash = row.hash.get(..8).unwrap_or_default(),
                    bytes = row.bytes,
                    "a cached file was evicted"
                );
            }
        }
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
