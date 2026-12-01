//! Request URLs: the base URL's subpath, escaped path segments and query
//! pairs (spec M1-03, R2 and R4).

use reqwest::Url;

/// Why a request path can't be joined to the base URL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathError {
    /// The path has an empty segment (`//`, a trailing `/`, or no path), which
    /// would send the request to another route.
    EmptySegment,
    /// URL parsing would change the path (a `.` or `..` segment in any
    /// spelling, a backslash, a blank), so the server wouldn't get it as written.
    NotVerbatim,
    /// The path holds a character that [`segment`] would have escaped (such
    /// as a raw `@`), or a `%` that doesn't start a `%XX` escape: a dynamic
    /// segment was put in without [`segment`] (R4).
    Unescaped,
}

impl PathError {
    /// A short reason for `ApiError::InvalidRequest`, without the path itself.
    pub(crate) fn reason(self) -> &'static str {
        match self {
            PathError::EmptySegment => "the request path has an empty segment",
            PathError::NotVerbatim => "the request path would change in the URL (a dot segment?)",
            PathError::Unescaped => {
                "the request path has a character that must be percent-encoded"
            }
        }
    }
}

/// Whether a byte is an RFC 3986 unreserved character: what [`segment`]
/// keeps as it is.
fn is_unreserved(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~')
}

/// Whether `relative` holds only what [`segment`] makes, joined by `/`:
/// unreserved characters and `%XX` escapes.
fn is_escaped(relative: &str) -> bool {
    let bytes = relative.as_bytes();
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        if byte == b'%' {
            let escape = bytes.get(i + 1..i + 3);
            if !escape.is_some_and(|hex| hex.iter().all(u8::is_ascii_hexdigit)) {
                return false;
            }
            i += 3;
        } else if byte == b'/' || is_unreserved(byte) {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

/// Percent-encodes one dynamic path segment, such as a session name or chat id.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "called by the endpoint modules in #24, #25 and #26"
    )
)]
pub(crate) fn segment(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        // RFC 3986 unreserved characters, the same set as
        // `ChatId::path_encoded` in waha-types.
        if is_unreserved(byte) {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0F)]));
        }
    }
    out
}

/// Joins `path` (starting with `/`, dynamic segments already escaped with
/// [`segment`]) to the base URL, keeping its subpath, then appends `query`.
///
/// `https://h/waha` and `https://h/waha/` both give `https://h/waha/api/…`.
/// Query pairs are added in order, so a name can repeat (`ids=a&ids=b`).
///
/// # Errors
///
/// [`PathError`] when the path has an empty segment, or when the URL parser
/// would change it, such as by removing a `.` or `..` segment (also spelled
/// `%2e`): the request would then reach another route. Also when it holds
/// anything but unreserved characters, `%XX` escapes and `/`, so a dynamic
/// segment put in without [`segment`] fails at once (R4). Every static WAHA
/// path fits that set.
pub(crate) fn join(base: &Url, path: &str, query: &[(&str, String)]) -> Result<Url, PathError> {
    let relative = path.strip_prefix('/').unwrap_or(path);
    if relative.split('/').any(str::is_empty) {
        return Err(PathError::EmptySegment);
    }
    let full = format!("{}/{relative}", base.path().trim_end_matches('/'));
    let mut url = base.clone();
    url.set_query(None);
    url.set_fragment(None);
    url.set_path(&full);
    // `set_path` removes dot segments, turns `\` into `/` and escapes
    // characters a path can't hold. Any such change means the server would
    // not get the path as written.
    if url.path() != full {
        return Err(PathError::NotVerbatim);
    }
    if !is_escaped(relative) {
        return Err(PathError::Unescaped);
    }
    if !query.is_empty() {
        url.query_pairs_mut()
            .extend_pairs(query.iter().map(|(name, value)| (*name, value.as_str())));
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use waha_types::ChatId;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("test URL parses")
    }

    fn joined(base: &str, path: &str) -> String {
        join(&url(base), path, &[]).expect("path joins").to_string()
    }

    /// Decodes `%XX` escapes (test helper; the input is ASCII).
    fn percent_decode(text: &str) -> Vec<u8> {
        let bytes = text.as_bytes();
        let mut out = Vec::with_capacity(bytes.len());
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).expect("ascii");
                out.push(u8::from_str_radix(hex, 16).expect("hex escape"));
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        out
    }

    #[test]
    fn join_keeps_subpath_without_trailing_slash() {
        assert_eq!(
            joined("https://h/waha", "/api/sessions"),
            "https://h/waha/api/sessions"
        );
    }

    #[test]
    fn join_keeps_subpath_with_trailing_slash() {
        assert_eq!(
            joined("https://h/waha/", "/api/sessions"),
            "https://h/waha/api/sessions"
        );
        assert_eq!(
            joined("https://h/a/b/", "/api/sessions"),
            "https://h/a/b/api/sessions"
        );
    }

    #[test]
    fn join_without_subpath_starts_at_root() {
        assert_eq!(
            joined("https://h", "/api/sessions"),
            "https://h/api/sessions"
        );
        assert_eq!(joined("https://h/", "/ping"), "https://h/ping");
        assert_eq!(
            joined("http://127.0.0.1:3000", "/api/server/version"),
            "http://127.0.0.1:3000/api/server/version"
        );
    }

    #[test]
    fn join_keeps_percent_escapes_in_the_path() {
        let chat = ChatId::parse("123@c.us").expect("chat id parses");
        let path = format!("/api/default/chats/{}/messages", chat.path_encoded());
        let joined = join(&url("https://h/waha"), &path, &[]).expect("path joins");
        assert_eq!(joined.path(), "/waha/api/default/chats/123%40c.us/messages");
    }

    #[test]
    fn join_appends_repeated_query_pairs_in_order() {
        let query = [
            ("ids", "a@c.us".to_owned()),
            ("ids", "b@c.us".to_owned()),
            ("limit", "10".to_owned()),
            ("filter.timestamp.lte", "a b&c".to_owned()),
        ];
        let joined = join(
            &url("https://h/waha"),
            "/api/default/chats/overview",
            &query,
        )
        .expect("path joins");
        assert_eq!(joined.path(), "/waha/api/default/chats/overview");
        assert_eq!(
            joined.query(),
            Some("ids=a%40c.us&ids=b%40c.us&limit=10&filter.timestamp.lte=a+b%26c")
        );
        let pairs: Vec<(String, String)> = joined.query_pairs().into_owned().collect();
        let expected: Vec<(String, String)> = query
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        assert_eq!(pairs, expected);
    }

    #[test]
    fn join_without_query_has_no_question_mark() {
        let joined = join(&url("https://h/"), "/api/sessions", &[]).expect("path joins");
        assert_eq!(joined.query(), None);
        assert!(!joined.as_str().contains('?'));
    }

    /// A `.` or `..` segment, in any spelling the URL parser treats as one,
    /// would be collapsed: `DELETE /api/sessions/..` would become `DELETE /api/`.
    #[test]
    fn join_never_collapses_dot_segments() {
        for dot in [
            ".", "..", "%2e", "%2E", "%2e%2e", "%2E%2e", ".%2E", "%2e.", ".%2e", "%2E.",
        ] {
            let path = format!("/api/sessions/{dot}");
            assert_eq!(
                join(&url("https://h/waha"), &path, &[]),
                Err(PathError::NotVerbatim),
                "{dot}"
            );
            let path = format!("/api/sessions/{dot}/start");
            assert_eq!(
                join(&url("https://h/waha"), &path, &[]),
                Err(PathError::NotVerbatim),
                "{dot}/start"
            );
        }
        // `segment` keeps `.` and `..` as they are (they are unreserved), so a
        // session literally called `..` is refused rather than misrouted.
        let path = format!("/api/sessions/{}", segment(".."));
        assert_eq!(
            join(&url("https://h/"), &path, &[]),
            Err(PathError::NotVerbatim)
        );
        // Dots inside a segment are fine.
        assert!(join(&url("https://h/"), "/api/s/chats/1%40c.us/x...y", &[]).is_ok());
    }

    #[test]
    fn join_refuses_paths_the_url_parser_would_change() {
        for path in ["/api/a\\b", "/api/a b", "/api/a\tb", "/api/a\nb", "/api/ä"] {
            assert_eq!(
                join(&url("https://h/"), path, &[]),
                Err(PathError::NotVerbatim),
                "{path:?}"
            );
        }
    }

    /// R4 holds even when a caller forgets [`segment`]: a character that
    /// `segment` would escape, or a broken escape, is refused rather than
    /// sent as it is. The URL parser alone keeps all of these.
    #[test]
    fn join_refuses_a_segment_that_was_not_escaped() {
        for path in [
            "/api/default/chats/123@c.us/messages",
            "/api/a:b",
            "/api/a+b",
            "/api/a=b",
            "/api/a,b",
            "/api/a;b",
            "/api/a!b",
            "/api/a$b",
            "/api/a&b",
            "/api/a'b",
            "/api/a(b)",
            "/api/a*b",
            "/api/50%",
            "/api/a%4",
            "/api/a%zz",
        ] {
            assert_eq!(
                join(&url("https://h/waha"), path, &[]),
                Err(PathError::Unescaped),
                "{path:?}"
            );
        }
        // What `segment` makes, and the `/` between segments, still join.
        let path = format!(
            "/api/{}/chats/{}/messages",
            segment("my session"),
            segment("123@c.us")
        );
        assert!(join(&url("https://h/waha"), &path, &[]).is_ok());
    }

    #[test]
    fn join_refuses_empty_segments() {
        for path in ["", "/", "/api/sessions/", "/api//sessions", "//api"] {
            assert_eq!(
                join(&url("https://h/waha"), path, &[]),
                Err(PathError::EmptySegment),
                "{path:?}"
            );
        }
    }

    #[test]
    fn segment_encodes_at_sign_as_percent_40() {
        assert_eq!(segment("123@c.us"), "123%40c.us");
        assert_eq!(segment("status@broadcast"), "status%40broadcast");
        assert_eq!(segment("default"), "default");
    }

    #[test]
    fn segment_encodes_slash_query_hash_percent_space_and_non_ascii() {
        assert_eq!(segment("a/b"), "a%2Fb");
        assert_eq!(segment("a?b"), "a%3Fb");
        assert_eq!(segment("a#b"), "a%23b");
        assert_eq!(segment("50%"), "50%25");
        assert_eq!(segment("my session"), "my%20session");
        assert_eq!(segment("a+b"), "a%2Bb");
        assert_eq!(segment("a\\b"), "a%5Cb");
        assert_eq!(segment("é"), "%C3%A9");
        // RFC 3986 unreserved characters stay as they are.
        assert_eq!(segment("Az09-._~"), "Az09-._~");
    }

    proptest! {
        #[test]
        fn segment_output_is_unreserved_or_escapes_and_decodes_back(text in any::<String>()) {
            let encoded = segment(&text);
            let bytes = encoded.as_bytes();
            let mut i = 0;
            while i < bytes.len() {
                if bytes[i] == b'%' {
                    prop_assert!(i + 2 < bytes.len(), "truncated escape in {encoded:?}");
                    prop_assert!(bytes[i + 1].is_ascii_hexdigit() && bytes[i + 2].is_ascii_hexdigit());
                    i += 3;
                } else {
                    prop_assert!(
                        bytes[i].is_ascii_alphanumeric() || b"-._~".contains(&bytes[i]),
                        "unexpected byte {:?} in {encoded:?}", char::from(bytes[i])
                    );
                    i += 1;
                }
            }
            prop_assert_eq!(percent_decode(&encoded), text.as_bytes().to_vec());
        }

        /// Every segment reaches the URL as written: joining never adds,
        /// drops or merges segments. Only a segment that is `.` or `..` is
        /// refused.
        #[test]
        fn join_keeps_every_segment(first in any::<String>(), second in any::<String>()) {
            prop_assume!(!first.is_empty() && !second.is_empty());
            let (a, b) = (segment(&first), segment(&second));
            let result = join(&url("https://h/waha/"), &format!("/api/{a}/{b}"), &[]);
            let is_dot = |s: &str| s == "." || s == "..";
            if is_dot(&first) || is_dot(&second) {
                prop_assert_eq!(result, Err(PathError::NotVerbatim));
            } else {
                let joined = result.expect("joins");
                let segments: Vec<&str> = joined.path_segments().expect("http URL").collect();
                prop_assert_eq!(segments, vec!["waha", "api", a.as_str(), b.as_str()]);
            }
        }

        /// `segment` encodes exactly as `ChatId::path_encoded` (waha-types),
        /// so the two can't drift apart.
        #[test]
        fn segment_matches_chat_id_path_encoded(
            user in "[0-9A-Za-z.:+%/ -]{1,16}",
            suffix in prop::sample::select(vec!["c.us", "lid", "g.us", "newsletter", "broadcast"]),
        ) {
            if let Ok(id) = ChatId::parse(&format!("{user}@{suffix}")) {
                prop_assert_eq!(segment(&id.to_string()), id.path_encoded());
            }
        }
    }
}
