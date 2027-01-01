//! Fault injection (spec M3-02, R8): answer the next N calls on a route with a
//! status, hold them for a while, or hold them until several have arrived. An
//! error can be limited to one method and carry its own body (spec M2-01,
//! R10).
//!
//! The layer sits at the top of the router, inside the request log, so it
//! also covers routes the mock doesn't implement (a 501 there tells a client
//! the action is unsupported, as #33 learns at run time). It never touches
//! the control routes, and on `/api/*` and `/ws` it acts only on calls with a key
//! the mock knows, so a 401 never uses a fault up. Held calls give up with a
//! 503 when the mock stops, so shutdown never waits for them.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::Json;
use axum::extract::{Request, State as Shared};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use tokio::sync::{Barrier, watch};

use crate::MockError;
use crate::state::State;

/// The W3C trace context header WAHA answers with.
const TRACEPARENT: &str = "traceparent";

/// What to do to the next calls on a route. Build one with
/// [`Fault::status`], [`Fault::delay`] or [`Fault::barrier`], then pass it
/// to [`crate::MockHandle::fault`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    kind: FaultKind,
    times: u32,
    method: Option<String>,
    body: Option<Value>,
    traceparent: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FaultKind {
    Status(u16),
    Delay(Duration),
    Barrier(usize),
}

impl Fault {
    fn new(kind: FaultKind, times: u32) -> Self {
        Self {
            kind,
            times,
            method: None,
            body: None,
            traceparent: None,
        }
    }

    /// Answer with this status (400 to 599) and WAHA's error body, without
    /// running the route. Applies to the next call; see [`Fault::times`]. The
    /// message of a 463 or 475 is the one research gives for a reach-out
    /// timelock or message capping: `server returned error 463`.
    pub fn status(code: u16) -> Self {
        Self::new(FaultKind::Status(code), 1)
    }

    /// Hold the next call for this long (real time), then run the route as
    /// usual.
    pub fn delay(by: Duration) -> Self {
        Self::new(FaultKind::Delay(by), 1)
    }

    /// Hold each of the next `calls` calls until all of them have arrived,
    /// then let them through together. A test can prove that a client sends
    /// requests in parallel: a client that waits for one answer before the
    /// next request never gets one. A call whose client gives up while held
    /// still counts as arrived. With [`Fault::times`], the count must be a
    /// multiple of `calls`, so every group fills.
    pub fn barrier(calls: usize) -> Self {
        Self::new(
            FaultKind::Barrier(calls),
            u32::try_from(calls).unwrap_or(u32::MAX),
        )
    }

    /// Applies to the next `n` calls instead (at least 1; for a barrier, a
    /// multiple of its size).
    #[must_use]
    pub fn times(mut self, n: u32) -> Self {
        self.times = n;
        self
    }

    /// Applies to calls with this method only, such as `POST` (in any case).
    /// Without it, a fault applies whatever the method.
    #[must_use]
    pub fn method(mut self, method: &str) -> Self {
        self.method = Some(method.to_ascii_uppercase());
        self
    }

    /// Answers with this JSON instead of WAHA's error body. Only a
    /// [`Fault::status`] has an answer to replace.
    #[must_use]
    pub fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    /// Answers with this `traceparent` header too, as WAHA does since
    /// 2026.8.2 (spec M5-05, AC3). Only a [`Fault::status`] has an answer
    /// to carry it.
    #[must_use]
    pub fn traceparent(mut self, value: &str) -> Self {
        self.traceparent = Some(value.to_owned());
        self
    }

    /// Checks the fault's own values; the route is checked separately.
    fn validate(&self) -> Result<(), String> {
        if self.times == 0 {
            return Err("a fault must apply to at least 1 call".to_owned());
        }
        if self.body.is_some() && !matches!(self.kind, FaultKind::Status(_)) {
            return Err("only a status has a body".to_owned());
        }
        if let Some(value) = &self.traceparent {
            if !matches!(self.kind, FaultKind::Status(_)) {
                return Err("only a status has a traceparent".to_owned());
            }
            if HeaderValue::from_str(value).is_err() {
                return Err(format!("{value:?} can't be a header value"));
            }
        }
        match self.kind {
            FaultKind::Status(code) if !(400..=599).contains(&code) => {
                Err(format!("status {code} is not between 400 and 599"))
            }
            FaultKind::Barrier(0) => Err("a barrier needs at least 1 call".to_owned()),
            // A group that can't fill would hold its calls until they time out.
            FaultKind::Barrier(calls)
                if usize::try_from(self.times).is_ok_and(|times| times % calls != 0) =>
            {
                Err(format!(
                    "{} calls don't fill barriers of {calls}: give a multiple of {calls}",
                    self.times
                ))
            }
            _ => Ok(()),
        }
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
    /// Literal segments may be percent-encoded or not. A pattern holding `?`
    /// or `#` is rejected: it is matched against the path alone, so it could
    /// never fire.
    pub(crate) fn parse(pattern: &str) -> Result<Self, String> {
        let Some(rest) = pattern.strip_prefix('/') else {
            return Err(format!("route {pattern:?} must start with /"));
        };
        if rest.contains(['?', '#']) {
            return Err(format!(
                "route {pattern:?} must be a path alone, without ? or #"
            ));
        }
        let raw: Vec<&str> = rest.split('/').collect();
        let mut segments = Vec::with_capacity(raw.len());
        for (index, segment) in raw.iter().enumerate() {
            let parsed = if let Some(inner) = segment
                .strip_prefix('{')
                .and_then(|inner| inner.strip_suffix('}'))
            {
                if let Some(name) = inner.strip_prefix('*') {
                    if index + 1 != raw.len() {
                        return Err(format!("{segment} must be the last segment"));
                    }
                    check_name(name)?;
                    Segment::CatchAll
                } else {
                    check_name(inner)?;
                    Segment::Param
                }
            } else if segment.contains(['{', '}']) {
                return Err(format!("{segment:?}: a parameter must be a whole segment"));
            } else {
                Segment::Literal(crate::percent::decode(segment))
            };
            segments.push(parsed);
        }
        Ok(Self { segments })
    }

    /// Whether a raw request path matches. Segments are compared after
    /// percent-decoding, so `%40` matches `@`.
    pub(crate) fn matches(&self, path: &str) -> bool {
        let Some(rest) = path.strip_prefix('/') else {
            return false;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        for (index, segment) in self.segments.iter().enumerate() {
            match segment {
                // The rest of the path, which must not be empty.
                Segment::CatchAll => {
                    return parts
                        .get(index..)
                        .is_some_and(|rest| !rest.join("/").is_empty());
                }
                Segment::Param => {
                    if parts.get(index).is_none_or(|part| part.is_empty()) {
                        return false;
                    }
                }
                Segment::Literal(literal) => {
                    if parts
                        .get(index)
                        .is_none_or(|part| crate::percent::decode(part) != *literal)
                    {
                        return false;
                    }
                }
            }
        }
        parts.len() == self.segments.len()
    }
}

fn check_name(name: &str) -> Result<(), String> {
    if name.is_empty() || name.contains(['{', '}', '*', '/']) {
        Err(format!("{name:?} is not a parameter name"))
    } else {
        Ok(())
    }
}

/// What a matching call gets.
#[derive(Clone)]
pub(crate) enum Action {
    /// This status, with this body or WAHA's error body, and this
    /// `traceparent` header when there is one.
    Status(StatusCode, Option<Value>, Option<HeaderValue>),
    Delay(Duration),
    Barrier(Arc<Barrier>),
}

struct Active {
    pattern: RoutePattern,
    /// `None` means any.
    method: Option<Method>,
    action: Action,
    remaining: u32,
}

/// The faults waiting for calls, oldest first.
pub(crate) struct FaultTable {
    active: Mutex<Vec<Active>>,
}

impl FaultTable {
    pub(crate) fn new() -> Self {
        Self {
            active: Mutex::new(Vec::new()),
        }
    }

    /// Adds a fault after checking it.
    pub(crate) fn add(&self, route_pattern: &str, fault: &Fault) -> Result<(), MockError> {
        let pattern = RoutePattern::parse(route_pattern).map_err(MockError::InvalidFault)?;
        fault.validate().map_err(MockError::InvalidFault)?;
        let method = fault
            .method
            .as_deref()
            .map(|method| {
                Method::from_bytes(method.as_bytes())
                    .map_err(|_| MockError::InvalidFault(format!("method {method:?}")))
            })
            .transpose()?;
        let action = match fault.kind {
            FaultKind::Status(code) => Action::Status(
                StatusCode::from_u16(code)
                    .map_err(|_| MockError::InvalidFault(format!("status {code}")))?,
                fault.body.clone(),
                fault
                    .traceparent
                    .as_deref()
                    .map(HeaderValue::from_str)
                    .transpose()
                    .map_err(|_| MockError::InvalidFault("traceparent".to_owned()))?,
            ),
            FaultKind::Delay(by) => Action::Delay(by),
            FaultKind::Barrier(calls) => Action::Barrier(Arc::new(Barrier::new(calls))),
        };
        self.active
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Active {
                pattern,
                method,
                action,
                remaining: fault.times,
            });
        Ok(())
    }

    /// Uses up one call of the oldest fault matching `method` and `path`.
    pub(crate) fn take(&self, method: &Method, path: &str) -> Option<Action> {
        let mut active = self.active.lock().unwrap_or_else(PoisonError::into_inner);
        let index = active.iter().position(|fault| {
            fault.method.as_ref().is_none_or(|wanted| wanted == method)
                && fault.pattern.matches(path)
        })?;
        let fault = &mut active[index];
        let action = fault.action.clone();
        fault.remaining = fault.remaining.saturating_sub(1);
        if fault.remaining == 0 {
            active.remove(index);
        }
        Some(action)
    }
}

/// The fault layer; see the module docs.
pub(crate) async fn inject(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    let control = crate::routes::control_route(path).is_some();
    // A call that gets a 401 never uses a fault up; one with the scoped key
    // can. `/api/*` takes the key in the header or the query, `/ws` only in
    // the query.
    let unauthorized = if path == "/api" || path.starts_with("/api/") {
        crate::routes::access(&state, &request).is_none()
    } else if path == "/ws" {
        crate::routes::query_key(request.uri())
            .and_then(|key| state.access(&key))
            .is_none()
    } else {
        false
    };
    if control || unauthorized {
        return next.run(request).await;
    }
    let Some(action) = state.faults.take(request.method(), path) else {
        return next.run(request).await;
    };
    let held = match action {
        Action::Status(status, body, traceparent) => {
            let mut response = match body {
                Some(body) => (status, Json(body)).into_response(),
                None => crate::routes::error(status, &message(status)),
            };
            if let Some(value) = traceparent {
                response.headers_mut().insert(TRACEPARENT, value);
            }
            return response;
        }
        Action::Delay(by) => hold(tokio::time::sleep(by), state.stop_signal()).await,
        Action::Barrier(barrier) => {
            let wait = async move {
                barrier.wait().await;
            };
            hold(wait, state.stop_signal()).await
        }
    };
    match held {
        Ok(()) => next.run(request).await,
        Err(Stopped) => {
            crate::routes::error(StatusCode::SERVICE_UNAVAILABLE, "Server is shutting down")
        }
    }
}

/// The message of an injected status.
fn message(status: StatusCode) -> String {
    match status.as_u16() {
        // Research sending §8.
        code @ (463 | 475) => format!("server returned error {code}"),
        _ => status
            .canonical_reason()
            .unwrap_or("Injected fault")
            .to_owned(),
    }
}

/// A held call was let go because the mock is stopping.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Stopped;

/// Waits for `until`, unless the mock stops first.
pub(crate) async fn hold(
    until: impl Future<Output = ()>,
    mut stop: watch::Receiver<bool>,
) -> Result<(), Stopped> {
    tokio::select! {
        () = until => Ok(()),
        // The async block drops the watch `Ref` (not `Send`) right away.
        () = async { let _ = stop.wait_for(|stopping| *stopping).await; } => Err(Stopped),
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
            "/api/sessions?all=true",
            "/api/sessions#top",
        ] {
            assert!(RoutePattern::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn a_held_call_is_let_go_when_the_mock_stops() {
        let (stop, stopping) = watch::channel(false);
        let barrier = Arc::new(Barrier::new(2));
        let held = tokio::spawn(hold(
            async move {
                barrier.wait().await;
            },
            stopping,
        ));
        stop.send_replace(true);
        assert_eq!(held.await.expect("the task ran"), Err(Stopped));
    }

    #[tokio::test]
    async fn a_released_call_goes_on() {
        let (_stop, stopping) = watch::channel(false);
        assert_eq!(hold(async {}, stopping).await, Ok(()));
    }

    #[test]
    fn faults_are_used_up_oldest_first() {
        let table = FaultTable::new();
        table
            .add("/a", &Fault::status(500).times(2))
            .expect("valid");
        table.add("/{x}", &Fault::status(404)).expect("valid");
        let status = |action: Option<Action>| match action {
            Some(Action::Status(status, ..)) => Some(status.as_u16()),
            _ => None,
        };
        let take = || status(table.take(&Method::GET, "/a"));
        assert_eq!(take(), Some(500));
        assert_eq!(take(), Some(500));
        assert_eq!(take(), Some(404));
        assert_eq!(take(), None);
    }

    #[test]
    fn fault_builders_set_kind_and_count() {
        assert_eq!(Fault::status(501).times, 1);
        assert_eq!(Fault::status(410).times(3).times, 3);
        assert_eq!(Fault::barrier(10).times, 10);
    }

    #[test]
    fn a_barrier_count_must_be_whole_groups() {
        assert!(Fault::barrier(10).validate().is_ok());
        assert!(Fault::barrier(2).times(4).validate().is_ok());
        assert!(Fault::barrier(10).times(5).validate().is_err());
        assert!(Fault::barrier(3).times(4).validate().is_err());
        assert!(Fault::barrier(0).validate().is_err());
    }
}
