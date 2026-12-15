//! The send endpoints and message actions (spec M1-06, R1 to R5; research
//! sending §3 and §5).

use reqwest::Method;
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use waha_types::{ChatId, MessageId, WaMessage, WahaVersion};

use crate::models::send::{
    EditMessageRequest, NewMessageId, SeenMessages, SendFileRequest, SendResult, SendTextRequest,
    SendVideoRequest, SendVoiceRequest,
};
use crate::path::segment;
use crate::{ApiError, Scope, WahaClient};

/// A request body with the session in it, as the endpoints without a session
/// in their path want it.
#[derive(Serialize)]
struct InSession<'a, B> {
    session: &'a str,
    #[serde(flatten)]
    body: &'a B,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReactionBody<'a> {
    message_id: String,
    reaction: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SeenBody {
    chat_id: String,
    /// `None` means every unread message.
    #[serde(skip_serializing_if = "Option::is_none")]
    message_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    participant: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TypingBody {
    chat_id: String,
}

/// The path of one message in a chat.
fn message_path(session: &str, chat: &ChatId, message: &MessageId) -> String {
    format!(
        "/api/{}/chats/{}/messages/{}",
        segment(session),
        chat.path_encoded(),
        message.path_encoded()
    )
}

/// Sending, and actions on messages.
///
/// None of these requests is ever retried here, except the `GET` of
/// [`WahaClient::new_message_id`]. An error doesn't prove that nothing was
/// sent: [`ApiError::Decode`] means WAHA accepted the request, and
/// [`ApiError::Network`] leaves it open. Retries and reconciliation belong to
/// the caller (the outbox, #89).
///
/// Every request that reaches WhatsApp marks the session online for 90 s by
/// default, which silences the user's phone. Callers must not poll.
impl WahaClient {
    /// Sends a text message: `POST /api/sendText`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`]. [`ApiError::ReachoutTimelock`] and
    /// [`ApiError::MessageCapped`] are restrictions by WhatsApp: never retry
    /// them automatically.
    pub async fn send_text(
        &self,
        session: &str,
        request: &SendTextRequest,
    ) -> Result<WaMessage, ApiError> {
        self.send_in_session(session, Method::POST, "/api/sendText", request)
            .await
    }

    /// Sends an image: `POST /api/sendImage`.
    ///
    /// The upload counts towards [`Timeouts::request`](crate::Timeouts::request),
    /// as for every media send.
    ///
    /// # Errors
    ///
    /// As for [`WahaClient::send_text`].
    pub async fn send_image(
        &self,
        session: &str,
        request: &SendFileRequest,
    ) -> Result<SendResult, ApiError> {
        self.send_in_session(session, Method::POST, "/api/sendImage", request)
            .await
    }

    /// Sends a document, in its original quality: `POST /api/sendFile`.
    ///
    /// # Errors
    ///
    /// As for [`WahaClient::send_text`].
    pub async fn send_file(
        &self,
        session: &str,
        request: &SendFileRequest,
    ) -> Result<SendResult, ApiError> {
        self.send_in_session(session, Method::POST, "/api/sendFile", request)
            .await
    }

    /// Sends a video or a round video note: `POST /api/sendVideo`.
    ///
    /// # Errors
    ///
    /// As for [`WahaClient::send_text`].
    pub async fn send_video(
        &self,
        session: &str,
        request: &SendVideoRequest,
    ) -> Result<SendResult, ApiError> {
        self.send_in_session(session, Method::POST, "/api/sendVideo", request)
            .await
    }

    /// Sends a voice note: `POST /api/sendVoice`.
    ///
    /// # Errors
    ///
    /// As for [`WahaClient::send_text`].
    pub async fn send_voice(
        &self,
        session: &str,
        request: &SendVoiceRequest,
    ) -> Result<SendResult, ApiError> {
        self.send_in_session(session, Method::POST, "/api/sendVoice", request)
            .await
    }

    /// Sets or replaces this account's reaction to a message:
    /// `PUT /api/reaction`. An empty `reaction` removes it.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn react(
        &self,
        session: &str,
        message: &MessageId,
        reaction: &str,
    ) -> Result<(), ApiError> {
        let body = ReactionBody {
            message_id: message.canonical_string(),
            reaction,
        };
        self.send_in_session(session, Method::PUT, "/api/reaction", &body)
            .await
            .map(|IgnoredAny| ())
    }

    /// Edits the text or caption of a message:
    /// `PUT /api/{s}/chats/{chat}/messages/{id}`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn edit_message(
        &self,
        session: &str,
        chat: &ChatId,
        message: &MessageId,
        request: &EditMessageRequest,
    ) -> Result<(), ApiError> {
        self.send(
            Scope::Session(session.to_owned()),
            Method::PUT,
            &message_path(session, chat, message),
            Some(request),
        )
        .await
        .map(|IgnoredAny| ())
    }

    /// Deletes a message: `DELETE /api/{s}/chats/{chat}/messages/{id}`. WAHA's
    /// docs don't say whether it goes for everyone (research sending §11,
    /// item 14).
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn delete_message(
        &self,
        session: &str,
        chat: &ChatId,
        message: &MessageId,
    ) -> Result<(), ApiError> {
        self.send::<(), _>(
            Scope::Session(session.to_owned()),
            Method::DELETE,
            &message_path(session, chat, message),
            None,
        )
        .await
        .map(|IgnoredAny| ())
    }

    /// Marks messages as read (blue ticks): `POST /api/sendSeen`.
    ///
    /// An empty [`SeenMessages::Only`] is `Ok` and sends nothing: to WAHA, a
    /// request without ids means every unread message, which only
    /// [`SeenMessages::AllUnread`] asks for. Only NOWEB and GOWS are documented
    /// to honour the ids; what WEBJS and WPP do with them is an open question
    /// on #26. `participant` is the sender, for messages in a group.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn send_seen(
        &self,
        session: &str,
        chat: &ChatId,
        messages: SeenMessages<'_>,
        participant: Option<&ChatId>,
    ) -> Result<(), ApiError> {
        let message_ids = match messages {
            SeenMessages::AllUnread => None,
            SeenMessages::Only([]) => return Ok(()),
            SeenMessages::Only(ids) => Some(ids.iter().map(MessageId::canonical_string).collect()),
        };
        let body = SeenBody {
            chat_id: chat.to_string(),
            message_ids,
            participant: participant.map(ChatId::to_string),
        };
        self.send_in_session(session, Method::POST, "/api/sendSeen", &body)
            .await
            .map(|IgnoredAny| ())
    }

    /// Shows "typing…" in a chat: `POST /api/startTyping`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn start_typing(&self, session: &str, chat: &ChatId) -> Result<(), ApiError> {
        self.typing(session, chat, "/api/startTyping").await
    }

    /// Clears "typing…" in a chat: `POST /api/stopTyping`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn stop_typing(&self, session: &str, chat: &ChatId) -> Result<(), ApiError> {
        self.typing(session, chat, "/api/stopTyping").await
    }

    async fn typing(&self, session: &str, chat: &ChatId, path: &str) -> Result<(), ApiError> {
        let body = TypingBody {
            chat_id: chat.to_string(),
        };
        self.send_in_session(session, Method::POST, path, &body)
            .await
            .map(|IgnoredAny| ())
    }

    /// Generates a message id for [`SendTextRequest::id`]:
    /// `GET /api/{s}/new-message-id`. WAHA documents such ids for NOWEB and
    /// GOWS only (research sending §2.1).
    ///
    /// # Errors
    ///
    /// [`ApiError::Unsupported`], with no message and without sending
    /// anything, when the server version is known and older than 2026.4.3. Any
    /// other [`ApiError`] when the request fails.
    pub async fn new_message_id(&self, session: &str) -> Result<NewMessageId, ApiError> {
        if self
            .known_server_version()
            .is_some_and(|version| version < WahaVersion::V2026_4_3)
        {
            return Err(ApiError::Unsupported {
                message: None,
                trace_id: None,
            });
        }
        let path = format!("/api/{}/new-message-id", segment(session));
        self.get(Scope::Session(session.to_owned()), &path, &[])
            .await
    }

    /// A request to an endpoint that takes the session in its body.
    async fn send_in_session<B: Serialize, T: DeserializeOwned>(
        &self,
        session: &str,
        method: Method,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        let scope = Scope::Session(session.to_owned());
        self.send(scope, method, path, Some(&InSession { session, body }))
            .await
    }
}
