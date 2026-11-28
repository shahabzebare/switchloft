//! `GET /ping` and `GET /api/server/version` (research sessions §3.5, §4.10).

use std::sync::Arc;

use axum::Json;
use axum::extract::State as Shared;
use serde_json::{Value, json};

use crate::state::State;

/// Reachability check; needs no key.
pub(crate) async fn ping() -> Json<Value> {
    Json(json!({ "message": "pong" }))
}

/// `WAHAEnvironment`.
pub(crate) async fn version(Shared(state): Shared<Arc<State>>) -> Json<Value> {
    Json(state.environment())
}
