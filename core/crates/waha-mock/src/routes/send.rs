//! Sending a text (spec M4-01, design notes; research sending §2.1, §3.1,
//! §5.11): `POST /api/sendText` and `GET /api/{session}/new-message-id`.
//!
//! A send stores the new message, sends it to the sockets as `message.any`
//! from the API (`source: "api"`), then answers `201` with the same
//! `WAMessage`: the order in which a client hears the two is left to the
//! network, as with WAHA. Faults ([`crate::Fault`]) cover 463, 475, 5xx and
//! delays.

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::{Failure, bad_request, chat_id, json_object, no_such_session, with_session};
use crate::state::{Chat, State, bare_id};

/// A new bare id, from the seeded counter, in the style of the seed's ids.
fn fresh_id(state: &State) -> String {
    format!("3EB0{:016X}", state.clock().next_counter())
}

/// `GET /api/{session}/new-message-id` → `200 {id}`.
pub(crate) async fn new_message_id(
    Shared(state): Shared<Arc<State>>,
    Path(session): Path<String>,
) -> Result<Response, Failure> {
    with_session(&state, &session, |_| ())?;
    Ok(Json(json!({ "id": fresh_id(&state) })).into_response())
}

/// `POST /api/sendText`: `{session, chatId, text, reply_to?, mentions?,
/// linkPreview?, id?}` → `201 WAMessage`.
pub(crate) async fn send_text(
    Shared(state): Shared<Arc<State>>,
    body: Bytes,
) -> Result<Response, Failure> {
    let body = json_object(&body)?;
    let text_field = |name: &str| match body.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(bad_request(&format!("{name} must be a string"))),
    };
    let required = |name: &str| {
        text_field(name)?
            .filter(|text| !text.is_empty())
            .ok_or_else(|| bad_request(&format!("{name} is required")))
    };
    let session = required("session")?;
    let chat = chat_id(&required("chatId")?);
    let text = required("text")?;
    let reply_to = text_field("reply_to")?;
    let wanted = text_field("id")?.filter(|id| !id.is_empty());
    let id = match wanted {
        Some(id) => id,
        None => fresh_id(&state),
    };
    let message = state.change_session(&session, |found, live| {
        let me = found
            .me
            .as_ref()
            .and_then(|me| me.get("id"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        // A group's ids name their sender (research sending §2.3).
        let full = if chat.ends_with("@g.us") {
            format!("true_{chat}_{id}_{me}")
        } else {
            format!("true_{chat}_{id}")
        };
        let reply = reply_to
            .as_deref()
            .map(|quoted| json!({ "id": bare_id(quoted).unwrap_or(quoted), "body": null }));
        let message = json!({
            "id": full,
            "timestamp": live.now_ms() / 1000,
            "from": me,
            "fromMe": true,
            "source": "api",
            "to": chat,
            "body": text,
            "hasMedia": false,
            "media": null,
            "ack": 1,
            "ackName": "SERVER",
            "replyTo": reply,
        });
        match found.chats.iter().position(|stored| stored.id == chat) {
            Some(index) => found.chats[index].insert(message.clone()),
            None => {
                let mut new = Chat::new(&chat, None);
                new.insert(message.clone());
                found.chats.push(new);
            }
        }
        live.send(found, "message.any", message.clone());
        message
    });
    let message = message.map_err(|_| no_such_session(&session))?;
    Ok((StatusCode::CREATED, Json(message)).into_response())
}
