//! The `messages` table: one row per message per session, keyed by
//! `(server_id, session, msg_id)`.
//!
//! A full message id is unique per session, not globally: two of the user's
//! sessions in the same group see the same id.
//!
//! A chat's messages sort by `(ts, ord, pk)` (spec M3-06e). `ord` places a
//! row among its chat's rows of its second: a row stored [`Place::Above`]
//! has 0, so the rows of a second sort as they were stored, newest last; a
//! row stored [`Place::Below`] gets one less than the lowest of its second,
//! so it sorts under every row stored before it. History pages store their
//! rows below: WAHA sends them newest first, so what a page stores of a
//! second the store already has some of is older than those, and a cursor
//! handed out inside that second never hides it.

use rusqlite::{OptionalExtension, Row};
use waha_types::{Ack, ChatId, MessageId, SessionKey};

use crate::repo::{
    Direction, MAX_PAGE_LIMIT, Page, ack_from_column, chat_key, corrupt, fetch_limit, into_page,
    merge_ack, page_limit,
};
use crate::{ReadConn, StoreError, WriteConn};

/// A message's row id. It stays the same across upserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MessagePk(i64);

impl MessagePk {
    /// Wraps a row id.
    pub const fn new(pk: i64) -> Self {
        Self(pk)
    }

    /// The row id.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A message row. `short_id` and `from_me` are stored from `id`.
///
/// **Privacy:** the body, ids and quoted text are personal data. Never log
/// this type's `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The session the message belongs to.
    pub session: SessionKey,
    /// The canonical chat it is filed under. Usually `id.chat()`; alias
    /// merging (M3-03) can file it under the other id of the same person.
    pub chat_id: ChatId,
    /// The full message id, stored as [`MessageId::canonical_string`].
    pub id: MessageId,
    /// The outbox id of an optimistic send.
    pub temp_id: Option<String>,
    /// Who sent it: the participant in a group, else the chat.
    pub sender_id: Option<ChatId>,
    /// When it was sent, in Unix seconds.
    pub ts: i64,
    /// The message kind, set by ingest (M3-04).
    pub kind: String,
    /// The text, or a media caption.
    pub body: Option<String>,
    /// Whether the message has media.
    pub has_media: bool,
    /// The media's `media.hash`, once downloaded.
    pub media_hash: Option<String>,
    /// The quoted message's bare id.
    pub quoted_msg_id: Option<String>,
    /// The quoted message's text.
    pub quoted_body: Option<String>,
    /// The ack. An upsert keeps the higher one ([`Ack::merge`]).
    pub ack: Option<Ack>,
    /// When it was last edited, in Unix seconds.
    pub edited_at: Option<i64>,
    /// Whether it was revoked.
    pub revoked: bool,
    /// `app` or `api`, for this account's own messages.
    pub source: Option<String>,
    /// Poll, location or vCard data, as JSON text.
    pub extra_json: Option<String>,
    /// The WAHA payload, as JSON text.
    pub raw_json: Option<String>,
}

/// A message, its row id and where it sorts in its second.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMessage {
    /// The row id.
    pub pk: MessagePk,
    /// Where the row sorts among its chat's rows of its second, before
    /// `pk`: 0, or under 0 for a row stored [`Place::Below`] (spec M3-06e).
    pub ord: i64,
    /// The message.
    pub message: Message,
}

impl StoredMessage {
    /// Where a page that ends with this message goes on.
    pub fn cursor(&self) -> MessageCursor {
        MessageCursor {
            ts: self.message.ts,
            ord: self.ord,
            pk: self.pk,
        }
    }
}

/// Where a new row sorts among the stored rows of its chat's second (spec
/// M3-06e). A stored row keeps its place when it is written again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// Over them: the rows of a second sort as they were stored, newest
    /// last. For what the socket, gap-fill, the first sync and a head
    /// refresh store (R3).
    Above,
    /// Under them, also under the ones stored below before it: for a page
    /// of older history, which WAHA sends newest first. Rows stored one
    /// after another this way keep their order among themselves, newest
    /// first (R1).
    Below,
}

/// A message's key, without its content: what a patch needs to find a
/// message by its bare id (spec M3-05).
///
/// **Privacy:** the ids hold phone numbers. Never log this type's `Debug`
/// output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageKey {
    /// The row id.
    pub pk: MessagePk,
    /// The canonical chat it is filed under.
    pub chat_id: ChatId,
    /// The full message id.
    pub id: MessageId,
}

/// Where a message page continues: just past this `(ts, ord, pk)`, the
/// order a chat's messages sort in (spec M3-06e). The fields compare in
/// that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MessageCursor {
    /// The last message's `ts`.
    pub ts: i64,
    /// Where the last message sorts in its second: [`StoredMessage::ord`].
    pub ord: i64,
    /// The last message's row id.
    pub pk: MessagePk,
}

/// The columns every message query reads, in [`RawMessage::from_row`]'s
/// order.
macro_rules! message_columns {
    () => {
        "pk, server_id, session, chat_id, msg_id, temp_id, sender_id, ts, kind, body, \
         has_media, media_hash, quoted_msg_id, quoted_body, ack, edited_at, revoked, source, \
         extra_json, raw_json, ord"
    };
}

/// The upsert of a message whose new row's `ord` is `$ord`. On a conflict,
/// WAHA's columns are replaced, and `ord` is kept. The app-owned ones
/// (`temp_id`, `media_hash`) take a new value but are never cleared: a NULL
/// keeps the stored one.
macro_rules! upsert_sql {
    ($ord:literal) => {
        concat!(
            "INSERT INTO messages (server_id, session, chat_id, msg_id, short_id, \
             temp_id, from_me, sender_id, ts, kind, body, has_media, media_hash, quoted_msg_id, \
             quoted_body, ack, edited_at, revoked, source, extra_json, raw_json, ord) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19, ?20, ?21, ",
            $ord,
            ") ON CONFLICT (server_id, session, msg_id) DO UPDATE SET \
             chat_id = excluded.chat_id, short_id = excluded.short_id, \
             temp_id = COALESCE(excluded.temp_id, messages.temp_id), \
             from_me = excluded.from_me, sender_id = excluded.sender_id, ts = excluded.ts, \
             kind = excluded.kind, body = excluded.body, has_media = excluded.has_media, \
             media_hash = COALESCE(excluded.media_hash, messages.media_hash), \
             quoted_msg_id = excluded.quoted_msg_id, quoted_body = excluded.quoted_body, \
             ack = excluded.ack, edited_at = excluded.edited_at, \
             revoked = excluded.revoked, source = excluded.source, \
             extra_json = excluded.extra_json, raw_json = excluded.raw_json \
             RETURNING pk, ord"
        )
    };
}

/// [`Place::Above`]: a new row sorts at 0, as it was stored.
const UPSERT_ABOVE: &str = upsert_sql!("0");

/// [`Place::Below`]: a new row sorts one under the lowest row of its chat's
/// second, which is 0 at most.
const UPSERT_BELOW: &str = upsert_sql!(
    "(SELECT coalesce(min(ord), 0) - 1 FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 AND ts = ?9)"
);

const SET_TEMP_ID: &str =
    "UPDATE messages SET temp_id = ?4 WHERE server_id = ?1 AND session = ?2 AND msg_id = ?3";

/// The index's order: by server, session and chat (spec M3-13, R6).
const CHATS_WITH_FILE: &str = "SELECT DISTINCT server_id, session, chat_id FROM messages \
     WHERE media_hash = ?1 ORDER BY server_id, session, chat_id";

const SET_MEDIA_HASH: &str =
    "UPDATE messages SET media_hash = ?4 WHERE server_id = ?1 AND session = ?2 AND msg_id = ?3";

const STORED_ACK: &str =
    "SELECT ack FROM messages WHERE server_id = ?1 AND session = ?2 AND msg_id = ?3";

const ACK_BY_PK: &str = "SELECT ack FROM messages WHERE pk = ?1";

const SET_ACK: &str = "UPDATE messages SET ack = ?2 WHERE pk = ?1";

const SET_ID: &str = "UPDATE messages SET msg_id = ?2, short_id = ?3 WHERE pk = ?1";

const GET: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND msg_id = ?3"
);

const GET_BY_PK: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE pk = ?1"
);

const DELETE: &str = "DELETE FROM messages WHERE pk = ?1";

pub(crate) const BY_SHORT_ID: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND short_id = ?3 ORDER BY pk"
);

pub(crate) const KEYS_BY_SHORT_ID: &str = "SELECT pk, chat_id, msg_id FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND short_id = ?3 ORDER BY pk";

pub(crate) const PAGE_OLDER_FIRST: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     ORDER BY ts DESC, ord DESC, pk DESC LIMIT ?4"
);

pub(crate) const PAGE_OLDER_AFTER: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     AND (ts, ord, pk) < (?4, ?5, ?6) ORDER BY ts DESC, ord DESC, pk DESC LIMIT ?7"
);

pub(crate) const PAGE_NEWER_FIRST: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     ORDER BY ts ASC, ord ASC, pk ASC LIMIT ?4"
);

pub(crate) const PAGE_NEWER_AFTER: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     AND (ts, ord, pk) > (?4, ?5, ?6) ORDER BY ts ASC, ord ASC, pk ASC LIMIT ?7"
);

/// `?4` to `?6` are the `(ts, ord, pk)` to page back from, `?7` how many
/// messages a page has before its oldest second is filled up, and `?8` the
/// most rows it has all the same (spec M3-06b, R2).
pub(crate) const OLDER_THAN: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     AND (ts, ord, pk) < (?4, ?5, ?6) \
     AND ts >= (SELECT min(ts) FROM (SELECT ts FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 AND (ts, ord, pk) < (?4, ?5, ?6) \
     ORDER BY ts DESC, ord DESC, pk DESC LIMIT ?7)) \
     ORDER BY ts DESC, ord DESC, pk DESC LIMIT ?8"
);

const COUNT_AT: &str = "SELECT count(*) FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 AND ts = ?4";

const TS_BOUNDS: &str = "SELECT min(ts), max(ts) FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3";

const OLDEST: &str = "SELECT ts, ord, pk FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     ORDER BY ts ASC, ord ASC, pk ASC LIMIT 1";

const NEWEST: &str = "SELECT ts, ord, pk FROM messages \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     ORDER BY ts DESC, ord DESC, pk DESC LIMIT 1";

const CURSOR_OF: &str = "SELECT ts, ord, pk FROM messages WHERE pk = ?1";

/// The first message of the chat sent at or after `?4` (spec M3-08, R5).
pub(crate) const AT_OR_AFTER: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 AND ts >= ?4 \
     ORDER BY ts ASC, ord ASC, pk ASC LIMIT 1"
);

/// The messages of the chat among the row ids in `?4`, a JSON array (spec
/// M3-10, R10): one lookup on the row id each, kept when it is the chat's.
/// `NOT INDEXED` keeps SQLite from scanning the whole chat on its index
/// instead, which it otherwise picks; the row id is still looked up.
pub(crate) const OF_CHAT: &str = concat!(
    "SELECT ",
    message_columns!(),
    " FROM messages NOT INDEXED WHERE pk IN (SELECT value FROM json_each(?4)) \
     AND server_id = ?1 AND session = ?2 AND chat_id = ?3"
);

/// Inserts the message, or updates WAHA's columns of the stored one, which
/// keeps its row id and its place. A new row sorts [`Place::Above`]: see
/// [`upsert_at`]. The ack never moves backwards: the stored ack is
/// [`Ack::merge`]d with the new one, and a missing new ack keeps the stored
/// one. Returns the row id.
///
/// The app-owned columns (`temp_id`, `media_hash`) are written when the
/// message carries them, and kept when it doesn't: a re-delivery from WAHA
/// never unlinks the optimistic send or the downloaded file, and a send's
/// response still links a message whose `message.any` came first. Clear
/// them with [`set_temp_id`] and [`set_media_hash`].
///
/// To keep the message searchable, call
/// [`search::index_message`](crate::search::index_message) in the same write
/// operation, with the returned row id and the same `body`. Once `revoked`
/// is set, [`search::search`](crate::search::search) no longer finds it.
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist,
/// [`StoreError::Corrupt`] when the stored ack doesn't decode, or any SQLite
/// error.
pub fn upsert(conn: &WriteConn<'_>, message: &Message) -> Result<MessagePk, StoreError> {
    Ok(upsert_at(conn, message, Place::Above)?.pk)
}

/// [`upsert`], with a new row sorting at `place` among its chat's rows of
/// its second (spec M3-06e). A stored row keeps its place. Returns where
/// the row sorts.
///
/// # Errors
///
/// As [`upsert`].
pub fn upsert_at(
    conn: &WriteConn<'_>,
    message: &Message,
    place: Place,
) -> Result<MessageCursor, StoreError> {
    let server = message.session.server.to_string();
    let msg_id = message.id.canonical_string();
    // One writer, inside one operation: nothing changes the row between
    // this read and the write below.
    let stored: Option<Option<i64>> = conn
        .inner
        .prepare_cached(STORED_ACK)?
        .query_row(
            rusqlite::params![server, message.session.name, msg_id],
            |row| row.get(0),
        )
        .optional()?;
    let stored = ack_from_column(stored.flatten(), "messages")?;
    let ack = merge_ack(stored, message.ack);
    let sql = match place {
        Place::Above => UPSERT_ABOVE,
        Place::Below => UPSERT_BELOW,
    };
    let (pk, ord) = conn.inner.prepare_cached(sql)?.query_row(
        rusqlite::params![
            server,
            message.session.name,
            message.chat_id.to_string(),
            msg_id,
            message.id.bare(),
            message.temp_id,
            message.id.from_me(),
            message.sender_id.as_ref().map(ToString::to_string),
            message.ts,
            message.kind,
            message.body,
            message.has_media,
            message.media_hash,
            message.quoted_msg_id,
            message.quoted_body,
            ack.map(Ack::code),
            message.edited_at,
            message.revoked,
            message.source,
            message.extra_json,
            message.raw_json,
        ],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(MessageCursor {
        ts: message.ts,
        ord,
        pk: MessagePk(pk),
    })
}

/// Links the message to an optimistic send's outbox id, or unlinks it with
/// `None`.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the message doesn't exist, or any SQLite
/// error.
pub fn set_temp_id(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &MessageId,
    temp_id: Option<&str>,
) -> Result<(), StoreError> {
    set(conn, SET_TEMP_ID, session, id, temp_id)
}

/// Links the message to its downloaded file's `media.hash`, or unlinks it
/// with `None`.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the message doesn't exist, or any SQLite
/// error.
pub fn set_media_hash(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &MessageId,
    media_hash: Option<&str>,
) -> Result<(), StoreError> {
    set(conn, SET_MEDIA_HASH, session, id, media_hash)
}

/// Runs a setter: `?1` to `?3` are the message's key, `?4` the value.
fn set(
    conn: &WriteConn<'_>,
    sql: &str,
    session: &SessionKey,
    id: &MessageId,
    value: Option<&str>,
) -> Result<(), StoreError> {
    let changed = conn.inner.prepare_cached(sql)?.execute(rusqlite::params![
        session.server.to_string(),
        session.name,
        id.canonical_string(),
        value
    ])?;
    match changed {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}

/// The message with this full id in the session, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn get(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &MessageId,
) -> Result<Option<StoredMessage>, StoreError> {
    conn.inner
        .prepare_cached(GET)?
        .query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                id.canonical_string()
            ],
            RawMessage::from_row,
        )
        .optional()?
        .map(RawMessage::decode)
        .transpose()
}

/// The message with this row id.
///
/// # Errors
///
/// [`StoreError::NotFound`] when there is none.
pub fn get_by_pk(conn: &ReadConn<'_>, pk: MessagePk) -> Result<StoredMessage, StoreError> {
    conn.inner
        .prepare_cached(GET_BY_PK)?
        .query_row([pk.get()], RawMessage::from_row)
        .optional()?
        .ok_or(StoreError::NotFound)?
        .decode()
}

/// Each chat with a message whose file has this hash (spec M3-13, R6), once,
/// through `messages_by_media_hash`: no message's row is read. A chat whose
/// key doesn't decode is left out: it can't be named to the UI.
///
/// # Errors
///
/// Any SQLite error.
pub fn chats_with_file(
    conn: &ReadConn<'_>,
    media_hash: &str,
) -> Result<Vec<(SessionKey, ChatId)>, StoreError> {
    let mut stmt = conn.inner.prepare_cached(CHATS_WITH_FILE)?;
    let rows = stmt
        .query_map([media_hash], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(server, session, chat)| chat_key(&server, session, &chat))
        .collect())
}

/// Deletes the message, with its reactions, receipts and search row. A
/// chat whose last message it was still names it: the caller sets another.
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, pk: MessagePk) -> Result<(), StoreError> {
    conn.inner.prepare_cached(DELETE)?.execute([pk.get()])?;
    Ok(())
}

/// Gives the message with this row id another full id, and with it the
/// bare id, in place: it keeps its row id, place and every other column.
/// For an optimistic send, whose id is the app's own until WAHA names the
/// message (spec M4-01, R2 to R4).
///
/// # Errors
///
/// [`StoreError::NotFound`] when no message has `pk`, a constraint violation
/// when another message of the session has `id`, or any SQLite error.
pub fn set_id(conn: &WriteConn<'_>, pk: MessagePk, id: &MessageId) -> Result<(), StoreError> {
    let changed = conn
        .inner
        .prepare_cached(SET_ID)?
        .execute(rusqlite::params![
            pk.get(),
            id.canonical_string(),
            id.bare()
        ])?;
    match changed {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}

/// Writes `ack` as it is, also when it is lower than the stored one, unlike
/// [`set_ack`]. Only for the outbox's own messages before WAHA confirms
/// them: a failed send that is retried goes back to `Pending` (spec M4-01,
/// R10). Returns whether it changed.
///
/// # Errors
///
/// [`StoreError::NotFound`] when no message has `pk`,
/// [`StoreError::Corrupt`] when the stored ack doesn't decode, or any SQLite
/// error.
pub fn replace_ack(conn: &WriteConn<'_>, pk: MessagePk, ack: Ack) -> Result<bool, StoreError> {
    let stored: Option<i64> = conn
        .inner
        .prepare_cached(ACK_BY_PK)?
        .query_row([pk.get()], |row| row.get(0))
        .optional()?
        .ok_or(StoreError::NotFound)?;
    if ack_from_column(stored, "messages")? == Some(ack) {
        return Ok(false);
    }
    conn.inner
        .prepare_cached(SET_ACK)?
        .execute(rusqlite::params![pk.get(), ack.code()])?;
    Ok(true)
}

/// Every message in the session with this bare id, oldest row first. Bare
/// ids aren't proven unique within a session (research receiving §4.5), so
/// the caller picks by chat.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn find_by_short_id(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    short_id: &str,
) -> Result<Vec<StoredMessage>, StoreError> {
    query(
        conn,
        BY_SHORT_ID,
        rusqlite::params![session.server.to_string(), session.name, short_id],
    )
}

/// Every message in the session with this bare id, oldest row first, as
/// [`find_by_short_id`] finds them, but with only their key: no text or
/// payload is read.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn find_keys_by_short_id(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    short_id: &str,
) -> Result<Vec<MessageKey>, StoreError> {
    let raw = conn
        .inner
        .prepare_cached(KEYS_BY_SHORT_ID)?
        .query_map(
            rusqlite::params![session.server.to_string(), session.name, short_id],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter()
        .map(|(pk, chat_id, msg_id)| {
            Ok(MessageKey {
                pk: MessagePk(pk),
                chat_id: ChatId::parse(&chat_id).map_err(|_| corrupt("messages", "chat_id"))?,
                id: MessageId::parse(&msg_id).map_err(|_| corrupt("messages", "msg_id"))?,
            })
        })
        .collect()
}

/// Raises the message's ack to the [`Ack::merge`] of the stored one and
/// `ack`, as [`upsert`] does, and writes only the ack column, only when it
/// changes. Returns whether it changed.
///
/// # Errors
///
/// [`StoreError::NotFound`] when no message has `pk`,
/// [`StoreError::Corrupt`] when the stored ack doesn't decode, or any SQLite
/// error.
pub fn set_ack(conn: &WriteConn<'_>, pk: MessagePk, ack: Ack) -> Result<bool, StoreError> {
    // One writer, inside one operation: nothing changes the row between
    // this read and the write below.
    let stored: Option<i64> = conn
        .inner
        .prepare_cached(ACK_BY_PK)?
        .query_row([pk.get()], |row| row.get(0))
        .optional()?
        .ok_or(StoreError::NotFound)?;
    let stored = ack_from_column(stored, "messages")?;
    let merged = merge_ack(stored, Some(ack));
    if merged == stored {
        return Ok(false);
    }
    conn.inner
        .prepare_cached(SET_ACK)?
        .execute(rusqlite::params![pk.get(), merged.map(Ack::code)])?;
    Ok(true)
}

/// One page of a chat's messages from a `(ts, ord, pk)` cursor. [`Direction::Older`]
/// pages newest first, [`Direction::Newer`] oldest first; the cursor row
/// itself is never included. Pass the previous page's `next` to continue.
/// `limit` is capped at [`MAX_PAGE_LIMIT`](crate::repo::MAX_PAGE_LIMIT); 0
/// gives an empty page.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn page(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    cursor: Option<MessageCursor>,
    direction: Direction,
    limit: usize,
) -> Result<Page<StoredMessage, MessageCursor>, StoreError> {
    let limit = page_limit(limit);
    if limit == 0 {
        return Ok(Page {
            items: Vec::new(),
            next: None,
        });
    }
    let fetch = fetch_limit(limit);
    let server = session.server.to_string();
    let chat = chat_id.to_string();
    let rows = match (direction, cursor) {
        (Direction::Older, None) => query(
            conn,
            PAGE_OLDER_FIRST,
            rusqlite::params![server, session.name, chat, fetch],
        )?,
        (Direction::Older, Some(cursor)) => query(
            conn,
            PAGE_OLDER_AFTER,
            rusqlite::params![
                server,
                session.name,
                chat,
                cursor.ts,
                cursor.ord,
                cursor.pk.get(),
                fetch
            ],
        )?,
        (Direction::Newer, None) => query(
            conn,
            PAGE_NEWER_FIRST,
            rusqlite::params![server, session.name, chat, fetch],
        )?,
        (Direction::Newer, Some(cursor)) => query(
            conn,
            PAGE_NEWER_AFTER,
            rusqlite::params![
                server,
                session.name,
                chat,
                cursor.ts,
                cursor.ord,
                cursor.pk.get(),
                fetch
            ],
        )?,
    };
    Ok(into_page(rows, limit, StoredMessage::cursor))
}

/// The chat's messages before `before`, by `(ts, ord, pk)`, or all of them with
/// `None`, newest first (spec M3-06, R6): the newest `limit` of them, and
/// then the others sent in the same second as the oldest of those. So a page
/// ends in the middle of a second only when it would hold more than
/// [`MAX_PAGE_LIMIT`] rows, which is where it stops (spec M3-06b, R2).
/// Pass the last row of a page as `before` to get the next one. `limit` is
/// capped at [`MAX_PAGE_LIMIT`]; 0 gives an empty page.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn older_than(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    before: Option<MessageCursor>,
    limit: usize,
) -> Result<Vec<StoredMessage>, StoreError> {
    let limit = page_limit(limit);
    if limit == 0 {
        return Ok(Vec::new());
    }
    let (ts, ord, pk) = before.map_or((i64::MAX, i64::MAX, i64::MAX), |cursor| {
        (cursor.ts, cursor.ord, cursor.pk.get())
    });
    query(
        conn,
        OLDER_THAN,
        rusqlite::params![
            session.server.to_string(),
            session.name,
            chat_id.to_string(),
            ts,
            ord,
            pk,
            i64::try_from(limit).unwrap_or(i64::MAX),
            i64::try_from(MAX_PAGE_LIMIT).unwrap_or(i64::MAX),
        ],
    )
}

/// How many of the chat's messages were sent in the second `ts` (Unix
/// seconds).
///
/// # Errors
///
/// Any SQLite error.
pub fn count_at(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    ts: i64,
) -> Result<usize, StoreError> {
    let count: i64 = conn.inner.prepare_cached(COUNT_AT)?.query_row(
        rusqlite::params![
            session.server.to_string(),
            session.name,
            chat_id.to_string(),
            ts
        ],
        |row| row.get(0),
    )?;
    Ok(usize::try_from(count).unwrap_or(0))
}

/// The times of the chat's oldest and newest stored messages, in Unix
/// seconds. `None` when it has none.
///
/// # Errors
///
/// Any SQLite error.
pub fn ts_bounds(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<(i64, i64)>, StoreError> {
    let (oldest, newest): (Option<i64>, Option<i64>) =
        conn.inner.prepare_cached(TS_BOUNDS)?.query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
    Ok(oldest.zip(newest))
}

/// The chat's oldest stored message by `(ts, ord, pk)`, the order
/// [`older_than`] pages in: a page whose last row is this one has every
/// stored message before it (spec M3-06b, R2). `None` when it has none.
///
/// # Errors
///
/// Any SQLite error.
pub fn oldest(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<MessageCursor>, StoreError> {
    end(conn, OLDEST, session, chat_id)
}

/// The `(ts, ord, pk)` that `sql`, [`OLDEST`] or [`NEWEST`], finds in the
/// chat.
fn end(
    conn: &ReadConn<'_>,
    sql: &str,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<MessageCursor>, StoreError> {
    Ok(conn
        .inner
        .prepare_cached(sql)?
        .query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            cursor_from_row,
        )
        .optional()?)
}

/// A [`MessageCursor`] from a row of `ts, ord, pk`.
fn cursor_from_row(row: &Row<'_>) -> rusqlite::Result<MessageCursor> {
    Ok(MessageCursor {
        ts: row.get(0)?,
        ord: row.get(1)?,
        pk: MessagePk::new(row.get(2)?),
    })
}

/// Where the message with this row id sorts in its chat. `None` when there
/// is none.
///
/// # Errors
///
/// Any SQLite error.
pub fn cursor_of(conn: &ReadConn<'_>, pk: MessagePk) -> Result<Option<MessageCursor>, StoreError> {
    Ok(conn
        .inner
        .prepare_cached(CURSOR_OF)?
        .query_row([pk.get()], cursor_from_row)
        .optional()?)
}

/// The chat's newest stored message by `(ts, ord, pk)`: a page whose newest row
/// is this one has every stored message after it. `None` when it has none.
///
/// # Errors
///
/// Any SQLite error.
pub fn newest(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<MessageCursor>, StoreError> {
    end(conn, NEWEST, session, chat_id)
}

/// The chat's first stored message sent at or after `ts` (Unix seconds),
/// by `(ts, ord, pk)` (spec M3-08, R5). `None` when none is.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn at_or_after(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    ts: i64,
) -> Result<Option<StoredMessage>, StoreError> {
    let rows = query(
        conn,
        AT_OR_AFTER,
        rusqlite::params![
            session.server.to_string(),
            session.name,
            chat_id.to_string(),
            ts
        ],
    )?;
    Ok(rows.into_iter().next())
}

/// The chat's stored messages among `pks`, oldest first by `(ts, ord, pk)`,
/// the order a newer page reads them in, each once (spec M3-10, R10): for
/// a thread that reads again only the messages that changed. A row id of
/// another chat, or of no message, is left out. One query, whatever the
/// number of row ids; the caller limits it.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn of_chat(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    pks: &[MessagePk],
) -> Result<Vec<StoredMessage>, StoreError> {
    if pks.is_empty() {
        return Ok(Vec::new());
    }
    // A JSON array of numbers: one statement, cached, for any count.
    let list = pks
        .iter()
        .map(|pk| pk.get().to_string())
        .collect::<Vec<_>>()
        .join(",");
    let mut rows = query(
        conn,
        OF_CHAT,
        rusqlite::params![
            session.server.to_string(),
            session.name,
            chat_id.to_string(),
            format!("[{list}]")
        ],
    )?;
    rows.sort_unstable_by_key(StoredMessage::cursor);
    Ok(rows)
}

/// The stored messages around one, oldest first on each side (spec M3-08,
/// R4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Around {
    /// Up to the radius of messages before it, oldest first.
    pub older: Vec<StoredMessage>,
    /// Whether more are stored before those.
    pub more_older: bool,
    /// Up to the radius of messages after it, oldest first.
    pub newer: Vec<StoredMessage>,
    /// Whether more are stored after those.
    pub more_newer: bool,
}

/// Up to `radius` of the chat's stored messages on each side of `at`, by
/// `(ts, ord, pk)`, without `at` itself (spec M3-08, R4). `radius` is capped at
/// [`MAX_PAGE_LIMIT`] a side.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn around(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    at: MessageCursor,
    radius: usize,
) -> Result<Around, StoreError> {
    let older = page(conn, session, chat_id, Some(at), Direction::Older, radius)?;
    let newer = page(conn, session, chat_id, Some(at), Direction::Newer, radius)?;
    let mut older = older.items;
    older.reverse();
    let newer = newer.items;
    // Past the rows on each side, or past `at` itself when a side is empty.
    let first = older.first().map_or(at, |row| row.cursor());
    let last = newer.last().map_or(at, |row| row.cursor());
    let more_older = oldest(conn, session, chat_id)?.is_some_and(|oldest| oldest < first);
    let more_newer = newest(conn, session, chat_id)?.is_some_and(|newest| newest > last);
    Ok(Around {
        older,
        more_older,
        newer,
        more_newer,
    })
}

/// Runs a message query and decodes its rows.
fn query(
    conn: &ReadConn<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<StoredMessage>, StoreError> {
    let raw = conn
        .inner
        .prepare_cached(sql)?
        .query_map(params, RawMessage::from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawMessage::decode).collect()
}

/// A message row as SQLite returns it, before decoding.
struct RawMessage {
    pk: i64,
    server_id: String,
    session: String,
    chat_id: String,
    msg_id: String,
    temp_id: Option<String>,
    sender_id: Option<String>,
    ts: i64,
    kind: String,
    body: Option<String>,
    has_media: bool,
    media_hash: Option<String>,
    quoted_msg_id: Option<String>,
    quoted_body: Option<String>,
    ack: Option<i64>,
    edited_at: Option<i64>,
    revoked: bool,
    source: Option<String>,
    extra_json: Option<String>,
    raw_json: Option<String>,
    ord: i64,
}

impl RawMessage {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            pk: row.get(0)?,
            server_id: row.get(1)?,
            session: row.get(2)?,
            chat_id: row.get(3)?,
            msg_id: row.get(4)?,
            temp_id: row.get(5)?,
            sender_id: row.get(6)?,
            ts: row.get(7)?,
            kind: row.get(8)?,
            body: row.get(9)?,
            has_media: row.get(10)?,
            media_hash: row.get(11)?,
            quoted_msg_id: row.get(12)?,
            quoted_body: row.get(13)?,
            ack: row.get(14)?,
            edited_at: row.get(15)?,
            revoked: row.get(16)?,
            source: row.get(17)?,
            extra_json: row.get(18)?,
            raw_json: row.get(19)?,
            ord: row.get(20)?,
        })
    }

    fn decode(self) -> Result<StoredMessage, StoreError> {
        Ok(StoredMessage {
            pk: MessagePk(self.pk),
            ord: self.ord,
            message: Message {
                session: SessionKey {
                    server: self
                        .server_id
                        .parse()
                        .map_err(|_| corrupt("messages", "server_id"))?,
                    name: self.session,
                },
                chat_id: ChatId::parse(&self.chat_id)
                    .map_err(|_| corrupt("messages", "chat_id"))?,
                id: MessageId::parse(&self.msg_id).map_err(|_| corrupt("messages", "msg_id"))?,
                temp_id: self.temp_id,
                sender_id: self
                    .sender_id
                    .map(|id| ChatId::parse(&id).map_err(|_| corrupt("messages", "sender_id")))
                    .transpose()?,
                ts: self.ts,
                kind: self.kind,
                body: self.body,
                has_media: self.has_media,
                media_hash: self.media_hash,
                quoted_msg_id: self.quoted_msg_id,
                quoted_body: self.quoted_body,
                ack: ack_from_column(self.ack, "messages")?,
                edited_at: self.edited_at,
                revoked: self.revoked,
                source: self.source,
                extra_json: self.extra_json,
                raw_json: self.raw_json,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use proptest::prelude::*;
    use rusqlite::Connection;

    use super::*;
    use crate::test_support::{self as support, TempDir};

    /// Spec M3-13, R6: each chat with a message that links a file comes
    /// once, in the index's order, and a chat whose messages link another
    /// file, or none, doesn't. The lookup reads the index only.
    #[test]
    fn the_chats_with_a_file_come_once_each_through_their_index() {
        let dir = TempDir::new("messages-with-file");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (one, two, other, plain) = (
            support::chat_id("15550001111"),
            support::chat_id("15550002222"),
            support::chat_id("15550003333"),
            support::chat_id("15550004444"),
        );
        let with = |chat: &ChatId, bare: &str, hash: Option<&str>| Message {
            media_hash: hash.map(str::to_owned),
            has_media: hash.is_some(),
            ..support::message(&key, chat, bare, 10)
        };
        for message in [
            with(&two, "B1", Some("aa11")),
            with(&one, "A1", Some("aa11")),
            with(&one, "A2", Some("aa11")),
            with(&other, "C1", Some("bb22")),
            with(&plain, "D1", None),
        ] {
            upsert(&WriteConn::new(&conn), &message).expect("stores");
        }
        let read = ReadConn::new(&conn);
        assert_eq!(
            chats_with_file(&read, "aa11").expect("reads"),
            [(key.clone(), one), (key.clone(), two)]
        );
        assert_eq!(
            chats_with_file(&read, "bb22").expect("reads"),
            [(key.clone(), other)]
        );
        assert_eq!(chats_with_file(&read, "cc33").expect("reads"), []);
        // Review L3: a message whose chat id doesn't decode is left out, so
        // a clear still deletes the file's row.
        conn.execute(
            "INSERT INTO messages (server_id, session, chat_id, msg_id, short_id, from_me, ts, \
             kind, media_hash) VALUES (?1, ?2, 'not a chat', 'false_x_Z1', 'Z1', 0, 1, 'image', \
             'aa11')",
            rusqlite::params![key.server.to_string(), key.name],
        )
        .expect("stores a message with a bad chat id");
        assert_eq!(
            chats_with_file(&ReadConn::new(&conn), "aa11").expect("reads"),
            [
                (key.clone(), support::chat_id("15550001111")),
                (key.clone(), support::chat_id("15550002222"))
            ]
        );
        let plan = support::query_plan(&conn, CHATS_WITH_FILE);
        assert!(
            plan.contains("COVERING INDEX messages_by_media_hash"),
            "{plan}"
        );
    }

    const ACKS: [Ack; 6] = [
        Ack::Error,
        Ack::Pending,
        Ack::Server,
        Ack::Device,
        Ack::Read,
        Ack::Played,
    ];

    /// Every page from no cursor to the end, in page order.
    fn walk(
        conn: &Connection,
        key: &SessionKey,
        chat: &ChatId,
        direction: Direction,
        limit: usize,
    ) -> Vec<StoredMessage> {
        let mut out = Vec::new();
        let mut cursor = None;
        loop {
            let page =
                page(&ReadConn::new(conn), key, chat, cursor, direction, limit).expect("pages");
            assert!(page.items.len() <= limit);
            out.extend(page.items);
            match page.next {
                Some(next) => cursor = Some(next),
                None => return out,
            }
        }
    }

    /// Checks a walk covers `total` messages once each, strictly in its
    /// direction's order.
    fn assert_walk(walked: &[StoredMessage], total: usize, direction: Direction) {
        assert_eq!(walked.len(), total, "{direction:?}: no gaps");
        let pks: HashSet<MessagePk> = walked.iter().map(|m| m.pk).collect();
        assert_eq!(pks.len(), total, "{direction:?}: no duplicates");
        let ordered = walked.windows(2).all(|w| match direction {
            Direction::Older => w[0].cursor() > w[1].cursor(),
            Direction::Newer => w[0].cursor() < w[1].cursor(),
        });
        assert!(ordered, "{direction:?}: strict (ts, ord, pk) order");
    }

    /// Inserts one message per timestamp, in the order given, in one
    /// transaction.
    fn insert_all(conn: &Connection, key: &SessionKey, chat: &ChatId, times: &[i64]) {
        conn.execute_batch("BEGIN").expect("begins");
        for (n, ts) in times.iter().enumerate() {
            let message = support::message(key, chat, &format!("M{n:05}"), *ts);
            upsert(&WriteConn::new(conn), &message).expect("inserts");
        }
        conn.execute_batch("COMMIT").expect("commits");
    }

    /// Stores `bare` at `ts` in `chat`, at `place`. Returns where it sorts.
    fn place(
        conn: &Connection,
        key: &SessionKey,
        chat: &ChatId,
        bare: &str,
        ts: i64,
        place: Place,
    ) -> MessageCursor {
        let message = support::message(key, chat, bare, ts);
        upsert_at(&WriteConn::new(conn), &message, place).expect("stores")
    }

    /// The bare ids of the chat's messages, newest first, by page.
    fn bares_newest_first(conn: &Connection, key: &SessionKey, chat: &ChatId) -> Vec<String> {
        walk(conn, key, chat, Direction::Older, 3)
            .into_iter()
            .map(|row| row.message.id.bare().to_owned())
            .collect()
    }

    /// Spec M3-06e, R1, R3: a row stored [`Place::Above`] sorts over every
    /// row of its chat's second, newest last, as before; one stored
    /// [`Place::Below`] sorts under every row of its second stored before
    /// it, so rows stored below one after another keep their order, newest
    /// first. Other seconds and other chats don't change where a row goes.
    /// Every page, older and newer, and every lookup sorts that way.
    #[test]
    fn a_row_stored_below_sorts_under_every_row_of_its_second_stored_before_it() {
        let dir = TempDir::new("msg-below");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        let read = ReadConn::new(&conn);
        place(&conn, &key, &chat, "A", 50, Place::Above);
        place(&conn, &key, &chat, "B", 50, Place::Above);
        place(&conn, &key, &other, "O", 50, Place::Below);
        let x = place(&conn, &key, &chat, "X", 50, Place::Below);
        place(&conn, &key, &chat, "Y", 50, Place::Below);
        place(&conn, &key, &chat, "OLD", 49, Place::Below);
        place(&conn, &key, &chat, "Z", 50, Place::Above);
        place(&conn, &key, &chat, "NEW", 51, Place::Above);
        let y = place(&conn, &key, &chat, "Y", 50, Place::Above);

        assert_eq!((x.ord, y.ord), (-1, -2), "one under the lowest");
        let order = ["NEW", "Z", "B", "A", "X", "Y", "OLD"];
        assert_eq!(bares_newest_first(&conn, &key, &chat), order);
        let mut oldest_first: Vec<String> = walk(&conn, &key, &chat, Direction::Newer, 2)
            .into_iter()
            .map(|row| row.message.id.bare().to_owned())
            .collect();
        oldest_first.reverse();
        assert_eq!(oldest_first, order);
        let mut back = Vec::new();
        let mut before = None;
        loop {
            let rows = older_than(&read, &key, &chat, before, 1).expect("pages");
            let Some(last) = rows.last() else { break };
            before = Some(last.cursor());
            back.extend(rows.iter().map(|row| row.message.id.bare().to_owned()));
        }
        assert_eq!(back, order);
        let bare_of = |cursor: Option<MessageCursor>| {
            let pk = cursor.expect("a row").pk;
            get_by_pk(&read, pk)
                .expect("reads")
                .message
                .id
                .bare()
                .to_owned()
        };
        assert_eq!(bare_of(oldest(&read, &key, &chat).expect("reads")), "OLD");
        assert_eq!(bare_of(newest(&read, &key, &chat).expect("reads")), "NEW");
        let first_of_50 = at_or_after(&read, &key, &chat, 50).expect("reads");
        assert_eq!(
            first_of_50.map(|row| row.message.id.bare().to_owned()),
            Some("Y".to_owned())
        );
        let around = around(&read, &key, &chat, x, 1).expect("reads");
        let side = |rows: &[StoredMessage]| -> Vec<String> {
            rows.iter()
                .map(|row| row.message.id.bare().to_owned())
                .collect()
        };
        assert_eq!(
            (side(&around.older), side(&around.newer)),
            (vec!["Y".to_owned()], vec!["A".to_owned()])
        );
        assert!(around.more_older && around.more_newer);
    }

    /// Spec M3-06e: a stored row keeps where it sorts when it is written
    /// again, at either place; [`cursor_of`] tells where a row sorts, and
    /// nothing for a row that isn't stored.
    #[test]
    fn a_stored_row_keeps_its_place() {
        let dir = TempDir::new("msg-keeps-place");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let read = ReadConn::new(&conn);
        let a = place(&conn, &key, &chat, "A", 50, Place::Above);
        let x = place(&conn, &key, &chat, "X", 50, Place::Below);

        assert_eq!(place(&conn, &key, &chat, "A", 50, Place::Below), a);
        assert_eq!(place(&conn, &key, &chat, "X", 50, Place::Above), x);
        assert_eq!(cursor_of(&read, a.pk).expect("reads"), Some(a));
        assert_eq!(cursor_of(&read, x.pk).expect("reads"), Some(x));
        let row = get_by_pk(&read, x.pk).expect("reads");
        assert_eq!((row.ord, row.cursor()), (-1, x));
        let missing = MessagePk::new(x.pk.get() + 100);
        assert_eq!(cursor_of(&read, missing).expect("reads"), None);
    }

    /// Spec M3-06, R6: a history page has the newest `limit` messages before
    /// its cursor, then the rest of the oldest one's second. Walking back
    /// from page to page by the oldest message finds every message once,
    /// also when many share a second.
    #[test]
    fn older_than_never_ends_a_page_in_the_middle_of_a_second() {
        let dir = TempDir::new("msg-older-than");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        // Five in second 30, three in second 20, out of order by pk.
        insert_all(
            &conn,
            &key,
            &chat,
            &[30, 20, 30, 10, 30, 20, 30, 40, 30, 20],
        );
        insert_all(&conn, &key, &other, &[35, 25]);
        let read = |before, limit| {
            older_than(&ReadConn::new(&conn), &key, &chat, before, limit).expect("reads")
        };
        let times = |page: &[StoredMessage]| page.iter().map(|m| m.message.ts).collect::<Vec<_>>();
        let after = |page: &[StoredMessage]| page.last().map(StoredMessage::cursor);

        let first = read(None, 3);
        assert_eq!(times(&first), [40, 30, 30, 30, 30, 30], "second 30 whole");
        let second = read(after(&first), 2);
        assert_eq!(times(&second), [20, 20, 20]);
        let third = read(after(&second), 5);
        assert_eq!(times(&third), [10]);
        assert_eq!(times(&read(after(&third), 5)), Vec::<i64>::new());
        assert_eq!(times(&read(None, 0)), Vec::<i64>::new());
        let newest_first = read(None, 100);
        assert_eq!(
            times(&newest_first),
            [40, 30, 30, 30, 30, 30, 20, 20, 20, 10]
        );
        let in_order = newest_first
            .windows(2)
            .all(|pair| pair[0].cursor() > pair[1].cursor());
        assert!(in_order, "newest first by (ts, ord, pk)");

        let mut walked = Vec::new();
        let mut before = None;
        loop {
            let page = read(before, 2);
            let Some(last) = page.last() else { break };
            before = Some(last.cursor());
            walked.extend(page);
        }
        assert_walk(&walked, 10, Direction::Older);
    }

    /// Spec M3-06b, R2: a page holds at most 500 rows, also when more share
    /// its oldest second. The next page goes on inside that second from the
    /// last row, so walking back still finds every message once.
    #[test]
    fn older_than_caps_a_page_at_500_rows_inside_a_second() {
        let dir = TempDir::new("msg-older-than-cap");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let mut times = vec![50; 600];
        times.extend([60, 60, 60, 40, 40, 40, 40, 40]);
        insert_all(&conn, &key, &chat, &times);
        let read = |before, limit| {
            older_than(&ReadConn::new(&conn), &key, &chat, before, limit).expect("reads")
        };
        let count = |page: &[StoredMessage], ts| page.iter().filter(|m| m.message.ts == ts).count();

        let first = read(None, 10);
        assert_eq!(first.len(), MAX_PAGE_LIMIT, "capped");
        assert_eq!((count(&first, 60), count(&first, 50)), (3, 497));
        let second = read(first.last().map(StoredMessage::cursor), 10);
        assert_eq!(second.len(), 103, "the rest of second 50");
        assert_eq!(count(&second, 50), 103);
        assert_eq!(
            read(None, 100_000).len(),
            MAX_PAGE_LIMIT,
            "a large limit too"
        );

        let mut walked = Vec::new();
        let mut before = None;
        loop {
            let page = read(before, 10);
            assert!(page.len() <= MAX_PAGE_LIMIT, "{}", page.len());
            let Some(last) = page.last() else { break };
            before = Some(last.cursor());
            walked.extend(page);
        }
        assert_walk(&walked, times.len(), Direction::Older);
    }

    /// Spec M3-06b, R2: how many of one chat's messages share a second.
    #[test]
    fn count_at_counts_one_second_of_one_chat() {
        let dir = TempDir::new("msg-count-at");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        insert_all(&conn, &key, &chat, &[30, 20, 30, 30, 10]);
        insert_all(&conn, &key, &other, &[30, 30]);
        let count = |chat, ts| count_at(&ReadConn::new(&conn), &key, chat, ts).expect("counts");
        assert_eq!(count(&chat, 30), 3);
        assert_eq!(count(&chat, 20), 1);
        assert_eq!(count(&chat, 25), 0);
        assert_eq!(count(&other, 30), 2);
    }

    /// The oldest and newest stored times of one chat.
    #[test]
    fn ts_bounds_are_the_oldest_and_newest_times_of_a_chat() {
        let dir = TempDir::new("msg-ts-bounds");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        let bounds = |chat| ts_bounds(&ReadConn::new(&conn), &key, chat).expect("reads");
        assert_eq!(bounds(&chat), None);
        insert_all(&conn, &key, &chat, &[30, 10, 20]);
        insert_all(&conn, &key, &other, &[5, 50]);
        assert_eq!(bounds(&chat), Some((10, 30)));
        assert_eq!(bounds(&other), Some((5, 50)));
    }

    /// Spec M3-06b, R2: the oldest stored message of one chat is the last
    /// row of a walk back through it, also inside a crowded second.
    #[test]
    fn oldest_is_the_last_row_of_a_walk_back() {
        let dir = TempDir::new("msg-oldest");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        let read = ReadConn::new(&conn);
        assert_eq!(oldest(&read, &key, &chat).expect("reads"), None);
        insert_all(&conn, &key, &other, &[1, 2]);
        let mut times = vec![30, 10, 20];
        times.extend([10; 600]);
        insert_all(&conn, &key, &chat, &times);

        let mut before = None;
        let mut last = None;
        loop {
            let page = older_than(&read, &key, &chat, before, 100).expect("reads");
            let Some(row) = page.last() else { break };
            last = Some(row.cursor());
            before = last;
        }
        assert_eq!(last.map(|cursor| cursor.ts), Some(10));
        assert_eq!(oldest(&read, &key, &chat).expect("reads"), last);
    }

    /// Spec M3-08: the newest stored message of one chat is the last row of
    /// a walk forward through it, also inside a crowded second.
    #[test]
    fn newest_is_the_last_row_of_a_walk_forward() {
        let dir = TempDir::new("msg-newest");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        let read = ReadConn::new(&conn);
        assert_eq!(newest(&read, &key, &chat).expect("reads"), None);
        insert_all(&conn, &key, &other, &[90, 91]);
        let mut times = vec![30, 50, 20];
        times.extend([50; 30]);
        insert_all(&conn, &key, &chat, &times);
        let last = walk(&conn, &key, &chat, Direction::Newer, 7)
            .last()
            .map(StoredMessage::cursor);
        assert_eq!(last.map(|cursor| cursor.ts), Some(50));
        assert_eq!(newest(&read, &key, &chat).expect("reads"), last);
    }

    /// Spec M3-08, R5: the first message of one chat at or after a time, by
    /// `(ts, ord, pk)`. Nothing after the newest.
    #[test]
    fn at_or_after_is_the_first_message_from_a_time() {
        let dir = TempDir::new("msg-at-or-after");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        insert_all(&conn, &key, &other, &[15, 25]);
        insert_all(&conn, &key, &chat, &[30, 20, 10, 20, 40]);
        let first = |ts| {
            at_or_after(&ReadConn::new(&conn), &key, &chat, ts)
                .expect("reads")
                .map(|row| (row.message.ts, row.message.id.bare().to_owned()))
        };
        let at = |ts: i64, bare: &str| Some((ts, bare.to_owned()));
        assert_eq!(first(i64::MIN), at(10, "M00002"));
        assert_eq!(first(10), at(10, "M00002"));
        assert_eq!(first(11), at(20, "M00001"), "the lower pk of second 20");
        assert_eq!(first(21), at(30, "M00000"));
        assert_eq!(first(40), at(40, "M00004"));
        assert_eq!(first(41), None);
        let elsewhere = support::session_key(key.server, "work");
        let none = at_or_after(&ReadConn::new(&conn), &elsewhere, &chat, 0).expect("reads");
        assert_eq!(none, None);
    }

    /// Spec M3-08, R4: up to `radius` messages on each side, oldest first,
    /// without the message itself, and whether more are stored past them.
    #[test]
    fn around_has_up_to_radius_on_each_side_oldest_first() {
        let dir = TempDir::new("msg-around");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        insert_all(&conn, &key, &other, &[1, 99]);
        // M00000 to M00009, in seconds 10 to 19, with M00005 to M00007 in
        // the same second.
        insert_all(
            &conn,
            &key,
            &chat,
            &[10, 11, 12, 13, 14, 15, 15, 15, 18, 19],
        );
        let all = walk(&conn, &key, &chat, Direction::Newer, 100);
        let bares = |rows: &[StoredMessage]| {
            rows.iter()
                .map(|row| row.message.id.bare().to_owned())
                .collect::<Vec<_>>()
        };
        let read = |n: usize, radius| {
            around(&ReadConn::new(&conn), &key, &chat, all[n].cursor(), radius).expect("reads")
        };

        let middle = read(6, 2);
        assert_eq!(bares(&middle.older), ["M00004", "M00005"]);
        assert_eq!(bares(&middle.newer), ["M00007", "M00008"]);
        assert!(middle.more_older && middle.more_newer);

        let first = read(0, 3);
        assert_eq!(bares(&first.older), Vec::<String>::new());
        assert!(!first.more_older);
        assert_eq!(bares(&first.newer), ["M00001", "M00002", "M00003"]);
        assert!(first.more_newer);

        let last = read(9, 9);
        assert_eq!(bares(&last.older).len(), 9);
        assert!(!last.more_older, "all nine are there");
        assert_eq!(bares(&last.newer), Vec::<String>::new());
        assert!(!last.more_newer);

        let alone = read(6, 0);
        assert!(alone.older.is_empty() && alone.newer.is_empty());
        assert!(alone.more_older && alone.more_newer);
    }

    /// Spec M3-10, R10 (AC8): the asked messages of the chat, in the chat's
    /// order whatever order they were asked in, each once, and equal to
    /// what a page reads. Another chat's and another session's row ids, and
    /// row ids of no message, are left out.
    #[test]
    fn of_chat_reads_the_asked_messages_of_the_chat_in_its_order() {
        let dir = TempDir::new("msg-of-chat");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        insert_all(&conn, &key, &other, &[12, 13]);
        // Two rows in second 15, and one stored below them, as a history
        // page stores it: it sorts first in its second.
        insert_all(&conn, &key, &chat, &[10, 15, 15, 20, 30]);
        place(&conn, &key, &chat, "BELOW", 15, Place::Below);
        let page = walk(&conn, &key, &chat, Direction::Newer, 100);
        let pks: Vec<MessagePk> = page.iter().map(|row| row.pk).collect();
        let others: Vec<MessagePk> = walk(&conn, &key, &other, Direction::Newer, 100)
            .iter()
            .map(|row| row.pk)
            .collect();
        let read = ReadConn::new(&conn);

        let mut asked = vec![pks[4], pks[1], pks[2], others[0], pks[1]];
        asked.push(MessagePk::new(9_999));
        asked.push(pks[3]);
        let rows = of_chat(&read, &key, &chat, &asked).expect("reads");
        let expected = vec![
            page[1].clone(),
            page[2].clone(),
            page[3].clone(),
            page[4].clone(),
        ];
        assert_eq!(rows, expected);
        assert_eq!(page[1].message.id.bare(), "BELOW", "sorts first in 15");

        let all = of_chat(&read, &key, &chat, &pks).expect("reads");
        assert_eq!(all, page);
        assert_eq!(of_chat(&read, &key, &chat, &[]).expect("reads"), []);
        let elsewhere = support::session_key(key.server, "work");
        let none = of_chat(&read, &elsewhere, &chat, &pks).expect("reads");
        assert_eq!(none, []);
    }

    /// Spec M3-10, R10 (review L3): the same chat on another server is
    /// another chat: its rows are left out, whichever session is asked.
    #[test]
    fn of_chat_leaves_out_another_servers_rows() {
        use crate::repo::{servers, sessions};

        let dir = TempDir::new("msg-of-chat-server");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        servers::insert(&WriteConn::new(&conn), &support::server(2)).expect("adds");
        let other = support::session_key(support::server_id(2), "default");
        sessions::upsert(&WriteConn::new(&conn), &support::session(other.clone())).expect("adds");
        let chat = support::chat_id("22222222222");
        insert_all(&conn, &key, &chat, &[10, 20]);
        insert_all(&conn, &other, &chat, &[30, 40]);
        let mine: Vec<MessagePk> = walk(&conn, &key, &chat, Direction::Newer, 10)
            .iter()
            .map(|row| row.pk)
            .collect();
        let theirs: Vec<MessagePk> = walk(&conn, &other, &chat, Direction::Newer, 10)
            .iter()
            .map(|row| row.pk)
            .collect();
        let asked: Vec<MessagePk> = mine.iter().chain(&theirs).copied().collect();
        let read = ReadConn::new(&conn);
        let rows = of_chat(&read, &key, &chat, &asked).expect("reads");
        assert_eq!(rows.iter().map(|row| row.pk).collect::<Vec<_>>(), mine);
        let rows = of_chat(&read, &other, &chat, &asked).expect("reads");
        assert_eq!(rows.iter().map(|row| row.pk).collect::<Vec<_>>(), theirs);
    }

    fn full_message(key: &SessionKey) -> Message {
        let group = ChatId::parse("120363000000000002@g.us").expect("valid");
        Message {
            session: key.clone(),
            chat_id: group,
            id: MessageId::parse("false_120363000000000002@g.us_3EB0C767D26A1D0B_15550001111@c.us")
                .expect("valid"),
            temp_id: Some("tmp-1".to_owned()),
            sender_id: Some(support::chat_id("15550001111")),
            ts: 1_767_139_200,
            kind: "image".to_owned(),
            body: Some("caption".to_owned()),
            has_media: true,
            media_hash: Some("hash-1".to_owned()),
            quoted_msg_id: Some("ABCDEF".to_owned()),
            quoted_body: Some("quoted".to_owned()),
            ack: Some(Ack::Device),
            edited_at: Some(1_767_139_300),
            revoked: true,
            source: Some("app".to_owned()),
            extra_json: Some(r#"{"poll":null}"#.to_owned()),
            raw_json: Some(r#"{"id":"x"}"#.to_owned()),
        }
    }

    #[test]
    fn message_upsert_inserts_then_updates_by_msg_id() {
        let dir = TempDir::new("message-upsert");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let message = full_message(&key);
        let pk = upsert(&WriteConn::new(&conn), &message).expect("inserts");
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &message.id).expect("reads"),
            Some(StoredMessage {
                pk,
                ord: 0,
                message: message.clone()
            })
        );
        let (short_id, from_me): (String, bool) = conn
            .query_row(
                "SELECT short_id, from_me FROM messages WHERE pk = ?1",
                [pk.get()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("reads derived columns");
        assert_eq!((short_id.as_str(), from_me), ("3EB0C767D26A1D0B", false));

        let edited = Message {
            body: Some("edited".to_owned()),
            edited_at: Some(1_767_139_400),
            has_media: false,
            ..message.clone()
        };
        let again = upsert(&WriteConn::new(&conn), &edited).expect("updates");
        assert_eq!(again, pk, "the row id stays");
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &message.id).expect("reads"),
            Some(StoredMessage {
                pk,
                ord: 0,
                message: edited
            })
        );
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM messages", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(rows, 1);
    }

    /// WAHA re-delivers messages (`message.any`, gap-fill, inclusive history
    /// pages) without the app's own columns. A re-delivery must never unlink
    /// the optimistic send (`temp_id`) or the downloaded file (`media_hash`).
    #[test]
    fn message_upsert_without_temp_id_or_media_hash_keeps_the_stored_ones() {
        let dir = TempDir::new("message-app-owned");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let message = full_message(&key);
        let pk = upsert(&WriteConn::new(&conn), &message).expect("inserts");

        let redelivered = Message {
            temp_id: None,
            media_hash: None,
            body: Some("edited".to_owned()),
            ..message.clone()
        };
        assert_eq!(
            upsert(&WriteConn::new(&conn), &redelivered).expect("updates"),
            pk
        );
        let expected = Message {
            temp_id: message.temp_id.clone(),
            media_hash: message.media_hash.clone(),
            ..redelivered
        };
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &message.id).expect("reads"),
            Some(StoredMessage {
                pk,
                ord: 0,
                message: expected
            })
        );
    }

    /// An upsert that does carry a `temp_id` or `media_hash` writes it, also
    /// on a stored message: the value is never dropped without a word.
    #[test]
    fn message_upsert_with_temp_id_or_media_hash_writes_them() {
        let dir = TempDir::new("message-app-owned-some");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let message = full_message(&key);
        let pk = upsert(&WriteConn::new(&conn), &message).expect("inserts");

        let linked = Message {
            temp_id: Some("tmp-2".to_owned()),
            media_hash: Some("hash-2".to_owned()),
            ..message.clone()
        };
        assert_eq!(
            upsert(&WriteConn::new(&conn), &linked).expect("updates"),
            pk
        );
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &message.id).expect("reads"),
            Some(StoredMessage {
                pk,
                ord: 0,
                message: linked
            })
        );
    }

    /// The `message.any` of the app's own send can arrive before the send's
    /// HTTP response. The message then exists without a `temp_id`, and the
    /// response's upsert must still link it to the outbox entry.
    #[test]
    fn a_send_response_after_its_message_any_still_links_the_temp_id() {
        let dir = TempDir::new("message-send-order");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let from_ws = Message {
            id: MessageId::parse(&format!("true_{chat}_3EB0SENT")).expect("valid"),
            ack: Some(Ack::Server),
            ..support::message(&key, &chat, "3EB0SENT", 10)
        };
        let pk = upsert(&WriteConn::new(&conn), &from_ws).expect("inserts");

        let from_response = Message {
            temp_id: Some("tmp-1".to_owned()),
            ack: Some(Ack::Pending),
            ..from_ws.clone()
        };
        assert_eq!(
            upsert(&WriteConn::new(&conn), &from_response).expect("updates"),
            pk
        );
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &from_ws.id).expect("reads"),
            Some(StoredMessage {
                pk,
                ord: 0,
                message: Message {
                    temp_id: Some("tmp-1".to_owned()),
                    ..from_ws
                }
            }),
            "linked to the outbox, and the ack stays at Server"
        );
    }

    /// Spec M4-01, R2 to R4: an optimistic send's row takes the id WAHA
    /// gives it in place, with its bare id, and keeps its row id and the
    /// rest. Another message's id is refused.
    #[test]
    fn set_id_gives_a_row_another_id_in_place() {
        let dir = TempDir::new("message-set-id");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let temp = Message {
            id: MessageId::parse(&format!("true_{chat}_sl-out-1")).expect("valid"),
            temp_id: Some("01ARZ3NDEKTSV4RRFFQ69G5FAV".to_owned()),
            ..support::message(&key, &chat, "unused", 10)
        };
        let write = WriteConn::new(&conn);
        let pk = upsert(&write, &temp).expect("inserts");
        let other =
            upsert(&write, &support::message(&key, &chat, "3EB0OTHER", 11)).expect("inserts");

        let named = MessageId::parse(&format!("true_{chat}_3EB0SENT")).expect("valid");
        set_id(&write, pk, &named).expect("renames");
        let read = ReadConn::new(&conn);
        assert_eq!(get(&read, &key, &temp.id).expect("reads"), None);
        let got = get(&read, &key, &named).expect("reads").expect("is there");
        assert_eq!(got.pk, pk);
        assert_eq!(
            got.message,
            Message {
                id: named.clone(),
                ..temp
            }
        );
        let by_bare = find_keys_by_short_id(&read, &key, "3EB0SENT").expect("reads");
        assert_eq!(by_bare.len(), 1, "the bare id moved with it");

        let taken = MessageId::parse(&format!("false_{chat}_3EB0OTHER")).expect("valid");
        let error = set_id(&write, pk, &taken).expect_err("another message has it");
        assert_eq!(
            error.sqlite_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation)
        );
        let missing = MessagePk::new(other.get() + 100);
        let error = set_id(&write, missing, &named).expect_err("no such row");
        assert!(matches!(error, StoreError::NotFound), "{error:?}");
    }

    /// Spec M4-01, R10: a retried send's ack goes back from Error to
    /// Pending, which a merge never does.
    #[test]
    fn replace_ack_can_lower_the_ack() {
        let dir = TempDir::new("message-replace-ack");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let failed = Message {
            ack: Some(Ack::Error),
            ..support::message(&key, &chat, "AAAA", 10)
        };
        let write = WriteConn::new(&conn);
        let pk = upsert(&write, &failed).expect("inserts");
        assert!(
            !set_ack(&write, pk, Ack::Pending).expect("merges"),
            "a merge keeps Error"
        );
        assert!(replace_ack(&write, pk, Ack::Pending).expect("replaces"));
        assert!(
            !replace_ack(&write, pk, Ack::Pending).expect("replaces"),
            "no change"
        );
        let read = ReadConn::new(&conn);
        assert_eq!(
            get_by_pk(&read, pk).expect("reads").message.ack,
            Some(Ack::Pending)
        );
        let missing = MessagePk::new(pk.get() + 1);
        let error = replace_ack(&write, missing, Ack::Pending).expect_err("no such row");
        assert!(matches!(error, StoreError::NotFound), "{error:?}");
    }

    /// Each setter changes its own column of one message in one session,
    /// and only that; a message that doesn't exist gives `NotFound`.
    #[test]
    fn message_setters_change_only_their_column() {
        let dir = TempDir::new("message-setters");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let two = support::session_key(key.server, "work");
        crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(two.clone()))
            .expect("inserts");
        let chat = support::chat_id("15550001111");
        let message = support::message(&key, &chat, "AAAA", 10);
        let in_two = Message {
            session: two.clone(),
            ..message.clone()
        };
        upsert(&WriteConn::new(&conn), &message).expect("inserts");
        upsert(&WriteConn::new(&conn), &in_two).expect("inserts");
        let read = |session: &SessionKey| {
            get(&ReadConn::new(&conn), session, &message.id)
                .expect("reads")
                .expect("exists")
                .message
        };

        let w = WriteConn::new(&conn);
        set_temp_id(&w, &key, &message.id, Some("tmp-1")).expect("sets");
        set_media_hash(&w, &key, &message.id, Some("hash-1")).expect("sets");
        assert_eq!(
            read(&key),
            Message {
                temp_id: Some("tmp-1".to_owned()),
                media_hash: Some("hash-1".to_owned()),
                ..message.clone()
            }
        );
        assert_eq!(read(&two), in_two, "the same id in another session");

        set_temp_id(&w, &key, &message.id, None).expect("sets");
        set_media_hash(&w, &key, &message.id, None).expect("sets");
        assert_eq!(read(&key), message);

        let missing = MessageId::parse("false_15550001111@c.us_NOPE").expect("valid");
        assert!(matches!(
            set_temp_id(&w, &key, &missing, Some("tmp-2")),
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            set_media_hash(&w, &key, &missing, Some("hash-2")),
            Err(StoreError::NotFound)
        ));
    }

    /// R8: the stored ack is `stored.merge(new)` for all 36 pairs, and a
    /// missing ack on either side keeps the other.
    #[test]
    fn message_upsert_merges_ack_like_ack_merge() {
        let dir = TempDir::new("message-ack");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let mut pairs: Vec<(Option<Ack>, Option<Ack>)> = Vec::new();
        for stored in ACKS {
            for new in ACKS {
                pairs.push((Some(stored), Some(new)));
            }
            pairs.push((Some(stored), None));
            pairs.push((None, Some(stored)));
        }
        pairs.push((None, None));
        assert_eq!(pairs.len(), 36 + 12 + 1);

        for (n, (stored, new)) in pairs.into_iter().enumerate() {
            let first = Message {
                ack: stored,
                ..support::message(&key, &chat, &format!("ACK{n:03}"), 1)
            };
            upsert(&WriteConn::new(&conn), &first).expect("inserts");
            let second = Message {
                ack: new,
                ..first.clone()
            };
            upsert(&WriteConn::new(&conn), &second).expect("updates");
            let expected = match (stored, new) {
                (Some(stored), Some(new)) => Some(stored.merge(new)),
                (stored, None) => stored,
                (None, new) => new,
            };
            let got = get(&ReadConn::new(&conn), &key, &first.id)
                .expect("reads")
                .and_then(|m| m.message.ack);
            assert_eq!(got, expected, "{stored:?} then {new:?}");
        }
    }

    #[test]
    fn same_msg_id_in_two_sessions_is_two_rows() {
        let dir = TempDir::new("message-sessions");
        let conn = support::migrated_conn(&dir);
        let one = support::seed_session(&conn);
        let two = support::session_key(one.server, "work");
        crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(two.clone()))
            .expect("inserts");
        let chat = ChatId::parse("120363000000000002@g.us").expect("valid");
        let in_one = support::message(&one, &chat, "SHARED", 5);
        let in_two = Message {
            session: two.clone(),
            ..in_one.clone()
        };
        let pk_one = upsert(&WriteConn::new(&conn), &in_one).expect("inserts");
        let pk_two = upsert(&WriteConn::new(&conn), &in_two).expect("inserts");
        assert_ne!(pk_one, pk_two);
        assert_eq!(
            get(&ReadConn::new(&conn), &two, &in_one.id)
                .expect("reads")
                .map(|m| m.pk),
            Some(pk_two)
        );
    }

    #[test]
    fn message_get_by_full_id_and_short_id() {
        let dir = TempDir::new("message-ids");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let a = support::chat_id("15550001111");
        let b = support::chat_id("15550002222");
        let in_a = support::message(&key, &a, "SAMEBARE", 1);
        let in_b = support::message(&key, &b, "SAMEBARE", 2);
        let other = support::message(&key, &a, "OTHER", 3);
        let pk_a = upsert(&WriteConn::new(&conn), &in_a).expect("inserts");
        let pk_b = upsert(&WriteConn::new(&conn), &in_b).expect("inserts");
        upsert(&WriteConn::new(&conn), &other).expect("inserts");

        // The `@s.whatsapp.net` form of an id finds the same row.
        let alias = MessageId::parse("false_15550001111@s.whatsapp.net_SAMEBARE").expect("valid");
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &alias)
                .expect("reads")
                .map(|m| m.pk),
            Some(pk_a)
        );
        let missing = MessageId::parse("false_15550001111@c.us_NOPE").expect("valid");
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &missing).expect("reads"),
            None
        );

        let found: Vec<MessagePk> = find_by_short_id(&ReadConn::new(&conn), &key, "SAMEBARE")
            .expect("finds")
            .into_iter()
            .map(|m| m.pk)
            .collect();
        assert_eq!(found, [pk_a, pk_b]);
        assert_eq!(
            find_by_short_id(&ReadConn::new(&conn), &key, "NOPE").expect("finds"),
            []
        );
        let elsewhere = support::session_key(key.server, "other");
        assert_eq!(
            find_by_short_id(&ReadConn::new(&conn), &elsewhere, "SAMEBARE").expect("finds"),
            []
        );
    }

    /// Spec M3-05: an ack finds its message by bare id without its content,
    /// in its own session only, with the same rows as `find_by_short_id`.
    #[test]
    fn message_keys_by_short_id_hold_the_key() {
        let dir = TempDir::new("message-keys");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let a = support::chat_id("15550001111");
        let b = support::chat_id("15550002222");
        let in_a = Message {
            ack: Some(Ack::Read),
            ..support::message(&key, &a, "SAMEBARE", 1)
        };
        let in_b = support::message(&key, &b, "SAMEBARE", 2);
        let pk_a = upsert(&WriteConn::new(&conn), &in_a).expect("inserts");
        let pk_b = upsert(&WriteConn::new(&conn), &in_b).expect("inserts");
        upsert(
            &WriteConn::new(&conn),
            &support::message(&key, &a, "OTHER", 3),
        )
        .expect("inserts");

        let keys = find_keys_by_short_id(&ReadConn::new(&conn), &key, "SAMEBARE").expect("finds");
        assert_eq!(
            keys,
            [
                MessageKey {
                    pk: pk_a,
                    chat_id: a.clone(),
                    id: in_a.id.clone(),
                },
                MessageKey {
                    pk: pk_b,
                    chat_id: b,
                    id: in_b.id.clone(),
                },
            ]
        );
        let full: Vec<MessagePk> = find_by_short_id(&ReadConn::new(&conn), &key, "SAMEBARE")
            .expect("finds")
            .into_iter()
            .map(|m| m.pk)
            .collect();
        let keyed: Vec<MessagePk> = keys.iter().map(|k| k.pk).collect();
        assert_eq!(keyed, full, "the same rows, in the same order");
        assert_eq!(
            find_keys_by_short_id(&ReadConn::new(&conn), &key, "NOPE").expect("finds"),
            []
        );
        let elsewhere = support::session_key(key.server, "other");
        assert_eq!(
            find_keys_by_short_id(&ReadConn::new(&conn), &elsewhere, "SAMEBARE").expect("finds"),
            []
        );
    }

    /// Spec M3-05: `set_ack` keeps `stored.merge(new)` for every pair, like
    /// `upsert`, says whether it changed, and leaves every other column as
    /// it was. A missing row is `NotFound`.
    #[test]
    fn set_ack_merges_like_ack_merge_and_changes_only_the_ack() {
        let dir = TempDir::new("message-set-ack");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let stored_acks = ACKS.into_iter().map(Some).chain([None]);
        for (n, stored) in stored_acks.enumerate() {
            for (m, new) in ACKS.into_iter().enumerate() {
                let message = Message {
                    id: MessageId::parse(&format!(
                        "false_120363000000000002@g.us_SETACK{n}{m}_15550001111@c.us"
                    ))
                    .expect("valid"),
                    ack: stored,
                    ..full_message(&key)
                };
                let pk = upsert(&WriteConn::new(&conn), &message).expect("inserts");
                let changed = set_ack(&WriteConn::new(&conn), pk, new).expect("sets");
                let merged = stored.map_or(new, |stored| stored.merge(new));
                assert_eq!(changed, stored != Some(merged), "{stored:?} then {new:?}");
                assert_eq!(
                    get(&ReadConn::new(&conn), &key, &message.id).expect("reads"),
                    Some(StoredMessage {
                        pk,
                        ord: 0,
                        message: Message {
                            ack: Some(merged),
                            ..message
                        }
                    }),
                    "{stored:?} then {new:?}"
                );
            }
        }
        let missing = MessagePk::new(i64::MAX);
        assert!(matches!(
            set_ack(&WriteConn::new(&conn), missing, Ack::Read),
            Err(StoreError::NotFound)
        ));
    }

    /// AC6: 1 000 messages, about 7 per timestamp, inserted out of order.
    /// Paging both ways visits each once, in strict `(ts, ord, pk)` order.
    #[test]
    fn messages_page_over_1000_shared_timestamps_has_no_gaps_or_duplicates() {
        let dir = TempDir::new("message-1000");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        // 7919 is prime to 1 000, so this visits every n once, shuffled.
        let times: Vec<i64> = (0..1000_i64).map(|n| (n * 7919) % 1000 / 7).collect();
        insert_all(&conn, &key, &chat, &times);

        let older = walk(&conn, &key, &chat, Direction::Older, 37);
        assert_walk(&older, 1000, Direction::Older);
        let newer = walk(&conn, &key, &chat, Direction::Newer, 37);
        assert_walk(&newer, 1000, Direction::Newer);
        let reversed: Vec<MessagePk> = older.iter().rev().map(|m| m.pk).collect();
        let forward: Vec<MessagePk> = newer.iter().map(|m| m.pk).collect();
        assert_eq!(reversed, forward);
    }

    #[test]
    fn messages_page_from_a_middle_cursor_splits_the_chat() {
        let dir = TempDir::new("message-middle");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let times: Vec<i64> = (0..120_i64).map(|n| (n * 47) % 120 / 5).collect();
        insert_all(&conn, &key, &chat, &times);
        let all = walk(&conn, &key, &chat, Direction::Newer, 500);
        let middle = all[60].cursor();

        let older = page(
            &ReadConn::new(&conn),
            &key,
            &chat,
            Some(middle),
            Direction::Older,
            500,
        )
        .expect("pages");
        let newer = page(
            &ReadConn::new(&conn),
            &key,
            &chat,
            Some(middle),
            Direction::Newer,
            500,
        )
        .expect("pages");
        let older: Vec<MessagePk> = older.items.iter().rev().map(|m| m.pk).collect();
        let newer: Vec<MessagePk> = newer.items.iter().map(|m| m.pk).collect();
        let expected_older: Vec<MessagePk> = all[..60].iter().map(|m| m.pk).collect();
        let expected_newer: Vec<MessagePk> = all[61..].iter().map(|m| m.pk).collect();
        assert_eq!(older, expected_older);
        assert_eq!(newer, expected_newer);
    }

    #[test]
    fn messages_page_stays_in_one_chat() {
        let dir = TempDir::new("message-one-chat");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let a = support::chat_id("15550001111");
        let b = support::chat_id("15550002222");
        insert_all(&conn, &key, &a, &[1, 2, 3]);
        let in_b = support::message(&key, &b, "INB", 2);
        upsert(&WriteConn::new(&conn), &in_b).expect("inserts");
        let other = support::session_key(key.server, "work");
        crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(other.clone()))
            .expect("inserts");
        upsert(
            &WriteConn::new(&conn),
            &Message {
                session: other,
                ..support::message(&key, &a, "ELSEWHERE", 2)
            },
        )
        .expect("inserts");

        for direction in [Direction::Older, Direction::Newer] {
            let walked = walk(&conn, &key, &a, direction, 2);
            assert_eq!(walked.len(), 3, "{direction:?}");
            assert!(
                walked
                    .iter()
                    .all(|m| m.message.chat_id == a && m.message.session == key)
            );
        }
        assert_eq!(walk(&conn, &key, &b, Direction::Older, 5).len(), 1);
    }

    #[test]
    fn messages_page_limit_zero_is_empty_and_large_limits_are_capped() {
        let dir = TempDir::new("message-limits");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let times: Vec<i64> = (0..503).collect();
        insert_all(&conn, &key, &chat, &times);
        for direction in [Direction::Older, Direction::Newer] {
            let empty =
                page(&ReadConn::new(&conn), &key, &chat, None, direction, 0).expect("pages");
            assert_eq!(
                empty,
                Page {
                    items: vec![],
                    next: None
                }
            );
            let capped =
                page(&ReadConn::new(&conn), &key, &chat, None, direction, 9_999).expect("pages");
            assert_eq!(capped.items.len(), crate::repo::MAX_PAGE_LIMIT);
            assert!(capped.next.is_some());
        }
    }

    #[test]
    fn message_queries_use_their_indexes() {
        // Pinned word for word (the SQLite build is bundled, so the text is
        // the same on every OS). The cursor pages must show the cursor as
        // an index constraint (`(ts,ord)<(?,?)`, `(ts,ord)>(?,?)`): a deep
        // page then seeks to the cursor instead of scanning every newer row.
        // Nothing sorts in a TEMP B-TREE.
        const CHAT: &str = "SEARCH messages USING INDEX messages_by_chat_order \
                            (server_id=? AND session=? AND chat_id=?";
        let dir = TempDir::new("message-plans");
        let conn = support::migrated_conn(&dir);
        for (sql, expected) in [
            (
                BY_SHORT_ID,
                "SEARCH messages USING INDEX messages_by_short_id \
                 (server_id=? AND session=? AND short_id=?)"
                    .to_owned(),
            ),
            (
                KEYS_BY_SHORT_ID,
                "SEARCH messages USING INDEX messages_by_short_id \
                 (server_id=? AND session=? AND short_id=?)"
                    .to_owned(),
            ),
            (PAGE_OLDER_FIRST, format!("{CHAT})")),
            (PAGE_OLDER_AFTER, format!("{CHAT} AND (ts,ord)<(?,?))")),
            (PAGE_NEWER_FIRST, format!("{CHAT})")),
            (PAGE_NEWER_AFTER, format!("{CHAT} AND (ts,ord)>(?,?))")),
            (
                COUNT_AT,
                "SEARCH messages USING COVERING INDEX messages_by_chat_order \
                 (server_id=? AND session=? AND chat_id=? AND ts=?)"
                    .to_owned(),
            ),
            (
                OLDEST,
                "SEARCH messages USING COVERING INDEX messages_by_chat_order \
                 (server_id=? AND session=? AND chat_id=?)"
                    .to_owned(),
            ),
            (
                NEWEST,
                "SEARCH messages USING COVERING INDEX messages_by_chat_order \
                 (server_id=? AND session=? AND chat_id=?)"
                    .to_owned(),
            ),
            // Spec M3-08, R5: the jump to a date seeks to it.
            (AT_OR_AFTER, format!("{CHAT} AND ts>?)")),
            // Spec M3-10, R10: each asked row id is one lookup on the
            // primary key, and nothing sorts in SQLite.
            (
                OF_CHAT,
                "SEARCH messages USING INTEGER PRIMARY KEY (rowid=?)\n\
                 LIST SUBQUERY 1\n\
                 SCAN json_each VIRTUAL TABLE INDEX 1:"
                    .to_owned(),
            ),
            (
                OLDER_THAN,
                format!(
                    "{CHAT} AND ts>? AND (ts,ord)<(?,?))\n\
                     SCALAR SUBQUERY 2\n\
                     CO-ROUTINE (subquery-1)\n\
                     SEARCH messages USING COVERING INDEX messages_by_chat_order \
                     (server_id=? AND session=? AND chat_id=? AND (ts,ord)<(?,?))\n\
                     SEARCH (subquery-1)"
                ),
            ),
        ] {
            assert_eq!(support::query_plan(&conn, sql), expected);
        }
        // Spec M3-06e: a row stored below reads its second's lowest `ord`
        // from the index, without scanning the second. The steps after it
        // look up the child rows of a message by its pk, for their foreign
        // keys, as an upsert's update does.
        assert_eq!(
            support::query_plan(&conn, UPSERT_BELOW),
            "SCALAR SUBQUERY 1\n\
             SEARCH messages USING COVERING INDEX messages_by_chat_order \
             (server_id=? AND session=? AND chat_id=? AND ts=?)\n\
             SEARCH uncounted_messages USING INTEGER PRIMARY KEY (rowid=?)\n\
             SEARCH message_search USING INTEGER PRIMARY KEY (rowid=?)\n\
             SEARCH receipts USING COVERING INDEX sqlite_autoindex_receipts_1 (message_pk=?)\n\
             SEARCH reactions USING COVERING INDEX sqlite_autoindex_reactions_1 (message_pk=?)"
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(32))]

        /// AC6: any multiset of timestamps, any page size, both directions.
        #[test]
        fn prop_messages_paging_visits_every_message_once(
            times in proptest::collection::vec(0_i64..20, 0..120),
            limit in 1_usize..15,
        ) {
            let dir = TempDir::new("message-prop");
            let conn = support::migrated_conn(&dir);
            let key = support::seed_session(&conn);
            let chat = support::chat_id("15550001111");
            insert_all(&conn, &key, &chat, &times);
            assert_walk(&walk(&conn, &key, &chat, Direction::Older, limit), times.len(), Direction::Older);
            assert_walk(&walk(&conn, &key, &chat, Direction::Newer, limit), times.len(), Direction::Newer);
        }
    }
}
