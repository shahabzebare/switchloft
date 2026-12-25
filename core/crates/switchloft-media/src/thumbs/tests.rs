//! Thumbnails, previews and sizes (spec M3-12, R9 and AC5).

use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};

use image::{DynamicImage, ImageFormat, RgbImage, RgbaImage};
use proptest::prelude::*;

use super::*;

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-media-thumbs-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An opaque image of this size as `format`, at `path`.
fn opaque(path: &Path, width: u32, height: u32, format: ImageFormat) {
    let image = RgbImage::from_fn(width, height, |x, y| {
        image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
    });
    DynamicImage::ImageRgb8(image)
        .save_with_format(path, format)
        .expect("writes the image");
}

/// An image with transparent pixels, as `format`, at `path`.
fn with_alpha(path: &Path, width: u32, height: u32, format: ImageFormat) {
    let image = RgbaImage::from_fn(width, height, |x, _| {
        let alpha = if x < width / 2 { 0 } else { 255 };
        image::Rgba([200, 30, 30, alpha])
    });
    let mut bytes = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut bytes, format)
        .expect("encodes the image");
    std::fs::write(path, bytes.into_inner()).expect("writes the image");
}

/// The format and the decoded image of the file at `path`.
fn read(path: &Path) -> (ImageFormat, DynamicImage) {
    let bytes = std::fs::read(path).expect("reads");
    let format = image::guess_format(&bytes).expect("an image");
    let image = image::load_from_memory(&bytes).expect("decodes");
    (format, image)
}

/// AC5, R9: the mock's 64 × 64 JPEG gets a 32 px thumb, and its preview
/// stays 64 × 64: nothing is made larger. Both are JPEGs, and say the
/// original's size.
#[test]
fn a_jpeg_gets_a_32_px_thumb_and_a_preview_never_larger_than_it() {
    let dir = TempDir::new();
    let source = dir.file("original");
    opaque(&source, 64, 64, ImageFormat::Jpeg);
    let thumb = make(&source, &dir.file("original-thumb"), Variant::Thumb).expect("makes");
    let preview = make(&source, &dir.file("original-preview"), Variant::Preview).expect("makes");
    for (made, path, edge) in [
        (thumb, dir.file("original-thumb"), 32),
        (preview, dir.file("original-preview"), 64),
    ] {
        assert_eq!((made.width, made.height), (64, 64));
        assert_eq!(made.format, Format::Jpeg);
        assert_eq!(made.bytes, std::fs::metadata(&path).expect("exists").len());
        let (format, image) = read(&path);
        assert_eq!(format, ImageFormat::Jpeg);
        assert_eq!((image.width(), image.height()), (edge, edge));
    }
    assert_eq!(Format::Jpeg.mime(), "image/jpeg");
}

/// R9: a large image's preview is 480 px on its long edge, with its aspect
/// ratio.
#[test]
fn a_large_images_preview_is_480_px_on_its_long_edge() {
    let dir = TempDir::new();
    let source = dir.file("wide");
    opaque(&source, 1000, 500, ImageFormat::Png);
    let made = make(&source, &dir.file("wide-preview"), Variant::Preview).expect("makes");
    assert_eq!(
        (made.width, made.height, made.format),
        (1000, 500, Format::Jpeg)
    );
    let (_, image) = read(&dir.file("wide-preview"));
    assert_eq!((image.width(), image.height()), (480, 240));
}

/// R9: an image with alpha gets PNG variants that keep it.
#[test]
fn an_image_with_alpha_gets_png_variants_with_alpha() {
    let dir = TempDir::new();
    let source = dir.file("alpha");
    with_alpha(&source, 100, 50, ImageFormat::Png);
    let made = make(&source, &dir.file("alpha-thumb"), Variant::Thumb).expect("makes");
    assert_eq!(
        (made.width, made.height, made.format),
        (100, 50, Format::Png)
    );
    let (format, image) = read(&dir.file("alpha-thumb"));
    assert_eq!(format, ImageFormat::Png);
    assert_eq!((image.width(), image.height()), (32, 16));
    let rgba = image.to_rgba8();
    assert_eq!(rgba.get_pixel(0, 8)[3], 0, "transparent stays transparent");
    assert_eq!(rgba.get_pixel(31, 8)[3], 255);
    assert_eq!(Format::Png.mime(), "image/png");
}

/// R9: a WebP sticker with alpha gets a PNG thumb.
#[test]
fn a_webp_sticker_gets_a_png_thumb() {
    let dir = TempDir::new();
    let source = dir.file("sticker");
    with_alpha(&source, 512, 512, ImageFormat::WebP);
    let made = make(&source, &dir.file("sticker-thumb"), Variant::Thumb).expect("makes");
    assert_eq!(
        (made.width, made.height, made.format),
        (512, 512, Format::Png)
    );
    let (format, image) = read(&dir.file("sticker-thumb"));
    assert_eq!(format, ImageFormat::Png);
    assert_eq!((image.width(), image.height()), (32, 32));
}

/// The size comes from the header; a file that isn't an image has none.
#[test]
fn dimensions_come_from_the_header() {
    let dir = TempDir::new();
    let source = dir.file("photo");
    opaque(&source, 64, 48, ImageFormat::Jpeg);
    assert_eq!(dimensions(&source).expect("reads"), (64, 48));
    let text = dir.file("text");
    std::fs::write(&text, b"waha-mock placeholder\n").expect("writes");
    assert!(matches!(dimensions(&text), Err(ThumbError::Decode)));
    assert!(matches!(
        dimensions(&dir.file("missing")),
        Err(ThumbError::Io(_))
    ));
}

/// A file that isn't an image gets no variant, and no file is left behind.
#[test]
fn a_file_that_isnt_an_image_gets_no_variant() {
    let dir = TempDir::new();
    let text = dir.file("doc");
    std::fs::write(&text, b"%PDF-1.4 not an image").expect("writes");
    let error = make(&text, &dir.file("doc-thumb"), Variant::Thumb).expect_err("not an image");
    assert!(matches!(error, ThumbError::Decode), "{error:?}");
    let mut left: Vec<_> = std::fs::read_dir(&dir.0)
        .expect("lists")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["doc"]);
}

/// An image past the size limit isn't decoded: any contact can send one
/// whose decode would take gigabytes.
#[test]
fn an_image_past_the_size_limit_is_not_decoded() {
    let dir = TempDir::new();
    let source = dir.file("wide");
    opaque(&source, MAX_SIDE + 1, 1, ImageFormat::Png);
    let error = make(&source, &dir.file("wide-thumb"), Variant::Thumb).expect_err("too large");
    assert!(matches!(error, ThumbError::Decode), "{error:?}");
    assert!(!dir.file("wide-thumb").exists());
    let at_the_limit = dir.file("limit");
    opaque(&at_the_limit, MAX_SIDE, 1, ImageFormat::Png);
    make(&at_the_limit, &dir.file("limit-thumb"), Variant::Thumb).expect("decodes");
}

/// Review N1: the budget counts the 8-bit copy too. A 16384² grayscale
/// image is 256 MiB decoded and 768 MiB more as RGB, so it is never
/// decoded; an RGB photo needs no copy.
#[test]
fn a_decode_counts_its_8_bit_copy() {
    use image::ColorType;

    const MIB: u64 = 1024 * 1024;
    assert_eq!(MAX_DECODE_BYTES, 128 * MIB);
    assert_eq!(decode_bytes(16_384, 16_384, ColorType::L8), 1024 * MIB);
    assert_eq!(decode_bytes(4096, 3072, ColorType::Rgb8), 4096 * 3072 * 3);
    assert_eq!(decode_bytes(10, 10, ColorType::Rgba8), 400);
    assert_eq!(decode_bytes(10, 10, ColorType::La8), 200 + 400);
    assert_eq!(decode_bytes(10, 10, ColorType::Rgb16), 600 + 300);
    assert!(decode_bytes(16_384, 16_384, ColorType::L8) > MAX_DECODE_BYTES);
    assert!(decode_bytes(4096, 4096, ColorType::Rgb8) <= MAX_DECODE_BYTES);
    assert!(decode_bytes(8192, 8192, ColorType::Rgba8) > MAX_DECODE_BYTES);
}

/// Review M4: the budget is checked from the header, before anything is
/// decoded. A 10 × 10 grayscale image takes 100 bytes decoded and 300 as
/// RGB: one byte under that is refused, and nothing is left; exactly that
/// is made.
#[test]
fn a_variant_past_its_decode_budget_is_refused() {
    let dir = TempDir::new();
    let source = dir.file("gray");
    let image = image::GrayImage::from_fn(10, 10, |x, y| image::Luma([((x + y) * 10) as u8]));
    DynamicImage::ImageLuma8(image)
        .save_with_format(&source, ImageFormat::Png)
        .expect("writes the image");
    assert_eq!(decode_bytes(10, 10, image::ColorType::L8), 400);
    let dest = dir.file("gray-thumb");
    let error = make_within(&source, &dest, Variant::Thumb, 399).expect_err("over the budget");
    assert!(matches!(error, ThumbError::Decode), "{error:?}");
    let mut left: Vec<_> = std::fs::read_dir(&dir.0)
        .expect("lists")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["gray"]);
    let made = make_within(&source, &dest, Variant::Thumb, 400).expect("within the budget");
    assert_eq!((made.width, made.height), (10, 10));
    assert!(dest.exists());
}

/// A grayscale image is copied to 8-bit RGB for its JPEG variant.
#[test]
fn a_grayscale_image_gets_a_jpeg_thumb() {
    let dir = TempDir::new();
    let source = dir.file("gray");
    let image = image::GrayImage::from_fn(100, 40, |x, _| image::Luma([(x % 256) as u8]));
    DynamicImage::ImageLuma8(image)
        .save_with_format(&source, ImageFormat::Png)
        .expect("writes the image");
    let made = make(&source, &dir.file("gray-thumb"), Variant::Thumb).expect("makes");
    assert_eq!(
        (made.width, made.height, made.format),
        (100, 40, Format::Jpeg)
    );
    let (format, image) = read(&dir.file("gray-thumb"));
    assert_eq!(
        (format, image.width(), image.height()),
        (ImageFormat::Jpeg, 32, 13)
    );
}

#[test]
fn the_edges_are_32_and_480() {
    assert_eq!(edge(Variant::Thumb), THUMB_EDGE);
    assert_eq!(edge(Variant::Preview), PREVIEW_EDGE);
    assert_eq!((THUMB_EDGE, PREVIEW_EDGE, JPEG_QUALITY), (32, 480, 80));
    assert_eq!(fit(64, 64, 32), (32, 32));
    assert_eq!(fit(1000, 500, 480), (480, 240));
    assert_eq!(fit(10, 4000, 32), (1, 32));
    assert_eq!(fit(20, 10, 480), (20, 10));
}

proptest! {
    /// A fitted size is at least 1 × 1, never larger than the image, and its
    /// long edge is `edge` unless the image is smaller.
    #[test]
    fn a_fitted_size_is_never_larger_and_its_long_edge_is_the_edge(
        width in 1u32..20_000,
        height in 1u32..20_000,
        edge in 1u32..1_000,
    ) {
        let (w, h) = fit(width, height, edge);
        prop_assert!(w >= 1 && h >= 1);
        prop_assert!(w <= width && h <= height);
        let long = width.max(height);
        prop_assert_eq!(w.max(h), long.min(edge));
    }
}
