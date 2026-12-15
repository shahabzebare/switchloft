//! The request log (spec M3-02, R7): one record per request, with its JSON
//! body (spec M2-01, R12), the key masked everywhere and real-clock times for
//! concurrency checks.
//!
//! The layer sits outside every other layer except the stderr logger, so a
//! held or faulted call is logged with its real duration, and a 401 is logged
//! too. A call whose client goes away before the answer (say, a timeout
//! while a fault holds it) is logged without a status when the mock notices.
//! Requests to the control routes, except `/_mock/redirect`, are the test
//! talking to the mock and aren't logged.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::body::{Body, Bytes, to_bytes};
use axum::extract::{Query, Request, State as Shared};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use crate::log::{mask_keys, mask_path};
use crate::routes::{Failure, KEY_PARAM};
use crate::state::State;

/// How many records the log keeps; older ones are dropped first.
const CAPACITY: usize = 10_000;

/// Whether `path` is a control route that isn't logged: all but `redirect`,
/// which stands in for a server.
fn is_unlogged(path: &str) -> bool {
    crate::routes::control_route(path).is_some_and(|route| !route.starts_with("redirect/"))
}

/// One request the mock received: answered, or abandoned by its client
/// (`status` is then `None`). Key values are never stored: the
/// `x-api-key` query value (any case) is `***`, any other copy of the key in
/// the path, the query or the body is masked, and header values are not kept
/// at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRecord {
    /// `GET`, `POST`, …
    pub method: String,
    /// The raw path, as sent (`%40` stays encoded), with the key masked: a
    /// segment that holds the key, even percent-encoded, becomes `***` as a
    /// whole. A very short key, such as `k`, masks every segment that merely
    /// contains it (`/api/***`), so tests should use a key no segment holds.
    pub path: String,
    /// The decoded query parameters, in order, with the key masked.
    pub query: Vec<(String, String)>,
    /// The JSON body, with the key masked, or `None` if the request had no
    /// body or one that isn't JSON. The body of a GET isn't looked at.
    pub body: Option<Value>,
    /// Whether the request carried an `X-Api-Key` header or an `x-api-key`
    /// query param (any case), whatever its value.
    pub key_present: bool,
    /// The HTTP status of the answer, or `None` if the client went away
    /// before the mock answered (for example a client timeout while a fault
    /// held the call).
    pub status: Option<u16>,
    /// When the mock received the request, since the mock started (real clock).
    pub started: Duration,
    /// When the answer was ready, or when the mock noticed the client was
    /// gone, since the mock started (real clock).
    pub ended: Duration,
}

impl RequestRecord {
    /// The record as `/_mock/requests` shows it: camelCase fields, the query
    /// as `[name, value]` pairs, `body` only if there is one, a null status
    /// for an abandoned call, and times in microseconds.
    pub(crate) fn to_json(&self) -> Value {
        let micros = |at: Duration| u64::try_from(at.as_micros()).unwrap_or(u64::MAX);
        let mut record = json!({
            "method": self.method,
            "path": self.path,
            "query": self.query,
            "keyPresent": self.key_present,
            "status": self.status,
            "startedUs": micros(self.started),
            "endedUs": micros(self.ended),
        });
        if let Some(body) = &self.body {
            record["body"] = body.clone();
        }
        record
    }

    /// Whether the raw path, or its decoded form, starts with `prefix`.
    fn path_starts_with(&self, prefix: &str) -> bool {
        self.path.starts_with(prefix) || crate::percent::decode(&self.path).starts_with(prefix)
    }
}

/// The records, newest last, and the moment times count from.
pub(crate) struct RequestLog {
    origin: Instant,
    records: Mutex<VecDeque<RequestRecord>>,
}

impl RequestLog {
    pub(crate) fn new() -> Self {
        Self {
            origin: Instant::now(),
            records: Mutex::new(VecDeque::new()),
        }
    }

    fn since_origin(&self) -> Duration {
        self.origin.elapsed()
    }

    fn push(&self, record: RequestRecord) {
        let mut records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        if records.len() == CAPACITY {
            records.pop_front();
        }
        records.push_back(record);
    }

    /// Every record, by start time.
    pub(crate) fn records(&self) -> Vec<RequestRecord> {
        let mut records: Vec<RequestRecord> = self
            .records
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect();
        records.sort_by_key(|record| record.started);
        records
    }

    /// See [`crate::MockHandle::max_in_flight`].
    pub(crate) fn max_in_flight(&self, path_prefix: &str) -> usize {
        let records = self.records.lock().unwrap_or_else(PoisonError::into_inner);
        max_overlap(
            records
                .iter()
                .filter(|record| record.path_starts_with(path_prefix)),
        )
    }
}

/// Records each request once it has an answer, or once its client has gone.
pub(crate) async fn record(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    if is_unlogged(request.uri().path()) {
        return next.run(request).await;
    }
    let started = state.requests.since_origin();
    let (path, query) = masked_target(request.uri(), &state.keys);
    let key_present = request.headers().contains_key(KEY_PARAM)
        || query_names(request.uri())
            .iter()
            .any(|name| name.eq_ignore_ascii_case(KEY_PARAM));
    let mut pending = Pending {
        state: Arc::clone(&state),
        record: Some(RequestRecord {
            method: request.method().to_string(),
            path,
            query,
            body: None,
            key_present,
            status: None,
            started,
            ended: started,
        }),
    };
    // When the client goes away, hyper drops this future in one of the awaits
    // below, and `pending` logs the call without a status.
    let response = match with_body_read(request).await {
        Ok((request, body)) => {
            if let Some(record) = &mut pending.record {
                record.body = logged_body(&body, &state.keys);
            }
            next.run(request).await
        }
        Err(failure) => failure.into_response(),
    };
    pending.finish(Some(response.status().as_u16()));
    response
}

/// Reads the body of a request that can have one and gives the request back,
/// with its body still to read. A body that breaks off is a 400.
async fn with_body_read(request: Request) -> Result<(Request, Bytes), Failure> {
    if matches!(*request.method(), Method::GET | Method::HEAD) {
        return Ok((request, Bytes::new()));
    }
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, usize::MAX)
        .await
        .map_err(|error| Failure::new(StatusCode::BAD_REQUEST, error.to_string()))?;
    let request = Request::from_parts(parts, Body::from(body.clone()));
    Ok((request, body))
}

/// A body as the log stores it: JSON with every key masked, or `None`.
fn logged_body(body: &Bytes, keys: &[impl AsRef<str>]) -> Option<Value> {
    let mut body = serde_json::from_slice(body).ok()?;
    mask_json(&mut body, keys);
    Some(body)
}

/// Masks every key in the strings of `value`, the names of its fields too.
fn mask_json(value: &mut Value, keys: &[impl AsRef<str>]) {
    match value {
        Value::String(text) => *text = mask_keys(text, keys),
        Value::Array(items) => items.iter_mut().for_each(|item| mask_json(item, keys)),
        Value::Object(fields) => {
            *fields = std::mem::take(fields)
                .into_iter()
                .map(|(name, mut value)| {
                    mask_json(&mut value, keys);
                    (mask_keys(&name, keys), value)
                })
                .collect();
        }
        Value::Null | Value::Bool(_) | Value::Number(_) => {}
    }
}

/// A call not yet logged. Dropping it unfinished logs it without a status.
struct Pending {
    state: Arc<State>,
    record: Option<RequestRecord>,
}

impl Pending {
    /// Logs the call once, ending now.
    fn finish(&mut self, status: Option<u16>) {
        if let Some(mut record) = self.record.take() {
            record.status = status;
            record.ended = self.state.requests.since_origin();
            self.state.requests.push(record);
        }
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        self.finish(None);
    }
}

fn decoded_query(uri: &Uri) -> Vec<(String, String)> {
    if uri.query().is_none_or(str::is_empty) {
        return Vec::new();
    }
    Query::<Vec<(String, String)>>::try_from_uri(uri)
        .map(|Query(pairs)| pairs)
        .unwrap_or_default()
}

fn query_names(uri: &Uri) -> Vec<String> {
    decoded_query(uri)
        .into_iter()
        .map(|(name, _)| name)
        .collect()
}

/// The path and query of `uri` as the log stores them, with every key masked.
/// A query that can't be parsed is stored as empty rather than risk keeping
/// a key.
pub(crate) fn masked_target(
    uri: &Uri,
    keys: &[impl AsRef<str>],
) -> (String, Vec<(String, String)>) {
    let path = mask_path(uri.path(), keys);
    let query = decoded_query(uri)
        .into_iter()
        .map(|(name, value)| {
            let value = if name.eq_ignore_ascii_case(KEY_PARAM) {
                "***".to_owned()
            } else {
                mask_keys(&value, keys)
            };
            (mask_keys(&name, keys), value)
        })
        .collect();
    (path, query)
}

/// The largest number of records whose `[started, ended]` intervals overlap
/// at one moment. Intervals that only touch don't overlap. A record that
/// ended as it started lasts 1 ns, so its end can't come before its start.
pub(crate) fn max_overlap<'a>(records: impl Iterator<Item = &'a RequestRecord>) -> usize {
    const INSTANT: Duration = Duration::from_nanos(1);
    // (time, +1 for a start / -1 for an end); at equal times ends go first.
    let mut edges: Vec<(Duration, i8)> = records
        .flat_map(|record| {
            let ended = record.ended.max(record.started + INSTANT);
            [(record.started, 1), (ended, -1)]
        })
        .collect();
    edges.sort_unstable();
    let (mut now, mut most) = (0_usize, 0_usize);
    for (_, edge) in edges {
        if edge > 0 {
            now += 1;
            most = most.max(now);
        } else {
            now = now.saturating_sub(1);
        }
    }
    most
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(started_ms: u64, ended_ms: u64) -> RequestRecord {
        RequestRecord {
            method: "GET".to_owned(),
            path: "/api/sessions".to_owned(),
            query: Vec::new(),
            body: None,
            key_present: true,
            status: Some(200),
            started: Duration::from_millis(started_ms),
            ended: Duration::from_millis(ended_ms),
        }
    }

    #[test]
    fn max_in_flight_counts_overlaps_but_not_touching_intervals() {
        let records = [record(0, 10), record(5, 15), record(6, 7), record(15, 20)];
        assert_eq!(max_overlap(records.iter()), 3);
        let touching = [record(0, 10), record(10, 20), record(20, 30)];
        assert_eq!(max_overlap(touching.iter()), 1);
        assert_eq!(max_overlap([].iter()), 0);
    }

    #[test]
    fn a_zero_length_record_counts_once_and_skews_nothing() {
        let before = [record(5, 5), record(10, 20), record(15, 25)];
        assert_eq!(max_overlap(before.iter()), 2);
        let inside = [record(0, 10), record(5, 5)];
        assert_eq!(max_overlap(inside.iter()), 2, "an instant inside a call");
    }

    fn uri(text: &str) -> Uri {
        text.parse().expect("a URI")
    }

    #[test]
    fn recorded_query_masks_the_key_everywhere() {
        let (path, query) = masked_target(
            &uri("/api/the%2Dkey/x?X-API-KEY=wrong&apiKey=the-key&next=the%2Dkey&limit=5&a+b=c+d"),
            &["the-key"],
        );
        assert_eq!(path, "/api/***/x");
        assert_eq!(
            query,
            [
                ("X-API-KEY", "***"),
                ("apiKey", "***"),
                ("next", "***"),
                ("limit", "5"),
                ("a b", "c d"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
        );
    }

    #[test]
    fn the_raw_path_is_kept() {
        let (path, query) = masked_target(&uri("/api/default/chats/1%40c.us/messages"), &["k"]);
        assert_eq!(path, "/api/default/chats/1%40c.us/messages");
        assert!(query.is_empty());
    }

    #[test]
    fn a_logged_body_masks_the_key_at_any_depth() {
        let body = json!({ "a": ["the-key", { "x-the-key": "1" }], "b": 7, "c": null });
        assert_eq!(
            logged_body(&Bytes::from(body.to_string()), &["the-key"]),
            Some(json!({ "a": ["***", { "x-***": "1" }], "b": 7, "c": null }))
        );
        for other in ["", "not JSON"] {
            let body = Bytes::from_static(other.as_bytes());
            assert_eq!(logged_body(&body, &["the-key"]), None, "{other:?}");
        }
    }

    #[test]
    fn json_uses_camel_case_and_microseconds() {
        let mut one = record(1, 3);
        one.query = vec![("limit".to_owned(), "5".to_owned())];
        assert_eq!(
            one.to_json(),
            json!({
                "method": "GET",
                "path": "/api/sessions",
                "query": [["limit", "5"]],
                "keyPresent": true,
                "status": 200,
                "startedUs": 1000,
                "endedUs": 3000,
            })
        );
    }
}
