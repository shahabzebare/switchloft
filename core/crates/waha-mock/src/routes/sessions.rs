//! The session routes (research sessions §2.3, §3.1, §4.1; spec M2-01: R1 to
//! R4). What each does to a session is in [`crate::sessions`].
//!
//! Research doesn't give every answer. The mock picks 422 for creating a
//! session that exists, 404 for one that doesn't, and 400 for a body that
//! doesn't fit.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State as Shared};
use axum::http::StatusCode;
use serde_json::{Map, Value, json};
use waha_types::SessionStatus;

use super::{Failure, Params, bad_request, json_object, no_such_session, with_session};
use crate::scenarios::{self, Capping};
use crate::state::{Live, Session, State, WORKER_ID};

/// `201` and the `SessionDTO`.
type Created = (StatusCode, Json<Value>);

/// `SessionInfo[]`, oldest first. STOPPED sessions are left out unless
/// `all=true`.
pub(crate) async fn list(
    Shared(state): Shared<Arc<State>>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Json<Value>, Failure> {
    let params = Params(query);
    let all = params.flag("all")?.unwrap_or(false);
    let with_apps = expands_apps(&params);
    let infos = state
        .read_sessions()
        .iter()
        .filter(|session| all || !session.is(&SessionStatus::Stopped))
        .map(|session| session_info(session, with_apps))
        .collect();
    Ok(Json(Value::Array(infos)))
}

/// One `SessionInfo`, stopped or not, or 404.
pub(crate) async fn one(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Json<Value>, Failure> {
    let with_apps = expands_apps(&Params(query));
    with_session(&state, &name, |session| session_info(session, with_apps)).map(Json)
}

/// Whether the query has `expand=apps`. It can be repeated.
fn expands_apps(params: &Params) -> bool {
    params.all("expand").any(|value| value == "apps")
}

fn session_info(session: &Session, with_apps: bool) -> Value {
    let mut info = json!({
        "name": session.name,
        "status": session.status().as_str(),
        "me": session.me,
        "assignedWorker": WORKER_ID,
        "presence": {},
        "timestamps": { "activity": session.activity_ms },
        "config": session.config,
    });
    if with_apps {
        info["apps"] = json!(session.apps);
    }
    info
}

/// `SessionDTO`, with the status the call has led to.
fn session_dto(session: &Session) -> Value {
    json!({
        "name": session.name,
        "status": session.status().as_str(),
        "config": session.config,
    })
}

/// Creates a session, and starts it unless `start` is false.
pub(crate) async fn create(
    Shared(state): Shared<Arc<State>>,
    body: Bytes,
) -> Result<Created, Failure> {
    let body = json_object(&body)?;
    let name = text_field(&body, "name")?;
    let start = bool_field(&body, "start")?.unwrap_or(true);
    let config = config_field(&body)?.unwrap_or_else(|| json!({}));
    let apps = apps_field(&body)?.unwrap_or_default();
    let dto = state.change(|sessions, live| {
        let taken = |name: &str| sessions.iter().any(|session| session.name == name);
        let name = match name {
            Some(name) if taken(name) => {
                return Err(Failure::new(
                    StatusCode::UNPROCESSABLE_ENTITY,
                    format!("Session \"{name}\" already exists"),
                ));
            }
            Some(name) => name.to_owned(),
            None => loop {
                let name = format!("session_{:09}", live.next_counter());
                if !taken(&name) {
                    break name;
                }
            },
        };
        let session = add(sessions, &name, config, live);
        session.apps = apps;
        if start {
            session.start(live);
        }
        Ok(session_dto(session))
    })?;
    Ok((StatusCode::CREATED, Json(dto)))
}

/// Adds a STOPPED session at the end of the list.
fn add<'s>(
    sessions: &'s mut Vec<Session>,
    name: &str,
    config: Value,
    live: &Live<'_>,
) -> &'s mut Session {
    sessions.push_mut(Session::new(
        name,
        SessionStatus::Stopped,
        config,
        live.now_ms(),
    ))
}

/// Replaces the **whole** config, so a body without one leaves `{}`. The apps
/// change only when the body has `apps`.
pub(crate) async fn update(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
    body: Bytes,
) -> Result<Json<Value>, Failure> {
    let body = json_object(&body)?;
    let config = config_field(&body)?.unwrap_or_else(|| json!({}));
    let apps = apps_field(&body)?;
    change(&state, &name, |session, live| {
        if let Some(apps) = apps {
            session.apps = apps;
        }
        session.replace_config(config, live);
    })
    .map(Json)
}

/// Stops and removes the session. Removing one that isn't there works too.
pub(crate) async fn delete(Shared(state): Shared<Arc<State>>, Path(name): Path<String>) {
    remove(&state, &name);
}

fn remove(state: &State, name: &str) {
    state.change(|sessions, live| {
        if let Some(index) = sessions.iter().position(|session| session.name == name) {
            sessions[index].stop(live);
            sessions.remove(index);
        }
    });
}

/// Runs `change` on the named session and returns its `SessionDTO`, or 404.
fn change(
    state: &State,
    name: &str,
    change: impl FnOnce(&mut Session, &mut Live<'_>),
) -> Result<Value, Failure> {
    state
        .change_session(name, |session, live| {
            change(session, live);
            session_dto(session)
        })
        .map_err(|_| no_such_session(name))
}

pub(crate) async fn start(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Created, Failure> {
    change(&state, &name, Session::start).map(created)
}

pub(crate) async fn stop(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Created, Failure> {
    change(&state, &name, Session::stop).map(created)
}

pub(crate) async fn restart(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Created, Failure> {
    change(&state, &name, Session::restart).map(created)
}

/// Removes the login. `{"apps": {"purge": true}}` also purges the app data,
/// which the mock only records: [`crate::MockHandle::purged_apps`].
pub(crate) async fn logout(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
    body: Bytes,
) -> Result<Created, Failure> {
    let body = json_object(&body)?;
    let purge = match body.get("apps") {
        None | Some(Value::Null) => None,
        Some(Value::Object(apps)) => bool_field(apps, "purge")?,
        Some(_) => return Err(bad_request("apps must be an object")),
    };
    let dto = change(&state, &name, Session::log_out)?;
    if purge == Some(true) {
        state.record_purge(&name);
    }
    Ok(created(dto))
}

fn created(dto: Value) -> Created {
    (StatusCode::CREATED, Json(dto))
}

/// `MeInfo`, or null unless the session is WORKING.
pub(crate) async fn me(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, Failure> {
    with_session(&state, &name, Session::connected_me).map(Json)
}

/// `ReachoutTimelockData`: the last one seen, or an inactive one.
pub(crate) async fn timelock(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, Failure> {
    restriction(&state, &name, "reachoutTimelock", || {
        scenarios::timelock(false)
    })
}

/// `MessageCappingData`: the last one seen, or no cap.
pub(crate) async fn capping(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, Failure> {
    restriction(&state, &name, "messageCapping", || {
        scenarios::capping(Capping::None)
    })
}

/// A restriction as `me` has it. A real server asks WhatsApp; the mock's `me`
/// is always up to date, so there is never a change to send.
fn restriction(
    state: &State,
    name: &str,
    field: &str,
    unrestricted: impl FnOnce() -> Value,
) -> Result<Json<Value>, Failure> {
    let seen = with_session(state, name, |session| {
        session.me.as_ref()?.get(field).cloned()
    })?;
    Ok(Json(
        seen.filter(|seen| !seen.is_null())
            .unwrap_or_else(unrestricted),
    ))
}

// The deprecated routes (R4). They take the name in the body.

/// `{name, config?}`: creates the session if there is none, replaces its
/// config if the body has one, and starts it.
pub(crate) async fn deprecated_start(
    Shared(state): Shared<Arc<State>>,
    body: Bytes,
) -> Result<Created, Failure> {
    let body = json_object(&body)?;
    let name = required_name(&body)?;
    let config = config_field(&body)?;
    let dto = state.change(|sessions, live| {
        let session = match sessions.iter().position(|session| session.name == name) {
            Some(index) => {
                let session = &mut sessions[index];
                if let Some(config) = config {
                    session.config = config;
                }
                session
            }
            None => add(sessions, name, config.unwrap_or_else(|| json!({})), live),
        };
        session.start(live);
        session_dto(session)
    });
    Ok(created(dto))
}

/// `{name, logout?}`: stops the session, and with `logout: true` **deletes**
/// it, as WAHA does.
pub(crate) async fn deprecated_stop(
    Shared(state): Shared<Arc<State>>,
    body: Bytes,
) -> Result<StatusCode, Failure> {
    let body = json_object(&body)?;
    let name = required_name(&body)?;
    if bool_field(&body, "logout")?.unwrap_or(false) {
        remove(&state, name);
    } else {
        change(&state, name, Session::stop)?;
    }
    Ok(StatusCode::CREATED)
}

/// `{name}`: **deletes** the session, as WAHA does.
pub(crate) async fn deprecated_logout(
    Shared(state): Shared<Arc<State>>,
    body: Bytes,
) -> Result<StatusCode, Failure> {
    let body = json_object(&body)?;
    remove(&state, required_name(&body)?);
    Ok(StatusCode::CREATED)
}

fn required_name(body: &Map<String, Value>) -> Result<&str, Failure> {
    text_field(body, "name")?.ok_or_else(|| bad_request("name is required"))
}

/// A non-empty string, or `None` when it is missing or null.
fn text_field<'b>(body: &'b Map<String, Value>, field: &str) -> Result<Option<&'b str>, Failure> {
    match body.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) if !text.is_empty() => Ok(Some(text)),
        Some(_) => Err(bad_request(&format!("{field} must be a non-empty string"))),
    }
}

/// A boolean, or `None` when it is missing or null.
fn bool_field(body: &Map<String, Value>, field: &str) -> Result<Option<bool>, Failure> {
    match body.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(flag)) => Ok(Some(*flag)),
        Some(_) => Err(bad_request(&format!("{field} must be true or false"))),
    }
}

/// `SessionConfig`, stored as it came, or `None` when it is missing or null.
fn config_field(body: &Map<String, Value>) -> Result<Option<Value>, Failure> {
    match body.get("config") {
        None | Some(Value::Null) => Ok(None),
        Some(config @ Value::Object(_)) => Ok(Some(config.clone())),
        Some(_) => Err(bad_request("config must be an object")),
    }
}

/// `App[]`, stored as it came, or `None` when it is missing or null. Each
/// needs the fields research sessions §4.3 marks as required.
fn apps_field(body: &Map<String, Value>) -> Result<Option<Vec<Value>>, Failure> {
    let apps = match body.get("apps") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::Array(apps)) => apps,
        Some(_) => return Err(bad_request("apps must be a list")),
    };
    let complete = |app: &Value| {
        ["id", "session", "app"]
            .iter()
            .all(|id| app[id].is_string())
            && app["config"].is_object()
    };
    if !apps.iter().all(complete) {
        return Err(bad_request("an app needs id, session, app and config"));
    }
    Ok(Some(apps.clone()))
}
