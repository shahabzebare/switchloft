//! API key checks (P0-07, R3), what the second, session-scoped key reaches
//! (spec M1-14), and what it may do there (spec M2-01, R11).

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{
    FromRequest, FromRequestParts, Query, RawPathParams, Request, State as Shared,
};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};

use super::{Failure, json_object};
use crate::config::ScopedActions;
use crate::state::{Access, State};

/// The header WAHA reads the key from. Header names ignore case.
const KEY_HEADER: &str = "x-api-key";
/// The query param WAHA reads the key from. It must be lowercase.
pub(crate) const KEY_PARAM: &str = "x-api-key";
/// What every route calls the session: in its path, its query or its body.
const SESSION_PARAM: &str = "session";
/// What the deprecated session routes call it in their body.
const NAME_PARAM: &str = "name";

/// Guards `/api/*`: a request needs a key, in the `X-Api-Key` header or the
/// `x-api-key` query param, or it gets 401. The scoped key gets 403 on the
/// server-wide routes, for another session than its own, and for an action
/// it isn't allowed.
pub(crate) async fn require_key(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    let own = match access(&state, &request) {
        None => return unauthorized(),
        Some(Access::Full) => return next.run(request).await,
        Some(Access::Session(own)) => own,
    };
    if is_server_wide(request.uri().path()) {
        return forbidden();
    }
    match target(request).await {
        Ok((Some(session), ..)) if session != own => forbidden(),
        Ok((_, needed, _)) if !allows(state.scoped_actions, needed) => forbidden(),
        // Without a session, the route answers as it does to any key.
        Ok((.., request)) => next.run(request).await,
        Err(failure) => failure.into_response(),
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

/// The routes under `/api` that are about the whole server. The guard sees
/// the path without `/api`.
fn is_server_wide(path: &str) -> bool {
    matches!(
        path,
        "/sessions" | "/server/version" | "/server/environment"
    )
}

/// Whether a key with the actions `has` may do what `needs` names.
fn allows(has: ScopedActions, needs: ScopedActions) -> bool {
    (has.control || !needs.control) && (has.delete || !needs.delete)
}

/// The actions a request needs (research sessions §6.3). `path` comes
/// without `/api`. The deprecated routes that delete the session need
/// `delete` too.
fn needed_actions(method: &Method, path: &str, body: &Map<String, Value>) -> ScopedActions {
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    let (control, delete) = match (method.as_str(), segments.as_slice()) {
        ("POST", ["sessions", "start"]) => (true, false),
        ("POST", ["sessions", "stop"]) => (true, body.get("logout") == Some(&Value::Bool(true))),
        ("POST", ["sessions", "logout"]) => (true, true),
        ("DELETE", ["sessions", _]) => (false, true),
        ("POST", ["sessions", _, "start" | "stop" | "restart" | "logout"]) => (true, false),
        (_, [session, "auth", _, ..]) => (*session != "sessions", false),
        _ => (false, false),
    };
    ScopedActions { control, delete }
}

/// The session a request is about and the actions it needs. The session is
/// read where its route reads it: in the path, else in the query of a GET,
/// else in the JSON body. Gives the request back, with its body still to read.
async fn target(request: Request) -> Result<(Option<String>, ScopedActions, Request), Failure> {
    let (mut parts, body) = request.into_parts();
    // An error means no route matched, or a segment isn't UTF-8.
    let params = RawPathParams::from_request_parts(&mut parts, &()).await;
    let in_path = params.ok().and_then(|params| {
        params
            .iter()
            .find_map(|(name, value)| (name == SESSION_PARAM).then(|| value.to_owned()))
    });
    if in_path.is_some() || parts.method == Method::GET {
        let session = in_path.or_else(|| query_param(&parts.uri, SESSION_PARAM));
        let needed = needed_actions(&parts.method, parts.uri.path(), &Map::new());
        return Ok((session, needed, Request::from_parts(parts, body)));
    }
    let body = Bytes::from_request(Request::from_parts(parts.clone(), body), &())
        .await
        .map_err(|rejection| Failure::new(rejection.status(), rejection.body_text()))?;
    let json = json_object(&body).ok().unwrap_or_default();
    let param = match parts.uri.path() {
        "/sessions/start" | "/sessions/stop" | "/sessions/logout" => NAME_PARAM,
        _ => SESSION_PARAM,
    };
    let session = json.get(param).and_then(Value::as_str).map(str::to_owned);
    let needed = needed_actions(&parts.method, parts.uri.path(), &json);
    let request = Request::from_parts(parts, Body::from(body));
    Ok((session, needed, request))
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
    query_param(uri, KEY_PARAM)
}

/// The first query param called `wanted`, decoded.
fn query_param(uri: &Uri, wanted: &str) -> Option<String> {
    let Query(pairs) = Query::<Vec<(String, String)>>::try_from_uri(uri).ok()?;
    pairs
        .into_iter()
        .find_map(|(name, value)| (name == wanted).then_some(value))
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
}
