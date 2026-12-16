//! Whose chats are stored under a session's name (spec M1-15b, R2).

use waha_types::{ChatId, SessionKey};

use crate::{StoreError, WriteConn};

/// Every table whose rows belong to a session, and with it to its account.
/// Their `session` column holds the session's name.
const TABLES: [&str; 8] = [
    "chats",
    "chat_aliases",
    "messages",
    "contacts",
    "groups",
    "labels",
    "outbox",
    "sync_state",
];

/// Makes everything stored for `session` the rows of this account.
///
/// # Errors
///
/// Any SQLite error.
pub fn claim(
    _conn: &WriteConn<'_>,
    _session: &SessionKey,
    _id: &ChatId,
    _lid: Option<&ChatId>,
) -> Result<bool, StoreError> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, ErrorCode};

    use super::*;
    use crate::ReadConn;
    use crate::repo::chats::{self, Chat, ChatFilter};
    use crate::repo::{aliases, servers, sessions};
    use crate::test_support::{self as support, TempDir};

    const A: &str = "15550001111@c.us";
    const A_LID: &str = "100000000000001@lid";
    const B: &str = "15550002222@c.us";
    const B_LID: &str = "100000000000002@lid";

    fn id(text: &str) -> ChatId {
        ChatId::parse(text).expect("a valid chat id")
    }

    /// Server 1 and its `default` session.
    fn seeded(dir: &TempDir) -> (Connection, SessionKey) {
        let conn = support::migrated_conn(dir);
        let key = support::seed_session(&conn);
        (conn, key)
    }

    fn claim_as(conn: &Connection, key: &SessionKey, me: &str, lid: Option<&str>) -> bool {
        let lid = lid.map(id);
        claim(&WriteConn::new(conn), key, &id(me), lid.as_ref()).expect("claims")
    }

    /// A chat with `friend`, with one message that says who it belongs to.
    fn add_chat(conn: &Connection, key: &SessionKey, friend: &str, body: &str) {
        let w = WriteConn::new(conn);
        let friend = support::chat_id(friend);
        let chat = Chat {
            draft: Some(format!("draft {body}")),
            ..support::chat(key, &friend, 10)
        };
        chats::upsert(&w, &chat).expect("stores the chat");
        let message = support::message_with_body(key, &friend, "AAAA", 10, body);
        support::store_and_index(&w, &message, None).expect("stores the message");
    }

    /// The drafts of the chats a page lists.
    fn drafts(conn: &Connection, filter: &ChatFilter) -> Vec<String> {
        let page = chats::page(&ReadConn::new(conn), filter, None, 100).expect("pages");
        assert_eq!(page.next, None);
        page.items
            .into_iter()
            .filter_map(|stored| stored.chat.draft)
            .collect()
    }

    /// How many rows each table has for the session.
    fn rows(conn: &Connection, session: &SessionKey) -> Vec<(&'static str, i64)> {
        TABLES
            .into_iter()
            .map(|table| {
                let sql =
                    format!("SELECT count(*) FROM {table} WHERE server_id = ?1 AND session = ?2");
                let params = [session.server.to_string(), session.name.clone()];
                let count = conn.query_row(&sql, params, |row| row.get(0));
                (table, count.expect("counts"))
            })
            .collect()
    }

    fn total(conn: &Connection) -> i64 {
        TABLES
            .into_iter()
            .map(|table| {
                conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                    row.get::<_, i64>(0)
                })
                .expect("counts")
            })
            .sum()
    }

    /// A table that is added later and left out here would show one account's
    /// rows as another's.
    #[test]
    fn every_table_with_a_session_column_is_moved() {
        let dir = TempDir::new("account-tables");
        let conn = support::migrated_conn(&dir);
        let mut stmt = conn
            .prepare(
                "SELECT m.name FROM sqlite_master AS m, pragma_table_info(m.name) AS c \
                 WHERE m.type = 'table' AND c.name = 'session' ORDER BY m.name",
            )
            .expect("prepares");
        let found: Vec<String> = stmt
            .query_map([], |row| row.get(0))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let mut expected = TABLES.to_vec();
        expected.push("session_accounts");
        expected.sort_unstable();
        assert_eq!(found, expected);
    }

    /// AC2 (R2): nothing of the old account is left under the session's name:
    /// no chat, message, alias, contact, group, label, queued send or sync
    /// position. And nothing is deleted.
    #[test]
    fn another_account_finds_none_of_the_old_ones_rows() {
        let dir = TempDir::new("account-change");
        let conn = support::migrated_conn(&dir);
        servers::insert(&WriteConn::new(&conn), &support::server(1)).expect("inserts");
        let key = support::session_key(support::server_id(1), "default");
        support::fill_every_child_table(&conn, key.server);
        assert!(!claim_as(&conn, &key, A, None), "nobody had it before");
        let before = rows(&conn, &key);
        assert!(before.iter().all(|(_, count)| *count == 1), "{before:?}");

        assert!(claim_as(&conn, &key, B, None));
        let after = rows(&conn, &key);
        assert!(after.iter().all(|(_, count)| *count == 0), "{after:?}");
        assert_eq!(total(&conn), 8, "all of it is still there");

        assert!(claim_as(&conn, &key, A, None));
        assert_eq!(rows(&conn, &key), before, "and comes back with the account");
    }

    /// R2: the unified inbox and the search cover every session, and what is
    /// kept apart belongs to none.
    #[test]
    fn rows_kept_apart_are_in_no_list_and_no_search() {
        let dir = TempDir::new("account-hidden");
        let (conn, key) = seeded(&dir);
        let of_session = ChatFilter::Session(key.clone());
        let found = |word: &str| support::search_pks(&ReadConn::new(&conn), word).len();
        claim_as(&conn, &key, A, Some(A_LID));
        add_chat(&conn, &key, "15550003333", "alpha");
        assert_eq!((found("alpha"), found("beta")), (1, 0));

        claim_as(&conn, &key, B, Some(B_LID));
        for filter in [&ChatFilter::All, &of_session] {
            assert_eq!(drafts(&conn, filter), [""; 0], "{filter:?}");
        }
        assert_eq!(found("alpha"), 0);

        // The same friend, who writes to both accounts.
        add_chat(&conn, &key, "15550003333", "beta");
        for (me, word, other) in [(B, "beta", "alpha"), (A, "alpha", "beta")] {
            claim_as(&conn, &key, me, None);
            for filter in [&ChatFilter::All, &of_session] {
                assert_eq!(drafts(&conn, filter), [format!("draft {word}")]);
            }
            assert_eq!((found(word), found(other)), (1, 0), "{me}");
        }
        support::fts_integrity_check(&conn);
    }

    /// The second page goes another way through the index than the first.
    #[test]
    fn a_later_page_leaves_out_the_rows_kept_apart_too() {
        let dir = TempDir::new("account-page");
        let (conn, key) = seeded(&dir);
        let other = support::session_key(key.server, "work");
        let w = WriteConn::new(&conn);
        for (session, ts) in [(&other, 30), (&key, 20), (&other, 10)] {
            let friend = support::chat_id(&format!("1555000{ts:04}"));
            chats::upsert(&w, &support::chat(session, &friend, ts)).expect("stores");
        }
        claim_as(&conn, &key, A, None);
        claim_as(&conn, &key, B, None);
        let r = ReadConn::new(&conn);
        let first = chats::page(&r, &ChatFilter::All, None, 1).expect("pages");
        let second = chats::page(&r, &ChatFilter::All, first.next, 1).expect("pages");
        let times = [&first, &second].map(|page| page.items[0].chat.last_ts);
        assert_eq!((times, second.next), ([30, 10], None));
    }

    /// AC2 (R2): `me` names the same account with and without a LID, and by
    /// the LID alone.
    #[test]
    fn the_same_account_keeps_its_rows_however_it_is_named() {
        for (n, names) in [
            [(A, None), (A, None)],
            [(A, None), (A, Some(A_LID))],
            [(A, Some(A_LID)), (A, None)],
            [(A, Some(A_LID)), (A_LID, None)],
            [(A_LID, None), (A, Some(A_LID))],
            [(A_LID, None), (A_LID, None)],
            // The phone number decides.
            [(A, Some(A_LID)), (A, Some(B_LID))],
        ]
        .into_iter()
        .enumerate()
        {
            let dir = TempDir::new("account-same");
            let (conn, key) = seeded(&dir);
            add_chat(&conn, &key, "15550003333", "alpha");
            for (me, lid) in names {
                assert!(!claim_as(&conn, &key, me, lid), "case {n}: {me}");
            }
            let kept = drafts(&conn, &ChatFilter::Session(key));
            assert_eq!(kept, ["draft alpha"], "case {n}");
        }
    }

    /// What is learned about an account counts for the next comparison: the
    /// LID came with the second claim and is all the third one has.
    #[test]
    fn a_lid_that_comes_later_belongs_to_the_account_too() {
        let dir = TempDir::new("account-learns");
        let (conn, key) = seeded(&dir);
        claim_as(&conn, &key, A, None);
        claim_as(&conn, &key, A, Some(A_LID));
        assert!(!claim_as(&conn, &key, A_LID, None));
        assert!(claim_as(&conn, &key, B_LID, None), "another LID");
        assert!(claim_as(&conn, &key, A_LID, None), "and back");
        assert!(claim_as(&conn, &key, B, Some(B_LID)));
        assert!(!claim_as(&conn, &key, B, None), "it has a phone number now");
    }

    /// R2: nothing changes before the new account is certain. A phone number
    /// and a LID can be one person, and only a known pair can tell.
    #[test]
    fn an_account_that_cannot_be_compared_changes_nothing() {
        let dir = TempDir::new("account-unknown");
        let (conn, key) = seeded(&dir);
        let of_session = ChatFilter::Session(key.clone());
        add_chat(&conn, &key, "15550003333", "alpha");
        claim_as(&conn, &key, A, None);
        assert!(!claim_as(&conn, &key, B_LID, None));
        assert_eq!(drafts(&conn, &of_session), ["draft alpha"]);
        assert!(
            claim_as(&conn, &key, B, Some(B_LID)),
            "now it is certain, and the LID wasn't taken for A's"
        );
        assert_eq!(drafts(&conn, &of_session), [""; 0]);

        claim_as(&conn, &key, A, None);
        let w = WriteConn::new(&conn);
        aliases::upsert(&w, &key, &id(A_LID), &id(A)).expect("stores");
        aliases::upsert(&w, &key, &id(B_LID), &id(B)).expect("stores");
        assert!(!claim_as(&conn, &key, A_LID, None), "the pair is known");
        assert_eq!(drafts(&conn, &of_session), ["draft alpha"]);
        assert!(claim_as(&conn, &key, B_LID, None), "so is the other one");
        assert_eq!(drafts(&conn, &of_session), [""; 0]);
    }

    /// Only a person can log in.
    #[test]
    fn an_id_that_is_no_person_is_no_account() {
        let dir = TempDir::new("account-no-person");
        let (conn, key) = seeded(&dir);
        claim_as(&conn, &key, A, None);
        for me in ["1@g.us", "1@newsletter", "status@broadcast"] {
            assert!(!claim_as(&conn, &key, me, None), "{me}");
        }
        assert!(!claim_as(&conn, &key, A, None), "it is still A's");
    }

    /// R2: the session's row is deleted when the server doesn't list it any
    /// more. The next session of that name can belong to somebody else.
    #[test]
    fn the_account_is_remembered_after_the_session_is_deleted() {
        let dir = TempDir::new("account-deleted-session");
        let (conn, key) = seeded(&dir);
        let of_session = ChatFilter::Session(key.clone());
        add_chat(&conn, &key, "15550003333", "alpha");
        claim_as(&conn, &key, A, None);
        assert!(sessions::delete(&WriteConn::new(&conn), &key).expect("deletes"));
        assert!(!claim_as(&conn, &key, A, None));
        assert_eq!(drafts(&conn, &of_session), ["draft alpha"]);
        assert!(claim_as(&conn, &key, B, None));
        assert_eq!(drafts(&conn, &of_session), [""; 0]);
    }

    /// A session of the same name on another server, and another session on
    /// the same one, have accounts of their own.
    #[test]
    fn a_change_reaches_one_session_only() {
        let dir = TempDir::new("account-scope");
        let (conn, key) = seeded(&dir);
        servers::insert(&WriteConn::new(&conn), &support::server(2)).expect("inserts");
        let others = [
            support::session_key(key.server, "work"),
            support::session_key(support::server_id(2), "default"),
        ];
        add_chat(&conn, &key, "15550003333", "alpha");
        claim_as(&conn, &key, A, None);
        for other in &others {
            add_chat(&conn, other, "15550003333", "other");
            claim_as(&conn, other, A, None);
        }
        assert!(claim_as(&conn, &key, B, None));
        for other in others {
            let kept = drafts(&conn, &ChatFilter::Session(other.clone()));
            assert_eq!(kept, ["draft other"], "{other:?}");
            assert!(!claim_as(&conn, &other, A, None));
        }
    }

    #[test]
    fn an_account_on_an_unknown_server_is_a_foreign_key_error() {
        let dir = TempDir::new("account-no-server");
        let conn = support::migrated_conn(&dir);
        let nowhere = support::session_key(support::server_id(9), "default");
        let error =
            claim(&WriteConn::new(&conn), &nowhere, &id(A), None).expect_err("no such server");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }

    /// A stored id that doesn't decode names its place, never the value.
    #[test]
    fn a_damaged_account_is_corrupt_without_its_value() {
        let dir = TempDir::new("account-corrupt");
        let (conn, key) = seeded(&dir);
        claim_as(&conn, &key, A, None);
        conn.execute("UPDATE session_accounts SET pn = '15550001111'", [])
            .expect("damages the row");
        let error = claim(&WriteConn::new(&conn), &key, &id(A), None).expect_err("doesn't decode");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "session_accounts",
                    column: "pn"
                }
            ),
            "{error:?}"
        );
        assert!(!format!("{error} {error:?}").contains("15550001111"));
    }
}
