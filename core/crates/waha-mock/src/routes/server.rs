//! `GET /ping`, `GET /api/server/version` and `GET /api/server/environment`
//! (research sessions §3.5, §4.10; engines §6).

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

/// The configured variables, flat (spec M2-01, R7). The mock has no other
/// process variables, so `all=true` adds none.
pub(crate) async fn environment(Shared(state): Shared<Arc<State>>) -> Json<Value> {
    Json(json!(state.server_env))
}
