//! Which URL a media link is fetched from (spec M3-12, R5; Plan §4.6).
//!
//! WAHA writes `media.url` with the host it knows itself by: often
//! `localhost`, a loopback address, `0.0.0.0`, or a Docker service name
//! such as `waha`, none of which the app can reach. A link like that to
//! WAHA's own API (a path under `/api/`) goes to the server's base URL
//! instead, subpath included. Every other link is left alone: an S3
//! presigned URL, or MinIO on `localhost` with its own path.
//!
//! Whether the key goes with a request is `waha-api`'s call, by the origin
//! of each request; [`Resolved::same_origin`] says what it will find.
//!
//! **Secrets.** A link can hold credentials (a presigned query): no error
//! here repeats it, and [`Resolved`]'s `Debug` leaves it out.

use std::fmt;

use url::{Host, Url};

/// A media link after the rules.
#[derive(Clone, PartialEq, Eq)]
pub struct Resolved {
    /// What to fetch.
    pub url: Url,
    /// Whether it is on the server's own origin: scheme, host and port.
    pub same_origin: bool,
}

impl fmt::Debug for Resolved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Resolved")
            .field("same_origin", &self.same_origin)
            .finish_non_exhaustive()
    }
}

/// Why a media link can't be fetched. Never repeats the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UrlError {
    /// It isn't an absolute URL.
    #[error("the media link isn't a URL")]
    Invalid,
    /// It isn't `http` or `https`.
    #[error("the media link isn't http or https")]
    Scheme,
}

/// The URL to fetch `media_url` from, for a server at `base`: see the
/// module docs.
///
/// # Errors
///
/// [`UrlError`] for a link that isn't an absolute `http` or `https` URL.
pub fn resolve(base: &Url, media_url: &str) -> Result<Resolved, UrlError> {
    let url = Url::parse(media_url).map_err(|_| UrlError::Invalid)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(UrlError::Scheme);
    }
    let url = if is_internal(&url) && url.path().starts_with(API_PREFIX) {
        on_the_server(base, &url)
    } else {
        url
    };
    let same_origin = url.origin() == base.origin();
    Ok(Resolved { url, same_origin })
}

/// The path prefix of WAHA's own API.
const API_PREFIX: &str = "/api/";

/// Whether the host is one the app can't reach WAHA by: `localhost`, a
/// loopback address, `0.0.0.0`, or a name of a single label, as Docker
/// gives its services.
fn is_internal(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name.eq_ignore_ascii_case("localhost") || !name.contains('.'),
        Some(Host::Ipv4(address)) => address.is_loopback() || address.is_unspecified(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// `url`'s path and query on the server at `base`: its scheme, host and
/// port, under its subpath.
fn on_the_server(base: &Url, url: &Url) -> Url {
    let mut moved = base.clone();
    let subpath = base.path().trim_end_matches('/');
    moved.set_path(&format!("{subpath}{}", url.path()));
    moved.set_query(url.query());
    moved.set_fragment(None);
    moved
}

#[cfg(test)]
mod tests;
