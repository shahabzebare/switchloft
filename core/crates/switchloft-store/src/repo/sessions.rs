//! The `sessions` table: each server's WAHA sessions, keyed by
//! `(server_id, name)`.

use waha_types::{ChatId, ServerId, SessionKey, SessionStatus};

use crate::{ReadConn, StoreError, WriteConn};

/// A session row.
///
/// **Privacy:** `me_id`, `me_lid` and `me_pushname` identify the account,
/// and `status_data_json` can hold passkey challenge data. Never log this
/// type's `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The server and session name.
    pub key: SessionKey,
    /// The last status WAHA reported.
    pub status: SessionStatus,
    /// `status.data`, as JSON text.
    pub status_data_json: Option<String>,
    /// The account's `@c.us` id.
    pub me_id: Option<ChatId>,
    /// The account's `@lid` id.
    pub me_lid: Option<ChatId>,
    /// The account's display name.
    pub me_pushname: Option<String>,
    /// The session's metadata, as JSON text.
    pub metadata_json: Option<String>,
    /// The session's config, as JSON text.
    pub config_json: Option<String>,
    /// A hash of `config_json`, for read-merge-write checks.
    pub config_hash: Option<String>,
    /// The session's color: an index into the session palette.
    pub color: Option<u8>,
    /// The last activity, in Unix seconds.
    pub last_activity_at: Option<i64>,
}

/// Inserts the session, or replaces every column of the stored one.
///
/// # Errors
///
/// A foreign key violation when the server doesn't exist, or any SQLite
/// error.
pub fn upsert(conn: &WriteConn<'_>, session: &Session) -> Result<(), StoreError> {
    let _ = (conn, session);
    todo!("M1-10: sessions::upsert")
}

/// Deletes the session row. Returns whether one was deleted.
///
/// Cached chats and messages stay: they hang off the server, not the
/// session (an open question on #30 and #35).
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, key: &SessionKey) -> Result<bool, StoreError> {
    let _ = (conn, key);
    todo!("M1-10: sessions::delete")
}

/// The session, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn get(conn: &ReadConn<'_>, key: &SessionKey) -> Result<Option<Session>, StoreError> {
    let _ = (conn, key);
    todo!("M1-10: sessions::get")
}

/// The server's sessions, by name.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn list_by_server(conn: &ReadConn<'_>, server: ServerId) -> Result<Vec<Session>, StoreError> {
    let _ = (conn, server);
    todo!("M1-10: sessions::list_by_server")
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
            me_id: Some(support::chat_id("15550001111")),
            me_lid: Some(ChatId::parse("100000000000001@lid").expect("valid")),
            me_pushname: Some("Me".to_owned()),
            metadata_json: Some(r#"{"team":"sales"}"#.to_owned()),
            config_json: Some(r#"{"webhooks":[]}"#.to_owned()),
            config_hash: Some("abc123".to_owned()),
            color: Some(4),
            last_activity_at: Some(1_767_139_200),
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
            Some(first)
        );

        let second = Session {
            status: SessionStatus::Unknown("NEW_STATUS".to_owned()),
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

    #[test]
    fn session_for_an_unknown_server_is_rejected() {
        let dir = TempDir::new("session-fk");
        let conn = support::migrated_conn(&dir);
        let key = support::session_key(support::server_id(9), "default");
        let error = upsert(&WriteConn::new(&conn), &support::session(key)).expect_err("no server");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }
}
