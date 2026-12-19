//! The recorder's REST calls (spec M3-01, R2). It reads whole responses as
//! JSON, fields nobody has typed included, so `waha-api`'s models would not
//! do; and `waha-ws` may not depend on `waha-api` (Plan §2).

use std::time::Duration;

use reqwest::header::HeaderValue;
use serde_json::Value;

use crate::config::ApiKey;
use crate::error::WsError;
use crate::url;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Why a response can't be recorded. No text holds the URL, which names a
/// chat.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(super) enum RestError {
    #[error("HTTP {0}")]
    Status(u16),
    #[error("the request timed out")]
    Timeout,
    #[error("the connection failed")]
    Network,
    #[error("the answer is not JSON")]
    NotJson,
}

/// Sends `GET`s to one server, with the key in a header only.
pub(super) struct Rest {
    http: reqwest::Client,
    base: String,
    key: HeaderValue,
}

impl Rest {
    /// A client for the server at `base_url`, or `None` if the key can't be
    /// sent in a header or TLS can't be set up.
    pub(super) fn new(base_url: &str, key: &ApiKey) -> Result<Option<Self>, WsError> {
        let base = url::rest_base(base_url)?;
        let Ok(mut key) = HeaderValue::from_str(key.expose()) else {
            return Ok(None);
        };
        key.set_sensitive(true);
        let http = reqwest::Client::builder()
            .tls_backend_rustls()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            // A redirect could carry the key to another host (Plan §8).
            .redirect(reqwest::redirect::Policy::none())
            .build();
        Ok(http.ok().map(|http| Self { http, base, key }))
    }

    /// `GET <base>/<segments…>?<query>`, as JSON.
    pub(super) async fn get(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<Value, RestError> {
        let mut url = self.base.clone();
        for segment in segments {
            url.push('/');
            url.push_str(&url::encode(segment));
        }
        let mut request = self.http.get(url).header("x-api-key", self.key.clone());
        if !query.is_empty() {
            request = request.query(query);
        }
        let response = request.send().await.map_err(|error| failure(&error))?;
        let status = response.status();
        if !status.is_success() {
            return Err(RestError::Status(status.as_u16()));
        }
        let body = response.bytes().await.map_err(|error| failure(&error))?;
        serde_json::from_slice(&body).map_err(|_| RestError::NotJson)
    }
}

/// `error` without its text, which holds the URL.
fn failure(error: &reqwest::Error) -> RestError {
    if error.is_timeout() {
        RestError::Timeout
    } else {
        RestError::Network
    }
}
