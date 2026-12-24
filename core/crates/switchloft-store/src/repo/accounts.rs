//! Whose rows are stored under a session's name (spec M1-15b, R2).
//!
//! Chats, messages, aliases, contacts, groups, labels, queued sends and sync
//! positions are stored by server and session name. They outlive the session's
//! row, and a session can be logged in as someone else later, so the name
//! alone doesn't say whose they are. The `session_accounts` table does, also
//! for a session that is gone.
//!
//! [`claim`] says who a session is logged in as. When that is another account
//! than before, every row of the old one moves to a name of its own, and what
//! was kept of the new one moves back. Nothing is deleted.
//!
//! So a query for one session finds only the rows of the account it has now,
//! without knowing about any of this. A query over more than one session must
//! leave out what is kept apart, with `of_a_current_account!`.
//!
//! [`forget`] deletes the rows stored under a session's name, once the server
//! has deleted the session (spec M2-03, R5): the rows kept apart too, and the
//! session's accounts.
//!
//! What was received under one account and is stored later, such as a message
//! that waited in a channel or the answer to a sync, can come after the change.
//! Whoever stores it must check in the same write that the session still has
//! that account.

use rusqlite::Row;
use waha_types::{ChatId, SessionKey};

use crate::repo::{aliases, corrupt};
use crate::{ReadConn, StoreError, WriteConn};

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

/// What the name starts with that the rows of an earlier account are kept
/// under. No session is named like that: WAHA limits the characters of a name
/// (research sessions §1), though it doesn't document which it allows. A
/// server that did it anyway would find only rows that came from itself.
const KEPT_APART: char = '\u{1}';

/// SQL that is true when a row with this `session` column belongs to the
/// account its session has now. Every query over more than one session needs
/// it.
macro_rules! of_a_current_account {
    ($session:literal) => {
        concat!("substr(", $session, ", 1, 1) <> char(1)")
    };
}
pub(crate) use of_a_current_account;

/// The accounts a session has had, the newest first.
const LIST: &str = "SELECT pk, session, pn, lid FROM session_accounts \
     WHERE server_id = ?1 AND name = ?2 ORDER BY pk DESC";

const INSERT: &str = "INSERT INTO session_accounts (server_id, name, session, pn, lid) \
     VALUES (?1, ?2, ?2, ?3, ?4)";

const SET_IDS: &str = "UPDATE session_accounts SET pn = ?2, lid = ?3 WHERE pk = ?1";

/// Says that the session is logged in as `id`, the `@c.us` id of its `me` or,
/// when `me` has no other, the `@lid`. From then on only what belongs to this
/// account is stored under the session's name. Returns whether that is
/// something else than before: the session's chats are other ones now, so
/// whoever shows them has to read them again.
///
/// Call it in the write operation that stores the account, and before anything
/// that came with the account is stored. The first account of a session gets
/// what is there already.
///
/// The ids must come without a device number. Two accounts are compared by
/// their phone numbers. A missing one is looked up in the aliases of the
/// session, and when it isn't there, the LIDs are compared. An account kept
/// apart is compared the same way, with the aliases it took along.
///
/// When the current account can't be compared with `id`, it can still be
/// certain that `id` is another one: an account kept apart is certainly the
/// one of `id`, and certainly not the current one. Otherwise nothing changes.
/// Nothing changes either when `id` isn't a person's.
///
/// It takes longer the more the two accounts have stored, and no other write
/// runs meanwhile. That is rare: somebody has to log in as someone else.
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist,
/// [`StoreError::Corrupt`] when a stored id doesn't decode, or any SQLite
/// error.
pub fn claim(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    lid: Option<&ChatId>,
) -> Result<bool, StoreError> {
    let Some(ids) = Ids::new(id, lid) else {
        return Ok(false);
    };
    let ids = ids.with_phone_id(conn, session)?;
    let known = list(conn, session)?;
    let Some(current) = known.iter().find(|known| known.stored_as == session.name) else {
        insert(conn, session, &ids)?;
        return Ok(false);
    };
    let is_same = current.ids.is_same(&ids);
    if is_same == Some(true) {
        current.learn(conn, ids)?;
        return Ok(false);
    }
    let back = kept_apart(conn, session, &known, current.pk, &ids)?;
    // Without a comparison, only the account kept apart can tell: all that is
    // known of the new one is compared with the current one. Only the first
    // one found is asked. Two kept apart with the new ids happen only when
    // one started with a LID nobody knew, and missing a change is safe.
    let is_certain = is_same == Some(false)
        || back
            .as_ref()
            .is_some_and(|(_, all)| current.ids.is_same(all) == Some(false));
    if !is_certain {
        return Ok(false);
    }
    let apart = format!("{KEPT_APART}{}", current.pk);
    move_rows(conn, session, &session.name, &apart)?;
    match back {
        Some((returning, all)) => {
            move_rows(conn, session, &returning.stored_as, &session.name)?;
            returning.learn(conn, all)?;
        }
        None => insert(conn, session, &ids)?,
    }
    Ok(true)
}

/// The account kept apart that `ids` certainly are, and all of its ids that
/// are known: `ids`, the phone id its aliases know for the LID, and its
/// stored ones. The one whose row was added last, if there are more.
fn kept_apart<'a>(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    known: &'a [Known],
    current: i64,
    ids: &Ids,
) -> Result<Option<(&'a Known, Ids)>, StoreError> {
    for known in known.iter().filter(|known| known.pk != current) {
        let ids = ids.clone().with_phone_id(conn, &known.rows(session))?;
        if known.ids.is_same(&ids) == Some(true) {
            return Ok(Some((known, ids.or(&known.ids))));
        }
    }
    Ok(None)
}

/// The ids of one account. At least one is known.
#[derive(Clone, PartialEq, Eq)]
struct Ids {
    pn: Option<ChatId>,
    lid: Option<ChatId>,
}

impl Ids {
    /// `None` when `id` isn't a person's.
    fn new(id: &ChatId, lid: Option<&ChatId>) -> Option<Self> {
        let is_lid = |id: &&ChatId| matches!(id, ChatId::Lid(_));
        match id {
            ChatId::Contact(_) => Some(Self {
                pn: Some(id.clone()),
                lid: lid.filter(is_lid).cloned(),
            }),
            ChatId::Lid(_) => Some(Self {
                pn: None,
                lid: Some(id.clone()),
            }),
            _ => None,
        }
    }

    /// The ids with the phone number of the LID, when only an alias of the
    /// session has it.
    fn with_phone_id(
        mut self,
        conn: &ReadConn<'_>,
        session: &SessionKey,
    ) -> Result<Self, StoreError> {
        if let (None, Some(lid)) = (&self.pn, &self.lid) {
            let known = aliases::canonical(conn, session, lid)?;
            self.pn = Some(known).filter(|id| matches!(id, ChatId::Contact(_)));
        }
        Ok(self)
    }

    /// Whether these are the ids of one account, or `None` when that can't be
    /// told: one side has only a phone number, and the other only a LID.
    fn is_same(&self, other: &Self) -> Option<bool> {
        let compare =
            |one: &Option<ChatId>, other: &Option<ChatId>| Some(one.as_ref()? == other.as_ref()?);
        compare(&self.pn, &other.pn).or_else(|| compare(&self.lid, &other.lid))
    }

    /// These ids, and those of `other` that these don't have. Both must be
    /// the same account's.
    fn or(self, other: &Self) -> Self {
        Self {
            pn: self.pn.or_else(|| other.pn.clone()),
            lid: self.lid.or_else(|| other.lid.clone()),
        }
    }
}

/// One account a session has had.
struct Known {
    pk: i64,
    /// What the `session` column of its rows holds: the session's name when
    /// the session has it now.
    stored_as: String,
    ids: Ids,
}

impl Known {
    /// The key its rows are stored under, in `session`'s server.
    fn rows(&self, session: &SessionKey) -> SessionKey {
        SessionKey {
            server: session.server,
            name: self.stored_as.clone(),
        }
    }

    /// Stores what is new in `ids`, the same account's.
    fn learn(&self, conn: &WriteConn<'_>, ids: Ids) -> Result<(), StoreError> {
        let ids = ids.or(&self.ids);
        if ids != self.ids {
            let (pn, lid) = (text(&ids.pn), text(&ids.lid));
            conn.inner
                .prepare_cached(SET_IDS)?
                .execute(rusqlite::params![self.pk, pn, lid])?;
        }
        Ok(())
    }
}

fn list(conn: &ReadConn<'_>, session: &SessionKey) -> Result<Vec<Known>, StoreError> {
    type Raw = (i64, String, Option<String>, Option<String>);
    let raw = conn
        .inner
        .prepare_cached(LIST)?
        .query_map(
            rusqlite::params![session.server.to_string(), session.name],
            |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?
        .collect::<Result<Vec<Raw>, _>>()?;
    let decode = |id: Option<String>, column| {
        id.map(|id| ChatId::parse(&id).map_err(|_| corrupt("session_accounts", column)))
            .transpose()
    };
    raw.into_iter()
        .map(|(pk, stored_as, pn, lid)| {
            let mut known = Known {
                pk,
                stored_as,
                ids: Ids {
                    pn: decode(pn, "pn")?,
                    lid: decode(lid, "lid")?,
                },
            };
            let rows = known.rows(session);
            known.ids = known.ids.with_phone_id(conn, &rows)?;
            Ok(known)
        })
        .collect()
}

fn insert(conn: &WriteConn<'_>, session: &SessionKey, ids: &Ids) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(INSERT)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            text(&ids.pn),
            text(&ids.lid)
        ])?;
    Ok(())
}

fn text(id: &Option<ChatId>) -> Option<String> {
    id.as_ref().map(ToString::to_string)
}

/// Deletes everything stored for a session the server has deleted (spec
/// M2-03, R5): its chats, aliases, messages, contacts, groups, labels, queued
/// sends and sync position, and what hangs off them, such as reactions and
/// the search index of the messages. The same goes for each earlier account
/// of the session, kept apart under a name of its own, and then for the
/// accounts themselves in `session_accounts`, with their phone numbers and
/// LIDs. A new session of the same name starts with nothing, whoever logs
/// in. The session's own row and its status history are
/// [`sessions::delete`]'s.
///
/// Call it in the write that deletes the session's row.
///
/// [`sessions::delete`]: crate::repo::sessions::delete
///
/// # Errors
///
/// Any SQLite error.
pub fn forget(conn: &WriteConn<'_>, session: &SessionKey) -> Result<(), StoreError> {
    let server = session.server.to_string();
    for table in TABLES {
        // Not cached: it is rare, and the cache is for what runs often.
        conn.inner
            .execute(&forget_sql(table), [server.as_str(), session.name.as_str()])?;
    }
    conn.inner.execute(
        "DELETE FROM session_accounts WHERE server_id = ?1 AND name = ?2",
        [server.as_str(), session.name.as_str()],
    )?;
    Ok(())
}

/// Deletes the rows of `table` that are stored under the session `?2` of the
/// server `?1`: under its own name, and the names of its accounts, which are
/// kept apart but for the current one's.
fn forget_sql(table: &str) -> String {
    // One `IN` list, not `session = ?2 OR …`: SQLite then searches the
    // session index for each name, rather than the whole server.
    format!(
        "DELETE FROM {table} WHERE server_id = ?1 AND session IN \
         (SELECT ?2 UNION ALL \
          SELECT session FROM session_accounts WHERE server_id = ?1 AND name = ?2)"
    )
}

/// Moves everything stored as `from`, the account's own row included, to `to`,
/// where nothing is. What hangs off a chat, a message, a group or a label goes
/// by its pk, which stays.
fn move_rows(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    from: &str,
    to: &str,
) -> Result<(), StoreError> {
    let server = session.server.to_string();
    for table in TABLES.into_iter().chain(["session_accounts"]) {
        // Not cached: it is rare, and the cache is for what runs often.
        conn.inner.execute(
            &format!("UPDATE {table} SET session = ?3 WHERE server_id = ?1 AND session = ?2"),
            [server.as_str(), from, to],
        )?;
    }
    Ok(())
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
    const C: &str = "15550004444@c.us";
    const C_LID: &str = "100000000000003@lid";

    /// The ids one claim names.
    type Claim = (&'static str, Option<&'static str>);

    /// A LID and the phone id an alias pairs it with.
    type Alias = (&'static str, &'static str);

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

    /// How many accounts the store knows, for any session.
    fn accounts(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM session_accounts", [], |row| {
            row.get(0)
        })
        .expect("counts")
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
        // A session's status history is the session's, whoever is logged in:
        // it goes with the session's row (spec M2-03).
        expected.push("session_status_history");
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

        // Also when it comes with the account's return.
        let work = support::session_key(key.server, "work");
        claim_as(&conn, &work, A, None);
        claim_as(&conn, &work, B, None);
        assert!(claim_as(&conn, &work, A, Some(A_LID)));
        assert!(claim_as(&conn, &work, B_LID, None), "not A's LID");
    }

    /// The stored account can be the one that has only a LID. An alias of its
    /// session then tells its phone number.
    #[test]
    fn an_account_stored_by_its_lid_is_compared_by_its_known_phone_number() {
        let dir = TempDir::new("account-lid-alias");
        let (conn, key) = seeded(&dir);
        add_chat(&conn, &key, "15550003333", "alpha");
        claim_as(&conn, &key, A_LID, None);
        aliases::upsert(&WriteConn::new(&conn), &key, &id(A_LID), &id(A)).expect("stores");
        assert!(claim_as(&conn, &key, B, None));
        assert_eq!(drafts(&conn, &ChatFilter::Session(key.clone())), [""; 0]);
        assert!(claim_as(&conn, &key, A, None), "its aliases went along");
        assert_eq!(drafts(&conn, &ChatFilter::Session(key)), ["draft alpha"]);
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

    /// R2: `me` can name a returning account by its LID alone. The current
    /// account can't be compared with it, but the one kept apart has that
    /// LID, and its phone number isn't the current one's. No alias pairs the
    /// LID with a phone id: B is found by the LID stored for it.
    #[test]
    fn a_lid_alone_brings_back_the_kept_apart_account_that_has_it() {
        let dir = TempDir::new("account-lid-returns");
        let (conn, key) = seeded(&dir);
        let of_session = ChatFilter::Session(key.clone());
        claim_as(&conn, &key, B, Some(B_LID));
        add_chat(&conn, &key, "15550003333", "beta");
        assert!(claim_as(&conn, &key, A, None));
        add_chat(&conn, &key, "15550003333", "alpha");
        let stored = total(&conn);

        assert!(claim_as(&conn, &key, B_LID, None), "B is back");
        assert_eq!(drafts(&conn, &of_session), ["draft beta"]);
        assert!(!claim_as(&conn, &key, B, Some(B_LID)), "and stays B");

        // A was known by its phone id only, and is kept apart as that.
        assert!(claim_as(&conn, &key, A, None), "A is back");
        assert_eq!(drafts(&conn, &of_session), ["draft alpha"]);
        assert_eq!(accounts(&conn), 2, "no account was added");
        assert_eq!(total(&conn), stored, "nothing was lost");
        support::fts_integrity_check(&conn);
    }

    /// An account kept apart under its phone id alone is found by a LID its
    /// own aliases know, whatever the current account is known by.
    #[test]
    fn a_kept_apart_account_is_found_through_its_own_aliases() {
        for a_lid in [None, Some(A_LID)] {
            let dir = TempDir::new("account-apart-alias");
            let (conn, key) = seeded(&dir);
            let of_session = ChatFilter::Session(key.clone());
            claim_as(&conn, &key, B, None);
            aliases::upsert(&WriteConn::new(&conn), &key, &id(B_LID), &id(B)).expect("stores");
            add_chat(&conn, &key, "15550003333", "beta");
            assert!(claim_as(&conn, &key, A, a_lid));
            add_chat(&conn, &key, "15550003333", "alpha");

            assert!(claim_as(&conn, &key, B_LID, None), "{a_lid:?}");
            assert_eq!(drafts(&conn, &of_session), ["draft beta"], "{a_lid:?}");
            assert_eq!(accounts(&conn), 2, "{a_lid:?}: no account was added");
            assert!(claim_as(&conn, &key, A, None), "{a_lid:?}");
            assert_eq!(drafts(&conn, &of_session), ["draft alpha"], "{a_lid:?}");
        }
    }

    /// R2: without a comparison with the current account, nothing moves for
    /// an id that no account kept apart certainly has.
    #[test]
    fn an_id_that_no_kept_apart_account_has_changes_nothing() {
        // B's claim, an alias learned while B is logged in, the claims after
        // it, and the id after A's.
        let cases: [(Claim, Option<Alias>, &[Claim], &str); 4] = [
            // Another LID.
            ((B, Some(B_LID)), None, &[], C_LID),
            // B is kept apart by its phone id alone, and nothing says that
            // the LID is B's.
            ((B, None), None, &[], B_LID),
            // B's own aliases say that the LID is A's.
            ((B, None), Some((A_LID, A)), &[], A_LID),
            // B is kept apart by its LID alone, which may be A's.
            ((B_LID, None), None, &[(C, Some(C_LID))], B_LID),
        ];
        for (n, ((b, b_lid), alias, between, me)) in cases.into_iter().enumerate() {
            let dir = TempDir::new("account-apart-unknown");
            let (conn, key) = seeded(&dir);
            claim_as(&conn, &key, b, b_lid);
            add_chat(&conn, &key, "15550003333", "beta");
            if let Some((lid, pn)) = alias {
                let w = WriteConn::new(&conn);
                aliases::upsert(&w, &key, &id(lid), &id(pn)).expect("stores");
            }
            for &(one, lid) in between {
                assert!(claim_as(&conn, &key, one, lid), "case {n}: {one}");
            }
            assert!(claim_as(&conn, &key, A, None), "case {n}");
            add_chat(&conn, &key, "15550003333", "alpha");

            assert!(!claim_as(&conn, &key, me, None), "case {n}");
            let kept = drafts(&conn, &ChatFilter::Session(key));
            assert_eq!(kept, ["draft alpha"], "case {n}");
            let added = 2 + i64::try_from(between.len()).expect("a few");
            assert_eq!(accounts(&conn), added, "case {n}: no account was added");
        }
    }

    /// R2: the account kept apart that the new ids name must also be certainly
    /// not the current one. An account that started with a LID nobody knew
    /// can be one that is kept apart by its phone id.
    #[test]
    fn a_kept_apart_account_that_may_be_the_current_one_changes_nothing() {
        let dir = TempDir::new("account-maybe-current");
        let (conn, key) = seeded(&dir);
        let of_session = ChatFilter::Session(key.clone());
        claim_as(&conn, &key, A, None);
        assert!(claim_as(&conn, &key, B, Some(B_LID)));
        add_chat(&conn, &key, "15550003333", "beta");
        assert!(claim_as(&conn, &key, A_LID, None), "not B's LID");
        add_chat(&conn, &key, "15550003333", "alpha");

        assert!(!claim_as(&conn, &key, A, None), "the LID may be A's");
        assert_eq!(drafts(&conn, &of_session), ["draft alpha"]);
        assert!(claim_as(&conn, &key, B, None), "but it isn't B's");
        assert_eq!(drafts(&conn, &of_session), ["draft beta"]);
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

    /// Spec M2-03, R5: forgetting a session deletes every row stored under
    /// its name, in each table with a `session` column, and what hangs off
    /// them. The search loses its messages. The rows of an earlier account,
    /// kept apart, go too, and so do the accounts the session had, with
    /// their phone numbers and LIDs. Another session's and another server's
    /// stay.
    #[test]
    fn forgetting_a_session_deletes_its_rows_and_those_kept_apart() {
        const HANGING: [&str; 6] = [
            "reactions",
            "receipts",
            "message_search",
            "group_participants",
            "chat_labels",
            "uncounted_messages",
        ];
        let dir = TempDir::new("account-forget");
        let conn = support::migrated_conn(&dir);
        for n in [1, 2] {
            servers::insert(&WriteConn::new(&conn), &support::server(n)).expect("inserts");
            support::fill_every_child_table(&conn, support::server_id(n));
        }
        let key = support::session_key(support::server_id(1), "default");
        let kept = support::session_key(support::server_id(2), "default");
        claim_as(&conn, &key, A, None);
        let earlier = format!("{KEPT_APART}7");
        conn.execute(
            "INSERT INTO session_accounts (server_id, name, session, pn) VALUES (?1, ?2, ?3, ?4)",
            [
                key.server.to_string(),
                key.name.clone(),
                earlier.clone(),
                B.to_owned(),
            ],
        )
        .expect("an earlier account");
        let apart = support::session_key(key.server, &earlier);
        add_chat(&conn, &apart, "15550003333", "earlier");
        add_chat(&conn, &key, "15550005555", "current");
        let found = |word: &str| support::search_pks(&ReadConn::new(&conn), word).len();
        assert_eq!((found("earlier"), found("current")), (0, 1), "kept apart");
        let count = |table: &str| -> i64 {
            conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("counts")
        };
        let hanging_before: Vec<i64> = HANGING.iter().map(|table| count(table)).collect();

        forget(&WriteConn::new(&conn), &key).expect("forgets");

        for session in [&key, &apart] {
            let left = rows(&conn, session);
            assert!(left.iter().all(|(_, count)| *count == 0), "{left:?}");
        }
        let accounts_of_key: i64 = conn
            .query_row(
                "SELECT count(*) FROM session_accounts WHERE server_id = ?1 AND name = ?2",
                [key.server.to_string(), key.name.clone()],
                |row| row.get(0),
            )
            .expect("counts");
        assert_eq!(accounts_of_key, 0, "no account of the session is left");
        assert_eq!(accounts(&conn), 2, "another session's on each server");
        let other = rows(&conn, &kept);
        assert!(other.iter().all(|(_, count)| *count == 1), "{other:?}");
        let hanging_after: Vec<i64> = HANGING.iter().map(|table| count(table)).collect();
        assert_eq!(
            hanging_after,
            [1, 1, 1, 1, 1, 1],
            "before: {hanging_before:?}: only the other server's"
        );
        assert_eq!(found("current"), 0);
        support::fts_integrity_check(&conn);
    }

    /// Forgetting a session finds its rows in each table through the index
    /// on the session, and reads no other session's: the server can have
    /// many messages.
    #[test]
    fn forgetting_a_session_finds_its_rows_through_an_index() {
        let dir = TempDir::new("account-forget-plans");
        let conn = support::migrated_conn(&dir);
        for table in TABLES {
            let plan = support::query_plan(&conn, &forget_sql(table));
            assert!(plan.contains("session=?"), "{table}: {plan}");
            assert!(!plan.contains(&format!("SCAN {table}")), "{table}: {plan}");
        }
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
