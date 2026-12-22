//! The unified inbox, and marking a chat read (spec M3-08).

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ChatPage, ChatRef, InboxQuery};

/// One page of the inbox, as it is stored: nothing is asked of a server.
/// The chats come newest first; status updates and channels are never in
/// it. Ask for the next page with [`ChatPage::next`].
///
/// # Errors
/// `InvalidInput` for a session or cursor that isn't one, and `Store` when
/// the database can't be read.
pub async fn inbox(q: InboxQuery) -> Result<ChatPage, BridgeError> {
    BRIDGE.core()?.inbox(q).await
}

/// Marks a chat read: its unread counts go to 0. When the
/// `privacy.send_read_receipts` setting is on, as it is when it was never
/// set, and the session is working, the server sends read receipts too.
///
/// # Errors
/// `InvalidInput` for a chat that isn't one, `Store`, or what the server
/// answered to the receipts. The counts were reset unless it is `Store`.
pub async fn mark_read(chat: ChatRef) -> Result<(), BridgeError> {
    BRIDGE.core()?.mark_read(chat).await
}
