//! Local unread and mention counts (spec M3-07; Plan §4.9 `unread`).
//!
//! WAHA has no unread counts: `ChatSummary` has none, and no endpoint gives
//! one (research receiving, gotcha 15). The core keeps them in the chat rows.
//!
//! **Counting.** [`ChatCounters`] is a [`TxHook`]: ingest calls it for each
//! message it stores, in the batch's transaction, with the row as the waiting
//! patches left it. A message counts once, when its row is new, came from
//! the socket or a gap-fill, isn't the account's own, a system line or a
//! status, and its chat isn't in view: shown in a visible window, by the
//! last `set_window_state` (R1, R2, R3). A first sync or older history
//! counts nothing: those messages were most likely read on the phone, and
//! the spec starts every count at 0 (open question on #70).
//!
//! **During a first sync** (spec M3-07b). The first sync runs while the
//! socket is open, so a message that comes meanwhile can be stored first by
//! a first-sync page, and its socket copy then finds the row stored. So each
//! row the first sync stores while it runs (the session has no `sync_state`
//! row yet) that would count if it came from the socket is marked
//! ([`uncounted`]). The socket copy of a marked row takes the mark and
//! counts the message, unless its chat is in view: then it counts nothing,
//! as a new message in view. Either way the mark is gone, and a later copy
//! counts nothing. The end of the first sync forgets the marks that are
//! left: what it stored and the socket didn't bring meanwhile counts
//! nothing, as before (R3). A socket copy that came first counted as new,
//! and the page's copy after it is a duplicate. A socket copy that counts
//! is often the same as the stored row, and changes no message: the
//! counters tell ingest that they changed the chat, so the UI hears the
//! chat with its count all the same ([`TxHook::after_upsert`]).
//!
//! **Mentions** (R4). A counted message mentions the account when the
//! session's own `@c.us` or `@lid` id, or an alias of either (#66), is among
//! its mentioned ids, or its text has `@` and the digits of either id as a
//! whole token. The mentioned ids come from the engine's `_data`
//! ([`kinds::mentioned_ids`]), which no engine is known to fill yet (#210).
//! A message deleted for everyone before it was stored has no text and no
//! payload left: it counts, but mentions no one.
//!
//! **Totals** (R6). Once a batch counted anything, the counters sum each
//! session it counted in with one query, and the UI hears the session with
//! its totals ([`UiEvent::SessionUpsert`]). Every other view of a session
//! carries them too ([`SessionView::read`]), and a merge of two threads that
//! both had unread messages (#66) tells the lower totals as well.
//! [`summary`] has every session's for the first paint (R7), and [`reset`]
//! sets a chat back to 0 (R5).
//!
//! **Privacy:** what passes through here is message text and phone numbers.
//! Nothing of it is logged.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use serde_json::Value;
use switchloft_store::repo::chats::{self, Chat, StoredChat};
use switchloft_store::repo::messages::Message;
use switchloft_store::repo::{aliases, servers, sessions, sync_state, uncounted};
use switchloft_store::{ReadConn, StoreError, WriteConn};
use tokio::sync::watch;
use waha_types::{ChatId, Engine, SessionKey};

use crate::app::WindowState;
use crate::events::{Changes, ChatRef, SessionView, StoredMessage, UiEvent};
use crate::normalize::without_device;
use crate::sync::ingest::{Origin, TxHook};
use crate::sync::kinds::{self, MessageKind};

pub use switchloft_store::repo::chats::UnreadTotals;

/// Reads the ids a message mentions from the `_data` of its engine.
type MentionedIds = fn(Engine, &Value) -> Vec<ChatId>;

/// Counts each chat's unread messages and mentions as ingest stores them: a
/// [`TxHook`], so in the same transaction. See the module docs.
pub struct ChatCounters {
    /// What the window shows. Each message reads it at once, so no lock is
    /// held over the transaction.
    window: watch::Receiver<WindowState>,
    /// [`kinds::mentioned_ids`]. Tests put a stand-in here: no engine's
    /// path is known yet (#210), so the real one finds none.
    mentioned_ids: MentionedIds,
    /// The sessions whose counts changed in the batch being written. Only
    /// the store's writer thread uses it. A session stays in it when the
    /// event or page that counted is rolled back, or the whole write fails
    /// before its end: then the UI hears the session's totals once more,
    /// unchanged, which is harmless.
    changed: Mutex<BTreeSet<SessionKey>>,
}

impl ChatCounters {
    /// Counters that know what the window shows from `window`.
    pub fn new(window: watch::Receiver<WindowState>) -> Self {
        Self {
            window,
            mentioned_ids: kinds::mentioned_ids,
            changed: Mutex::default(),
        }
    }

    /// The same with another reader of the mentioned ids, for tests.
    #[cfg(test)]
    pub(crate) fn reading(
        window: watch::Receiver<WindowState>,
        mentioned_ids: MentionedIds,
    ) -> Self {
        Self {
            mentioned_ids,
            ..Self::new(window)
        }
    }

    /// Whether the message's chat is in view: the window is visible and
    /// shows it, by any of its ids (R2).
    fn in_view(&self, conn: &ReadConn<'_>, message: &Message) -> Result<bool, StoreError> {
        let focused = {
            let window = self.window.borrow();
            window
                .visible
                .then(|| window.focused_chat.clone())
                .flatten()
        };
        let Some(focused) = focused.filter(|chat| chat.session == message.session) else {
            return Ok(false);
        };
        let focused = aliases::canonical(conn, &focused.session, &focused.chat_id)?;
        Ok(focused == message.chat_id)
    }

    /// The ids the message's payload says it mentions, as the adapter of its
    /// server's engine reads them. None without a payload.
    fn mentioned_ids(
        &self,
        conn: &ReadConn<'_>,
        message: &Message,
    ) -> Result<Vec<ChatId>, StoreError> {
        let data = message
            .raw_json
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .and_then(|mut payload| payload.get_mut("_data").map(Value::take));
        let Some(data) = data else {
            return Ok(Vec::new());
        };
        let server = servers::get(conn, message.session.server)?;
        let engine = server.map_or(Engine::Unknown, |server| server.engine);
        Ok((self.mentioned_ids)(engine, &data))
    }
}

impl TxHook for ChatCounters {
    /// Counts the message when it counts (see the module docs). Returns
    /// whether it did: then the chat's counts changed, and the UI hears the
    /// chat with the batch, as it does for a new message, also when this
    /// copy changed no message (#229).
    fn after_upsert(
        &self,
        conn: &WriteConn<'_>,
        row: &StoredMessage,
        inserted: bool,
        origin: Origin,
    ) -> Result<bool, StoreError> {
        let message = &row.message;
        if !is_incoming(message)
            || !counts_now(conn, row, inserted, origin)?
            || self.in_view(conn, message)?
        {
            return Ok(false);
        }
        let mentioned = self.mentioned_ids(conn, message)?;
        let mention = mentions(conn, &message.session, message.body.as_deref(), &mentioned)?;
        chats::add_unread(conn, &message.session, &message.chat_id, mention)?;
        self.changed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(message.session.clone());
        Ok(true)
    }

    /// Tells each session whose counts the batch changed, with its totals:
    /// one query per session (design notes).
    fn after_batch(&self, conn: &WriteConn<'_>) -> Result<Vec<UiEvent>, StoreError> {
        let changed =
            std::mem::take(&mut *self.changed.lock().unwrap_or_else(PoisonError::into_inner));
        let mut events = Vec::with_capacity(changed.len());
        for session in changed {
            events.extend(session_upsert(conn, &session)?);
        }
        Ok(events)
    }
}

/// Whether the message is one that can count as unread (R1, R3): it isn't
/// the account's own, a system line or a status.
fn is_incoming(message: &Message) -> bool {
    !message.id.from_me()
        && message.chat_id != ChatId::Status
        && MessageKind::from_stored(&message.kind) != MessageKind::System
}

/// Whether this copy of an incoming message counts it (R1, R3): a new row
/// from the socket or a gap-fill, or the socket copy of a row the session's
/// first sync stored without counting it (spec M3-07b, R1), whose mark it
/// takes. A new row of a first sync that hasn't ended is marked for its
/// socket copy, and counts nothing yet.
///
/// # Errors
///
/// [`StoreError`] when the session's sync state or the mark can't be read
/// or written.
fn counts_now(
    conn: &WriteConn<'_>,
    row: &StoredMessage,
    inserted: bool,
    origin: Origin,
) -> Result<bool, StoreError> {
    match (origin, inserted) {
        (Origin::Live | Origin::GapFill, true) => Ok(true),
        (Origin::Live, false) => uncounted::take(conn, row.pk),
        (Origin::Initial, true) => {
            if sync_state::get(conn, &row.message.session)?.is_none() {
                uncounted::mark(conn, row.pk)?;
            }
            Ok(false)
        }
        (Origin::GapFill | Origin::Initial | Origin::History, _) => Ok(false),
    }
}

/// Whether a message with this text and these mentioned ids mentions the
/// session's own account (R4): its `@c.us` or `@lid` id, or an alias of
/// either, is among `mentioned`, or `body` has `@` and the digits of either
/// as a whole token. A session that names no account has no mentions.
///
/// # Errors
///
/// [`StoreError`] when the session or the aliases can't be read.
pub(crate) fn mentions(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    body: Option<&str>,
    mentioned: &[ChatId],
) -> Result<bool, StoreError> {
    let Some(row) = sessions::get(conn, session)? else {
        return Ok(false);
    };
    let own: Vec<ChatId> = [row.me_id, row.me_lid]
        .iter()
        .flatten()
        .filter_map(without_device)
        .collect();
    if own.is_empty() {
        return Ok(false);
    }
    let numbers: Vec<&str> = own.iter().filter_map(number).collect();
    if body.is_some_and(|body| numbers_after_at(body).any(|found| numbers.contains(&found))) {
        return Ok(true);
    }
    if mentioned.is_empty() {
        return Ok(false);
    }
    let mut mine = Vec::with_capacity(own.len());
    for id in &own {
        mine.push(aliases::canonical(conn, session, id)?);
    }
    for id in mentioned.iter().filter_map(without_device) {
        if mine.contains(&aliases::canonical(conn, session, &id)?) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The digits of a person's id: its user part, when that is only digits.
fn number(id: &ChatId) -> Option<&str> {
    let user = match id {
        ChatId::Contact(user) | ChatId::Lid(user) => user.as_str(),
        _ => return None,
    };
    let is_number = !user.is_empty() && user.bytes().all(|byte| byte.is_ascii_digit());
    is_number.then_some(user)
}

/// The digits after each `@` in `body` that make a whole token: the `@`
/// doesn't follow a letter, a digit or `_`, and none follows the digits.
fn numbers_after_at(body: &str) -> impl Iterator<Item = &str> {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    body.match_indices('@').filter_map(move |(at, _)| {
        if body[..at].chars().next_back().is_some_and(is_word) {
            return None;
        }
        let rest = &body[at + 1..];
        let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
        let after = rest[end..].chars().next();
        (end > 0 && !after.is_some_and(is_word)).then(|| &rest[..end])
    })
}

/// The `SessionUpsert` with the session's totals as stored now, when the
/// session has a row.
fn session_upsert(
    conn: &ReadConn<'_>,
    session: &SessionKey,
) -> Result<Option<UiEvent>, StoreError> {
    let Some(row) = sessions::get(conn, session)? else {
        return Ok(None);
    };
    let session = SessionView::read(conn, &row)?;
    Ok(Some(UiEvent::SessionUpsert { session }))
}

/// The `SessionUpsert` with the session's totals after a write that changed
/// its chats other than by counting, such as a merge of a person's two
/// threads (#66): `before` is what they were at the write's start. `None`
/// when they are the same, or the session has no row (R6).
///
/// # Errors
///
/// [`StoreError`] when the totals or the session can't be read.
pub(crate) fn changed_totals(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    before: UnreadTotals,
) -> Result<Option<UiEvent>, StoreError> {
    let after = chats::unread_totals(conn, session)?;
    if after == before {
        return Ok(None);
    }
    let Some(row) = sessions::get(conn, session)? else {
        return Ok(None);
    };
    let session = SessionView::of(&row, after);
    Ok(Some(UiEvent::SessionUpsert { session }))
}

/// Every session's unread totals, and their sums (R7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnreadSummary {
    /// Each stored session's totals, by server and name: also the ones with
    /// none.
    pub per_session: Vec<(SessionKey, UnreadTotals)>,
    /// The sums over every session. A sum past the range of a count stays at
    /// its end.
    pub total: UnreadTotals,
}

/// [`UnreadSummary`] as the store holds it.
///
/// # Errors
///
/// [`StoreError`] when the database can't be read.
pub(crate) fn summary(conn: &ReadConn<'_>) -> Result<UnreadSummary, StoreError> {
    let per_session = chats::unread_by_session(conn)?;
    let total = per_session
        .iter()
        .fold(UnreadTotals::default(), |sum, (_, totals)| UnreadTotals {
            chats: sum.chats.saturating_add(totals.chats),
            messages: sum.messages.saturating_add(totals.messages),
            mentions: sum.mentions.saturating_add(totals.mentions),
        });
    Ok(UnreadSummary { per_session, total })
}

/// Sets the chat's unread messages and mentions to 0 (R5), by any of its ids.
/// The UI hears about the chat ([`UiEvent::ChatsUpsert`]) and its session's
/// lower totals ([`UiEvent::SessionUpsert`]). Returns whether they changed:
/// a chat without unread messages, or one that isn't stored, stays as it is,
/// and nothing is told.
///
/// # Errors
///
/// [`StoreError`]. Nothing has changed then.
pub(crate) async fn reset(changes: &Changes, chat: ChatRef) -> Result<bool, StoreError> {
    changes
        .write(move |conn| {
            let ChatRef { session, chat_id } = chat;
            let chat_id = aliases::canonical(conn, &session, &chat_id)?;
            let stored = chats::get(conn, &session, &chat_id)?;
            let Some(stored) =
                stored.filter(|row| row.chat.unread > 0 || row.chat.unread_mentions > 0)
            else {
                return Ok((false, Vec::new()));
            };
            chats::set_unread(conn, &session, &chat_id, 0, 0)?;
            let chat = StoredChat {
                chat: Chat {
                    unread: 0,
                    unread_mentions: 0,
                    ..stored.chat
                },
                ..stored
            };
            let mut events = vec![UiEvent::ChatsUpsert { chats: vec![chat] }];
            events.extend(session_upsert(conn, &session)?);
            Ok((true, events))
        })
        .await
}
