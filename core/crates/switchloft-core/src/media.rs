//! Received media (spec M3-12; Plan §4.6, §2 principle 6): the files of
//! messages, downloaded into the content-addressed cache of
//! `switchloft-media`, so the UI shows local files and never a URL.
//!
//! **What comes at once** (R3). A message from the socket or a gap-fill
//! ([`Origin::Live`], [`Origin::GapFill`]) with a media link is downloaded
//! as soon as it is stored when it is an image, a sticker, a voice note or
//! a document of at most 5 MiB. A larger one stays `NotDownloaded`. Video
//! waits for [`Media::ensure`], unless the user's
//! [`AUTO_DOWNLOAD_VIDEO`] setting is on, and then has no 5 MiB limit. A
//! message whose payload has `media.error` is `Failed`, and nothing is
//! fetched. Gap-fill and history pages ask WAHA without media
//! (`downloadMedia=false`), so their links are null: their media comes
//! through [`Media::ensure`].
//!
//! **On demand** (R8). [`Media::ensure`] returns a message's file, or its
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
//! and [`Media::ensure`] tries again whenever it is asked.
//!
//! **What the UI hears** (R10). [`UiEvent::MediaReady`] with a
//! [`UiEvent::MessagePatch`] for an original, [`UiEvent::MediaReady`] for a
//! variant, and a patch alone for a failure.
//!
//! **Secrets** (R11). No key, link or WAHA file name goes into an event, an
//! error or a log line. The link is kept in `media.source_url` only. Logs
//! name a file by the first digits of its hash, at `debug`.
//!
//! [`Origin::Live`]: crate::sync::ingest::Origin::Live
//! [`Origin::GapFill`]: crate::sync::ingest::Origin::GapFill

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use switchloft_media::cache::{CacheError, MediaCache};
use switchloft_store::StoreError;
use tokio::sync::broadcast;
use waha_api::ApiError;
use waha_types::{MessageId, SessionKey};

use crate::caps::{Caps, Reason};
use crate::events::{Changes, UiEvent};
use crate::inbox::MessageRef;
use crate::servers::WeakServers;
use crate::sleep::Clock;
use crate::sync::ingest::Ingested;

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
    /// The download failed.
    #[error("the download failed: {0}")]
    Api(ApiError),
    /// The media cache couldn't read or write a file.
    #[error("the media cache failed")]
    Cache(#[source] CacheError),
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// The messages whose download failed in this run (R7). Shared by the
/// media service, which fills it, and the inbox, which shows it.
#[derive(Debug, Default)]
pub(crate) struct FailedMedia(Mutex<HashSet<(SessionKey, MessageId)>>);

impl FailedMedia {
    fn set(&self) -> std::sync::MutexGuard<'_, HashSet<(SessionKey, MessageId)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the message's download failed.
    pub(crate) fn contains(&self, session: &SessionKey, id: &MessageId) -> bool {
        self.set().contains(&(session.clone(), id.clone()))
    }

    fn insert(&self, session: &SessionKey, id: &MessageId) {
        self.set().insert((session.clone(), id.clone()));
    }

    fn remove(&self, session: &SessionKey, id: &MessageId) {
        self.set().remove(&(session.clone(), id.clone()));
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
}

/// How one download that nobody asked for ended, for tests.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing was fetched: no media, no link, or it waits to be asked for.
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

/// The media service. See the module docs.
pub(crate) struct Media {
    inner: Arc<Inner>,
}

struct Inner {
    changes: Changes,
    servers: WeakServers,
    lookup: MediaLookup,
    clock: Arc<dyn Clock>,
    #[cfg(test)]
    outcomes: broadcast::Sender<(MessageRef, Outcome)>,
}

impl Media {
    /// Starts the service: it downloads what `ingested` says came, through
    /// the clients of `servers`, writes through `changes`, and reads the
    /// time from `clock`.
    pub(crate) fn start(
        changes: Changes,
        servers: WeakServers,
        lookup: MediaLookup,
        clock: Arc<dyn Clock>,
        ingested: broadcast::Receiver<Ingested>,
    ) -> Self {
        let _ = ingested;
        Self {
            inner: Arc::new(Inner {
                changes,
                servers,
                lookup,
                clock,
                #[cfg(test)]
                outcomes: broadcast::channel(1024).0,
            }),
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
        let _ = (msg, variant, &self.inner.changes, &self.inner.servers);
        let _ = (&self.inner.lookup, &self.inner.clock);
        Err(MediaError::NotCached)
    }

    /// How each download that nobody asked for ends, from now on.
    #[cfg(test)]
    pub(crate) fn outcomes(&self) -> broadcast::Receiver<(MessageRef, Outcome)> {
        self.inner.outcomes.subscribe()
    }

    /// The most downloads `server` ran at once so far.
    #[cfg(test)]
    pub(crate) fn peak_in_flight(&self, server: waha_types::ServerId) -> usize {
        let _ = server;
        0
    }
}

/// Whether this UI event is about media, for tests.
#[cfg(test)]
pub(crate) fn is_media_ready(event: &UiEvent) -> bool {
    matches!(event, UiEvent::MediaReady { .. })
}
