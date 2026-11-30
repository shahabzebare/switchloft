//! `POST /api/{session}/presence` (research chats §5.3; M3-02: R5).
//!
//! `chatId` is required for `typing`, `recording` and `paused`, and must be
//! left out for `online` and `offline`. The mock enforces both with a 400 so
//! a client bug shows up in tests; whether a real server is as strict is an
//! open question. A `chatId` of null counts as left out.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::{Failure, bad_request, json_object, with_session};
use crate::state::State;

/// Sets the account's presence and answers `201 {}`.
pub(crate) async fn set(
    Shared(state): Shared<Arc<State>>,
    Path(session): Path<String>,
    body: Bytes,
) -> Result<Response, Failure> {
    with_session(&state, &session, |_| ())?;
    let body = json_object(&body)?;
    let presence = body
        .get("presence")
        .and_then(Value::as_str)
        .ok_or_else(|| bad_request("presence is required"))?;
    let has_chat = match body.get("chatId") {
        None | Some(Value::Null) => false,
        Some(Value::String(_)) => true,
        Some(_) => return Err(bad_request("chatId must be a chat id")),
    };
    match (presence, has_chat) {
        ("online" | "offline", false) | ("typing" | "recording" | "paused", true) => {
            Ok((StatusCode::CREATED, Json(json!({}))).into_response())
        }
        ("online" | "offline", true) => Err(bad_request(&format!(
            "chatId must be left out for {presence}"
        ))),
        ("typing" | "recording" | "paused", false) => {
            Err(bad_request(&format!("chatId is required for {presence}")))
        }
        _ => Err(bad_request(
            "presence must be online, offline, typing, recording or paused",
        )),
    }
}
