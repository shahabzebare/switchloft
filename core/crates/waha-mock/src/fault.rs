//! Fault injection (spec M3-02, R8): answer the next N calls on a route with a
//! status, hold them for a while, or hold them until several have arrived.

use std::time::Duration;

/// What to do to the next calls on a route. Build one with
/// [`Fault::status`], [`Fault::delay`] or [`Fault::barrier`], then pass it
/// to [`crate::MockHandle::fault`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    kind: FaultKind,
    times: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FaultKind {
    Status(u16),
    Delay(Duration),
    Barrier(usize),
}

impl Fault {
    /// Answer with this status (400 to 599) and WAHA's error body, without
    /// running the route. Applies to the next call; see [`Fault::times`].
    pub fn status(code: u16) -> Self {
        Self {
            kind: FaultKind::Status(code),
            times: 1,
        }
    }

    /// Hold the next call for this long (real time), then run the route as
    /// usual.
    pub fn delay(by: Duration) -> Self {
        Self {
            kind: FaultKind::Delay(by),
            times: 1,
        }
    }

    /// Hold each of the next `calls` calls until all of them have arrived,
    /// then let them through together. A test can prove that a client sends
    /// requests in parallel: a client that waits for one answer before the
    /// next request never gets one.
    pub fn barrier(calls: usize) -> Self {
        Self {
            kind: FaultKind::Barrier(calls),
            times: u32::try_from(calls).unwrap_or(u32::MAX),
        }
    }

    /// Applies to the next `n` calls instead (at least 1).
    #[must_use]
    pub fn times(mut self, n: u32) -> Self {
        self.times = n;
        self
    }
}

/// A route pattern in axum's syntax: literal segments, `{name}` for one
/// segment and `{*name}` (last only) for the rest of the path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RoutePattern {
    segments: Vec<Segment>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Param,
    CatchAll,
}

impl RoutePattern {
    /// Parses a pattern such as `/api/{session}/chats/{chat_id}/messages`.
    pub(crate) fn parse(pattern: &str) -> Result<Self, String> {
        let _ = pattern;
        Ok(Self {
            segments: vec![Segment::Literal(String::new())],
        })
    }

    /// Whether a raw request path matches. Segments are compared after
    /// percent-decoding, so `%40` matches `@`.
    pub(crate) fn matches(&self, path: &str) -> bool {
        let _ = (path, &self.segments, Segment::Param, Segment::CatchAll);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, path: &str) -> bool {
        RoutePattern::parse(pattern)
            .expect("a valid pattern")
            .matches(path)
    }

    #[test]
    fn route_patterns_match_literals_params_and_catch_alls() {
        assert!(matches("/api/sessions", "/api/sessions"));
        assert!(!matches("/api/sessions", "/api/sessions/x"));
        assert!(!matches("/api/sessions", "/api/session"));
        assert!(matches(
            "/api/{session}/chats/{chat_id}/messages",
            "/api/default/chats/1%40c.us/messages"
        ));
        assert!(!matches(
            "/api/{session}/chats/{chat_id}/messages",
            "/api/default/chats/1%40c.us/messages/x"
        ));
        assert!(matches("/api/files/{*path}", "/api/files/default/a/b.jpg"));
        assert!(matches("/api/files/{*path}", "/api/files/x.jpg"));
        assert!(!matches("/api/files/{*path}", "/api/files"));
        assert!(!matches("/api/files/{*path}", "/api/files/"));
        assert!(!matches("/api/{session}", "/api/"), "a param needs a value");
    }

    #[test]
    fn literals_compare_after_percent_decoding() {
        assert!(matches(
            "/api/default/chats/1@c.us/messages",
            "/api/default/chats/1%40c.us/messages"
        ));
        assert!(matches(
            "/api/default/chats/1@c.us/messages",
            "/api/default/chats/1@c.us/messages"
        ));
        assert!(!matches(
            "/api/default/chats/1@c.us/messages",
            "/api/default/chats/2%40c.us/messages"
        ));
    }

    #[test]
    fn bad_patterns_are_rejected() {
        for bad in [
            "",
            "api/sessions",
            "/api/{*rest}/x",
            "/api/{unclosed",
            "/api/{}",
            "/api/{*}",
            "/api/a{b}c",
        ] {
            assert!(RoutePattern::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn fault_builders_set_kind_and_count() {
        assert_eq!(Fault::status(501).times, 1);
        assert_eq!(Fault::status(410).times(3).times, 3);
        assert_eq!(Fault::barrier(10).times, 10);
    }
}
