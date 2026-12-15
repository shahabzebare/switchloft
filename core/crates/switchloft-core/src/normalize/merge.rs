//! Learning pairs and merging the threads they link (stub).

use switchloft_store::repo::chats::StoredChat;

use crate::events::ChatRef;

/// Two threads of one person that became one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeOutcome {
    /// The chat that is gone.
    pub removed: ChatRef,
    /// The chat everything is in now.
    pub survivor: StoredChat,
}
