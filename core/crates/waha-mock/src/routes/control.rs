//! The mock's own control routes, for the binary and for tests over HTTP.
//! None is a WAHA endpoint, and all need the key.
//!
//! - `POST /_mock/emit`: the emit hook (P0-07, R6).
//! - `POST /_mock/fault`: fault injection (M3-02, R8).
//! - `GET /_mock/requests`: the request log (M3-02, R7).
//! - `GET /_mock/redirect/{path}`: a 307 to the foreign origin (M3-02, R3).

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Request, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::KEY_PARAM;
use crate::MockError;
use crate::fault::Fault;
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
            unprocessable(&error.to_string())
        }
    }
}

fn unprocessable(message: &str) -> Response {
    super::error(StatusCode::UNPROCESSABLE_ENTITY, message)
}

/// `{route, status | delayMs | barrier, times?}`. Unknown fields are
/// rejected, so a typo can't quietly inject a different fault.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FaultRequest {
    route: String,
    status: Option<u16>,
    delay_ms: Option<u64>,
    barrier: Option<usize>,
    times: Option<u32>,
}

/// Injects a fault; `204` on success, `422` when it can't apply.
pub(crate) async fn fault(Shared(state): Shared<Arc<State>>, body: Bytes) -> Response {
    let request: FaultRequest = match serde_json::from_slice(&body) {
        Ok(request) => request,
        Err(error) => return unprocessable(&format!("invalid fault: {error}")),
    };
    let mut fault = match (request.status, request.delay_ms, request.barrier) {
        (Some(status), None, None) => Fault::status(status),
        (None, Some(delay_ms), None) => Fault::delay(Duration::from_millis(delay_ms)),
        (None, None, Some(calls)) => Fault::barrier(calls),
        _ => return unprocessable("invalid fault: give one of status, delayMs or barrier"),
    };
    if let Some(times) = request.times {
        fault = fault.times(times);
    }
    match state.faults.add(&request.route, &fault) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => unprocessable(&error.to_string()),
    }
}

/// The request log as a JSON array, oldest first.
pub(crate) async fn requests(Shared(state): Shared<Arc<State>>) -> Json<Value> {
    let records = state
        .requests
        .records()
        .iter()
        .map(crate::request_log::RequestRecord::to_json)
        .collect();
    Json(Value::Array(records))
}

/// A `307` to `{foreign origin}/{path}?{query}`, starting the foreign origin
/// if needed. Any `x-api-key` param (any case) is dropped from the query, so
/// only a client that forwards its header carries the key across.
pub(crate) async fn redirect(Shared(state): Shared<Arc<State>>, request: Request) -> Response {
    let uri = request.uri();
    let path = uri.path();
    let rest = path
        .strip_prefix("/_mock/redirect/")
        .or_else(|| path.strip_prefix("/redirect/"))
        .unwrap_or_default();
    let query: Vec<&str> = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|pair| {
            let name = pair.split('=').next().unwrap_or_default();
            !pair.is_empty() && !crate::percent::decode(name).eq_ignore_ascii_case(KEY_PARAM)
        })
        .collect();
    let foreign = match state.foreign().await {
        Ok(foreign) => foreign,
        Err(error) => {
            return super::error(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
    };
    let mut location = format!("{}/{rest}", foreign.base_url());
    if !query.is_empty() {
        location.push('?');
        location.push_str(&query.join("&"));
    }
    Redirect::temporary(&location).into_response()
}
