//! The `chat_aliases` table (spec M3-03): the canonical chat id of a person
//! whose `@lid` and phone number are both known, per session.
//!
//! WAHA reports one person under two ids, `@lid` and `@c.us` (research
//! receiving §6). The `@c.us` id is the canonical one. A row maps the `@lid`
//! to it; a `@lid` without a row is its own canonical id.

use rusqlite::OptionalExtension;
use waha_types::{ChatId, SessionKey};

use crate::repo::corrupt;
use crate::{ReadConn, StoreError, WriteConn};

const CANONICAL: &str = "SELECT chat_id FROM chat_aliases \
     WHERE server_id = ?1 AND session = ?2 AND alias_id = ?3";

const ALIASES_OF: &str = "SELECT alias_id FROM chat_aliases \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3";

const UPSERT: &str = "INSERT INTO chat_aliases (server_id, session, alias_id, chat_id) \
     VALUES (?1, ?2, ?3, ?4) \
     ON CONFLICT (server_id, session, alias_id) DO UPDATE SET chat_id = excluded.chat_id";

/// The id `id`'s chat is filed under: the `@c.us` id of a `@lid` whose phone
/// number is known, otherwise the id itself ([`ChatId::canonical`]).
///
/// A write operation that files something under a chat calls this itself, in
/// the same operation. An id looked up earlier can be out of date by then: a
/// merge in between would leave a second thread behind.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when the stored id doesn't decode, or any SQLite
/// error.
pub fn canonical(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<ChatId, StoreError> {
    if !matches!(id, ChatId::Lid(_)) {
        return Ok(id.canonical());
    }
    let stored: Option<String> = conn
        .inner
        .prepare_cached(CANONICAL)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, id.to_string()],
            |row| row.get(0),
        )
        .optional()?;
    match stored {
        Some(text) => ChatId::parse(&text).map_err(|_| corrupt("chat_aliases", "chat_id")),
        None => Ok(id.canonical()),
    }
}

/// The other ids of the person whose canonical id is `chat_id`: each
/// `@lid` the table maps to it, as stored. Empty for an id nothing maps to.
///
/// # Errors
///
/// Any SQLite error.
pub fn aliases_of(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Vec<String>, StoreError> {
    let aliases = conn
        .inner
        .prepare_cached(ALIASES_OF)?
        .query_map(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            |row| row.get(0),
        )?
        .collect::<Result<_, _>>()?;
    Ok(aliases)
}

/// Stores that `alias` is the person whose chat is `chat_id`, replacing what
/// was stored for `alias` before.
///
/// It only writes the mapping. [`chats::merge_into`] moves what was already
/// filed under the alias; call both in one write operation.
///
/// [`chats::merge_into`]: crate::repo::chats::merge_into
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist, or any SQLite
/// error.
pub fn upsert(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    alias: &ChatId,
    chat_id: &ChatId,
) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(UPSERT)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            alias.to_string(),
            chat_id.to_string()
        ])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, ErrorCode};

    use super::*;
    use crate::test_support::{self as support, TempDir};

    fn id(text: &str) -> ChatId {
        ChatId::parse(text).expect("a valid chat id")
    }

    fn lookup(conn: &Connection, session: &SessionKey, text: &str) -> String {
        canonical(&ReadConn::new(conn), session, &id(text))
            .expect("looks up")
            .to_string()
    }

    /// R1: the phone id when it is known, otherwise the `@lid`; every other
    /// kind of id passes through, with `@s.whatsapp.net` as `@c.us`.
    #[test]
    fn canonical_maps_only_a_lid_with_a_known_phone_number() {
        let dir = TempDir::new("alias-canonical");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let ids = [
            ("15550001111@c.us", "15550001111@c.us"),
            ("15550001111@s.whatsapp.net", "15550001111@c.us"),
            ("100000000000001@lid", "100000000000001@lid"),
            ("100000000000002@lid", "100000000000002@lid"),
            ("120363000000000002@g.us", "120363000000000002@g.us"),
            (
                "120363000000000003@newsletter",
                "120363000000000003@newsletter",
            ),
            ("status@broadcast", "status@broadcast"),
        ];
        for (input, expected) in ids {
            assert_eq!(lookup(&conn, &key, input), expected, "before");
        }

        upsert(
            &WriteConn::new(&conn),
            &key,
            &id("100000000000001@lid"),
            &id("15550001111@c.us"),
        )
        .expect("stores");
        for (input, expected) in ids {
            let expected = match input {
                "100000000000001@lid" => "15550001111@c.us",
                _ => expected,
            };
            assert_eq!(lookup(&conn, &key, input), expected, "after");
        }
    }

    /// R1: a pair belongs to one session of one server.
    #[test]
    fn an_alias_holds_for_its_own_session_only() {
        let dir = TempDir::new("alias-session");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        upsert(
            &WriteConn::new(&conn),
            &key,
            &id("100000000000001@lid"),
            &id("15550001111@c.us"),
        )
        .expect("stores");
        let other = support::session_key(key.server, "work");
        assert_eq!(
            lookup(&conn, &other, "100000000000001@lid"),
            "100000000000001@lid"
        );
        assert_eq!(
            lookup(&conn, &key, "100000000000001@lid"),
            "15550001111@c.us"
        );
    }

    /// R2: one row per alias. A newer fact replaces the older one.
    #[test]
    fn a_newer_pair_replaces_the_stored_one() {
        let dir = TempDir::new("alias-replace");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let lid = id("100000000000001@lid");
        for pn in ["15550001111@c.us", "15550001111@c.us", "15550002222@c.us"] {
            upsert(&WriteConn::new(&conn), &key, &lid, &id(pn)).expect("stores");
        }
        assert_eq!(
            lookup(&conn, &key, "100000000000001@lid"),
            "15550002222@c.us"
        );
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM chat_aliases", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(rows, 1);
    }

    #[test]
    fn an_alias_on_an_unknown_server_is_a_foreign_key_error() {
        let dir = TempDir::new("alias-no-server");
        let conn = support::migrated_conn(&dir);
        let nowhere = support::session_key(support::server_id(9), "default");
        let error = upsert(
            &WriteConn::new(&conn),
            &nowhere,
            &id("100000000000001@lid"),
            &id("15550001111@c.us"),
        )
        .expect_err("no such server");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }

    /// A stored id that doesn't decode names its place, never the value.
    #[test]
    fn a_damaged_alias_is_corrupt_without_its_value() {
        let dir = TempDir::new("alias-corrupt");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        conn.execute(
            "INSERT INTO chat_aliases (server_id, session, alias_id, chat_id) \
             VALUES (?1, ?2, '100000000000001@lid', '15550001111')",
            [key.server.to_string(), key.name.clone()],
        )
        .expect("plants a bad row");
        let error = canonical(&ReadConn::new(&conn), &key, &id("100000000000001@lid"))
            .expect_err("doesn't decode");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "chat_aliases",
                    column: "chat_id"
                }
            ),
            "{error:?}"
        );
        assert!(!format!("{error} {error:?}").contains("15550001111"));
    }
}
