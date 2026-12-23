//! The `sync_state` table: where each session's sync stands (spec M3-06; Plan
//! §4.9 `sync`).
//!
//! A row says that the session's first sync is done. It holds the newest
//! message time that the socket or a gap-fill brought (`last_event_ts`), when
//! the chat list was paged (`last_overview_at`), and, while a gap is open,
//! where filling it goes on (`gap_fill_cursor`): every message sent before that
//! time is stored. All three are Unix seconds. Like chats and messages, a row
//! belongs to the account its session has ([`accounts`](crate::repo::accounts)).

use rusqlite::OptionalExtension;
use waha_types::{ServerId, SessionKey};

use crate::repo::accounts::of_a_current_account;
use crate::{ReadConn, StoreError, WriteConn};

/// One session's row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncState {
    /// The session.
    pub session: SessionKey,
    /// The newest message time from the socket or a gap-fill, in Unix
    /// seconds. The first sync starts it at the newest message it stored,
    /// or at the time it started when it stored none. `None` while there is
    /// none.
    pub last_event_ts: Option<i64>,
    /// When the chat list was last paged, in Unix seconds by this computer's
    /// clock.
    pub last_overview_at: Option<i64>,
    /// While a gap is open: the time, in Unix seconds, from which it is
    /// filled. Every message sent before it is stored. `None` when no gap is
    /// open.
    pub gap_fill_cursor: Option<i64>,
}

const GET: &str = "SELECT last_event_ts, last_overview_at, gap_fill_cursor FROM sync_state \
     WHERE server_id = ?1 AND session = ?2";

const UPSERT: &str = "INSERT INTO sync_state \
     (server_id, session, last_event_ts, last_overview_at, gap_fill_cursor) \
     VALUES (?1, ?2, ?3, ?4, ?5) \
     ON CONFLICT (server_id, session) DO UPDATE SET \
     last_event_ts = excluded.last_event_ts, last_overview_at = excluded.last_overview_at, \
     gap_fill_cursor = excluded.gap_fill_cursor";

const RAISE_LAST_EVENT_TS: &str = "UPDATE sync_state SET last_event_ts = ?3 \
     WHERE server_id = ?1 AND session = ?2 AND (last_event_ts IS NULL OR last_event_ts < ?3)";

const OPEN_GAP: &str = concat!(
    "UPDATE sync_state SET gap_fill_cursor = coalesce(gap_fill_cursor, last_event_ts) \
     WHERE server_id = ?1 AND session = ?2 AND ",
    of_a_current_account!("session"),
    " RETURNING gap_fill_cursor"
);

const OPEN_GAPS: &str = concat!(
    "UPDATE sync_state SET gap_fill_cursor = coalesce(gap_fill_cursor, last_event_ts) \
     WHERE server_id = ?1 AND ",
    of_a_current_account!("session")
);

const SET_GAP_FILL_CURSOR: &str =
    "UPDATE sync_state SET gap_fill_cursor = ?3 WHERE server_id = ?1 AND session = ?2";

const SET_LAST_OVERVIEW_AT: &str =
    "UPDATE sync_state SET last_overview_at = ?3 WHERE server_id = ?1 AND session = ?2";

/// The session's row, if its first sync is done.
///
/// # Errors
///
/// Any SQLite error.
pub fn get(conn: &ReadConn<'_>, session: &SessionKey) -> Result<Option<SyncState>, StoreError> {
    let row = conn
        .inner
        .prepare_cached(GET)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    Ok(row.map(
        |(last_event_ts, last_overview_at, gap_fill_cursor)| SyncState {
            session: session.clone(),
            last_event_ts,
            last_overview_at,
            gap_fill_cursor,
        },
    ))
}

/// Stores the row, replacing the session's stored one.
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist, or any SQLite
/// error.
pub fn upsert(conn: &WriteConn<'_>, state: &SyncState) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(UPSERT)?
        .execute(rusqlite::params![
            state.session.server.to_string(),
            state.session.name,
            state.last_event_ts,
            state.last_overview_at,
            state.gap_fill_cursor,
        ])?;
    Ok(())
}

/// Raises `last_event_ts` to `ts` when it is lower or unknown. A session
/// without a row is left alone: its first sync isn't done. Returns whether
/// the row changed.
///
/// # Errors
///
/// Any SQLite error.
pub fn raise_last_event_ts(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    ts: i64,
) -> Result<bool, StoreError> {
    let changed = conn
        .inner
        .prepare_cached(RAISE_LAST_EVENT_TS)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            ts
        ])?;
    Ok(changed > 0)
}

/// Opens a gap for the session, unless one is open: the cursor becomes
/// `last_event_ts`. Returns the cursor: `Some(None)` when the session has no
/// message time yet, and `None` when it has no row. Like [`open_gaps`], it
/// leaves the row of an earlier account alone (spec M3-06b, R5).
///
/// # Errors
///
/// Any SQLite error.
pub fn open_gap(
    conn: &WriteConn<'_>,
    session: &SessionKey,
) -> Result<Option<Option<i64>>, StoreError> {
    Ok(conn
        .inner
        .prepare_cached(OPEN_GAP)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name],
            |row| row.get(0),
        )
        .optional()?)
}

/// [`open_gap`] for every session of the server, but those of an earlier
/// account. Returns how many rows it looked at.
///
/// # Errors
///
/// Any SQLite error.
pub fn open_gaps(conn: &WriteConn<'_>, server: ServerId) -> Result<usize, StoreError> {
    Ok(conn
        .inner
        .prepare_cached(OPEN_GAPS)?
        .execute([server.to_string()])?)
}

/// Sets where filling the session's gap goes on: `None` closes it.
///
/// # Errors
///
/// Any SQLite error.
pub fn set_gap_fill_cursor(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    cursor: Option<i64>,
) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(SET_GAP_FILL_CURSOR)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            cursor
        ])?;
    Ok(())
}

/// Stores when the session's chat list was paged, in Unix seconds.
///
/// # Errors
///
/// Any SQLite error.
pub fn set_last_overview_at(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    at: i64,
) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(SET_LAST_OVERVIEW_AT)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            at
        ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::test_support::{self as support, TempDir};

    fn state(session: &SessionKey, last_event_ts: Option<i64>) -> SyncState {
        SyncState {
            session: session.clone(),
            last_event_ts,
            last_overview_at: Some(1_767_225_600),
            gap_fill_cursor: None,
        }
    }

    fn stored(conn: &Connection, session: &SessionKey) -> Option<SyncState> {
        get(&ReadConn::new(conn), session).expect("reads")
    }

    /// A row round-trips, and a session without one has none.
    #[test]
    fn a_row_is_stored_and_read_back() {
        let dir = TempDir::new("sync-state-round-trip");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        assert_eq!(stored(&conn, &key), None);
        let row = SyncState {
            gap_fill_cursor: Some(90),
            ..state(&key, Some(100))
        };
        upsert(&WriteConn::new(&conn), &row).expect("stores");
        assert_eq!(stored(&conn, &key), Some(row));
    }

    /// R5: `last_event_ts` only goes up, and only for a session whose first
    /// sync is done.
    #[test]
    fn last_event_ts_only_rises() {
        let dir = TempDir::new("sync-state-raise");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        assert!(
            !raise_last_event_ts(&w, &key, 100).expect("raises"),
            "no row"
        );
        assert_eq!(stored(&conn, &key), None, "no row is made");

        upsert(&w, &state(&key, None)).expect("stores");
        assert!(raise_last_event_ts(&w, &key, 100).expect("raises"));
        assert!(!raise_last_event_ts(&w, &key, 99).expect("raises"));
        assert!(!raise_last_event_ts(&w, &key, 100).expect("raises"));
        assert!(raise_last_event_ts(&w, &key, 101).expect("raises"));
        let row = stored(&conn, &key).expect("a row");
        assert_eq!(row.last_event_ts, Some(101));
    }

    /// R5: a gap opens at `last_event_ts`, and a gap that is open stays where
    /// it is: what came since may already be newer than what it missed.
    #[test]
    fn a_gap_opens_once_at_the_last_event() {
        let dir = TempDir::new("sync-state-gap");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        assert_eq!(open_gap(&w, &key).expect("opens"), None, "no row");

        upsert(&w, &state(&key, Some(100))).expect("stores");
        assert_eq!(open_gap(&w, &key).expect("opens"), Some(Some(100)));
        raise_last_event_ts(&w, &key, 200).expect("raises");
        assert_eq!(open_gap(&w, &key).expect("opens"), Some(Some(100)));
        set_gap_fill_cursor(&w, &key, Some(150)).expect("moves");
        assert_eq!(open_gap(&w, &key).expect("opens"), Some(Some(150)));
        set_gap_fill_cursor(&w, &key, None).expect("closes");
        assert_eq!(open_gap(&w, &key).expect("opens"), Some(Some(200)));

        let fresh = support::session_key(key.server, "fresh");
        upsert(&w, &state(&fresh, None)).expect("stores");
        assert_eq!(open_gap(&w, &fresh).expect("opens"), Some(None));
    }

    /// A reconnect opens a gap for every session of the server, but not for
    /// another server's, nor for the rows of an earlier account.
    #[test]
    fn a_server_opens_the_gaps_of_its_own_sessions() {
        let dir = TempDir::new("sync-state-gaps");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        crate::repo::servers::insert(&w, &support::server(2)).expect("stores");
        let other = support::session_key(support::server_id(2), "default");
        let earlier = support::session_key(key.server, "\u{1}7");
        for (session, ts) in [(&key, 100), (&other, 200), (&earlier, 300)] {
            upsert(&w, &state(session, Some(ts))).expect("stores");
        }
        assert_eq!(open_gaps(&w, key.server).expect("opens"), 1);
        let cursor = |session| stored(&conn, session).and_then(|row| row.gap_fill_cursor);
        assert_eq!(cursor(&key), Some(100));
        assert_eq!(cursor(&other), None);
        assert_eq!(cursor(&earlier), None);
    }

    /// Spec M3-06b, R5: a gap opens only for the account a session has now,
    /// as with [`open_gaps`]. The row of an earlier account, kept apart, is
    /// left alone.
    #[test]
    fn an_earlier_accounts_row_opens_no_gap() {
        let dir = TempDir::new("sync-state-gap-earlier");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        let earlier = support::session_key(key.server, "\u{1}7");
        upsert(&w, &state(&earlier, Some(300))).expect("stores");
        assert_eq!(open_gap(&w, &earlier).expect("opens"), None);
        let cursor = stored(&conn, &earlier).and_then(|row| row.gap_fill_cursor);
        assert_eq!(cursor, None);
    }

    /// When the chat list was paged is stored on its own.
    #[test]
    fn the_time_of_the_overview_is_stored() {
        let dir = TempDir::new("sync-state-overview");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let w = WriteConn::new(&conn);
        upsert(&w, &state(&key, Some(100))).expect("stores");
        set_last_overview_at(&w, &key, 1_767_300_000).expect("stores");
        let row = stored(&conn, &key).expect("a row");
        assert_eq!(row.last_overview_at, Some(1_767_300_000));
        assert_eq!(row.last_event_ts, Some(100));
    }
}
