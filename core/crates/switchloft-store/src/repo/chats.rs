//! The `chats` table: one row per chat per session, keyed by
//! `(server_id, session, chat_id)`.

use rusqlite::{OptionalExtension, Row, ToSql};
use waha_types::{ChatId, SessionKey};

use crate::repo::accounts::of_a_current_account;
use crate::repo::messages::MessagePk;
use crate::repo::{Page, SessionScope, corrupt, fetch_limit, into_page, page_limit};
use crate::{ReadConn, StoreError, WriteConn};

pub use crate::repo::merge::{Merged, merge_into};

/// A chat's row id. It stays the same across upserts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ChatPk(i64);

impl ChatPk {
    /// Wraps a row id.
    pub const fn new(pk: i64) -> Self {
        Self(pk)
    }

    /// The row id.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// A chat row. `kind` is stored from the id's variant.
///
/// **Privacy:** ids, names and drafts are personal data. Never log this
/// type's `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chat {
    /// The session the chat belongs to.
    pub session: SessionKey,
    /// The canonical chat id.
    pub chat_id: ChatId,
    /// The chat's name.
    pub name: Option<String>,
    /// The avatar's `media.hash`.
    pub avatar_media: Option<String>,
    /// The last message's row id.
    pub last_msg_pk: Option<MessagePk>,
    /// The last message's time, in Unix seconds; 0 when there is none.
    pub last_ts: i64,
    /// Unread messages, counted locally.
    pub unread: u32,
    /// Unread mentions, counted locally.
    pub unread_mentions: u32,
    /// Archived in the app.
    pub archived: bool,
    /// Pinned in the app.
    pub pinned: bool,
    /// Muted until this time, in Unix seconds.
    pub muted_until: Option<i64>,
    /// The unsent draft.
    pub draft: Option<String>,
    /// The engine's chat data, as JSON text.
    pub raw_json: Option<String>,
}

/// One session's unread counts, summed over its chats (spec M3-07, R6).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct UnreadTotals {
    /// How many chats have unread messages.
    pub chats: u32,
    /// The unread messages of every chat.
    pub messages: u32,
    /// The unread mentions of every chat.
    pub mentions: u32,
}

/// Where a chat's head refresh goes on (spec M3-06b, R1): it pages the
/// chat's newest messages, newest first by offset, until a page reaches
/// `newest`, and stopped before it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadCursor {
    /// The time of the newest message stored when the refresh began, in
    /// Unix seconds.
    pub newest: i64,
    /// The offset of its next page.
    pub offset: u32,
}

/// A chat and its row id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredChat {
    /// The row id.
    pub pk: ChatPk,
    /// The chat.
    pub chat: Chat,
}

/// Where a chat page continues: after this `(last_ts, pk)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatCursor {
    /// The last chat's `last_ts`.
    pub last_ts: i64,
    /// The last chat's row id.
    pub pk: ChatPk,
}

/// Which chats an inbox page lists (spec M3-08, R2). Status updates
/// (`status@broadcast`) and channels (`@newsletter`) are never in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InboxFilter {
    /// Only the chats of these sessions. Every session's when empty, but for
    /// what is kept apart of an earlier account
    /// ([`accounts`](crate::repo::accounts)).
    pub sessions: Vec<SessionKey>,
    /// Only chats with unread messages.
    pub unread_only: bool,
    /// Only groups.
    pub groups_only: bool,
    /// Only chats with the label of this WAHA id, in their own session.
    pub label_id: Option<String>,
    /// `true` lists only archived chats; `false` leaves them out.
    pub archived: bool,
}

/// Which chats a page lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatFilter {
    /// Every session's chats: the unified inbox (Plan §5.3). What is kept
    /// apart of an earlier account ([`accounts`](crate::repo::accounts)) is
    /// left out.
    All,
    /// One session's chats.
    Session(SessionKey),
}

/// The columns every chat query reads, in [`RawChat::from_row`]'s order.
macro_rules! chat_columns {
    () => {
        "pk, server_id, session, chat_id, name, avatar_media, last_msg_pk, last_ts, \
         unread, unread_mentions, archived, pinned, muted_until, draft, raw_json"
    };
}

/// On a conflict, the synced columns (`kind`, `name`, `avatar_media`,
/// `last_msg_pk`, `last_ts`, `raw_json`) are replaced as given. The
/// app-owned ones (`unread`, `unread_mentions`, `archived`, `pinned`,
/// `muted_until`, `draft`) keep their stored values.
const UPSERT: &str = "INSERT INTO chats (server_id, session, chat_id, kind, name, avatar_media, \
     last_msg_pk, last_ts, unread, unread_mentions, archived, pinned, muted_until, draft, raw_json) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15) \
     ON CONFLICT (server_id, session, chat_id) DO UPDATE SET \
     kind = excluded.kind, name = excluded.name, avatar_media = excluded.avatar_media, \
     last_msg_pk = excluded.last_msg_pk, last_ts = excluded.last_ts, \
     raw_json = excluded.raw_json \
     RETURNING pk";

/// The `WHERE` clause of every setter: `?1` to `?3` are the chat's key.
macro_rules! where_chat {
    () => {
        " WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3"
    };
}

const SET_UNREAD: &str = concat!(
    "UPDATE chats SET unread = ?4, unread_mentions = ?5",
    where_chat!()
);
/// `?4` is 1 for a mention and 0 otherwise. The CHECKs' range caps both.
const ADD_UNREAD: &str = concat!(
    "UPDATE chats SET unread = min(unread + 1, 4294967295), \
     unread_mentions = min(unread_mentions + ?4, 4294967295)",
    where_chat!()
);

pub(crate) const UNREAD_TOTALS: &str = "SELECT coalesce(sum(unread > 0), 0), \
     coalesce(sum(unread), 0), coalesce(sum(unread_mentions), 0) \
     FROM chats WHERE server_id = ?1 AND session = ?2";

/// Every session's row, so one without chats is there too, and only the
/// chats stored under a session's name: none of an earlier account's.
pub(crate) const UNREAD_BY_SESSION: &str = "SELECT s.server_id, s.name, \
     coalesce(sum(c.unread > 0), 0), coalesce(sum(c.unread), 0), \
     coalesce(sum(c.unread_mentions), 0) \
     FROM sessions AS s LEFT JOIN chats AS c ON c.server_id = s.server_id AND c.session = s.name \
     GROUP BY s.server_id, s.name ORDER BY s.server_id, s.name";

const SET_ARCHIVED: &str = concat!("UPDATE chats SET archived = ?4", where_chat!());
const SET_PINNED: &str = concat!("UPDATE chats SET pinned = ?4", where_chat!());
const SET_MUTED_UNTIL: &str = concat!("UPDATE chats SET muted_until = ?4", where_chat!());
const SET_DRAFT: &str = concat!("UPDATE chats SET draft = ?4", where_chat!());
const HISTORY_START_REACHED: &str =
    concat!("SELECT history_start_reached FROM chats", where_chat!());
const SET_HISTORY_START_REACHED: &str =
    concat!("UPDATE chats SET history_start_reached = 1", where_chat!());
const HEAD_CURSOR: &str = concat!("SELECT head_newest, head_offset FROM chats", where_chat!());
const SET_HEAD_CURSOR: &str = concat!(
    "UPDATE chats SET head_newest = ?4, head_offset = ?5",
    where_chat!()
);
/// The index on `(server_id, session, last_ts)` finds it from the top.
const NEWEST_TS: &str = "SELECT max(last_ts) FROM chats \
     WHERE server_id = ?1 AND session = ?2 AND last_msg_pk IS NOT NULL";

/// Replaces every column but the server and session of the row `?1`.
const REPLACE: &str = "UPDATE chats SET chat_id = ?2, kind = ?3, name = ?4, avatar_media = ?5, \
     last_msg_pk = ?6, last_ts = ?7, unread = ?8, unread_mentions = ?9, archived = ?10, \
     pinned = ?11, muted_until = ?12, draft = ?13, raw_json = ?14 WHERE pk = ?1";

const DELETE: &str = "DELETE FROM chats WHERE pk = ?1";

const GET: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3"
);

pub(crate) const PAGE_ALL_FIRST: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE ",
    of_a_current_account!("session"),
    " ORDER BY last_ts DESC, pk DESC LIMIT ?1"
);

pub(crate) const PAGE_ALL_AFTER: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE (last_ts, pk) < (?1, ?2) AND ",
    of_a_current_account!("session"),
    " ORDER BY last_ts DESC, pk DESC LIMIT ?3"
);

pub(crate) const PAGE_SESSION_FIRST: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE server_id = ?1 AND session = ?2 \
     ORDER BY last_ts DESC, pk DESC LIMIT ?3"
);

pub(crate) const PAGE_SESSION_AFTER: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE server_id = ?1 AND session = ?2 AND (last_ts, pk) < (?3, ?4) \
     ORDER BY last_ts DESC, pk DESC LIMIT ?5"
);

/// The inbox's filters (spec M3-08, R2), after the conditions on the
/// session: no status updates and no channels; `?3` is 1 for archived chats
/// and 0 for the others, `?4` 1 for chats with unread messages only, `?5` 1
/// for groups only, and `?6` a label's WAHA id, or NULL for any.
macro_rules! inbox_filters {
    () => {
        " AND kind NOT IN ('status', 'newsletter') AND archived = ?3 \
         AND (?4 = 0 OR unread > 0) AND (?5 = 0 OR kind = 'group') \
         AND (?6 IS NULL OR EXISTS (SELECT 1 FROM chat_labels AS cl \
         JOIN labels AS l ON l.pk = cl.label_pk WHERE cl.chat_pk = chats.pk AND l.id = ?6 \
         AND l.server_id = chats.server_id AND l.session = chats.session)) \
         ORDER BY last_ts DESC, pk DESC LIMIT ?7"
    };
}

/// The unified inbox below the cursor `(?1, ?2)`, without what is kept apart
/// of an earlier account.
pub(crate) const INBOX_ALL: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE (last_ts, pk) < (?1, ?2) AND ",
    of_a_current_account!("session"),
    inbox_filters!()
);

/// One session's inbox (`?8`, `?9`) below the cursor `(?1, ?2)`.
pub(crate) const INBOX_SESSION: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE server_id = ?8 AND session = ?9 AND (last_ts, pk) < (?1, ?2)",
    inbox_filters!()
);

/// One chat of the unified inbox, by its key (`?8`, `?9`, `?10`): what
/// [`INBOX_ALL`] lists of it, with its filters. `(?1, ?2)` is above every
/// chat and `?7` is 1.
pub(crate) const INBOX_ALL_CHAT: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE server_id = ?8 AND session = ?9 AND chat_id = ?10 \
     AND (last_ts, pk) < (?1, ?2) AND ",
    of_a_current_account!("session"),
    inbox_filters!()
);

/// One chat of one session's inbox, by its key (`?8`, `?9`, `?10`): what
/// [`INBOX_SESSION`] lists of it, with its filters. `(?1, ?2)` is above
/// every chat and `?7` is 1.
pub(crate) const INBOX_SESSION_CHAT: &str = concat!(
    "SELECT ",
    chat_columns!(),
    " FROM chats WHERE server_id = ?8 AND session = ?9 AND chat_id = ?10 \
     AND (last_ts, pk) < (?1, ?2)",
    inbox_filters!()
);

/// Whether the inbox can list a chat of this id (spec M3-08, R2): status
/// updates and channels it never lists, whatever its filter. The same rule
/// as the inbox's SQL, by the stored `kind`.
pub fn listed_in_inbox(chat_id: &ChatId) -> bool {
    !matches!(kind(chat_id), "status" | "newsletter")
}

/// The stored `kind` for a chat id.
pub(crate) fn kind(chat_id: &ChatId) -> &'static str {
    match chat_id {
        ChatId::Contact(_) => "contact",
        ChatId::Lid(_) => "lid",
        ChatId::Group(_) => "group",
        ChatId::Newsletter(_) => "newsletter",
        ChatId::Status => "status",
        // A hand-built `Broadcast("status")` is `status@broadcast` too.
        ChatId::Broadcast(user) if user.as_str() == "status" => "status",
        ChatId::Broadcast(_) => "broadcast",
    }
}

/// Inserts the chat, or replaces the synced columns of the stored one
/// (`kind`, `name`, `avatar_media`, `last_msg_pk`, `last_ts`, `raw_json`), which
/// keeps its row id. Returns the row id.
///
/// `last_msg_pk` and `last_ts` are written as given, even when they are
/// older than the stored ones or `None`: the store doesn't order them, so
/// the caller must not pass a stale last message.
///
/// The app-owned columns (`unread`, `unread_mentions`, `archived`, `pinned`,
/// `muted_until`, `draft`) are written only when the chat is new: a
/// re-delivered chat never wipes them. Change them with [`set_unread`],
/// [`set_archived`], [`set_pinned`], [`set_muted_until`] and [`set_draft`].
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist, or any SQLite
/// error.
pub fn upsert(conn: &WriteConn<'_>, chat: &Chat) -> Result<ChatPk, StoreError> {
    let pk = conn.inner.prepare_cached(UPSERT)?.query_row(
        rusqlite::params![
            chat.session.server.to_string(),
            chat.session.name,
            chat.chat_id.to_string(),
            kind(&chat.chat_id),
            chat.name,
            chat.avatar_media,
            chat.last_msg_pk.map(MessagePk::get),
            chat.last_ts,
            chat.unread,
            chat.unread_mentions,
            chat.archived,
            chat.pinned,
            chat.muted_until,
            chat.draft,
            chat.raw_json,
        ],
        |row| row.get(0),
    )?;
    Ok(ChatPk(pk))
}

/// Writes every column of a stored chat as given, its id and the app-owned
/// columns included. Only a merge does that; everything else goes through
/// [`upsert`] and the setters.
pub(crate) fn replace(conn: &WriteConn<'_>, stored: &StoredChat) -> Result<(), StoreError> {
    let StoredChat { pk, chat } = stored;
    let changed = conn
        .inner
        .prepare_cached(REPLACE)?
        .execute(rusqlite::params![
            pk.get(),
            chat.chat_id.to_string(),
            kind(&chat.chat_id),
            chat.name,
            chat.avatar_media,
            chat.last_msg_pk.map(MessagePk::get),
            chat.last_ts,
            chat.unread,
            chat.unread_mentions,
            chat.archived,
            chat.pinned,
            chat.muted_until,
            chat.draft,
            chat.raw_json,
        ])?;
    match changed {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}

/// Deletes the row and its label links. Its messages stay.
pub(crate) fn delete(conn: &WriteConn<'_>, pk: ChatPk) -> Result<(), StoreError> {
    conn.inner.prepare_cached(DELETE)?.execute([pk.get()])?;
    Ok(())
}

/// Sets the chat's locally counted unread messages and mentions.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_unread(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    unread: u32,
    unread_mentions: u32,
) -> Result<(), StoreError> {
    set(
        conn,
        SET_UNREAD,
        session,
        chat_id,
        &[&unread, &unread_mentions],
    )
}

/// Counts one more unread message in the chat, and one more unread mention
/// when `mention` (spec M3-07, R1, R4). A count at the column's range stays
/// there.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn add_unread(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    mention: bool,
) -> Result<(), StoreError> {
    set(conn, ADD_UNREAD, session, chat_id, &[&i64::from(mention)])
}

/// The session's unread counts, summed over its chats (spec M3-07, R6): one
/// query on the session's index.
///
/// # Errors
///
/// Any SQLite error.
pub fn unread_totals(
    conn: &ReadConn<'_>,
    session: &SessionKey,
) -> Result<UnreadTotals, StoreError> {
    let sums = conn.inner.prepare_cached(UNREAD_TOTALS)?.query_row(
        rusqlite::params![session.server.to_string(), session.name],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(totals(sums))
}

/// [`unread_totals`] of every stored session, by server and name (spec
/// M3-07, R7). A session without chats has zeros. What is kept apart of an
/// earlier account ([`accounts`](crate::repo::accounts)), and chats whose
/// session has no row, are left out.
///
/// # Errors
///
/// Any SQLite error.
pub fn unread_by_session(
    conn: &ReadConn<'_>,
) -> Result<Vec<(SessionKey, UnreadTotals)>, StoreError> {
    let rows = conn
        .inner
        .prepare_cached(UNREAD_BY_SESSION)?
        .query_map([], |row| {
            let server: String = row.get(0)?;
            let name: String = row.get(1)?;
            Ok((server, name, (row.get(2)?, row.get(3)?, row.get(4)?)))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(server, name, sums)| {
            let server = server
                .parse()
                .map_err(|_| corrupt("sessions", "server_id"))?;
            Ok((SessionKey { server, name }, totals(sums)))
        })
        .collect()
}

/// Totals from SQLite's sums, which are never negative. A sum past the
/// range of a count stays at its end.
fn totals((chats, messages, mentions): (i64, i64, i64)) -> UnreadTotals {
    let count = |sum: i64| u32::try_from(sum.max(0)).unwrap_or(u32::MAX);
    UnreadTotals {
        chats: count(chats),
        messages: count(messages),
        mentions: count(mentions),
    }
}

/// Archives or unarchives the chat in the app.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_archived(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    archived: bool,
) -> Result<(), StoreError> {
    set(conn, SET_ARCHIVED, session, chat_id, &[&archived])
}

/// Pins or unpins the chat in the app.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_pinned(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    pinned: bool,
) -> Result<(), StoreError> {
    set(conn, SET_PINNED, session, chat_id, &[&pinned])
}

/// Mutes the chat until a time, in Unix seconds, or unmutes it with `None`.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_muted_until(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    muted_until: Option<i64>,
) -> Result<(), StoreError> {
    set(conn, SET_MUTED_UNTIL, session, chat_id, &[&muted_until])
}

/// Stores the chat's unsent draft, or clears it with `None`.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_draft(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    draft: Option<&str>,
) -> Result<(), StoreError> {
    set(conn, SET_DRAFT, session, chat_id, &[&draft])
}

/// Whether paging back through the chat reached its first message (spec
/// M3-06, R6). `false` for a chat that isn't stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn history_start_reached(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<bool, StoreError> {
    let reached: Option<bool> = conn
        .inner
        .prepare_cached(HISTORY_START_REACHED)?
        .query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            |row| row.get(0),
        )
        .optional()?;
    Ok(reached.unwrap_or(false))
}

/// Marks that paging back through the chat reached its first message: WAHA
/// sent fewer older messages than were asked for (spec M3-06, R6).
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_history_start_reached(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<(), StoreError> {
    set(conn, SET_HISTORY_START_REACHED, session, chat_id, &[])
}

/// Where the chat's head refresh goes on, if one stopped before it reached
/// the stored messages (spec M3-06b, R1). `None` for a chat that isn't
/// stored.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when the offset doesn't fit, or any SQLite
/// error.
pub fn head_cursor(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<HeadCursor>, StoreError> {
    let stored: Option<(Option<i64>, Option<i64>)> = conn
        .inner
        .prepare_cached(HEAD_CURSOR)?
        .query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    match stored {
        Some((Some(newest), Some(offset))) => {
            let offset = u32::try_from(offset).map_err(|_| corrupt("chats", "head_offset"))?;
            Ok(Some(HeadCursor { newest, offset }))
        }
        _ => Ok(None),
    }
}

/// Stores where the chat's head refresh goes on, or clears it with `None`
/// (spec M3-06b, R1).
///
/// # Errors
///
/// [`StoreError::NotFound`] when the chat doesn't exist, or any SQLite
/// error.
pub fn set_head_cursor(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    cursor: Option<HeadCursor>,
) -> Result<(), StoreError> {
    let newest = cursor.map(|cursor| cursor.newest);
    let offset = cursor.map(|cursor| i64::from(cursor.offset));
    set(conn, SET_HEAD_CURSOR, session, chat_id, &[&newest, &offset])
}

/// The time of the newest message of the session's chats, in Unix seconds:
/// the highest `last_ts` of a chat that has a last message. `None` when no
/// chat has one.
///
/// # Errors
///
/// Any SQLite error.
pub fn newest_ts(conn: &ReadConn<'_>, session: &SessionKey) -> Result<Option<i64>, StoreError> {
    Ok(conn.inner.prepare_cached(NEWEST_TS)?.query_row(
        rusqlite::params![session.server.to_string(), session.name],
        |row| row.get(0),
    )?)
}

/// Runs a setter: `?1` to `?3` are the chat's key, then `values` from `?4`.
fn set(
    conn: &WriteConn<'_>,
    sql: &str,
    session: &SessionKey,
    chat_id: &ChatId,
    values: &[&dyn ToSql],
) -> Result<(), StoreError> {
    let server = session.server.to_string();
    let chat = chat_id.to_string();
    let mut params: Vec<&dyn ToSql> = vec![&server, &session.name, &chat];
    params.extend_from_slice(values);
    match conn.inner.prepare_cached(sql)?.execute(params.as_slice())? {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}

/// The chat, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn get(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<StoredChat>, StoreError> {
    conn.inner
        .prepare_cached(GET)?
        .query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            RawChat::from_row,
        )
        .optional()?
        .map(RawChat::decode)
        .transpose()
}

/// One page of chats, newest `last_ts` first, ties broken by the higher row
/// id. Pass the previous page's `next` as `after` to continue. `limit` is
/// capped at [`MAX_PAGE_LIMIT`](crate::repo::MAX_PAGE_LIMIT); 0 gives an
/// empty page.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn page(
    conn: &ReadConn<'_>,
    filter: &ChatFilter,
    after: Option<ChatCursor>,
    limit: usize,
) -> Result<Page<StoredChat, ChatCursor>, StoreError> {
    let limit = page_limit(limit);
    if limit == 0 {
        return Ok(Page {
            items: Vec::new(),
            next: None,
        });
    }
    let fetch = fetch_limit(limit);
    let rows = match (filter, after) {
        (ChatFilter::All, None) => query(conn, PAGE_ALL_FIRST, rusqlite::params![fetch])?,
        (ChatFilter::All, Some(after)) => query(
            conn,
            PAGE_ALL_AFTER,
            rusqlite::params![after.last_ts, after.pk.get(), fetch],
        )?,
        (ChatFilter::Session(key), None) => query(
            conn,
            PAGE_SESSION_FIRST,
            rusqlite::params![key.server.to_string(), key.name, fetch],
        )?,
        (ChatFilter::Session(key), Some(after)) => query(
            conn,
            PAGE_SESSION_AFTER,
            rusqlite::params![
                key.server.to_string(),
                key.name,
                after.last_ts,
                after.pk.get(),
                fetch
            ],
        )?,
    };
    Ok(into_page(rows, limit, |chat| ChatCursor {
        last_ts: chat.chat.last_ts,
        pk: chat.pk,
    }))
}

/// One page of the inbox (spec M3-08, R2): the chats `filter` lets through,
/// newest `last_ts` first, ties broken by the higher row id, from below
/// `after`. A chat that is new or moves up later is above the cursor, so the
/// next pages neither repeat nor skip a chat that was there. `limit` is
/// capped at [`MAX_PAGE_LIMIT`](crate::repo::MAX_PAGE_LIMIT); 0 gives an
/// empty page.
///
/// The chats of several sessions are read session by session, each on its
/// index, and merged.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn inbox(
    conn: &ReadConn<'_>,
    filter: &InboxFilter,
    after: Option<ChatCursor>,
    limit: usize,
) -> Result<Page<StoredChat, ChatCursor>, StoreError> {
    let limit = page_limit(limit);
    if limit == 0 {
        return Ok(Page {
            items: Vec::new(),
            next: None,
        });
    }
    let fetch = fetch_limit(limit);
    // No chat is at `i64::MAX`: the first page starts above every one.
    let (ts, pk) = after.map_or((i64::MAX, i64::MAX), |after| {
        (after.last_ts, after.pk.get())
    });
    let InboxFilter {
        sessions,
        unread_only,
        groups_only,
        label_id,
        archived,
    } = filter;
    let rows = if sessions.is_empty() {
        query(
            conn,
            INBOX_ALL,
            rusqlite::params![ts, pk, archived, unread_only, groups_only, label_id, fetch],
        )?
    } else {
        let mut sessions: Vec<&SessionKey> = sessions.iter().collect();
        sessions.sort();
        sessions.dedup();
        let mut rows = Vec::new();
        for key in sessions {
            rows.extend(query(
                conn,
                INBOX_SESSION,
                rusqlite::params![
                    ts,
                    pk,
                    archived,
                    unread_only,
                    groups_only,
                    label_id,
                    fetch,
                    key.server.to_string(),
                    key.name
                ],
            )?);
        }
        // Each session's rows are in order: the newest of all of them, one
        // past the page, are the page.
        rows.sort_by_key(|row| std::cmp::Reverse((row.chat.last_ts, row.pk)));
        rows.truncate(limit.saturating_add(1));
        rows
    };
    Ok(into_page(rows, limit, |chat| ChatCursor {
        last_ts: chat.chat.last_ts,
        pk: chat.pk,
    }))
}

/// The chats of `chats` that [`inbox`] lists for `filter` (spec M3-09,
/// R11), on any of its pages: its filter, without a cursor or a limit. They
/// come in the inbox's order, newest `last_ts` first, ties broken by the
/// higher row id, each once. A chat that isn't stored, or that `filter`
/// doesn't list, is left out.
///
/// Each chat is one lookup on the chats' key.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn inbox_chats(
    conn: &ReadConn<'_>,
    filter: &InboxFilter,
    chats: &[(SessionKey, ChatId)],
) -> Result<Vec<StoredChat>, StoreError> {
    let InboxFilter {
        sessions,
        unread_only,
        groups_only,
        label_id,
        archived,
    } = filter;
    let mut rows = Vec::new();
    for (session, chat_id) in chats {
        // The inbox's own choice of query for this chat's session.
        let sql = if sessions.is_empty() {
            INBOX_ALL_CHAT
        } else if sessions.contains(session) {
            INBOX_SESSION_CHAT
        } else {
            continue;
        };
        rows.extend(query(
            conn,
            sql,
            rusqlite::params![
                i64::MAX,
                i64::MAX,
                archived,
                unread_only,
                groups_only,
                label_id,
                1,
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
        )?);
    }
    rows.sort_by_key(|row| std::cmp::Reverse((row.chat.last_ts, row.pk)));
    rows.dedup_by_key(|row| row.pk);
    Ok(rows)
}

/// Runs a chat query and decodes its rows.
fn query(
    conn: &ReadConn<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<StoredChat>, StoreError> {
    let raw = conn
        .inner
        .prepare_cached(sql)?
        .query_map(params, RawChat::from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawChat::decode).collect()
}

/// A chat row as SQLite returns it, before decoding.
struct RawChat {
    pk: i64,
    server_id: String,
    session: String,
    chat_id: String,
    name: Option<String>,
    avatar_media: Option<String>,
    last_msg_pk: Option<i64>,
    last_ts: i64,
    unread: i64,
    unread_mentions: i64,
    archived: bool,
    pinned: bool,
    muted_until: Option<i64>,
    draft: Option<String>,
    raw_json: Option<String>,
}

impl RawChat {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            pk: row.get(0)?,
            server_id: row.get(1)?,
            session: row.get(2)?,
            chat_id: row.get(3)?,
            name: row.get(4)?,
            avatar_media: row.get(5)?,
            last_msg_pk: row.get(6)?,
            last_ts: row.get(7)?,
            unread: row.get(8)?,
            unread_mentions: row.get(9)?,
            archived: row.get(10)?,
            pinned: row.get(11)?,
            muted_until: row.get(12)?,
            draft: row.get(13)?,
            raw_json: row.get(14)?,
        })
    }

    fn decode(self) -> Result<StoredChat, StoreError> {
        let count = |n: i64, column| u32::try_from(n).map_err(|_| corrupt("chats", column));
        Ok(StoredChat {
            pk: ChatPk(self.pk),
            chat: Chat {
                session: SessionKey {
                    server: self
                        .server_id
                        .parse()
                        .map_err(|_| corrupt("chats", "server_id"))?,
                    name: self.session,
                },
                chat_id: ChatId::parse(&self.chat_id).map_err(|_| corrupt("chats", "chat_id"))?,
                name: self.name,
                avatar_media: self.avatar_media,
                last_msg_pk: self.last_msg_pk.map(MessagePk::new),
                last_ts: self.last_ts,
                unread: count(self.unread, "unread")?,
                unread_mentions: count(self.unread_mentions, "unread_mentions")?,
                archived: self.archived,
                pinned: self.pinned,
                muted_until: self.muted_until,
                draft: self.draft,
                raw_json: self.raw_json,
            },
        })
    }
}

/// The people with a name, in the sessions `?1` (a JSON array of
/// `[server, name]` pairs): their direct chats (`@c.us` and `@lid`) with a
/// stored name, which the store keeps under their canonical ids. Only those
/// sessions' chats are read, through an index that starts with (server,
/// session). For a search by sender (spec M3-21, review H1).
const NAMED_PEOPLE_IN: &str = "SELECT c.server_id, c.session, c.chat_id, c.name \
     FROM json_each(?1) AS s CROSS JOIN chats AS c \
     WHERE c.server_id = s.value ->> 0 AND c.session = s.value ->> 1 \
     AND c.kind IN ('contact', 'lid') AND c.name IS NOT NULL AND c.name <> ''";

/// The same in every session, without what is kept apart of an earlier
/// account: every chat is read.
const NAMED_PEOPLE_ALL: &str = concat!(
    "SELECT server_id, session, chat_id, name FROM chats \
     WHERE kind IN ('contact', 'lid') AND name IS NOT NULL AND name <> '' AND ",
    of_a_current_account!("session")
);

/// The people the app names by their direct chat's name, in `scope`: each
/// with their session, id and name, in no order (spec M3-21, review H1). A
/// row whose key doesn't decode is left out. It reads the chats of the
/// sessions through an index, or every chat for [`SessionScope::All`].
///
/// # Errors
///
/// Any SQLite error.
pub fn named_people(
    conn: &ReadConn<'_>,
    scope: SessionScope<'_>,
) -> Result<Vec<(SessionKey, ChatId, String)>, StoreError> {
    let row = |row: &Row<'_>| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    };
    let rows = match scope.pairs() {
        None => conn
            .inner
            .prepare_cached(NAMED_PEOPLE_ALL)?
            .query_map([], row)?
            .collect::<Result<Vec<_>, _>>()?,
        Some(pairs) => conn
            .inner
            .prepare_cached(NAMED_PEOPLE_IN)?
            .query_map([pairs], row)?
            .collect::<Result<Vec<_>, _>>()?,
    };
    Ok(rows
        .into_iter()
        .filter_map(|(server, name, chat_id, chat_name)| {
            let key = SessionKey {
                server: server.parse().ok()?,
                name,
            };
            Some((key, ChatId::parse(&chat_id).ok()?, chat_name))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use rusqlite::Connection;

    use super::*;
    use crate::test_support::{self as support, TempDir};

    fn all_pages(conn: &Connection, filter: &ChatFilter, limit: usize) -> Vec<StoredChat> {
        let mut out = Vec::new();
        let mut after = None;
        loop {
            let page = page(&ReadConn::new(conn), filter, after, limit).expect("pages");
            assert!(page.items.len() <= limit);
            out.extend(page.items);
            match page.next {
                Some(next) => after = Some(next),
                None => return out,
            }
        }
    }

    /// Spec M3-06, R6: a chat reaches the start of its history once, and an
    /// upsert of its synced columns keeps the mark.
    #[test]
    fn a_chat_keeps_the_mark_that_its_history_started() {
        let dir = TempDir::new("chat-history-start");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let friend = support::chat_id("22222222222");
        let w = WriteConn::new(&conn);
        let reached =
            || history_start_reached(&ReadConn::new(&conn), &key, &friend).expect("reads");
        assert!(!reached(), "no chat");
        assert!(matches!(
            set_history_start_reached(&w, &key, &friend),
            Err(StoreError::NotFound)
        ));
        upsert(&w, &support::chat(&key, &friend, 10)).expect("stores");
        assert!(!reached(), "a new chat");
        set_history_start_reached(&w, &key, &friend).expect("marks");
        assert!(reached());
        let renamed = Chat {
            name: Some("Friend".to_owned()),
            ..support::chat(&key, &friend, 20)
        };
        upsert(&w, &renamed).expect("stores");
        assert!(reached(), "an upsert keeps it");
    }

    /// Spec M3-06b, R1: where a chat's head refresh goes on is kept until it
    /// is cleared, also over an upsert of the chat's synced columns. A chat
    /// that isn't stored has none, and can't get one.
    #[test]
    fn a_chat_keeps_where_its_head_refresh_goes_on() {
        let dir = TempDir::new("chat-head-cursor");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let friend = support::chat_id("22222222222");
        let other = support::chat_id("33333333333");
        let w = WriteConn::new(&conn);
        let cursor = |chat| head_cursor(&ReadConn::new(&conn), &key, chat).expect("reads");
        let at = HeadCursor {
            newest: 1_767_139_200,
            offset: 450,
        };
        assert_eq!(cursor(&friend), None, "no chat");
        assert!(matches!(
            set_head_cursor(&w, &key, &friend, Some(at)),
            Err(StoreError::NotFound)
        ));
        upsert(&w, &support::chat(&key, &friend, 10)).expect("stores");
        upsert(&w, &support::chat(&key, &other, 10)).expect("stores");
        assert_eq!(cursor(&friend), None, "a new chat");
        set_head_cursor(&w, &key, &friend, Some(at)).expect("keeps");
        assert_eq!(cursor(&friend), Some(at));
        assert_eq!(cursor(&other), None, "one chat's");
        let renamed = Chat {
            name: Some("Friend".to_owned()),
            ..support::chat(&key, &friend, 20)
        };
        upsert(&w, &renamed).expect("stores");
        assert_eq!(cursor(&friend), Some(at), "an upsert keeps it");
        set_head_cursor(&w, &key, &friend, None).expect("clears");
        assert_eq!(cursor(&friend), None);
    }

    /// Spec M3-06, R5: the newest message time of a session is the highest
    /// `last_ts` of its chats that have a last message.
    #[test]
    fn the_newest_message_time_of_a_session() {
        let dir = TempDir::new("chat-newest-ts");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        let newest = || newest_ts(&ReadConn::new(&conn), &key).expect("reads");
        assert_eq!(newest(), None);
        upsert(&w, &support::chat(&key, &support::chat_id("2"), 0)).expect("stores");
        assert_eq!(newest(), None, "a chat without a message");
        for (n, ts) in [("3", 300), ("4", 400)] {
            let friend = support::chat_id(n);
            let message = support::message(&key, &friend, "AAAA", ts);
            let pk = crate::repo::messages::upsert(&w, &message).expect("stores");
            let chat = Chat {
                last_msg_pk: Some(pk),
                ..support::chat(&key, &friend, ts)
            };
            upsert(&w, &chat).expect("stores");
        }
        assert_eq!(newest(), Some(400));
        let other = support::session_key(key.server, "other");
        assert_eq!(
            newest_ts(&ReadConn::new(&conn), &other).expect("reads"),
            None
        );
    }

    #[test]
    fn chat_upsert_by_key_keeps_its_pk() {
        let dir = TempDir::new("chat-upsert");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let first = upsert(&WriteConn::new(&conn), &support::chat(&key, &id, 10)).expect("inserts");
        let changed = Chat {
            name: Some("Renamed".to_owned()),
            last_ts: 20,
            ..support::chat(&key, &id, 10)
        };
        let second = upsert(&WriteConn::new(&conn), &changed).expect("replaces");
        assert_eq!(first, second);
        let stored = get(&ReadConn::new(&conn), &key, &id).expect("reads");
        assert_eq!(
            stored,
            Some(StoredChat {
                pk: first,
                chat: changed
            })
        );
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM chats", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(rows, 1);
    }

    /// Ingest and sync deliver the same chat again and again with WAHA's
    /// data only. That must never wipe what the app owns: unread counts,
    /// archive, pin, mute and the draft.
    #[test]
    fn chat_upsert_keeps_the_app_owned_columns() {
        let dir = TempDir::new("chat-app-owned");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let local = Chat {
            unread: 7,
            unread_mentions: 2,
            archived: true,
            pinned: true,
            muted_until: Some(1_800_000_000),
            draft: Some("half a thought".to_owned()),
            ..support::chat(&key, &id, 10)
        };
        let pk = upsert(&WriteConn::new(&conn), &local).expect("inserts");

        let from_waha = Chat {
            name: Some("Renamed".to_owned()),
            avatar_media: Some("hash-2".to_owned()),
            last_msg_pk: Some(MessagePk::new(9)),
            raw_json: Some(r#"{"engine":"y"}"#.to_owned()),
            ..support::chat(&key, &id, 20)
        };
        assert_eq!(
            upsert(&WriteConn::new(&conn), &from_waha).expect("updates"),
            pk
        );
        let expected = Chat {
            unread: local.unread,
            unread_mentions: local.unread_mentions,
            archived: local.archived,
            pinned: local.pinned,
            muted_until: local.muted_until,
            draft: local.draft.clone(),
            ..from_waha
        };
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &id).expect("reads"),
            Some(StoredChat { pk, chat: expected })
        );
    }

    /// The store doesn't order the last message: an upsert writes
    /// `last_ts` and `last_msg_pk` as given, older or `None` included.
    /// Ordering them is the caller's job until the owner decides otherwise
    /// (#30, #67).
    #[test]
    fn chat_upsert_writes_the_last_message_as_given() {
        let dir = TempDir::new("chat-last-message");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let newer = Chat {
            last_msg_pk: Some(MessagePk::new(9)),
            ..support::chat(&key, &id, 20)
        };
        let pk = upsert(&WriteConn::new(&conn), &newer).expect("inserts");
        let older = support::chat(&key, &id, 10);
        assert_eq!(upsert(&WriteConn::new(&conn), &older).expect("updates"), pk);
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &id).expect("reads"),
            Some(StoredChat { pk, chat: older })
        );
    }

    /// Each setter changes its own columns of one chat, and only those; a
    /// chat that doesn't exist gives `NotFound`.
    #[test]
    fn chat_setters_change_only_their_columns() {
        let dir = TempDir::new("chat-setters");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let other = support::chat_id("15550002222");
        let pk = upsert(&WriteConn::new(&conn), &support::chat(&key, &id, 10)).expect("inserts");
        upsert(&WriteConn::new(&conn), &support::chat(&key, &other, 10)).expect("inserts");
        let read = |id: &ChatId| {
            get(&ReadConn::new(&conn), &key, id)
                .expect("reads")
                .expect("exists")
        };

        let w = WriteConn::new(&conn);
        set_unread(&w, &key, &id, 7, 2).expect("sets");
        set_archived(&w, &key, &id, true).expect("sets");
        set_pinned(&w, &key, &id, true).expect("sets");
        set_muted_until(&w, &key, &id, Some(1_800_000_000)).expect("sets");
        set_draft(&w, &key, &id, Some("half a thought")).expect("sets");
        let expected = Chat {
            unread: 7,
            unread_mentions: 2,
            archived: true,
            pinned: true,
            muted_until: Some(1_800_000_000),
            draft: Some("half a thought".to_owned()),
            ..support::chat(&key, &id, 10)
        };
        assert_eq!(
            read(&id),
            StoredChat {
                pk,
                chat: expected.clone()
            }
        );
        assert_eq!(read(&other).chat, support::chat(&key, &other, 10));

        set_unread(&w, &key, &id, 0, 0).expect("sets");
        set_archived(&w, &key, &id, false).expect("sets");
        set_pinned(&w, &key, &id, false).expect("sets");
        set_muted_until(&w, &key, &id, None).expect("sets");
        set_draft(&w, &key, &id, None).expect("sets");
        assert_eq!(read(&id).chat, support::chat(&key, &id, 10));

        let missing = support::chat_id("15550009999");
        let elsewhere = support::session_key(key.server, "other");
        for (session, chat) in [(&key, &missing), (&elsewhere, &id)] {
            for result in [
                set_unread(&w, session, chat, 1, 0),
                set_archived(&w, session, chat, true),
                set_pinned(&w, session, chat, true),
                set_muted_until(&w, session, chat, Some(1)),
                set_draft(&w, session, chat, Some("x")),
            ] {
                assert!(matches!(result, Err(StoreError::NotFound)), "{result:?}");
            }
        }
    }

    #[test]
    fn chat_get_round_trips_every_column() {
        let dir = TempDir::new("chat-round-trip");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let cases = [
            ("15550001111@c.us", "contact"),
            ("100000000000001@lid", "lid"),
            ("120363000000000002@g.us", "group"),
            ("120363000000000003@newsletter", "newsletter"),
            ("status@broadcast", "status"),
            ("1234567890@broadcast", "broadcast"),
        ];
        for (n, (raw, expected_kind)) in cases.into_iter().enumerate() {
            let id = ChatId::parse(raw).expect("valid");
            let n = i64::try_from(n).expect("small");
            let chat = Chat {
                session: key.clone(),
                chat_id: id.clone(),
                name: Some(format!("Chat {n}")),
                avatar_media: Some(format!("hash-{n}")),
                last_msg_pk: Some(MessagePk::new(40 + n)),
                last_ts: 1_767_139_200 + n,
                unread: 7,
                unread_mentions: 2,
                archived: true,
                pinned: true,
                muted_until: Some(1_800_000_000),
                draft: Some("half a thought".to_owned()),
                raw_json: Some(r#"{"engine":"x"}"#.to_owned()),
            };
            let pk = upsert(&WriteConn::new(&conn), &chat).expect("inserts");
            assert_eq!(
                get(&ReadConn::new(&conn), &key, &id).expect("reads"),
                Some(StoredChat { pk, chat })
            );
            let stored_kind: String = conn
                .query_row("SELECT kind FROM chats WHERE pk = ?1", [pk.get()], |row| {
                    row.get(0)
                })
                .expect("reads kind");
            assert_eq!(stored_kind, expected_kind, "{raw}");
            assert_eq!(kind(&id), expected_kind);
        }
        let other = support::session_key(key.server, "other");
        let id = ChatId::parse(cases[0].0).expect("valid");
        assert_eq!(
            get(&ReadConn::new(&conn), &other, &id).expect("reads"),
            None
        );
    }

    #[test]
    fn chats_page_orders_by_last_ts_desc_then_pk() {
        let dir = TempDir::new("chat-order");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        // Shared last_ts values: the higher pk comes first among equals.
        let times = [5, 9, 5, 0, 9, 7, 5];
        let mut expected = Vec::new();
        for (n, ts) in times.into_iter().enumerate() {
            let id = support::chat_id(&format!("1555000{n:04}"));
            let pk =
                upsert(&WriteConn::new(&conn), &support::chat(&key, &id, ts)).expect("inserts");
            expected.push((ts, pk));
        }
        expected.sort_by(|a, b| b.cmp(a));
        let page =
            page(&ReadConn::new(&conn), &ChatFilter::Session(key), None, 100).expect("pages");
        let got: Vec<(i64, ChatPk)> = page.items.iter().map(|c| (c.chat.last_ts, c.pk)).collect();
        assert_eq!(got, expected);
        assert_eq!(page.next, None);
    }

    #[test]
    fn chats_page_cursor_visits_every_chat_once() {
        let dir = TempDir::new("chat-cursor");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        for n in 0..53_i64 {
            let id = support::chat_id(&format!("1555000{n:04}"));
            upsert(&WriteConn::new(&conn), &support::chat(&key, &id, n % 6)).expect("inserts");
        }
        for limit in [1, 4, 10, 53, 100] {
            let all = all_pages(&conn, &ChatFilter::Session(key.clone()), limit);
            assert_eq!(all.len(), 53, "limit {limit}");
            let unique: HashSet<ChatPk> = all.iter().map(|c| c.pk).collect();
            assert_eq!(unique.len(), 53, "no duplicates at limit {limit}");
            assert!(
                all.windows(2)
                    .all(|w| (w[0].chat.last_ts, w[0].pk) > (w[1].chat.last_ts, w[1].pk)),
                "strict order at limit {limit}"
            );
        }
    }

    #[test]
    fn chats_page_can_filter_by_session() {
        let dir = TempDir::new("chat-filter");
        let conn = support::migrated_conn(&dir);
        let one = support::seed_session(&conn);
        let two = support::session_key(one.server, "work");
        crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(two.clone()))
            .expect("inserts");
        let id = support::chat_id("15550001111");
        let in_one = upsert(&WriteConn::new(&conn), &support::chat(&one, &id, 1)).expect("inserts");
        let in_two = upsert(&WriteConn::new(&conn), &support::chat(&two, &id, 2)).expect("inserts");

        let pks = |filter: ChatFilter| -> Vec<ChatPk> {
            all_pages(&conn, &filter, 10)
                .into_iter()
                .map(|c| c.pk)
                .collect()
        };
        assert_eq!(pks(ChatFilter::Session(one.clone())), [in_one]);
        assert_eq!(pks(ChatFilter::Session(two)), [in_two]);
        assert_eq!(pks(ChatFilter::All), [in_two, in_one]);
        let elsewhere = support::session_key(support::server_id(9), "default");
        assert_eq!(pks(ChatFilter::Session(elsewhere)), []);
    }

    #[test]
    fn chats_page_limit_zero_is_empty_and_large_limits_are_capped() {
        let dir = TempDir::new("chat-limits");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        for n in 0..502_i64 {
            let id = support::chat_id(&format!("1555000{n:04}"));
            upsert(&WriteConn::new(&conn), &support::chat(&key, &id, n)).expect("inserts");
        }
        let empty = page(&ReadConn::new(&conn), &ChatFilter::All, None, 0).expect("pages");
        assert_eq!(
            empty,
            Page {
                items: vec![],
                next: None
            }
        );
        let capped = page(&ReadConn::new(&conn), &ChatFilter::All, None, 10_000).expect("pages");
        assert_eq!(capped.items.len(), crate::repo::MAX_PAGE_LIMIT);
        assert!(capped.next.is_some());
    }

    // ---- The inbox (spec M3-08, R2; AC1) -----------------------------------------

    /// Every inbox page of `filter` from the top, in page order.
    fn inbox_pages(conn: &Connection, filter: &InboxFilter, limit: usize) -> Vec<StoredChat> {
        let mut out = Vec::new();
        let mut after = None;
        loop {
            let page = inbox(&ReadConn::new(conn), filter, after, limit).expect("pages");
            assert!(page.items.len() <= limit);
            out.extend(page.items);
            match page.next {
                Some(next) => after = Some(next),
                None => return out,
            }
        }
    }

    /// The ids of the chats in every inbox page of `filter`, in page order.
    fn inbox_ids(conn: &Connection, filter: &InboxFilter) -> Vec<String> {
        inbox_pages(conn, filter, 2)
            .into_iter()
            .map(|row| row.chat.chat_id.to_string())
            .collect()
    }

    /// Stores the chat `id` of `session` with this last message time, and
    /// returns its row id.
    fn store_chat(conn: &Connection, session: &SessionKey, id: &str, last_ts: i64) -> ChatPk {
        let id = ChatId::parse(id).expect("a chat id");
        upsert(&WriteConn::new(conn), &support::chat(session, &id, last_ts)).expect("stores")
    }

    /// R2: status updates and channels are never in the inbox; people,
    /// groups and broadcast lists are, newest first.
    #[test]
    fn the_inbox_leaves_out_status_updates_and_channels() {
        let dir = TempDir::new("inbox-kinds");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        for (id, ts) in [
            ("15550001111@c.us", 6),
            ("status@broadcast", 5),
            ("100000000000001@lid", 4),
            ("120363000000000003@newsletter", 3),
            ("120363000000000002@g.us", 2),
            ("1234567890@broadcast", 1),
        ] {
            store_chat(&conn, &key, id, ts);
        }
        assert_eq!(
            inbox_ids(&conn, &InboxFilter::default()),
            [
                "15550001111@c.us",
                "100000000000001@lid",
                "120363000000000002@g.us",
                "1234567890@broadcast"
            ]
        );
    }

    /// R2: the sessions asked for, in one order across them, each chat once
    /// at any page size. None means every session's, but for what is kept
    /// apart of an earlier account.
    #[test]
    fn the_inbox_lists_the_sessions_asked_for_in_one_order() {
        let dir = TempDir::new("inbox-sessions");
        let conn = support::migrated_conn(&dir);
        let one = support::seed_session(&conn);
        let two = support::session_key(one.server, "work");
        let three = support::session_key(one.server, "shop");
        let apart = support::session_key(one.server, "\u{1}7");
        for key in [&two, &three] {
            crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(key.clone()))
                .expect("stores");
        }
        let mut expected = Vec::new();
        for n in 0..12_i64 {
            let session = [&one, &two, &three][usize::try_from(n % 3).expect("small")];
            // Shared times across the sessions: the higher pk first.
            let pk = store_chat(&conn, session, &format!("1555000{n:04}@c.us"), n / 2);
            if session != &two {
                expected.push((n / 2, pk));
            }
        }
        store_chat(&conn, &apart, "15550009999@c.us", 100);
        expected.sort_by(|a, b| b.cmp(a));
        let filter = InboxFilter {
            sessions: vec![three.clone(), one.clone(), three.clone()],
            ..InboxFilter::default()
        };
        for limit in [1, 2, 3, 5, 8, 100] {
            let got: Vec<(i64, ChatPk)> = inbox_pages(&conn, &filter, limit)
                .iter()
                .map(|row| (row.chat.last_ts, row.pk))
                .collect();
            assert_eq!(got, expected, "limit {limit}");
        }
        let every = inbox_pages(&conn, &InboxFilter::default(), 5);
        assert_eq!(
            every.len(),
            12,
            "the three sessions, without the one kept apart"
        );
        assert!(every.iter().all(|row| row.chat.session != apart));
        let elsewhere = InboxFilter {
            sessions: vec![support::session_key(support::server_id(9), "default")],
            ..InboxFilter::default()
        };
        assert_eq!(inbox_ids(&conn, &elsewhere), Vec::<String>::new());
    }

    /// R2: `unread_only` lists the chats with unread messages, mentions or
    /// not.
    #[test]
    fn the_inbox_can_list_only_unread_chats() {
        let dir = TempDir::new("inbox-unread");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        for (number, ts, unread) in [("1", 3, 2), ("2", 2, 0), ("3", 1, 1)] {
            let id = support::chat_id(number);
            upsert(&w, &support::chat(&key, &id, ts)).expect("stores");
            set_unread(&w, &key, &id, unread, 0).expect("sets");
        }
        let unread = InboxFilter {
            unread_only: true,
            ..InboxFilter::default()
        };
        assert_eq!(inbox_ids(&conn, &unread), ["1@c.us", "3@c.us"]);
        assert_eq!(inbox_ids(&conn, &InboxFilter::default()).len(), 3);
    }

    /// R2: `groups_only` lists the groups.
    #[test]
    fn the_inbox_can_list_only_groups() {
        let dir = TempDir::new("inbox-groups");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        store_chat(&conn, &key, "120363000000000001@g.us", 3);
        store_chat(&conn, &key, "15550001111@c.us", 2);
        store_chat(&conn, &key, "120363000000000002@g.us", 1);
        let groups = InboxFilter {
            groups_only: true,
            ..InboxFilter::default()
        };
        assert_eq!(
            inbox_ids(&conn, &groups),
            ["120363000000000001@g.us", "120363000000000002@g.us"]
        );
    }

    /// R2: `label_id` lists the chats with that label of their own session.
    #[test]
    fn the_inbox_can_list_only_the_chats_of_a_label() {
        let dir = TempDir::new("inbox-label");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let work = support::session_key(key.server, "work");
        crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(work.clone()))
            .expect("stores");
        let tagged = store_chat(&conn, &key, "1@c.us", 4);
        store_chat(&conn, &key, "2@c.us", 3);
        let other_label = store_chat(&conn, &key, "3@c.us", 2);
        let other_session = store_chat(&conn, &work, "4@c.us", 1);
        let server = key.server.to_string();
        conn.execute_batch(&format!(
            "INSERT INTO labels (pk, server_id, session, id, name) VALUES
                 (1, '{server}', 'default', '7', 'New'),
                 (2, '{server}', 'default', '8', 'Paid'),
                 (3, '{server}', 'work', '7', 'New');
             INSERT INTO chat_labels (chat_pk, label_pk) VALUES
                 ({tagged}, 1), ({tagged}, 2), ({other_label}, 2), ({other_session}, 3);",
            tagged = tagged.get(),
            other_label = other_label.get(),
            other_session = other_session.get(),
        ))
        .expect("labels the chats");
        let label = |id: &str, sessions: Vec<SessionKey>| InboxFilter {
            sessions,
            label_id: Some(id.to_owned()),
            ..InboxFilter::default()
        };
        assert_eq!(
            inbox_ids(&conn, &label("7", Vec::new())),
            ["1@c.us", "4@c.us"]
        );
        assert_eq!(inbox_ids(&conn, &label("7", vec![key.clone()])), ["1@c.us"]);
        assert_eq!(
            inbox_ids(&conn, &label("8", Vec::new())),
            ["1@c.us", "3@c.us"]
        );
        assert_eq!(
            inbox_ids(&conn, &label("9", Vec::new())),
            Vec::<String>::new()
        );
    }

    /// R2: `archived: false` hides the archived chats, and `true` shows only
    /// them.
    #[test]
    fn the_inbox_hides_archived_chats_or_shows_only_them() {
        let dir = TempDir::new("inbox-archived");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        for (number, ts, archived) in [("1", 3, false), ("2", 2, true), ("3", 1, false)] {
            let id = support::chat_id(number);
            upsert(&w, &support::chat(&key, &id, ts)).expect("stores");
            set_archived(&w, &key, &id, archived).expect("sets");
        }
        assert_eq!(
            inbox_ids(&conn, &InboxFilter::default()),
            ["1@c.us", "3@c.us"]
        );
        let archived = InboxFilter {
            archived: true,
            ..InboxFilter::default()
        };
        assert_eq!(inbox_ids(&conn, &archived), ["2@c.us"]);
    }

    /// Spec M3-09, R11: the inbox's kind rule outside SQL is the SQL's own.
    /// Each kind of id is listed by the inbox exactly when
    /// `listed_in_inbox` says so.
    #[test]
    fn listed_in_inbox_is_the_inbox_sqls_rule() {
        let dir = TempDir::new("inbox-listed");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let ids = [
            "15550001111@c.us",
            "status@broadcast",
            "100000000000001@lid",
            "120363000000000003@newsletter",
            "120363000000000002@g.us",
            "1234567890@broadcast",
        ];
        for (ts, id) in (1_i64..).zip(ids) {
            store_chat(&conn, &key, id, ts);
        }
        let listed = inbox_ids(&conn, &InboxFilter::default());
        for id in ids {
            let chat_id = ChatId::parse(id).expect("a chat id");
            assert_eq!(
                listed_in_inbox(&chat_id),
                listed.iter().any(|listed| listed == id),
                "{id}"
            );
        }
    }

    /// The sessions of [`inbox_world`]: the seeded one, a second, and one
    /// kept apart of an earlier account.
    struct World {
        one: SessionKey,
        work: SessionKey,
        apart: SessionKey,
        /// Every stored chat's key.
        chats: Vec<(SessionKey, ChatId)>,
    }

    /// Chats for every filter of the inbox: each kind, two in one second,
    /// unread, archived, labelled, in two sessions and one kept apart.
    fn inbox_world(conn: &Connection) -> World {
        let one = support::seed_session(conn);
        let work = support::session_key(one.server, "work");
        let apart = support::session_key(one.server, "\u{1}7");
        crate::repo::sessions::upsert(&WriteConn::new(conn), &support::session(work.clone()))
            .expect("stores");
        let w = WriteConn::new(conn);
        let mut chats = Vec::new();
        let mut pks = HashMap::new();
        // (session, id, last_ts, unread, archived)
        for (session, id, ts, unread, archived) in [
            (&one, "1@c.us", 10, 2, false),
            (&one, "120363000000000001@g.us", 9, 1, false),
            (&one, "100000000000001@lid", 9, 0, false),
            (&one, "status@broadcast", 8, 4, false),
            (&one, "120363000000000003@newsletter", 7, 1, false),
            (&one, "1234567890@broadcast", 6, 0, false),
            (&one, "2@c.us", 5, 0, true),
            (&one, "120363000000000002@g.us", 4, 3, true),
            (&work, "1@c.us", 10, 0, false),
            (&work, "3@c.us", 3, 1, false),
            (&work, "120363000000000004@g.us", 2, 0, false),
            (&apart, "1@c.us", 11, 5, false),
        ] {
            let chat_id = ChatId::parse(id).expect("a chat id");
            let pk = upsert(&w, &support::chat(session, &chat_id, ts)).expect("stores");
            set_unread(&w, session, &chat_id, unread, 0).expect("sets");
            set_archived(&w, session, &chat_id, archived).expect("sets");
            pks.insert((session.name.clone(), id), pk.get());
            chats.push((session.clone(), chat_id));
        }
        let server = one.server.to_string();
        conn.execute_batch(&format!(
            "INSERT INTO labels (pk, server_id, session, id, name) VALUES
                 (1, '{server}', 'default', '7', 'New'),
                 (2, '{server}', 'default', '8', 'Paid'),
                 (3, '{server}', 'work', '7', 'New');
             INSERT INTO chat_labels (chat_pk, label_pk) VALUES
                 ({a}, 1), ({b}, 2), ({c}, 3);",
            a = pks[&("default".to_owned(), "1@c.us")],
            b = pks[&("default".to_owned(), "2@c.us")],
            c = pks[&("work".to_owned(), "3@c.us")],
        ))
        .expect("labels the chats");
        World {
            one,
            work,
            apart,
            chats,
        }
    }

    /// Spec M3-09, R11 (AC7): for every filter, `inbox_chats` of every
    /// stored chat, in any order, with one that isn't stored and one twice,
    /// is what the inbox's pages list, in their order.
    #[test]
    fn inbox_chats_lists_what_the_inbox_lists() {
        let dir = TempDir::new("inbox-chats");
        let conn = support::migrated_conn(&dir);
        let world = inbox_world(&conn);
        let elsewhere = support::session_key(support::server_id(9), "default");
        let mut asked = world.chats.clone();
        asked.reverse();
        asked.push(world.chats[0].clone());
        asked.push((world.one.clone(), support::chat_id("15559999999")));
        let session_sets = [
            Vec::new(),
            vec![world.one.clone()],
            vec![world.work.clone()],
            vec![world.work.clone(), world.one.clone(), world.work.clone()],
            vec![world.apart.clone()],
            vec![elsewhere],
        ];
        // Every other stored chat and one that isn't stored: the inbox's
        // pages without the chats not asked for (review L3).
        let mut every_other: Vec<(SessionKey, ChatId)> =
            world.chats.iter().step_by(2).cloned().collect();
        every_other.push((world.work.clone(), support::chat_id("15559999998")));
        let mut listed_some = 0;
        // Filters whose list has chats both in and out of `every_other`.
        let mut parted = 0;
        for sessions in &session_sets {
            for unread_only in [false, true] {
                for groups_only in [false, true] {
                    for label_id in [None, Some("7"), Some("8"), Some("9")] {
                        for archived in [false, true] {
                            let filter = InboxFilter {
                                sessions: sessions.clone(),
                                unread_only,
                                groups_only,
                                label_id: label_id.map(str::to_owned),
                                archived,
                            };
                            let expected: Vec<StoredChat> = inbox_pages(&conn, &filter, 3);
                            let got =
                                inbox_chats(&ReadConn::new(&conn), &filter, &asked).expect("reads");
                            assert_eq!(got, expected, "{filter:?}");
                            let part = inbox_chats(&ReadConn::new(&conn), &filter, &every_other)
                                .expect("reads");
                            let in_some: Vec<StoredChat> = expected
                                .iter()
                                .filter(|row| {
                                    every_other.contains(&(
                                        row.chat.session.clone(),
                                        row.chat.chat_id.clone(),
                                    ))
                                })
                                .cloned()
                                .collect();
                            assert_eq!(part, in_some, "every other chat: {filter:?}");
                            parted +=
                                usize::from(!in_some.is_empty() && in_some.len() < expected.len());
                            listed_some += usize::from(!expected.is_empty());
                        }
                    }
                }
            }
        }
        assert!(parted > 0, "the subset leaves out some listed chats");
        assert!(
            listed_some > 20,
            "the world lists something for most filters"
        );
    }

    /// Spec M3-09, R11: no chats asked, none listed.
    #[test]
    fn inbox_chats_of_no_chats_is_empty() {
        let dir = TempDir::new("inbox-chats-none");
        let conn = support::migrated_conn(&dir);
        inbox_world(&conn);
        let got = inbox_chats(&ReadConn::new(&conn), &InboxFilter::default(), &[]);
        assert_eq!(got.expect("reads"), Vec::new());
    }

    /// AC1 (R2): chats that arrive between two pages, newer or older than
    /// the cursor, don't move it: the next pages go on where the last one
    /// ended, and each chat that was there comes once. A new chat below the
    /// cursor comes in its place; the ones above it come as events.
    #[test]
    fn the_inbox_cursor_stays_stable_while_new_chats_arrive() {
        for unified in [true, false] {
            let dir = TempDir::new("inbox-stable");
            let conn = support::migrated_conn(&dir);
            let key = support::seed_session(&conn);
            for n in 0..20_i64 {
                // Two chats a second, so the cursor sits inside a second.
                store_chat(&conn, &key, &format!("1555000{n:04}@c.us"), 100 + n / 2);
            }
            let filter = InboxFilter {
                sessions: if unified {
                    Vec::new()
                } else {
                    vec![key.clone()]
                },
                ..InboxFilter::default()
            };
            let before: Vec<ChatPk> = inbox_pages(&conn, &filter, 100)
                .iter()
                .map(|row| row.pk)
                .collect();
            let first = inbox(&ReadConn::new(&conn), &filter, None, 5).expect("pages");
            let mut seen = first.items;
            let mut after = first.next;
            let mut n = 0;
            while let Some(cursor) = after {
                // Before each page: a new chat at the top, one in the
                // second of the cursor, and one below every chat, as a
                // message or the overview brings them.
                store_chat(&conn, &key, &format!("1666000{n:04}@c.us"), 1_000 + n);
                store_chat(&conn, &key, &format!("1888000{n:04}@c.us"), cursor.last_ts);
                store_chat(&conn, &key, &format!("1777000{n:04}@c.us"), n - 100);
                n += 1;
                let page = inbox(&ReadConn::new(&conn), &filter, Some(cursor), 5).expect("pages");
                seen.extend(page.items);
                after = page.next;
            }
            let kept: Vec<ChatPk> = seen
                .iter()
                .map(|row| row.pk)
                .filter(|pk| before.contains(pk))
                .collect();
            assert_eq!(kept, before, "each chat that was there, once, in order");
            let ids: Vec<String> = seen
                .iter()
                .map(|row| row.chat.chat_id.to_string())
                .collect();
            // The cursor's second orders by row id: a new chat there is
            // above the cursor too.
            for above in ["1666", "1888"] {
                assert!(!ids.iter().any(|id| id.starts_with(above)), "{ids:?}");
            }
            let below = ids.iter().filter(|id| id.starts_with("1777")).count();
            assert!(below > 0, "a chat below the cursor comes: {ids:?}");
            let unique: HashSet<ChatPk> = seen.iter().map(|row| row.pk).collect();
            assert_eq!(unique.len(), seen.len(), "no chat twice");
        }
    }

    #[test]
    fn chat_queries_use_their_indexes() {
        // Pinned word for word (the SQLite build is bundled, so the text is
        // the same on every OS). The cursor pages must show the cursor as
        // an index constraint (`last_ts<?`): a deep page then seeks to the
        // cursor instead of scanning every newer chat. Nothing sorts in a
        // TEMP B-TREE.
        const SESSION: &str = "SEARCH chats USING INDEX chats_by_session_last_ts \
                               (server_id=? AND session=?";
        const LABEL: &str = "CORRELATED SCALAR SUBQUERY 1\n\
                             SEARCH l USING COVERING INDEX sqlite_autoindex_labels_1 \
                             (server_id=? AND session=? AND id=?)\n\
                             SEARCH cl USING COVERING INDEX sqlite_autoindex_chat_labels_1 \
                             (chat_pk=? AND label_pk=?)";
        const KEY: &str = "SEARCH chats USING INDEX sqlite_autoindex_chats_1 \
                           (server_id=? AND session=? AND chat_id=?)";
        let dir = TempDir::new("chat-plans");
        let conn = support::migrated_conn(&dir);
        for (sql, expected) in [
            (
                PAGE_ALL_FIRST,
                "SCAN chats USING INDEX chats_by_last_ts".to_owned(),
            ),
            (
                PAGE_ALL_AFTER,
                "SEARCH chats USING INDEX chats_by_last_ts (last_ts<?)".to_owned(),
            ),
            (PAGE_SESSION_FIRST, format!("{SESSION})")),
            (PAGE_SESSION_AFTER, format!("{SESSION} AND last_ts<?)")),
            (ADD_UNREAD, "SEARCH chats USING INDEX sqlite_autoindex_chats_1 (server_id=? AND session=? AND chat_id=?)".to_owned()),
            // Spec M3-07, design notes: the totals are one query on the
            // session's index, never a scan of every chat.
            (UNREAD_TOTALS, format!("{SESSION})")),
            // Spec M3-08, R2: the inbox seeks to its cursor on the index of
            // its order, and looks up a label only for the chats it reads.
            (
                INBOX_ALL,
                format!("SEARCH chats USING INDEX chats_by_last_ts (last_ts<?)\n{LABEL}"),
            ),
            (INBOX_SESSION, format!("{SESSION} AND last_ts<?)\n{LABEL}")),
            // Spec M3-09, R11: one chat of the inbox is one lookup on the
            // chats' key, with no sort.
            (INBOX_ALL_CHAT, format!("{KEY}\n{LABEL}")),
            (INBOX_SESSION_CHAT, format!("{KEY}\n{LABEL}")),
            (
                UNREAD_BY_SESSION,
                "SCAN s USING COVERING INDEX sqlite_autoindex_sessions_1\n\
                 SEARCH c USING INDEX chats_by_session_last_ts (server_id=? AND session=?) LEFT-JOIN"
                    .to_owned(),
            ),
        ] {
            assert_eq!(support::query_plan(&conn, sql), expected);
        }
    }

    /// The counts of `id`: unread messages and mentions.
    fn unread_of(conn: &Connection, key: &SessionKey, id: &ChatId) -> (u32, u32) {
        let chat = get(&ReadConn::new(conn), key, id)
            .expect("reads")
            .expect("exists")
            .chat;
        (chat.unread, chat.unread_mentions)
    }

    /// Spec M3-07, R1, R4: each call counts one message, and a mention with
    /// it when there is one. Only that chat changes; one that isn't there
    /// gives `NotFound`.
    #[test]
    fn add_unread_counts_one_message_and_its_mention() {
        let dir = TempDir::new("chat-add-unread");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (id, other) = (
            support::chat_id("15550001111"),
            support::chat_id("15550002222"),
        );
        for chat in [&id, &other] {
            upsert(&WriteConn::new(&conn), &support::chat(&key, chat, 10)).expect("inserts");
        }
        let w = WriteConn::new(&conn);
        add_unread(&w, &key, &id, false).expect("counts");
        assert_eq!(unread_of(&conn, &key, &id), (1, 0));
        add_unread(&w, &key, &id, true).expect("counts");
        add_unread(&w, &key, &id, false).expect("counts");
        assert_eq!(unread_of(&conn, &key, &id), (3, 1));
        assert_eq!(unread_of(&conn, &key, &other), (0, 0));

        let missing = support::chat_id("15550009999");
        let elsewhere = support::session_key(key.server, "other");
        for (session, chat) in [(&key, &missing), (&elsewhere, &id)] {
            let result = add_unread(&w, session, chat, true);
            assert!(matches!(result, Err(StoreError::NotFound)), "{result:?}");
        }
    }

    /// A count at the column's range stays there instead of failing the
    /// write, like a merge's sum.
    #[test]
    fn add_unread_stops_at_the_columns_range() {
        let dir = TempDir::new("chat-add-unread-cap");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let w = WriteConn::new(&conn);
        upsert(&w, &support::chat(&key, &id, 10)).expect("inserts");
        set_unread(&w, &key, &id, u32::MAX, u32::MAX).expect("sets");
        add_unread(&w, &key, &id, true).expect("counts");
        assert_eq!(unread_of(&conn, &key, &id), (u32::MAX, u32::MAX));
    }

    /// Spec M3-07, R6: one session's totals: how many chats have unread
    /// messages, and the sums. Another session's chats don't count.
    #[test]
    fn unread_totals_sum_one_sessions_chats() {
        let dir = TempDir::new("chat-unread-totals");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = support::session_key(key.server, "work");
        let w = WriteConn::new(&conn);
        crate::repo::sessions::upsert(&w, &support::session(other.clone())).expect("inserts");
        for (session, number, unread, mentions) in [
            (&key, "15550000001", 3, 1),
            (&key, "15550000002", 0, 0),
            (&key, "15550000003", 2, 0),
            (&other, "15550000001", 5, 2),
        ] {
            let id = support::chat_id(number);
            upsert(&w, &support::chat(session, &id, 10)).expect("inserts");
            set_unread(&w, session, &id, unread, mentions).expect("sets");
        }
        let r = ReadConn::new(&conn);
        let totals = |session| unread_totals(&r, session).expect("sums");
        assert_eq!(
            totals(&key),
            UnreadTotals {
                chats: 2,
                messages: 5,
                mentions: 1
            }
        );
        assert_eq!(
            totals(&other),
            UnreadTotals {
                chats: 1,
                messages: 5,
                mentions: 2
            }
        );
        let empty = support::session_key(key.server, "empty");
        assert_eq!(totals(&empty), UnreadTotals::default());
    }

    /// Spec M3-07, R7: every session has its totals, zeros too. Rows kept
    /// apart for an earlier account and chats of a session without a row
    /// count for nobody.
    #[test]
    fn unread_by_session_lists_every_session_and_only_its_chats() {
        let dir = TempDir::new("chat-unread-by-session");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let quiet = support::session_key(key.server, "quiet");
        let w = WriteConn::new(&conn);
        crate::repo::sessions::upsert(&w, &support::session(quiet.clone())).expect("inserts");
        let apart = support::session_key(key.server, "\u{1}7");
        let gone = support::session_key(key.server, "gone");
        for (session, unread, mentions) in [(&key, 4, 1), (&apart, 9, 9), (&gone, 6, 6)] {
            let id = support::chat_id("15550000001");
            upsert(&w, &support::chat(session, &id, 10)).expect("inserts");
            set_unread(&w, session, &id, unread, mentions).expect("sets");
        }
        let listed = unread_by_session(&ReadConn::new(&conn)).expect("sums");
        assert_eq!(
            listed,
            [
                (
                    key,
                    UnreadTotals {
                        chats: 1,
                        messages: 4,
                        mentions: 1
                    }
                ),
                (quiet, UnreadTotals::default()),
            ]
        );
    }

    /// Spec M3-21, review H1: the people with a name are the named direct
    /// chats (`@c.us` and `@lid`) of the sessions asked for: every
    /// session's for [`SessionScope::All`], none for no sessions; not
    /// groups, and not a chat without a name.
    #[test]
    fn named_people_are_the_named_direct_chats_of_the_sessions() {
        let dir = TempDir::new("chats-named-people");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let work = support::session_key(support::server_id(1), "work");
        let write = WriteConn::new(&conn);
        crate::repo::sessions::upsert(&write, &support::session(work.clone())).expect("stores");
        let layla = support::chat_id("15550001111");
        let lid = support::lid("999");
        let group = ChatId::parse("120363000000000002@g.us").expect("valid");
        let nameless = support::chat_id("15550002222");
        for (session, id, name) in [
            (&key, &layla, Some("Layla")),
            (&key, &lid, Some("Omar")),
            (&key, &group, Some("Family")),
            (&key, &nameless, None),
            (&work, &layla, Some("Layla W")),
        ] {
            let chat = Chat {
                name: name.map(str::to_owned),
                ..support::chat(session, id, 1)
            };
            upsert(&write, &chat).expect("stores");
        }
        let read = ReadConn::new(&conn);
        let sorted = |mut people: Vec<(SessionKey, ChatId, String)>| {
            people.sort_by_key(|(_, _, name)| name.clone());
            people
        };
        assert_eq!(
            sorted(named_people(&read, SessionScope::All).expect("reads")),
            [
                (key.clone(), layla.clone(), "Layla".to_owned()),
                (work.clone(), layla.clone(), "Layla W".to_owned()),
                (key.clone(), lid, "Omar".to_owned()),
            ]
        );
        assert_eq!(
            named_people(&read, SessionScope::Sessions(std::slice::from_ref(&work)))
                .expect("reads"),
            [(work, layla, "Layla W".to_owned())]
        );
        assert_eq!(
            named_people(&read, SessionScope::Sessions(&[])).expect("reads"),
            []
        );
    }

    /// Spec M3-21, review 2 M3: with sessions, the named people are read
    /// through the chats' (server, session, …) index, only those sessions'
    /// chats; for [`SessionScope::All`], every chat once. Pinned word for
    /// word.
    #[test]
    fn named_people_reads_only_the_sessions_chats_through_an_index() {
        let dir = TempDir::new("chats-named-plan");
        let conn = support::migrated_conn(&dir);
        assert_eq!(
            support::query_plan(&conn, NAMED_PEOPLE_IN),
            "SCAN s VIRTUAL TABLE INDEX 1:\n\
             SEARCH c USING INDEX chats_by_session_last_ts (server_id=? AND session=?)"
        );
        assert_eq!(support::query_plan(&conn, NAMED_PEOPLE_ALL), "SCAN chats");
    }
}
