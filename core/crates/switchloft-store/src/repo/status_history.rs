//! The `session_status_history` table: the statuses each session went into,
//! and when (spec M2-03, R1, R2 and R4).
//!
//! One row is one status at one time. The same status at the same time is
//! stored once, whatever brought it first, so an event that comes twice adds
//! nothing (research sessions §5: servers before 2026.1.2 send some twice).
//! A session keeps its newest [`MAX_ROWS_PER_SESSION`] rows: each insert
//! deletes what is older, in the same write. The rows go with the session's
//! row in `sessions`.
//!
//! Newest first means by `ts_ms`, and rows with the same `ts_ms` by the order
//! they were stored in: the last one stored is the newest.

use std::fmt;

use rusqlite::{OptionalExtension, Row};
use waha_types::{SessionKey, SessionStatus};

use crate::repo::corrupt;
use crate::{ReadConn, StoreError, WriteConn};

/// How many rows a session keeps (R4). The plan only says "bounded": this is
/// the spec's proposed default, and an open question on #46.
pub const MAX_ROWS_PER_SESSION: usize = 100;

/// The columns every query reads, in [`RawChange::from_row`]'s order.
macro_rules! change_columns {
    () => {
        "status, ts_ms, data_json, source"
    };
}

/// The same status at the same time is there already: nothing changes.
const INSERT: &str = "INSERT OR IGNORE INTO session_status_history \
     (server_id, session, status, ts_ms, data_json, source) VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

/// Deletes the session's rows after the newest `?3`.
const PRUNE: &str = "DELETE FROM session_status_history WHERE pk IN ( \
     SELECT pk FROM session_status_history WHERE server_id = ?1 AND session = ?2 \
     ORDER BY ts_ms DESC, pk DESC LIMIT -1 OFFSET ?3)";

const NEWEST: &str = concat!(
    "SELECT ",
    change_columns!(),
    " FROM session_status_history WHERE server_id = ?1 AND session = ?2 \
     ORDER BY ts_ms DESC, pk DESC LIMIT ?3"
);

/// Red stub (spec M2-03, R7): the old query.
const NEWEST_OF: &str = NEWEST_WITH_DATA;

/// Red stub (spec M2-03, R7): a query that uses the index, and changes
/// nothing.
const FORGET_DATA: &str = "SELECT pk FROM session_status_history \
     WHERE server_id = ?1 AND session = ?2 AND status = ?3";

const NEWEST_WITH_DATA: &str = concat!(
    "SELECT ",
    change_columns!(),
    " FROM session_status_history \
     WHERE server_id = ?1 AND session = ?2 AND status = ?3 AND data_json IS NOT NULL \
     ORDER BY ts_ms DESC, pk DESC LIMIT 1"
);

/// What told the app about a status (R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// A `session.status` event: its status at the envelope's `timestamp`.
    Event,
    /// An entry of the event's `statuses`, the last few changes.
    Statuses,
    /// A change the app saw without an event: the answer to a lifecycle
    /// request, or a list of sessions (R3). Its time is by this computer's
    /// clock.
    Local,
}

impl Source {
    /// The stored text.
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Event => "event",
            Source::Statuses => "statuses",
            Source::Local => "local",
        }
    }

    fn from_text(text: &str) -> Option<Self> {
        Some(match text {
            "event" => Source::Event,
            "statuses" => Source::Statuses,
            "local" => Source::Local,
            _ => return None,
        })
    }
}

/// One row: a status a session went into, and when.
///
/// **Privacy:** `data_json` can hold the engine's own text. `Debug` prints
/// only its length; never log the field itself.
#[derive(Clone, PartialEq, Eq)]
pub struct StatusChange {
    /// The status.
    pub status: SessionStatus,
    /// When, in Unix **milliseconds**: by the server's clock for an event and
    /// its `statuses`, by this computer's for [`Source::Local`].
    pub ts_ms: i64,
    /// What came with the status, as JSON text in WAHA's shape: a GOWS
    /// `reason` as it was sent, or the restrictions of `WORKING`.
    pub data_json: Option<String>,
    /// What told the app.
    pub source: Source,
}

impl fmt::Debug for StatusChange {
    /// Like a derived `Debug`, but `data_json` prints only its length.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            status,
            ts_ms,
            data_json,
            source,
        } = self;
        f.debug_struct("StatusChange")
            .field("status", status)
            .field("ts_ms", ts_ms)
            .field("data_bytes", &data_json.as_ref().map(String::len))
            .field("source", source)
            .finish()
    }
}

/// Stores the change, unless the session has the same status at the same
/// time already (R2). Then deletes the session's rows beyond the newest
/// [`MAX_ROWS_PER_SESSION`] (R4). A change older than all of those goes
/// again at once.
///
/// # Errors
///
/// A foreign key violation when the session isn't stored, or any SQLite
/// error.
pub fn insert(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    change: &StatusChange,
) -> Result<(), StoreError> {
    let server = session.server.to_string();
    let inserted = conn
        .inner
        .prepare_cached(INSERT)?
        .execute(rusqlite::params![
            server,
            session.name,
            change.status.as_str(),
            change.ts_ms,
            change.data_json,
            change.source.as_str(),
        ])?;
    if inserted > 0 {
        let kept = i64::try_from(MAX_ROWS_PER_SESSION).unwrap_or(i64::MAX);
        conn.inner
            .prepare_cached(PRUNE)?
            .execute(rusqlite::params![server, session.name, kept])?;
    }
    Ok(())
}

/// The session's newest `limit` rows, newest first.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn newest(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    limit: usize,
) -> Result<Vec<StatusChange>, StoreError> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let raw = conn
        .inner
        .prepare_cached(NEWEST)?
        .query_map(
            rusqlite::params![session.server.to_string(), session.name, limit],
            RawChange::from_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawChange::decode).collect()
}

/// The session's newest row with `status`, with or without data, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn newest_of(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    status: &SessionStatus,
) -> Result<Option<StatusChange>, StoreError> {
    // Red stub (spec M2-03, R7): the old query.
    newest_with_data(conn, session, status)
}

/// Forgets what the session's rows with `status` brought: their data goes,
/// the changes stay.
///
/// # Errors
///
/// Any SQLite error.
pub fn forget_data(
    _conn: &WriteConn<'_>,
    _session: &SessionKey,
    _status: &SessionStatus,
) -> Result<(), StoreError> {
    // Red stub (spec M2-03, R7).
    Ok(())
}

/// The session's newest row with `status` that has data, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn newest_with_data(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    status: &SessionStatus,
) -> Result<Option<StatusChange>, StoreError> {
    conn.inner
        .prepare_cached(NEWEST_WITH_DATA)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, status.as_str()],
            RawChange::from_row,
        )
        .optional()?
        .map(RawChange::decode)
        .transpose()
}

/// A row as SQLite returns it, before decoding.
struct RawChange {
    status: String,
    ts_ms: i64,
    data_json: Option<String>,
    source: String,
}

impl RawChange {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            status: row.get(0)?,
            ts_ms: row.get(1)?,
            data_json: row.get(2)?,
            source: row.get(3)?,
        })
    }

    fn decode(self) -> Result<StatusChange, StoreError> {
        Ok(StatusChange {
            status: SessionStatus::from_wire(&self.status),
            ts_ms: self.ts_ms,
            data_json: self.data_json,
            source: Source::from_text(&self.source)
                .ok_or_else(|| corrupt("session_status_history", "source"))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, ErrorCode};

    use super::*;
    use crate::repo::{servers, sessions};
    use crate::test_support::{self as support, TempDir};

    fn change(status: SessionStatus, ts_ms: i64, source: Source) -> StatusChange {
        StatusChange {
            status,
            ts_ms,
            data_json: None,
            source,
        }
    }

    fn add(conn: &Connection, session: &SessionKey, change: &StatusChange) {
        insert(&WriteConn::new(conn), session, change).expect("inserts");
    }

    fn all(conn: &Connection, session: &SessionKey) -> Vec<StatusChange> {
        newest(&ReadConn::new(conn), session, usize::MAX).expect("reads")
    }

    fn times(conn: &Connection, session: &SessionKey) -> Vec<i64> {
        all(conn, session)
            .into_iter()
            .map(|row| row.ts_ms)
            .collect()
    }

    /// A second session of server 1.
    fn second_session(conn: &Connection, first: &SessionKey) -> SessionKey {
        let key = support::session_key(first.server, "work");
        sessions::upsert(&WriteConn::new(conn), &support::session(key.clone())).expect("inserts");
        key
    }

    /// R2: the same status at the same time is one row, whatever brought it
    /// second: a server before 2026.1.2 can send an event twice, and the next
    /// event lists it in `statuses` again. The first one stays, with its data.
    #[test]
    fn the_same_status_at_the_same_time_is_stored_once() {
        let dir = TempDir::new("history-once");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let first = StatusChange {
            data_json: Some(r#"{"reason":null}"#.to_owned()),
            ..change(SessionStatus::Failed, 10, Source::Event)
        };
        add(&conn, &key, &first);
        for again in [
            change(SessionStatus::Failed, 10, Source::Statuses),
            change(SessionStatus::Failed, 10, Source::Event),
            change(SessionStatus::Failed, 10, Source::Local),
        ] {
            add(&conn, &key, &again);
        }
        assert_eq!(all(&conn, &key), std::slice::from_ref(&first));

        // Another status at the same time, or the same one later, is new.
        let starting = change(SessionStatus::Starting, 10, Source::Statuses);
        let later = change(SessionStatus::Failed, 11, Source::Local);
        add(&conn, &key, &starting);
        add(&conn, &key, &later);
        assert_eq!(all(&conn, &key), [later, starting, first]);
    }

    /// R4 (AC1): 150 changes leave the newest 100, newest first. The oldest go
    /// in the same write as the insert, and another session keeps its own. A
    /// change older than every kept one doesn't stay.
    #[test]
    fn a_session_keeps_its_newest_100_changes() {
        let dir = TempDir::new("history-bound");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = second_session(&conn, &key);
        add(
            &conn,
            &other,
            &change(SessionStatus::Stopped, 1, Source::Local),
        );

        let statuses = [
            SessionStatus::Starting,
            SessionStatus::Working,
            SessionStatus::Stopped,
        ];
        for (n, status) in (0..150).zip(statuses.iter().cycle()) {
            add(
                &conn,
                &key,
                &change(status.clone(), 1_000 + n, Source::Event),
            );
            let kept = all(&conn, &key).len();
            assert_eq!(kept, usize::try_from(n + 1).expect("small").min(100));
        }
        assert_eq!(MAX_ROWS_PER_SESSION, 100);
        let expected: Vec<i64> = (1_050..1_150).rev().collect();
        assert_eq!(times(&conn, &key), expected);

        add(
            &conn,
            &key,
            &change(SessionStatus::Working, 999, Source::Local),
        );
        assert_eq!(times(&conn, &key), expected, "too old to keep");
        assert_eq!(times(&conn, &other), [1], "the other session's");
        let newest_two = newest(&ReadConn::new(&conn), &key, 2).expect("reads");
        assert_eq!(
            newest_two.iter().map(|row| row.ts_ms).collect::<Vec<_>>(),
            [1_149, 1_148]
        );
    }

    /// Rows with the same time are newest last in: an event and the statuses
    /// it lists can all have the same millisecond.
    #[test]
    fn changes_at_the_same_time_keep_the_order_they_came_in() {
        let dir = TempDir::new("history-ties");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        for status in [
            SessionStatus::Stopped,
            SessionStatus::Starting,
            SessionStatus::ScanQrCode,
        ] {
            add(&conn, &key, &change(status, 5, Source::Event));
        }
        add(
            &conn,
            &key,
            &change(SessionStatus::Working, 4, Source::Event),
        );
        let order: Vec<SessionStatus> = all(&conn, &key).into_iter().map(|r| r.status).collect();
        assert_eq!(
            order,
            [
                SessionStatus::ScanQrCode,
                SessionStatus::Starting,
                SessionStatus::Stopped,
                SessionStatus::Working,
            ]
        );
    }

    /// R7: the newest row of a status, also when it has no data: the latest
    /// `WORKING` is the one that counts, whatever an older one brought. Rows
    /// of other statuses don't count. Unknown statuses keep their text.
    #[test]
    fn the_newest_change_of_a_status_is_found_with_or_without_data() {
        let dir = TempDir::new("history-newest-of");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let r = ReadConn::new(&conn);
        let working = SessionStatus::Working;
        assert_eq!(newest_of(&r, &key, &working).expect("reads"), None);

        let with = |ts_ms, data: &str| StatusChange {
            data_json: Some(data.to_owned()),
            ..change(SessionStatus::Working, ts_ms, Source::Event)
        };
        add(&conn, &key, &with(1, r#"{"old":1}"#));
        add(&conn, &key, &with(2, r#"{"new":2}"#));
        assert_eq!(
            newest_of(&r, &key, &working).expect("reads"),
            Some(with(2, r#"{"new":2}"#))
        );
        let without = change(SessionStatus::Working, 3, Source::Local);
        add(&conn, &key, &without);
        add(
            &conn,
            &key,
            &change(SessionStatus::Stopped, 4, Source::Event),
        );
        assert_eq!(newest_of(&r, &key, &working).expect("reads"), Some(without));

        let unknown = SessionStatus::Unknown("HIBERNATING".to_owned());
        let odd = StatusChange {
            data_json: Some("{}".to_owned()),
            ..change(unknown.clone(), 5, Source::Event)
        };
        add(&conn, &key, &odd);
        assert_eq!(newest_of(&r, &key, &unknown).expect("reads"), Some(odd));
    }

    /// R7: the data of one status's rows can be forgotten, for one session.
    /// The changes stay, and so does what other statuses and other sessions
    /// brought.
    #[test]
    fn the_data_of_a_status_is_forgotten_and_its_changes_stay() {
        let dir = TempDir::new("history-forget-data");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = second_session(&conn, &key);
        let with = |status: SessionStatus, ts_ms, data: &str| StatusChange {
            data_json: Some(data.to_owned()),
            ..change(status, ts_ms, Source::Event)
        };
        let failed = with(SessionStatus::Failed, 3, r#"{"reason":null}"#);
        for session in [&key, &other] {
            add(
                &conn,
                session,
                &with(SessionStatus::Working, 1, r#"{"a":1}"#),
            );
            add(
                &conn,
                session,
                &with(SessionStatus::Working, 2, r#"{"a":2}"#),
            );
            add(&conn, session, &failed);
        }
        let before = all(&conn, &other);

        forget_data(&WriteConn::new(&conn), &key, &SessionStatus::Working).expect("forgets");
        assert_eq!(
            all(&conn, &key),
            [
                failed,
                change(SessionStatus::Working, 2, Source::Event),
                change(SessionStatus::Working, 1, Source::Event),
            ]
        );
        assert_eq!(all(&conn, &other), before, "another session's");
    }

    /// R5: a session's rows go with its row, and with its server. Another
    /// session's stay.
    #[test]
    fn the_history_goes_with_its_session() {
        let dir = TempDir::new("history-cascade");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = second_session(&conn, &key);
        for session in [&key, &other] {
            add(
                &conn,
                session,
                &change(SessionStatus::Working, 1, Source::Event),
            );
        }
        assert!(sessions::delete(&WriteConn::new(&conn), &key).expect("deletes"));
        assert_eq!(all(&conn, &key), []);
        assert_eq!(times(&conn, &other), [1]);

        assert!(servers::delete(&WriteConn::new(&conn), key.server).expect("deletes"));
        assert_eq!(all(&conn, &other), []);
    }

    /// A row needs its session: nothing is stored for one that isn't there.
    #[test]
    fn a_change_of_a_session_that_is_not_stored_is_refused() {
        let dir = TempDir::new("history-fk");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let missing = support::session_key(key.server, "missing");
        let error = insert(
            &WriteConn::new(&conn),
            &missing,
            &change(SessionStatus::Working, 1, Source::Event),
        )
        .expect_err("no such session");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }

    /// A source this build doesn't know is corrupt, and the error names only
    /// the column.
    #[test]
    fn a_source_that_does_not_decode_is_corrupt() {
        let dir = TempDir::new("history-corrupt");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        add(
            &conn,
            &key,
            &change(SessionStatus::Working, 1, Source::Event),
        );
        conn.execute_batch(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE session_status_history SET source = 'gossip';
             PRAGMA ignore_check_constraints = OFF;",
        )
        .expect("damages the row");
        let error = newest(&ReadConn::new(&conn), &key, 10).expect_err("doesn't decode");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "session_status_history",
                    column: "source"
                }
            ),
            "{error:?}"
        );
    }

    /// `Debug` never prints the data: a GOWS reason holds the engine's text.
    #[test]
    fn a_change_prints_its_data_only_as_its_length() {
        let secret = r#"{"reason":{"event":"ConnectFailure","Message":"ENGINE-TEXT"}}"#;
        let row = StatusChange {
            data_json: Some(secret.to_owned()),
            ..change(SessionStatus::Failed, 1, Source::Event)
        };
        let printed = format!("{row:?}");
        assert!(!printed.contains("ENGINE-TEXT"), "{printed}");
        assert!(
            printed.contains(&format!("Some({})", secret.len())),
            "{printed}"
        );
    }

    /// Every query finds a session's rows through an index, already in order:
    /// nothing scans the table or sorts in a temp B-tree.
    #[test]
    fn history_queries_use_their_indexes() {
        let dir = TempDir::new("history-plans");
        let conn = support::migrated_conn(&dir);
        for sql in [NEWEST, NEWEST_OF, FORGET_DATA, PRUNE] {
            let plan = support::query_plan(&conn, sql);
            assert!(plan.contains("INDEX"), "{sql}: {plan}");
            assert!(!plan.contains("SCAN"), "{sql}: {plan}");
            assert!(!plan.contains("TEMP B-TREE"), "{sql}: {plan}");
        }
    }
}
