//! Avatars (spec M3-17): profile pictures of what the UI shows, as local
//! files. A chat row's `avatar_path` is its file; until there is one, draw
//! the placeholder.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ChatRef};

/// Fetches, in the background, the avatars of `chats`, what the lists show
/// now, once scrolling has stopped; at most 200. One fetched in the last
/// 24 h, also one that found no picture, isn't asked for again, nor one
/// whose fetch failed a moment ago. Each call replaces the one before: the
/// chats of an earlier call that haven't started and aren't in `chats` are
/// dropped, so when two lists show at once, pass the rows of both. Each chat
/// whose picture changed comes as `ChatChanged`: read its row with
/// `chat_rows`.
///
/// # Errors
/// `InvalidInput` when one of `chats` isn't a chat: nothing is fetched then.
pub async fn ensure_avatars(chats: Vec<ChatRef>) -> Result<(), BridgeError> {
    BRIDGE.core()?.ensure_avatars(chats)
}

/// Asks WhatsApp for the chat's new picture, skipping WAHA's 24 h cache,
/// when the user asks for it. At most once per chat in 10 minutes.
///
/// # Errors
/// `Cooldown`, with `retry_after_secs`, within 10 minutes of the chat's last
/// refresh: nothing is asked then. `InvalidInput` for a chat that has no
/// picture (a channel, the status chat) or isn't one, `Unreachable` when the
/// server isn't connected, and `Server` when the server failed.
pub async fn refresh_avatar(chat: ChatRef) -> Result<(), BridgeError> {
    BRIDGE.core()?.refresh_avatar(chat).await
}
