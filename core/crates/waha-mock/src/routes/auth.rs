//! API key checks (P0-07, R3), and what the second, session-scoped key
//! reaches (spec M1-14).

use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{
    FromRequest, FromRequestParts, Query, RawPathParams, Request, State as Shared,
};
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::{Failure, json_object};
use crate::state::{Access, State};

/// The header WAHA reads the key from. Header names ignore case.
const KEY_HEADER: &str = "x-api-key";
/// The query param WAHA reads the key from. It must be lowercase.
pub(crate) const KEY_PARAM: &str = "x-api-key";
/// What every route calls the session: in its path, its query or its body.
const SESSION_PARAM: &str = "session";

/// Guards `/api/*`: a request needs a key, in the `X-Api-Key` header or the
/// `x-api-key` query param, or it gets 401. The scoped key gets 403 on the
/// server-wide routes and for another session than its own.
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
    match named_session(request).await {
        Ok((Some(session), _)) if session != own => forbidden(),
        // Without a session, the route answers as it does to any key.
        Ok((_, request)) => next.run(request).await,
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
    matches!(path, "/sessions" | "/server/version")
}

/// The session a request is about, read where its route reads it: in the
/// path, else in the query of a GET, else in the JSON body. Gives the request
/// back, with its body still to read.
async fn named_session(request: Request) -> Result<(Option<String>, Request), Failure> {
    let (mut parts, body) = request.into_parts();
    // An error means no route matched, or a segment isn't UTF-8.
    let params = RawPathParams::from_request_parts(&mut parts, &()).await;
    let in_path = params.ok().and_then(|params| {
        params
            .iter()
            .find_map(|(name, value)| (name == SESSION_PARAM).then(|| value.to_owned()))
    });
    if in_path.is_some() {
        return Ok((in_path, Request::from_parts(parts, body)));
    }
    if parts.method == Method::GET {
        let in_query = query_param(&parts.uri, SESSION_PARAM);
        return Ok((in_query, Request::from_parts(parts, body)));
    }
    let body = Bytes::from_request(Request::from_parts(parts.clone(), body), &())
        .await
        .map_err(|rejection| Failure::new(rejection.status(), rejection.body_text()))?;
    let in_body = json_object(&body)
        .ok()
        .and_then(|body| Some(body.get(SESSION_PARAM)?.as_str()?.to_owned()));
    Ok((in_body, Request::from_parts(parts, Body::from(body))))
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
