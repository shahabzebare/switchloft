//! Secret scrubbing for log lines and error text (spec M1-02, Plan §8).
//!
//! [`scrub`] masks WAHA API keys in three forms (case-insensitive):
//! - header form: `X-Api-Key: <value>`;
//! - JSON or `Debug` form: `"x-api-key": "<value>"`;
//! - query form: `x-api-key=<value>`.
//!
//! This is defence in depth only. Code must still never log an API key, a
//! passphrase, message bodies or whole session configs (proxy passwords, HMAC
//! keys). Logs stay on this machine: there is no telemetry.

use std::borrow::Cow;

/// The text that replaces every secret value.
pub const REDACTED: &str = "***";

/// Returns `text` with the value after every API-key marker replaced by
/// [`REDACTED`]. Text without a key comes back borrowed and unchanged.
pub fn scrub(text: &str) -> Cow<'_, str> {
    Cow::Borrowed(text)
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
        ] {
            assert_borrowed(text);
        }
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
            let suffix = if end.is_empty() { String::new() } else { format!("{end}{suffix}") };
            let text = format!("{prefix}{name}={key}{suffix}");
            let out = s(&text);
            prop_assert_eq!(&out, &format!("{prefix}{name}={REDACTED}{suffix}"));
            prop_assume!(!prefix.contains(&key) && !suffix.contains(&key));
            prop_assert!(!out.contains(&key));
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
