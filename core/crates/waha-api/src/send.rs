//! The send endpoints and message actions (spec M1-06). Stubs for now: every
//! function fails without sending anything.

use waha_types::{ChatId, MessageId, WaMessage};

use crate::models::send::{
    EditMessageRequest, NewMessageId, SendFileRequest, SendResult, SendTextRequest,
    SendVideoRequest, SendVoiceRequest,
};
use crate::{ApiError, WahaClient};

const STUB: ApiError = ApiError::InvalidRequest {
    reason: "not implemented yet",
};

impl WahaClient {
    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn send_text(
        &self,
        _session: &str,
        _request: &SendTextRequest,
    ) -> Result<WaMessage, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn send_image(
        &self,
        _session: &str,
        _request: &SendFileRequest,
    ) -> Result<SendResult, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn send_file(
        &self,
        _session: &str,
        _request: &SendFileRequest,
    ) -> Result<SendResult, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn send_video(
        &self,
        _session: &str,
        _request: &SendVideoRequest,
    ) -> Result<SendResult, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn send_voice(
        &self,
        _session: &str,
        _request: &SendVoiceRequest,
    ) -> Result<SendResult, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn react(
        &self,
        _session: &str,
        _message: &MessageId,
        _reaction: &str,
    ) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn edit_message(
        &self,
        _session: &str,
        _chat: &ChatId,
        _message: &MessageId,
        _request: &EditMessageRequest,
    ) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn delete_message(
        &self,
        _session: &str,
        _chat: &ChatId,
        _message: &MessageId,
    ) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn send_seen(
        &self,
        _session: &str,
        _chat: &ChatId,
        _messages: &[MessageId],
        _participant: Option<&ChatId>,
    ) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn start_typing(&self, _session: &str, _chat: &ChatId) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn stop_typing(&self, _session: &str, _chat: &ChatId) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn new_message_id(&self, _session: &str) -> Result<NewMessageId, ApiError> {
        Err(STUB)
    }
}
