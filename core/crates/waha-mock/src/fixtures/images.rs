//! Procedural JPEGs for the 10k chat (R6): a two-colour gradient with a few
//! discs and bands, all drawn from a seed. No third-party content.

use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};

use super::prng::SplitMix64;

/// Bump this when the drawing, the encoder settings or the `image` crate
/// version changes, so cached files get new names.
pub(crate) const RENDER_VERSION: u32 = 1;

/// JPEG quality. Part of every cached image's name.
pub(crate) const JPEG_QUALITY: u8 = 80;

/// One image to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageSpec {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Picks the colours and shapes.
    pub(crate) variant: u64,
}

/// Renders `spec` as JPEG bytes. The same spec always gives the same bytes.
///
/// # Errors
///
/// The JPEG encoder refuses sides over 65,535 pixels.
pub(crate) fn render(spec: ImageSpec) -> Result<Vec<u8>, image::ImageError> {
    let mut rng = SplitMix64::new(spec.variant ^ 0x1A6E_5EED_0000_0000);
    let mut colour = || {
        let [r, g, b, ..] = rng.next_u64().to_le_bytes();
        [r, g, b]
    };
    let (from, to, accent) = (colour(), colour(), colour());
    let discs: Vec<(f32, f32, f32)> = (0..5)
        .map(|_| {
            let [x, y, r, ..] = rng.next_u64().to_le_bytes();
            (
                f32::from(x) / 255.0,
                f32::from(y) / 255.0,
                0.05 + f32::from(r) / 255.0 * 0.2,
            )
        })
        .collect();
    let band_every = 8 + rng.below(24);

    let (w, h) = (spec.width.max(1), spec.height.max(1));
    let short_side = f32::from(u16::try_from(w.min(h)).unwrap_or(u16::MAX));
    let image = RgbImage::from_fn(w, h, |x, y| {
        let fx = x as f32 / w as f32;
        let fy = y as f32 / h as f32;
        let t = (fx + fy) / 2.0;
        let mut pixel = mix(from, to, t);
        let px = x as f32 / short_side;
        let py = y as f32 / short_side;
        for (cx, cy, radius) in &discs {
            let dx = px - cx * w as f32 / short_side;
            let dy = py - cy * h as f32 / short_side;
            if dx * dx + dy * dy < radius * radius {
                pixel = mix(pixel, accent, 0.65);
            }
        }
        if (u64::from(y) / band_every).is_multiple_of(7) {
            pixel = mix(pixel, [255, 255, 255], 0.12);
        }
        Rgb(pixel)
    });

    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, JPEG_QUALITY).encode_image(&image)?;
    Ok(bytes)
}

/// True if `bytes` is a whole JPEG: it starts with SOI and ends with EOI. A
/// file cut short by a crash or a full disk fails this.
pub(crate) fn is_complete_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8]) && bytes.ends_with(&[0xFF, 0xD9])
}

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let channel = |x: u8, y: u8| {
        let value = f32::from(x) + (f32::from(y) - f32::from(x)) * t.clamp(0.0, 1.0);
        // In 0.0..=255.0 by construction.
        value.round() as u8
    };
    [
        channel(a[0], b[0]),
        channel(a[1], b[1]),
        channel(a[2], b[2]),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_jpeg_of_the_requested_size() {
        let spec = ImageSpec {
            width: 48,
            height: 96,
            variant: 3,
        };
        let bytes = render(spec).expect("renders");
        assert!(is_complete_jpeg(&bytes));
        assert!(
            !is_complete_jpeg(&bytes[..bytes.len() - 1]),
            "a cut file isn't complete"
        );
        let image = image::load_from_memory(&bytes).expect("a decodable JPEG");
        assert_eq!((image.width(), image.height()), (48, 96));
    }

    /// If this fails after a change to the drawing, the quality or the `image`
    /// crate, bump RENDER_VERSION so cached files get new names, then pin the
    /// new hash.
    #[test]
    fn a_render_change_is_noticed() {
        use sha2::{Digest, Sha256};
        let bytes = render(ImageSpec {
            width: 16,
            height: 16,
            variant: 7,
        })
        .expect("renders");
        let hash: String = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        assert_eq!(
            hash, "413507e56add221884da56807087e2af7efd00606e0ac384881a2f6d31882b5c",
            "bump RENDER_VERSION, then pin this"
        );
    }

    #[test]
    fn the_same_spec_gives_the_same_bytes_and_variants_differ() {
        let spec = ImageSpec {
            width: 32,
            height: 32,
            variant: 1,
        };
        let render = |spec| render(spec).expect("renders");
        assert_eq!(render(spec), render(spec));
        assert_ne!(render(spec), render(ImageSpec { variant: 2, ..spec }));
    }
}
