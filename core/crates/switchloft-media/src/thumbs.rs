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
//! An image larger than [`MAX_SIDE`] on a side, or whose decoded pixels and
//! their 8-bit copy would take more than [`MAX_DECODE_BYTES`] together
//! ([`decode_bytes`], read from its header), isn't decoded.
//!
//! **What the budget leaves out.** It counts those two pixel buffers only,
//! not the decoder's own working memory: `image` 0.25 reads a whole JPEG
//! file into memory first, a progressive JPEG keeps its DCT coefficients
//! until the end, and a lossless WebP decodes through an ARGB buffer of its
//! own. The reader's `max_alloc`, set to the same amount, limits some of
//! that, not all. Nor does it count the resized variant and its encoding,
//! which are small. So one decode can take somewhat more than the budget,
//! and the core's two at once more than twice it.
//!
//! Everything here blocks: the core runs it in `spawn_blocking`.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use fast_image_resize::{FilterType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::{
    ColorType, DynamicImage, ImageDecoder, ImageEncoder, ImageReader, Limits, RgbImage, RgbaImage,
};

use crate::cache::Variant;

/// The long edge of a [`Variant::Thumb`], in pixels.
pub const THUMB_EDGE: u32 = 32;

/// The long edge of a [`Variant::Preview`], in pixels.
pub const PREVIEW_EDGE: u32 = 480;

/// The JPEG quality of a variant.
pub const JPEG_QUALITY: u8 = 80;

/// The longest side, in pixels, of an image that is decoded for a variant.
pub const MAX_SIDE: u32 = 16_384;

/// The budget of one variant's decode, in bytes: its decoded pixels and
/// their 8-bit copy together. Not the decoder's own working memory: see the
/// module docs.
pub const MAX_DECODE_BYTES: u64 = 128 * 1024 * 1024;

/// The bytes a variant's decode of an image of this size and color takes:
/// the decoded image, plus its 8-bit RGB (or RGBA, with alpha) copy when it
/// isn't that already.
pub fn decode_bytes(width: u32, height: u32, color: ColorType) -> u64 {
    let pixels = u64::from(width) * u64::from(height);
    let decoded = pixels.saturating_mul(u64::from(color.bytes_per_pixel()));
    let target = if color.has_alpha() {
        ColorType::Rgba8
    } else {
        ColorType::Rgb8
    };
    let copy = if color == target {
        0
    } else {
        pixels.saturating_mul(u64::from(target.bytes_per_pixel()))
    };
    decoded.saturating_add(copy)
}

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
    let long = width.max(height);
    if long <= edge || long == 0 {
        return (width, height);
    }
    let scale = |side: u32| {
        let scaled = (u64::from(side) * u64::from(edge) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(scaled).unwrap_or(edge).clamp(1, edge)
    };
    if width >= height {
        (edge, scale(height))
    } else {
        (scale(width), edge)
    }
}

/// The width and height of the image at `path`, from its header.
///
/// # Errors
///
/// [`ThumbError`] when it can't be read or isn't an image.
pub fn dimensions(path: &Path) -> Result<(u32, u32), ThumbError> {
    reader(path)?
        .into_dimensions()
        .map_err(|_| ThumbError::Decode)
}

/// A reader of the image at `path`, its format told by its content, which
/// decodes nothing larger than [`MAX_SIDE`] on a side or
/// [`MAX_DECODE_BYTES`] in memory: any contact can send an image.
fn reader(path: &Path) -> Result<ImageReader<BufReader<File>>, ThumbError> {
    let file = File::open(path).map_err(ThumbError::Io)?;
    let mut reader = ImageReader::new(BufReader::new(file))
        .with_guessed_format()
        .map_err(ThumbError::Io)?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    Ok(reader)
}

/// Makes `variant` of the image at `source`, at `dest`: written next to it
/// first and then renamed, so `dest` is never half written.
///
/// # Errors
///
/// [`ThumbError`] when the source can't be read or decoded, or the variant
/// can't be made or written.
pub fn make(source: &Path, dest: &Path, variant: Variant) -> Result<Made, ThumbError> {
    make_within(source, dest, variant, MAX_DECODE_BYTES)
}

/// [`make`] with a decode budget of `budget` bytes instead of
/// [`MAX_DECODE_BYTES`].
pub(crate) fn make_within(
    source: &Path,
    dest: &Path,
    variant: Variant,
    budget: u64,
) -> Result<Made, ThumbError> {
    let decoder = reader(source)?
        .into_decoder()
        .map_err(|_| ThumbError::Decode)?;
    // From the header, before anything is decoded.
    let (width, height) = decoder.dimensions();
    if decode_bytes(width, height, decoder.color_type()) > budget {
        return Err(ThumbError::Decode);
    }
    let original = DynamicImage::from_decoder(decoder).map_err(|_| ThumbError::Decode)?;
    let (width, height) = (original.width(), original.height());
    let (to_width, to_height) = fit(width, height, edge(variant));
    let format = if original.color().has_alpha() {
        Format::Png
    } else {
        Format::Jpeg
    };
    // 8 bits per channel: what JPEG takes, and plenty for a small copy.
    let source_image = match format {
        Format::Png => DynamicImage::ImageRgba8(original.into_rgba8()),
        Format::Jpeg => DynamicImage::ImageRgb8(original.into_rgb8()),
    };
    let resized = if (to_width, to_height) == (width, height) {
        source_image
    } else {
        let mut target = match format {
            Format::Png => DynamicImage::ImageRgba8(RgbaImage::new(to_width, to_height)),
            Format::Jpeg => DynamicImage::ImageRgb8(RgbImage::new(to_width, to_height)),
        };
        let options = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Lanczos3));
        Resizer::new()
            .resize(&source_image, &mut target, &options)
            .map_err(|_| ThumbError::Encode)?;
        target
    };
    let part = part_path(dest);
    let written = write(&resized, format, &part).and_then(|()| {
        std::fs::rename(&part, dest).map_err(ThumbError::Io)?;
        std::fs::metadata(dest).map_err(ThumbError::Io)
    });
    match written {
        Ok(metadata) => Ok(Made {
            width,
            height,
            format,
            bytes: metadata.len(),
        }),
        Err(error) => {
            let _ = std::fs::remove_file(&part);
            Err(error)
        }
    }
}

/// Where a variant is written before it is renamed to `dest`.
fn part_path(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Encodes `image` as `format` into a new file at `path`.
fn write(image: &DynamicImage, format: Format, path: &Path) -> Result<(), ThumbError> {
    let file = File::create(path).map_err(ThumbError::Io)?;
    let mut out = BufWriter::new(file);
    let (width, height) = (image.width(), image.height());
    let encoded = match format {
        Format::Jpeg => JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY).write_image(
            image.as_bytes(),
            width,
            height,
            image.color().into(),
        ),
        Format::Png => PngEncoder::new(&mut out).write_image(
            image.as_bytes(),
            width,
            height,
            image.color().into(),
        ),
    };
    encoded.map_err(|_| ThumbError::Encode)?;
    out.flush().map_err(ThumbError::Io)?;
    out.into_inner()
        .map_err(|error| ThumbError::Io(error.into_error()))?
        .sync_data()
        .map_err(ThumbError::Io)
}

#[cfg(test)]
mod tests;
