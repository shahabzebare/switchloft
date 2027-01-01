//! Repositories (spec R8): plain functions over a [`ReadConn`] or a
//! [`WriteConn`], called inside [`Store::read`] or [`Store::write`].
//!
//! Several calls can share one write operation, and so one atomic savepoint:
//! for example a server row and its sessions.
//!
//! **Privacy:** rows hold phone numbers, names and message text. Never log
//! their `Debug` output at `info` or above.
//!
//! [`ReadConn`]: crate::ReadConn
//! [`WriteConn`]: crate::WriteConn
//! [`Store::read`]: crate::Store::read
//! [`Store::write`]: crate::Store::write

pub mod accounts;
pub mod aliases;
pub mod avatars;
pub mod chats;
pub mod media;
mod merge;
pub mod messages;
pub mod reactions;
pub mod receipts;
pub mod servers;
pub mod sessions;
pub mod settings;
pub mod status_history;
pub mod sync_state;
pub mod uncounted;

use waha_types::{Ack, Engine, SessionKey, Tier};

use crate::StoreError;

/// The most rows one page returns. Larger limits are capped to it.
pub const MAX_PAGE_LIMIT: usize = 500;

/// One page of rows, and where the next page starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T, C> {
    /// The rows, in page order.
    pub items: Vec<T>,
    /// The cursor for the next page: `Some` only when more rows exist.
    pub next: Option<C>,
}

/// Which sessions a read covers (spec M3-21, review 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionScope<'s> {
    /// Every session the store has rows of, whether its `sessions` row is
    /// still there or not (what is stored of a session outlives its row:
    /// see [`accounts`]), without what is kept apart of an earlier account.
    All,
    /// These sessions only; none when empty.
    Sessions(&'s [SessionKey]),
}

impl SessionScope<'_> {
    /// The sessions as a JSON array of `[server, name]` pairs, for
    /// `json_each`; `None` for [`SessionScope::All`].
    pub(crate) fn pairs(self) -> Option<String> {
        match self {
            Self::All => None,
            Self::Sessions(sessions) => {
                let pairs: Vec<[String; 2]> = sessions
                    .iter()
                    .map(|key| [key.server.to_string(), key.name.clone()])
                    .collect();
                Some(serde_json::Value::from(pairs).to_string())
            }
        }
    }
}

/// Which way a message page reads from its cursor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Older messages, newest first: `(ts, ord, pk)` below the cursor.
    /// Without a cursor, the newest page.
    Older,
    /// Newer messages, oldest first: `(ts, ord, pk)` above the cursor.
    /// Without a cursor, the oldest page.
    Newer,
}

/// `limit` capped to [`MAX_PAGE_LIMIT`].
pub(crate) fn page_limit(limit: usize) -> usize {
    limit.min(MAX_PAGE_LIMIT)
}

/// The SQL `LIMIT` that fetches one row past the page, to learn whether more
/// rows exist.
pub(crate) fn fetch_limit(limit: usize) -> i64 {
    i64::try_from(limit.saturating_add(1)).unwrap_or(i64::MAX)
}

/// Turns up to `limit + 1` fetched rows into a page.
pub(crate) fn into_page<T, C>(
    mut rows: Vec<T>,
    limit: usize,
    cursor: impl Fn(&T) -> C,
) -> Page<T, C> {
    let more = rows.len() > limit;
    rows.truncate(limit);
    let next = if more { rows.last().map(cursor) } else { None };
    Page { items: rows, next }
}

/// A chat's key from its columns, or `None` when the server id or the chat
/// id doesn't decode (spec M3-13, review L3): what names chats to the UI
/// leaves such a row out, and the write that found it still goes through.
pub(crate) fn chat_key(
    server: &str,
    session: String,
    chat: &str,
) -> Option<(waha_types::SessionKey, waha_types::ChatId)> {
    let server = server.parse().ok()?;
    let chat = waha_types::ChatId::parse(chat).ok()?;
    Some((
        waha_types::SessionKey {
            server,
            name: session,
        },
        chat,
    ))
}

/// The error for a stored value that doesn't decode.
pub(crate) fn corrupt(table: &'static str, column: &'static str) -> StoreError {
    StoreError::Corrupt { table, column }
}

/// The stored ack after a new one arrives: [`Ack::merge`], and a missing new
/// ack keeps the stored one.
pub(crate) fn merge_ack(stored: Option<Ack>, new: Option<Ack>) -> Option<Ack> {
    match (stored, new) {
        (Some(stored), Some(new)) => Some(stored.merge(new)),
        (stored, None) => stored,
        (None, new) => new,
    }
}

/// An ack column's value.
pub(crate) fn ack_from_column(
    code: Option<i64>,
    table: &'static str,
) -> Result<Option<Ack>, StoreError> {
    code.map(|code| Ack::from_code(code).ok_or_else(|| corrupt(table, "ack")))
        .transpose()
}

/// The stored text for an engine.
pub(crate) fn engine_text(engine: Engine) -> &'static str {
    match engine {
        Engine::Webjs => "WEBJS",
        Engine::Wpp => "WPP",
        Engine::Noweb => "NOWEB",
        Engine::Gows => "GOWS",
        Engine::Unknown => "UNKNOWN",
    }
}

/// The engine for stored text. Text this build doesn't know gives
/// `Unknown`, like the wire decoder.
pub(crate) fn engine_from_text(text: &str) -> Engine {
    match text {
        "WEBJS" => Engine::Webjs,
        "WPP" => Engine::Wpp,
        "NOWEB" => Engine::Noweb,
        "GOWS" => Engine::Gows,
        _ => Engine::Unknown,
    }
}

/// The stored text for a tier.
pub(crate) fn tier_text(tier: Tier) -> &'static str {
    match tier {
        Tier::Core => "CORE",
        Tier::Plus => "PLUS",
        Tier::Unknown => "UNKNOWN",
    }
}

/// The tier for stored text. Text this build doesn't know gives `Unknown`.
pub(crate) fn tier_from_text(text: &str) -> Tier {
    match text {
        "CORE" => Tier::Core,
        "PLUS" => Tier::Plus,
        _ => Tier::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::{chats, messages};
    use crate::test_support::{self as support, TempDir};
    use crate::{ReadConn, WriteConn};

    #[test]
    fn engines_and_tiers_round_trip_their_text() {
        for engine in [
            Engine::Webjs,
            Engine::Wpp,
            Engine::Noweb,
            Engine::Gows,
            Engine::Unknown,
        ] {
            assert_eq!(engine_from_text(engine_text(engine)), engine);
        }
        for tier in [Tier::Core, Tier::Plus, Tier::Unknown] {
            assert_eq!(tier_from_text(tier_text(tier)), tier);
        }
        assert_eq!(engine_from_text("NEWENGINE"), Engine::Unknown);
        assert_eq!(tier_from_text("GOLD"), Tier::Unknown);
    }

    #[test]
    fn page_limit_caps_at_500() {
        assert_eq!(page_limit(0), 0);
        assert_eq!(page_limit(37), 37);
        assert_eq!(page_limit(MAX_PAGE_LIMIT + 1), MAX_PAGE_LIMIT);
        assert_eq!(page_limit(usize::MAX), MAX_PAGE_LIMIT);
        assert_eq!(fetch_limit(usize::MAX), i64::MAX);
    }

    /// A value that doesn't decode gives `Corrupt` naming the table and
    /// column, and the error never repeats the value.
    #[test]
    fn corrupt_rows_give_corrupt_errors_without_values() {
        let dir = TempDir::new("corrupt");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let message = support::message(&key, &chat, "AAAA", 100);
        messages::upsert(&WriteConn::new(&conn), &message).expect("inserts");
        chats::upsert(&WriteConn::new(&conn), &support::chat(&key, &chat, 100)).expect("inserts");

        // The schema refuses ack 9, so plant it the way a damaged file or a
        // foreign writer could: with the CHECK constraints off.
        conn.execute_batch(
            "PRAGMA ignore_check_constraints = ON;
             UPDATE messages SET ack = 9;
             PRAGMA ignore_check_constraints = OFF;",
        )
        .expect("corrupts the ack");
        let error = messages::get(&ReadConn::new(&conn), &key, &message.id)
            .expect_err("ack 9 doesn't decode");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "messages",
                    column: "ack"
                }
            ),
            "{error:?}"
        );

        conn.execute("UPDATE chats SET chat_id = '15550001111'", [])
            .expect("corrupts the chat id");
        let error = chats::page(&ReadConn::new(&conn), &chats::ChatFilter::All, None, 10)
            .expect_err("a chat id without @ doesn't decode");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "chats",
                    column: "chat_id"
                }
            ),
            "{error:?}"
        );
        for text in [error.to_string(), format!("{error:?}")] {
            assert!(!text.contains("15550001111"), "{text}");
        }
    }

    #[test]
    fn merge_ack_keeps_the_stored_ack_when_none_arrives() {
        assert_eq!(merge_ack(None, None), None);
        assert_eq!(merge_ack(Some(Ack::Read), None), Some(Ack::Read));
        assert_eq!(merge_ack(None, Some(Ack::Server)), Some(Ack::Server));
        assert_eq!(
            merge_ack(Some(Ack::Read), Some(Ack::Server)),
            Some(Ack::Read)
        );
    }
}
