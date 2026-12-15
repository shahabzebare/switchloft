//! Models of the chats and messages endpoints (spec M1-05; research
//! receiving §5.1).

use serde::Deserialize;
use serde_json::Value;

/// One row of the chats overview.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatSummary {
    /// The chat id, as sent.
    pub id: String,
    /// The chat's name.
    #[serde(skip)]
    pub name: Option<String>,
    /// A link to the chat's picture.
    #[serde(skip)]
    pub picture: Option<String>,
    /// The newest message.
    #[serde(skip)]
    pub last_message: Option<Value>,
    /// `_chat`: the engine's raw chat object.
    #[serde(skip)]
    pub chat: Option<Value>,
}

/// The params of a message history request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagesQuery {
    /// How many messages to return.
    pub limit: u32,
    /// How many messages to skip.
    pub offset: Option<u32>,
    /// The field to sort by.
    pub sort_by: Option<MessagesSortBy>,
    /// The sort direction.
    pub sort_order: Option<SortOrder>,
    /// Only messages sent at or before this time.
    pub timestamp_lte: Option<i64>,
    /// Only messages sent at or after this time.
    pub timestamp_gte: Option<i64>,
    /// Whether the server downloads media first.
    pub download_media: bool,
}

impl MessagesQuery {
    /// A query for `limit` messages.
    pub fn new(limit: u32) -> Self {
        Self {
            limit,
            offset: None,
            sort_by: None,
            sort_order: None,
            timestamp_lte: None,
            timestamp_gte: None,
            download_media: false,
        }
    }
}

/// What message history is sorted by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessagesSortBy {
    /// `timestamp`
    Timestamp,
    /// `messageTimestamp`
    MessageTimestamp,
}

/// A sort direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortOrder {
    /// `asc`
    Asc,
    /// `desc`
    Desc,
}

/// The answer to marking a chat's messages as read.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ReadMessages {
    /// The ids of the messages marked as read.
    pub ids: Vec<String>,
}
