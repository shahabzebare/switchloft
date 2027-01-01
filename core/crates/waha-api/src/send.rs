//! The send endpoints and message actions (spec M1-06, R1 to R5; research
//! sending §3 and §5).

use reqwest::Method;
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use waha_types::{ChatId, Field, MessageId, Shape, WaMessage, WahaVersion, WireType, wire_model};

use crate::client::endpoint::endpoints;
use crate::models::send::{
    EditMessageRequest, NewMessageId, SeenMessages, SendFileRequest, SendResult, SendTextRequest,
    SendVideoRequest, SendVoiceRequest,
};
use crate::sessions::session_scope;
use crate::{ApiError, EndpointSpec, WahaClient};

/// The path of one message in a chat.
const MESSAGE: &str = "/api/{session}/chats/{chatId}/messages/{messageId}";

// WAHA's document gives only the text send a typed answer (research sending
// §11, item 11). Every request but `new-message-id` makes WAHA talk to
// WhatsApp (spec M3-19, R3).
endpoints! {
    TEXT = EndpointSpec::new(Method::POST, "/api/sendText")
        .request::<InSession<'_, SendTextRequest>>()
        .response::<WaMessage>()
        .reaches_whatsapp();
    IMAGE = EndpointSpec::new(Method::POST, "/api/sendImage")
        .request::<InSession<'_, SendFileRequest>>()
        .reaches_whatsapp();
    FILE = EndpointSpec::new(Method::POST, "/api/sendFile")
        .request::<InSession<'_, SendFileRequest>>()
        .reaches_whatsapp();
    VIDEO = EndpointSpec::new(Method::POST, "/api/sendVideo")
        .request::<InSession<'_, SendVideoRequest>>()
        .reaches_whatsapp();
    VOICE = EndpointSpec::new(Method::POST, "/api/sendVoice")
        .request::<InSession<'_, SendVoiceRequest>>()
        .reaches_whatsapp();
    REACTION = EndpointSpec::new(Method::PUT, "/api/reaction")
        .request::<InSession<'_, ReactionBody<'_>>>()
        .reaches_whatsapp();
    EDIT = EndpointSpec::new(Method::PUT, MESSAGE)
        .request::<EditMessageRequest>()
        .reaches_whatsapp();
    DELETE = EndpointSpec::new(Method::DELETE, MESSAGE).reaches_whatsapp();
    SEEN = EndpointSpec::new(Method::POST, "/api/sendSeen")
        .request::<InSession<'_, SeenBody>>()
        .reaches_whatsapp();
    START_TYPING = EndpointSpec::new(Method::POST, "/api/startTyping")
        .request::<InSession<'_, TypingBody>>()
        .reaches_whatsapp();
    STOP_TYPING = EndpointSpec::new(Method::POST, "/api/stopTyping")
        .request::<InSession<'_, TypingBody>>()
        .reaches_whatsapp();
    NEW_MESSAGE_ID = EndpointSpec::new(Method::GET, "/api/{session}/new-message-id")
        .response::<NewMessageId>();
}

/// A request body with the session in it, as the endpoints without a session
/// in their path want it.
#[derive(Serialize)]
struct InSession<'a, B> {
    session: &'a str,
    #[serde(flatten)]
    body: &'a B,
}

impl<B: WireType> WireType for InSession<'_, B> {
    fn shape() -> Shape {
        B::shape().with(Field::new::<String>("session"))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ReactionBody<'a> {
    message_id: String,
    reaction: &'a str,
}

wire_model!(request ReactionBody<'_> { message_id, reaction });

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

wire_model!(request SeenBody { chat_id, message_ids, participant });

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TypingBody {
    chat_id: String,
}

wire_model!(request TypingBody { chat_id });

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
        self.send_in_session(&TEXT, session, request).await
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
        self.send_in_session(&IMAGE, session, request).await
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
        self.send_in_session(&FILE, session, request).await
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
        self.send_in_session(&VIDEO, session, request).await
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
        self.send_in_session(&VOICE, session, request).await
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
        self.send_in_session(&REACTION, session, &body)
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
        let values = [session, &chat.to_string(), &message.canonical_string()];
        self.call(&EDIT, session_scope(session), &values)
            .body(request)
            .send()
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
        let values = [session, &chat.to_string(), &message.canonical_string()];
        self.call(&DELETE, session_scope(session), &values)
            .send()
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
        self.send_in_session(&SEEN, session, &body)
            .await
            .map(|IgnoredAny| ())
    }

    /// Shows "typing…" in a chat: `POST /api/startTyping`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn start_typing(&self, session: &str, chat: &ChatId) -> Result<(), ApiError> {
        self.typing(&START_TYPING, session, chat).await
    }

    /// Clears "typing…" in a chat: `POST /api/stopTyping`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn stop_typing(&self, session: &str, chat: &ChatId) -> Result<(), ApiError> {
        self.typing(&STOP_TYPING, session, chat).await
    }

    async fn typing(
        &self,
        endpoint: &'static EndpointSpec,
        session: &str,
        chat: &ChatId,
    ) -> Result<(), ApiError> {
        let body = TypingBody {
            chat_id: chat.to_string(),
        };
        self.send_in_session(endpoint, session, &body)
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
        self.call(&NEW_MESSAGE_ID, session_scope(session), &[session])
            .send()
            .await
    }

    /// A request to an endpoint that takes the session in its body.
    async fn send_in_session<B: Serialize, T: DeserializeOwned + WireType>(
        &self,
        endpoint: &'static EndpointSpec,
        session: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        self.call(endpoint, session_scope(session), &[])
            .body(&InSession { session, body })
            .send()
            .await
    }
}
