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
//! **Secrets.** A file URL can hold credentials (a presigned query), so no
//! error and no log line names it, and an error keeps the status only, never
//! the body: an S3 error body can repeat the signed request.

use std::fmt;
use std::time::Duration;

use bytes::Bytes;
use reqwest::Url;

use crate::{ApiError, WahaClient};

/// How long one hop of a file download may take, from connecting to the end
/// of its body. The connect timeout is the client's.
pub const FILE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// How many redirects a file download follows.
pub const MAX_REDIRECTS: usize = 5;

/// A file's body, read a chunk at a time.
pub struct FileBody {
    response: reqwest::Response,
    content_type: Option<String>,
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
    /// [`ApiError::Network`] when the body breaks off or times out.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>, ApiError> {
        let _ = &mut self.response;
        Ok(None)
    }
}

impl WahaClient {
    /// Starts the download of a media file at `url`: its headers are in, and
    /// [`FileBody::chunk`] reads the body.
    ///
    /// The key goes only to the server's own origin (see the module docs).
    /// Redirects are followed by hand, up to [`MAX_REDIRECTS`], with a
    /// relative `Location` resolved against the hop it came from. Each hop
    /// has [`FILE_TIMEOUT`]. Nothing is retried.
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
    /// - [`ApiError::Network`] when no whole answer came.
    pub async fn get_file(&self, url: Url) -> Result<FileBody, ApiError> {
        let _ = (url, self.http());
        Err(ApiError::InvalidRequest {
            reason: "not implemented yet",
        })
    }
}

#[cfg(test)]
mod tests;
