//! Media files (spec M3-12, R5): `GET` of a file's URL, streamed, with the
//! key only where it belongs.
//!
//! A media URL can point at the server itself (`/api/files/…`), or at another
//! host, such as an S3 presigned URL. The key goes in `X-Api-Key` only when a
//! request's origin (scheme, host and port) is the server's, and redirects
//! are followed by hand, at most [`MAX_REDIRECTS`], so a redirect to another
//! origin never carries it there. Nothing is retried and nothing waits for
//! the rate limit: a download is one request per hop.
//!
//! **Timeouts.** A file can be large and the link slow, so no total limits
//! a download that moves. Each hop has [`FILE_HEADERS_TIMEOUT`] to answer
//! with its headers, and the body [`FILE_IDLE_TIMEOUT`] between two chunks:
//! a stall, never a long transfer, ends it. [`FILE_BACKSTOP_TIMEOUT`], a
//! day, replaces the client's request timeout, which would cut every
//! transfer longer than 30 s. The connect timeout is the client's. A
//! timeout is [`ApiError::Network`] with [`NetworkKind::Timeout`].
//!
//! **Secrets.** A file URL can hold credentials (a presigned query), so no
//! error and no log line names it, and an error keeps the status only, never
//! the body: an S3 error body can repeat the signed request.

use std::fmt;
use std::time::Duration;

use bytes::Bytes;
use reqwest::header::{CONTENT_TYPE, LOCATION};
use reqwest::{Method, Url};

use crate::error::{self, network_kind};
use crate::{ApiError, NetworkKind, WahaClient};

/// The header that carries the W3C trace context.
const TRACEPARENT: &str = "traceparent";

/// How many redirects a file download follows.
pub const MAX_REDIRECTS: usize = 5;

/// How long one hop may take to answer with its headers.
pub const FILE_HEADERS_TIMEOUT: Duration = Duration::from_secs(60);

/// How long a file's body may go without a byte before the download gives
/// up: a stall, whatever the file's size.
pub const FILE_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// A backstop for one hop, headers and body together, set on the request so
/// that the client's own request timeout (30 s by default) never cuts a
/// download that moves: a day.
pub const FILE_BACKSTOP_TIMEOUT: Duration = Duration::from_secs(24 * 60 * 60);

/// A file download's timeouts. Tests use short ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileTimeouts {
    /// See [`FILE_HEADERS_TIMEOUT`].
    pub(crate) headers: Duration,
    /// See [`FILE_IDLE_TIMEOUT`].
    pub(crate) idle: Duration,
    /// See [`FILE_BACKSTOP_TIMEOUT`].
    pub(crate) total: Duration,
}

impl Default for FileTimeouts {
    fn default() -> Self {
        Self {
            headers: FILE_HEADERS_TIMEOUT,
            idle: FILE_IDLE_TIMEOUT,
            total: FILE_BACKSTOP_TIMEOUT,
        }
    }
}

/// A file's body, read a chunk at a time.
pub struct FileBody {
    response: reqwest::Response,
    content_type: Option<String>,
    /// The answer's trace id, for an error while the body comes.
    trace_id: Option<String>,
    /// How long the body may go without a chunk.
    idle: Duration,
}

impl fmt::Debug for FileBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileBody")
            .field("content_type", &self.content_type)
            .field("content_length", &self.content_length())
            .finish_non_exhaustive()
    }
}

impl FileBody {
    /// The response's `Content-Type`, when it has one that is text.
    pub fn content_type(&self) -> Option<&str> {
        self.content_type.as_deref()
    }

    /// The response's `Content-Length`, when it has one.
    pub fn content_length(&self) -> Option<u64> {
        self.response.content_length()
    }

    /// The next chunk of the body, or `None` at its end.
    ///
    /// # Errors
    ///
    /// [`ApiError::Network`] when the body breaks off, or no chunk came for
    /// [`FILE_IDLE_TIMEOUT`] ([`NetworkKind::Timeout`]).
    pub async fn chunk(&mut self) -> Result<Option<Bytes>, ApiError> {
        let Ok(chunk) = tokio::time::timeout(self.idle, self.response.chunk()).await else {
            tracing::debug!("a media file stalled");
            return Err(ApiError::Network {
                kind: NetworkKind::Timeout,
                trace_id: self.trace_id.clone(),
            });
        };
        chunk.map_err(|err| {
            let kind = network_kind(&err);
            tracing::debug!(?kind, "a media file broke off");
            ApiError::Network {
                kind,
                trace_id: self.trace_id.clone(),
            }
        })
    }
}

impl WahaClient {
    /// Starts the download of a media file at `url`: its headers are in, and
    /// [`FileBody::chunk`] reads the body.
    ///
    /// The key goes only to the server's own origin (see the module docs).
    /// Redirects are followed by hand, up to [`MAX_REDIRECTS`], with a
    /// relative `Location` resolved against the hop it came from. Each hop
    /// has [`FILE_HEADERS_TIMEOUT`] for its headers, and the body
    /// [`FILE_IDLE_TIMEOUT`] between chunks; no total limits a download that
    /// moves (see the module docs). Nothing is retried.
    ///
    /// # Errors
    ///
    /// - [`ApiError::InvalidRequest`], with nothing sent, for a URL that
    ///   isn't `http` or `https`.
    /// - A response error for a non-2xx answer, by its status: 404 is
    ///   `NotFound`, 410 is `Rejected` with status 410. It has the status
    ///   and trace id only, never the body. A redirect past the last one,
    ///   or without a `Location` it can follow, is `Rejected` with its 3xx
    ///   status.
    /// - [`ApiError::Network`] when no whole answer came, with
    ///   [`NetworkKind::Timeout`] when the headers took too long.
    pub async fn get_file(&self, url: Url) -> Result<FileBody, ApiError> {
        self.get_file_with(url, FileTimeouts::default()).await
    }

    /// [`WahaClient::get_file`] with these timeouts.
    pub(crate) async fn get_file_with(
        &self,
        url: Url,
        timeouts: FileTimeouts,
    ) -> Result<FileBody, ApiError> {
        if !is_http(&url) {
            return Err(ApiError::InvalidRequest {
                reason: "a file URL must be http or https",
            });
        }
        let origin = self.base_url().origin();
        let mut url = url;
        // Once a hop leaves the server's origin, no later hop gets the key:
        // another host can't send the client back to the server with it.
        let mut keyed = true;
        for hop in 0..=MAX_REDIRECTS {
            keyed &= url.origin() == origin;
            let mut request = self
                .http()
                .request(Method::GET, url.clone())
                .timeout(timeouts.total);
            if keyed && let Some(key) = self.key_header() {
                request = request.header(WahaClient::key_header_name(), key.clone());
            }
            let Ok(sent) = tokio::time::timeout(timeouts.headers, request.send()).await else {
                tracing::debug!(hop, keyed, "a media file's headers didn't come in time");
                return Err(ApiError::Network {
                    kind: NetworkKind::Timeout,
                    trace_id: None,
                });
            };
            let response = sent.map_err(|err| {
                let kind = network_kind(&err);
                tracing::debug!(hop, keyed, ?kind, "a media file request failed");
                ApiError::Network {
                    kind,
                    trace_id: None,
                }
            })?;
            let status = response.status().as_u16();
            let trace_id = response
                .headers()
                .get(TRACEPARENT)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| error::trace_id_without_key(value, self.key()));
            tracing::debug!(hop, keyed, status, "a media file answered");
            if (200..300).contains(&status) {
                let content_type = response
                    .headers()
                    .get(CONTENT_TYPE)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned);
                return Ok(FileBody {
                    response,
                    content_type,
                    trace_id,
                    idle: timeouts.idle,
                });
            }
            let next = response
                .headers()
                .get(LOCATION)
                .and_then(|value| value.to_str().ok())
                .and_then(|location| url.join(location).ok())
                .filter(is_http);
            match next {
                Some(next) if is_redirect(status) && hop < MAX_REDIRECTS => url = next,
                // The body is never read: it can repeat a signed request.
                _ => return Err(error::from_response(status, b"", trace_id, self.key())),
            }
        }
        // Unreachable: the last hop returns, as `hop < MAX_REDIRECTS` fails
        // there. Kept so the loop's end can't go unnoticed.
        Err(ApiError::InvalidRequest {
            reason: "too many redirects",
        })
    }
}

/// Whether `url` is `http` or `https`.
fn is_http(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Whether `status` is a redirect with a `Location` to follow. A `GET`
/// stays a `GET` for each of them.
fn is_redirect(status: u16) -> bool {
    matches!(status, 301 | 302 | 303 | 307 | 308)
}

#[cfg(test)]
mod tests;
