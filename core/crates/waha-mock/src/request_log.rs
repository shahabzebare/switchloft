//! The request log (spec M3-02, R7): one record per finished request, with
//! the key masked everywhere and real-clock times for concurrency checks.

use std::time::Duration;

use axum::http::Uri;
use serde_json::{Value, json};

/// One request the mock answered. Key values are never stored: the
/// `x-api-key` query value (any case) is `***`, any other copy of the key in
/// the path or query is masked, and header values are not kept at all.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRecord {
    /// `GET`, `POST`, …
    pub method: String,
    /// The raw path, as sent (`%40` stays encoded), with the key masked.
    pub path: String,
    /// The decoded query parameters, in order, with the key masked.
    pub query: Vec<(String, String)>,
    /// Whether the request carried an `X-Api-Key` header or an `x-api-key`
    /// query param, whatever its value.
    pub key_present: bool,
    /// The HTTP status of the answer.
    pub status: u16,
    /// When the mock received the request, since the mock started (real clock).
    pub started: Duration,
    /// When the answer was ready, since the mock started (real clock).
    pub ended: Duration,
}

impl RequestRecord {
    /// The record as `/_mock/requests` shows it: camelCase fields, the query
    /// as `[name, value]` pairs and times in microseconds.
    pub(crate) fn to_json(&self) -> Value {
        json!({})
    }
}

/// The path and query of `uri` as the log stores them.
pub(crate) fn masked_target(uri: &Uri, api_key: &str) -> (String, Vec<(String, String)>) {
    let _ = api_key;
    (uri.path().to_owned(), Vec::new())
}

/// The largest number of records whose `[started, ended]` intervals overlap
/// at one moment. Intervals that only touch don't overlap.
pub(crate) fn max_overlap<'a>(records: impl Iterator<Item = &'a RequestRecord>) -> usize {
    let _ = records;
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(started_ms: u64, ended_ms: u64) -> RequestRecord {
        RequestRecord {
            method: "GET".to_owned(),
            path: "/api/sessions".to_owned(),
            query: Vec::new(),
            key_present: true,
            status: 200,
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

    fn uri(text: &str) -> Uri {
        text.parse().expect("a URI")
    }

    #[test]
    fn recorded_query_masks_the_key_everywhere() {
        let (path, query) = masked_target(
            &uri("/api/the%2Dkey/x?X-API-KEY=wrong&apiKey=the-key&next=the%2Dkey&limit=5&a+b=c+d"),
            "the-key",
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
        let (path, query) = masked_target(&uri("/api/default/chats/1%40c.us/messages"), "k");
        assert_eq!(path, "/api/default/chats/1%40c.us/messages");
        assert!(query.is_empty());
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
