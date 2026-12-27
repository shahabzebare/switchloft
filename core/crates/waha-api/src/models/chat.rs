//! Models of the chats and messages read endpoints (spec M1-05; research
//! receiving §5.1 and §9).

use serde::Deserialize;
use serde_json::Value;
use waha_types::wire_model;

use super::null_as_default;

/// `ChatSummary`: one row of the chats overview.
///
/// It has no unread count and no archived, pinned or muted flag: those exist
/// only in the engine's own `_chat`, if at all (research receiving §9, item
/// 15). Unknown fields are ignored.
///
/// **Privacy:** `Debug` prints names, phone numbers and message text. Never
/// log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    /// The chat id, as sent. The core parses it with
    /// [`ChatId::parse`](waha_types::ChatId::parse).
    pub id: String,
    /// The chat's name, when the server knows one.
    pub name: Option<String>,
    /// A link to the chat's picture, when it has one the server knows.
    pub picture: Option<String>,
    /// The newest message, as sent. It never carries media (research
    /// receiving §9, item 7), and the API leaves its shape open.
    pub last_message: Option<Value>,
    /// `_chat`: the engine's raw chat object, different for each engine.
    #[serde(rename = "_chat")]
    pub chat: Option<Value>,
}

wire_model!(response ChatSummary { id, name, picture, last_message, chat = "_chat" });

/// The params of [`WahaClient::chat_messages`](crate::WahaClient::chat_messages).
///
/// # Examples
///
/// The page before the oldest message the app has, newest first:
///
/// ```
/// use waha_api::{MessagesQuery, SortOrder};
///
/// let query = MessagesQuery {
///     sort_order: Some(SortOrder::Desc),
///     timestamp_lte: Some(1_666_943_582),
///     ..MessagesQuery::new(50)
/// };
/// assert!(!query.download_media);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessagesQuery {
    /// How many messages to return. Always sent: the API requires it.
    pub limit: u32,
    /// How many messages to skip.
    pub offset: Option<u32>,
    /// What to sort by. The server sorts by `timestamp` when `None`.
    pub sort_by: Option<MessagesSortBy>,
    /// Which end comes first.
    pub sort_order: Option<SortOrder>,
    /// `filter.timestamp.lte`: only messages sent at or before this time, in
    /// Unix seconds. Inclusive, so paging back from the oldest known message
    /// returns that message again.
    pub timestamp_lte: Option<i64>,
    /// `filter.timestamp.gte`: only messages sent at or after this time, in
    /// Unix seconds. Inclusive, like [`Self::timestamp_lte`].
    pub timestamp_gte: Option<i64>,
    /// Whether the server downloads each message's media before it answers.
    /// Always sent, because the server's own default
    /// (`WAHA_API_DOWNLOAD_MEDIA`) is `true` unless its owner changed it.
    /// With `true`, the request reaches WhatsApp (spec M3-19, R3).
    pub download_media: bool,
}

impl MessagesQuery {
    /// A query for `limit` messages: no offset, sorting or time filter, and
    /// no media download.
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

/// `sortBy` of a message history request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessagesSortBy {
    /// `timestamp`, the server's default.
    Timestamp,
    /// `messageTimestamp`
    MessageTimestamp,
}

impl MessagesSortBy {
    /// The value as the API spells it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            MessagesSortBy::Timestamp => "timestamp",
            MessagesSortBy::MessageTimestamp => "messageTimestamp",
        }
    }
}

/// `sortOrder` of a list request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SortOrder {
    /// `asc`: the smallest (oldest) first.
    Asc,
    /// `desc`: the largest (newest) first.
    Desc,
}

impl SortOrder {
    /// The value as the API spells it.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            SortOrder::Asc => "asc",
            SortOrder::Desc => "desc",
        }
    }
}

/// The answer of [`WahaClient::read_chat`](crate::WahaClient::read_chat).
///
/// **Privacy:** message ids contain phone numbers. Never log it at `info` or
/// above.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ReadMessages {
    /// The ids of the messages that were marked as read, as sent. Empty when
    /// there was nothing to mark (also when the server sends `null`, which
    /// is how Go writes an empty list), or when the server didn't say.
    #[serde(default, deserialize_with = "null_as_default")]
    pub ids: Vec<String>,
}

wire_model!(response ReadMessages { ids });
