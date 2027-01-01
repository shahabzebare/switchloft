//! The one error type for WAHA requests, and how responses map to it (spec
//! M1-03, R5, R6 and R9).

use std::borrow::Cow;
use std::error::Error as StdError;
use std::fmt;
use std::io;
use std::ops::Range;

use waha_types::redact::{REDACTED, scrub};

/// How much of a body that isn't a JSON `{"message": "…"}` is kept, in
/// characters (spec M1-03, design notes).
const EXCERPT_CHARS: usize = 200;

/// The text WAHA puts in an error for WhatsApp's reach-out timelock and
/// message capping (research sending §8). Matched in any ASCII case.
const TIMELOCK_MARKER: &str = "server returned error 463";
const CAPPED_MARKER: &str = "server returned error 475";

/// The name [`scrub`] masks the value after, in any ASCII case.
const KEY_MARKER: &str = "x-api-key";

/// Why a WAHA request failed.
///
/// Response errors carry the server's JSON `message` (or a short excerpt of
/// a body that isn't JSON) and the `traceparent` trace id, when present.
/// The message passes through [`waha_types::redact::scrub`] and loses every
/// copy of the client's API key first, except where the key itself holds
/// `x-api-key` text, which can leave part of it readable. The trace id is
/// left out when the
/// header echoes the key in any letter case, or when it is part of the key.
///
/// **Privacy:** the message can hold phone numbers and chat ids (WAHA puts
/// them in its error text). [`Display`](fmt::Display) and [`Debug`] never
/// print it; read it with [`ApiError::message`] and don't log it at `info`
/// or above.
#[derive(thiserror::Error)]
pub enum ApiError {
    /// 401: the API key is missing or wrong.
    #[error("unauthorized (401): the API key is missing or wrong")]
    Unauthorized {
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// 403: the key is valid but its scope doesn't allow this request.
    #[error("forbidden (403): the API key's scope doesn't allow this")]
    Forbidden {
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// 404: no such route, session, chat or message.
    #[error("not found (404)")]
    NotFound {
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// 501: this server or engine doesn't implement the request. Also
    /// returned without sending anything, and then without a message or
    /// trace id, when the server's known version is too old for it.
    #[error("not supported by this server or engine (501)")]
    Unsupported {
        /// The server's message, scrubbed. Engines name the missing method
        /// here (`NotImplementedByEngineError`).
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// WhatsApp's reach-out timelock: messages to new contacts are blocked
    /// for a while. A restriction, not a failure: never retry it
    /// automatically, and never suggest restart or logout (Plan §6.5).
    #[error(
        "reach-out timelock: WhatsApp blocks messages to new contacts for now (status {status})"
    )]
    ReachoutTimelock {
        /// The HTTP status: 463, or any status whose body says
        /// `server returned error 463`.
        status: u16,
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// WhatsApp's message capping: the quota for messages to new contacts is
    /// used up until the cycle ends. A restriction, not a failure: never
    /// retry it automatically (Plan §6.5).
    #[error("message capping: the quota for new contacts is used up (status {status})")]
    MessageCapped {
        /// The HTTP status: 475, or any status whose body says
        /// `server returned error 475`.
        status: u16,
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// 429: too many requests.
    #[error("rate limited (429)")]
    RateLimited {
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// Any other client error (4xx), and the 1xx and 3xx statuses this client
    /// doesn't follow.
    #[error("request rejected ({status})")]
    Rejected {
        /// The HTTP status.
        status: u16,
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// A server error: 5xx other than 501, and the nonstandard codes above 599.
    #[error("server error ({status})")]
    Server {
        /// The HTTP status.
        status: u16,
        /// The server's message, scrubbed.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// The request didn't get a whole response: connect, DNS, TLS or
    /// timeout, or the body broke off after the headers.
    #[error("network error: {kind}")]
    Network {
        /// What failed.
        kind: NetworkKind,
        /// The trace id from the `traceparent` response header, when the
        /// headers arrived before the failure. `None` when no response came.
        trace_id: Option<String>,
    },
    /// A successful response whose body doesn't fit the expected model.
    #[error("the response body doesn't fit the model ({status})")]
    Decode {
        /// The HTTP status (2xx).
        status: u16,
        /// Where decoding failed: the error category, line and column only,
        /// never the offending value.
        message: Option<String>,
        /// The trace id from the `traceparent` response header.
        trace_id: Option<String>,
    },
    /// The request couldn't be built, so nothing was sent: a path segment
    /// the URL can't carry (`.`, `..`, empty), a dynamic segment that wasn't
    /// percent-encoded with `path::segment` (a raw `@`, a reserved character
    /// or a broken `%XX` escape, R4), or a body that doesn't serialize to
    /// JSON.
    #[error("invalid request: {reason}")]
    InvalidRequest {
        /// Why, without the path or body.
        reason: &'static str,
    },
}

impl ApiError {
    /// The HTTP status, when the error comes from a response.
    pub fn status(&self) -> Option<u16> {
        match self {
            ApiError::Unauthorized { .. } => Some(401),
            ApiError::Forbidden { .. } => Some(403),
            ApiError::NotFound { .. } => Some(404),
            ApiError::Unsupported { .. } => Some(501),
            ApiError::RateLimited { .. } => Some(429),
            ApiError::ReachoutTimelock { status, .. }
            | ApiError::MessageCapped { status, .. }
            | ApiError::Rejected { status, .. }
            | ApiError::Server { status, .. }
            | ApiError::Decode { status, .. } => Some(*status),
            ApiError::Network { .. } | ApiError::InvalidRequest { .. } => None,
        }
    }

    /// The server's message (scrubbed), when the response had one.
    ///
    /// **Secrets and privacy:** the text comes from the server. Scrubbing
    /// takes out only the API key, so it can still repeat other secrets, such
    /// as a proxy password, and personal data, such as phone numbers. Never
    /// log it above `debug`.
    ///
    /// Never pass it over the bridge for a call that uses
    /// `ResponseRule::PrivateBody`, which this client itself doesn't log at
    /// any level. Those are the calls that read, send or act on a session's
    /// config (such as [`list_sessions`](crate::WahaClient::list_sessions) and
    /// [`start`](crate::WahaClient::start)),
    /// [`server_environment`](crate::WahaClient::server_environment),
    /// [`submit_passkey`](crate::WahaClient::submit_passkey) and
    /// [`confirm_passkey`](crate::WahaClient::confirm_passkey).
    pub fn message(&self) -> Option<&str> {
        self.response_fields()
            .and_then(|(message, _)| message.as_deref())
    }

    /// The trace id from the response's `traceparent` header, for finding the
    /// request in the WAHA logs.
    pub fn trace_id(&self) -> Option<&str> {
        match self {
            ApiError::Network { trace_id, .. } => trace_id.as_deref(),
            _ => self
                .response_fields()
                .and_then(|(_, trace_id)| trace_id.as_deref()),
        }
    }

    /// Whether a `GET` that failed this way may be retried (R7): network
    /// failures, server errors and rate limiting.
    pub(crate) fn is_retryable(&self) -> bool {
        matches!(
            self,
            ApiError::Network { .. } | ApiError::Server { .. } | ApiError::RateLimited { .. }
        )
    }

    /// The `message` and `trace_id` of an error that comes from a response.
    fn response_fields(&self) -> Option<(&Option<String>, &Option<String>)> {
        match self {
            ApiError::Unauthorized { message, trace_id }
            | ApiError::Forbidden { message, trace_id }
            | ApiError::NotFound { message, trace_id }
            | ApiError::Unsupported { message, trace_id }
            | ApiError::RateLimited { message, trace_id }
            | ApiError::ReachoutTimelock {
                message, trace_id, ..
            }
            | ApiError::MessageCapped {
                message, trace_id, ..
            }
            | ApiError::Rejected {
                message, trace_id, ..
            }
            | ApiError::Server {
                message, trace_id, ..
            }
            | ApiError::Decode {
                message, trace_id, ..
            } => Some((message, trace_id)),
            ApiError::Network { .. } | ApiError::InvalidRequest { .. } => None,
        }
    }

    /// The variant's name, for [`Debug`](fmt::Debug).
    fn variant_name(&self) -> &'static str {
        match self {
            ApiError::Unauthorized { .. } => "Unauthorized",
            ApiError::Forbidden { .. } => "Forbidden",
            ApiError::NotFound { .. } => "NotFound",
            ApiError::Unsupported { .. } => "Unsupported",
            ApiError::ReachoutTimelock { .. } => "ReachoutTimelock",
            ApiError::MessageCapped { .. } => "MessageCapped",
            ApiError::RateLimited { .. } => "RateLimited",
            ApiError::Rejected { .. } => "Rejected",
            ApiError::Server { .. } => "Server",
            ApiError::Network { .. } => "Network",
            ApiError::Decode { .. } => "Decode",
            ApiError::InvalidRequest { .. } => "InvalidRequest",
        }
    }
}

/// `Debug` shows the variant, status and trace id, and only the length of
/// the server's message: the message can hold phone numbers (a NestJS 404
/// says `Cannot GET /api/default/chats/<number>%40c.us/messages`), and
/// `Debug` is what usually ends up in logs.
impl fmt::Debug for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut out = f.debug_struct(self.variant_name());
        match self {
            ApiError::Network { kind, trace_id } => {
                out.field("kind", kind);
                out.field("trace_id", trace_id);
            }
            ApiError::InvalidRequest { reason } => {
                out.field("reason", reason);
            }
            _ => {
                if let Some(status) = self.status() {
                    out.field("status", &status);
                }
                out.field("message", &MessageLength(self.message()));
                out.field("trace_id", &self.trace_id());
            }
        }
        out.finish()
    }
}

/// Prints `<N chars>` for a message, never its text.
struct MessageLength<'a>(Option<&'a str>);

impl fmt::Debug for MessageLength<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(text) => write!(f, "<{} chars>", text.chars().count()),
            None => f.write_str("None"),
        }
    }
}

/// What part of the network round trip failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NetworkKind {
    /// The TCP connection failed (refused, unreachable, reset, or the
    /// connect timeout ran out): nothing was sent.
    Connect,
    /// The host name didn't resolve.
    Dns,
    /// The TLS handshake or certificate check failed, while connecting:
    /// nothing was sent. A TLS error on an open connection is
    /// [`NetworkKind::Other`].
    Tls,
    /// The request timeout ran out once the connection was open: the
    /// request may have gone.
    Timeout,
    /// Anything else, such as a connection closed while reading the body.
    Other,
}

impl fmt::Display for NetworkKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            NetworkKind::Connect => "could not connect",
            NetworkKind::Dns => "the host name did not resolve",
            NetworkKind::Tls => "TLS failed",
            NetworkKind::Timeout => "timed out",
            NetworkKind::Other => "the connection failed",
        })
    }
}

/// Why a [`WahaClient`](crate::WahaClient) couldn't be built.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The base URL can't be used. The URL itself is left out, because it
    /// could hold credentials.
    #[error("invalid base URL: {0}")]
    BaseUrl(&'static str),
    /// The API key is empty or can't be sent as a header value.
    #[error("the API key is empty or not a valid header value")]
    ApiKey,
    /// The HTTP client couldn't be built (scrubbed text).
    #[error("the HTTP client could not be built: {0}")]
    Http(String),
}

/// Maps a non-2xx response to an [`ApiError`] (R5 and R6).
///
/// The message is the body's top-level JSON `message` string, or else the
/// first 200 characters of the body. Either way it is scrubbed and loses
/// every copy of `key` first, so a cut never leaves part of a secret behind
/// (except where the key itself holds `x-api-key` text; see `redact`).
/// A body that says `server returned error 463` or `475` (any ASCII case,
/// anywhere in the body) is a timelock or capping, whatever the status.
pub(crate) fn from_response(
    status: u16,
    body: &[u8],
    trace_id: Option<String>,
    key: Option<&str>,
) -> ApiError {
    let text = String::from_utf8_lossy(body);
    let message = message_from_body(&text, key);
    if contains_ignore_ascii_case(&text, TIMELOCK_MARKER) {
        return ApiError::ReachoutTimelock {
            status,
            message,
            trace_id,
        };
    }
    if contains_ignore_ascii_case(&text, CAPPED_MARKER) {
        return ApiError::MessageCapped {
            status,
            message,
            trace_id,
        };
    }
    match status {
        401 => ApiError::Unauthorized { message, trace_id },
        403 => ApiError::Forbidden { message, trace_id },
        404 => ApiError::NotFound { message, trace_id },
        429 => ApiError::RateLimited { message, trace_id },
        463 => ApiError::ReachoutTimelock {
            status,
            message,
            trace_id,
        },
        475 => ApiError::MessageCapped {
            status,
            message,
            trace_id,
        },
        501 => ApiError::Unsupported { message, trace_id },
        500.. => ApiError::Server {
            status,
            message,
            trace_id,
        },
        // Other 4xx, and the 1xx and 3xx this client doesn't follow.
        _ => ApiError::Rejected {
            status,
            message,
            trace_id,
        },
    }
}

/// The JSON `message` string, or a 200-character excerpt of the body, both
/// redacted. `None` for a blank body.
fn message_from_body(text: &str, key: Option<&str>) -> Option<String> {
    if let Ok(serde_json::Value::Object(object)) = serde_json::from_str(text)
        && let Some(serde_json::Value::String(message)) = object.get("message")
    {
        return Some(redact(message, key)).filter(|m| !m.trim().is_empty());
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Redact the whole text before cutting it.
    Some(redact(trimmed, key).chars().take(EXCERPT_CHARS).collect())
}

/// Whether `text` contains `needle` (ASCII lowercase), ignoring ASCII case.
fn contains_ignore_ascii_case(text: &str, needle: &str) -> bool {
    text.as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

/// The trace id (32 hex digits, lowercase) of a W3C `traceparent` header
/// value: `version-traceid-parentid-flags`. `None` when the header is
/// malformed, or the trace id or parent id is all zeros.
pub(crate) fn trace_id_from_traceparent(value: &str) -> Option<String> {
    let is_hex = |part: &str, len: usize| {
        part.len() == len && part.bytes().all(|byte| byte.is_ascii_hexdigit())
    };
    let is_zero = |part: &str| part.bytes().all(|byte| byte == b'0');
    let mut parts = value.trim().split('-');
    let version = parts.next()?;
    let trace_id = parts.next()?;
    let parent_id = parts.next()?;
    let flags = parts.next()?;
    // Version 00 has exactly four fields; later versions may add more.
    let extra = parts.next().is_some();
    let valid = is_hex(version, 2)
        && !version.eq_ignore_ascii_case("ff")
        && !(version == "00" && extra)
        && is_hex(trace_id, 32)
        && !is_zero(trace_id)
        && is_hex(parent_id, 16)
        && !is_zero(parent_id)
        && is_hex(flags, 2);
    valid.then(|| trace_id.to_ascii_lowercase())
}

/// [`trace_id_from_traceparent`], but `None` when the trace id could show the
/// client's key.
///
/// A 32-hex-digit key has the shape of a trace id, and the trace id comes
/// back lowercased, so the key counts in any ASCII letter case: every copy
/// of it in the header is masked before parsing (the field that held it then
/// fails the hex check), and a trace id that is part of a longer key is
/// dropped.
pub(crate) fn trace_id_without_key(traceparent: &str, key: Option<&str>) -> Option<String> {
    let Some(key) = key.filter(|key| !key.is_empty()) else {
        return trace_id_from_traceparent(traceparent);
    };
    let key = key.to_ascii_lowercase();
    let lowercase = traceparent.to_ascii_lowercase();
    let masked = mask_copies(&lowercase, &key, |_| true);
    trace_id_from_traceparent(&masked).filter(|id| !key.contains(id.as_str()))
}

/// Picks the [`NetworkKind`]: timeout, then DNS, then TLS, then connect.
///
/// A connect that timed out sent nothing: it is [`NetworkKind::Connect`],
/// not a timeout of a request that may have gone (spec M4-01, review 4,
/// L-C). TLS only when the connect step failed: a rustls error can also
/// come on a connection that was open, such as a reused one while the
/// response is read, and then the request may have gone (review 3, H-1).
/// That is [`NetworkKind::Other`].
pub(crate) fn classify(timeout: bool, dns: bool, tls: bool, connect: bool) -> NetworkKind {
    if timeout && connect {
        NetworkKind::Connect
    } else if timeout {
        NetworkKind::Timeout
    } else if dns {
        NetworkKind::Dns
    } else if tls && connect {
        NetworkKind::Tls
    } else if connect {
        NetworkKind::Connect
    } else {
        NetworkKind::Other
    }
}

/// Whether a `rustls::Error` is anywhere in the error chain, including inside
/// `io::Error`s (whose `source()` skips the error they wrap).
pub(crate) fn has_rustls_error(err: &(dyn StdError + 'static)) -> bool {
    let mut current = Some(err);
    while let Some(err) = current {
        if err.is::<rustls::Error>() {
            return true;
        }
        if let Some(wrapped) = err.downcast_ref::<io::Error>().and_then(io::Error::get_ref)
            && has_rustls_error(wrapped)
        {
            return true;
        }
        current = err.source();
    }
    false
}

/// The [`NetworkKind`] of a failed reqwest request.
pub(crate) fn network_kind(err: &reqwest::Error) -> NetworkKind {
    classify(
        err.is_timeout(),
        err.is_dns(),
        has_rustls_error(err),
        err.is_connect(),
    )
}

/// Scrubs `text` ([`waha_types::redact::scrub`]) and masks every literal copy
/// of the client's key.
///
/// Copies of the key are masked before the scrub, so a key with a space or a
/// quote is masked whole where scrub would end an `x-api-key` value inside
/// it. Copies that overlap an `x-api-key` marker are masked after the scrub
/// instead, so the marker still finds its value.
///
/// A key that holds marker text can still show in part. A copy that overlaps
/// a marker and runs past it is masked only if it is still whole after the
/// scrub. When scrub ends the value inside the copy, the rest stays
/// readable: the key `key=alpha beta` in `x-api-key=alpha beta` gives
/// `x-api-key=*** beta`. The text before the marker stays readable too:
/// redacting the text `zzz x-api-key=alpha` with that same key gives
/// `zzz x-api-key=***`. Masking the part
/// after the marker before the scrub doesn't fix this: the key `key=al` in
/// `x-api-key=al-other-secret` would give `x-api-key***-other-secret`,
/// because scrub would no longer find the value.
///
/// The work grows with the length of `text`, however many markers and
/// copies it holds: it runs on whole error bodies, which have no size cap.
pub(crate) fn redact(text: &str, key: Option<&str>) -> String {
    let Some(key) = key.filter(|key| !key.is_empty()) else {
        return scrub(text).into_owned();
    };
    let markers = marker_spans(text);
    // Copies and markers both come in ascending order, and markers never
    // overlap each other, so a cursor that only moves forward finds the one
    // marker that can overlap each copy: the first that ends after its start.
    let mut next = 0;
    let early = mask_copies(text, key, |copy| {
        while markers
            .get(next)
            .is_some_and(|marker| marker.end <= copy.start)
        {
            next += 1;
        }
        !markers
            .get(next)
            .is_some_and(|marker| marker.start < copy.end)
    });
    let scrubbed = scrub(&early);
    if scrubbed.contains(key) {
        scrubbed.replace(key, REDACTED)
    } else {
        scrubbed.into_owned()
    }
}

/// The byte ranges of every `x-api-key` in `text`, in any ASCII case.
fn marker_spans(text: &str) -> Vec<Range<usize>> {
    text.as_bytes()
        .windows(KEY_MARKER.len())
        .enumerate()
        .filter(|(_, window)| window.eq_ignore_ascii_case(KEY_MARKER.as_bytes()))
        .map(|(start, _)| start..start + KEY_MARKER.len())
        .collect()
}

/// `text` with each copy of `key` that `wanted` accepts replaced by
/// [`REDACTED`]. `wanted` sees the copies once each, in order and without
/// overlaps. `text` comes back borrowed when no copy is masked.
fn mask_copies<'a>(
    text: &'a str,
    key: &str,
    mut wanted: impl FnMut(&Range<usize>) -> bool,
) -> Cow<'a, str> {
    let mut out: Option<String> = None;
    let mut copied = 0;
    for (start, _) in text.match_indices(key) {
        let copy = start..start + key.len();
        if wanted(&copy) {
            let out = out.get_or_insert_with(|| String::with_capacity(text.len()));
            out.push_str(&text[copied..copy.start]);
            out.push_str(REDACTED);
            copied = copy.end;
        }
    }
    match out {
        None => Cow::Borrowed(text),
        Some(mut out) => {
            out.push_str(&text[copied..]);
            Cow::Owned(out)
        }
    }
}

/// Where a JSON (de)serialization error happened, without the offending value
/// (serde's own text quotes it, and it can be a phone number or a key).
pub(crate) fn describe_json_error(err: &serde_json::Error) -> String {
    let category = match err.classify() {
        serde_json::error::Category::Io => "I/O error",
        serde_json::error::Category::Syntax => "syntax error",
        serde_json::error::Category::Data => "data error",
        serde_json::error::Category::Eof => "unexpected end of input",
    };
    format!("{category} at line {}, column {}", err.line(), err.column())
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use std::io;
    use waha_types::redact::REDACTED;

    const KEY: &str = "test-k3y-s3cr3t";
    const TRACEPARENT: &str = "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01";
    const TRACE_ID: &str = "4bf92f3577b34da6a3ce929d0e0e4736";

    fn error(status: u16, body: &str) -> ApiError {
        from_response(status, body.as_bytes(), None, Some(KEY))
    }

    #[test]
    fn the_401_body_gives_unauthorized_with_its_message() {
        let err = error(401, r#"{"message":"Unauthorized","statusCode":401}"#);
        assert!(matches!(err, ApiError::Unauthorized { .. }), "{err:?}");
        assert_eq!(err.message(), Some("Unauthorized"));
        assert_eq!(err.status(), Some(401));
    }

    #[test]
    fn message_is_read_from_the_json_message_field() {
        let err = error(
            400,
            r#"{"statusCode":400,"message":"chatId is wrong","error":"Bad Request"}"#,
        );
        assert_eq!(err.message(), Some("chatId is wrong"));
    }

    #[test]
    fn non_json_body_gives_the_first_200_chars_scrubbed() {
        let body = format!("X-Api-Key: other-secret\n{}", "y".repeat(400));
        let err = error(502, &body);
        let message = err.message().expect("an excerpt");
        assert_eq!(message.chars().count(), 200);
        assert!(message.starts_with("X-Api-Key: ***\n"), "{message}");
        assert!(!message.contains("other-secret"));
        // Characters, not bytes: multi-byte text is cut on a char boundary.
        let err = error(500, &"é".repeat(300));
        assert_eq!(err.message().map(|m| m.chars().count()), Some(200));
        // An empty or blank body has no message.
        assert_eq!(error(500, "").message(), None);
        assert_eq!(error(500, " \n").message(), None);
    }

    #[test]
    fn json_without_a_string_message_falls_back_to_the_excerpt() {
        let body =
            r#"{"statusCode":400,"message":["text must be a string"],"error":"Bad Request"}"#;
        assert_eq!(error(400, body).message(), Some(body));
        let body = r#"{"error":"boom"}"#;
        assert_eq!(error(500, body).message(), Some(body));
        assert_eq!(error(500, "[1,2]").message(), Some("[1,2]"));
    }

    /// A key that straddles the 200-character cut must not leave a prefix.
    #[test]
    fn excerpt_is_redacted_before_truncation() {
        let body = format!("{}{KEY}{}", "a".repeat(190), "b".repeat(50));
        let message = error(500, &body).message().expect("an excerpt").to_owned();
        assert!(!message.contains("test-"), "{message}");
        assert!(message.contains(REDACTED), "{message}");
        let body = format!("{}X-Api-Key: other-secret-value", "a".repeat(185));
        let message = error(500, &body).message().expect("an excerpt").to_owned();
        assert!(!message.contains("other"), "{message}");
    }

    #[test]
    fn bare_key_echoed_by_the_server_is_masked() {
        let err = error(400, &format!(r#"{{"message":"key {KEY} is not allowed"}}"#));
        assert_eq!(err.message(), Some("key *** is not allowed"));
        let err = error(500, &format!("bad key {KEY}"));
        assert_eq!(err.message(), Some("bad key ***"));
    }

    #[test]
    fn json_message_field_is_scrubbed_and_key_masked() {
        let err = error(400, r#"{"message":"got X-Api-Key: other-secret"}"#);
        assert_eq!(err.message(), Some("got X-Api-Key: ***"));
        let err = error(
            400,
            r#"{"message":"url /ws?x-api-key=abc&session=default"}"#,
        );
        assert_eq!(err.message(), Some("url /ws?x-api-key=***&session=default"));
    }

    #[test]
    fn status_table_maps_every_row_and_3xx_to_rejected() {
        let body = r#"{"message":"m"}"#;
        let check = |status: u16, expected: &str| {
            let err = error(status, body);
            let name = format!("{err:?}");
            assert!(name.starts_with(expected), "{status}: {name}");
            assert_eq!(err.status(), Some(status), "{status}");
            assert_eq!(err.message(), Some("m"), "{status}");
        };
        check(401, "Unauthorized");
        check(403, "Forbidden");
        check(404, "NotFound");
        check(501, "Unsupported");
        check(463, "ReachoutTimelock");
        check(475, "MessageCapped");
        check(429, "RateLimited");
        for status in [400, 405, 409, 413, 422, 499] {
            check(status, "Rejected");
        }
        for status in [500, 502, 503, 504, 599] {
            check(status, "Server");
        }
        // Redirects aren't followed, and informational codes aren't answers.
        for status in [100, 301, 302, 304, 307, 308] {
            check(status, "Rejected");
        }
    }

    #[test]
    fn marker_text_overrides_the_status() {
        let err = error(500, r#"{"message":"Error: server returned error 463"}"#);
        assert!(
            matches!(err, ApiError::ReachoutTimelock { status: 500, .. }),
            "{err:?}"
        );
        let err = error(400, "failed: Server Returned Error 475 (capped)");
        assert!(
            matches!(err, ApiError::MessageCapped { status: 400, .. }),
            "{err:?}"
        );
        // Also when the marker is in another field of the JSON body.
        let err = error(
            404,
            r#"{"message":"Send failed","details":"server returned error 463"}"#,
        );
        assert!(
            matches!(err, ApiError::ReachoutTimelock { status: 404, .. }),
            "{err:?}"
        );
        assert_eq!(err.message(), Some("Send failed"));
        // Without the marker, the status decides.
        let err = error(500, r#"{"message":"server returned error 500"}"#);
        assert!(
            matches!(err, ApiError::Server { status: 500, .. }),
            "{err:?}"
        );
    }

    #[test]
    fn traceparent_trace_id_is_parsed_and_malformed_gives_none() {
        assert_eq!(
            trace_id_from_traceparent(TRACEPARENT).as_deref(),
            Some(TRACE_ID)
        );
        assert_eq!(
            trace_id_from_traceparent(&TRACEPARENT.to_ascii_uppercase()).as_deref(),
            Some(TRACE_ID)
        );
        for bad in [
            "",
            "garbage",
            "00-4bf92f3577b34da6a3ce929d0e0e473-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e47366-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e473g-00f067aa0ba902b7-01",
            "00-00000000000000000000000000000000-00f067aa0ba902b7-01",
            "ff-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b7-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736-00f067aa0ba902b-01",
            "00-4bf92f3577b34da6a3ce929d0e0e4736",
        ] {
            assert_eq!(trace_id_from_traceparent(bad), None, "{bad}");
        }
        let err = from_response(500, b"", trace_id_from_traceparent(TRACEPARENT), None);
        assert_eq!(err.trace_id(), Some(TRACE_ID));
    }

    /// Timeout, then DNS, then TLS, then connect. TLS only when the
    /// connect step failed (spec M4-01, review 3, H-1): a rustls error on a
    /// connection that was open, as while a response is read, is `Other`,
    /// so a caller never takes it for a request that didn't go.
    #[test]
    fn network_kind_prefers_timeout_then_dns_then_tls_then_connect() {
        use NetworkKind::*;
        for timeout in [false, true] {
            for dns in [false, true] {
                for tls in [false, true] {
                    for connect in [false, true] {
                        // A connect that timed out sent nothing: `Connect`
                        // (review 4, L-C).
                        let expected = if timeout && connect {
                            Connect
                        } else if timeout {
                            Timeout
                        } else if dns {
                            Dns
                        } else if tls && connect {
                            Tls
                        } else if connect {
                            Connect
                        } else {
                            Other
                        };
                        assert_eq!(
                            classify(timeout, dns, tls, connect),
                            expected,
                            "{timeout} {dns} {tls} {connect}"
                        );
                    }
                }
            }
        }
    }

    /// A TLS failure arrives as `io(Other, io(InvalidData, rustls::Error))`,
    /// and `io::Error::source()` skips the error it wraps.
    #[test]
    fn rustls_error_is_found_inside_nested_io_errors() {
        let tls = rustls::Error::InvalidMessage(rustls::InvalidMessage::InvalidContentType);
        let inner = io::Error::new(io::ErrorKind::InvalidData, tls);
        let outer = io::Error::other(inner);
        assert!(has_rustls_error(&outer));

        #[derive(Debug)]
        struct Wrapper(io::Error);
        impl fmt::Display for Wrapper {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("wrapper")
            }
        }
        impl StdError for Wrapper {
            fn source(&self) -> Option<&(dyn StdError + 'static)> {
                Some(&self.0)
            }
        }
        let tls = rustls::Error::General("handshake".to_owned());
        assert!(has_rustls_error(&Wrapper(io::Error::other(tls))));

        let refused = io::Error::new(io::ErrorKind::ConnectionRefused, "refused");
        assert!(!has_rustls_error(&Wrapper(refused)));
        assert!(!has_rustls_error(&io::Error::other("plain")));
    }

    #[test]
    fn display_never_includes_the_server_message() {
        let secret_text = "4915551234567@c.us not found";
        for status in [400, 401, 403, 404, 429, 463, 475, 500, 501] {
            let err = error(status, &format!(r#"{{"message":"{secret_text}"}}"#));
            assert_eq!(err.message(), Some(secret_text), "{status}");
            let shown = err.to_string();
            assert!(!shown.contains("4915551234567"), "{status}: {shown}");
        }
    }

    #[test]
    fn debug_never_includes_the_server_message() {
        let err = from_response(
            404,
            br#"{"message":"Cannot GET /api/default/chats/4915551234567%40c.us/messages"}"#,
            Some(TRACE_ID.to_owned()),
            None,
        );
        let debug = format!("{err:?}");
        assert!(!debug.contains("4915551234567"), "{debug}");
        assert!(debug.starts_with("NotFound"), "{debug}");
        assert!(debug.contains(TRACE_ID), "{debug}");
        assert!(debug.contains("chars"), "{debug}");
        let network = ApiError::Network {
            kind: NetworkKind::Tls,
            trace_id: None,
        };
        assert_eq!(
            format!("{network:?}"),
            "Network { kind: Tls, trace_id: None }"
        );
    }

    #[test]
    fn accessors_return_status_message_and_trace_id() {
        let err = from_response(
            503,
            br#"{"message":"busy"}"#,
            Some(TRACE_ID.to_owned()),
            None,
        );
        assert_eq!(err.status(), Some(503));
        assert_eq!(err.message(), Some("busy"));
        assert_eq!(err.trace_id(), Some(TRACE_ID));
        let network = ApiError::Network {
            kind: NetworkKind::Timeout,
            trace_id: None,
        };
        assert_eq!(
            (network.status(), network.message(), network.trace_id()),
            (None, None, None)
        );
        let cut_off = ApiError::Network {
            kind: NetworkKind::Other,
            trace_id: Some(TRACE_ID.to_owned()),
        };
        assert_eq!(
            (cut_off.status(), cut_off.message(), cut_off.trace_id()),
            (None, None, Some(TRACE_ID))
        );
        let decode = ApiError::Decode {
            status: 200,
            message: Some("data error at line 1, column 2".to_owned()),
            trace_id: Some(TRACE_ID.to_owned()),
        };
        assert_eq!(decode.status(), Some(200));
        assert_eq!(decode.trace_id(), Some(TRACE_ID));
    }

    #[test]
    fn json_error_description_keeps_only_category_and_position() {
        let err = serde_json::from_str::<u32>(r#""4915551234567""#).expect_err("not a number");
        let description = describe_json_error(&err);
        assert!(!description.contains("4915551234567"), "{description}");
        assert_eq!(description, "data error at line 1, column 15");
        // As a `Value`, so the parser reaches the end of the input (a `u32`
        // would fail on the `{` itself, as a data error).
        let err = serde_json::from_str::<serde_json::Value>("{").expect_err("truncated");
        assert_eq!(
            describe_json_error(&err),
            "unexpected end of input at line 1, column 1"
        );
    }

    #[test]
    fn redact_masks_marker_values_and_the_literal_key() {
        assert_eq!(
            redact(&format!("X-Api-Key: {KEY}"), Some(KEY)),
            "X-Api-Key: ***"
        );
        assert_eq!(
            redact(&format!("a {KEY} b {KEY}"), Some(KEY)),
            "a *** b ***"
        );
        assert_eq!(redact("x-api-key=abc&b=1", None), "x-api-key=***&b=1");
        assert_eq!(redact("nothing here", Some(KEY)), "nothing here");
        // An empty key never matches everything.
        assert_eq!(redact("text", Some("")), "text");
    }

    /// The header check accepts keys with a space or a quote, and scrub ends
    /// an `x-api-key` value at whitespace (query form) or at an unescaped
    /// quote (header form). Such a key must still be masked whole, not cut
    /// into a mask and a readable rest.
    #[test]
    fn redact_masks_a_key_that_scrub_would_cut_short() {
        let key = "alpha beta";
        assert_eq!(
            redact(&format!("x-api-key={key}"), Some(key)),
            "x-api-key=***"
        );
        let err = from_response(500, b"bad x-api-key=alpha beta here", None, Some(key));
        assert_eq!(err.message(), Some("bad x-api-key=*** here"));

        let key = r#"ab"cd"#;
        assert_eq!(
            redact(&format!("X-Api-Key: {key}"), Some(key)),
            "X-Api-Key: ***"
        );
        let body = r#"{"message":"got X-Api-Key: ab\"cd"}"#;
        let err = from_response(400, body.as_bytes(), None, Some(key));
        assert_eq!(err.message(), Some("got X-Api-Key: ***"));

        // A key that overlaps the marker still lets scrub find the value
        // after it, and is masked too.
        assert_eq!(
            redact("x-api-key=other-secret", Some("api")),
            "x-***-key=***"
        );
        assert_eq!(
            redact("abcx-api-key=other-secret", Some("abcx")),
            "***-api-key=***"
        );
    }

    /// `redact` runs on a whole error body, which has no size cap, inline on
    /// a Tokio worker. A server knows the key, so it can fill a 1 MiB body
    /// with markers and copies of the key: the work must grow with the body,
    /// not with copies times markers. Every second copy here overlaps a
    /// marker, so both paths are taken all along the body.
    #[test]
    fn redact_stays_linear_with_many_markers_and_key_copies() {
        const PAIRS: usize = 50_000;
        let text = "abcx-api-key=s1 abcx ".repeat(PAIRS);
        assert!(text.len() > 1 << 20, "{}", text.len());
        let started = std::time::Instant::now();
        let redacted = redact(&text, Some("abcx"));
        let elapsed = started.elapsed();
        assert_eq!(redacted, "***-api-key=*** *** ".repeat(PAIRS));
        // Linear takes milliseconds in a debug build, the one tests use;
        // copies times markers (about 4e9 checks) took ten seconds.
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "{elapsed:?} for {PAIRS} markers and {} copies",
            2 * PAIRS
        );
    }

    /// Text and keys built from pieces of the marker, so copies of the key
    /// often overlap markers, sit next to them or hold one.
    fn marker_pieces(len: std::ops::Range<usize>) -> impl Strategy<Value = String> {
        let pieces = vec![
            "x-api-key",
            "X-Api-Key",
            "x-",
            "api",
            "-key",
            "key",
            "=",
            ": ",
            " ",
            "a",
            "\"",
        ];
        prop::collection::vec(prop::sample::select(pieces), len).prop_map(|parts| parts.concat())
    }

    proptest! {
        /// The forward cursor in `redact` masks the same copies before the
        /// scrub as checking each copy against every marker.
        #[test]
        fn redact_masks_what_checking_every_marker_masks(
            text in marker_pieces(0..24),
            key in marker_pieces(1..4),
        ) {
            let markers = marker_spans(&text);
            let early = mask_copies(&text, &key, |copy| {
                !markers
                    .iter()
                    .any(|marker| copy.start < marker.end && marker.start < copy.end)
            });
            let expected = scrub(&early).replace(&key, REDACTED);
            prop_assert_eq!(redact(&text, Some(&key)), expected);
        }
    }
}
