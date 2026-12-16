//! The pairing routes (research sessions §3.2, §4.6 to §4.8; spec M2-01: R6).
//!
//! Both passkey GETs answer 422 when nothing is pending. Research gives no
//! status for a QR code or a pairing code that isn't there, nor for a passkey
//! step that nobody asked for; the mock answers 422 to those too.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State as Shared};
use axum::http::StatusCode;
use serde_json::{Value, json};
use waha_types::SessionStatus;

use super::{Failure, Params, bad_request, json_object, no_such_session, with_session};
use crate::scenarios::{PAIRING_CODE, UserAction};
use crate::state::State;

/// `{value}`, the text to draw as a QR code, for `format=raw`. WAHA's default
/// is an image, which the mock doesn't have.
pub(crate) async fn qr(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
    Query(query): Query<Vec<(String, String)>>,
) -> Result<Json<Value>, Failure> {
    let code = with_session(&state, &name, |session| session.qr_code())?;
    if Params(query).get("format") != Some("raw") {
        return Err(Failure::new(
            StatusCode::NOT_IMPLEMENTED,
            "waha-mock has QR codes with format=raw only",
        ));
    }
    let code = code.ok_or_else(|| nothing_pending("QR code"))?;
    Ok(Json(json!({ "value": code })))
}

/// `201 {code}`, while the session waits for a scan.
pub(crate) async fn request_code(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
    body: Bytes,
) -> Result<(StatusCode, Json<Value>), Failure> {
    let body = json_object(&body)?;
    let phone = body.get("phoneNumber").and_then(Value::as_str);
    if phone.is_none_or(str::is_empty) {
        return Err(bad_request("phoneNumber is required"));
    }
    user_did(
        &state,
        &name,
        UserAction::RequestCode,
        &SessionStatus::ScanQrCode,
        "QR code",
    )?;
    Ok((StatusCode::CREATED, Json(json!({ "code": PAIRING_CODE }))))
}

/// `PasskeyChallenge`, while the session is PASSKEY_REQUIRED.
pub(crate) async fn challenge(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, Failure> {
    pending(
        &state,
        &name,
        &SessionStatus::PasskeyRequired,
        "passkey challenge",
    )
}

/// `{code}`, while the session is PASSKEY_CONFIRMATION_REQUIRED.
pub(crate) async fn confirmation(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<Json<Value>, Failure> {
    pending(
        &state,
        &name,
        &SessionStatus::PasskeyConfirmationRequired,
        "passkey confirmation",
    )
}

/// Takes the assertion, any JSON object: the mock can't check a signature.
pub(crate) async fn assert_passkey(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
    body: Bytes,
) -> Result<StatusCode, Failure> {
    json_object(&body)?;
    user_did(
        &state,
        &name,
        UserAction::PasskeyAssertion,
        &SessionStatus::PasskeyRequired,
        "passkey challenge",
    )
}

pub(crate) async fn confirm_passkey(
    Shared(state): Shared<Arc<State>>,
    Path(name): Path<String>,
) -> Result<StatusCode, Failure> {
    user_did(
        &state,
        &name,
        UserAction::PasskeyConfirm,
        &SessionStatus::PasskeyConfirmationRequired,
        "passkey confirmation",
    )
}

fn pending(
    state: &State,
    name: &str,
    status: &SessionStatus,
    what: &str,
) -> Result<Json<Value>, Failure> {
    with_session(state, name, |session| session.pending(status))?
        .map(Json)
        .ok_or_else(|| nothing_pending(what))
}

/// Tells a session in `status` what the user did: 201, or 422 in any other
/// status.
fn user_did(
    state: &State,
    name: &str,
    action: UserAction,
    status: &SessionStatus,
    what: &str,
) -> Result<StatusCode, Failure> {
    state
        .change_session(name, |session, live| {
            if !session.is(status) {
                return Err(nothing_pending(what));
            }
            session.user_did(action, live);
            Ok(StatusCode::CREATED)
        })
        .map_err(|_| no_such_session(name))?
}

fn nothing_pending(what: &str) -> Failure {
    Failure::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        format!("No {what} is pending"),
    )
}
