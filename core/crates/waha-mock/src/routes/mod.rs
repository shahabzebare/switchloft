//! The mock's HTTP and WebSocket routes (R2).

mod auth;
mod chats;
mod control;
mod media;
mod server;
mod sessions;
pub(crate) mod ws;

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::json;

use crate::state::State;

pub(crate) fn router(state: Arc<State>) -> Router {
    // axum 0.8 path syntax is `/{param}`; `Path` decodes `%40` to `@`.
    let api = Router::new()
        .route("/server/version", get(server::version))
        .route("/sessions", get(sessions::list))
        .route("/{session}/chats/overview", get(chats::overview))
        .route("/{session}/chats/{chat_id}/messages", get(chats::messages))
        .fallback(not_found)
        // `layer`, not `route_layer`: unknown /api paths need a key too (R3).
        .layer(from_fn_with_state(Arc::clone(&state), auth::require_key));
    let control = Router::new()
        .route("/emit", post(control::emit))
        .fallback(not_found)
        .layer(from_fn_with_state(Arc::clone(&state), auth::require_key));
    Router::new()
        .route("/ping", get(server::ping))
        .route("/ws", get(ws::upgrade))
        .nest("/api", api)
        .nest("/_mock", control)
        .layer(from_fn_with_state(Arc::clone(&state), crate::log::requests))
        .with_state(state)
}

/// WAHA's error body shape: `{"message": …, "statusCode": …}` (research §6.1).
pub(crate) fn error(status: StatusCode, message: &str) -> Response {
    let body = json!({ "message": message, "statusCode": status.as_u16() });
    (status, Json(body)).into_response()
}

async fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "Not Found")
}

/// 404 for a session that doesn't exist. Which status a real server uses is
/// an open question in the spec; the mock picks 404.
pub(crate) fn unknown_session(name: &str) -> Response {
    error(
        StatusCode::NOT_FOUND,
        &format!("Session \"{name}\" does not exist"),
    )
}
