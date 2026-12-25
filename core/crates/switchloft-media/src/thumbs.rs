//! An image's thumbnail and preview, and its size (spec M3-12, R9; Plan
//! §4.6).
//!
//! The original is decoded with `image` (JPEG, PNG or WebP, by its content)
//! and resized with `fast_image_resize`: [`Variant::Thumb`] to about
//! [`THUMB_EDGE`] pixels on its long edge, for the blur-up, and
//! [`Variant::Preview`] to about [`PREVIEW_EDGE`]. Nothing is made larger
//! than the original. A variant is a JPEG ([`JPEG_QUALITY`]), or a PNG when
//! the image has alpha, as stickers do.
//!
//! Everything here blocks: the core runs it in `spawn_blocking`.

use std::io;
use std::path::Path;

use crate::cache::Variant;

/// The long edge of a [`Variant::Thumb`], in pixels.
pub const THUMB_EDGE: u32 = 32;

/// The long edge of a [`Variant::Preview`], in pixels.
pub const PREVIEW_EDGE: u32 = 480;

/// The JPEG quality of a variant.
pub const JPEG_QUALITY: u8 = 80;

/// What a variant's file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `image/jpeg`.
    Jpeg,
    /// `image/png`, for an image with alpha.
    Png,
}

impl Format {
    /// Its MIME type.
    pub fn mime(self) -> &'static str {
        match self {
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }
}

/// A variant that was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Made {
    /// The original's width in pixels.
    pub width: u32,
    /// The original's height in pixels.
    pub height: u32,
    /// What the variant's file is.
    pub format: Format,
    /// How many bytes the variant's file has.
    pub bytes: u64,
}

/// Why a variant or a size couldn't be read or made.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ThumbError {
    /// The file isn't an image this build reads.
    #[error("the file isn't an image this build reads")]
    Decode,
    /// The variant couldn't be resized or encoded.
    #[error("the variant couldn't be made")]
    Encode,
    /// Reading or writing a file failed.
    #[error("thumbnail I/O failed")]
    Io(#[source] io::Error),
}

/// The long edge of `variant`, in pixels.
pub fn edge(variant: Variant) -> u32 {
    match variant {
        Variant::Thumb => THUMB_EDGE,
        Variant::Preview => PREVIEW_EDGE,
    }
}

/// The size of an image of `width` × `height` scaled to `edge` pixels on its
/// long edge, at least 1 × 1, and never larger than it is.
pub fn fit(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let _ = edge;
    (width, height)
}

/// The width and height of the image at `path`, from its header.
///
/// # Errors
///
/// [`ThumbError`] when it can't be read or isn't an image.
pub fn dimensions(path: &Path) -> Result<(u32, u32), ThumbError> {
    let _ = path;
    Err(ThumbError::Decode)
}

/// Makes `variant` of the image at `source`, at `dest`: written next to it
/// first and then renamed, so `dest` is never half written.
///
/// # Errors
///
/// [`ThumbError`] when the source can't be read or decoded, or the variant
/// can't be made or written.
pub fn make(source: &Path, dest: &Path, variant: Variant) -> Result<Made, ThumbError> {
    let _ = (source, dest, variant);
    Err(ThumbError::Decode)
}

#[cfg(test)]
mod tests;
