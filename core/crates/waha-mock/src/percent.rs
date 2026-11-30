//! Percent-decoding for path segments (spec M3-02, R7 and R8).
//!
//! Hand-written so the mock needs no extra crate. Unlike form decoding, `+`
//! stays a plus sign. A `%` not followed by two hex digits is kept as it is,
//! and bytes that aren't valid UTF-8 become U+FFFD.

/// Decodes every `%XX` sequence in `text`.
pub(crate) fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'%'
            && let (Some(high), Some(low)) = (
                bytes.get(i + 1).copied().and_then(hex),
                bytes.get(i + 2).copied().and_then(hex),
            )
        {
            out.push(high << 4 | low);
            i += 3;
        } else {
            out.push(byte);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        b'A'..=b'F' => Some(digit - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_sequences_are_decoded() {
        assert_eq!(decode("22222222222%40c.us"), "22222222222@c.us");
        assert_eq!(decode("a%2Fb%2db"), "a/b-b");
        assert_eq!(decode("%64%65%76"), "dev");
    }

    #[test]
    fn plus_stays_a_plus() {
        assert_eq!(decode("a+b"), "a+b");
    }

    #[test]
    fn broken_sequences_are_kept() {
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%4"), "%4");
        assert_eq!(decode("%zz"), "%zz");
    }

    #[test]
    fn invalid_utf8_is_replaced() {
        assert_eq!(decode("a%FFb"), "a\u{FFFD}b");
        assert_eq!(decode("%D9%84"), "ل");
    }
}
