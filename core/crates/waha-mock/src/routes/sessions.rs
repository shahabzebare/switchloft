//! `GET /api/sessions` and `GET /api/sessions/{session}` (research sessions
//! §3.1, §4.1).

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State as Shared};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Failure, with_session};
use crate::state::{Session, State, WORKER_ID};

#[derive(Deserialize)]
pub(crate) struct ListQuery {
    /// Include STOPPED sessions, which the list leaves out by default.
    all: Option<bool>,
}

/// `SessionInfo[]`, in seed order.
pub(crate) async fn list(
    Shared(state): Shared<Arc<State>>,
    Query(query): Query<ListQuery>,
) -> Json<Value> {
    let all = query.all.unwrap_or(false);
    let sessions = state.read_sessions();
    let infos = sessions
        .iter()
        .filter(|session| all || session.status != "STOPPED")
        .map(session_info)
        .collect();
    Json(Value::Array(infos))
}

/// One `SessionInfo`, stopped or not, or 404.
pub(crate) async fn one(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, Failure> {
    with_session(&state, &name, session_info).map(Json)
}

fn session_info(session: &Session) -> Value {
    json!({
        "name": session.name,
        "status": session.status,
        "me": session.me,
        "assignedWorker": WORKER_ID,
        "presence": {},
        "timestamps": { "activity": session.activity_ms },
        "config": session.config,
    })
}
