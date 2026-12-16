//! The `settings` table: app-wide settings, a JSON value per key.

use rusqlite::OptionalExtension;
use serde_json::Value;

use crate::repo::corrupt;
use crate::{ReadConn, StoreError, WriteConn};

const GET: &str = "SELECT value_json FROM settings WHERE key = ?1";

const SET: &str = "INSERT INTO settings (key, value_json) VALUES (?1, ?2) \
     ON CONFLICT (key) DO UPDATE SET value_json = excluded.value_json";

const LIST: &str = "SELECT key, value_json FROM settings ORDER BY key";

const DELETE: &str = "DELETE FROM settings WHERE key = ?1";

/// The value stored under `key`, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when the stored text isn't JSON, or any SQLite
/// error.
pub fn get(conn: &ReadConn<'_>, key: &str) -> Result<Option<Value>, StoreError> {
    let text: Option<String> = conn
        .inner
        .prepare_cached(GET)?
        .query_row([key], |row| row.get(0))
        .optional()?;
    text.map(|text| serde_json::from_str(&text).map_err(|_| corrupt("settings", "value_json")))
        .transpose()
}

/// Every setting by key, with its value as the JSON text that is stored.
///
/// A text that isn't JSON comes along too: one bad value must not hide the
/// other settings. Whoever decodes the values finds it.
///
/// # Errors
///
/// Any SQLite error.
pub fn list(conn: &ReadConn<'_>) -> Result<Vec<(String, String)>, StoreError> {
    let settings = conn
        .inner
        .prepare_cached(LIST)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(settings)
}

/// Stores `value` under `key`, replacing any earlier value.
///
/// # Errors
///
/// Any SQLite error.
pub fn set(conn: &WriteConn<'_>, key: &str, value: &Value) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(SET)?
        .execute(rusqlite::params![key, value.to_string()])?;
    Ok(())
}

/// Deletes the value stored under `key`. Returns whether there was one.
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, key: &str) -> Result<bool, StoreError> {
    let deleted = conn.inner.prepare_cached(DELETE)?.execute([key])?;
    Ok(deleted > 0)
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

    /// Spec M1-14, R7: removing a server deletes its settings.
    #[test]
    fn setting_delete_removes_only_its_key_and_reports_whether_it_was_there() {
        let dir = TempDir::new("setting-delete");
        let conn = support::migrated_conn(&dir);
        set(&WriteConn::new(&conn), "language", &json!("en")).expect("stores");
        set(&WriteConn::new(&conn), "appearance.theme", &json!("dark")).expect("stores");

        assert!(delete(&WriteConn::new(&conn), "language").expect("deletes"));
        assert_eq!(get(&ReadConn::new(&conn), "language").expect("reads"), None);
        assert_eq!(
            get(&ReadConn::new(&conn), "appearance.theme").expect("reads"),
            Some(json!("dark"))
        );
        assert!(!delete(&WriteConn::new(&conn), "language").expect("nothing to delete"));
    }

    /// Spec M1-16, R1: the UI reads every setting at once.
    #[test]
    fn setting_list_returns_every_setting_by_key() {
        let dir = TempDir::new("setting-list");
        let conn = support::migrated_conn(&dir);
        let r = ReadConn::new(&conn);
        assert_eq!(list(&r).expect("lists"), [], "nothing is stored yet");
        for (key, value) in [
            ("language", json!("ar")),
            ("appearance.theme", json!("dark")),
        ] {
            set(&WriteConn::new(&conn), key, &value).expect("stores");
        }
        conn.execute(
            "UPDATE settings SET value_json = 'not json' WHERE key = 'language'",
            [],
        )
        .expect("updates");
        let expected = [("appearance.theme", "\"dark\""), ("language", "not json")];
        assert_eq!(
            list(&r).expect("a bad value doesn't hide the others"),
            expected.map(|(key, text)| (key.to_owned(), text.to_owned()))
        );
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
