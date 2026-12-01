//! The socket URL (spec R1–R3): parsed from the base URL at the boundary, and
//! printed only with the key masked.

use std::fmt;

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
        let _ = (base_url, key, scope, events, Uri::default());
        Ok(Self {
            url: String::new(),
            tls: false,
        })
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

/// Appends `text` percent-encoded: only RFC 3986 unreserved characters stay
/// as they are.
fn encode_into(text: &str, out: &mut String) {
    let _ = (text, out);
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
