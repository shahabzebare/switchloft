//! Procedural JPEGs for the 10k chat (R6): gradients and shapes drawn from a
//! seed, with no third-party content.

/// One image to render.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ImageSpec {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Picks the colours and shapes.
    pub(crate) variant: u64,
}

/// Renders `spec` as JPEG bytes.
pub(crate) fn render(_spec: ImageSpec) -> Vec<u8> {
    Vec::new()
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
        let bytes = render(spec);
        assert_eq!(bytes.get(..3), Some(&[0xFF, 0xD8, 0xFF][..]), "JPEG magic");
        let image = image::load_from_memory(&bytes).expect("a decodable JPEG");
        assert_eq!((image.width(), image.height()), (48, 96));
    }

    #[test]
    fn the_same_spec_gives_the_same_bytes_and_variants_differ() {
        let spec = ImageSpec {
            width: 32,
            height: 32,
            variant: 1,
        };
        assert_eq!(render(spec), render(spec));
        assert_ne!(render(spec), render(ImageSpec { variant: 2, ..spec }));
    }
}
