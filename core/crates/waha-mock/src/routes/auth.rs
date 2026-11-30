//! API key checks (R3).

use std::sync::Arc;

use axum::extract::{Query, Request, State as Shared};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::Response;

use crate::state::State;

/// The header WAHA reads the key from. Header names ignore case.
const KEY_HEADER: &str = "x-api-key";
/// The query param WAHA reads the key from. It must be lowercase.
pub(crate) const KEY_PARAM: &str = "x-api-key";

/// Lets a request through only with the right key, in the `X-Api-Key` header
/// or the `x-api-key` query param; otherwise answers 401.
pub(crate) async fn require_key(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    if has_valid_key(&request, &state.api_key) {
        next.run(request).await
    } else {
        unauthorized()
    }
}

/// Whether the request carries `api_key` in the header or the query param.
pub(crate) fn has_valid_key(request: &Request, api_key: &str) -> bool {
    header_key(request.headers()) == Some(api_key)
        || query_key(request.uri()).as_deref() == Some(api_key)
}

pub(crate) fn unauthorized() -> Response {
    super::error(StatusCode::UNAUTHORIZED, "Unauthorized")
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
}
