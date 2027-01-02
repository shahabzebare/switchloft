//! The client for one WAHA server: base URL, API key, timeouts, retries and
//! rate limits (spec M1-03, R1–R3 and R9).

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};
use std::time::Duration;

use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{Method, Url};
use serde::de::DeserializeOwned;
use tracing::Instrument;
use waha_types::WahaVersion;
use waha_types::redact::REDACTED;

use crate::EndpointSpec;
use crate::error::{self, ApiError, ConfigError};
use crate::path;
use crate::ratelimit::{Limiters, RateLimit};
use crate::retry::{self, RetryPolicy};

// A child module, because only `client` can use `WahaClient::execute`.
pub(crate) mod endpoint;

/// The header WAHA reads the API key from.
const API_KEY_HEADER: &str = "x-api-key";

/// The response header that carries the W3C trace context.
const TRACEPARENT: &str = "traceparent";

/// The one request sent without the key (R3).
const PING_PATH: &str = "/ping";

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
        f.write_str(REDACTED)
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

/// Request timeouts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Time to open the connection, including TLS (default 10 s).
    pub connect: Duration,
    /// Time for the whole request, from connecting to the end of the
    /// response body (default 30 s). Two kinds of request have timeouts of
    /// their own instead: media files ([`WahaClient::get_file`], which
    /// times out on a stall, not on a long transfer), and a message with its
    /// media ([`WahaClient::message`] with `download_media`, which has
    /// [`MEDIA_MESSAGE_TIMEOUT`](crate::MEDIA_MESSAGE_TIMEOUT)).
    pub request: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(10),
            request: Duration::from_secs(30),
        }
    }
}

/// Everything [`WahaClient::new`] needs for one server.
///
/// `Debug` prints the base URL without credentials, scrubbed, and the key as
/// `***`.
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
    /// Hears about every request that failed (spec M5-05, R3). `None` by
    /// default.
    pub observer: Option<Arc<dyn CallObserver>>,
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
            observer: None,
        }
    }
}

impl fmt::Debug for ClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = self.api_key.as_ref().map(ApiKey::expose);
        f.debug_struct("ClientConfig")
            .field(
                "base_url",
                &format_args!("{}", loggable_url(&self.base_url, key)),
            )
            .field("api_key", &self.api_key)
            .field("timeouts", &self.timeouts)
            .field("retry", &self.retry)
            .field("session_rate", &self.session_rate)
            .field("server_rate", &self.server_rate)
            .field("observer", &self.observer.is_some())
            .finish()
    }
}

/// A URL for logs and `Debug`: no user name or password, then scrubbed and
/// without any copy of `key`.
fn loggable_url(url: &Url, key: Option<&str>) -> String {
    let mut url = url.clone();
    // Both fail only for URLs that can't have credentials anyway.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    error::redact(url.as_str(), key)
}

/// A request that failed, as a [`CallObserver`] hears it (spec M5-05, R3).
///
/// It names the endpoint as its definition writes it, such as
/// `/api/{session}/chats/{chatId}/messages`, never the path that was sent:
/// that one holds the session's name, chat ids and message ids.
#[derive(Debug, Clone, Copy)]
#[non_exhaustive]
pub struct FailedCall<'a> {
    /// The endpoint: its method and path template.
    pub endpoint: &'static EndpointSpec,
    /// The request's scope: the session's name, for a session's request.
    pub scope: &'a Scope,
    /// Why it failed, after any retries.
    pub error: &'a ApiError,
}

/// Hears about every request of a [`WahaClient`] that failed, once per
/// request, retries included: a request to an endpoint of [`ENDPOINTS`]
/// that came back with an error, or couldn't be sent (spec M5-05, R3).
/// Media files ([`WahaClient::get_file`]) have no endpoint, so they aren't
/// told.
///
/// It is called on the task that sent the request, so it must return at
/// once: no I/O, no waiting for a lock that is held long.
///
/// [`ENDPOINTS`]: crate::ENDPOINTS
pub trait CallObserver: Send + Sync {
    /// One request failed.
    fn failed(&self, call: FailedCall<'_>);
}

/// Which rate-limit bucket a request draws from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    /// A server-wide request, such as `/api/server/version` or `/api/sessions`.
    Server,
    /// A request for one session, by its name.
    Session(String),
}

/// How one request's response is read and logged, and whether a failed `GET`
/// is retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResponseRule {
    /// A 2xx is a result and anything else is an error, whose message is
    /// logged at `debug`.
    Usual,
    /// A 503 whose body fits the model is a result too: `GET /health` answers
    /// that way on an unhealthy server (spec M1-04, R1).
    Accept503,
    /// The body can hold secrets, or an error might repeat the ones in the
    /// request, so nothing from it is logged, not even the message of an
    /// error (spec M1-04, R10).
    PrivateBody,
    /// As [`Self::Usual`], but even a `GET` is sent only once: for requests
    /// that make WAHA ask WhatsApp each time (spec M1-06b, R2).
    Once,
}

/// How one request is sent: how its answer is read, and a timeout of its
/// own, when it needs one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Sending {
    pub(crate) rule: ResponseRule,
    /// Replaces the client's request timeout for this request, as for a
    /// message whose media WAHA downloads before it answers (spec M3-12).
    pub(crate) timeout: Option<Duration>,
}

impl From<ResponseRule> for Sending {
    fn from(rule: ResponseRule) -> Self {
        Self {
            rule,
            timeout: None,
        }
    }
}

/// The REST client for one WAHA server. Cloning is cheap and shares the
/// connection pool and rate limits.
///
/// Its log lines (`debug` and `trace` only) sit in a `waha_request` span
/// with the request's [`Scope`] and method. The client doesn't know which
/// server it serves, so the core calls it inside a span that names the
/// server.
///
/// # Examples
///
/// ```
/// use waha_api::{ApiKey, ClientConfig, Url, WahaClient};
///
/// let mut config = ClientConfig::new(Url::parse("https://waha.example.com/waha")?);
/// // In the app the key comes from the OS keychain, inside the core.
/// config.api_key = Some(ApiKey::new("key-from-the-keychain"));
/// let client = WahaClient::new(config)?;
/// assert_eq!(format!("{client:?}"), "WahaClient { .. }");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone)]
pub struct WahaClient {
    inner: Arc<Inner>,
}

struct Inner {
    http: reqwest::Client,
    base_url: Url,
    api_key: Option<ApiKey>,
    /// The key as a sensitive header value, checked once in `new`.
    key_header: Option<HeaderValue>,
    retry: RetryPolicy,
    limiters: Limiters,
    server_version: RwLock<Option<WahaVersion>>,
    /// See [`ClientConfig::observer`].
    observer: Option<Arc<dyn CallObserver>>,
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
        check_base_url(&config.base_url)?;
        let key_header = config.api_key.as_ref().map(key_header).transpose()?;
        let http = builder
            .tls_backend_rustls()
            .connect_timeout(config.timeouts.connect)
            .timeout(config.timeouts.request)
            // reqwest drops only `Authorization`, `Cookie` and
            // `Proxy-Authorization` on a redirect to another host, so
            // following one could send `X-Api-Key` there (Plan §8).
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|err| ConfigError::Http(error::redact(&err.to_string(), None)))?;
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                base_url: config.base_url,
                api_key: config.api_key,
                key_header,
                retry: config.retry,
                limiters: Limiters::new(config.server_rate, config.session_rate),
                server_version: RwLock::new(None),
                observer: config.observer,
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
    pub(crate) fn known_server_version(&self) -> Option<WahaVersion> {
        self.inner
            .server_version
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Sends one request, retried as the policy says. Private, so that other
    /// modules can only send what [`WahaClient::call`] builds from a listed
    /// endpoint.
    async fn execute<T: DeserializeOwned>(
        &self,
        scope: Scope,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<Vec<u8>>,
        how: Sending,
    ) -> Result<T, ApiError> {
        let url = path::join(&self.inner.base_url, path, query).map_err(|err| {
            ApiError::InvalidRequest {
                reason: err.reason(),
            }
        })?;
        let mut policy = self.inner.retry;
        if how.rule == ResponseRule::Once {
            policy.max_retries = 0;
        }
        let mut body = body;
        let repeatable = method == Method::GET;
        // Every line of this request, retries included, names its scope,
        // redacted like the path. The rate limit still uses the real name.
        // The macro builds the redacted scope only when the span is enabled.
        let span = tracing::debug_span!(
            "waha_request",
            scope = ?self.loggable_scope(&scope),
            %method
        );
        retry::run(&policy, &method, || {
            let body = if repeatable {
                body.clone()
            } else {
                body.take()
            };
            self.attempt(&scope, &method, path, &url, body, how)
        })
        .instrument(span)
        .await
    }

    /// The request for one attempt: the key goes in a sensitive header,
    /// except on `GET /ping` (R3).
    fn build_request(
        &self,
        method: &Method,
        path: &str,
        url: &Url,
        body: Option<Vec<u8>>,
        timeout: Option<Duration>,
    ) -> Result<reqwest::Request, ApiError> {
        let mut request = self.inner.http.request(method.clone(), url.clone());
        if let Some(timeout) = timeout {
            request = request.timeout(timeout);
        }
        let is_ping = *method == Method::GET && path == PING_PATH;
        if let Some(key) = &self.inner.key_header
            && !is_ping
        {
            request = request.header(API_KEY_HEADER, key.clone());
        }
        if let Some(body) = body {
            request = request
                .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
                .body(body);
        }
        request.build().map_err(|_| ApiError::InvalidRequest {
            reason: "the request could not be built",
        })
    }

    /// One attempt: wait for the scope's rate limit, send, read the whole
    /// body, then decode it or map the error.
    async fn attempt<T: DeserializeOwned>(
        &self,
        scope: &Scope,
        method: &Method,
        path: &str,
        url: &Url,
        body: Option<Vec<u8>>,
        how: Sending,
    ) -> Result<T, ApiError> {
        let rule = how.rule;
        self.inner.limiters.acquire(scope).await;
        let request = self.build_request(method, path, url, body, how.timeout)?;
        let response = match self.inner.http.execute(request).await {
            Ok(response) => response,
            Err(err) => return Err(self.network_error(method, path, &err, None)),
        };
        let status = response.status().as_u16();
        // A header that echoes the key (a 32-hex key fits the trace id
        // field), in any letter case, gives no trace id.
        let trace_id = response
            .headers()
            .get(TRACEPARENT)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| error::trace_id_without_key(value, self.key()));
        let bytes = match response.bytes().await {
            Ok(bytes) => bytes,
            // The headers came, so their trace id is kept (R5).
            Err(err) => return Err(self.network_error(method, path, &err, trace_id)),
        };
        let result = if (200..300).contains(&status) {
            // Many WAHA endpoints answer with no body: read it as `null`, so
            // `()`, `Option<T>` and `Value` decode.
            let json: &[u8] = if bytes.trim_ascii().is_empty() {
                b"null"
            } else {
                &bytes
            };
            serde_json::from_slice(json).map_err(|err| ApiError::Decode {
                status,
                message: Some(error::describe_json_error(&err)),
                trace_id,
            })
        } else if rule == ResponseRule::Accept503
            && status == 503
            && let Ok(body) = serde_json::from_slice(&bytes)
        {
            Ok(body)
        } else {
            Err(error::from_response(status, &bytes, trace_id, self.key()))
        };
        match &result {
            Ok(_) => {
                tracing::trace!(%method, path = %self.loggable(path), status, "WAHA request done")
            }
            Err(err) => tracing::debug!(
                %method,
                path = %self.loggable(path),
                status,
                error = ?err,
                trace_id = err.trace_id().unwrap_or("none"),
                server_message = match rule {
                    ResponseRule::PrivateBody => "(not logged: it can hold secrets)",
                    ResponseRule::Usual | ResponseRule::Accept503 | ResponseRule::Once => {
                        err.message().unwrap_or("")
                    }
                },
                "WAHA request failed"
            ),
        }
        result
    }

    /// Maps a failed send or body read to `Network`, and logs it.
    /// `trace_id` is the response's, when the headers came before the failure.
    fn network_error(
        &self,
        method: &Method,
        path: &str,
        err: &reqwest::Error,
        trace_id: Option<String>,
    ) -> ApiError {
        let kind = error::network_kind(err);
        tracing::debug!(
            %method,
            path = %self.loggable(path),
            ?kind,
            trace_id = trace_id.as_deref().unwrap_or("none"),
            error = %self.loggable(&error_chain(err)),
            "WAHA request failed without a whole response"
        );
        ApiError::Network { kind, trace_id }
    }

    /// Whether a [`CallObserver`] hears this client's failures.
    pub(crate) fn has_observer(&self) -> bool {
        self.inner.observer.is_some()
    }

    /// `text` scrubbed (see [`waha_types::redact::scrub`]), with every copy
    /// of this client's API key as `***`, for text that may hold it, such
    /// as a name the user typed (spec M5-05, R5): as it is, in any ASCII
    /// case, and percent-encoded with either case of hex digits. The key
    /// itself is never handed out.
    pub fn mask_key(&self, text: &str) -> String {
        let masked = self.loggable(text);
        let Some(key) = self.key().filter(|key| !key.is_empty()) else {
            return masked;
        };
        let masked = replace_ignoring_ascii_case(&masked, key, REDACTED);
        replace_ignoring_ascii_case(&masked, &path::segment(key), REDACTED)
    }

    /// Tells the observer, if there is one, that a request to `endpoint`
    /// failed.
    pub(crate) fn tell_failed(
        &self,
        endpoint: &'static EndpointSpec,
        scope: &Scope,
        error: &ApiError,
    ) {
        if let Some(observer) = &self.inner.observer {
            observer.failed(FailedCall {
                endpoint,
                scope,
                error,
            });
        }
    }

    /// The server's base URL, as configured: no credentials, query or
    /// fragment. Media URLs are resolved against it (spec M3-12, R5).
    pub fn base_url(&self) -> &Url {
        &self.inner.base_url
    }

    /// The HTTP client, for the file downloads (`files`).
    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.inner.http
    }

    /// The key as its header value, when the client has one.
    pub(crate) fn key_header(&self) -> Option<&HeaderValue> {
        self.inner.key_header.as_ref()
    }

    /// The header the key goes in.
    pub(crate) const fn key_header_name() -> &'static str {
        API_KEY_HEADER
    }

    /// The configured key, for masking echoes of it.
    pub(crate) fn key(&self) -> Option<&str> {
        self.inner.api_key.as_ref().map(ApiKey::expose)
    }

    /// `text` scrubbed and without any copy of the key, except where the key
    /// itself holds `x-api-key` text (see `error::redact`).
    fn loggable(&self, text: &str) -> String {
        error::redact(text, self.key())
    }

    /// `scope` with its session name redacted like [`Self::loggable`].
    fn loggable_scope(&self, scope: &Scope) -> Scope {
        match scope {
            Scope::Server => Scope::Server,
            Scope::Session(name) => Scope::Session(self.loggable(name)),
        }
    }
}

/// `text` with every copy of `value`, in any ASCII case, as `with`.
fn replace_ignoring_ascii_case(text: &str, value: &str, with: &str) -> String {
    // ASCII lowercasing keeps every byte where it is, so the offsets found
    // in the lowercase copy are the text's.
    let lower = text.to_ascii_lowercase();
    let value = value.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(found) = lower[from..].find(&value) {
        let start = from + found;
        out.push_str(&text[from..start]);
        out.push_str(with);
        from = start + value.len();
    }
    out.push_str(&text[from..]);
    out
}

/// Checks that the base URL is `http` or `https` with no credentials, query
/// or fragment. The error never repeats the URL.
fn check_base_url(url: &Url) -> Result<(), ConfigError> {
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err(ConfigError::BaseUrl("the scheme must be http or https"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ConfigError::BaseUrl(
            "the URL must not hold a user name or password",
        ));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(ConfigError::BaseUrl(
            "the URL must not have a query or fragment",
        ));
    }
    Ok(())
}

/// The key as a sensitive header value. It must not be empty or hold a
/// control character other than tab (such as a newline, NUL or DEL).
/// Spaces, tabs and non-ASCII text are sent as they are, as UTF-8 bytes.
fn key_header(key: &ApiKey) -> Result<HeaderValue, ConfigError> {
    if key.expose().is_empty() {
        return Err(ConfigError::ApiKey);
    }
    let mut value = HeaderValue::from_str(key.expose()).map_err(|_| ConfigError::ApiKey)?;
    value.set_sensitive(true);
    Ok(value)
}

/// An error and its sources, joined with `: `, for a debug log line.
fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(err) = source {
        text.push_str(": ");
        text.push_str(&err.to_string());
        source = err.source();
    }
    text
}

#[cfg(test)]
mod tests;
