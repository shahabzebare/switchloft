//! The `settings` table: app-wide settings, a JSON value per key.

use serde_json::Value;

use crate::{ReadConn, StoreError, WriteConn};

/// The value stored under `key`, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when the stored text isn't JSON, or any SQLite
/// error.
pub fn get(conn: &ReadConn<'_>, key: &str) -> Result<Option<Value>, StoreError> {
    let _ = (conn, key);
    todo!("M1-10: settings::get")
}

/// Stores `value` under `key`, replacing any earlier value.
///
/// # Errors
///
/// Any SQLite error.
pub fn set(conn: &WriteConn<'_>, key: &str, value: &Value) -> Result<(), StoreError> {
    let _ = (conn, key, value);
    todo!("M1-10: settings::set")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::test_support::{self as support, TempDir};

    #[test]
    fn setting_get_unknown_key_is_none() {
        let dir = TempDir::new("setting-unknown");
        let conn = support::migrated_conn(&dir);
        assert_eq!(
            get(&ReadConn::new(&conn), "appearance.theme").expect("reads"),
            None
        );
    }

    #[test]
    fn setting_set_then_get_round_trips_json() {
        let dir = TempDir::new("setting-round-trip");
        let conn = support::migrated_conn(&dir);
        let values = [
            ("appearance.theme", json!("dark")),
            ("language", json!("ar")),
            ("cache.max_bytes", json!(1_073_741_824_u64)),
            (
                "privacy",
                json!({ "read_receipts": false, "list": [1, 2.5, null] }),
            ),
            ("flag", json!(true)),
            ("nothing", json!(null)),
        ];
        for (key, value) in &values {
            set(&WriteConn::new(&conn), key, value).expect("stores");
        }
        for (key, value) in &values {
            assert_eq!(
                get(&ReadConn::new(&conn), key).expect("reads").as_ref(),
                Some(value),
                "{key}"
            );
        }
    }

    #[test]
    fn setting_set_overwrites_the_value() {
        let dir = TempDir::new("setting-overwrite");
        let conn = support::migrated_conn(&dir);
        set(&WriteConn::new(&conn), "language", &json!("en")).expect("stores");
        set(&WriteConn::new(&conn), "language", &json!("ar")).expect("replaces");
        assert_eq!(
            get(&ReadConn::new(&conn), "language").expect("reads"),
            Some(json!("ar"))
        );
        let rows: i64 = conn
            .query_row("SELECT count(*) FROM settings", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(rows, 1);
    }

    #[test]
    fn setting_that_is_not_json_is_corrupt() {
        let dir = TempDir::new("setting-corrupt");
        let conn = support::migrated_conn(&dir);
        conn.execute(
            "INSERT INTO settings (key, value_json) VALUES ('language', 'not json')",
            [],
        )
        .expect("inserts");
        let error = get(&ReadConn::new(&conn), "language").expect_err("not JSON");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "settings",
                    column: "value_json"
                }
            ),
            "{error:?}"
        );
    }
}
