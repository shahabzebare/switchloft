//! The chats and messages read endpoints (spec M1-05). Stubs for now: every
//! function fails without sending anything.

use waha_types::{ChatId, MessageId, WaMessage};

use crate::models::chat::{ChatSummary, MessagesQuery, ReadMessages};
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
    pub async fn chats_overview(
        &self,
        _session: &str,
        _limit: u32,
        _offset: u32,
        _ids: &[ChatId],
    ) -> Result<Vec<ChatSummary>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn chat_messages(
        &self,
        _session: &str,
        _chat: &ChatId,
        _query: &MessagesQuery,
    ) -> Result<Vec<WaMessage>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn message(
        &self,
        _session: &str,
        _chat: &ChatId,
        _id: &MessageId,
        _download_media: bool,
    ) -> Result<WaMessage, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn all_messages(
        &self,
        _session: &str,
        _timestamp_gte: i64,
        _limit: u32,
        _offset: u32,
    ) -> Result<Vec<WaMessage>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn message_by_bare_id(
        &self,
        _session: &str,
        _bare_id: &str,
    ) -> Result<WaMessage, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn read_chat(
        &self,
        _session: &str,
        _chat: &ChatId,
        _messages: Option<u32>,
        _days: Option<u32>,
    ) -> Result<ReadMessages, ApiError> {
        Err(STUB)
    }
}
