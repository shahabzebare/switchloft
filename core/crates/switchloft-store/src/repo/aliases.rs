//! The `chat_aliases` table (spec M3-03): the canonical chat id of a person
//! whose `@lid` and phone number are both known, per session.
//!
//! WAHA reports one person under two ids, `@lid` and `@c.us` (research
//! receiving §6). The `@c.us` id is the canonical one. A row maps the `@lid`
//! to it; a `@lid` without a row is its own canonical id.

use std::collections::HashSet;

use rusqlite::OptionalExtension;
use waha_types::{ChatId, SessionKey};

use crate::repo::accounts::of_a_current_account;
use crate::repo::{SessionScope, corrupt};
use crate::{ReadConn, StoreError, WriteConn};

const CANONICAL: &str = "SELECT chat_id FROM chat_aliases \
     WHERE server_id = ?1 AND session = ?2 AND alias_id = ?3";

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

/// The sessions the aliases are stored under, without what is kept apart
/// of an earlier account: for a read of every session. The rows outlive a
/// session's row, so `sessions` doesn't list them all. Read from an index
/// that starts with (server, session) only, in its order.
const ALIAS_SESSIONS: &str = concat!(
    "SELECT DISTINCT server_id, session FROM chat_aliases WHERE ",
    of_a_current_account!("session")
);

/// The canonical ids of the aliases `?2` (a JSON array of ids) in the
/// sessions `?1` (a JSON array of `[server, name]` pairs), through the
/// primary key.
const CANONICALS_IN: &str = "SELECT DISTINCT a.chat_id \
     FROM json_each(?1) AS s CROSS JOIN json_each(?2) AS i CROSS JOIN chat_aliases AS a \
     WHERE a.server_id = s.value ->> 0 AND a.session = s.value ->> 1 AND a.alias_id = i.value";

/// The aliases of the canonical ids `?2` in the sessions `?1`, through
/// `chat_aliases_by_chat`.
const ALIASES_IN: &str = "SELECT DISTINCT a.alias_id \
     FROM json_each(?1) AS s CROSS JOIN json_each(?2) AS c CROSS JOIN chat_aliases AS a \
     WHERE a.server_id = s.value ->> 0 AND a.session = s.value ->> 1 AND a.chat_id = c.value";

/// Every id of the people `ids` name, in `scope`: each id in its canonical
/// form, the `@c.us` id its `@lid` maps to, and every `@lid` that maps to
/// it (spec M3-21, review H2). For a search by sender: a message stored
/// before its sender's alias was known keeps the `@lid`, and a merge moves
/// chats, not senders. Each once, the ids first.
///
/// [`SessionScope::All`] covers every session with aliases stored, its
/// row there or not (review 3, H1). Then two statements, whatever the
/// number of ids and sessions, each reading `chat_aliases` through its
/// keys (review 2, H1).
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored id doesn't decode, or any SQLite
/// error.
pub fn linked(
    conn: &ReadConn<'_>,
    scope: SessionScope<'_>,
    ids: &[ChatId],
) -> Result<Vec<ChatId>, StoreError> {
    let mut seen = HashSet::new();
    let mut linked = Vec::new();
    let mut add = |id: ChatId, linked: &mut Vec<ChatId>| {
        if seen.insert(id.clone()) {
            linked.push(id);
        }
    };
    for id in ids {
        add(id.canonical(), &mut linked);
    }
    let sessions: Vec<[String; 2]> = match scope {
        SessionScope::Sessions(sessions) => sessions
            .iter()
            .map(|key| [key.server.to_string(), key.name.clone()])
            .collect(),
        SessionScope::All => conn
            .inner
            .prepare_cached(ALIAS_SESSIONS)?
            .query_map([], |row| Ok([row.get(0)?, row.get(1)?]))?
            .collect::<Result<_, _>>()?,
    };
    if linked.is_empty() || sessions.is_empty() {
        return Ok(linked);
    }
    let pairs = serde_json::Value::from(sessions).to_string();
    let read = |sql: &str, ids: &[ChatId]| -> Result<Vec<ChatId>, StoreError> {
        let ids: Vec<String> = ids.iter().map(ToString::to_string).collect();
        let ids = serde_json::Value::from(ids).to_string();
        conn.inner
            .prepare_cached(sql)?
            .query_map([&pairs, &ids], |row| row.get::<_, String>(0))?
            .map(|text| ChatId::parse(&text?).map_err(|_| corrupt("chat_aliases", "chat_id")))
            .collect()
    };
    for canonical in read(CANONICALS_IN, &linked)? {
        add(canonical, &mut linked);
    }
    for alias in read(ALIASES_IN, &linked)? {
        add(alias, &mut linked);
    }
    Ok(linked)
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

    /// Spec M3-21, review H2: a person's ids are found from any of them, in
    /// any form, in the sessions asked for; an id without an alias is
    /// itself; an alias of a session not asked for doesn't count, and no
    /// session finds no alias. Every session (review 3, H1) covers a
    /// session whose row is gone, but not what is kept apart of an earlier
    /// account.
    #[test]
    fn linked_finds_every_id_of_a_person_from_any_of_them() {
        let dir = TempDir::new("aliases-linked");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = support::session_key(support::server_id(1), "other");
        let write = WriteConn::new(&conn);
        crate::repo::sessions::upsert(&write, &support::session(other.clone())).expect("stores");
        let pn = id("15550002222@c.us");
        let (lid, other_lid, elsewhere) = (id("111@lid"), id("222@lid"), id("333@lid"));
        upsert(&write, &key, &lid, &pn).expect("stores");
        upsert(&write, &key, &other_lid, &pn).expect("stores");
        upsert(&write, &other, &elsewhere, &pn).expect("stores");
        let apart = support::session_key(support::server_id(1), "\u{1}old");
        upsert(&write, &apart, &id("444@lid"), &pn).expect("stores");
        let read = ReadConn::new(&conn);
        let sorted = |mut ids: Vec<ChatId>| {
            ids.sort_by_key(ToString::to_string);
            ids
        };
        let scope = std::slice::from_ref(&key);
        let all = sorted(vec![pn.clone(), lid.clone(), other_lid.clone()]);
        for from in [&pn, &lid, &other_lid] {
            let found = linked(
                &read,
                SessionScope::Sessions(scope),
                std::slice::from_ref(from),
            )
            .expect("reads");
            assert_eq!(sorted(found), all, "{from}");
        }
        let whatsapp_net = id("15550002222@s.whatsapp.net");
        let found = linked(&read, SessionScope::Sessions(scope), &[whatsapp_net]).expect("reads");
        assert_eq!(sorted(found), all);
        let mut everywhere = all.clone();
        everywhere.push(elsewhere.clone());
        let everywhere = sorted(everywhere);
        let both = [key.clone(), other.clone()];
        let found = linked(
            &read,
            SessionScope::Sessions(&both),
            std::slice::from_ref(&pn),
        );
        assert_eq!(sorted(found.expect("reads")), everywhere);
        // Every session: also one whose row is gone; not what is kept apart.
        crate::repo::sessions::delete(&write, &other).expect("deletes");
        let found = linked(&read, SessionScope::All, std::slice::from_ref(&lid)).expect("reads");
        assert_eq!(sorted(found), everywhere);
        let alone = id("15550003333@c.us");
        assert_eq!(
            linked(
                &read,
                SessionScope::Sessions(scope),
                std::slice::from_ref(&alone)
            )
            .expect("reads"),
            std::slice::from_ref(&alone)
        );
        assert_eq!(
            linked(
                &read,
                SessionScope::Sessions(&[]),
                std::slice::from_ref(&lid)
            )
            .expect("reads"),
            std::slice::from_ref(&lid)
        );
        assert_eq!(
            linked(&read, SessionScope::All, &[]).expect("reads"),
            Vec::<ChatId>::new()
        );
    }

    /// Spec M3-21, review 2 H1 and review 3 H1: `linked` reads
    /// `chat_aliases` through its keys: for every session, their names from
    /// an index alone; then once per direction for every id
    /// and session at once: the
    /// aliases by the primary key (server, session, alias; its automatic
    /// index), the canonical
    /// ids' aliases by `chat_aliases_by_chat` (server, session, chat).
    /// Pinned word for word (the SQLite build is bundled).
    #[test]
    fn linked_reads_chat_aliases_through_its_keys() {
        let dir = TempDir::new("aliases-linked-plan");
        let conn = support::migrated_conn(&dir);
        // Every session's: an index that starts with (server, session)
        // alone, in its order.
        assert_eq!(
            support::query_plan(&conn, ALIAS_SESSIONS),
            "SCAN chat_aliases USING COVERING INDEX chat_aliases_by_chat"
        );
        assert_eq!(
            support::query_plan(&conn, CANONICALS_IN),
            "SCAN s VIRTUAL TABLE INDEX 1:\n\
             SCAN i VIRTUAL TABLE INDEX 1:\n\
             SEARCH a USING INDEX sqlite_autoindex_chat_aliases_1 (server_id=? AND session=? AND alias_id=?)\n\
             USE TEMP B-TREE FOR DISTINCT"
        );
        assert_eq!(
            support::query_plan(&conn, ALIASES_IN),
            "SCAN s VIRTUAL TABLE INDEX 1:\n\
             SCAN c VIRTUAL TABLE INDEX 1:\n\
             SEARCH a USING INDEX chat_aliases_by_chat (server_id=? AND session=? AND chat_id=?)\n\
             USE TEMP B-TREE FOR DISTINCT"
        );
    }
}
