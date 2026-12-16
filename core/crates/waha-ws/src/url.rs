//! The socket URL (spec R1–R3): parsed from the base URL at the boundary, and
//! printed only with the key masked.

use std::fmt;

use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::Uri;
use waha_types::redact::scrub;

use crate::config::{ApiKey, Scope};
use crate::error::WsError;

/// `ws(s)://host[:port][/subpath]/ws?x-api-key=…&session=…&events=…`.
///
/// It holds the key, so `Debug` and `Display` print it scrubbed
/// (`x-api-key=***`); only [`WsUrl::expose`] gives the real text, for the
/// handshake.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WsUrl {
    url: String,
    tls: bool,
}

impl WsUrl {
    /// Builds the URL. `http` maps to `ws` and `https` to `wss`; the key and
    /// session name are percent-encoded, `*` stays literal for every
    /// session, and each event gets its own `events=` param.
    pub(crate) fn build(
        base_url: &str,
        key: &ApiKey,
        scope: &Scope,
        events: &[String],
    ) -> Result<Self, WsError> {
        let base = parse_base(base_url)?;
        let mut url =
            String::with_capacity(base.authority.len() + base.path.len() + 64 + events.len() * 24);
        url.push_str(if base.tls { "wss://" } else { "ws://" });
        url.push_str(&base.authority);
        url.push_str(&base.path);
        url.push_str("/ws?x-api-key=");
        encode_into(key.expose(), &mut url);
        url.push_str("&session=");
        match scope {
            Scope::AllSessions => url.push('*'),
            Scope::Session(name) => encode_into(name, &mut url),
        }
        for event in events {
            url.push_str("&events=");
            encode_into(event, &mut url);
        }
        // The handshake parses the URL again; fail now rather than on every
        // attempt.
        if url.as_str().into_client_request().is_err() {
            return Err(WsError::InvalidBaseUrl("not a valid URL"));
        }
        Ok(Self { url, tls: base.tls })
    }

    /// The URL with the real key, for the handshake only.
    pub(crate) fn expose(&self) -> &str {
        &self.url
    }

    /// Whether the scheme is `wss`.
    pub(crate) fn is_tls(&self) -> bool {
        self.tls
    }
}

impl fmt::Display for WsUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&scrub(&self.url))
    }
}

impl fmt::Debug for WsUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "WsUrl({self})")
    }
}

/// The `http(s)` base for REST calls, without a trailing `/`: the recorder
/// uses one base URL for both (spec M3-01, R2).
///
/// # Errors
///
/// As [`WsUrl::build`].
#[cfg(feature = "recorder")]
pub(crate) fn rest_base(base_url: &str) -> Result<String, WsError> {
    let base = parse_base(base_url)?;
    let scheme = if base.tls { "https" } else { "http" };
    Ok(format!("{scheme}://{}{}", base.authority, base.path))
}

/// `text` percent-encoded for one path segment.
#[cfg(feature = "recorder")]
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    encode_into(text, &mut out);
    out
}

/// Appends `text` percent-encoded: only RFC 3986 unreserved characters stay
/// as they are.
fn encode_into(text: &str, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
}

/// The parts of a checked base URL the socket URL is built from.
struct Base {
    tls: bool,
    /// `host[:port]`, with brackets for IPv6.
    authority: String,
    /// The subpath without a trailing `/`; empty for none.
    path: String,
}

/// Parses the base URL the user entered. The reasons never echo the URL,
/// which could hold a password.
fn parse_base(base_url: &str) -> Result<Base, WsError> {
    // `Uri` drops a fragment silently, so look for one first.
    if base_url.contains('#') {
        return Err(WsError::InvalidBaseUrl("a fragment is not allowed"));
    }
    // `Uri` lets raw UTF-8 through in a path, which servers and proxies
    // read differently; a path must come percent-encoded.
    if !base_url.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(WsError::InvalidBaseUrl("not a valid URL"));
    }
    let uri: Uri = base_url
        .parse()
        .map_err(|_| WsError::InvalidBaseUrl("not a valid URL"))?;
    let tls = match uri.scheme_str() {
        Some(scheme) if scheme.eq_ignore_ascii_case("http") => false,
        Some(scheme) if scheme.eq_ignore_ascii_case("https") => true,
        _ => {
            return Err(WsError::InvalidBaseUrl("the scheme must be http or https"));
        }
    };
    let Some(authority) = uri.authority() else {
        return Err(WsError::InvalidBaseUrl("the URL has no host"));
    };
    if authority.as_str().contains('@') {
        return Err(WsError::InvalidBaseUrl("user info is not allowed"));
    }
    if authority.host().is_empty() {
        return Err(WsError::InvalidBaseUrl("the URL has no host"));
    }
    if uri.query().is_some() {
        return Err(WsError::InvalidBaseUrl("a query is not allowed"));
    }
    Ok(Base {
        tls,
        authority: authority.as_str().to_owned(),
        path: uri.path().trim_end_matches('/').to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_EVENTS;
    use proptest::prelude::*;

    fn events() -> Vec<String> {
        DEFAULT_EVENTS.iter().map(|&e| e.to_owned()).collect()
    }

    fn build(base: &str, scope: &Scope) -> Result<WsUrl, WsError> {
        WsUrl::build(base, &ApiKey::new("KEY"), scope, &events())
    }

    fn url(base: &str, scope: &Scope) -> String {
        build(base, scope)
            .unwrap_or_else(|e| panic!("{base} should build: {e}"))
            .expose()
            .to_owned()
    }

    /// The query string after `?`, split into `(name, value)` pairs.
    fn params(url: &str) -> Vec<(String, String)> {
        let (_, query) = url.split_once('?').expect("a query");
        query
            .split('&')
            .map(|pair| {
                let (name, value) = pair.split_once('=').expect("name=value");
                (name.to_owned(), value.to_owned())
            })
            .collect()
    }

    fn decode(text: &str) -> String {
        let bytes = text.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).expect("hex");
                out.push(u8::from_str_radix(hex, 16).expect("hex digits"));
                i += 3;
            } else {
                out.push(bytes[i]);
                i += 1;
            }
        }
        String::from_utf8(out).expect("UTF-8")
    }

    #[test]
    fn url_maps_http_to_ws_and_keeps_the_subpath() {
        let url = url("http://h/waha", &Scope::AllSessions);
        assert!(url.starts_with("ws://h/waha/ws?"), "{url}");
        let built = build("http://h/waha", &Scope::AllSessions).expect("builds");
        assert!(!built.is_tls());
    }

    #[test]
    fn url_maps_https_to_wss_without_a_subpath() {
        let url = url("https://h", &Scope::AllSessions);
        assert!(url.starts_with("wss://h/ws?"), "{url}");
        assert!(
            build("https://h", &Scope::AllSessions)
                .expect("builds")
                .is_tls()
        );
        let upper = self::url("HTTPS://h", &Scope::AllSessions);
        assert!(upper.starts_with("wss://h/ws?"), "{upper}");
    }

    #[test]
    fn url_trailing_slash_is_not_doubled() {
        assert!(url("http://h/", &Scope::AllSessions).starts_with("ws://h/ws?"));
        assert!(url("http://h/waha/", &Scope::AllSessions).starts_with("ws://h/waha/ws?"));
    }

    #[test]
    fn url_keeps_the_port_and_ipv6_hosts() {
        let url = url("http://127.0.0.1:3000", &Scope::AllSessions);
        assert!(url.starts_with("ws://127.0.0.1:3000/ws?"), "{url}");
        let v6 = self::url("https://[::1]:8443/w", &Scope::AllSessions);
        assert!(v6.starts_with("wss://[::1]:8443/w/ws?"), "{v6}");
    }

    #[test]
    fn url_uses_session_star_for_all_sessions() {
        let params = params(&url("http://h", &Scope::AllSessions));
        assert_eq!(params[0], ("x-api-key".to_owned(), "KEY".to_owned()));
        assert_eq!(params[1], ("session".to_owned(), "*".to_owned()));
    }

    #[test]
    fn url_uses_session_sales_for_a_scoped_key() {
        let params = params(&url("http://h", &Scope::Session("sales".to_owned())));
        assert_eq!(params[1], ("session".to_owned(), "sales".to_owned()));
        let odd = self::params(&url("http://h", &Scope::Session("a b&c".to_owned())));
        assert_eq!(odd[1], ("session".to_owned(), "a%20b%26c".to_owned()));
    }

    #[test]
    fn url_has_all_22_events_one_param_each_in_plan_order() {
        let params = params(&url("https://h", &Scope::AllSessions));
        let events: Vec<&str> = params
            .iter()
            .filter(|(name, _)| name == "events")
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(events, DEFAULT_EVENTS.to_vec());
        assert_eq!(params.len(), 2 + 22, "only the key, session and events");
        assert!(!events.contains(&"*") && !events.contains(&"engine.event"));
    }

    #[test]
    fn base_url_with_another_scheme_query_fragment_or_userinfo_is_rejected() {
        let bad = [
            ("ftp://h", "scheme"),
            ("ws://h", "scheme"),
            ("h:3000", "scheme"),
            ("/just/a/path", "scheme"),
            ("http://h?x=1", "query"),
            ("http://h/#frag", "fragment"),
            ("http://user:pass@h", "user info"),
            ("http://", "URL"),
            ("not a url", "URL"),
            ("http://h/é", "URL"),
        ];
        for (base, why) in bad {
            match build(base, &Scope::AllSessions) {
                Err(WsError::InvalidBaseUrl(reason)) => {
                    assert!(reason.contains(why), "{base}: {reason}");
                    assert!(!reason.contains("pass"), "never echoes the URL");
                }
                other => panic!("{base} should be rejected, got {other:?}"),
            }
        }
    }

    #[test]
    fn scrubbed_url_shows_x_api_key_stars() {
        let built = WsUrl::build(
            "https://h/waha",
            &ApiKey::new("s3cr3t"),
            &Scope::AllSessions,
            &events(),
        )
        .expect("builds");
        let shown = built.to_string();
        assert!(
            shown.starts_with("wss://h/waha/ws?x-api-key=***&session=*&events="),
            "{shown}"
        );
        assert!(!shown.contains("s3cr3t"));
        assert!(!format!("{built:?}").contains("s3cr3t"));
        assert!(built.expose().contains("x-api-key=s3cr3t"));
    }

    #[cfg(feature = "recorder")]
    #[test]
    fn rest_base_keeps_the_subpath_and_refuses_what_the_socket_url_does() {
        for (base, expected) in [
            ("http://h:3000", "http://h:3000"),
            ("https://h/waha/", "https://h/waha"),
            ("HTTPS://h/", "https://h"),
        ] {
            assert_eq!(rest_base(base).as_deref(), Ok(expected), "{base}");
        }
        assert!(rest_base("https://user:pass@h").is_err());
        assert_eq!(encode("123@c.us"), "123%40c.us");
    }

    proptest! {
        #[test]
        fn any_key_is_percent_encoded_and_decodes_back(key in any::<String>()) {
            let built = WsUrl::build("http://h", &ApiKey::new(key.clone()), &Scope::AllSessions, &events())
                .expect("builds");
            let params = params(built.expose());
            let (name, value) = &params[0];
            prop_assert_eq!(name, "x-api-key");
            prop_assert!(value.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._~%".contains(&b)), "{}", value);
            prop_assert_eq!(decode(value), key.clone());
            if !key.is_empty() {
                let shown = built.to_string();
                prop_assert!(shown.starts_with("ws://h/ws?x-api-key=***&session=*&"), "{}", shown);
            }
        }
    }
}
