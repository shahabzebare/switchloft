//! The presence endpoints (spec M1-06, R8; research receiving §5.3).

use reqwest::Method;
use serde::Serialize;
use serde::de::IgnoredAny;
use waha_types::ChatId;

use crate::models::send::chat_id;
use crate::path::segment;
use crate::{ApiError, Scope, WahaClient};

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
        let path = format!("/api/{}/presence", segment(session));
        self.send(
            Scope::Session(session.to_owned()),
            Method::POST,
            &path,
            Some(presence),
        )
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
        let path = format!(
            "/api/{}/presence/{}/subscribe",
            segment(session),
            chat.path_encoded()
        );
        self.send::<(), _>(
            Scope::Session(session.to_owned()),
            Method::POST,
            &path,
            None,
        )
        .await
        .map(|IgnoredAny| ())
    }
}
