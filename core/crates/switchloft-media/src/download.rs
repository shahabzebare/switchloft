//! What is downloaded as soon as it comes (spec M3-12, R3; Plan §4.6).
//!
//! Images, stickers, voice notes and documents come at once, up to
//! [`EAGER_LIMIT`]. Video waits until it is asked for, unless the user lets
//! it come at once too, and then without that limit. Anything else waits.
//! The cache's own size limit holds for everything.

/// The most bytes a download that nobody asked for may have: 5 MiB.
pub const EAGER_LIMIT: u64 = 5 * 1024 * 1024;

/// What a message's media is, for [`eager`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MediaKind {
    /// A photo or picture.
    Image,
    /// A sticker.
    Sticker,
    /// A voice note.
    Voice,
    /// Other audio.
    Audio,
    /// A video.
    Video,
    /// A file of any other type.
    Document,
    /// Media this build can't tell.
    Other,
}

/// Whether media is downloaded as soon as it comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eager {
    /// No: it waits until it is asked for.
    No,
    /// Yes, unless it has more bytes than this.
    Capped(u64),
    /// Yes, whatever its size, within the cache's limit.
    Uncapped,
}

/// Whether media of `kind` and `mime` downloads as soon as it comes, with
/// `auto_video` the user's setting for video.
pub fn eager(kind: MediaKind, mime: Option<&str>, auto_video: bool) -> Eager {
    let _ = (kind, mime, auto_video);
    Eager::No
}

#[cfg(test)]
mod tests;
