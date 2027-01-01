//! The `sessions` table: each server's WAHA sessions, keyed by
//! `(server_id, name)`.

use std::fmt;

use rusqlite::{OptionalExtension, Row};
use waha_types::{ChatId, ServerId, SessionKey, SessionStatus};

use crate::repo::corrupt;
use crate::{ReadConn, StoreError, WriteConn};

/// The columns every session query reads, in [`RawSession::from_row`]'s
/// order.
macro_rules! session_columns {
    () => {
        "server_id, name, status, status_data_json, me_id, me_lid, me_pushname, metadata_json, \
         config_json, config_hash, color, last_activity_at, status_at, me_jid, assigned_worker, \
         me_restrictions_json"
    };
}

/// On a conflict, only WAHA's columns change: the app-owned `color` keeps
/// its stored value.
const UPSERT: &str = concat!(
    "INSERT INTO sessions (",
    session_columns!(),
    ") VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16) \
     ON CONFLICT (server_id, name) DO UPDATE SET \
     status = excluded.status, status_data_json = excluded.status_data_json, \
     me_id = excluded.me_id, me_lid = excluded.me_lid, me_pushname = excluded.me_pushname, \
     metadata_json = excluded.metadata_json, config_json = excluded.config_json, \
     config_hash = excluded.config_hash, \
     last_activity_at = excluded.last_activity_at, status_at = excluded.status_at, \
     me_jid = excluded.me_jid, assigned_worker = excluded.assigned_worker, \
     me_restrictions_json = excluded.me_restrictions_json"
);

const SET_COLOR: &str = "UPDATE sessions SET color = ?3 WHERE server_id = ?1 AND name = ?2";

/// SQLite gives a new row the highest rowid of the table, and an update keeps
/// the one a row has.
const NEWEST_COLOR: &str =
    "SELECT color FROM sessions WHERE color IS NOT NULL ORDER BY rowid DESC LIMIT 1";

const DELETE: &str = "DELETE FROM sessions WHERE server_id = ?1 AND name = ?2";

const GET: &str = concat!(
    "SELECT ",
    session_columns!(),
    " FROM sessions WHERE server_id = ?1 AND name = ?2"
);

const LIST_BY_SERVER: &str = concat!(
    "SELECT ",
    session_columns!(),
    " FROM sessions WHERE server_id = ?1 ORDER BY name"
);

const KEYS_BY_SERVER: &str = "SELECT name FROM sessions WHERE server_id = ?1 ORDER BY name";

const COUNT_BY_SERVER: &str = "SELECT count(*) FROM sessions WHERE server_id = ?1";

/// A Delete that is stored again keeps one mark, with the newer time.
const MARK_DELETED: &str = "INSERT INTO deleted_sessions (server_id, name, deleted_at) \
     VALUES (?1, ?2, ?3) \
     ON CONFLICT (server_id, name) DO UPDATE SET deleted_at = excluded.deleted_at";

const UNMARK_DELETED: &str = "DELETE FROM deleted_sessions WHERE server_id = ?1 AND name = ?2";

const IS_DELETED: &str = "SELECT 1 FROM deleted_sessions WHERE server_id = ?1 AND name = ?2";

const FORGET_DELETED: &str = "DELETE FROM deleted_sessions";

/// A session row.
///
/// **Privacy:** `me_id`, `me_lid`, `me_jid` and `me_pushname` identify the
/// account: never log this type's `Debug` output at `info` or above. `Debug`
/// prints the JSON columns (`status_data_json`, `metadata_json`,
/// `config_json`) only as their length, because they can hold secrets; never
/// log those fields themselves at any level.
#[derive(Clone, PartialEq, Eq)]
pub struct Session {
    /// The server and session name.
    pub key: SessionKey,
    /// The last status WAHA reported.
    pub status: SessionStatus,
    /// `status.data`, as JSON text. It can hold passkey challenge data:
    /// never log it.
    pub status_data_json: Option<String>,
    /// When WAHA sent the status, by the server's clock, in Unix
    /// **milliseconds**, the unit of an event's `timestamp`. `None` when that
    /// isn't known.
    pub status_at: Option<i64>,
    /// The account's `@c.us` id.
    pub me_id: Option<ChatId>,
    /// The account's `@lid` id.
    pub me_lid: Option<ChatId>,
    /// The account's display name.
    pub me_pushname: Option<String>,
    /// The session's metadata, as JSON text. It is free-form user data:
    /// never log it.
    pub metadata_json: Option<String>,
    /// The session's config, as JSON text. It can hold a proxy password,
    /// webhook HMAC keys and custom headers in clear text: never log it.
    pub config_json: Option<String>,
    /// A hash of `config_json`, for read-merge-write checks.
    pub config_hash: Option<String>,
    /// The session's color: an index into the session palette.
    pub color: Option<u8>,
    /// The last activity, in Unix seconds.
    pub last_activity_at: Option<i64>,
    /// The account's id with its device number, as `me.jid` has it, for
    /// example `123:12@s.whatsapp.net` (spec M2-03, R6).
    pub me_jid: Option<String>,
    /// The WAHA worker that runs the session: `assignedWorker` (spec M2-03,
    /// R6).
    pub assigned_worker: Option<String>,
    /// The restrictions the account's `me` names, `reachoutTimelock` and
    /// `messageCapping`, as JSON text in WAHA's shape: `None` when it names
    /// neither. They are the account's, whatever the status (spec M2-03,
    /// R7).
    pub me_restrictions_json: Option<String>,
}

impl fmt::Debug for Session {
    /// Like a derived `Debug`, but the JSON columns print only their length.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            key,
            status,
            status_data_json,
            status_at,
            me_id,
            me_lid,
            me_pushname,
            metadata_json,
            config_json,
            config_hash,
            color,
            last_activity_at,
            me_jid,
            assigned_worker,
            me_restrictions_json,
        } = self;
        f.debug_struct("Session")
            .field("key", key)
            .field("status", status)
            .field("status_data_json", &JsonLength(status_data_json))
            .field("status_at", status_at)
            .field("me_id", me_id)
            .field("me_lid", me_lid)
            .field("me_pushname", me_pushname)
            .field("metadata_json", &JsonLength(metadata_json))
            .field("config_json", &JsonLength(config_json))
            .field("config_hash", config_hash)
            .field("color", color)
            .field("last_activity_at", last_activity_at)
            .field("me_jid", me_jid)
            .field("assigned_worker", assigned_worker)
            .field("me_restrictions_json", &JsonLength(me_restrictions_json))
            .finish()
    }
}

/// Stands in for a JSON column in `Debug` output: `None`, or
/// `Some(<n bytes>)`.
struct JsonLength<'a>(&'a Option<String>);

impl fmt::Debug for JsonLength<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            None => f.write_str("None"),
            Some(json) => write!(f, "Some(<{} bytes>)", json.len()),
        }
    }
}

/// Inserts the session, or updates WAHA's columns of the stored one.
///
/// The app-owned `color` is written only when the session is new: a resync
/// never changes it. Change it with [`set_color`].
///
/// A session that is stored is not deleted: a mark of a Delete of it goes
/// ([`mark_deleted`]; spec M2-03b, R1).
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist, or any SQLite
/// error.
pub fn upsert(conn: &WriteConn<'_>, session: &Session) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(UNMARK_DELETED)?
        .execute(rusqlite::params![
            session.key.server.to_string(),
            session.key.name
        ])?;
    conn.inner
        .prepare_cached(UPSERT)?
        .execute(rusqlite::params![
            session.key.server.to_string(),
            session.key.name,
            session.status.as_str(),
            session.status_data_json,
            session.me_id.as_ref().map(ToString::to_string),
            session.me_lid.as_ref().map(ToString::to_string),
            session.me_pushname,
            session.metadata_json,
            session.config_json,
            session.config_hash,
            session.color,
            session.last_activity_at,
            session.status_at,
            session.me_jid,
            session.assigned_worker,
            session.me_restrictions_json,
        ])?;
    Ok(())
}

/// Sets the session's color, an index into the session palette, or clears
/// it with `None`.
///
/// # Errors
///
/// [`StoreError::NotFound`] when the session doesn't exist, or any SQLite
/// error.
pub fn set_color(
    conn: &WriteConn<'_>,
    key: &SessionKey,
    color: Option<u8>,
) -> Result<(), StoreError> {
    let changed = conn
        .inner
        .prepare_cached(SET_COLOR)?
        .execute(rusqlite::params![key.server.to_string(), key.name, color])?;
    match changed {
        0 => Err(StoreError::NotFound),
        _ => Ok(()),
    }
}

/// The color of the session that was added last, whatever its server. `None`
/// when no session has a color.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when the stored color doesn't decode, or any
/// SQLite error.
pub fn newest_color(conn: &ReadConn<'_>) -> Result<Option<u8>, StoreError> {
    conn.inner
        .prepare_cached(NEWEST_COLOR)?
        .query_row([], |row| row.get(0))
        .optional()?
        .map(color)
        .transpose()
}

/// Deletes the session row. Returns whether one was deleted.
///
/// Its status history goes with it ([`status_history`]). Cached chats and
/// messages stay: they hang off the server, not the session, and a session
/// that a list leaves out may come back. When the server has deleted the
/// session, [`accounts::forget`] deletes them too (spec M2-03, R5), and
/// [`mark_deleted`] keeps what comes late from storing them again (spec
/// M2-03b).
///
/// [`status_history`]: crate::repo::status_history
/// [`accounts::forget`]: crate::repo::accounts::forget
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, key: &SessionKey) -> Result<bool, StoreError> {
    let deleted = conn
        .inner
        .prepare_cached(DELETE)?
        .execute(rusqlite::params![key.server.to_string(), key.name])?;
    Ok(deleted > 0)
}

/// Marks the session as deleted on its server, at `at_ms` in Unix
/// milliseconds by this computer's clock (spec M2-03b, R1).
///
/// An event that was on its way when the Delete was stored can still come,
/// and would store rows under the session's name again. Whoever stores what
/// an event brings checks [`is_deleted`] in the same write, and stores
/// nothing while the mark is there. It goes when the session is stored again
/// ([`upsert`]), with its server, and when the app starts again
/// ([`forget_deleted_marks`]).
///
/// Call it in the write that deletes the session's row and its rows
/// ([`delete`], [`accounts::forget`]).
///
/// [`accounts::forget`]: crate::repo::accounts::forget
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist, or any SQLite
/// error.
pub fn mark_deleted(conn: &WriteConn<'_>, key: &SessionKey, at_ms: i64) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(MARK_DELETED)?
        .execute(rusqlite::params![key.server.to_string(), key.name, at_ms])?;
    Ok(())
}

/// Forgets every [`mark_deleted`] mark, and says how many there were. The
/// core calls it once when the app starts: no late event of a session deleted
/// in an earlier run can come any more, and a session created again under
/// that name while the app was closed must store its events before the first
/// list (spec M2-03b, R1).
///
/// # Errors
///
/// Any SQLite error.
pub fn forget_deleted_marks(conn: &WriteConn<'_>) -> Result<usize, StoreError> {
    Ok(conn.inner.execute(FORGET_DELETED, [])?)
}

/// Whether the session was deleted on its server, and hasn't been stored
/// again since ([`mark_deleted`]; spec M2-03b). A session that never had a
/// row isn't.
///
/// # Errors
///
/// Any SQLite error.
pub fn is_deleted(conn: &ReadConn<'_>, key: &SessionKey) -> Result<bool, StoreError> {
    let found = conn
        .inner
        .prepare_cached(IS_DELETED)?
        .query_row(rusqlite::params![key.server.to_string(), key.name], |_| {
            Ok(())
        })
        .optional()?;
    Ok(found.is_some())
}

/// The session, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn get(conn: &ReadConn<'_>, key: &SessionKey) -> Result<Option<Session>, StoreError> {
    conn.inner
        .prepare_cached(GET)?
        .query_row(
            rusqlite::params![key.server.to_string(), key.name],
            RawSession::from_row,
        )
        .optional()?
        .map(RawSession::decode)
        .transpose()
}

/// The server's sessions, by name.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn list_by_server(conn: &ReadConn<'_>, server: ServerId) -> Result<Vec<Session>, StoreError> {
    let raw = conn
        .inner
        .prepare_cached(LIST_BY_SERVER)?
        .query_map([server.to_string()], RawSession::from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawSession::decode).collect()
}

/// Every session's key.
const KEYS: &str = "SELECT server_id, name FROM sessions ORDER BY server_id, name";

/// Every stored session's key, by server and name. A row whose server id
/// doesn't decode is left out.
///
/// # Errors
///
/// Any SQLite error.
pub fn keys(conn: &ReadConn<'_>) -> Result<Vec<SessionKey>, StoreError> {
    let rows = conn
        .inner
        .prepare_cached(KEYS)?
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(server, name)| {
            Some(SessionKey {
                server: server.parse().ok()?,
                name,
            })
        })
        .collect())
}

/// The sessions whose account has a name, of `sessions` (every one when
/// empty), with the name.
const NAMED_ACCOUNTS: &str = "SELECT server_id, name, me_pushname FROM sessions \
     WHERE me_pushname IS NOT NULL AND me_pushname <> '' \
     AND (?1 IS NULL OR (server_id, name) IN \
     (SELECT s.value ->> 0, s.value ->> 1 FROM json_each(?1) AS s))";

/// The accounts with a name, of `sessions` (every session's when empty):
/// each session and its account's name, in no order. For a search by
/// sender, which finds the account's own messages by its name (spec M3-21,
/// review H1). A row whose key doesn't decode is left out.
///
/// # Errors
///
/// Any SQLite error.
pub fn named_accounts(
    conn: &ReadConn<'_>,
    sessions: &[SessionKey],
) -> Result<Vec<(SessionKey, String)>, StoreError> {
    let pairs = (!sessions.is_empty()).then(|| {
        let pairs: Vec<[String; 2]> = sessions
            .iter()
            .map(|key| [key.server.to_string(), key.name.clone()])
            .collect();
        serde_json::Value::from(pairs).to_string()
    });
    let rows = conn
        .inner
        .prepare_cached(NAMED_ACCOUNTS)?
        .query_map([pairs], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|(server, name, pushname)| {
            let key = SessionKey {
                server: server.parse().ok()?,
                name,
            };
            Some((key, pushname))
        })
        .collect())
}

/// The keys of the server's sessions, by name.
///
/// It reads nothing else of a row, so one that doesn't decode is there too. Use
/// it to say what goes when the server is deleted.
///
/// # Errors
///
/// Any SQLite error.
pub fn keys_by_server(
    conn: &ReadConn<'_>,
    server: ServerId,
) -> Result<Vec<SessionKey>, StoreError> {
    let names = conn
        .inner
        .prepare_cached(KEYS_BY_SERVER)?
        .query_map([server.to_string()], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names
        .into_iter()
        .map(|name| SessionKey { server, name })
        .collect())
}

/// How many sessions the server has.
///
/// # Errors
///
/// Any SQLite error.
pub fn count_by_server(conn: &ReadConn<'_>, server: ServerId) -> Result<u32, StoreError> {
    Ok(conn
        .inner
        .prepare_cached(COUNT_BY_SERVER)?
        .query_row([server.to_string()], |row| row.get(0))?)
}

/// A stored color.
fn color(stored: i64) -> Result<u8, StoreError> {
    u8::try_from(stored).map_err(|_| corrupt("sessions", "color"))
}

/// A session row as SQLite returns it, before decoding.
struct RawSession {
    server_id: String,
    name: String,
    status: String,
    status_data_json: Option<String>,
    me_id: Option<String>,
    me_lid: Option<String>,
    me_pushname: Option<String>,
    metadata_json: Option<String>,
    config_json: Option<String>,
    config_hash: Option<String>,
    color: Option<i64>,
    last_activity_at: Option<i64>,
    status_at: Option<i64>,
    me_jid: Option<String>,
    assigned_worker: Option<String>,
    me_restrictions_json: Option<String>,
}

impl RawSession {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            server_id: row.get(0)?,
            name: row.get(1)?,
            status: row.get(2)?,
            status_data_json: row.get(3)?,
            me_id: row.get(4)?,
            me_lid: row.get(5)?,
            me_pushname: row.get(6)?,
            metadata_json: row.get(7)?,
            config_json: row.get(8)?,
            config_hash: row.get(9)?,
            color: row.get(10)?,
            last_activity_at: row.get(11)?,
            status_at: row.get(12)?,
            me_jid: row.get(13)?,
            assigned_worker: row.get(14)?,
            me_restrictions_json: row.get(15)?,
        })
    }

    fn decode(self) -> Result<Session, StoreError> {
        let chat = |id: Option<String>, column| {
            id.map(|id| ChatId::parse(&id).map_err(|_| corrupt("sessions", column)))
                .transpose()
        };
        Ok(Session {
            key: SessionKey {
                server: self
                    .server_id
                    .parse()
                    .map_err(|_| corrupt("sessions", "server_id"))?,
                name: self.name,
            },
            status: SessionStatus::from_wire(&self.status),
            status_data_json: self.status_data_json,
            status_at: self.status_at,
            me_id: chat(self.me_id, "me_id")?,
            me_lid: chat(self.me_lid, "me_lid")?,
            me_pushname: self.me_pushname,
            metadata_json: self.metadata_json,
            config_json: self.config_json,
            config_hash: self.config_hash,
            color: self.color.map(color).transpose()?,
            last_activity_at: self.last_activity_at,
            me_jid: self.me_jid,
            assigned_worker: self.assigned_worker,
            me_restrictions_json: self.me_restrictions_json,
        })
    }
}

#[cfg(test)]
mod tests {
    use rusqlite::ErrorCode;

    use super::*;
    use crate::repo::{chats, messages, servers};
    use crate::test_support::{self as support, TempDir};

    fn full_session(key: SessionKey) -> Session {
        Session {
            key,
            status: SessionStatus::Working,
            status_data_json: Some(r#"{"qr":null}"#.to_owned()),
            status_at: Some(1_767_225_647_123),
            me_id: Some(support::chat_id("15550001111")),
            me_lid: Some(ChatId::parse("100000000000001@lid").expect("valid")),
            me_pushname: Some("Me".to_owned()),
            metadata_json: Some(r#"{"team":"sales"}"#.to_owned()),
            config_json: Some(r#"{"webhooks":[]}"#.to_owned()),
            config_hash: Some("abc123".to_owned()),
            color: Some(4),
            last_activity_at: Some(1_767_139_200),
            me_jid: Some("15550001111:12@s.whatsapp.net".to_owned()),
            assigned_worker: Some("worker-1".to_owned()),
            me_restrictions_json: Some(
                r#"{"reachoutTimelock":{"enforcementType":"DEFAULT","isActive":true}}"#.to_owned(),
            ),
        }
    }

    #[test]
    fn session_upsert_inserts_then_replaces() {
        let dir = TempDir::new("session-upsert");
        let conn = support::migrated_conn(&dir);
        let server = support::server(1);
        servers::insert(&WriteConn::new(&conn), &server).expect("inserts");
        let key = support::session_key(server.id, "default");

        let first = full_session(key.clone());
        upsert(&WriteConn::new(&conn), &first).expect("inserts");
        assert_eq!(
            get(&ReadConn::new(&conn), &key).expect("reads"),
            Some(first.clone())
        );

        // Every WAHA column is replaced; the color stays (it is app-owned).
        let second = Session {
            status: SessionStatus::Unknown("NEW_STATUS".to_owned()),
            color: first.color,
            ..support::session(key.clone())
        };
        upsert(&WriteConn::new(&conn), &second).expect("replaces");
        assert_eq!(
            get(&ReadConn::new(&conn), &key).expect("reads"),
            Some(second)
        );
        assert_eq!(
            list_by_server(&ReadConn::new(&conn), server.id)
                .expect("lists")
                .len(),
            1,
            "(server_id, name) is the key"
        );
    }

    /// A resync upserts WAHA's view of the session, which has no color. The
    /// color the app assigned when the session was new (M1-15 R11) stays.
    #[test]
    fn session_upsert_keeps_its_color() {
        let dir = TempDir::new("session-color");
        let conn = support::migrated_conn(&dir);
        let server = support::server(1);
        servers::insert(&WriteConn::new(&conn), &server).expect("inserts");
        let key = support::session_key(server.id, "default");
        let first = full_session(key.clone());
        upsert(&WriteConn::new(&conn), &first).expect("inserts");

        for color in [None, Some(1)] {
            let resynced = Session {
                status: SessionStatus::Stopped,
                color,
                ..first.clone()
            };
            upsert(&WriteConn::new(&conn), &resynced).expect("updates");
            assert_eq!(
                get(&ReadConn::new(&conn), &key).expect("reads"),
                Some(Session {
                    color: first.color,
                    ..resynced
                }),
                "resynced with color {color:?}"
            );
        }
    }

    /// `set_color` changes one session's color, and only that; a session
    /// that doesn't exist gives `NotFound`.
    #[test]
    fn session_set_color_changes_only_the_color() {
        let dir = TempDir::new("session-set-color");
        let conn = support::migrated_conn(&dir);
        let server = support::server(1);
        servers::insert(&WriteConn::new(&conn), &server).expect("inserts");
        let key = support::session_key(server.id, "default");
        let other = support::session_key(server.id, "work");
        let first = full_session(key.clone());
        upsert(&WriteConn::new(&conn), &first).expect("inserts");
        upsert(&WriteConn::new(&conn), &full_session(other.clone())).expect("inserts");

        let w = WriteConn::new(&conn);
        set_color(&w, &key, Some(2)).expect("sets");
        assert_eq!(
            get(&ReadConn::new(&conn), &key).expect("reads"),
            Some(Session {
                color: Some(2),
                ..first.clone()
            })
        );
        set_color(&w, &key, None).expect("clears");
        assert_eq!(
            get(&ReadConn::new(&conn), &key).expect("reads"),
            Some(Session {
                color: None,
                ..first
            })
        );
        assert_eq!(
            get(&ReadConn::new(&conn), &other)
                .expect("reads")
                .and_then(|s| s.color),
            Some(4),
            "the other session keeps its color"
        );
        let missing = support::session_key(server.id, "missing");
        assert!(matches!(
            set_color(&w, &missing, Some(1)),
            Err(StoreError::NotFound)
        ));
    }

    /// M1-15 R11: the next color goes on from the session that was added
    /// last, not from the one that changed last or sorts last by name.
    #[test]
    fn the_newest_color_is_the_one_of_the_session_added_last() {
        let dir = TempDir::new("session-newest-color");
        let conn = support::migrated_conn(&dir);
        let newest = || newest_color(&ReadConn::new(&conn)).expect("reads");
        assert_eq!(newest(), None, "no session yet");
        let w = WriteConn::new(&conn);
        for n in [1, 2] {
            servers::insert(&w, &support::server(n)).expect("inserts");
        }
        let add = |server: u8, name: &str, color: Option<u8>| {
            let key = support::session_key(support::server_id(server), name);
            let session = Session {
                color,
                ..support::session(key)
            };
            upsert(&w, &session).expect("upserts");
        };
        add(1, "work", Some(4));
        assert_eq!(newest(), Some(4));
        add(2, "default", Some(5));
        assert_eq!(newest(), Some(5), "another server's");
        add(1, "work", Some(4));
        assert_eq!(newest(), Some(5), "an update adds nothing");
        add(1, "zeta", None);
        assert_eq!(newest(), Some(5), "one without a color doesn't count");
        let key = support::session_key(support::server_id(2), "default");
        delete(&w, &key).expect("deletes");
        assert_eq!(newest(), Some(4), "its color is free again");
    }

    /// `Debug` never prints the JSON columns: the config can hold a proxy
    /// password and webhook HMAC keys (research engines-config-infra.md,
    /// gotcha 14), and status data can hold a passkey challenge.
    #[test]
    fn session_debug_hides_config_metadata_and_status_data() {
        let key = support::session_key(support::server_id(1), "default");
        let session = Session {
            status_data_json: Some(r#"{"challenge":"PASSKEY-SECRET"}"#.to_owned()),
            metadata_json: Some(r#"{"crm":"META-SECRET"}"#.to_owned()),
            config_json: Some(
                r#"{"proxy":{"server":"proxy:3128","password":"PROXY-SECRET"},"webhooks":[{"hmac":{"key":"HMAC-SECRET"},"customHeaders":[{"name":"x","value":"HEADER-SECRET"}]}]}"#
                    .to_owned(),
            ),
            ..full_session(key)
        };
        for debug in [format!("{session:?}"), format!("{session:#?}")] {
            for secret in [
                "PASSKEY-SECRET",
                "META-SECRET",
                "PROXY-SECRET",
                "HMAC-SECRET",
                "HEADER-SECRET",
            ] {
                assert!(!debug.contains(secret), "{secret} in {debug}");
            }
        }
        let debug = format!("{session:?}");
        let config_len = session.config_json.as_ref().map_or(0, String::len);
        assert!(
            debug.contains(&format!("config_json: Some(<{config_len} bytes>)")),
            "{debug}"
        );
        assert!(debug.contains("config_hash: Some(\"abc123\")"), "{debug}");
        let empty = Session {
            config_json: None,
            ..session
        };
        assert!(format!("{empty:?}").contains("config_json: None"));
    }

    #[test]
    fn session_get_unknown_is_none() {
        let dir = TempDir::new("session-unknown");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = support::session_key(key.server, "other");
        assert_eq!(get(&ReadConn::new(&conn), &other).expect("reads"), None);
    }

    #[test]
    fn session_delete_removes_only_that_session() {
        let dir = TempDir::new("session-delete");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = support::session_key(key.server, "work");
        upsert(&WriteConn::new(&conn), &support::session(other.clone())).expect("inserts");

        assert!(delete(&WriteConn::new(&conn), &key).expect("deletes"));
        assert!(!delete(&WriteConn::new(&conn), &key).expect("deletes nothing"));
        assert_eq!(get(&ReadConn::new(&conn), &key).expect("reads"), None);
        assert!(get(&ReadConn::new(&conn), &other).expect("reads").is_some());
    }

    /// Pins the open question on #30 and #35: deleting a session row keeps
    /// its cached chats and messages, which hang off the server.
    #[test]
    fn session_delete_keeps_its_cached_chats_and_messages() {
        let dir = TempDir::new("session-delete-cache");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        chats::upsert(&WriteConn::new(&conn), &support::chat(&key, &chat, 10)).expect("inserts");
        let message = support::message(&key, &chat, "AAAA", 10);
        messages::upsert(&WriteConn::new(&conn), &message).expect("inserts");

        assert!(delete(&WriteConn::new(&conn), &key).expect("deletes"));
        assert!(
            chats::get(&ReadConn::new(&conn), &key, &chat)
                .expect("reads")
                .is_some()
        );
        assert!(
            messages::get(&ReadConn::new(&conn), &key, &message.id)
                .expect("reads")
                .is_some()
        );
    }

    #[test]
    fn sessions_list_by_server_is_scoped_and_sorted() {
        let dir = TempDir::new("session-list");
        let conn = support::migrated_conn(&dir);
        let one = support::server(1);
        let two = support::server(2);
        for server in [&one, &two] {
            servers::insert(&WriteConn::new(&conn), server).expect("inserts");
        }
        for name in ["work", "default", "zeta"] {
            upsert(
                &WriteConn::new(&conn),
                &support::session(support::session_key(one.id, name)),
            )
            .expect("inserts");
        }
        upsert(
            &WriteConn::new(&conn),
            &support::session(support::session_key(two.id, "alpha")),
        )
        .expect("inserts");

        let names: Vec<String> = list_by_server(&ReadConn::new(&conn), one.id)
            .expect("lists")
            .into_iter()
            .map(|s| s.key.name)
            .collect();
        assert_eq!(names, ["default", "work", "zeta"]);
        assert_eq!(
            list_by_server(&ReadConn::new(&conn), support::server_id(3)).expect("lists"),
            []
        );
    }

    /// M1-15 R9: a server can be deleted whatever its session rows hold, and
    /// each of them is named then.
    #[test]
    fn session_keys_by_server_include_a_row_that_does_not_decode() {
        let dir = TempDir::new("session-keys");
        let conn = support::migrated_conn(&dir);
        let w = WriteConn::new(&conn);
        for (n, names) in [(1, &["work", "default"][..]), (2, &["alpha"])] {
            servers::insert(&w, &support::server(n)).expect("inserts");
            for name in names {
                let key = support::session_key(support::server_id(n), name);
                upsert(&w, &support::session(key)).expect("inserts");
            }
        }
        conn.execute(
            "UPDATE sessions SET me_id = 'nobody' WHERE name = 'work'",
            [],
        )
        .expect("updates");

        let r = ReadConn::new(&conn);
        let one = support::server_id(1);
        let error = list_by_server(&r, one).expect_err("the row doesn't decode");
        assert!(matches!(error, StoreError::Corrupt { .. }), "{error:?}");
        assert_eq!(
            keys_by_server(&r, one).expect("reads"),
            ["default", "work"].map(|name| support::session_key(one, name))
        );
        assert_eq!(
            keys_by_server(&r, support::server_id(3)).expect("reads"),
            []
        );
    }

    /// Spec M1-16, `ServerDto.session_count`.
    #[test]
    fn session_count_is_per_server() {
        let dir = TempDir::new("session-count");
        let conn = support::migrated_conn(&dir);
        let w = WriteConn::new(&conn);
        for (n, names) in [(1, &["work", "default"][..]), (2, &["alpha"]), (3, &[])] {
            servers::insert(&w, &support::server(n)).expect("inserts");
            for name in names {
                let key = support::session_key(support::server_id(n), name);
                upsert(&w, &support::session(key)).expect("inserts");
            }
        }
        let r = ReadConn::new(&conn);
        let count = |n| count_by_server(&r, support::server_id(n)).expect("counts");
        assert_eq!([1, 2, 3, 4].map(count), [2, 1, 0, 0]);
    }

    #[test]
    fn session_for_an_unknown_server_is_rejected() {
        let dir = TempDir::new("session-fk");
        let conn = support::migrated_conn(&dir);
        let key = support::session_key(support::server_id(9), "default");
        let error = upsert(&WriteConn::new(&conn), &support::session(key)).expect_err("no server");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }

    /// When the Delete's answer is stored, in Unix milliseconds.
    const DELETED_AT: i64 = 1_767_225_647_123;

    /// Spec M2-03b, R4: the mark of a deleted session is that session's
    /// alone. Another name on the server, and the same name on another
    /// server, aren't deleted.
    #[test]
    fn a_deleted_mark_is_per_server_and_name() {
        let dir = TempDir::new("session-deleted-key");
        let conn = support::migrated_conn(&dir);
        let w = WriteConn::new(&conn);
        for n in [1, 2] {
            servers::insert(&w, &support::server(n)).expect("inserts");
        }
        let gone = support::session_key(support::server_id(1), "default");
        mark_deleted(&w, &gone, DELETED_AT).expect("marks");

        let r = ReadConn::new(&conn);
        let is = |n, name| {
            let key = support::session_key(support::server_id(n), name);
            is_deleted(&r, &key).expect("reads")
        };
        assert!(is(1, "default"));
        assert!(!is(1, "work"), "another session of the server");
        assert!(!is(2, "default"), "the same name on another server");
    }

    /// Spec M2-03b, R1: a session that is stored again under the name, as
    /// when a status or a list brings it back, is no longer deleted. A
    /// Delete that is stored twice is one mark.
    #[test]
    fn storing_the_session_again_clears_its_deleted_mark() {
        let dir = TempDir::new("session-deleted-back");
        let conn = support::migrated_conn(&dir);
        let w = WriteConn::new(&conn);
        servers::insert(&w, &support::server(1)).expect("inserts");
        let key = support::session_key(support::server_id(1), "default");
        mark_deleted(&w, &key, DELETED_AT).expect("marks");
        mark_deleted(&w, &key, DELETED_AT + 1).expect("marks again");
        assert!(is_deleted(&ReadConn::new(&conn), &key).expect("reads"));

        upsert(&w, &support::session(key.clone())).expect("stores it again");
        assert!(!is_deleted(&ReadConn::new(&conn), &key).expect("reads"));
    }

    /// Spec M2-03b, R4: removing the server removes the marks of its
    /// sessions with it.
    #[test]
    fn a_removed_server_takes_its_deleted_marks_along() {
        let dir = TempDir::new("session-deleted-server");
        let conn = support::migrated_conn(&dir);
        let w = WriteConn::new(&conn);
        servers::insert(&w, &support::server(1)).expect("inserts");
        let key = support::session_key(support::server_id(1), "default");
        mark_deleted(&w, &key, DELETED_AT).expect("marks");
        assert!(is_deleted(&ReadConn::new(&conn), &key).expect("reads"));

        assert!(servers::delete(&w, key.server).expect("deletes"));
        // The id is a ULID and never comes back. It does here, to see that
        // nothing of the old server's is left.
        servers::insert(&w, &support::server(1)).expect("inserts again");
        assert!(!is_deleted(&ReadConn::new(&conn), &key).expect("reads"));
    }

    /// Spec M2-03b, R1: the core forgets every mark when the app starts, of
    /// every session on every server, and says how many there were.
    #[test]
    fn forgetting_the_deleted_marks_forgets_all_of_them() {
        let dir = TempDir::new("session-deleted-forget");
        let conn = support::migrated_conn(&dir);
        let w = WriteConn::new(&conn);
        servers::insert(&w, &support::server(1)).expect("inserts");
        servers::insert(&w, &support::server(2)).expect("inserts");
        let keys = [
            support::session_key(support::server_id(1), "default"),
            support::session_key(support::server_id(1), "work"),
            support::session_key(support::server_id(2), "default"),
        ];
        for key in &keys {
            mark_deleted(&w, key, DELETED_AT).expect("marks");
        }

        assert_eq!(forget_deleted_marks(&w).expect("forgets"), 3);
        let r = ReadConn::new(&conn);
        for key in &keys {
            assert!(!is_deleted(&r, key).expect("reads"), "{}", key.name);
        }
        assert_eq!(forget_deleted_marks(&w).expect("forgets"), 0);
    }

    /// Spec M3-21, review H1: the accounts with a name, of the sessions
    /// asked for, every session's without any.
    #[test]
    fn named_accounts_are_the_sessions_whose_account_has_a_name() {
        let dir = TempDir::new("sessions-named-accounts");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let write = WriteConn::new(&conn);
        let named = support::session_key(support::server_id(1), "named");
        let session = Session {
            me_pushname: Some("Sam".to_owned()),
            ..support::session(named.clone())
        };
        upsert(&write, &session).expect("stores");
        let read = ReadConn::new(&conn);
        assert_eq!(
            named_accounts(&read, &[]).expect("reads"),
            [(named.clone(), "Sam".to_owned())]
        );
        assert_eq!(named_accounts(&read, &[key]).expect("reads"), []);
    }

    /// Spec M3-21, review 2 H1: every session's key, for a search over all.
    #[test]
    fn keys_are_every_sessions_key() {
        let dir = TempDir::new("sessions-keys");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let work = support::session_key(support::server_id(1), "work");
        upsert(&WriteConn::new(&conn), &support::session(work.clone())).expect("stores");
        assert_eq!(keys(&ReadConn::new(&conn)).expect("reads"), [key, work]);
    }
}
