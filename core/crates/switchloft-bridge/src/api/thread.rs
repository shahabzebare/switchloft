//! A chat's messages: paging, and jumping to a message or a date (spec
//! M3-08).

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ChatRef, Cursor, Direction, MessageDto, MessagePage, MsgRef};

/// One page of a chat's messages, oldest first. Without a cursor, `Older`
/// is the newest page, read from the database at once, and the chat's
/// newest messages are fetched behind it: they come as events. An older
/// page that the database has only part of is fetched from the server
/// first, and can come back empty before the chat's start: page back from
/// its `older` again. `limit` is 1 to 500.
///
/// # Errors
/// `InvalidInput` for a chat or cursor that isn't one, or a cursor of
/// another chat (or of this chat named another way: see [`Cursor`]),
/// `NotFound` for a session that isn't stored, and `Store`. A
/// server that can't be reached is no error: the page has what is stored.
pub async fn messages(
    chat: ChatRef,
    cursor: Option<Cursor>,
    dir: Direction,
    limit: u32,
) -> Result<MessagePage, BridgeError> {
    BRIDGE.core()?.messages(chat, cursor, dir, limit).await
}

/// Up to `radius` stored messages on each side of `msg`, and `msg` itself,
/// oldest first, with cursors both ways: for a jump to a message. `radius`
/// is at most 250.
///
/// # Errors
/// `NotCached` when the chat has no such stored message, and `InvalidInput`
/// for a chat or message that isn't one, or a message of another session.
pub async fn messages_around(
    chat: ChatRef,
    msg: MsgRef,
    radius: u32,
) -> Result<MessagePage, BridgeError> {
    BRIDGE.core()?.messages_around(chat, msg, radius).await
}

/// The messages of `pks` stored in `chat`, the same `MessageDto`s that
/// [`messages`] returns for them, in the chat's order, oldest first, each
/// once (spec M3-10, R10): for a thread that reads the messages a
/// `MessagesChanged` names, the ones it shows and the ones it doesn't know
/// yet, without paging again. A row id of another chat, or of no message,
/// is left out. At most 200 row ids: a list of 500 takes three calls.
///
/// # Errors
/// `InvalidInput` for more than 200 row ids, checked before anything else,
/// or for a chat that isn't one, and `Store`.
pub async fn message_rows(chat: ChatRef, pks: Vec<i64>) -> Result<Vec<MessageDto>, BridgeError> {
    BRIDGE.core()?.message_rows(chat, pks).await
}

/// The chat's first message sent at or after `ts`, for a jump to a date.
/// When the database doesn't reach back that far, the chat's history is
/// fetched back to it first. None when no message is that new.
///
/// # Errors
/// `Cancelled` when a newer call for the same chat took over, and the
/// errors of [`messages`].
pub async fn message_at_or_after(chat: ChatRef, ts: i64) -> Result<Option<MsgRef>, BridgeError> {
    BRIDGE.core()?.message_at_or_after(chat, ts).await
}
