//! The inbox and its threads, as the UI reads them (spec M3-08; Plan §4.10).
//!
//! Everything here reads SQLite first: the store is the source of truth, and
//! WAHA is asked only for what it lacks (Plan §2).
//!
//! **Privacy:** what passes through here is message text, names and phone
//! numbers. Nothing of it is logged.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use switchloft_store::StoreError;
use tokio::sync::watch;
use tokio::task::AbortHandle;
use waha_types::{Ack, ChatId, MessageId, SessionKey};

use crate::caps::Caps;
use crate::events::{Changes, ChatRef};
use crate::sleep::Clock;
use crate::sync::SyncError;
use crate::sync::engine::SyncEngine;
use crate::sync::kinds::MessageKind;
use crate::sync::remote::{Remote, RemoteError};

pub use switchloft_store::repo::Direction;
pub use switchloft_store::repo::chats::ChatCursor;
pub use switchloft_store::repo::messages::{MessageCursor, MessagePk};

/// The most chats one inbox page has (R2).
pub const MAX_INBOX_LIMIT: u32 = 200;

/// The most messages on each side of a message that a jump reads (R4).
pub const MAX_RADIUS: u32 = 250;

/// How many older messages a jump to a date asks for at a time (R5).
pub const JUMP_PAGE: u32 = 100;

/// The setting that says whether marking a chat read sends read receipts
/// (R8): a JSON bool, `true` when it isn't set.
pub const SEND_READ_RECEIPTS: &str = "privacy.send_read_receipts";

/// Which chats an inbox page lists, and from where (R2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InboxQuery {
    /// Only these sessions' chats; every session's when empty.
    pub sessions: Vec<SessionKey>,
    /// Only chats with unread messages.
    pub unread_only: bool,
    /// Only groups.
    pub groups_only: bool,
    /// Only chats with the label of this WAHA id.
    pub label_id: Option<String>,
    /// `true` lists only archived chats; `false` leaves them out.
    pub archived: bool,
    /// Where the last page ended; the first page without one.
    pub cursor: Option<ChatCursor>,
    /// How many chats, from 1 to [`MAX_INBOX_LIMIT`]: more is capped, 0 is 1.
    pub limit: u32,
}

/// One page of the inbox.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatPage {
    /// The chats, newest last message first.
    pub items: Vec<ChatRow>,
    /// Where the next page starts: `None` when this is the last.
    pub next: Option<ChatCursor>,
}

/// What a chat is, by its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatKind {
    /// One person, by phone number or by LID.
    Direct,
    /// A group.
    Group,
    /// A channel (`@newsletter`).
    Channel,
    /// A broadcast list.
    Broadcast,
    /// Status updates (`status@broadcast`).
    Status,
}

/// One row of the inbox (R6).
///
/// **Privacy:** it holds names, phone numbers and message text. Never log
/// its `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatRow {
    /// The chat, by the id the store keeps it under.
    pub chat: ChatRef,
    /// What it is.
    pub kind: ChatKind,
    /// Its name as the list shows it: see [`display_name`].
    pub display_name: String,
    /// The avatar's file. `None` until the avatar cache stores one.
    pub avatar_path: Option<String>,
    /// The session's color: an index into the six session colors.
    pub session_color: Option<u8>,
    /// The last message's time, in Unix seconds; 0 without one.
    pub last_ts: i64,
    /// The last message, when one is known.
    pub preview: Option<Preview>,
    /// Unread messages, counted locally.
    pub unread: u32,
    /// Unread mentions of the account, counted locally.
    pub unread_mentions: u32,
    /// Archived in the app.
    pub archived: bool,
    /// Muted now.
    pub muted: bool,
}

/// A chat's last message, as the inbox row shows it (R6).
///
/// **Privacy:** it holds message text. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    /// What it is.
    pub kind: MessageKind,
    /// Its text or caption.
    pub text: Option<String>,
    /// Whether the account sent it.
    pub from_me: bool,
    /// Who sent it, in a group, when it isn't the account.
    pub sender_name: Option<String>,
    /// Its ticks.
    pub ack: Option<Ack>,
    /// Whether it was deleted for everyone.
    pub revoked: bool,
}

/// A person, and the name the UI shows for them.
///
/// **Privacy:** the id holds a phone number. Never log it at `info` or
/// above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// The person's id, as the store keeps it.
    pub id: ChatId,
    /// See [`display_name`].
    pub display_name: String,
}

/// Names a stored message: its session and full id.
///
/// **Privacy:** the id holds a phone number. Never log it at `info` or
/// above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageRef {
    /// The session it is stored in.
    pub session: SessionKey,
    /// Its full id.
    pub id: MessageId,
}

/// One page of a thread (R3, R4), oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessagePage {
    /// The messages, oldest first by `(ts, pk)`.
    pub items: Vec<MessageView>,
    /// Where to page back from with [`Direction::Older`]: `None` when
    /// nothing older is stored and the chat's history reached its start.
    pub older: Option<MessageCursor>,
    /// Where to page on from with [`Direction::Newer`]: `None` when nothing
    /// newer is stored. Newer messages come as events too.
    pub newer: Option<MessageCursor>,
}

/// A message as the thread shows it (R7).
///
/// **Privacy:** it holds message text, names and phone numbers. Never log
/// its `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageView {
    /// The row id.
    pub pk: MessagePk,
    /// The full id.
    pub id: MessageId,
    /// Whether the account sent it.
    pub from_me: bool,
    /// Who sent it: the account for its own, else the stored sender.
    /// `None` when that isn't known, as for a system line.
    pub sender: Option<Person>,
    /// When it was sent, in Unix seconds.
    pub ts: i64,
    /// What it is.
    pub kind: MessageKind,
    /// Its text or caption.
    pub body: Option<String>,
    /// Whom it mentions. Empty until an engine's adapter reads them (#210).
    pub mentions: Vec<Person>,
    /// Its ticks.
    pub ack: Option<Ack>,
    /// Whether sending it failed (`ERROR`).
    pub failed: bool,
    /// Whether it was edited.
    pub edited: bool,
    /// Whether it was deleted for everyone.
    pub revoked: bool,
    /// The message it answers.
    pub quoted: Option<Quoted>,
    /// Its reactions, one per emoji, in the order they first came.
    pub reactions: Vec<ReactionCount>,
    /// Its media, when it has some.
    pub media: Option<MediaInfo>,
}

/// The message a message answers (R7).
///
/// **Privacy:** it holds message text. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quoted {
    /// The quoted message, when it is stored in the same chat.
    pub msg: Option<MessageRef>,
    /// Who sent it, when that is known.
    pub sender_name: Option<String>,
    /// Its text.
    pub body: Option<String>,
    /// What it is.
    pub kind: MessageKind,
}

/// One emoji's reactions to a message (R7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionCount {
    /// The emoji.
    pub emoji: String,
    /// How many reacted with it.
    pub count: u32,
    /// Whether the account is one of them.
    pub mine: bool,
}

/// A message's media (R7). Only local files: never a URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaInfo {
    /// The MIME type WAHA sent.
    pub mime: Option<String>,
    /// The file name WAHA sent, for documents.
    pub filename: Option<String>,
    /// The size in bytes. `None` until the media cache has the file (#75).
    pub size: Option<i64>,
    /// The width in pixels. Like `size`.
    pub width: Option<u32>,
    /// The height in pixels. Like `size`.
    pub height: Option<u32>,
    /// How long it plays. Like `size`.
    pub duration_ms: Option<i64>,
    /// Whether the file is here.
    pub state: MediaState,
    /// The cached file. Like `size`.
    pub path: Option<String>,
    /// The cached thumbnail. Like `size`.
    pub thumb_path: Option<String>,
}

/// Whether a message's media file is here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaState {
    /// Not downloaded yet.
    NotDownloaded,
    /// In the cache: see [`MediaInfo::path`].
    Ready,
    /// The server couldn't download it.
    Failed,
}

/// Why a read of the inbox or a thread failed.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum InboxError {
    /// The message isn't stored in the chat (R4).
    #[error("the message isn't cached")]
    NotCached,
    /// A newer jump in the same chat took over (R5).
    #[error("a newer jump in the chat took over")]
    Cancelled,
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// Paging the history failed, or the session isn't stored.
    #[error(transparent)]
    Sync(#[from] SyncError),
    /// The read receipts weren't sent (R8). The counts were reset.
    #[error(transparent)]
    Remote(#[from] RemoteError),
}

/// The name the UI shows for `id` (R6, R7): `name`, a stored name, when
/// there is one, then the phone number of a `@c.us` id with a `+`, then the
/// user part of any other id, which is the short form of a LID.
///
/// Research contacts §8.1's order is saved name, `~pushname`, formatted
/// phone, short LID. No contact is stored yet: the name is the chat's, or
/// the account's own for itself.
pub fn display_name(_id: &ChatId, _name: Option<&str>) -> String {
    String::new()
}

/// The inbox and its threads.
pub(crate) struct Inbox {
    changes: Changes,
    sync: SyncEngine,
    caps: Arc<Caps>,
    remote: Arc<dyn Remote>,
    clock: Arc<dyn Clock>,
    /// The head refresh that runs for each chat.
    heads: Arc<Mutex<Heads>>,
    /// The jump that runs for each chat.
    jumps: Arc<Mutex<Jumps>>,
}

/// The head refreshes that run, by chat.
#[derive(Default)]
struct Heads {
    /// The number of the last one started.
    last: u64,
    running: HashMap<ChatRef, Head>,
}

/// One chat's head refresh.
struct Head {
    /// Its number.
    id: u64,
    /// `true` once it is over.
    done: watch::Receiver<bool>,
    task: AbortHandle,
}

/// The jumps that run, by chat.
#[derive(Default)]
struct Jumps {
    /// The number of the last one started.
    last: u64,
    /// Each chat's newest: its number, and how to cancel it.
    running: HashMap<ChatRef, (u64, watch::Sender<bool>)>,
}

impl Drop for Inbox {
    fn drop(&mut self) {
        let heads = self.heads.lock().unwrap_or_else(PoisonError::into_inner);
        for head in heads.running.values() {
            head.task.abort();
        }
    }
}

impl Inbox {
    /// Reads through `changes`, pages history through `sync`, asks `caps`
    /// whether a session can mark a chat read, and `remote` to do it.
    pub(crate) fn new(
        changes: Changes,
        sync: SyncEngine,
        caps: Arc<Caps>,
        remote: Arc<dyn Remote>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            changes,
            sync,
            caps,
            remote,
            clock,
            heads: Arc::default(),
            jumps: Arc::default(),
        }
    }

    /// One page of the inbox (R2, R6).
    pub(crate) async fn inbox(&self, _query: InboxQuery) -> Result<ChatPage, InboxError> {
        Ok(ChatPage::default())
    }

    /// One page of a thread (R3).
    pub(crate) async fn messages(
        &self,
        _chat: ChatRef,
        _cursor: Option<MessageCursor>,
        _direction: Direction,
        _limit: u32,
    ) -> Result<MessagePage, InboxError> {
        Ok(MessagePage::default())
    }

    /// The messages around one (R4).
    pub(crate) async fn messages_around(
        &self,
        _chat: ChatRef,
        _id: MessageId,
        _radius: u32,
    ) -> Result<MessagePage, InboxError> {
        Ok(MessagePage::default())
    }

    /// The first message at or after a time (R5).
    pub(crate) async fn message_at_or_after(
        &self,
        _chat: ChatRef,
        _ts: i64,
    ) -> Result<Option<MessageRef>, InboxError> {
        Ok(None)
    }

    /// Marks a chat read (R8).
    pub(crate) async fn mark_read(&self, _chat: ChatRef) -> Result<(), InboxError> {
        Ok(())
    }

    /// Returns once no head refresh of `chat` runs.
    #[cfg(test)]
    pub(crate) async fn head_settled(&self, _chat: &ChatRef) {}
}
