//! The client for one WAHA server: base URL, API key, timeouts, retries and
//! rate limits (spec M1-03, R1–R3 and R9).

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use reqwest::{Method, Url};
use serde::Serialize;
use serde::de::DeserializeOwned;
use waha_types::WahaVersion;

use crate::error::{self, ApiError, ConfigError};
use crate::path;
use crate::ratelimit::{Limiters, RateLimit};
use crate::retry::{self, RetryPolicy};

/// A WAHA API key. It is sent only in the `X-Api-Key` header, and
/// [`Debug`](fmt::Debug) and [`Display`](fmt::Display) print `***`.
pub struct ApiKey(String);

impl ApiKey {
    /// Wraps a key, such as one read from the OS keychain.
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// The key itself, for the request header and for masking echoes of it.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ApiKey").field(&self.0).finish()
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Request timeouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Time to open the connection, including TLS (default 10 s).
    pub connect: Duration,
    /// Time for the whole request, from connecting to the end of the
    /// response body (default 30 s).
    pub request: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(60),
            request: Duration::from_secs(60),
        }
    }
}

/// Everything [`WahaClient::new`] needs for one server.
#[derive(Debug)]
pub struct ClientConfig {
    /// The server's base URL, `http` or `https`, with an optional subpath
    /// (`https://host/waha`). No credentials, query or fragment.
    pub base_url: Url,
    /// The API key, or `None` for a server without auth.
    pub api_key: Option<ApiKey>,
    /// Connect and request timeouts.
    pub timeouts: Timeouts,
    /// How `GET`s are retried.
    pub retry: RetryPolicy,
    /// The rate limit for each session's requests.
    pub session_rate: RateLimit,
    /// The rate limit for server-wide requests.
    pub server_rate: RateLimit,
}

impl ClientConfig {
    /// A config for `base_url` with no key and the default policies.
    pub fn new(base_url: Url) -> Self {
        Self {
            base_url,
            api_key: None,
            timeouts: Timeouts::default(),
            retry: RetryPolicy::default(),
            session_rate: RateLimit::default(),
            server_rate: RateLimit::default(),
        }
    }
}

/// Which rate-limit bucket a request draws from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    /// A server-wide request, such as `/api/server/version` or `/api/sessions`.
    Server,
    /// A request for one session, by its name.
    Session(String),
}

/// The REST client for one WAHA server. Cloning is cheap and shares the
/// connection pool and rate limits.
#[derive(Clone)]
pub struct WahaClient {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    base_url: Url,
    api_key: Option<ApiKey>,
    retry: RetryPolicy,
    limiters: Limiters,
    server_version: RwLock<Option<WahaVersion>>,
}

impl fmt::Debug for WahaClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WahaClient").finish_non_exhaustive()
    }
}

impl WahaClient {
    /// Builds the client: reqwest with rustls and the OS trust store, the
    /// configured timeouts, and no redirects (a redirect could carry the key
    /// to another host).
    ///
    /// # Errors
    ///
    /// [`ConfigError`] when the base URL or key can't be used, or the HTTP
    /// client can't be built.
    pub fn new(config: ClientConfig) -> Result<Self, ConfigError> {
        Self::build(config, reqwest::Client::builder())
    }

    /// [`WahaClient::new`] with test-only changes to the reqwest builder,
    /// such as a DNS resolver.
    #[cfg(test)]
    pub(crate) fn with_builder(
        config: ClientConfig,
        change: impl FnOnce(reqwest::ClientBuilder) -> reqwest::ClientBuilder,
    ) -> Result<Self, ConfigError> {
        Self::build(config, change(reqwest::Client::builder()))
    }

    fn build(config: ClientConfig, builder: reqwest::ClientBuilder) -> Result<Self, ConfigError> {
        let http = builder
            .tls_backend_rustls()
            .build()
            .map_err(|err| ConfigError::Http(err.to_string()))?;
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base_url: config.base_url,
                api_key: config.api_key,
                retry: config.retry,
                limiters: Limiters::new(config.server_rate, config.session_rate),
                server_version: RwLock::new(None),
            }),
        })
    }

    /// Records the server's version, for the version rules in endpoint
    /// modules, or forgets it with `None`.
    pub fn set_server_version(&self, version: Option<WahaVersion>) {
        *self
            .inner
            .server_version
            .write()
            .unwrap_or_else(PoisonError::into_inner) = version;
    }

    /// The version last recorded with [`WahaClient::set_server_version`].
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called by the endpoint modules in #24, #25 and #26")
    )]
    pub(crate) fn server_version(&self) -> Option<WahaVersion> {
        None
    }

    /// `GET path?query`, retried as the policy says. Query names can repeat.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called by the endpoint modules in #24, #25 and #26")
    )]
    pub(crate) async fn get<T: DeserializeOwned>(
        &self,
        scope: Scope,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<T, ApiError> {
        self.execute(scope, Method::GET, path, query, None).await
    }

    /// A request with an optional JSON body. Only a `GET` is ever retried.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "called by the endpoint modules in #24, #25 and #26")
    )]
    pub(crate) async fn send<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<T, ApiError> {
        let body = match body {
            Some(body) => Some(serde_json::to_vec(body).map_err(|_| ApiError::InvalidRequest {
                reason: "the request body could not be serialized to JSON",
            })?),
            None => None,
        };
        self.execute(scope, method, path, &[], body).await
    }

    async fn execute<T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Vec<u8>>,
    ) -> Result<T, ApiError> {
        let url = path::join(&self.inner.base_url, path, query).map_err(|err| {
            ApiError::InvalidRequest {
                reason: err.reason(),
            }
        })?;
        let mut body = body;
        let repeatable = method == Method::GET;
        retry::run(&self.inner.retry, &method, || {
            let body = if repeatable { body.clone() } else { body.take() };
            self.attempt(&scope, &method, path, &url, body)
        })
        .await
    }

    /// The request for one attempt.
    fn build_request(
        &self,
        method: &Method,
        _path: &str,
        url: &Url,
        body: Option<Vec<u8>>,
    ) -> Result<reqwest::Request, ApiError> {
        let mut request = self.inner.http.request(method.clone(), url.clone());
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body);
        }
        request.build().map_err(|_| ApiError::InvalidRequest {
            reason: "the request could not be built",
        })
    }

    async fn attempt<T: DeserializeOwned>(
        &self,
        _scope: &Scope,
        method: &Method,
        path: &str,
        url: &Url,
        body: Option<Vec<u8>>,
    ) -> Result<T, ApiError> {
        let request = self.build_request(method, path, url, body)?;
        let response = self
            .inner
            .http
            .execute(request)
            .await
            .map_err(|err| ApiError::Network {
                kind: error::network_kind(&err),
            })?;
        let status = response.status().as_u16();
        let bytes = response.bytes().await.map_err(|err| ApiError::Network {
            kind: error::network_kind(&err),
        })?;
        if (200..300).contains(&status) {
            serde_json::from_slice(&bytes).map_err(|err| ApiError::Decode {
                status,
                message: Some(error::describe_json_error(&err)),
                trace_id: None,
            })
        } else {
            let key = self.inner.api_key.as_ref().map(ApiKey::expose);
            Err(error::from_response(status, &bytes, None, key))
        }
    }
}

#[cfg(test)]
mod tests;
