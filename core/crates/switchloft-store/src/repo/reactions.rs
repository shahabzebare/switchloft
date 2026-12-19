//! The `reactions` table: each person's emoji on a message, one per message
//! and reactor (spec M3-05, R7; research receiving §4.4).

use rusqlite::Row;
use waha_types::ChatId;

use crate::repo::corrupt;
use crate::repo::messages::MessagePk;
use crate::{ReadConn, StoreError, WriteConn};

/// One person's reaction to a message.
///
/// **Privacy:** the reactor's id holds a phone number. Never log this type's
/// `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    /// Who reacted: `participant`, else `from`, as the core files senders.
    pub sender_id: ChatId,
    /// The emoji. Never empty: WAHA's empty text removes the reaction
    /// ([`remove`]).
    pub emoji: String,
    /// When, in Unix seconds. `None` when WAHA didn't say.
    pub ts: Option<i64>,
}

/// A reactor's row is written only when it changes, so the same reaction
/// again counts as no change.
const UPSERT: &str = "INSERT INTO reactions (message_pk, sender_id, emoji, ts) VALUES (?1, ?2, ?3, ?4) \
     ON CONFLICT (message_pk, sender_id) DO UPDATE SET emoji = excluded.emoji, ts = excluded.ts \
     WHERE reactions.emoji IS NOT excluded.emoji OR reactions.ts IS NOT excluded.ts";

const REMOVE: &str = "DELETE FROM reactions WHERE message_pk = ?1 AND sender_id = ?2";

const LIST: &str = "SELECT sender_id, emoji, ts FROM reactions WHERE message_pk = ?1 \
     ORDER BY ts, sender_id";

/// Stores the reactor's emoji on the message, replacing the one they had.
/// Returns whether the row is new or changed.
///
/// # Errors
///
/// A foreign key violation when no message has `pk`, or any SQLite error.
pub fn set(conn: &WriteConn<'_>, pk: MessagePk, reaction: &Reaction) -> Result<bool, StoreError> {
    let changed = conn
        .inner
        .prepare_cached(UPSERT)?
        .execute(rusqlite::params![
            pk.get(),
            reaction.sender_id.to_string(),
            reaction.emoji,
            reaction.ts
        ])?;
    Ok(changed > 0)
}

/// Removes the reactor's reaction from the message. Returns whether there
/// was one.
///
/// # Errors
///
/// Any SQLite error.
pub fn remove(conn: &WriteConn<'_>, pk: MessagePk, sender_id: &ChatId) -> Result<bool, StoreError> {
    let removed = conn
        .inner
        .prepare_cached(REMOVE)?
        .execute(rusqlite::params![pk.get(), sender_id.to_string()])?;
    Ok(removed > 0)
}

/// The message's reactions, oldest first, then by reactor.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored id doesn't decode, or any SQLite
/// error.
pub fn list(conn: &ReadConn<'_>, pk: MessagePk) -> Result<Vec<Reaction>, StoreError> {
    let rows = conn
        .inner
        .prepare_cached(LIST)?
        .query_map([pk.get()], raw)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(sender_id, emoji, ts)| {
            let sender_id =
                ChatId::parse(&sender_id).map_err(|_| corrupt("reactions", "sender_id"))?;
            Ok(Reaction {
                sender_id,
                emoji,
                ts,
            })
        })
        .collect()
}

/// A row as SQLite returns it.
fn raw(row: &Row<'_>) -> rusqlite::Result<(String, String, Option<i64>)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::repo::messages;
    use crate::test_support::{self as support, TempDir};

    /// A migrated connection with one stored message.
    fn seeded(dir: &TempDir) -> (Connection, MessagePk) {
        let conn = support::migrated_conn(dir);
        let key = support::seed_session(&conn);
        let message = support::message(&key, &support::chat_id("15550001111"), "AAAA", 10);
        let pk = messages::upsert(&WriteConn::new(&conn), &message).expect("stores");
        (conn, pk)
    }

    fn reaction(number: &str, emoji: &str, ts: Option<i64>) -> Reaction {
        Reaction {
            sender_id: support::chat_id(number),
            emoji: emoji.to_owned(),
            ts,
        }
    }

    /// R7: one row per message and reactor. A new emoji replaces the old
    /// one, the same emoji again changes nothing, and another reactor adds a
    /// row of their own.
    #[test]
    fn each_reactor_has_one_reaction_per_message() {
        let dir = TempDir::new("reactions-one-per-reactor");
        let (conn, pk) = seeded(&dir);
        let write = WriteConn::new(&conn);
        let first = reaction("15550002222", "👍", Some(100));
        assert!(set(&write, pk, &first).expect("sets"), "new");
        assert!(!set(&write, pk, &first).expect("sets"), "the same again");
        let replaced = reaction("15550002222", "🙏", Some(101));
        assert!(set(&write, pk, &replaced).expect("sets"), "replaced");
        let other = reaction("15550003333", "❤️", None);
        assert!(set(&write, pk, &other).expect("sets"), "another reactor");
        let listed = list(&ReadConn::new(&conn), pk).expect("lists");
        assert_eq!(listed, [other, replaced]);
    }

    /// R7: removing takes the reactor's row away, and only theirs.
    #[test]
    fn remove_takes_away_one_reactors_reaction() {
        let dir = TempDir::new("reactions-remove");
        let (conn, pk) = seeded(&dir);
        let write = WriteConn::new(&conn);
        let kept = reaction("15550003333", "❤️", Some(5));
        for row in [reaction("15550002222", "👍", Some(4)), kept.clone()] {
            set(&write, pk, &row).expect("sets");
        }
        let gone = support::chat_id("15550002222");
        assert!(remove(&write, pk, &gone).expect("removes"), "there was one");
        assert!(!remove(&write, pk, &gone).expect("removes"), "none left");
        assert_eq!(list(&ReadConn::new(&conn), pk).expect("lists"), [kept]);
    }
}
