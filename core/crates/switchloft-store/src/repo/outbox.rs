//! The `outbox` table: the sends that wait, are on their way, went out or
//! failed (spec M4-01; Plan §4.9 `outbox`).
//!
//! One row per optimistic send, keyed by its [`TempId`]. Its `pk` is the
//! queue order: a session's sends go out in `pk` order, per chat. The row
//! names its message by its temp id (`messages.temp_id`); what the send
//! holds, the core keeps in `payload_json`, which this crate never reads.
//!
//! **Privacy:** `payload_json` holds the message text. Never log an entry's
//! `Debug` output at `info` or above. `last_error` is stored scrubbed: the
//! kind of error, its status and its trace id, never a key or a body.

use rusqlite::{OptionalExtension, Row};
use waha_types::{ChatId, SessionKey, TempId};

use crate::repo::accounts::of_a_current_account;
use crate::repo::corrupt;
use crate::{ReadConn, StoreError, WriteConn};

/// Where a send is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutboxState {
    /// Waiting to go out: new, back after a network error, between retries,
    /// or while its session or server can't send.
    Queued,
    /// Its request is on its way.
    Sending,
    /// WAHA took it.
    Sent,
    /// It failed for good, until the user retries it.
    Failed,
}

impl OutboxState {
    /// The stored text.
    pub const fn as_str(self) -> &'static str {
        match self {
            OutboxState::Queued => "QUEUED",
            OutboxState::Sending => "SENDING",
            OutboxState::Sent => "SENT",
            OutboxState::Failed => "FAILED",
        }
    }

    /// The state for stored text, or `None` for text this build doesn't
    /// know.
    pub fn from_text(text: &str) -> Option<Self> {
        [Self::Queued, Self::Sending, Self::Sent, Self::Failed]
            .into_iter()
            .find(|state| state.as_str() == text)
    }
}

/// An outbox row's id: the queue order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct OutboxPk(i64);

impl OutboxPk {
    /// The row id.
    pub const fn get(self) -> i64 {
        self.0
    }
}

/// One send.
///
/// **Privacy:** `payload_json` holds the message text, and the ids hold
/// phone numbers. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    /// The send's own id, which `messages.temp_id` holds too.
    pub temp_id: TempId,
    /// The session it goes from.
    pub session: SessionKey,
    /// The canonical chat it goes to. A merge of two chats moves it.
    pub chat_id: ChatId,
    /// What it is, as `messages.kind` names it: `text`.
    pub kind: String,
    /// What the core needs to send it, as JSON text.
    pub payload_json: String,
    /// A file to send with it. #92 fills it.
    pub file_path: Option<String>,
    /// Where it is.
    pub state: OutboxState,
    /// How many of its tries failed in a way that counts: not network errors
    /// (spec M4-01, R5, R6).
    pub attempts: u32,
    /// What went wrong last: the kind, the status and the trace id. Never a
    /// key or a body (R12).
    pub last_error: Option<String>,
    /// The full id WAHA gave the message, once it is known.
    pub server_msg_id: Option<String>,
    /// When it was sent, in Unix seconds.
    pub created_at: i64,
}

/// A stored send and its row id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredEntry {
    /// The row id: the queue order.
    pub pk: OutboxPk,
    /// The send.
    pub entry: OutboxEntry,
}

macro_rules! entry_columns {
    () => {
        "pk, temp_id, server_id, session, chat_id, kind, payload_json, file_path, state, \
         attempts, last_error, server_msg_id, created_at"
    };
}

const INSERT: &str = "INSERT INTO outbox (temp_id, server_id, session, chat_id, kind, \
     payload_json, file_path, state, attempts, last_error, server_msg_id, created_at) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)";

const GET: &str = concat!(
    "SELECT ",
    entry_columns!(),
    " FROM outbox WHERE temp_id = ?1"
);

/// Through `outbox_by_session`, in queue order.
const OF_SESSION_IN_STATE: &str = concat!(
    "SELECT ",
    entry_columns!(),
    " FROM outbox WHERE server_id = ?1 AND session = ?2 AND state = ?3 ORDER BY pk"
);

/// Every session's, in queue order: for a start of the app, when the table
/// holds what is not done and the last run's sent ones. Not an earlier
/// account's, kept apart.
const IN_STATE: &str = concat!(
    "SELECT ",
    entry_columns!(),
    " FROM outbox WHERE state = ?1 AND ",
    of_a_current_account!("session"),
    " ORDER BY pk"
);

/// Every session's but an earlier account's.
const ALL: &str = concat!(
    "SELECT ",
    entry_columns!(),
    " FROM outbox WHERE ",
    of_a_current_account!("session")
);

/// Through `outbox_by_session`, in queue order.
const UNCONFIRMED_IN_CHAT: &str = concat!(
    "SELECT ",
    entry_columns!(),
    " FROM outbox WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3 \
     AND server_msg_id IS NULL ORDER BY pk"
);

/// The columns a send's progress changes. Not its chat: a merge moves it
/// between a read and a write.
const UPDATE: &str = "UPDATE outbox SET payload_json = ?2, state = ?3, attempts = ?4, \
     last_error = ?5, server_msg_id = ?6 WHERE temp_id = ?1";

const DELETE: &str = "DELETE FROM outbox WHERE temp_id = ?1";

const DELETE_SENT: &str = concat!(
    "DELETE FROM outbox WHERE state = 'SENT' AND ",
    of_a_current_account!("session")
);

/// Stores a new send.
///
/// # Errors
///
/// A constraint violation when the temp id is taken or the server doesn't
/// exist, or any SQLite error.
pub fn insert(conn: &WriteConn<'_>, entry: &OutboxEntry) -> Result<OutboxPk, StoreError> {
    conn.inner
        .prepare_cached(INSERT)?
        .execute(rusqlite::params![
            entry.temp_id.to_string(),
            entry.session.server.to_string(),
            entry.session.name,
            entry.chat_id.to_string(),
            entry.kind,
            entry.payload_json,
            entry.file_path,
            entry.state.as_str(),
            entry.attempts,
            entry.last_error,
            entry.server_msg_id,
            entry.created_at,
        ])?;
    Ok(OutboxPk(conn.inner.last_insert_rowid()))
}

/// The send with this temp id, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn get(conn: &ReadConn<'_>, temp_id: &TempId) -> Result<Option<StoredEntry>, StoreError> {
    conn.inner
        .prepare_cached(GET)?
        .query_row([temp_id.to_string()], RawEntry::from_row)
        .optional()?
        .map(RawEntry::decode)
        .transpose()
}

/// The session's sends in `state`, in queue order. A send that doesn't
/// decode is left out.
///
/// # Errors
///
/// Any SQLite error.
pub fn of_session_in_state(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    state: OutboxState,
) -> Result<Vec<StoredEntry>, StoreError> {
    query(
        conn,
        OF_SESSION_IN_STATE,
        rusqlite::params![session.server.to_string(), session.name, state.as_str()],
    )
}

/// Every session's sends in `state`, in queue order: for a start of the app.
/// The sends of an earlier account of a session, kept apart, and a send that
/// doesn't decode are left out.
///
/// # Errors
///
/// Any SQLite error.
pub fn in_state(conn: &ReadConn<'_>, state: OutboxState) -> Result<Vec<StoredEntry>, StoreError> {
    query(conn, IN_STATE, [state.as_str()])
}

/// The chat's sends whose message WAHA hasn't named yet (no
/// `server_msg_id`), in queue order, whatever their state. A send that
/// doesn't decode is left out.
///
/// # Errors
///
/// Any SQLite error.
pub fn unconfirmed_in_chat(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Vec<StoredEntry>, StoreError> {
    query(
        conn,
        UNCONFIRMED_IN_CHAT,
        rusqlite::params![
            session.server.to_string(),
            session.name,
            chat_id.to_string()
        ],
    )
}

/// Writes what a send's progress changes: its payload, state, attempts,
/// last error and server id. Its chat, kind and time stay: a merge of two
/// chats can move the stored one meanwhile.
///
/// # Errors
///
/// [`StoreError::NotFound`] when there is no such send, or any SQLite error.
pub fn update(conn: &WriteConn<'_>, entry: &OutboxEntry) -> Result<(), StoreError> {
    let changed = conn
        .inner
        .prepare_cached(UPDATE)?
        .execute(rusqlite::params![
            entry.temp_id.to_string(),
            entry.payload_json,
            entry.state.as_str(),
            entry.attempts,
            entry.last_error,
            entry.server_msg_id,
        ])?;
    match changed {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}

/// Deletes the send. Returns whether there was one. Its message stays: the
/// caller deletes it in the same write when it goes too.
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, temp_id: &TempId) -> Result<bool, StoreError> {
    let deleted = conn
        .inner
        .prepare_cached(DELETE)?
        .execute([temp_id.to_string()])?;
    Ok(deleted > 0)
}

/// Deletes every send that went out (`SENT`), whether WAHA named its
/// message or not: nothing reads them once the run that sent them is over,
/// and one that is left would be matched by its text for ever (review 2,
/// L4). Sends of an earlier account of a session, kept apart, stay. Returns
/// how many went.
///
/// # Errors
///
/// Any SQLite error.
pub fn delete_sent(conn: &WriteConn<'_>) -> Result<usize, StoreError> {
    Ok(conn.inner.prepare_cached(DELETE_SENT)?.execute([])?)
}

/// How many sends this build can't read, which every list leaves out: for a
/// start of the app to say so.
///
/// # Errors
///
/// Any SQLite error.
pub fn undecodable(conn: &ReadConn<'_>) -> Result<usize, StoreError> {
    let raw = rows(conn, ALL, [])?;
    Ok(raw.into_iter().filter_map(|raw| raw.decode().err()).count())
}

/// The rows `sql` finds, as [`rows`] reads them, that decode. One that
/// doesn't, such as a send a newer build stored, is left out, so it never
/// stops the others (review 2, L2): see [`undecodable`].
fn query(
    conn: &ReadConn<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<StoredEntry>, StoreError> {
    let raw = rows(conn, sql, params)?;
    Ok(raw
        .into_iter()
        .filter_map(|raw| raw.decode().ok())
        .collect())
}

fn rows(
    conn: &ReadConn<'_>,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<RawEntry>, StoreError> {
    Ok(conn
        .inner
        .prepare_cached(sql)?
        .query_map(params, RawEntry::from_row)?
        .collect::<Result<Vec<_>, _>>()?)
}

/// An outbox row as SQLite returns it, before decoding.
struct RawEntry {
    pk: i64,
    temp_id: String,
    server_id: String,
    session: String,
    chat_id: String,
    kind: String,
    payload_json: String,
    file_path: Option<String>,
    state: String,
    attempts: i64,
    last_error: Option<String>,
    server_msg_id: Option<String>,
    created_at: i64,
}

impl RawEntry {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            pk: row.get(0)?,
            temp_id: row.get(1)?,
            server_id: row.get(2)?,
            session: row.get(3)?,
            chat_id: row.get(4)?,
            kind: row.get(5)?,
            payload_json: row.get(6)?,
            file_path: row.get(7)?,
            state: row.get(8)?,
            attempts: row.get(9)?,
            last_error: row.get(10)?,
            server_msg_id: row.get(11)?,
            created_at: row.get(12)?,
        })
    }

    fn decode(self) -> Result<StoredEntry, StoreError> {
        let column = |name| corrupt("outbox", name);
        Ok(StoredEntry {
            pk: OutboxPk(self.pk),
            entry: OutboxEntry {
                temp_id: self.temp_id.parse().map_err(|_| column("temp_id"))?,
                session: SessionKey {
                    server: self.server_id.parse().map_err(|_| column("server_id"))?,
                    name: self.session,
                },
                chat_id: ChatId::parse(&self.chat_id).map_err(|_| column("chat_id"))?,
                kind: self.kind,
                payload_json: self.payload_json,
                file_path: self.file_path,
                state: OutboxState::from_text(&self.state).ok_or_else(|| column("state"))?,
                attempts: u32::try_from(self.attempts).map_err(|_| column("attempts"))?,
                last_error: self.last_error,
                server_msg_id: self.server_msg_id,
                created_at: self.created_at,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::test_support::{self as support, TempDir};

    fn entry(session: &SessionKey, chat: &ChatId, body: &str) -> OutboxEntry {
        OutboxEntry {
            temp_id: TempId::new(),
            session: session.clone(),
            chat_id: chat.clone(),
            kind: "text".to_owned(),
            payload_json: format!("{{\"body\":\"{body}\"}}"),
            file_path: None,
            state: OutboxState::Queued,
            attempts: 0,
            last_error: None,
            server_msg_id: None,
            created_at: 1_767_225_600,
        }
    }

    fn stored(conn: &Connection, entry: &OutboxEntry) -> OutboxPk {
        insert(&WriteConn::new(conn), entry).expect("inserts")
    }

    /// Spec M4-01, R1: a send is stored as it was given, and read back by
    /// its temp id. Queued sends list in queue order.
    #[test]
    fn a_send_round_trips_and_queued_sends_list_in_order() {
        let dir = TempDir::new("outbox-round-trip");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (chat, other) = (support::chat_id("15550001111"), support::lid("9"));
        let first = entry(&key, &chat, "one");
        let second = entry(&key, &other, "two");
        let third = OutboxEntry {
            state: OutboxState::Failed,
            ..entry(&key, &chat, "three")
        };
        let pks = [&first, &second, &third].map(|entry| stored(&conn, entry));
        assert!(pks[0] < pks[1] && pks[1] < pks[2], "the queue order");

        let read = ReadConn::new(&conn);
        let got = get(&read, &first.temp_id).expect("reads");
        assert_eq!(
            got,
            Some(StoredEntry {
                pk: pks[0],
                entry: first.clone()
            })
        );
        assert_eq!(get(&read, &TempId::new()).expect("reads"), None);
        let queued = of_session_in_state(&read, &key, OutboxState::Queued).expect("lists");
        let queued: Vec<_> = queued.into_iter().map(|stored| stored.entry).collect();
        assert_eq!(queued, [first, second]);
        let failed = in_state(&read, OutboxState::Failed).expect("lists");
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].entry, third);
    }

    /// An update writes what a send's progress changes, and never its chat,
    /// which a merge may have moved since it was read.
    #[test]
    fn an_update_keeps_the_chat_a_merge_moved() {
        let dir = TempDir::new("outbox-update");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::lid("9");
        let sent = entry(&key, &chat, "hi");
        stored(&conn, &sent);
        conn.execute("UPDATE outbox SET chat_id = '15550001111@c.us'", [])
            .expect("a merge moves it");

        let changed = OutboxEntry {
            payload_json: "{\"body\":\"hi\",\"id\":\"3EB0\"}".to_owned(),
            state: OutboxState::Sent,
            attempts: 2,
            last_error: Some("server status=500".to_owned()),
            server_msg_id: Some("true_15550001111@c.us_3EB0".to_owned()),
            ..sent.clone()
        };
        update(&WriteConn::new(&conn), &changed).expect("updates");
        let got = get(&ReadConn::new(&conn), &sent.temp_id)
            .expect("reads")
            .expect("is there");
        assert_eq!(
            got.entry,
            OutboxEntry {
                chat_id: support::chat_id("15550001111"),
                ..changed
            }
        );
        let missing = entry(&key, &chat, "gone");
        let error = update(&WriteConn::new(&conn), &missing).expect_err("not stored");
        assert!(matches!(error, StoreError::NotFound), "{error:?}");
    }

    /// The chat's sends without a server id, whatever their state, in queue
    /// order; a confirmed one, or one of another chat, isn't among them.
    #[test]
    fn unconfirmed_sends_of_a_chat_list_in_order() {
        let dir = TempDir::new("outbox-unconfirmed");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (chat, other) = (support::chat_id("15550001111"), support::chat_id("2"));
        let failed = OutboxEntry {
            state: OutboxState::Failed,
            ..entry(&key, &chat, "a")
        };
        let confirmed = OutboxEntry {
            state: OutboxState::Sent,
            server_msg_id: Some("true_15550001111@c.us_3EB0".to_owned()),
            ..entry(&key, &chat, "b")
        };
        let sending = OutboxEntry {
            state: OutboxState::Sending,
            ..entry(&key, &chat, "c")
        };
        let elsewhere = entry(&key, &other, "d");
        for entry in [&failed, &confirmed, &sending, &elsewhere] {
            stored(&conn, entry);
        }
        let found = unconfirmed_in_chat(&ReadConn::new(&conn), &key, &chat).expect("lists");
        let found: Vec<_> = found.into_iter().map(|stored| stored.entry).collect();
        assert_eq!(found, [failed, sending]);
    }

    /// A delete takes the one send; a start of the app deletes every sent
    /// one, named by WAHA or not (review 2, L4).
    #[test]
    fn deletes_take_one_send_or_the_sent_ones() {
        let dir = TempDir::new("outbox-delete");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let queued = entry(&key, &chat, "a");
        let confirmed = OutboxEntry {
            state: OutboxState::Sent,
            server_msg_id: Some("true_15550001111@c.us_3EB0".to_owned()),
            ..entry(&key, &chat, "b")
        };
        let sent_unnamed = OutboxEntry {
            state: OutboxState::Sent,
            ..entry(&key, &chat, "c")
        };
        for entry in [&queued, &confirmed, &sent_unnamed] {
            stored(&conn, entry);
        }
        let write = WriteConn::new(&conn);
        assert_eq!(delete_sent(&write).expect("deletes"), 2);
        assert!(delete(&write, &queued.temp_id).expect("deletes"));
        assert!(!delete(&write, &queued.temp_id).expect("deletes"), "gone");
        let left: i64 = conn
            .query_row("SELECT count(*) FROM outbox", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(left, 0);
    }

    /// Review 2, L3: what reads or deletes across sessions leaves the sends
    /// of an earlier account, kept apart under another name, alone.
    #[test]
    fn what_spans_sessions_leaves_earlier_accounts_alone() {
        let dir = TempDir::new("outbox-accounts");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let apart = support::session_key(key.server, "\u{1}7");
        let chat = support::chat_id("15550001111");
        let current = entry(&key, &chat, "a");
        let earlier = entry(&apart, &chat, "b");
        let earlier_sent = OutboxEntry {
            state: OutboxState::Sent,
            ..entry(&apart, &chat, "c")
        };
        for entry in [&current, &earlier, &earlier_sent] {
            stored(&conn, entry);
        }
        let read = ReadConn::new(&conn);
        let queued = in_state(&read, OutboxState::Queued).expect("lists");
        let queued: Vec<_> = queued.into_iter().map(|stored| stored.entry).collect();
        assert_eq!(queued, [current]);
        assert_eq!(delete_sent(&WriteConn::new(&conn)).expect("deletes"), 0);
        assert!(get(&read, &earlier_sent.temp_id).expect("reads").is_some());
    }

    /// Review 2, L2: a send this build can't read is left out of a list, so
    /// one bad row never stops the others; read on its own, it is corrupt.
    #[test]
    fn a_list_leaves_out_a_send_that_does_not_decode() {
        let dir = TempDir::new("outbox-skip");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let bad = entry(&key, &chat, "a");
        let good = entry(&key, &chat, "b");
        stored(&conn, &bad);
        stored(&conn, &good);
        conn.execute(
            "UPDATE outbox SET state = 'LATER' WHERE temp_id = ?1",
            [bad.temp_id.to_string()],
        )
        .expect("a newer build's state");
        let read = ReadConn::new(&conn);
        let queued = of_session_in_state(&read, &key, OutboxState::Queued).expect("lists");
        assert_eq!(queued.len(), 1);
        assert_eq!(queued[0].entry, good);
        conn.execute("UPDATE outbox SET state = 'LATER'", [])
            .expect("both");
        assert_eq!(
            of_session_in_state(&read, &key, OutboxState::Queued)
                .expect("lists")
                .len(),
            0
        );
        assert_eq!(
            unconfirmed_in_chat(&read, &key, &chat)
                .expect("lists")
                .len(),
            0,
            "a send of another state is not one to match"
        );
        assert_eq!(undecodable(&read).expect("counts"), 2);
    }

    /// A state this build doesn't know is corrupt, and the error doesn't
    /// repeat it.
    #[test]
    fn an_unknown_state_is_corrupt() {
        let dir = TempDir::new("outbox-corrupt");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let sent = entry(&key, &support::chat_id("1"), "a");
        stored(&conn, &sent);
        conn.execute("UPDATE outbox SET state = 'LOST'", [])
            .expect("corrupts");
        let error = get(&ReadConn::new(&conn), &sent.temp_id).expect_err("doesn't decode");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "outbox",
                    column: "state"
                }
            ),
            "{error:?}"
        );
        assert!(!error.to_string().contains("LOST"));
    }

    /// What the outbox's worker reads for each send goes through an index:
    /// the temp id's, or `outbox_by_session`. Only a start of the app reads
    /// the whole table.
    #[test]
    fn per_send_queries_use_their_indexes() {
        const SESSION: &str =
            "SEARCH outbox USING INDEX outbox_by_session (server_id=? AND session=?)";
        let dir = TempDir::new("outbox-plans");
        let conn = support::migrated_conn(&dir);
        for (sql, expected) in [
            (
                GET,
                "SEARCH outbox USING INDEX sqlite_autoindex_outbox_1 (temp_id=?)",
            ),
            (OF_SESSION_IN_STATE, SESSION),
            (UNCONFIRMED_IN_CHAT, SESSION),
            (
                UPDATE,
                "SEARCH outbox USING INDEX sqlite_autoindex_outbox_1 (temp_id=?)",
            ),
            (
                DELETE,
                "SEARCH outbox USING INDEX sqlite_autoindex_outbox_1 (temp_id=?)",
            ),
        ] {
            assert_eq!(support::query_plan(&conn, sql), expected, "{sql}");
        }
    }

    #[test]
    fn states_round_trip_their_text() {
        for state in [
            OutboxState::Queued,
            OutboxState::Sending,
            OutboxState::Sent,
            OutboxState::Failed,
        ] {
            assert_eq!(OutboxState::from_text(state.as_str()), Some(state));
        }
        assert_eq!(OutboxState::from_text("queued"), None);
    }
}
