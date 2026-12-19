//! The `receipts` table: how far a message got for each member of a group
//! (spec M3-05, R4; research receiving §4.3).

use rusqlite::{OptionalExtension, Row};
use waha_types::{Ack, ChatId};

use crate::repo::messages::MessagePk;
use crate::repo::{ack_from_column, corrupt};
use crate::{ReadConn, StoreError, WriteConn};

/// One member's ack of a message in a group.
///
/// **Privacy:** the member's id holds a phone number. Never log this type's
/// `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    /// The member, as the core files senders.
    pub participant: ChatId,
    /// How far the message got for them.
    pub ack: Ack,
    /// When the server sent it, in Unix seconds. `None` when not known.
    pub ts: Option<i64>,
}

const STORED_ACK: &str = "SELECT ack FROM receipts WHERE message_pk = ?1 AND participant = ?2";

const UPSERT: &str = "INSERT INTO receipts (message_pk, participant, ack, ts) VALUES (?1, ?2, ?3, ?4) \
     ON CONFLICT (message_pk, participant) DO UPDATE SET ack = excluded.ack, ts = excluded.ts";

const LIST: &str =
    "SELECT participant, ack, ts FROM receipts WHERE message_pk = ?1 ORDER BY participant";

/// Stores a member's ack of the message. Like a message's own ack, it never
/// moves backwards: the stored one is [`Ack::merge`]d with the new one, and
/// a receipt that doesn't raise it changes nothing. Returns whether the row
/// is new or changed.
///
/// # Errors
///
/// A foreign key violation when no message has `pk`,
/// [`StoreError::Corrupt`] when the stored ack doesn't decode, or any SQLite
/// error.
pub fn record(conn: &WriteConn<'_>, pk: MessagePk, receipt: &Receipt) -> Result<bool, StoreError> {
    let participant = receipt.participant.to_string();
    // One writer, inside one operation: nothing changes the row between
    // this read and the write below.
    let stored: Option<i64> = conn
        .inner
        .prepare_cached(STORED_ACK)?
        .query_row(rusqlite::params![pk.get(), participant], |row| row.get(0))
        .optional()?;
    let stored = ack_from_column(stored, "receipts")?;
    let ack = stored.map_or(receipt.ack, |stored| stored.merge(receipt.ack));
    if stored == Some(ack) {
        return Ok(false);
    }
    conn.inner
        .prepare_cached(UPSERT)?
        .execute(rusqlite::params![
            pk.get(),
            participant,
            ack.code(),
            receipt.ts
        ])?;
    Ok(true)
}

/// The message's receipts, by member.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn list(conn: &ReadConn<'_>, pk: MessagePk) -> Result<Vec<Receipt>, StoreError> {
    let rows = conn
        .inner
        .prepare_cached(LIST)?
        .query_map([pk.get()], raw)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(participant, ack, ts)| {
            let participant =
                ChatId::parse(&participant).map_err(|_| corrupt("receipts", "participant"))?;
            let ack = Ack::from_code(ack).ok_or_else(|| corrupt("receipts", "ack"))?;
            Ok(Receipt {
                participant,
                ack,
                ts,
            })
        })
        .collect()
}

/// A row as SQLite returns it.
fn raw(row: &Row<'_>) -> rusqlite::Result<(String, i64, Option<i64>)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

#[cfg(test)]
mod tests {
    use rusqlite::Connection;

    use super::*;
    use crate::repo::messages;
    use crate::test_support::{self as support, TempDir};

    fn seeded(dir: &TempDir) -> (Connection, MessagePk) {
        let conn = support::migrated_conn(dir);
        let key = support::seed_session(&conn);
        let message = support::message(&key, &support::chat_id("15550001111"), "AAAA", 10);
        let pk = messages::upsert(&WriteConn::new(&conn), &message).expect("stores");
        (conn, pk)
    }

    fn receipt(number: &str, ack: Ack, ts: i64) -> Receipt {
        Receipt {
            participant: support::lid(number),
            ack,
            ts: Some(ts),
        }
    }

    /// R4: each member has one row, whose ack only rises. A lower or equal
    /// ack later changes nothing, not even the time.
    #[test]
    fn a_members_receipt_only_rises() {
        let dir = TempDir::new("receipts-rise");
        let (conn, pk) = seeded(&dir);
        let write = WriteConn::new(&conn);
        assert!(record(&write, pk, &receipt("100000000000044", Ack::Device, 10)).expect("records"));
        assert!(record(&write, pk, &receipt("100000000000044", Ack::Read, 11)).expect("records"));
        assert!(
            !record(&write, pk, &receipt("100000000000044", Ack::Device, 12)).expect("records")
        );
        assert!(!record(&write, pk, &receipt("100000000000044", Ack::Read, 13)).expect("records"));
        assert!(record(&write, pk, &receipt("100000000000099", Ack::Read, 14)).expect("records"));
        assert_eq!(
            list(&ReadConn::new(&conn), pk).expect("lists"),
            [
                receipt("100000000000044", Ack::Read, 11),
                receipt("100000000000099", Ack::Read, 14),
            ]
        );
    }
}
