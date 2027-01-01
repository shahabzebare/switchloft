//! Sending messages (spec M4-01): a send shows at once, and goes out when
//! its session can send.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ChatRef, OutgoingDraftDto};

/// Sends a message to `chat`. It is stored at once, as sending, and a
/// `MessagesChanged` of the chat tells it before anything goes to the
/// server; later ones tell its ticks, or that it failed. A send that
/// WhatsApp refuses for a restriction also comes as `SendRestricted`.
/// Returns the send's temp id, for [`retry_send`] and [`cancel_send`].
///
/// # Errors
/// `InvalidInput` for a chat or quoted message that isn't one, a quoted
/// message of another session, or a mention that isn't `all` or a user's id;
/// `NotFound` for a session that isn't stored; and `Store`.
pub async fn send(chat: ChatRef, draft: OutgoingDraftDto) -> Result<String, BridgeError> {
    BRIDGE.core()?.send(chat, draft).await
}

/// Sends a failed send again, from its first try.
///
/// # Errors
/// `InvalidInput` for a temp id that isn't one or isn't a send's, or a send
/// that didn't fail; and `Store`.
pub async fn retry_send(temp_id: String) -> Result<(), BridgeError> {
    BRIDGE.core()?.retry_send(temp_id).await
}

/// Drops a send that waits or failed, with its message: a
/// `MessagesChanged` of the chat tells it. A send that the last run left on
/// its way can be dropped too while its session can't send yet: no request
/// of it is in flight.
///
/// # Errors
/// `InvalidInput` for a temp id that isn't one or isn't a send's, or a send
/// that may be on its way now or went out; and `Store`.
pub async fn cancel_send(temp_id: String) -> Result<(), BridgeError> {
    BRIDGE.core()?.cancel_send(temp_id).await
}
