//! The presence endpoints (spec M1-06, R8; research receiving §5.3).

use reqwest::Method;
use serde::Serialize;
use serde::de::IgnoredAny;
use waha_types::{ChatId, Field, Model, Shape, WireType};

use crate::client::endpoint::endpoints;
use crate::models::send::chat_id;
use crate::sessions::session_scope;
use crate::{ApiError, EndpointSpec, WahaClient};

// Both reach WhatsApp (spec M3-19, R3). The presence policy sends its own
// online and offline through a client without the tap.
endpoints! {
    SET = EndpointSpec::new(Method::POST, "/api/{session}/presence")
        .request::<Presence>()
        .reaches_whatsapp();
    SUBSCRIBE = EndpointSpec::new(Method::POST, "/api/{session}/presence/{chatId}/subscribe")
        .reaches_whatsapp();
}

/// What the session shows to others. Online and offline are for the whole
/// account; the rest belong to one chat.
///
/// Typing needs a chat, so this doesn't compile:
///
/// ```compile_fail,E0533
/// let typing = waha_api::Presence::Typing;
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "presence", rename_all = "lowercase")]
pub enum Presence {
    /// `online`: WhatsApp then sends no notifications to the user's phone, so
    /// set [`Presence::Offline`] afterwards.
    Online,
    /// `offline`
    Offline,
    /// `typing`
    Typing {
        /// The chat that sees it.
        #[serde(rename = "chatId", serialize_with = "chat_id")]
        chat: ChatId,
    },
    /// `recording`: recording a voice note.
    Recording {
        /// The chat that sees it.
        #[serde(rename = "chatId", serialize_with = "chat_id")]
        chat: ChatId,
    },
    /// `paused`: no longer typing or recording.
    Paused {
        /// The chat that sees it.
        #[serde(rename = "chatId", serialize_with = "chat_id")]
        chat: ChatId,
    },
}

impl WireType for Presence {
    fn shape() -> Shape {
        let model = |fields| Model {
            name: "Presence",
            fields,
            decoded: None,
        };
        let presence = Field::new::<String>("presence");
        let chat = Field::new::<ChatId>("chatId");
        Shape::OneOf(vec![
            model(vec![presence.clone()]),
            model(vec![presence, chat]),
        ])
    }
}

/// Presence.
///
/// Every request that reaches WhatsApp marks the session online for 90 s by
/// default, which silences the user's phone. Callers must not poll.
impl WahaClient {
    /// Sets the session's presence: `POST /api/{s}/presence`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn set_presence(&self, session: &str, presence: &Presence) -> Result<(), ApiError> {
        self.call(&SET, session_scope(session), &[session])
            .body(presence)
            .send()
            .await
            .map(|IgnoredAny| ())
    }

    /// Subscribes to the `presence.update` events of a chat:
    /// `POST /api/{s}/presence/{chatId}/subscribe`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn subscribe_presence(&self, session: &str, chat: &ChatId) -> Result<(), ApiError> {
        let values = [session, &chat.to_string()];
        self.call(&SUBSCRIBE, session_scope(session), &values)
            .send()
            .await
            .map(|IgnoredAny| ())
    }
}
