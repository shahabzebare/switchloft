//! The unified inbox, and marking a chat read (spec M3-08).

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ChatPage, ChatRef, ChatRowDto, InboxQuery};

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

/// The rows of `chats` that [`inbox`] lists for `q`, on any of its pages
/// (spec M3-09): by the same filter. Its cursor and limit don't count, even
/// a cursor that is no longer one. They come in the inbox's order, each
/// once. A chat that isn't listed, or that is gone, is left out. For a list
/// that places a chat that changed, as `ChatChanged` says, without reading
/// every page again.
///
/// # Errors
/// `InvalidInput` for more than 200 chats, a session or a chat that isn't
/// one, and `Store` when the database can't be read.
pub async fn chat_rows(q: InboxQuery, chats: Vec<ChatRef>) -> Result<Vec<ChatRowDto>, BridgeError> {
    BRIDGE.core()?.chat_rows(q, chats).await
}

/// Marks a chat read: its unread counts go to 0. Call it while the chat
/// shows in a focused window, when it has unread messages and again as new
/// ones come (spec M3-18, R2, R3). When the `privacy.send_read_receipts`
/// setting is on, as it is when it was never set, and the session is
/// working, the server sends read receipts too, at most once in 5 s per
/// chat. Receipts held back for the 5 s go only if the chat still shows in
/// a visible, focused window then, as `set_window_state` and
/// `set_window_focus` last said; otherwise the core sends them itself once
/// the chat shows again. A call while the last receipts cover the chat
/// (they are on their way or went, and no new message was stored since)
/// asks nothing. Receipts that fail are logged and cover nothing: the next
/// call tries again, at once or when its 5 s end.
///
/// # Errors
/// `InvalidInput` for a chat that isn't one, and `Store` when the database
/// failed.
pub async fn mark_read(chat: ChatRef) -> Result<(), BridgeError> {
    BRIDGE.core()?.mark_read(chat).await
}

/// "Mark as read on phone" (spec M3-18, R4): the server sends read receipts
/// for the chat now, whatever the `privacy.send_read_receipts` setting says.
/// Returns `false` when none can go: the session isn't working, the chat is
/// a status or a channel, or the session or its server isn't known here.
///
/// # Errors
/// `InvalidInput` for a chat that isn't one, `Store`, or what the server
/// answered.
pub async fn mark_read_on_phone(chat: ChatRef) -> Result<bool, BridgeError> {
    BRIDGE.core()?.mark_read_on_phone(chat).await
}
