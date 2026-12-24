//! The `uncounted_messages` table (schema v10, spec M3-07b): the messages a
//! session's first sync stored without counting them as unread, while it
//! runs.
//!
//! The first sync (spec M3-06) runs while the session's socket is open. A
//! message that comes meanwhile can be stored first by a first-sync page,
//! whose rows never count (spec M3-07, R3), and then come on the socket as a
//! copy of a stored row, which doesn't count either. So the unread counters
//! mark each row the first sync stores that would count if it came from the
//! socket ([`mark`]). When its socket copy comes, they take the mark away and
//! count the message once ([`take`]). The first sync's end forgets the marks
//! of its session that are left ([`forget`]).
//!
//! A mark hangs off its message row, by its pk: it goes when the message
//! goes, so with its session's rows and with its server, and it stays with
//! the message when the session's account changes or two chats merge.

use waha_types::SessionKey;

use crate::repo::messages::MessagePk;
use crate::{StoreError, WriteConn};

const MARK: &str = "INSERT OR IGNORE INTO uncounted_messages (message_pk) VALUES (?1)";

const TAKE: &str = "DELETE FROM uncounted_messages WHERE message_pk = ?1";

/// Reads each mark's message by its pk: there are few marks, and the
/// session can have many messages.
const FORGET: &str = "DELETE FROM uncounted_messages WHERE EXISTS \
     (SELECT 1 FROM messages WHERE messages.pk = uncounted_messages.message_pk \
      AND messages.server_id = ?1 AND messages.session = ?2)";

/// Marks the message as stored by its session's first sync without being
/// counted. A mark that is there already stays.
///
/// # Errors
///
/// A foreign key violation when no message has `pk`, or any SQLite error.
pub fn mark(conn: &WriteConn<'_>, pk: MessagePk) -> Result<(), StoreError> {
    conn.inner.prepare_cached(MARK)?.execute([pk.get()])?;
    Ok(())
}

/// Takes the message's mark away. Returns whether it had one: then its
/// socket copy is the first, and the message counts.
///
/// # Errors
///
/// Any SQLite error.
pub fn take(conn: &WriteConn<'_>, pk: MessagePk) -> Result<bool, StoreError> {
    let taken = conn.inner.prepare_cached(TAKE)?.execute([pk.get()])?;
    Ok(taken > 0)
}

/// Forgets the marks of the session's messages, and says how many there
/// were: its first sync is done, and what comes on the socket from then on
/// isn't news it held back.
///
/// # Errors
///
/// Any SQLite error.
pub fn forget(conn: &WriteConn<'_>, session: &SessionKey) -> Result<usize, StoreError> {
    let forgotten = conn
        .inner
        .prepare_cached(FORGET)?
        .execute(rusqlite::params![session.server.to_string(), session.name])?;
    Ok(forgotten)
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, ErrorCode};

    use super::*;
    use crate::repo::{messages, servers};
    use crate::test_support::{self as support, TempDir};

    fn count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM uncounted_messages", [], |row| {
            row.get(0)
        })
        .expect("counts")
    }

    /// Stores one message of `session`, with the bare id `bare`.
    fn stored(conn: &Connection, session: &SessionKey, bare: &str) -> MessagePk {
        let chat = support::chat_id("15550001111");
        let message = support::message(session, &chat, bare, 10);
        messages::upsert(&WriteConn::new(conn), &message).expect("stores")
    }

    /// Spec M3-07b, R1, R3: a mark is taken once. Marking a message twice
    /// leaves one mark, and a message without one has none to take.
    #[test]
    fn a_mark_is_taken_once() {
        let dir = TempDir::new("uncounted-once");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (marked, other) = (stored(&conn, &key, "AAAA"), stored(&conn, &key, "BBBB"));
        let write = WriteConn::new(&conn);
        mark(&write, marked).expect("marks");
        mark(&write, marked).expect("marks again");
        assert_eq!(count(&conn), 1);
        assert!(!take(&write, other).expect("takes"), "never marked");
        assert!(take(&write, marked).expect("takes"), "marked");
        assert!(!take(&write, marked).expect("takes"), "taken already");
        assert_eq!(count(&conn), 0);
    }

    /// Spec M3-07b: a mark needs its message.
    #[test]
    fn a_mark_needs_its_message() {
        let dir = TempDir::new("uncounted-fk");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let pk = stored(&conn, &key, "AAAA");
        let missing = MessagePk::new(pk.get() + 1);
        let error = mark(&WriteConn::new(&conn), missing).expect_err("no such message");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }

    /// Spec M3-07b, R2: the end of a session's first sync forgets its
    /// marks, and only its own: another session's of the server, and the
    /// same session's of another server, stay.
    #[test]
    fn forget_drops_the_marks_of_one_session() {
        let dir = TempDir::new("uncounted-forget");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let write = WriteConn::new(&conn);
        let work = support::session_key(key.server, "work");
        servers::insert(&write, &support::server(2)).expect("inserts");
        let elsewhere = support::session_key(support::server_id(2), &key.name);
        let mine = [stored(&conn, &key, "AAAA"), stored(&conn, &key, "BBBB")];
        let others = [
            stored(&conn, &work, "CCCC"),
            stored(&conn, &elsewhere, "DDDD"),
        ];
        for pk in mine.iter().chain(&others) {
            mark(&write, *pk).expect("marks");
        }
        assert_eq!(forget(&write, &key).expect("forgets"), 2);
        assert_eq!(forget(&write, &key).expect("forgets"), 0, "none left");
        for pk in mine {
            assert!(!take(&write, pk).expect("takes"), "forgotten");
        }
        for pk in others {
            assert!(take(&write, pk).expect("takes"), "another session's");
        }
    }

    /// Spec M3-07b: a mark goes with its message, as when two chats merge
    /// and the copy of a message in the other is dropped.
    #[test]
    fn a_mark_goes_with_its_message() {
        let dir = TempDir::new("uncounted-cascade");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (gone, kept) = (stored(&conn, &key, "AAAA"), stored(&conn, &key, "BBBB"));
        let write = WriteConn::new(&conn);
        mark(&write, gone).expect("marks");
        mark(&write, kept).expect("marks");
        messages::delete(&write, gone).expect("deletes");
        assert_eq!(count(&conn), 1);
        assert!(take(&write, kept).expect("takes"), "another message's");
    }

    /// The end of a first sync reads the marks, not the session's messages:
    /// a session can have many.
    #[test]
    fn forget_reads_each_marks_message_by_its_pk() {
        let dir = TempDir::new("uncounted-plan");
        let conn = support::migrated_conn(&dir);
        let plan = support::query_plan(&conn, FORGET);
        assert!(plan.contains("SCAN uncounted_messages"), "{plan}");
        assert!(
            plan.contains("SEARCH messages USING INTEGER PRIMARY KEY"),
            "{plan}"
        );
    }
}
