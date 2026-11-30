//! The `servers` table: the WAHA servers the user added.
//!
//! Deleting a server cascades to everything cached for it (spec R4), except
//! `media`, which is shared and evicted by the media cache.

use waha_types::{Engine, ServerId, Tier, WahaVersion};

use crate::{ReadConn, StoreError, WriteConn};

/// A server row. It never holds the API key: `key_ref` names its keychain
/// entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    /// The local id.
    pub id: ServerId,
    /// The name the user gave it.
    pub name: String,
    /// The base URL, as the user entered it.
    pub base_url: String,
    /// The engine, `Unknown` until the server reports it.
    pub engine: Engine,
    /// The WAHA version, once known.
    pub version: Option<WahaVersion>,
    /// The tier, `Unknown` until the server reports it.
    pub tier: Tier,
    /// The worker id the server reports.
    pub worker_id: Option<String>,
    /// The keychain entry that holds the API key. Never the key itself.
    pub key_ref: Option<String>,
    /// The key's scope, encoded by the servers module (M1-14).
    pub key_scope: Option<String>,
    /// The TLS mode, encoded by the servers module (M1-14).
    pub tls_mode: Option<String>,
    /// The SSH tunnel profile, if any.
    pub ssh_profile_id: Option<String>,
    /// When the app last reached the server, in Unix seconds.
    pub last_seen_at: Option<i64>,
}

/// Inserts a new server.
///
/// # Errors
///
/// A constraint violation when the id exists, or any SQLite error.
pub fn insert(conn: &WriteConn<'_>, server: &Server) -> Result<(), StoreError> {
    let _ = (conn, server);
    todo!("M1-10: servers::insert")
}

/// Replaces every column of an existing server.
///
/// # Errors
///
/// [`StoreError::NotFound`] when no server has the id.
pub fn update(conn: &WriteConn<'_>, server: &Server) -> Result<(), StoreError> {
    let _ = (conn, server);
    todo!("M1-10: servers::update")
}

/// Deletes a server and, through the cascade, everything cached for it.
/// Returns whether a server was deleted.
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, id: ServerId) -> Result<bool, StoreError> {
    let _ = (conn, id);
    todo!("M1-10: servers::delete")
}

/// The server with the id, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn get(conn: &ReadConn<'_>, id: ServerId) -> Result<Option<Server>, StoreError> {
    let _ = (conn, id);
    todo!("M1-10: servers::get")
}

/// Every server, oldest first (ULID order).
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn list(conn: &ReadConn<'_>) -> Result<Vec<Server>, StoreError> {
    let _ = conn;
    todo!("M1-10: servers::list")
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, ErrorCode};

    use super::*;
    use crate::test_support::{self as support, TempDir};

    fn count(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("counts")
    }

    fn full_server() -> Server {
        Server {
            id: support::server_id(7),
            name: "Office".to_owned(),
            base_url: "https://waha.example.com/sub".to_owned(),
            engine: Engine::Gows,
            version: Some(WahaVersion::parse("2026.10.1").expect("valid")),
            tier: Tier::Plus,
            worker_id: Some("worker-1".to_owned()),
            key_ref: Some("switchloft:server:7".to_owned()),
            key_scope: Some("admin".to_owned()),
            tls_mode: Some("system".to_owned()),
            ssh_profile_id: Some("ssh-1".to_owned()),
            last_seen_at: Some(1_767_139_200),
        }
    }

    #[test]
    fn server_insert_then_get_round_trips_every_column() {
        let dir = TempDir::new("server-round-trip");
        let conn = support::migrated_conn(&dir);
        let server = full_server();
        insert(&WriteConn::new(&conn), &server).expect("inserts");
        let read = get(&ReadConn::new(&conn), server.id).expect("reads");
        assert_eq!(read, Some(server.clone()));
        let stored_version = read.and_then(|s| s.version).map(|v| v.as_str().to_owned());
        assert_eq!(stored_version.as_deref(), Some("2026.10.1"));

        let bare = support::server(8);
        insert(&WriteConn::new(&conn), &bare).expect("inserts");
        assert_eq!(
            get(&ReadConn::new(&conn), bare.id).expect("reads"),
            Some(bare)
        );
        assert_eq!(
            get(&ReadConn::new(&conn), support::server_id(9)).expect("reads"),
            None
        );
    }

    #[test]
    fn server_insert_with_an_existing_id_fails() {
        let dir = TempDir::new("server-duplicate");
        let conn = support::migrated_conn(&dir);
        let server = support::server(1);
        insert(&WriteConn::new(&conn), &server).expect("inserts");
        let error = insert(&WriteConn::new(&conn), &server).expect_err("the id exists");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
    }

    #[test]
    fn server_update_replaces_the_row_and_unknown_id_is_not_found() {
        let dir = TempDir::new("server-update");
        let conn = support::migrated_conn(&dir);
        let mut server = support::server(1);
        insert(&WriteConn::new(&conn), &server).expect("inserts");
        let other = support::server(2);
        insert(&WriteConn::new(&conn), &other).expect("inserts");

        let full = full_server();
        server = Server {
            id: server.id,
            ..full
        };
        update(&WriteConn::new(&conn), &server).expect("updates");
        assert_eq!(
            get(&ReadConn::new(&conn), server.id).expect("reads"),
            Some(server)
        );
        assert_eq!(
            get(&ReadConn::new(&conn), other.id).expect("reads"),
            Some(other)
        );

        let missing = support::server(3);
        let error = update(&WriteConn::new(&conn), &missing).expect_err("no such server");
        assert!(matches!(error, StoreError::NotFound), "{error:?}");
        assert_eq!(count(&conn, "servers"), 2);
    }

    #[test]
    fn server_delete_reports_whether_a_row_existed() {
        let dir = TempDir::new("server-delete");
        let conn = support::migrated_conn(&dir);
        let server = support::server(1);
        insert(&WriteConn::new(&conn), &server).expect("inserts");
        assert!(delete(&WriteConn::new(&conn), server.id).expect("deletes"));
        assert!(!delete(&WriteConn::new(&conn), server.id).expect("deletes nothing"));
        assert_eq!(get(&ReadConn::new(&conn), server.id).expect("reads"), None);
    }

    #[test]
    fn server_list_returns_every_server_in_id_order() {
        let dir = TempDir::new("server-list");
        let conn = support::migrated_conn(&dir);
        assert_eq!(list(&ReadConn::new(&conn)).expect("lists"), []);
        let servers = [support::server(3), support::server(1), support::server(2)];
        for server in &servers {
            insert(&WriteConn::new(&conn), server).expect("inserts");
        }
        let ids: Vec<ServerId> = list(&ReadConn::new(&conn))
            .expect("lists")
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            ids,
            [
                support::server_id(1),
                support::server_id(2),
                support::server_id(3)
            ]
        );
    }

    /// R4: a raw row in every child table, then the server delete leaves
    /// none of them. Another server's rows, media and settings stay.
    #[test]
    fn deleting_a_server_cascades_to_every_child_table() {
        const CHILD_TABLES: [&str; 13] = [
            "sessions",
            "chats",
            "chat_aliases",
            "messages",
            "reactions",
            "receipts",
            "contacts",
            "groups",
            "group_participants",
            "labels",
            "chat_labels",
            "outbox",
            "sync_state",
        ];
        let dir = TempDir::new("server-cascade");
        let conn = support::migrated_conn(&dir);
        let doomed = support::server(1);
        let kept = support::server(2);
        for server in [&doomed, &kept] {
            insert(&WriteConn::new(&conn), server).expect("inserts");
            support::fill_every_child_table(&conn, server.id);
        }
        conn.execute_batch(
            "INSERT INTO media (hash, mime) VALUES ('h1', 'image/jpeg');
             INSERT INTO settings (key, value_json) VALUES ('appearance.theme', '\"dark\"');",
        )
        .expect("adds shared rows");
        for table in CHILD_TABLES {
            assert_eq!(count(&conn, table), 2, "{table} has a row per server");
        }

        assert!(delete(&WriteConn::new(&conn), doomed.id).expect("deletes"));
        for table in CHILD_TABLES {
            assert_eq!(
                count(&conn, table),
                1,
                "only the kept server's {table} row is left"
            );
        }
        assert_eq!(
            count(&conn, "media"),
            1,
            "media is shared: the media cache evicts it"
        );
        assert_eq!(count(&conn, "settings"), 1);
        assert_eq!(
            get(&ReadConn::new(&conn), kept.id).expect("reads"),
            Some(kept)
        );
    }
}
