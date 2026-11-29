//! **Spike code (P0-10, #11).** The length of an Ogg Opus voice note, read
//! from its headers: the last page's granule position minus the pre-skip, at
//! Opus's fixed 48 kHz. No decoding. `switchloft-voice` (#16) replaces it.
//!
//! Assumes one Opus stream that starts at granule 0, as WhatsApp's and
//! ffmpeg's files do. It doesn't check page CRCs or stream serials, so a
//! chained or multiplexed file, or a capture pattern inside the payload,
//! can give a wrong length (never a panic).

/// Opus always counts granules (samples) at 48 kHz, whatever the input rate.
const OPUS_RATE: i64 = 48_000;
/// Every Ogg page starts with this capture pattern.
const CAPTURE: &[u8; 4] = b"OggS";

/// The length in milliseconds, or `None` when `bytes` isn't Ogg Opus.
pub(crate) fn opus_duration_ms(bytes: &[u8]) -> Option<u32> {
    let samples = last_granule(bytes)?.checked_sub(i64::from(pre_skip(bytes)?))?;
    if samples < 0 {
        return None;
    }
    // Rounded to the nearest millisecond.
    u32::try_from(samples.checked_mul(1000)?.checked_add(OPUS_RATE / 2)? / OPUS_RATE).ok()
}

/// The pre-skip from the `OpusHead` packet on the first page.
fn pre_skip(bytes: &[u8]) -> Option<u16> {
    if bytes.get(..4)? != CAPTURE {
        return None;
    }
    let segments = usize::from(*bytes.get(26)?);
    let head = bytes.get(27 + segments..)?;
    if head.get(..8)? != b"OpusHead" {
        return None;
    }
    Some(u16::from_le_bytes([*head.get(10)?, *head.get(11)?]))
}

/// The granule position of the last page that has one. A page where no
/// packet ends has granule -1 and is skipped.
fn last_granule(bytes: &[u8]) -> Option<i64> {
    let mut end = bytes.len();
    while let Some(at) = bytes.get(..end)?.windows(4).rposition(|w| w == CAPTURE) {
        // Byte 4 is the stream structure version, always 0.
        if bytes.get(at + 4) == Some(&0)
            && let Some(raw) = bytes.get(at + 6..at + 14)
            && let Ok(raw) = <[u8; 8]>::try_from(raw)
            && i64::from_le_bytes(raw) >= 0
        {
            return Some(i64::from_le_bytes(raw));
        }
        end = at;
    }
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

    /// `tone(1)` with its last granule replaced.
    fn tone_with_last_granule(granule: i64) -> Vec<u8> {
        let mut bytes = tone(1);
        let last = bytes
            .windows(4)
            .rposition(|w| w == b"OggS")
            .expect("a page");
        bytes[last + 6..last + 14].copy_from_slice(&granule.to_le_bytes());
        bytes
    }

    #[test]
    fn lengths_round_to_the_nearest_millisecond() {
        // tone-1s.ogg has a pre-skip of 312 samples.
        assert_eq!(
            opus_duration_ms(&tone_with_last_granule(312 + 47_999)),
            Some(1000)
        );
        assert_eq!(
            opus_duration_ms(&tone_with_last_granule(312 + 47_975)),
            Some(999)
        );
    }

    #[test]
    fn granules_below_the_pre_skip_or_too_big_have_no_length() {
        assert_eq!(opus_duration_ms(&tone_with_last_granule(100)), None);
        assert_eq!(opus_duration_ms(&tone_with_last_granule(i64::MAX)), None);
    }

    #[test]
    fn any_single_byte_change_never_panics() {
        let bytes = tone(1);
        for at in 0..bytes.len() {
            let mut changed = bytes.clone();
            changed[at] ^= 0xFF;
            let _ = opus_duration_ms(&changed);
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
