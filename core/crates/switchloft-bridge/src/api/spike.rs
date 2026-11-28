//! **Spike code (P0-10, #11).** A temporary API that serves the generated
//! 10k-message fixture chat (`just fixtures`) to the thread spike, one page
//! at a time. It reads files, not the store, and has no WAHA client.
//!
//! #73 removes this module, `crate::spike` and the Dart `lib/spikes/` folder.

use crate::runtime::{BridgeState, STATE};
use crate::spike::{SLOT, SpikeChat, SpikeSlot};

/// What [`spike_open_chat`] returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpikeChatInfo {
    /// The chat ID from `chat.json`, for example `120363000000000002@g.us`.
    pub chat_id: String,
    /// The chat name from `chat.json`.
    pub name: String,
    /// Messages in the chat. Their pks run from 1 (oldest) to this number.
    pub message_count: i64,
}

/// What a message shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpikeMessageKind {
    /// Text only.
    Text,
    /// An image, with `media_path` when the file exists, and `width` and
    /// `height` when it is also a JPEG.
    Image,
    /// A voice note, with `media_path` and `duration_ms` when the file exists.
    Voice,
}

/// The quoted message above a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpikeReplyDto {
    /// Who wrote the quoted message (a WhatsApp ID).
    pub sender: String,
    /// The quoted text. Empty when the quoted message is media only.
    pub body: String,
    /// Whether the quoted message has media.
    pub has_media: bool,
}

/// One message of the fixture chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpikeMessageDto {
    /// Position in the chat: 1 is the oldest message.
    pub pk: i64,
    /// Who sent it (a WhatsApp ID). For own messages, the own ID.
    pub sender: String,
    /// Whether the user of this account sent it.
    pub from_me: bool,
    /// Unix time in seconds.
    pub ts: i64,
    /// The text, or the caption of a media message. May be empty.
    pub body: String,
    /// Text, image or voice.
    pub kind: SpikeMessageKind,
    /// The quoted message, for a reply.
    pub reply: Option<SpikeReplyDto>,
    /// Absolute path of the media file, when it exists.
    pub media_path: Option<String>,
    /// Image width in pixels, read from the file.
    pub width: Option<u32>,
    /// Image height in pixels, read from the file.
    pub height: Option<u32>,
    /// Voice note length in milliseconds, read from the Ogg Opus file.
    pub duration_ms: Option<u32>,
}

/// Errors from the spike API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpikeError {
    /// Called before `init`, so there is no core runtime to read files on.
    NotInitialized,
    /// [`spike_page`] was called before [`spike_open_chat`] succeeded.
    NotOpened,
    /// The folder, `messages.jsonl` or `chat.json` doesn't exist or can't be
    /// read.
    FixtureMissing,
    /// A fixture file isn't UTF-8 JSON of the expected shape.
    FixtureInvalid,
    /// The loading task stopped unexpectedly.
    Internal,
}

/// Loads the generated fixture chat in `dir` (a `generated/tenk` folder laid
/// out like `tools/fixtures/`) and makes it the chat [`spike_page`] serves.
/// Reads every line once, and reads each image's size and each voice note's
/// length from its file.
///
/// Call it once at a time: if two opens overlap, the one that finishes last
/// wins.
///
/// # Errors
/// [`SpikeError::FixtureMissing`] or [`SpikeError::FixtureInvalid`] for a
/// bad folder, [`SpikeError::NotInitialized`] before `init`, and
/// [`SpikeError::Internal`] if the loading task stops unexpectedly.
pub async fn spike_open_chat(dir: String) -> Result<SpikeChatInfo, SpikeError> {
    open_chat_with(&STATE, &SLOT, dir).await
}

/// Up to `limit` messages older than `before_pk`, newest first. With no
/// `before_pk`, the newest messages. `limit` is capped at 500. For a `limit`
/// above 0, an empty list means there is nothing older.
///
/// # Errors
/// [`SpikeError::NotOpened`] before [`spike_open_chat`] succeeded.
pub async fn spike_page(
    before_pk: Option<i64>,
    limit: u32,
) -> Result<Vec<SpikeMessageDto>, SpikeError> {
    SLOT.page(before_pk, limit)
}

/// [`spike_open_chat`] with its state passed in, for tests. The file reads
/// run on the core runtime's blocking pool, never on an async worker.
pub(crate) async fn open_chat_with(
    state: &BridgeState,
    slot: &SpikeSlot,
    dir: String,
) -> Result<SpikeChatInfo, SpikeError> {
    let runtime = state.runtime().ok_or(SpikeError::NotInitialized)?;
    let chat = runtime
        .spawn_blocking(move || SpikeChat::open(std::path::Path::new(&dir)))
        .await
        .map_err(|_| SpikeError::Internal)??;
    let info = chat.info();
    slot.set(chat);
    Ok(info)
}
