//! API key checks (P0-07, R3), and what the second, session-scoped key
//! reaches (spec M1-14).

use std::sync::Arc;

use axum::extract::{Query, Request, State as Shared};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;

use crate::state::{Access, State};

/// The header WAHA reads the key from. Header names ignore case.
const KEY_HEADER: &str = "x-api-key";
/// The query param WAHA reads the key from. It must be lowercase.
pub(crate) const KEY_PARAM: &str = "x-api-key";

/// Guards `/api/*`: a request needs a key, in the `X-Api-Key` header or the
/// `x-api-key` query param, or it gets 401. The scoped key gets 403 on
/// everything that isn't under its own session.
pub(crate) async fn require_key(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    match access(&state, &request) {
        None => unauthorized(),
        Some(Access::Session(own))
            if path_session(request.uri().path()).as_deref() != Some(own) =>
        {
            forbidden()
        }
        Some(Access::Full | Access::Session(_)) => next.run(request).await,
    }
}

/// Guards `/_mock/*`: only the first key controls the mock, anything else
/// gets 401.
pub(crate) async fn require_full_key(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    if access(&state, &request) == Some(Access::Full) {
        next.run(request).await
    } else {
        unauthorized()
    }
}

/// What the request's key reaches, read from the header or the query param.
/// `None` without a key the mock knows.
pub(crate) fn access<'s>(state: &'s State, request: &Request) -> Option<Access<'s>> {
    let in_query = query_key(request.uri());
    [header_key(request.headers()), in_query.as_deref()]
        .into_iter()
        .flatten()
        .find_map(|key| state.access(key))
}

/// The session a path under `/api` names, decoded: `/sessions/{name}/…` or
/// `/{session}/…`. `None` for `/sessions` and other one-segment paths. The
/// first segment of a server-wide route, such as `/server/version`, reads as
/// a session too, which is never the scoped key's own.
fn path_session(path: &str) -> Option<String> {
    let mut segments = path.trim_start_matches('/').split('/');
    let first = segments.next()?;
    let second = segments.next()?;
    let name = if first == "sessions" { second } else { first };
    Some(crate::percent::decode(name))
}

pub(crate) fn unauthorized() -> Response {
    super::error(StatusCode::UNAUTHORIZED, "Unauthorized")
}

pub(crate) fn forbidden() -> Response {
    super::error(StatusCode::FORBIDDEN, "Forbidden")
}

fn header_key(headers: &HeaderMap) -> Option<&str> {
    headers.get(KEY_HEADER)?.to_str().ok()
}

/// The `x-api-key` query param, decoded. Only the lowercase name counts.
pub(crate) fn query_key(uri: &Uri) -> Option<String> {
    let Query(pairs) = Query::<Vec<(String, String)>>::try_from_uri(uri).ok()?;
    pairs
        .into_iter()
        .find_map(|(name, value)| (name == KEY_PARAM).then_some(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uri(text: &str) -> Uri {
        text.parse().expect("a URI")
    }

    #[test]
    fn the_query_key_is_decoded_and_case_sensitive() {
        assert_eq!(
            query_key(&uri("/a?x-api-key=k%2B1")).as_deref(),
            Some("k+1")
        );
        assert_eq!(query_key(&uri("/a?X-Api-Key=k")), None);
        assert_eq!(query_key(&uri("/a")), None);
    }

    /// The paths the guard sees: `/api` is already stripped.
    #[test]
    fn the_session_is_read_from_both_path_shapes() {
        let session = |path: &str| path_session(path);
        assert_eq!(session("/sessions/sales").as_deref(), Some("sales"));
        assert_eq!(session("/sessions/sales/me").as_deref(), Some("sales"));
        assert_eq!(session("/sales/chats/overview").as_deref(), Some("sales"));
        assert_eq!(session("/sessions/my%20one").as_deref(), Some("my one"));
        assert_eq!(session("/sessions"), None);
        assert_eq!(session("/sendSeen"), None);
        assert_eq!(session("/server/version").as_deref(), Some("server"));
    }
}
