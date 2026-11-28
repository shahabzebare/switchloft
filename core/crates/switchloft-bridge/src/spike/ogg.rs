//! **Spike code (P0-10, #11).** The length of an Ogg Opus voice note, read
//! from its headers: the last page's granule position minus the pre-skip, at
//! Opus's fixed 48 kHz. No decoding. `switchloft-voice` (#16) replaces it.

/// The length in milliseconds, or `None` when `bytes` isn't Ogg Opus.
pub(crate) fn opus_duration_ms(_bytes: &[u8]) -> Option<u32> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: u32) -> Vec<u8> {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tools/fixtures/voice")
            .join(format!("tone-{seconds}s.ogg"));
        std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"))
    }

    #[test]
    fn committed_tones_have_their_named_length() {
        for seconds in [1, 5, 30, 150] {
            assert_eq!(
                opus_duration_ms(&tone(seconds)),
                Some(seconds * 1000),
                "tone-{seconds}s.ogg"
            );
        }
    }

    #[test]
    fn other_data_has_no_length() {
        assert_eq!(opus_duration_ms(b""), None);
        assert_eq!(opus_duration_ms(b"not an ogg file at all"), None);
        let mut jpeg_like = vec![0xFF, 0xD8, 0xFF];
        jpeg_like.extend_from_slice(&[0; 64]);
        assert_eq!(opus_duration_ms(&jpeg_like), None);
    }

    #[test]
    fn ogg_without_an_opus_header_has_no_length() {
        let mut bytes = tone(1);
        let header = 27 + usize::from(bytes[26]);
        bytes[header..header + 8].copy_from_slice(b"OpusXXXX");
        assert_eq!(opus_duration_ms(&bytes), None);
    }

    #[test]
    fn truncated_files_never_panic() {
        let bytes = tone(5);
        for len in [0, 3, 26, 27, 30, 40, 100, bytes.len() / 2, bytes.len() - 1] {
            let _ = opus_duration_ms(&bytes[..len]);
        }
    }

    #[test]
    fn a_page_without_a_granule_is_skipped() {
        // A last page whose granule is -1 (no packet ends on it) must not
        // count: the length comes from the page before it.
        let mut bytes = tone(1);
        let last = bytes
            .windows(4)
            .rposition(|w| w == b"OggS")
            .expect("a page");
        let mut extra = bytes[last..].to_vec();
        extra[6..14].copy_from_slice(&(-1i64).to_le_bytes());
        bytes.extend_from_slice(&extra);
        assert_eq!(opus_duration_ms(&bytes), Some(1000));
    }
}
