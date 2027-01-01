//! The inbox and its threads, as the UI reads them (spec M3-08; Plan §4.10).
//!
//! Everything here reads SQLite first: the store is the source of truth, and
//! WAHA is asked only for what it lacks (Plan §2).
//!
//! **The inbox** ([`InboxQuery`], R2) pages the stored chats newest first by
//! `(last_ts, pk)`, without status updates and channels. Each row (R6) has
//! the chat's name, its session's color, the last stored message as its
//! preview, or the overview's `lastMessage` while none is stored, and the
//! local unread counts.
//!
//! **A thread** (R3) pages a chat's messages by `(ts, ord, pk)`, oldest
//! first on every page. Older pages go through
//! [`SyncEngine::history_page`], which asks WAHA for what the store lacks.
//! The newest page starts the chat's head refresh in the background, which
//! calls [`SyncEngine::refresh_head`] until it reaches the stored messages
//! (the note on #71 from M3-06b). Until then the store can have a hole
//! under the newest pages, so a page that the store can't fill without
//! crossing it, going down from above it or up from under it, or around a
//! message, waits for the refresh first.
//!
//! **Jumps.** [`Inbox::messages_around`] reads around a stored message
//! (R4). [`Inbox::message_at_or_after`] finds the first message from a time
//! (R5), and pages history back to it when the store doesn't reach that far:
//! history stays contiguous, so each chat needs one pair of cursors. A newer
//! jump in the same chat cancels the older one.
//!
//! **Mark read** (R8) resets the chat's counts, and sends read receipts
//! when the user's [`SEND_READ_RECEIPTS`] setting and the session allow it.
//!
//! **Names** (R6, R7) are a chat's stored name, then the phone number, then
//! the LID's number: see [`display_name`].
//!
//! **Nothing secret** (R9): no key, no server URL and no media URL is in
//! anything here. A message's payload is read for its media's type and name
//! and its quote's sender only. Its media's file, when the cache has it, is
//! a local path (spec M3-12).
//!
//! **Privacy:** what passes through here is message text, names and phone
//! numbers. Nothing of it is logged.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use serde_json::Value;
use switchloft_media::cache::{ContentHash, Variant};
use switchloft_store::repo::chats::{self, Chat, HeadCursor, InboxFilter, StoredChat};
use switchloft_store::repo::media as media_repo;
use switchloft_store::repo::messages::{self, Message, StoredMessage};
use switchloft_store::repo::{MAX_PAGE_LIMIT, aliases, reactions, servers, sessions, settings};
use switchloft_store::{ReadConn, StoreError};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tracing::Instrument;
use waha_types::{
    Ack, ChatId, Engine, MessageId, ServerId, SessionKey, SessionStatus, WaMedia, WaMessage,
    WaReplyTo,
};

use crate::caps::{Action, Capability, Caps, ServerFacts, SessionFacts};
use crate::events::{Changes, ChatRef};
use crate::media::MediaLookup;
use crate::normalize::without_device;
use crate::sleep::{Clock, unix_ms};
use crate::sync::SyncError;
use crate::sync::engine::SyncEngine;
use crate::sync::kinds::{self, MessageKind};
use crate::sync::remote::{Remote, RemoteError};
use crate::unread;

pub use switchloft_store::repo::Direction;
/// Where an inbox page goes on.
pub use switchloft_store::repo::chats::ChatCursor;
/// A chat's row id: with `last_ts`, the inbox's order (spec M3-09, R11).
pub use switchloft_store::repo::chats::ChatPk;
/// Whether the inbox can list a chat of this id at all (spec M3-08, R2;
/// used for M3-09, R11).
pub use switchloft_store::repo::chats::listed_in_inbox;
pub use switchloft_store::repo::messages::{MessageCursor, MessagePk};

/// The most chats one inbox page has (R2).
pub const MAX_INBOX_LIMIT: u32 = 200;

/// The most messages on each side of a message that a jump reads (R4).
pub const MAX_RADIUS: u32 = 250;

/// How many older messages a jump to a date asks for at a time (R5).
pub const JUMP_PAGE: u32 = 100;

/// The most messages one [`Inbox::message_rows`] call reads (spec M3-10,
/// R10).
pub const MAX_MESSAGE_ROWS: usize = 200;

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
    /// The chat's number in this computer's store. With `last_ts` it is the
    /// inbox's order, both descending (newest first, then the higher `pk`).
    /// It means nothing else.
    pub pk: ChatPk,
    /// What it is.
    pub kind: ChatKind,
    /// Its name as the list shows it: see [`display_name`].
    pub display_name: String,
    /// The avatar's file on this computer (spec M3-17, R4). `None` until
    /// one is fetched, when the chat has no picture, or when the cache has
    /// evicted it: `ensure_avatars` fetches it again.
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
    /// The messages, oldest first by `(ts, ord, pk)`.
    pub items: Vec<MessageView>,
    /// Where to page back from with [`Direction::Older`]: `None` when
    /// nothing older is stored and the chat's history reached its start. An
    /// older page can be empty short of the start, as when WAHA can't be
    /// reached: page back from here again.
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
///
/// **Privacy:** its people hold phone numbers. Never log its `Debug` output
/// at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReactionCount {
    /// The emoji.
    pub emoji: String,
    /// How many reacted with it.
    pub count: u32,
    /// Whether the account is one of them.
    pub mine: bool,
    /// The others who reacted with it, with the names the thread shows
    /// (spec M3-11, R7): oldest first, and first of all those WAHA gave no
    /// time. Never the account when its ids are known: that is [`mine`].
    /// A session without them lists the account here too.
    ///
    /// [`mine`]: Self::mine
    pub people: Vec<Person>,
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
    /// The server couldn't download it. Asking for it again tries again.
    Failed,
    /// The server can't download media at all, as a CORE server before
    /// 2026.6.1 (spec M3-12, design notes). Nothing is fetched.
    Unavailable,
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
    /// More chats were asked for than [`Inbox::chat_rows`] reads at once
    /// (spec M3-09, R11).
    #[error("at most {MAX_INBOX_LIMIT} chats at a time")]
    TooManyChats,
    /// More messages were asked for than [`Inbox::message_rows`] reads at
    /// once (spec M3-10, R10).
    #[error("at most {MAX_MESSAGE_ROWS} messages at a time")]
    TooManyMessages,
}

/// The name the UI shows for `id` (R6, R7): `name`, a stored name, when
/// there is one, then the phone number of a `@c.us` id with a `+`, then the
/// user part of any other id, which is the short form of a LID.
///
/// Research contacts §8.1's order is saved name, `~pushname`, formatted
/// phone, short LID. No contact is stored yet: the name is a chat's, which
/// is a group's subject or WAHA's name for a person, or the account's own
/// for itself.
pub fn display_name(id: &ChatId, name: Option<&str>) -> String {
    if let Some(name) = name.map(str::trim).filter(|name| !name.is_empty()) {
        return name.to_owned();
    }
    match id {
        ChatId::Contact(user) if is_number(user.as_str()) => format!("+{}", user.as_str()),
        ChatId::Contact(user)
        | ChatId::Lid(user)
        | ChatId::Group(user)
        | ChatId::Newsletter(user)
        | ChatId::Broadcast(user) => user.as_str().to_owned(),
        ChatId::Status => id.to_string(),
    }
}

/// The store's filter of an inbox query, and its cursor and limit: one
/// filter for [`Inbox::inbox`] and [`Inbox::chat_rows`] (spec M3-09, R11).
fn inbox_filter(query: InboxQuery) -> (InboxFilter, Option<ChatCursor>, u32) {
    let InboxQuery {
        sessions,
        unread_only,
        groups_only,
        label_id,
        archived,
        cursor,
        limit,
    } = query;
    let filter = InboxFilter {
        sessions,
        unread_only,
        groups_only,
        label_id,
        archived,
    };
    (filter, cursor, limit)
}

/// Whether `text` is a number: digits only.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// What a chat is, by its id.
fn chat_kind(id: &ChatId) -> ChatKind {
    match id {
        ChatId::Contact(_) | ChatId::Lid(_) => ChatKind::Direct,
        ChatId::Group(_) => ChatKind::Group,
        ChatId::Newsletter(_) => ChatKind::Channel,
        ChatId::Status => ChatKind::Status,
        ChatId::Broadcast(user) if user.as_str() == "status" => ChatKind::Status,
        ChatId::Broadcast(_) => ChatKind::Broadcast,
    }
}

/// Whether marking a chat read sends receipts, by the stored setting (R8):
/// yes when it isn't set. Anything but `true` keeps them back.
fn sends_receipts(setting: Option<&Value>) -> bool {
    setting.is_none_or(|value| *value == Value::Bool(true))
}

/// Whether a page has messages on both sides of the hole that a head
/// refresh going on at `head` left under the newest pages (the note on #71
/// from M3-06b): it would cross the hole without a sign. `from` is the time
/// the page was read from, past its rows, which counts as one of them:
/// `None` for a page around a message, which has the message. While the
/// refresh goes on, every message above the hole is newer than
/// `head.newest`, and one of that second may be under it.
fn spans_hole(head: Option<HeadCursor>, from: Option<i64>, rows: &[StoredMessage]) -> bool {
    let Some(head) = head else {
        return false;
    };
    let mut times = rows.iter().map(|row| row.message.ts).chain(from);
    let above = times.clone().any(|ts| ts > head.newest);
    above && times.any(|ts| ts <= head.newest)
}

/// The page size of a thread: 1 to 500.
fn page_limit(limit: u32) -> u32 {
    limit.clamp(1, u32::try_from(MAX_PAGE_LIMIT).unwrap_or(u32::MAX))
}

/// A poisoned lock is recovered: every change is a few map writes.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The inbox and its threads. See the module docs.
pub(crate) struct Inbox {
    changes: Changes,
    sync: SyncEngine,
    caps: Arc<Caps>,
    /// What a message's media state is read from (spec M3-12).
    media: MediaLookup,
    remote: Arc<dyn Remote>,
    clock: Arc<dyn Clock>,
    /// The head refresh that runs for each chat.
    heads: Arc<Mutex<Heads>>,
    /// The jump that runs for each chat.
    jumps: Arc<Mutex<Jumps>>,
    /// What the next older page waits for after its check for a hole,
    /// before its read: a test's race.
    #[cfg(test)]
    pause_before_read: Pause,
    /// What the next older page waits for after it read its rows, before it
    /// checks them for a hole: a test's race.
    #[cfg(test)]
    pause_after_read: Pause,
}

/// What a test makes a page wait for, once.
#[cfg(test)]
type Pause = Mutex<Option<std::pin::Pin<Box<dyn Future<Output = ()> + Send>>>>;

/// Waits for what a test set in `pause`, if it set something.
#[cfg(test)]
async fn paused(pause: &Pause) {
    let pause = lock(pause).take();
    if let Some(pause) = pause {
        pause.await;
    }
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
    /// `true` once it is over. A refresh that was aborted drops the sender,
    /// which is over too.
    over: watch::Receiver<bool>,
    task: AbortHandle,
}

/// The jumps that run, by chat.
#[derive(Default)]
struct Jumps {
    /// The number of the last one started.
    last: u64,
    /// Each chat's newest: its number, and what cancels it.
    running: HashMap<ChatRef, (u64, watch::Sender<bool>)>,
}

/// One jump's place among the [`Jumps`], until it is dropped.
struct Jump {
    jumps: Arc<Mutex<Jumps>>,
    chat: ChatRef,
    id: u64,
    cancelled: watch::Receiver<bool>,
}

/// What a jump reads of the store in one store call (R5).
struct JumpRead {
    /// The chat's first stored message at or after the jump's time.
    found: Option<StoredMessage>,
    /// The chat's oldest stored message.
    oldest: Option<MessageCursor>,
    /// Whether the chat's history reached its start.
    at_start: bool,
}

/// How far one jump paged (R5): the messages so far, and when that was last
/// told.
#[derive(Default)]
struct JumpProgress {
    done: usize,
    told: Option<SystemTime>,
}

impl Jump {
    /// Ends once a newer jump in the same chat took over.
    async fn cancelled(&mut self) {
        if self
            .cancelled
            .wait_for(|cancelled| *cancelled)
            .await
            .is_err()
        {
            // Only this jump's own drop or the inbox's drops the sender:
            // nothing can cancel it then.
            std::future::pending::<()>().await;
        }
    }
}

impl Drop for Jump {
    fn drop(&mut self) {
        let mut jumps = lock(&self.jumps);
        if jumps
            .running
            .get(&self.chat)
            .is_some_and(|(id, _)| *id == self.id)
        {
            jumps.running.remove(&self.chat);
        }
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        for head in lock(&self.heads).running.values() {
            head.task.abort();
        }
    }
}

impl Inbox {
    /// Reads through `changes`, pages history through `sync`, asks `caps`
    /// whether a session can mark a chat read and `remote` to do it, tells
    /// by `clock` whether a chat is muted, and reads each message's media
    /// state through `media`.
    pub(crate) fn new(
        changes: Changes,
        sync: SyncEngine,
        caps: Arc<Caps>,
        remote: Arc<dyn Remote>,
        clock: Arc<dyn Clock>,
        media: MediaLookup,
    ) -> Self {
        Self {
            changes,
            sync,
            caps,
            media,
            remote,
            clock,
            heads: Arc::default(),
            jumps: Arc::default(),
            #[cfg(test)]
            pause_before_read: Mutex::default(),
            #[cfg(test)]
            pause_after_read: Mutex::default(),
        }
    }

    /// One page of the inbox (R2, R6): see [`InboxQuery`].
    pub(crate) async fn inbox(&self, query: InboxQuery) -> Result<ChatPage, InboxError> {
        let (filter, cursor, limit) = inbox_filter(query);
        let limit = usize::try_from(limit.clamp(1, MAX_INBOX_LIMIT)).unwrap_or(1);
        let now = unix_ms(self.clock.now()) / 1000;
        let media = self.media.clone();
        let page = self.changes.store.read(move |conn| {
            let page = chats::inbox(conn, &filter, cursor, limit)?;
            let mut names = Names::new(conn, &media);
            let items = page
                .items
                .into_iter()
                .map(|stored| names.chat_row(stored, now))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(ChatPage {
                items,
                next: page.next,
            })
        });
        Ok(page.await?)
    }

    /// The rows of `chats` that [`Self::inbox`] lists for `query`, on any of
    /// its pages (spec M3-09, R11): by the same filter, without its cursor
    /// and limit. They come in the inbox's order, each once. A chat that
    /// isn't listed, or that is gone, is left out. At most
    /// [`MAX_INBOX_LIMIT`] chats at a time.
    pub(crate) async fn chat_rows(
        &self,
        query: InboxQuery,
        chats: Vec<ChatRef>,
    ) -> Result<Vec<ChatRow>, InboxError> {
        if chats.len() > usize::try_from(MAX_INBOX_LIMIT).unwrap_or(usize::MAX) {
            return Err(InboxError::TooManyChats);
        }
        if chats.is_empty() {
            return Ok(Vec::new());
        }
        // The inbox's own filter; its cursor and limit don't count.
        let (filter, _, _) = inbox_filter(query);
        let keys: Vec<(SessionKey, ChatId)> = chats
            .into_iter()
            .map(|chat| (chat.session, chat.chat_id))
            .collect();
        let now = unix_ms(self.clock.now()) / 1000;
        let media = self.media.clone();
        let rows = self.changes.store.read(move |conn| {
            let stored = chats::inbox_chats(conn, &filter, &keys)?;
            let mut names = Names::new(conn, &media);
            stored
                .into_iter()
                .map(|stored| names.chat_row(stored, now))
                .collect::<Result<Vec<_>, _>>()
        });
        Ok(rows.await?)
    }

    /// One page of a thread (R3), oldest first: see [`MessagePage`].
    ///
    /// [`Direction::Older`] pages through [`SyncEngine::history_page`],
    /// which asks WAHA when the store has fewer than `limit` and the
    /// history hasn't reached its start. Without a cursor it is the newest
    /// page, and it starts the chat's head refresh in the background; only a
    /// chat with no stored message waits for it, as there is nothing else
    /// to show. When a head refresh stopped short, a page from above where
    /// it stopped that the store can't fill above the hole first lets that
    /// refresh finish, so it doesn't page across the hole. The rows are
    /// checked again once read, with where the refresh goes on, read in
    /// the same store call: a refresh that runs meanwhile, such as the one
    /// this page started, can leave that hole just then, and the page then
    /// waits for it and reads again. A page waits for one refresh at most:
    /// when it fails, the page has what the store has.
    /// [`Direction::Newer`] reads the store only: what is newer comes from
    /// the head refresh and the socket. A newer page from under that hole
    /// that would reach above it lets the refresh finish first too, and
    /// starts one if none runs.
    pub(crate) async fn messages(
        &self,
        chat: ChatRef,
        cursor: Option<MessageCursor>,
        direction: Direction,
        limit: u32,
    ) -> Result<MessagePage, InboxError> {
        let limit = page_limit(limit);
        let chat = self.canonical(chat).await?;
        let rows = match direction {
            Direction::Older => {
                let refresh = cursor.is_none().then(|| self.start_head(&chat));
                // Once a refresh ran to its end, the page doesn't wait for
                // another: one that failed would fail again.
                let mut waited = false;
                if self.crosses_hole(&chat, cursor, limit).await? {
                    self.head_over(&chat).await;
                    waited = true;
                }
                if let Some(mut over) = refresh
                    && self.has_none(&chat).await?
                {
                    // Nothing to paint from: the refresh's one page is the
                    // newest page. Asking WAHA for it here too would race
                    // the refresh, and a page whose messages the refresh
                    // stored first adds nothing and ends empty.
                    let _ = over.wait_for(|over| *over).await;
                    waited = true;
                }
                #[cfg(test)]
                paused(&self.pause_before_read).await;
                let mut page = self.sync.history_page(chat.clone(), cursor, limit).await?;
                #[cfg(test)]
                paused(&self.pause_after_read).await;
                // A refresh that runs can have stored a page above the
                // stored messages since the check, and left the hole under
                // it: the rows tell, with the head cursor read right after
                // them in the same store call (spec M3-08b, R1). Read after
                // the page's await, a refresh that ended in between would
                // hide the hole the rows cross. Each statement still has
                // its own read transaction, so a refresh that ends between
                // the two can hide it yet, as in `newer_rows` and `around`:
                // a much smaller window. The newest page starts above them
                // all.
                let from = cursor.map_or(i64::MAX, |cursor| cursor.ts);
                if !waited && spans_hole(page.head, Some(from), &page.messages) {
                    self.head_over(&chat).await;
                    page = self.sync.history_page(chat.clone(), cursor, limit).await?;
                }
                let mut rows = page.messages;
                rows.reverse();
                rows
            }
            Direction::Newer => {
                // The oldest page starts under every message.
                let from = cursor.map_or(i64::MIN, |cursor| cursor.ts);
                let (rows, head) = self.newer_rows(&chat, cursor, limit).await?;
                if spans_hole(head, Some(from), &rows) {
                    self.head_over(&chat).await;
                    self.newer_rows(&chat, cursor, limit).await?.0
                } else {
                    rows
                }
            }
        };
        self.page(chat, rows, cursor).await
    }

    /// The messages of `pks` that are stored in `chat`, each as
    /// [`Self::messages`] builds it, in the chat's order, oldest first, each
    /// once (spec M3-10, R10): for a thread that reads again only the
    /// messages that changed. A row id of another chat, or of no message, is
    /// left out. The store only, in one read. At most [`MAX_MESSAGE_ROWS`]
    /// row ids, counted before anything is read.
    pub(crate) async fn message_rows(
        &self,
        chat: ChatRef,
        pks: Vec<MessagePk>,
    ) -> Result<Vec<MessageView>, InboxError> {
        if pks.len() > MAX_MESSAGE_ROWS {
            return Err(InboxError::TooManyMessages);
        }
        if pks.is_empty() {
            return Ok(Vec::new());
        }
        let media = self.media.clone();
        let rows = self.changes.store.read(move |conn| {
            let ChatRef { session, chat_id } = chat;
            // By the id the store keeps the chat under, in the same read.
            let chat_id = aliases::canonical(conn, &session, &chat_id)?;
            let stored = messages::of_chat(conn, &session, &chat_id, &pks)?;
            let mut names = Names::new(conn, &media);
            stored
                .into_iter()
                .map(|row| names.message(&session, &chat_id, row))
                .collect::<Result<Vec<_>, _>>()
        });
        Ok(rows.await?)
    }

    /// Up to `radius` stored messages on each side of `id`, and the message
    /// itself, oldest first, with cursors both ways (R4). The store only.
    /// When they would cross the hole a head refresh that stopped short
    /// left, on either side, that refresh finishes first.
    pub(crate) async fn messages_around(
        &self,
        chat: ChatRef,
        id: MessageId,
        radius: u32,
    ) -> Result<MessagePage, InboxError> {
        let radius = usize::try_from(radius.min(MAX_RADIUS)).unwrap_or(0);
        let chat = self.canonical(chat).await?;
        let target = self.stored(&chat, id.clone()).await?;
        let (rows, head) = self.around(&chat, &id, radius).await?;
        let rows = if spans_hole(head, None, &rows) {
            self.head_over(&chat).await;
            self.around(&chat, &id, radius).await?.0
        } else {
            rows
        };
        self.page(chat, rows, Some(target.cursor())).await
    }

    /// The chat's first message at or after `ts`, in Unix seconds (R5).
    ///
    /// When the store doesn't reach back that far, and the chat's history
    /// didn't reach its start, it pages the history back, [`JUMP_PAGE`]
    /// messages at a time, telling how far it got, until the store reaches
    /// `ts` or the history starts. History stays contiguous: no island is
    /// fetched around the date. When a page brings nothing more, as when
    /// WAHA can't be reached, it answers with what the store has then: when
    /// something else stored older messages meanwhile, such as the head
    /// refresh of a chat with nothing stored, it pages on from them.
    ///
    /// A newer call for the same chat cancels this one: it returns
    /// [`InboxError::Cancelled`].
    ///
    /// A jump that paged tells that it is over, `done == total`, however it
    /// ends: found, cancelled or failed. Like a phase, whose last event
    /// always comes (spec M3-06b, R3).
    pub(crate) async fn message_at_or_after(
        &self,
        chat: ChatRef,
        ts: i64,
    ) -> Result<Option<MessageRef>, InboxError> {
        let chat = self.canonical(chat).await?;
        let mut jump = self.begin_jump(&chat);
        // Outside the jump: it is still here once a cancel drops the jump.
        let mut progress = JumpProgress::default();
        let found = tokio::select! {
            biased;
            () = jump.cancelled() => Err(InboxError::Cancelled),
            found = self.jump(&chat, ts, &mut progress) => found,
        };
        let JumpProgress { done, mut told } = progress;
        if done > 0 {
            self.sync
                .history_progress(&chat, done, done, &mut told)
                .await;
        }
        found
    }

    /// Marks a chat read (R8): its counts go to 0, always. When the user's
    /// setting allows it, the session is `WORKING` and its server can serve
    /// chats, `POST /api/{session}/chats/{chat}/messages/read` goes to WAHA
    /// with the server's own `messages` and `days`, which sends read
    /// receipts.
    pub(crate) async fn mark_read(&self, chat: ChatRef) -> Result<(), InboxError> {
        unread::reset(&self.changes, chat.clone()).await?;
        let session = chat.session.clone();
        let read = self.changes.store.read(move |conn| {
            let chat_id = aliases::canonical(conn, &chat.session, &chat.chat_id)?;
            let wanted = sends_receipts(settings::get(conn, SEND_READ_RECEIPTS)?.as_ref());
            let row = sessions::get(conn, &chat.session)?;
            let server = servers::get(conn, chat.session.server)?;
            let facts = match (wanted, row, server) {
                (true, Some(row), Some(server)) if row.status == SessionStatus::Working => Some((
                    ServerFacts::of(&server),
                    SessionFacts::from_config_json(row.config_json.as_deref()),
                )),
                _ => None,
            };
            Ok((chat_id, facts))
        });
        let (chat_id, facts) = read.await?;
        let Some((server, facts)) = facts else {
            return Ok(());
        };
        // NOWEB needs its store for it (research receiving §5.1): the
        // chats API's capability says so.
        if let Capability::No(_) = self.caps.can(&server, Some(&facts), Action::ChatsApi) {
            return Ok(());
        }
        self.remote.read_chat(&session, &chat_id).await?;
        Ok(())
    }

    /// Makes the next older page wait for `pause` after its check for a
    /// hole, before its read.
    #[cfg(test)]
    pub(crate) fn pause_before_read(&self, pause: impl Future<Output = ()> + Send + 'static) {
        *lock(&self.pause_before_read) = Some(Box::pin(pause));
    }

    /// Makes the next older page wait for `pause` after it read its rows,
    /// before it checks them for a hole.
    #[cfg(test)]
    pub(crate) fn pause_after_read(&self, pause: impl Future<Output = ()> + Send + 'static) {
        *lock(&self.pause_after_read) = Some(Box::pin(pause));
    }

    /// Returns once no head refresh of `chat` runs.
    #[cfg(test)]
    pub(crate) async fn head_settled(&self, chat: &ChatRef) {
        let over = lock(&self.heads)
            .running
            .get(chat)
            .map(|head| head.over.clone());
        if let Some(mut over) = over {
            let _ = over.wait_for(|over| *over).await;
        }
    }

    /// See [`Inbox::message_at_or_after`]. Counts what it paged in
    /// `progress`, and tells how far it got while it runs; the caller tells
    /// that it is over.
    async fn jump(
        &self,
        chat: &ChatRef,
        ts: i64,
        progress: &mut JumpProgress,
    ) -> Result<Option<MessageRef>, InboxError> {
        self.settle_head(chat, ts).await?;
        let mut read = self.jump_read(chat, ts).await?;
        let found = loop {
            let JumpRead {
                found,
                oldest,
                at_start,
            } = read;
            if at_start || oldest.is_some_and(|oldest| oldest.ts <= ts) {
                break found;
            }
            let page = self
                .sync
                .history_page(chat.clone(), oldest, JUMP_PAGE)
                .await?;
            // What the store has now: the page's rows were read before its
            // request, and something else may have stored the chat's
            // messages since, such as its head refresh (spec M3-08b, R3).
            read = self.jump_read(chat, ts).await?;
            if page.messages.is_empty() && !page.at_start {
                if read.oldest == oldest {
                    // Nothing older came: WAHA failed, or the session can't
                    // serve chats. The store's answer is the best there is.
                    break read.found;
                }
                // Others stored older messages meanwhile, as the head
                // refresh of a chat with nothing stored does: the request
                // brought what they did. Page on from them.
                continue;
            }
            progress.done += page.messages.len();
            self.sync
                .history_progress(chat, progress.done, 0, &mut progress.told)
                .await;
        };
        Ok(found.map(|row| MessageRef {
            session: chat.session.clone(),
            id: row.message.id,
        }))
    }

    /// What a jump to `ts` reads of the store in one store call: see
    /// [`JumpRead`].
    async fn jump_read(&self, chat: &ChatRef, ts: i64) -> Result<JumpRead, StoreError> {
        let (session, chat_id) = (chat.session.clone(), chat.chat_id.clone());
        self.changes
            .store
            .read(move |conn| {
                Ok(JumpRead {
                    found: messages::at_or_after(conn, &session, &chat_id, ts)?,
                    oldest: messages::oldest(conn, &session, &chat_id)?,
                    at_start: chats::history_start_reached(conn, &session, &chat_id)?,
                })
            })
            .await
    }

    /// Takes the place of the chat's running jump, and cancels it.
    fn begin_jump(&self, chat: &ChatRef) -> Jump {
        let (cancel, cancelled) = watch::channel(false);
        let mut jumps = lock(&self.jumps);
        jumps.last += 1;
        let id = jumps.last;
        if let Some((_, older)) = jumps.running.insert(chat.clone(), (id, cancel)) {
            let _ = older.send(true);
        }
        Jump {
            jumps: Arc::clone(&self.jumps),
            chat: chat.clone(),
            id,
            cancelled,
        }
    }

    /// Starts the chat's head refresh in the background, unless one runs:
    /// it calls [`SyncEngine::refresh_head`] until that reaches the stored
    /// messages, fails, or the inbox is dropped. Returns what says when it
    /// is over.
    fn start_head(&self, chat: &ChatRef) -> watch::Receiver<bool> {
        let mut heads = lock(&self.heads);
        if let Some(head) = heads.running.get(chat) {
            return head.over.clone();
        }
        heads.last += 1;
        let id = heads.last;
        let (done, over) = watch::channel(false);
        let (sync, all, key) = (self.sync.clone(), Arc::clone(&self.heads), chat.clone());
        let refresh = async move {
            loop {
                match sync.refresh_head(key.clone()).await {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(error) => {
                        tracing::debug!(server = %key.session.server, session = %key.session.name, %error, "a head refresh stopped");
                        break;
                    }
                }
            }
            {
                let mut heads = lock(&all);
                if heads.running.get(&key).is_some_and(|head| head.id == id) {
                    heads.running.remove(&key);
                }
            }
            let _ = done.send(true);
        };
        // Spawned under the lock: the task removes its entry under it too,
        // so never before it is there.
        let task = tokio::spawn(refresh.in_current_span());
        heads.running.insert(
            chat.clone(),
            Head {
                id,
                over: over.clone(),
                task: task.abort_handle(),
            },
        );
        over
    }

    /// Lets the chat's head refresh finish first when it stopped short and
    /// `ts` is above where it stopped: a page from there would cross the
    /// hole under the newest pages without a sign (the note on #71 from
    /// M3-06b). A refresh that fails ends the wait too.
    async fn settle_head(&self, chat: &ChatRef, ts: i64) -> Result<(), InboxError> {
        if self.head(chat).await?.is_none_or(|head| ts <= head.newest) {
            return Ok(());
        }
        self.head_over(chat).await;
        Ok(())
    }

    /// Where the chat's head refresh goes on, when one stopped short of the
    /// stored messages.
    async fn head(&self, chat: &ChatRef) -> Result<Option<HeadCursor>, StoreError> {
        let (session, chat_id) = (chat.session.clone(), chat.chat_id.clone());
        self.changes
            .store
            .read(move |conn| chats::head_cursor(conn, &session, &chat_id))
            .await
    }

    /// Whether an older page of `limit` from `cursor` (the newest page
    /// without one) would cross the hole a head refresh that stopped short
    /// left under the newest pages (the note on #71 from M3-06b): it starts
    /// above where the refresh stopped, and the store has fewer than `limit`
    /// messages between there and the hole. A page that the store fills
    /// above the hole never reaches it, so it is read at once, and the
    /// refresh stays in the background (R3).
    async fn crosses_hole(
        &self,
        chat: &ChatRef,
        cursor: Option<MessageCursor>,
        limit: u32,
    ) -> Result<bool, StoreError> {
        let (session, chat_id) = (chat.session.clone(), chat.chat_id.clone());
        let limit = usize::try_from(limit).unwrap_or(MAX_PAGE_LIMIT);
        let crosses = self.changes.store.read(move |conn| {
            let Some(head) = chats::head_cursor(conn, &session, &chat_id)? else {
                return Ok(false);
            };
            // The newest page reads above every message.
            if cursor.is_some_and(|cursor| cursor.ts <= head.newest) {
                return Ok(false);
            }
            let page = messages::page(conn, &session, &chat_id, cursor, Direction::Older, limit)?;
            // Newest first: the last row is the page's oldest. A row of the
            // second the refresh pages towards may be under the hole.
            let above = page.items.len() >= limit
                && page
                    .items
                    .last()
                    .is_some_and(|row| row.message.ts > head.newest);
            Ok(!above)
        });
        crosses.await
    }

    /// A newer page of `limit` from `cursor`, oldest first, from the store,
    /// and where the chat's head refresh goes on, read after it.
    async fn newer_rows(
        &self,
        chat: &ChatRef,
        cursor: Option<MessageCursor>,
        limit: u32,
    ) -> Result<(Vec<StoredMessage>, Option<HeadCursor>), StoreError> {
        let (session, chat_id) = (chat.session.clone(), chat.chat_id.clone());
        let limit = usize::try_from(limit).unwrap_or(MAX_PAGE_LIMIT);
        let read = self.changes.store.read(move |conn| {
            let page = messages::page(conn, &session, &chat_id, cursor, Direction::Newer, limit)?;
            let head = chats::head_cursor(conn, &session, &chat_id)?;
            Ok((page.items, head))
        });
        read.await
    }

    /// Up to `radius` stored messages on each side of `id`, and the message
    /// itself, oldest first, and where the chat's head refresh goes on, read
    /// after them. [`InboxError::NotCached`] when `id` isn't stored.
    async fn around(
        &self,
        chat: &ChatRef,
        id: &MessageId,
        radius: usize,
    ) -> Result<(Vec<StoredMessage>, Option<HeadCursor>), InboxError> {
        let (session, chat_id, id) = (chat.session.clone(), chat.chat_id.clone(), id.clone());
        let read = self.changes.store.read(move |conn| {
            let Some(target) = messages::get(conn, &session, &id)? else {
                return Ok(None);
            };
            let around = messages::around(conn, &session, &chat_id, target.cursor(), radius)?;
            let mut rows = around.older;
            rows.push(target);
            rows.extend(around.newer);
            let head = chats::head_cursor(conn, &session, &chat_id)?;
            Ok(Some((rows, head)))
        });
        read.await?.ok_or(InboxError::NotCached)
    }

    /// Returns once the chat's head refresh is over, and starts one if none
    /// runs.
    async fn head_over(&self, chat: &ChatRef) {
        let mut over = self.start_head(chat);
        let _ = over.wait_for(|over| *over).await;
    }

    /// Whether the chat has no stored message.
    async fn has_none(&self, chat: &ChatRef) -> Result<bool, StoreError> {
        let (session, chat_id) = (chat.session.clone(), chat.chat_id.clone());
        let oldest = self
            .changes
            .store
            .read(move |conn| messages::oldest(conn, &session, &chat_id));
        Ok(oldest.await?.is_none())
    }

    /// `chat` by the id the store keeps it under.
    async fn canonical(&self, chat: ChatRef) -> Result<ChatRef, StoreError> {
        self.changes
            .store
            .read(move |conn| {
                let chat_id = aliases::canonical(conn, &chat.session, &chat.chat_id)?;
                Ok(ChatRef {
                    session: chat.session,
                    chat_id,
                })
            })
            .await
    }

    /// The stored message `id` of `chat`.
    async fn stored(&self, chat: &ChatRef, id: MessageId) -> Result<StoredMessage, InboxError> {
        let session = chat.session.clone();
        let row = self
            .changes
            .store
            .read(move |conn| messages::get(conn, &session, &id));
        row.await?
            .filter(|row| row.message.chat_id == chat.chat_id)
            .ok_or(InboxError::NotCached)
    }

    /// The page of `rows`, oldest first, of `chat`, with its cursors: older
    /// from its first row, unless nothing older is stored and the history
    /// reached its start; newer from its last, when something newer is
    /// stored. An empty page's cursors are `bound`'s.
    async fn page(
        &self,
        chat: ChatRef,
        rows: Vec<StoredMessage>,
        bound: Option<MessageCursor>,
    ) -> Result<MessagePage, InboxError> {
        let media = self.media.clone();
        let page = self.changes.store.read(move |conn| {
            let ChatRef { session, chat_id } = chat;
            let lower = rows.first().map(StoredMessage::cursor).or(bound);
            let upper = rows.last().map(StoredMessage::cursor).or(bound);
            let at_start = chats::history_start_reached(conn, &session, &chat_id)?;
            let oldest = messages::oldest(conn, &session, &chat_id)?;
            let newest = messages::newest(conn, &session, &chat_id)?;
            let older =
                lower.filter(|lower| !at_start || oldest.is_some_and(|oldest| oldest < *lower));
            let newer = upper.filter(|upper| newest.is_some_and(|newest| newest > *upper));
            let mut names = Names::new(conn, &media);
            let items = rows
                .into_iter()
                .map(|row| names.message(&session, &chat_id, row))
                .collect::<Result<Vec<_>, _>>()?;
            Ok(MessagePage {
                items,
                older,
                newer,
            })
        });
        Ok(page.await?)
    }
}

/// What a page shows besides its rows, looked up once per read: each
/// session's account and color, each server's engine, and each person's
/// name.
struct Names<'r, 'c> {
    conn: &'r ReadConn<'c>,
    /// What a message's media state is read from.
    media: &'r MediaLookup,
    /// Whether each server can download media (spec M3-12).
    downloads: HashMap<ServerId, bool>,
    /// Whether each session can read its messages, for a new media link.
    reads: HashMap<SessionKey, bool>,
    accounts: HashMap<SessionKey, Option<Account>>,
    engines: HashMap<ServerId, Engine>,
    names: HashMap<(SessionKey, ChatId), Option<String>>,
}

/// What a page shows of a session's row.
struct Account {
    color: Option<u8>,
    /// The account, with its name.
    me: Option<Person>,
    /// Its ids, as the store keeps them.
    own: Vec<ChatId>,
}

impl<'r, 'c> Names<'r, 'c> {
    fn new(conn: &'r ReadConn<'c>, media: &'r MediaLookup) -> Self {
        Self {
            conn,
            media,
            downloads: HashMap::new(),
            reads: HashMap::new(),
            accounts: HashMap::new(),
            engines: HashMap::new(),
            names: HashMap::new(),
        }
    }

    /// The session's account, when the session is stored.
    fn account(&mut self, session: &SessionKey) -> Result<Option<&Account>, StoreError> {
        if !self.accounts.contains_key(session) {
            let account = match sessions::get(self.conn, session)? {
                None => None,
                Some(row) => {
                    let ids = [row.me_id.as_ref(), row.me_lid.as_ref()];
                    let mut own = Vec::new();
                    for id in ids.into_iter().flatten().filter_map(without_device) {
                        own.push(aliases::canonical(self.conn, session, &id)?);
                    }
                    let me = own.first().map(|id| Person {
                        id: id.clone(),
                        display_name: display_name(id, row.me_pushname.as_deref()),
                    });
                    Some(Account {
                        color: row.color,
                        me,
                        own,
                    })
                }
            };
            self.accounts.insert(session.clone(), account);
        }
        Ok(self.accounts.get(session).and_then(Option::as_ref))
    }

    /// The session's account as a person, when it is known.
    fn me(&mut self, session: &SessionKey) -> Result<Option<Person>, StoreError> {
        Ok(self
            .account(session)?
            .and_then(|account| account.me.clone()))
    }

    /// The person `id`, by the id the store keeps them under, with their
    /// name: the account's own, or the name of their direct chat.
    fn person(&mut self, session: &SessionKey, id: &ChatId) -> Result<Person, StoreError> {
        let id = aliases::canonical(self.conn, session, id)?;
        let me = self
            .account(session)?
            .filter(|account| account.own.contains(&id))
            .and_then(|account| account.me.clone());
        if let Some(me) = me {
            return Ok(me);
        }
        let key = (session.clone(), id);
        if !self.names.contains_key(&key) {
            let chat = chats::get(self.conn, session, &key.1)?;
            let name = chat.and_then(|row| row.chat.name);
            self.names.insert(key.clone(), name);
        }
        let name = self.names.get(&key).and_then(Option::as_deref);
        Ok(Person {
            display_name: display_name(&key.1, name),
            id: key.1,
        })
    }

    /// The name of the person `id` in a group's preview or quote.
    fn name_of(
        &mut self,
        session: &SessionKey,
        id: Option<&ChatId>,
    ) -> Result<Option<String>, StoreError> {
        id.map(|id| self.person(session, id))
            .transpose()
            .map(|person| person.map(|person| person.display_name))
    }

    /// A message's media (R7; spec M3-12): its file when the cache has its
    /// row and the file is there. Else `Unavailable` when the server can't
    /// download media, or there is no working link (none, or one found dead)
    /// and the session can't ask for one (NOWEB without its store, GOWS with
    /// its message storage off);
    /// `Failed` when the server couldn't (its payload's `media.error`, or a
    /// download that failed in this run); and `NotDownloaded` otherwise.
    fn media_info(
        &mut self,
        session: &SessionKey,
        id: &MessageId,
        hash: Option<&str>,
        media: Option<&WaMedia>,
    ) -> Result<MediaInfo, StoreError> {
        let mut info = media_info(media);
        let hash = hash.and_then(ContentHash::parse);
        let row = hash
            .as_ref()
            .map(|hash| media_repo::get(self.conn, hash.as_str()))
            .transpose()?
            .flatten();
        // A read thread: the checks may block. A file deleted behind the
        // cache's back, as an OS purge of cache folders does, isn't here.
        let here = hash
            .zip(row)
            .map(|(hash, row)| (self.media.cache.path(&hash), hash, row))
            .filter(|(path, _, _)| path.exists());
        if let Some((path, hash, row)) = here {
            let thumb = self.media.cache.variant_path(&hash, Variant::Thumb);
            return Ok(MediaInfo {
                mime: info.mime.or(row.mime),
                size: row.bytes,
                width: row.width,
                height: row.height,
                duration_ms: row.duration_ms,
                state: MediaState::Ready,
                path: Some(path.to_string_lossy().into_owned()),
                thumb_path: thumb.exists().then(|| thumb.to_string_lossy().into_owned()),
                ..info
            });
        }
        // No working link: none in the payload, or one found dead.
        let no_link =
            media.is_none_or(|media| media.url.is_none()) || self.media.dead.contains(session, id);
        if !self.can_download(session.server)? || (no_link && !self.can_read_messages(session)?) {
            // Nothing can fetch it: no download at all, or no link and no
            // way to ask for one, as on NOWEB without its store.
            info.state = MediaState::Unavailable;
        } else if self.media.failed.contains(session, id) {
            info.state = MediaState::Failed;
        }
        Ok(info)
    }

    /// Whether the session can read its messages, which asking for a new
    /// media link does: see [`MediaLookup::can_read_messages`]. A session or
    /// server that isn't stored can, as far as anything says.
    fn can_read_messages(&mut self, session: &SessionKey) -> Result<bool, StoreError> {
        if let Some(can) = self.reads.get(session) {
            return Ok(*can);
        }
        let server = servers::get(self.conn, session.server)?;
        let row = sessions::get(self.conn, session)?;
        let can = match server.zip(row) {
            Some((server, row)) => self
                .media
                .can_read_messages(&ServerFacts::of(&server), row.config_json.as_deref())
                .is_ok(),
            None => true,
        };
        self.reads.insert(session.clone(), can);
        Ok(can)
    }

    /// Whether the server can download media. A server that isn't stored
    /// can, as far as anything says.
    fn can_download(&mut self, server: ServerId) -> Result<bool, StoreError> {
        if let Some(can) = self.downloads.get(&server) {
            return Ok(*can);
        }
        let can = match servers::get(self.conn, server)? {
            Some(row) => self.media.can_download(&ServerFacts::of(&row)).is_ok(),
            None => true,
        };
        self.downloads.insert(server, can);
        Ok(can)
    }

    /// What the server runs.
    fn engine(&mut self, server: ServerId) -> Result<Engine, StoreError> {
        if let Some(engine) = self.engines.get(&server) {
            return Ok(*engine);
        }
        let engine = servers::get(self.conn, server)?.map_or(Engine::Unknown, |row| row.engine);
        self.engines.insert(server, engine);
        Ok(engine)
    }

    /// Where the cache has the file with this hash: its row is stored and
    /// the file is there (spec M3-17, R4). A read thread: the check may
    /// block.
    fn cached_file(&mut self, hash: Option<&str>) -> Result<Option<String>, StoreError> {
        let Some(hash) = hash.and_then(ContentHash::parse) else {
            return Ok(None);
        };
        if media_repo::get(self.conn, hash.as_str())?.is_none() {
            return Ok(None);
        }
        let path = self.media.cache.path(&hash);
        Ok(path.exists().then(|| path.to_string_lossy().into_owned()))
    }

    /// An inbox row (R6). `now` is in Unix seconds.
    fn chat_row(&mut self, stored: StoredChat, now: i64) -> Result<ChatRow, StoreError> {
        let Chat {
            session,
            chat_id,
            name,
            avatar_media,
            last_msg_pk,
            last_ts,
            unread,
            unread_mentions,
            archived,
            // The spec orders the inbox by time only.
            pinned: _,
            muted_until,
            draft: _,
            raw_json,
        } = stored.chat;
        let kind = chat_kind(&chat_id);
        let group = kind == ChatKind::Group;
        let last = match last_msg_pk {
            Some(pk) => match messages::get_by_pk(self.conn, pk) {
                Ok(row) => Some(row.message),
                Err(StoreError::NotFound) => None,
                Err(error) => return Err(error),
            },
            None => None,
        };
        let preview = match last {
            Some(message) => Some(self.preview(&session, group, &message)?),
            None => self.overview_preview(&session, group, raw_json.as_deref())?,
        };
        let session_color = self.account(&session)?.and_then(|account| account.color);
        Ok(ChatRow {
            display_name: display_name(&chat_id, name.as_deref()),
            chat: ChatRef { session, chat_id },
            pk: stored.pk,
            kind,
            avatar_path: self.cached_file(avatar_media.as_deref())?,
            session_color,
            last_ts,
            preview,
            unread,
            unread_mentions,
            archived,
            muted: muted_until.is_some_and(|until| until > now),
        })
    }

    /// A stored message as a chat's preview.
    fn preview(
        &mut self,
        session: &SessionKey,
        group: bool,
        message: &Message,
    ) -> Result<Preview, StoreError> {
        let from_me = message.id.from_me();
        let sender_name = if group && !from_me {
            self.name_of(session, message.sender_id.as_ref())?
        } else {
            None
        };
        Ok(Preview {
            kind: MessageKind::from_stored(&message.kind),
            text: message.body.clone(),
            from_me,
            sender_name,
            ack: message.ack,
            revoked: message.revoked,
        })
    }

    /// The overview's `lastMessage`, kept in the chat's `raw_json`, as its
    /// preview: a chat whose messages aren't stored has only that.
    fn overview_preview(
        &mut self,
        session: &SessionKey,
        group: bool,
        raw_json: Option<&str>,
    ) -> Result<Option<Preview>, StoreError> {
        let last = raw_json
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|mut raw| raw.get_mut("lastMessage").map(Value::take))
            .and_then(|last| serde_json::from_value::<WaMessage>(last).ok());
        let Some(last) = last else {
            return Ok(None);
        };
        let from_me = last
            .from_me
            .or_else(|| MessageId::parse(&last.id).ok().map(|id| id.from_me()))
            .unwrap_or(false);
        let sender = [last.participant.as_deref(), last.author.as_deref()]
            .into_iter()
            .flatten()
            .find_map(|sender| ChatId::parse(sender).ok())
            .and_then(|sender| without_device(&sender));
        let sender_name = if group && !from_me {
            self.name_of(session, sender.as_ref())?
        } else {
            None
        };
        let kind = kinds::infer(self.engine(session.server)?, &last);
        Ok(Some(Preview {
            kind,
            text: last.body,
            from_me,
            sender_name,
            ack: last.ack,
            revoked: false,
        }))
    }

    /// A message of `chat_id` as the thread shows it (R7).
    fn message(
        &mut self,
        session: &SessionKey,
        chat_id: &ChatId,
        row: StoredMessage,
    ) -> Result<MessageView, StoreError> {
        let Message {
            id,
            sender_id,
            ts,
            kind,
            body,
            has_media,
            quoted_msg_id,
            quoted_body,
            ack,
            edited_at,
            revoked,
            raw_json,
            media_hash,
            ..
        } = row.message;
        let from_me = id.from_me();
        // WAHA's payload, for the media's type and name and the quote's
        // sender: never its URL.
        let payload = raw_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<WaMessage>(raw).ok());
        let sender = if from_me {
            self.me(session)?
        } else {
            sender_id
                .map(|sender| self.person(session, &sender))
                .transpose()?
        };
        let quoted = if quoted_msg_id.is_some() || quoted_body.is_some() {
            let reply = payload
                .as_ref()
                .and_then(|payload| payload.reply_to.as_ref());
            let quote = Quote {
                bare: quoted_msg_id.as_deref(),
                body: quoted_body,
                reply,
            };
            Some(self.quoted(session, chat_id, quote)?)
        } else {
            None
        };
        let reactions = self.reactions(session, row.pk)?;
        let media = if has_media {
            let media = payload.as_ref().and_then(|payload| payload.media.as_ref());
            Some(self.media_info(session, &id, media_hash.as_deref(), media)?)
        } else {
            None
        };
        Ok(MessageView {
            pk: row.pk,
            id,
            from_me,
            sender,
            ts,
            kind: MessageKind::from_stored(&kind),
            body,
            mentions: Vec::new(),
            failed: ack == Some(Ack::Error),
            ack,
            edited: edited_at.is_some(),
            revoked,
            quoted,
            reactions,
            media,
        })
    }

    /// What a message quotes: the stored message of the same chat with its
    /// bare id, else what the message's own payload says of it.
    fn quoted(
        &mut self,
        session: &SessionKey,
        chat_id: &ChatId,
        quote: Quote<'_>,
    ) -> Result<Quoted, StoreError> {
        let Quote { bare, body, reply } = quote;
        let stored = match bare {
            Some(bare) => messages::find_by_short_id(self.conn, session, bare)?
                .into_iter()
                .find(|row| row.message.chat_id == *chat_id),
            None => None,
        };
        if let Some(row) = stored {
            let message = row.message;
            let sender = if message.id.from_me() {
                self.me(session)?.map(|me| me.display_name)
            } else {
                self.name_of(session, message.sender_id.as_ref())?
            };
            return Ok(Quoted {
                kind: MessageKind::from_stored(&message.kind),
                sender_name: sender,
                body: message.body.or(body),
                msg: Some(MessageRef {
                    session: session.clone(),
                    id: message.id,
                }),
            });
        }
        let participant = reply
            .and_then(|reply| reply.participant.as_deref())
            .and_then(|participant| ChatId::parse(participant).ok())
            .and_then(|participant| without_device(&participant));
        let sender_name = self.name_of(session, participant.as_ref())?;
        let media = reply
            .filter(|reply| reply.has_media)
            .and_then(|reply| reply.media.as_ref())
            .and_then(kinds::media_kind);
        let has_text = body.as_deref().is_some_and(|body| !body.is_empty());
        let kind = media.unwrap_or(if has_text {
            MessageKind::Text
        } else {
            MessageKind::Unknown
        });
        Ok(Quoted {
            msg: None,
            sender_name,
            body,
            kind,
        })
    }

    /// The message's reactions, one count per emoji in the order they first
    /// came, with the account's own marked and the others named.
    fn reactions(
        &mut self,
        session: &SessionKey,
        pk: MessagePk,
    ) -> Result<Vec<ReactionCount>, StoreError> {
        let list = reactions::list(self.conn, pk)?;
        if list.is_empty() {
            return Ok(Vec::new());
        }
        let own = self
            .account(session)?
            .map(|account| account.own.clone())
            .unwrap_or_default();
        let mut counts: Vec<ReactionCount> = Vec::new();
        for reaction in list {
            // By the id the store keeps the person under, so the account's
            // reaction under an alias is its own too.
            let id = aliases::canonical(self.conn, session, &reaction.sender_id)?;
            let mine = own.contains(&id);
            let index = match counts
                .iter()
                .position(|count| count.emoji == reaction.emoji)
            {
                Some(index) => index,
                None => {
                    counts.push(ReactionCount {
                        emoji: reaction.emoji,
                        count: 0,
                        mine: false,
                        people: Vec::new(),
                    });
                    counts.len() - 1
                }
            };
            let count = &mut counts[index];
            count.count = count.count.saturating_add(1);
            if mine {
                count.mine = true;
            } else {
                count.people.push(self.person(session, &id)?);
            }
        }
        Ok(counts)
    }
}

/// What a stored message says of the message it quotes.
struct Quote<'a> {
    /// The quoted message's bare id.
    bare: Option<&'a str>,
    /// Its text, as the quoting message has it.
    body: Option<String>,
    /// The payload's `replyTo`.
    reply: Option<&'a WaReplyTo>,
}

/// What a message's payload says of its media: its type and name, and
/// `Failed` for its `media.error`. The file's own fields come from the cache
/// (see `Names::media_info`).
fn media_info(media: Option<&WaMedia>) -> MediaInfo {
    let failed = media
        .and_then(|media| media.error.as_ref())
        .is_some_and(|error| !error.is_null());
    MediaInfo {
        mime: media.and_then(|media| media.mimetype.clone()),
        filename: media.and_then(|media| media.filename.clone()),
        size: None,
        width: None,
        height: None,
        duration_ms: None,
        state: if failed {
            MediaState::Failed
        } else {
            MediaState::NotDownloaded
        },
        path: None,
        thumb_path: None,
    }
}
