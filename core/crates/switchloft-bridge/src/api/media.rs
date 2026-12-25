//! A message's media files (spec M3-12).

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, MediaFileDto, MediaVariant, MsgRef};

/// The message's media file, or its thumbnail or preview, on this computer:
/// show it with `Image.file` and the like, never a URL. One that isn't here
/// is downloaded first, which can take a while; a thumbnail or preview is
/// made from the file. Each new file also comes as `MediaReady`.
///
/// # Errors
/// `NotCached` for a message that isn't stored, `InvalidInput` for a
/// message that isn't one, has no media, or a thumbnail or preview of what
/// isn't an image or a sticker, `Unsupported` when this media can't be
/// downloaded here (the server can't download media, or the message has no
/// working link and its session can't ask for one), `Unreachable` when the
/// server isn't connected, and `Server` when it couldn't download the file:
/// the media is `Failed` then, and a new call tries again.
pub async fn ensure_media(msg: MsgRef, variant: MediaVariant) -> Result<MediaFileDto, BridgeError> {
    BRIDGE.core()?.ensure_media(msg, variant).await
}
