//! The base URL a person types, normalized once at the boundary (spec M1-14,
//! R1 and R9).

use std::net::Ipv6Addr;

use waha_api::Url;

/// The hosts that stay on this machine, as `Url` spells them (R1).
const LOOPBACK_HOSTS: [&str; 3] = ["localhost", "127.0.0.1", "[::1]"];

/// A server's base URL in its one normalized form: trimmed, with a scheme,
/// and without a trailing `/`.
///
/// It has been parsed, not checked: `WahaClient::new` refuses a scheme that
/// isn't `http` or `https`, credentials, a query and a fragment. `Debug` is
/// left out on purpose, because any of those could hold a secret.
pub(super) struct BaseUrl {
    url: Url,
    text: String,
}

impl BaseUrl {
    /// Normalizes what the user typed. A missing scheme becomes `http` for a
    /// loopback name and `https` for any other host. The error says why the
    /// text isn't a URL, without repeating it.
    pub(super) fn normalize(input: &str) -> Result<Self, &'static str> {
        let input = input.trim();
        if input.is_empty() {
            return Err("the URL is empty");
        }
        let url = if input.contains("://") {
            parse(input)?
        } else {
            let rest = with_ipv6_brackets(input);
            // Parsed as http to find the host: as https, a typed port 443
            // would be dropped as the default one.
            let http = parse(&format!("http://{rest}"))?;
            if is_loopback(&http) {
                http
            } else {
                parse(&format!("https://{rest}"))?
            }
        };
        let text = url.as_str().trim_end_matches('/').to_owned();
        Ok(Self { url, text })
    }

    /// The normalized text, as stored.
    pub(super) fn as_str(&self) -> &str {
        &self.text
    }

    /// The parsed URL.
    pub(super) fn url(&self) -> &Url {
        &self.url
    }

    /// The host, the default server name.
    pub(super) fn host(&self) -> &str {
        self.url.host_str().unwrap_or_default()
    }

    /// Whether requests, the key included, cross the network in clear text:
    /// plain `http` to anything but a loopback name (R9).
    pub(super) fn is_insecure_http(&self) -> bool {
        self.url.scheme() == "http" && !is_loopback(&self.url)
    }
}

fn parse(text: &str) -> Result<Url, &'static str> {
    Url::parse(text).map_err(|_| "not a valid URL")
}

fn is_loopback(url: &Url) -> bool {
    url.host_str()
        .is_some_and(|host| LOOPBACK_HOSTS.contains(&host))
}

/// `::1/waha` as `[::1]/waha`: a URL needs the brackets, a person may leave
/// them out. Anything else comes back as it is.
fn with_ipv6_brackets(input: &str) -> String {
    let (host, path) = input.split_at(input.find('/').unwrap_or(input.len()));
    if host.parse::<Ipv6Addr>().is_ok() {
        format!("[{host}]{path}")
    } else {
        input.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn normalized(input: &str) -> String {
        match BaseUrl::normalize(input) {
            Ok(base) => base.as_str().to_owned(),
            Err(reason) => panic!("{input:?}: {reason}"),
        }
    }

    fn insecure(input: &str) -> bool {
        BaseUrl::normalize(input).is_ok_and(|base| base.is_insecure_http())
    }

    /// AC6.
    #[test]
    fn plain_http_is_insecure_unless_the_host_is_a_loopback_name() {
        assert!(insecure("http://10.0.0.5"));
        assert!(!insecure("http://localhost:3000"));
        assert!(insecure("http://waha.example.com/waha"));
        assert!(
            insecure("http://localhost.example.com"),
            "only the whole name"
        );
        assert!(!insecure("http://LOCALHOST:3000"));
        assert!(!insecure("http://127.0.0.1:3000"));
        assert!(!insecure("http://[::1]:3000"));
        assert!(!insecure("https://10.0.0.5"));
        assert!(!insecure("https://waha.example.com"));
    }

    /// AC6.
    #[test]
    fn a_trailing_slash_is_dropped_and_a_subpath_kept() {
        assert_eq!(normalized("https://h/waha/"), "https://h/waha");
        assert_eq!(normalized("https://h/waha"), "https://h/waha");
        assert_eq!(normalized("https://h/a/b//"), "https://h/a/b");
        assert_eq!(normalized("https://h/"), "https://h");
        assert_eq!(normalized("https://h"), "https://h");
        assert_eq!(
            normalized("http://localhost:3000/"),
            "http://localhost:3000"
        );
    }

    #[test]
    fn spaces_around_the_url_are_dropped() {
        assert_eq!(normalized("  https://h/waha \n"), "https://h/waha");
        assert_eq!(normalized("\tlocalhost:3000 "), "http://localhost:3000");
    }

    /// R1: `http` for the loopback names, `https` for everything else.
    #[test]
    fn a_missing_scheme_is_http_for_loopback_names_and_https_otherwise() {
        for (input, expected) in [
            ("localhost", "http://localhost"),
            ("localhost:3000", "http://localhost:3000"),
            ("localhost:3000/waha/", "http://localhost:3000/waha"),
            // 443 is only a default port for https.
            ("localhost:443", "http://localhost:443"),
            ("127.0.0.1:3000", "http://127.0.0.1:3000"),
            ("::1", "http://[::1]"),
            ("[::1]:3000", "http://[::1]:3000"),
            ("waha.example.com", "https://waha.example.com"),
            (
                "waha.example.com:8443/waha",
                "https://waha.example.com:8443/waha",
            ),
            ("10.0.0.5:3000", "https://10.0.0.5:3000"),
            ("2001:db8::5/waha", "https://[2001:db8::5]/waha"),
            ("localhost.example.com", "https://localhost.example.com"),
        ] {
            assert_eq!(normalized(input), expected, "{input:?}");
        }
    }

    /// Two spellings of one URL are one server (R2, `AlreadyAdded`).
    #[test]
    fn spellings_of_one_url_normalize_to_the_same_text() {
        for input in [
            "https://WAHA.example.com/waha",
            "HTTPS://waha.example.com:443/waha/",
            "waha.example.com/waha",
            "https://waha.example.com/x/../waha",
        ] {
            assert_eq!(
                normalized(input),
                "https://waha.example.com/waha",
                "{input}"
            );
        }
    }

    #[test]
    fn text_that_is_not_a_url_is_refused_without_repeating_it() {
        for input in [
            "",
            "   ",
            "https://",
            "http://a b",
            "https://h:port",
            "://h",
        ] {
            let reason = BaseUrl::normalize(input)
                .err()
                .unwrap_or_else(|| panic!("{input:?} is refused"));
            assert!(
                ["the URL is empty", "not a valid URL"].contains(&reason),
                "{input:?}: {reason}"
            );
        }
        assert_eq!(BaseUrl::normalize(" ").err(), Some("the URL is empty"));
    }

    #[test]
    fn the_host_is_the_default_name() {
        let host = |input: &str| {
            BaseUrl::normalize(input)
                .map(|base| base.host().to_owned())
                .ok()
        };
        assert_eq!(
            host("https://waha.example.com:8443/waha").as_deref(),
            Some("waha.example.com")
        );
        assert_eq!(host("localhost:3000").as_deref(), Some("localhost"));
    }

    proptest! {
        /// Any text gives a URL or a reason, never a panic, and a normalized
        /// URL stays as it is: the stored text finds its duplicates.
        #[test]
        fn prop_normalizing_twice_changes_nothing(
            input in prop_oneof![
                "\\PC{0,40}",
                "(https?://)?[a-z0-9.:\\[\\]-]{1,20}(/[a-z0-9./%]{0,12})?",
            ]
        ) {
            if let Ok(base) = BaseUrl::normalize(&input)
                && matches!(base.url().scheme(), "http" | "https")
                && base.url().query().is_none()
                && base.url().fragment().is_none()
            {
                let again = BaseUrl::normalize(base.as_str())
                    .map_err(|reason| TestCaseError::fail(format!("{}: {reason}", base.as_str())))?;
                prop_assert_eq!(again.as_str(), base.as_str());
                prop_assert_eq!(again.is_insecure_http(), base.is_insecure_http());
            }
        }
    }
}
