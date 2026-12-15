//! Request logging that never shows an API key (R9).
//!
//! Each line is `METHOD /path?query -> STATUS`. Headers are never logged.
//! An `x-api-key` query param (any case) is replaced by `***`, and so is every
//! copy of the key in query names and values. A path segment holding the key,
//! even percent-encoded, becomes `***` as a whole. Control
//! characters are escaped, so one request is always one line. A very short key
//! also masks matching text that isn't the key; that only affects how the
//! mock's logs read.

use std::sync::Arc;

use axum::extract::{Query, Request, State as Shared};
use axum::http::Uri;
use axum::middleware::Next;
use axum::response::Response;

use crate::state::State;

/// Logs one line per request to the configured sink, if there is one.
pub(crate) async fn requests(
    Shared(state): Shared<Arc<State>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(sink) = state.log.clone() else {
        return next.run(request).await;
    };
    let method = request.method().clone();
    let target = redacted_target(request.uri(), &state.keys);
    let response = next.run(request).await;
    sink(&format!(
        "{method} {target} -> {}",
        response.status().as_u16()
    ));
    response
}

/// Replaces every copy of each key in `text` with `***`, in the given order.
pub(crate) fn mask_keys(text: &str, keys: &[impl AsRef<str>]) -> String {
    keys.iter()
        .map(AsRef::as_ref)
        .filter(|key| !key.is_empty())
        .fold(text.to_owned(), |text, key| text.replace(key, "***"))
}

/// The raw path with every key masked. A segment that holds a key, even
/// percent-encoded (`dev%2Dkey`), becomes `***` as a whole.
pub(crate) fn mask_path(path: &str, keys: &[impl AsRef<str>]) -> String {
    keys.iter().fold(path.to_owned(), |path, key| {
        mask_key_in_path(&path, key.as_ref())
    })
}

fn mask_key_in_path(path: &str, api_key: &str) -> String {
    if api_key.is_empty() {
        return path.to_owned();
    }
    let masked = path
        .split('/')
        .map(|segment| {
            if segment.contains(api_key) || crate::percent::decode(segment).contains(api_key) {
                "***"
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join("/");
    // A key with a `/` in it can span segments: mask the whole path then.
    if crate::percent::decode(&masked).contains(api_key) {
        "/***".to_owned()
    } else {
        masked
    }
}

/// The path and query, with every key masked. A query that can't be parsed is
/// left out entirely rather than risk printing a key.
pub(crate) fn redacted_target(uri: &Uri, keys: &[impl AsRef<str>]) -> String {
    // A key can hide anywhere, even in the path: mask every copy of it.
    let mask = |text: &str| mask_keys(text, keys);
    let path = mask_path(uri.path(), keys);
    if uri.query().is_none_or(str::is_empty) {
        return path;
    }
    let Ok(Query(pairs)) = Query::<Vec<(String, String)>>::try_from_uri(uri) else {
        return format!("{path}?<unparsed>");
    };
    let query: Vec<String> = pairs
        .iter()
        .map(|(name, value)| {
            let name = mask(name);
            let name = name.escape_debug();
            if name.to_string().eq_ignore_ascii_case("x-api-key") {
                format!("{name}=***")
            } else {
                format!("{name}={}", mask(value).escape_debug())
            }
        })
        .collect();
    format!("{path}?{}", query.join("&"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(text: &str) -> String {
        redacted_target(&text.parse().expect("a URI"), &["the-key"])
    }

    #[test]
    fn the_key_is_masked_in_any_case_and_encoding() {
        assert_eq!(
            target("/ws?x-api-key=abc&session=*"),
            "/ws?x-api-key=***&session=*"
        );
        assert_eq!(target("/a?X-API-KEY=abc"), "/a?X-API-KEY=***");
        assert_eq!(target("/a?x%2Dapi%2Dkey=abc"), "/a?x-api-key=***");
    }

    #[test]
    fn the_key_is_masked_under_any_name() {
        assert_eq!(target("/a?apiKey=the-key&b=1"), "/a?apiKey=***&b=1");
    }

    #[test]
    fn a_key_inside_a_value_or_the_path_is_masked() {
        assert_eq!(
            target("/a?next=%2Fws%3Fx-api-key%3Dthe-key"),
            "/a?next=/ws?x-api-key=***"
        );
        assert_eq!(target("/api/the-key/chats"), "/api/***/chats");
    }

    #[test]
    fn a_percent_encoded_key_in_the_path_is_masked() {
        assert_eq!(target("/api/the%2Dkey/chats"), "/api/***/chats");
        assert_eq!(target("/api/%74%68%65-key/chats"), "/api/***/chats");
        assert_eq!(target("/api/xthe%2dkeyx/chats"), "/api/***/chats");
    }

    #[test]
    fn mask_path_keeps_other_segments_raw() {
        assert_eq!(
            mask_path("/api/default/chats/1%40c.us/messages", &["k3y"]),
            "/api/default/chats/1%40c.us/messages"
        );
        assert_eq!(
            mask_path("/a/k3y", &[""]),
            "/a/k3y",
            "no key, nothing to mask"
        );
    }

    #[test]
    fn a_key_split_by_an_encoded_slash_is_masked() {
        assert_eq!(mask_path("/x/a%2Fb/y", &["a/b"]), "/x/***/y");
    }

    #[test]
    fn a_key_sent_as_a_param_name_is_masked() {
        assert_eq!(target("/a?the-key"), "/a?***=");
    }

    #[test]
    fn line_breaks_are_escaped() {
        assert_eq!(target("/a?note=one%0Atwo"), "/a?note=one\\ntwo");
    }

    #[test]
    fn other_params_and_plain_paths_are_kept() {
        assert_eq!(target("/api/sessions?all=true"), "/api/sessions?all=true");
        assert_eq!(target("/ping"), "/ping");
    }
}
