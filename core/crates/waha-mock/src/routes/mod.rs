//! The mock's HTTP and WebSocket routes (P0-07, R2; M1-14; M2-01, R1 to R7;
//! M3-02, R1 to R8; M4-01, design notes).

mod auth;
mod chats;
mod control;
pub(crate) mod media;
mod pairing;
mod people;
mod presence;
mod send;
mod server;
mod sessions;
pub(crate) mod ws;

use std::str::FromStr;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde_json::{Map, Value, json};

pub(crate) use auth::{KEY_PARAM, access, query_key};

use crate::state::{Session, State, version_at_least};

/// The first WAHA version with per-session lifecycle routes (research apps
/// §8.3). Older ones have only the deprecated routes.
const LIFECYCLE_SINCE: (u32, u32, u32) = (2024, 9, 1);
/// The first version that pairs with a passkey (research sessions §7.4).
const PASSKEY_SINCE: (u32, u32, u32) = (2026, 7, 1);
/// The first version with `GET …/timelock` and `…/capping` (same).
const RESTRICTIONS_SINCE: (u32, u32, u32) = (2026, 8, 1);
/// The first version that pre-generates message ids (research sending
/// §2.1).
const NEW_MESSAGE_ID_SINCE: (u32, u32, u32) = (2026, 4, 3);

pub(crate) fn router(state: Arc<State>) -> Router {
    // axum 0.8 path syntax is `/{param}`; `Path` decodes `%40` to `@`.
    let mut api = Router::new()
        .route("/server/version", get(server::version))
        .route("/server/environment", get(server::environment))
        .route("/sessions", get(sessions::list))
        .route("/sessions/{session}", get(sessions::one))
        .route("/sessions/{session}/me", get(sessions::me))
        .route("/sessions/start", post(sessions::deprecated_start))
        .route("/sessions/stop", post(sessions::deprecated_stop))
        .route("/sessions/logout", post(sessions::deprecated_logout))
        .route("/{session}/auth/qr", get(pairing::qr))
        .route("/{session}/auth/request-code", post(pairing::request_code))
        .route("/sendSeen", post(chats::send_seen))
        .route("/sendText", post(send::send_text))
        .route("/files/{*name}", get(media::file))
        .route("/contacts/all", get(people::contacts))
        .route("/contacts/profile-picture", get(people::profile_picture))
        .route("/contacts/check-exists", get(people::check_exists))
        .route("/{session}/chats/overview", get(chats::overview))
        .route("/{session}/chats/{chat_id}/messages", get(chats::messages))
        .route(
            "/{session}/chats/{chat_id}/messages/read",
            post(chats::read),
        )
        .route(
            "/{session}/chats/{chat_id}/messages/{message_id}",
            get(chats::message),
        )
        .route(
            "/{session}/chats/{chat_id}/picture",
            get(people::chat_picture),
        )
        .route("/{session}/presence", post(presence::set))
        .route("/{session}/groups/{group_id}", get(people::group))
        .route(
            "/{session}/groups/{group_id}/participants/v2",
            get(people::participants),
        )
        .route(
            "/{session}/groups/{group_id}/picture",
            get(people::group_picture),
        )
        .route("/{session}/lids", get(people::lids))
        .route("/{session}/lids/pn/{phone_number}", get(people::lid_by_pn))
        .route("/{session}/lids/{lid}", get(people::pn_by_lid));
    // A route that the reported version doesn't have is a 404, like any
    // unknown path (spec M2-01, R5). `/server/*` is as young as the lifecycle
    // routes, but stays, so that a test can always read the version.
    let has = |since| version_at_least(&state.version, since);
    if has(LIFECYCLE_SINCE) {
        api = api
            .route("/sessions", post(sessions::create))
            .route(
                "/sessions/{session}",
                put(sessions::update).delete(sessions::delete),
            )
            .route("/sessions/{session}/start", post(sessions::start))
            .route("/sessions/{session}/stop", post(sessions::stop))
            .route("/sessions/{session}/restart", post(sessions::restart))
            .route("/sessions/{session}/logout", post(sessions::logout));
    }
    if has(PASSKEY_SINCE) {
        api = api
            .route("/{session}/auth/passkey", post(pairing::assert_passkey))
            .route("/{session}/auth/passkey/challenge", get(pairing::challenge))
            .route(
                "/{session}/auth/passkey/confirmation",
                get(pairing::confirmation),
            )
            .route(
                "/{session}/auth/passkey/confirm",
                post(pairing::confirm_passkey),
            );
    }
    if has(NEW_MESSAGE_ID_SINCE) {
        api = api.route("/{session}/new-message-id", get(send::new_message_id));
    }
    if has(RESTRICTIONS_SINCE) {
        api = api
            .route("/sessions/{session}/timelock", get(sessions::timelock))
            .route("/sessions/{session}/capping", get(sessions::capping));
    }
    let api = api
        .fallback(not_found)
        // Express, under WAHA, has no 405: no route for the method is a 404.
        .method_not_allowed_fallback(not_found)
        // `layer`, not `route_layer`: unknown /api paths need a key too (R3).
        .layer(from_fn_with_state(Arc::clone(&state), auth::require_key));
    let control = Router::new()
        .route("/emit", post(control::emit))
        .route("/fault", post(control::fault))
        .route("/requests", get(control::requests))
        .route("/scenario", post(control::scenario))
        .route("/advance", post(control::advance))
        .route("/errors", post(control::errors))
        .route("/redirect/{*path}", get(control::redirect))
        .fallback(not_found)
        .layer(from_fn_with_state(
            Arc::clone(&state),
            auth::require_full_key,
        ));
    // Layers run outermost last: the stderr log, then the request log (so it
    // sees faults and 401s), then faults.
    Router::new()
        .route("/ping", get(server::ping))
        .route("/ws", get(ws::upgrade))
        .nest("/api", api)
        .nest(CONTROL[0], control.clone())
        .nest(CONTROL[1], control)
        .layer(from_fn_with_state(Arc::clone(&state), crate::fault::inject))
        .layer(from_fn_with_state(
            Arc::clone(&state),
            crate::request_log::record,
        ))
        .layer(from_fn_with_state(Arc::clone(&state), crate::log::requests))
        .with_state(state)
}

/// Where the control routes are: each answers under both prefixes. The second
/// is the one spec M2-01 names.
const CONTROL: [&str; 2] = ["/_mock", "/__mock"];

/// The name of the control route at `path`, such as `fault`, or `None` if
/// `path` isn't under a control prefix.
pub(crate) fn control_route(path: &str) -> Option<&str> {
    CONTROL.iter().find_map(|prefix| {
        let rest = path.strip_prefix(prefix)?;
        rest.strip_prefix('/').or(rest.is_empty().then_some(rest))
    })
}

/// WAHA's error body shape: `{"message": …, "statusCode": …}` (research §6.1).
pub(crate) fn error(status: StatusCode, message: &str) -> Response {
    let body = json!({ "message": message, "statusCode": status.as_u16() });
    (status, Json(body)).into_response()
}

/// An error answer with WAHA's body, small enough to return in a `Result`
/// (a `Response` is not).
#[derive(Debug)]
pub(crate) struct Failure {
    status: StatusCode,
    message: String,
}

impl Failure {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        error(self.status, &self.message)
    }
}

/// A 400 with WAHA's error body.
pub(crate) fn bad_request(message: &str) -> Failure {
    Failure::new(StatusCode::BAD_REQUEST, message)
}

async fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "Not Found")
}

/// 404 for a session that doesn't exist. Which status a real server uses is
/// an open question in the spec; the mock picks 404.
pub(crate) fn unknown_session(name: &str) -> Response {
    no_such_session(name).into_response()
}

pub(crate) fn no_such_session(name: &str) -> Failure {
    Failure::new(
        StatusCode::NOT_FOUND,
        format!("Session \"{name}\" does not exist"),
    )
}

/// Runs `read` on the named session under the read lock, or answers 404.
/// The lock is released before this returns, so callers may `.await` after.
pub(crate) fn with_session<T>(
    state: &State,
    name: &str,
    read: impl FnOnce(&Session) -> T,
) -> Result<T, Failure> {
    let sessions = state.read_sessions();
    sessions
        .iter()
        .find(|session| session.name == name)
        .map(read)
        .ok_or_else(|| no_such_session(name))
}

/// Decoded query params, read by name. Repeated names (like `ids`) are kept.
pub(crate) struct Params(pub(crate) Vec<(String, String)>);

impl Params {
    /// The first value of `name`.
    pub(crate) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find_map(|(key, value)| (key == name).then_some(value.as_str()))
    }

    /// Every value of `name`, in order.
    pub(crate) fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.0
            .iter()
            .filter(move |(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// `name` parsed as `T`, or a 400 if it doesn't parse.
    pub(crate) fn parse<T: FromStr>(&self, name: &str) -> Result<Option<T>, Failure> {
        self.get(name)
            .map(|text| {
                text.parse()
                    .map_err(|_| bad_request(&format!("{name}: {text:?} is not valid")))
            })
            .transpose()
    }

    /// `name` as `true` or `false` (any case), or a 400.
    pub(crate) fn flag(&self, name: &str) -> Result<Option<bool>, Failure> {
        self.get(name)
            .map(|text| match text.to_ascii_lowercase().as_str() {
                "true" => Ok(true),
                "false" => Ok(false),
                _ => Err(bad_request(&format!("{name} must be true or false"))),
            })
            .transpose()
    }

    /// `name`, or a 400 saying it is required.
    pub(crate) fn required(&self, name: &str) -> Result<&str, Failure> {
        self.get(name)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| bad_request(&format!("{name} is required")))
    }
}

/// A JSON object body, or a 400. An empty body is an empty object.
pub(crate) fn json_object(body: &Bytes) -> Result<Map<String, Value>, Failure> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(Map::new());
    }
    match serde_json::from_slice(body) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(bad_request("the body must be a JSON object")),
        Err(_) => Err(bad_request("the body is not valid JSON")),
    }
}

/// A `chatId` from a client: a full id stays as it is, a bare phone number
/// (`+` allowed) becomes `…@c.us`.
pub(crate) fn chat_id(text: &str) -> String {
    if text.contains('@') {
        text.to_owned()
    } else {
        format!("{}@c.us", text.trim_start_matches('+'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(pairs: &[(&str, &str)]) -> Params {
        Params(
            pairs
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        )
    }

    #[test]
    fn params_read_first_all_parsed_and_flags() {
        let query = params(&[
            ("ids", "a"),
            ("limit", "5"),
            ("ids", "b"),
            ("merge", "FALSE"),
        ]);
        assert_eq!(query.get("ids"), Some("a"));
        assert_eq!(query.all("ids").collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(query.parse::<usize>("limit").ok(), Some(Some(5)));
        assert_eq!(query.parse::<usize>("offset").ok(), Some(None));
        assert_eq!(query.flag("merge").ok(), Some(Some(false)));
        assert!(params(&[("limit", "x")]).parse::<usize>("limit").is_err());
        assert!(params(&[("merge", "yes")]).flag("merge").is_err());
        assert!(params(&[("session", "")]).required("session").is_err());
    }

    #[test]
    fn control_routes_have_two_prefixes() {
        for (path, route) in [
            ("/_mock/fault", Some("fault")),
            ("/__mock/fault", Some("fault")),
            ("/_mock/redirect/a/b", Some("redirect/a/b")),
            ("/_mock", Some("")),
            ("/_mocking/fault", None),
            ("/api/_mock/fault", None),
        ] {
            assert_eq!(control_route(path), route, "{path}");
        }
    }

    #[test]
    fn bare_numbers_become_cus_ids() {
        assert_eq!(chat_id("22222222222"), "22222222222@c.us");
        assert_eq!(chat_id("+22222222222"), "22222222222@c.us");
        assert_eq!(chat_id("1@g.us"), "1@g.us");
    }
}
