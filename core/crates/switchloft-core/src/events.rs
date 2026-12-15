//! What the core tells the UI (Plan §4.10, `UiEvent`).
//!
//! Only the variants something sends so far. The bridge maps them to its
//! DTOs and coalesces them into batches (#36); each later task adds the
//! variants it needs.

use switchloft_store::repo::chats::StoredChat;
use waha_types::{ChatId, SessionKey};

/// One chat of one session. A chat id alone doesn't name a chat: two
/// sessions can talk to the same person.
///
/// **Privacy:** the id holds a phone number. Never log this type's `Debug`
/// output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChatRef {
    /// The session.
    pub session: SessionKey,
    /// The chat in it.
    pub chat_id: ChatId,
}

/// A change the UI shows. It is sent after the change is committed, so a
/// listener that reads the store finds it there.
///
/// **Privacy:** it holds phone numbers, names and drafts. Never log its
/// `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEvent {
    /// These chats are new or changed.
    ChatsUpsert {
        /// The chats as they are stored now.
        chats: Vec<StoredChat>,
    },
    /// This chat is gone.
    ChatRemoved {
        /// The chat that is gone.
        chat: ChatRef,
        /// The chat of the same person that its messages are in now. A view
        /// that shows the old one switches to it.
        merged_into: Option<ChatRef>,
    },
}
