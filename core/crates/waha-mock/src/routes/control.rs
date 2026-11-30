//! `POST /_mock/emit`: the emit hook over HTTP, for the binary (R6). Not a
//! WAHA endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::State as Shared;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::MockError;
use crate::state::State;

#[derive(Deserialize)]
pub(crate) struct EmitRequest {
    session: String,
    event: String,
    payload: Value,
}

/// Emits one event and answers `{"id": "evt_…"}`.
pub(crate) async fn emit(
    Shared(state): Shared<Arc<State>>,
    Json(request): Json<EmitRequest>,
) -> Response {
    match state.emit(&request.session, &request.event, request.payload) {
        Ok(id) => Json(json!({ "id": id })).into_response(),
        Err(MockError::UnknownSession(name)) => super::unknown_session(&name),
        Err(error @ (MockError::InvalidMessage(_) | MockError::InvalidFault(_))) => {
            super::error(StatusCode::UNPROCESSABLE_ENTITY, &error.to_string())
        }
    }
}
