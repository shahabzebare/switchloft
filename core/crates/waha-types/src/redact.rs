//! Secret scrubbing for log lines and error text (spec M1-02, Plan §8).
//!
//! [`scrub`] masks the value of a WAHA API key wherever the name `x-api-key`
//! (any ASCII case) appears in one of three forms:
//! - header form: `X-Api-Key: <value>`. A plain value runs to the end of the
//!   line or to an unescaped `"` (the end of a `Debug` string), so it never
//!   stops early at a space or comma;
//! - JSON or `Debug` form: `"x-api-key": "<value>"`, also compact
//!   (`"x-api-key":"`) and inside an escaped `Debug` string
//!   (`\"x-api-key\":\"`). The value runs to its closing quote. A bare
//!   value (`"x-api-key": 12345`) runs to the next `,`, `}`, `]`, quote,
//!   backslash or whitespace; `null`, `true` and `false` are kept;
//! - query form: `x-api-key=<value>`, up to the next `&`, whitespace, quote
//!   or the end of the text. Backslashes right before that quote are the
//!   quote's escaping inside a `Debug` string (`url=\"h?x-api-key=<value>\"`),
//!   so they stay outside the value and the escaping stays balanced.
//!
//! A value that opens with a quote after any of the three markers is masked up
//! to its closing quote. Only the value changes: the marker and the text
//! around it are kept. Empty values and values that are already [`REDACTED`]
//! are left alone, so `scrub` is idempotent.
//!
//! This is defence in depth only. Code must still never log an API key, a
//! passphrase, message bodies or whole session configs (proxy passwords, HMAC
//! keys). Logs stay on this machine: there is no telemetry.
//!
//! These shapes are not caught, so the value stays readable:
//! - other names: `apiKey=<value>`, `Authorization: <value>`, and
//!   percent-encoded names such as `x-api-key%3D<value>`;
//! - the `Debug` form of a tuple, as in a `Vec<(&str, String)>` of headers
//!   or query pairs: `("x-api-key", "<value>")`;
//! - blanks around `=`: `x-api-key = <value>` or `x-api-key= <value>`;
//! - other separators and quotes: `"x-api-key" => "<value>"`,
//!   `{'x-api-key': '<value>'}`, and pretty JSON with a line break after the
//!   colon;
//! - a header value that itself holds an unescaped `"`, as in
//!   `X-Api-Key: ab"cd`: the quote is taken as the end of a `Debug` string,
//!   so the part after it (`"cd`) stays readable;
//! - a query value that ends in a backslash right before a quote, as in
//!   `x-api-key=ab\"`: the backslash is taken as the quote's escaping, so it
//!   stays readable after the mask (`x-api-key=***\"`).
//!
//! The scan is dependency-free and allocation-free when the text has no
//! `x-api-key`. Matching is ASCII case-insensitive and compares bytes in
//! place, so byte offsets always fall on `char` boundaries.

use std::borrow::Cow;

/// The text that replaces every secret value.
pub const REDACTED: &str = "***";

/// The marker, in lowercase. Matching ignores ASCII case.
const PATTERN: &[u8] = b"x-api-key";

/// Returns `text` with the value after every API-key marker replaced by
/// [`REDACTED`]. Text without a key comes back borrowed and unchanged.
///
/// # Examples
///
/// ```
/// use std::borrow::Cow;
/// use waha_types::redact::scrub;
///
/// assert_eq!(
///     scrub("GET /ws?x-api-key=SECRET&session=default"),
///     "GET /ws?x-api-key=***&session=default"
/// );
/// // Text without a key is not copied.
/// assert!(matches!(scrub("GET /api/sessions"), Cow::Borrowed(_)));
/// ```
#[must_use = "log the scrubbed text, not the input"]
pub fn scrub(text: &str) -> Cow<'_, str> {
    let bytes = text.as_bytes();
    let Some(first) = find_pattern(bytes, 0) else {
        return Cow::Borrowed(text);
    };
    // Built lazily on the first real replacement.
    let mut out: Option<String> = None;
    // `text[..copied]` is already in `out`.
    let mut copied = 0;
    let mut found = Some(first);
    while let Some(at) = found {
        let after = at + PATTERN.len();
        let mut next = after;
        if let Some((start, end)) = value_span(bytes, after) {
            let value = &text[start..end];
            if !value.is_empty() && value != REDACTED {
                let o = out.get_or_insert_with(|| String::with_capacity(text.len()));
                o.push_str(&text[copied..start]);
                o.push_str(REDACTED);
                copied = end;
            }
            next = end;
        }
        found = find_pattern(bytes, next);
    }
    match out {
        None => Cow::Borrowed(text),
        Some(mut o) => {
            o.push_str(&text[copied..]);
            Cow::Owned(o)
        }
    }
}

/// Finds the next `x-api-key`, in any ASCII case, at or after `from`.
fn find_pattern(bytes: &[u8], from: usize) -> Option<usize> {
    let last = bytes.len().checked_sub(PATTERN.len())?;
    (from..=last).find(|&i| {
        (bytes[i] | 0x20) == PATTERN[0] && bytes[i..i + PATTERN.len()].eq_ignore_ascii_case(PATTERN)
    })
}

/// Returns the byte range of the secret value that follows the marker ending
/// at `after`, or `None` when the marker is not followed by one of the forms.
/// Every returned offset sits next to an ASCII byte or at the end of the text,
/// so it is a `char` boundary.
fn value_span(b: &[u8], after: usize) -> Option<(usize, usize)> {
    if b.get(after) == Some(&b'=') {
        // Query form.
        let start = after + 1;
        if let Some(quoted) = quoted_value(b, start) {
            return Some(quoted);
        }
        let end = scan(b, start, |c| {
            c == b'&' || c.is_ascii_whitespace() || c == b'"' || c == b'\''
        });
        if b.get(end) != Some(&b'"') {
            return Some((start, end));
        }
        // Inside a Debug string the closing quote is escaped: the backslashes
        // right before it belong to the quote, not to the value.
        let escaping = b[start..end]
            .iter()
            .rev()
            .take_while(|&&c| c == b'\\')
            .count();
        return Some((start, end - escaping));
    }
    // JSON form: the name's closing quote, escaped inside a Debug string.
    let mut i = skip(b, after, |c| c == b'\\');
    let json = b.get(i) == Some(&b'"');
    if json {
        i += 1;
    } else {
        i = after;
    }
    i = skip(b, i, is_blank);
    if b.get(i) != Some(&b':') {
        return None;
    }
    let start = skip(b, i + 1, is_blank);
    if let Some(quoted) = quoted_value(b, start) {
        return Some(quoted);
    }
    if json {
        // A bare value: a number, or text written without quotes. It ends
        // where a JSON value would, or at a quote or backslash (the end of a
        // Debug string). The JSON literals are not secrets.
        let end = scan(b, start, |c| {
            matches!(c, b',' | b'}' | b']' | b'"' | b'\\') || c.is_ascii_whitespace()
        });
        return match &b[start..end] {
            b"null" | b"true" | b"false" => None,
            _ => Some((start, end)),
        };
    }
    // Header form: a plain value runs to the line end or an unescaped quote.
    Some((start, quoted_end(b, start, 0)))
}

/// If a quote (escaped by `level` backslashes) opens at `at`, returns the span
/// of the quoted value up to its closing quote at the same escape level.
fn quoted_value(b: &[u8], at: usize) -> Option<(usize, usize)> {
    let quote = skip(b, at, |c| c == b'\\');
    if b.get(quote) != Some(&b'"') {
        return None;
    }
    let start = quote + 1;
    Some((start, quoted_end(b, start, quote - at)))
}

/// Finds where a quoted value that starts at `start` ends, for a string whose
/// quotes carry `level` escaping backslashes: 0 in plain JSON, 1 inside a
/// Debug string, 3 inside a Debug string of a Debug string.
///
/// Each layer of escaping maps a run of `n` backslashes before a quote to
/// `2n + 1`, so the closing quote has `level` backslashes modulo
/// `2 * (level + 1)` in front of it, while quotes escaped inside the value
/// never do. The value ends before those `level` backslashes. A line break or
/// the end of the text also ends it (an unterminated value).
fn quoted_end(b: &[u8], start: usize, level: usize) -> usize {
    let modulus = 2 * (level + 1);
    let mut run = 0;
    for (k, &c) in b.iter().enumerate().skip(start) {
        match c {
            b'\\' => {
                run += 1;
                continue;
            }
            b'"' if run % modulus == level => return k - level,
            b'\r' | b'\n' => return k,
            _ => {}
        }
        run = 0;
    }
    b.len()
}

/// Returns the first index at or after `from` whose byte matches `stop`, or
/// the end of the text.
fn scan(b: &[u8], from: usize, stop: impl Fn(u8) -> bool) -> usize {
    b.iter()
        .skip(from)
        .position(|&c| stop(c))
        .map_or(b.len(), |p| from + p)
}

/// Returns the first index at or after `from` whose byte does not match
/// `skip_it`, or the end of the text.
fn skip(b: &[u8], from: usize, skip_it: impl Fn(u8) -> bool) -> usize {
    scan(b, from, |c| !skip_it(c))
}

/// A space or a tab.
fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

#[cfg(test)]
mod tests {
    use super::{REDACTED, scrub};
    use proptest::prelude::*;
    use std::borrow::Cow;

    /// Scrubs `text` and returns the result as an owned string.
    fn s(text: &str) -> String {
        scrub(text).into_owned()
    }

    /// Asserts that `text` comes back borrowed (no copy) and unchanged.
    fn assert_borrowed(text: &str) {
        match scrub(text) {
            Cow::Borrowed(out) => {
                assert_eq!(out, text);
                assert!(std::ptr::eq(out, text), "not the same slice: {text:?}");
            }
            Cow::Owned(out) => panic!("expected borrowed for {text:?}, got owned {out:?}"),
        }
    }

    // ---- AC1: table tests -------------------------------------------------

    #[test]
    fn scrubs_header_form_at_start_middle_and_end_of_a_line() {
        // Start of a line, with more header lines after it.
        assert_eq!(
            s("X-Api-Key: SECRET\r\nHost: h"),
            "X-Api-Key: ***\r\nHost: h"
        );
        assert_eq!(s("X-Api-Key: SECRET\nHost: h"), "X-Api-Key: ***\nHost: h");
        // Middle of a line: a plain header value runs to the end of the line,
        // so later text on the same line is masked too (over-redaction).
        assert_eq!(
            s("sent X-Api-Key: SECRET with accept: json\nnext"),
            "sent X-Api-Key: ***\nnext"
        );
        // Middle of a line, inside a Debug string: stops at the closing quote.
        assert_eq!(
            s(r#"header="X-Api-Key: SECRET" next=1"#),
            r#"header="X-Api-Key: ***" next=1"#
        );
        // End of a line.
        assert_eq!(s("request X-Api-Key: SECRET"), "request X-Api-Key: ***");
        // No space after the colon, and a tab.
        assert_eq!(s("X-Api-Key:SECRET"), "X-Api-Key:***");
        assert_eq!(s("X-Api-Key:\tSECRET"), "X-Api-Key:\t***");
    }

    #[test]
    fn scrubs_json_and_debug_form_at_start_middle_and_end_of_a_line() {
        // Start of a line.
        assert_eq!(
            s(r#""x-api-key": "SECRET", "session": "default"}"#),
            r#""x-api-key": "***", "session": "default"}"#
        );
        // Middle of a line (Debug of a header map).
        assert_eq!(
            s(r#"headers={"accept": "application/json", "x-api-key": "SECRET", "host": "h"}"#),
            r#"headers={"accept": "application/json", "x-api-key": "***", "host": "h"}"#
        );
        // End of a line.
        assert_eq!(
            s(r#"body {"x-api-key": "SECRET"}"#),
            r#"body {"x-api-key": "***"}"#
        );
        // Compact JSON as serde_json::to_string writes it.
        assert_eq!(
            s(r#"{"session":"default","x-api-key":"SECRET"}"#),
            r#"{"session":"default","x-api-key":"***"}"#
        );
        // An unterminated value is masked to the end of the line.
        assert_eq!(
            s("cut {\"x-api-key\": \"SECRET\nnext"),
            "cut {\"x-api-key\": \"***\nnext"
        );
    }

    #[test]
    fn scrubs_query_form_up_to_ampersand_whitespace_quote_or_end() {
        // Start of a line.
        assert_eq!(
            s("x-api-key=SECRET&session=default"),
            "x-api-key=***&session=default"
        );
        // Middle of a line.
        assert_eq!(
            s("GET https://h/ws?x-api-key=SECRET&session=* HTTP/1.1"),
            "GET https://h/ws?x-api-key=***&session=* HTTP/1.1"
        );
        // End of a line.
        assert_eq!(
            s("wss://h/ws?session=default&x-api-key=SECRET"),
            "wss://h/ws?session=default&x-api-key=***"
        );
        // Every terminator: whitespace, quotes, line breaks.
        assert_eq!(s("x-api-key=SECRET tail"), "x-api-key=*** tail");
        assert_eq!(s("x-api-key=SECRET\ttail"), "x-api-key=***\ttail");
        assert_eq!(s("x-api-key=SECRET\ntail"), "x-api-key=***\ntail");
        assert_eq!(s("x-api-key=SECRET\r\ntail"), "x-api-key=***\r\ntail");
        assert_eq!(
            s(r#"url="h?x-api-key=SECRET" n=1"#),
            r#"url="h?x-api-key=***" n=1"#
        );
        assert_eq!(
            s("url='h?x-api-key=SECRET' n=1"),
            "url='h?x-api-key=***' n=1"
        );
    }

    #[test]
    fn matches_every_pattern_in_mixed_case() {
        assert_eq!(s("x-API-key: SECRET"), "x-API-key: ***");
        assert_eq!(s("X-API-KEY: SECRET"), "X-API-KEY: ***");
        assert_eq!(s("x-api-key: SECRET"), "x-api-key: ***");
        assert_eq!(s(r#"{"X-Api-KEY": "SECRET"}"#), r#"{"X-Api-KEY": "***"}"#);
        assert_eq!(s("?X-API-KEY=SECRET&a=1"), "?X-API-KEY=***&a=1");
        assert_eq!(s("?x-Api-Key=SECRET"), "?x-Api-Key=***");
    }

    #[test]
    fn text_without_a_key_is_returned_borrowed_and_unchanged() {
        for text in [
            "",
            "hello",
            "GET https://h/api/sessions?session=default&limit=10",
            "api-key: abc",
            "x-api: abc",
            "x_api_key=abc",
            "Authorization: Bearer abc",
            "مرحبا بالعالم",
            "multi\nline\r\ntext",
        ] {
            assert_borrowed(text);
        }
    }

    #[test]
    fn mention_of_the_header_name_without_a_value_is_unchanged() {
        for text in [
            "set the X-Api-Key header",
            "x-api-key",
            "missing x-api-key",
            "the x-api-key= param is empty",
            "X-Api-Key:",
            "X-Api-Key:   ",
            "X-Api-Key:\r\nHost: h",
            "x-api-keys=abc",
            "/x-api-key/abc",
            r#""x-api-key" is required"#,
            r#""x-api-key": null"#,
            r#"{"x-api-key":null}"#,
            r#"{"x-api-key": true, "s": 1}"#,
            r#"{"x-api-key": false}"#,
            r#""x-api-key": ***"#,
        ] {
            assert_borrowed(text);
        }
    }

    #[test]
    fn bare_json_value_after_a_quoted_name_is_scrubbed() {
        // A number, or a value written without quotes.
        assert_eq!(
            s(r#"{"x-api-key": 12345, "s": 1}"#),
            r#"{"x-api-key": ***, "s": 1}"#
        );
        assert_eq!(s(r#"{"X-API-KEY":abc123}"#), r#"{"X-API-KEY":***}"#);
        assert_eq!(s(r#"[{"x-api-key": 7]"#), r#"[{"x-api-key": ***]"#);
        // End of the text, and the end of a line.
        assert_eq!(s(r#""x-api-key": abc"#), r#""x-api-key": ***"#);
        assert_eq!(s("\"x-api-key\": abc\nnext"), "\"x-api-key\": ***\nnext");
        // JSON inside a Debug string, where the quotes are escaped.
        assert_eq!(
            s(r#"body="{\"x-api-key\": 12345}""#),
            r#"body="{\"x-api-key\": ***}""#
        );
        assert_eq!(
            s(r#"body="{\"x-api-key\":12345,\"s\":1}""#),
            r#"body="{\"x-api-key\":***,\"s\":1}""#
        );
    }

    #[test]
    fn keeps_other_query_params_and_surrounding_text() {
        assert_eq!(
            s(
                "ws connect url=wss://h:3000/ws?session=default&x-api-key=SECRET&events=message.any done"
            ),
            "ws connect url=wss://h:3000/ws?session=default&x-api-key=***&events=message.any done"
        );
    }

    #[test]
    fn scrubs_every_occurrence_in_one_text() {
        let text = "a?x-api-key=K1&b=2 X-Api-Key: K2\n{\"x-api-key\": \"K3\"} x-api-key=K4";
        let out = s(text);
        assert_eq!(
            out,
            "a?x-api-key=***&b=2 X-Api-Key: ***\n{\"x-api-key\": \"***\"} x-api-key=***"
        );
        for key in ["K1", "K2", "K3", "K4"] {
            assert!(!out.contains(key), "{key} survived in {out:?}");
        }
    }

    #[test]
    fn json_value_with_escaped_quote_is_fully_scrubbed() {
        assert_eq!(
            s(r#"{"x-api-key": "ab\"cd", "s": 1}"#),
            r#"{"x-api-key": "***", "s": 1}"#
        );
        // A value that ends in an escaped backslash.
        assert_eq!(
            s(r#"{"x-api-key": "ab\\", "s": "t"}"#),
            r#"{"x-api-key": "***", "s": "t"}"#
        );
    }

    #[test]
    fn header_value_inside_a_debug_string_stops_at_the_closing_quote() {
        assert_eq!(
            s(r#"req headers="X-Api-Key: SECRET" status=200"#),
            r#"req headers="X-Api-Key: ***" status=200"#
        );
        // An escaped quote inside the value does not end it.
        assert_eq!(
            s(r#"h="X-Api-Key: ab\"cd" n=1"#),
            r#"h="X-Api-Key: ***" n=1"#
        );
    }

    #[test]
    fn json_embedded_in_a_debug_string_is_scrubbed() {
        // tracing renders a &str field with Debug, so JSON text in a field has
        // its quotes escaped.
        let json = r#"{"x-api-key":"SECRET","session":"default"}"#;
        let field = format!("body={json:?}");
        let masked = format!("body={:?}", r#"{"x-api-key":"***","session":"default"}"#);
        assert_eq!(s(&field), masked);
        // The same with spaces, and with an escaped quote in the key.
        let json = r#"{"x-api-key": "ab\"cd", "session": "default"}"#;
        let field = format!("body={json:?} n=1");
        let masked = format!(
            "body={:?} n=1",
            r#"{"x-api-key": "***", "session": "default"}"#
        );
        assert_eq!(s(&field), masked);
    }

    #[test]
    fn query_value_inside_a_debug_string_ends_before_the_escaping_backslash() {
        // tracing renders a &str field with Debug, so the quotes around a URL
        // inside that field are escaped. The backslash belongs to the quote.
        assert_eq!(
            s(r#"body="..url=\"h?x-api-key=SECRET\" n=1""#),
            r#"body="..url=\"h?x-api-key=***\" n=1""#
        );
        // The same built with Debug, at one and two levels.
        let field = format!("url={:?}", "h?x-api-key=SECRET");
        let masked = format!("url={:?}", "h?x-api-key=***");
        assert_eq!(
            s(&format!("body={field:?} n=1")),
            format!("body={masked:?} n=1")
        );
        assert_eq!(
            s(&format!("outer={:?}", format!("body={field:?}"))),
            format!("outer={:?}", format!("body={masked:?}"))
        );
        // A backslash inside the key is still masked with it.
        let field = format!("url={:?}", r"h?x-api-key=SE\CRET");
        assert_eq!(
            s(&format!("body={field:?} n=1")),
            format!("body={masked:?} n=1")
        );
        assert_eq!(s(r"x-api-key=SE\CRET&a=1"), "x-api-key=***&a=1");
        assert_eq!(s(r"x-api-key=SECRET\ tail"), "x-api-key=*** tail");
    }

    #[test]
    fn quoted_values_after_header_and_query_markers_are_scrubbed() {
        // A quoted value after the header marker.
        assert_eq!(s(r#"x-api-key: "SECRET" n=1"#), r#"x-api-key: "***" n=1"#);
        // A tracing field named `x-api-key` with a Debug value.
        assert_eq!(s(r#"x-api-key="SECRET" n=1"#), r#"x-api-key="***" n=1"#);
    }

    #[test]
    fn empty_or_already_masked_values_stay_borrowed() {
        for text in [
            "x-api-key=&a=1",
            "x-api-key=***&a=1",
            "x-api-key=***",
            "X-Api-Key: ***",
            "X-Api-Key: ***\r\nHost: h",
            r#"{"x-api-key": "***"}"#,
            r#"{"x-api-key": ""}"#,
            r#"{"x-api-key":"***"}"#,
            r#"x-api-key="***""#,
        ] {
            assert_borrowed(text);
        }
    }

    #[test]
    fn non_ascii_text_around_a_key_keeps_char_boundaries() {
        assert_eq!(
            s("مرحبا X-Api-Key: سر\nالتالي"),
            "مرحبا X-Api-Key: ***\nالتالي"
        );
        // 'İ' changes length under Unicode lowercasing; ASCII-only matching
        // keeps every byte offset.
        assert_eq!(s("İx-api-key=ключ&é=1"), "İx-api-key=***&é=1");
        assert_eq!(
            s(r#"{"x-api-key": "ключ", "ä": "ö"}"#),
            r#"{"x-api-key": "***", "ä": "ö"}"#
        );
    }

    // ---- AC2: property tests ----------------------------------------------

    /// `x-api-key` with random ASCII casing.
    fn pattern_casing() -> impl Strategy<Value = String> {
        proptest::collection::vec(any::<bool>(), 9).prop_map(|upper| {
            "x-api-key"
                .chars()
                .zip(upper)
                .map(|(c, up)| if up { c.to_ascii_uppercase() } else { c })
                .collect()
        })
    }

    /// Filler text that cannot contain the pattern (no `x` or `X`), but may
    /// contain quotes, colons, equals signs and non-ASCII letters.
    fn filler() -> impl Strategy<Value = String> {
        "[a-wyzA-WYZ0-9 ,.;:/?=&(){}\"'é]{0,24}"
    }

    /// Escapes `raw` as the inside of a JSON string.
    fn json_escape(raw: &str) -> String {
        raw.replace('\\', "\\\\").replace('"', "\\\"")
    }

    proptest! {
        #[test]
        fn no_key_survives_in_header_form(
            prefix in filler(),
            name in pattern_casing(),
            sep in "[ \t]{0,3}",
            // Printable ASCII without `"`; the first character is not a space
            // (leading blanks are skipped) and the last is not `\` (it would
            // escape a closing quote).
            key in "[!#-~][ !#-~]{6,62}[!#-\\[\\]-~]",
            end in prop_oneof![Just(""), Just("\r\n"), Just("\n"), Just("\"")],
            suffix in filler(),
        ) {
            let suffix = if end.is_empty() { String::new() } else { format!("{end}{suffix}") };
            let text = format!("{prefix}{name}:{sep}{key}{suffix}");
            let out = s(&text);
            prop_assert_eq!(&out, &format!("{prefix}{name}:{sep}{REDACTED}{suffix}"));
            prop_assume!(!prefix.contains(&key) && !suffix.contains(&key));
            prop_assert!(!out.contains(&key));
        }

        #[test]
        fn no_key_survives_in_json_form(
            prefix in filler(),
            name in pattern_casing(),
            before in "[ \t]{0,2}",
            after in "[ \t]{0,2}",
            // Any printable ASCII, including `"` and `\`, escaped as JSON.
            key in "[ -~]{8,64}",
            suffix in filler(),
        ) {
            let escaped = json_escape(&key);
            let text = format!(
                "{prefix}{{\"{name}\"{before}:{after}\"{escaped}\", \"session\": \"default\"}}{suffix}"
            );
            let out = s(&text);
            prop_assert_eq!(
                &out,
                &format!("{prefix}{{\"{name}\"{before}:{after}\"{REDACTED}\", \"session\": \"default\"}}{suffix}")
            );
            prop_assume!(!prefix.contains(&escaped) && !suffix.contains(&escaped));
            prop_assert!(!out.contains(&escaped));
        }

        #[test]
        fn no_key_survives_in_json_inside_a_debug_string(
            prefix in filler(),
            name in pattern_casing(),
            sep in " {0,2}",
            key in "[ -~]{8,64}",
            suffix in filler(),
        ) {
            let json = format!("{{\"{name}\":{sep}\"{}\",\"session\":\"default\"}}", json_escape(&key));
            let masked = format!("{{\"{name}\":{sep}\"{REDACTED}\",\"session\":\"default\"}}");
            let text = format!("{prefix} body={json:?}{suffix}");
            let out = s(&text);
            prop_assert_eq!(&out, &format!("{prefix} body={masked:?}{suffix}"));
            let debug_key = format!("{:?}", json_escape(&key));
            let debug_key = &debug_key[1..debug_key.len() - 1];
            prop_assume!(!prefix.contains(debug_key) && !suffix.contains(debug_key));
            prop_assert!(!out.contains(debug_key));
        }

        #[test]
        fn no_key_survives_in_query_form(
            prefix in filler(),
            name in pattern_casing(),
            // Printable ASCII without the query terminators (`&`, space, `"`, `'`).
            key in "[!#-%(-~][!#-%(-~]{7,63}",
            end in prop_oneof![Just(""), Just("&"), Just(" "), Just("\t"), Just("\n"), Just("\""), Just("'")],
            suffix in filler(),
        ) {
            // A backslash right before a quote is taken as its escaping (see
            // the module docs), so that one shape is not a whole key.
            prop_assume!(!(end == "\"" && key.ends_with('\\')));
            let suffix = if end.is_empty() { String::new() } else { format!("{end}{suffix}") };
            let text = format!("{prefix}{name}={key}{suffix}");
            let out = s(&text);
            prop_assert_eq!(&out, &format!("{prefix}{name}={REDACTED}{suffix}"));
            prop_assume!(!prefix.contains(&key) && !suffix.contains(&key));
            prop_assert!(!out.contains(&key));
        }

        #[test]
        fn no_key_survives_in_query_form_inside_a_debug_string(
            prefix in filler(),
            name in pattern_casing(),
            // As in the query form, and the last character is not `\` (it
            // would read as the escaping of the closing quote).
            key in "[!#-%(-~][!#-%(-~]{6,62}[!#-%(-\\[\\]-~]",
            depth in 1usize..=2,
            suffix in filler(),
        ) {
            let mut field = format!("url=\"h?{name}={key}\"");
            let mut masked = format!("url=\"h?{name}={REDACTED}\"");
            // The key as it reads after the same escaping.
            let mut shown = key.clone();
            for _ in 0..depth {
                field = format!("{field:?}");
                masked = format!("{masked:?}");
                let debug = format!("{shown:?}");
                shown = debug[1..debug.len() - 1].to_owned();
            }
            let text = format!("{prefix} body={field}{suffix}");
            let out = s(&text);
            prop_assert_eq!(&out, &format!("{prefix} body={masked}{suffix}"));
            prop_assume!(!prefix.contains(&shown) && !suffix.contains(&shown));
            prop_assert!(!out.contains(&shown));
        }

        #[test]
        fn text_without_the_pattern_is_returned_borrowed(text in "\\PC{0,64}") {
            prop_assume!(!text.to_ascii_lowercase().contains("x-api-key"));
            prop_assert!(matches!(scrub(&text), Cow::Borrowed(out) if out == text));
        }

        #[test]
        fn scrub_is_idempotent(
            parts in proptest::collection::vec(
                prop_oneof![
                    Just("x-api-key"), Just("X-API-KEY"), Just("X-Api-Key"),
                    Just(":"), Just("="), Just("\""), Just("\\"), Just("'"),
                    Just(" "), Just("\t"), Just("\n"), Just("\r"), Just("&"),
                    Just("***"), Just("abc"), Just("é"), Just("سر"),
                ],
                0..24,
            ),
        ) {
            let text = parts.concat();
            let once = s(&text);
            prop_assert_eq!(s(&once), once);
        }

        #[test]
        fn scrub_never_panics_on_any_text(text in "\\PC{0,128}") {
            let _ = scrub(&text);
        }
    }
}
