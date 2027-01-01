//! Schema migrations (spec R1, R3, R4). Each migration is an SQL file under
//! `migrations/`, embedded with `include_str!`. Never edit a migration that
//! has shipped: add the next one.

use rusqlite_migration::{M, Migrations};

/// Every migration, in order. The schema version is `PRAGMA user_version`.
const MIGRATION_LIST: &[M<'static>] = &[
    M::up(include_str!("migrations/001_init.sql")),
    M::up(include_str!("migrations/002_search.sql")),
    M::up(include_str!("migrations/003_server_insecure_http.sql")),
    M::up(include_str!("migrations/004_session_status_at.sql")),
    M::up(include_str!("migrations/005_session_accounts.sql")),
    M::up(include_str!("migrations/006_session_status_history.sql")),
    M::up(include_str!("migrations/007_deleted_sessions.sql")),
    M::up(include_str!("migrations/008_history_start.sql")),
    M::up(include_str!("migrations/009_head_refresh.sql")),
    M::up(include_str!("migrations/010_uncounted_messages.sql")),
    M::up(include_str!("migrations/011_message_order.sql")),
    M::up(include_str!("migrations/012_media_eviction.sql")),
    M::up(include_str!("migrations/013_messages_by_media.sql")),
    M::up(include_str!("migrations/014_chat_avatar_fetched_at.sql")),
    M::up(include_str!("migrations/015_group_membership.sql")),
];

/// The migration set.
pub(crate) const MIGRATIONS: Migrations<'static> = Migrations::from_slice(MIGRATION_LIST);

/// The schema version of every open store: `user_version` after every
/// migration.
pub const SCHEMA_VERSION: i64 = 15;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use rusqlite::Connection;

    use super::*;
    use crate::conn::open_writer;
    use crate::test_support::{self as support, TempDir};

    /// The 16 tables of schema v1 (spec R3), with their columns in order:
    /// Plan §4.5's columns plus the keys and links the plan leaves out.
    const TABLES: &[(&str, &[&str])] = &[
        (
            "servers",
            &[
                "id",
                "name",
                "base_url",
                "engine",
                "version",
                "tier",
                "worker_id",
                "key_ref",
                "key_scope",
                "tls_mode",
                "ssh_profile_id",
                "last_seen_at",
            ],
        ),
        (
            "sessions",
            &[
                "server_id",
                "name",
                "status",
                "status_data_json",
                "me_id",
                "me_lid",
                "me_pushname",
                "metadata_json",
                "config_json",
                "config_hash",
                "color",
                "last_activity_at",
            ],
        ),
        (
            "chats",
            &[
                "pk",
                "server_id",
                "session",
                "chat_id",
                "kind",
                "name",
                "avatar_media",
                "last_msg_pk",
                "last_ts",
                "unread",
                "unread_mentions",
                "archived",
                "pinned",
                "muted_until",
                "draft",
                "raw_json",
            ],
        ),
        (
            "chat_aliases",
            &["server_id", "session", "alias_id", "chat_id"],
        ),
        (
            "messages",
            &[
                "pk",
                "server_id",
                "session",
                "chat_id",
                "msg_id",
                "short_id",
                "temp_id",
                "from_me",
                "sender_id",
                "ts",
                "kind",
                "body",
                "has_media",
                "media_hash",
                "quoted_msg_id",
                "quoted_body",
                "ack",
                "edited_at",
                "revoked",
                "source",
                "extra_json",
                "raw_json",
            ],
        ),
        ("reactions", &["message_pk", "sender_id", "emoji", "ts"]),
        ("receipts", &["message_pk", "participant", "ack", "ts"]),
        (
            "contacts",
            &[
                "server_id",
                "session",
                "id",
                "lid",
                "pn",
                "name",
                "pushname",
                "is_my_contact",
                "is_blocked",
                "avatar_media",
                "avatar_fetched_at",
            ],
        ),
        (
            "groups",
            &[
                "pk",
                "server_id",
                "session",
                "id",
                "subject",
                "description",
                "owner",
                "settings_json",
                "fetched_at",
            ],
        ),
        (
            "group_participants",
            &["group_pk", "participant_id", "pn", "role", "tag"],
        ),
        (
            "labels",
            &["pk", "server_id", "session", "id", "name", "color"],
        ),
        ("chat_labels", &["chat_pk", "label_pk"]),
        (
            "media",
            &[
                "hash",
                "mime",
                "bytes",
                "path",
                "width",
                "height",
                "duration_ms",
                "waveform",
                "source_url",
                "last_access_at",
            ],
        ),
        (
            "outbox",
            &[
                "pk",
                "temp_id",
                "server_id",
                "session",
                "chat_id",
                "kind",
                "payload_json",
                "file_path",
                "state",
                "attempts",
                "last_error",
                "server_msg_id",
                "created_at",
            ],
        ),
        (
            "sync_state",
            &[
                "server_id",
                "session",
                "last_event_ts",
                "last_overview_at",
                "gap_fill_cursor",
            ],
        ),
        ("settings", &["key", "value_json"]),
    ];

    /// The tables migration 2 adds (spec M1-11, R3): the side table, the FTS5
    /// table and the four shadow tables FTS5 keeps for it.
    const V2_TABLES: &[&str] = &[
        "message_search",
        "messages_fts",
        "messages_fts_config",
        "messages_fts_data",
        "messages_fts_docsize",
        "messages_fts_idx",
    ];

    /// A fresh file, migrated to `version`.
    fn migrated(dir: &TempDir, version: usize) -> Connection {
        let mut conn = open_writer(&dir.path().join("schema.db")).expect("opens");
        MIGRATIONS.to_version(&mut conn, version).expect("migrates");
        conn
    }

    fn strings(conn: &Connection, sql: &str) -> Vec<String> {
        let mut stmt = conn.prepare(sql).expect("prepares");
        stmt.query_map([], |row| row.get::<_, String>(0))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads")
    }

    fn table_sql(conn: &Connection, table: &str) -> String {
        conn.query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )
        .expect("table exists")
    }

    fn columns(conn: &Connection, table: &str) -> Vec<String> {
        strings(
            conn,
            &format!("SELECT name FROM pragma_table_info('{table}') ORDER BY cid"),
        )
    }

    /// AC1, R1: rusqlite_migration accepts the migration set.
    #[test]
    fn migrations_validate() {
        MIGRATIONS.validate().expect("valid migrations");
    }

    /// AC1, R1, R3: an empty file migrates to the latest version and gets
    /// every table: v1's, v2's search tables (spec M1-11), v5's accounts
    /// (spec M1-15b), v6's status history (spec M2-03), v7's marks of
    /// deleted sessions (spec M2-03b) and v10's uncounted messages (spec
    /// M3-07b). v8, v9 and v11 add columns only (spec M3-06, M3-06b,
    /// M3-06e), v12 and v13 an index each (spec M3-12, M3-13), v14 a
    /// column (spec M3-17), and v15 two (spec M3-22).
    #[test]
    fn empty_file_migrates_to_the_latest_version() {
        let dir = TempDir::new("empty-file");
        let path = dir.path().join("empty.db");
        std::fs::File::create(&path).expect("creates an empty file");
        let mut conn = open_writer(&path).expect("opens");
        MIGRATIONS.to_latest(&mut conn).expect("migrates");
        let version: i64 = conn
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .expect("reads user_version");
        assert_eq!(version, SCHEMA_VERSION);
        assert_eq!(MIGRATION_LIST.len(), 15);
        let tables: BTreeSet<String> = strings(
            &conn,
            "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
        )
        .into_iter()
        .collect();
        let expected: BTreeSet<String> = TABLES
            .iter()
            .map(|(t, _)| *t)
            .chain(V2_TABLES.iter().copied())
            .chain([
                "session_accounts",
                "session_status_history",
                "deleted_sessions",
                "uncounted_messages",
            ])
            .map(str::to_owned)
            .collect();
        assert_eq!(tables, expected);
    }

    /// AC1: the schema SQL is frozen in a snapshot. A change here needs a new
    /// migration, never an edit to `001_init.sql`.
    #[test]
    fn schema_v1_matches_snapshot() {
        let dir = TempDir::new("snapshot");
        let conn = migrated(&dir, 1);
        insta::assert_snapshot!("schema_v1", schema_text(&conn));
    }

    /// R3: every Plan §4.5 table exists with its listed columns.
    #[test]
    fn schema_v1_has_every_plan_table_and_column() {
        let dir = TempDir::new("columns");
        let conn = migrated(&dir, 1);
        let tables: BTreeSet<String> =
            strings(&conn, "SELECT name FROM sqlite_master WHERE type = 'table'")
                .into_iter()
                .collect();
        let expected: BTreeSet<String> = TABLES.iter().map(|(t, _)| (*t).to_owned()).collect();
        assert_eq!(tables, expected);
        for (table, expected) in TABLES {
            assert_eq!(&columns(&conn, table), expected, "{table}");
            assert!(
                table_sql(&conn, table).trim_end().ends_with("STRICT"),
                "{table} is STRICT"
            );
        }
    }

    /// R3: search (M1-11) and the event log (v1.0) come in later migrations.
    #[test]
    fn schema_v1_leaves_out_messages_fts_and_events_log() {
        let dir = TempDir::new("left-out");
        let conn = migrated(&dir, 1);
        let names = strings(&conn, "SELECT name FROM sqlite_master");
        assert!(!names.iter().any(|n| n.starts_with("messages_fts")));
        assert!(!names.iter().any(|n| n == "events_log"));
    }

    /// Design note: every time column names its unit in a comment. A column
    /// that looks like a time but isn't listed here fails, so new ones get
    /// checked too.
    #[test]
    fn every_time_column_comments_its_unit() {
        const SECONDS: &str = "Unix seconds";
        const MILLIS: &str = "milliseconds";
        const TIME_COLUMNS: &[(&str, &str, &str)] = &[
            ("servers", "last_seen_at", SECONDS),
            ("sessions", "last_activity_at", SECONDS),
            ("chats", "last_ts", SECONDS),
            ("chats", "muted_until", SECONDS),
            ("messages", "ts", SECONDS),
            ("messages", "edited_at", SECONDS),
            ("reactions", "ts", SECONDS),
            ("receipts", "ts", SECONDS),
            ("contacts", "avatar_fetched_at", SECONDS),
            ("groups", "fetched_at", SECONDS),
            ("media", "duration_ms", MILLIS),
            ("media", "last_access_at", SECONDS),
            ("outbox", "created_at", SECONDS),
            ("sync_state", "last_event_ts", SECONDS),
            ("sync_state", "last_overview_at", SECONDS),
            ("sync_state", "gap_fill_cursor", SECONDS),
        ];
        let looks_like_time = |column: &str| {
            column == "ts"
                || ["_ts", "_at", "_until", "_ms", "_cursor"]
                    .iter()
                    .any(|suffix| column.ends_with(suffix))
        };

        let dir = TempDir::new("time-units");
        let conn = migrated(&dir, 1);
        for (table, _) in TABLES {
            let sql = table_sql(&conn, table);
            for column in columns(&conn, table) {
                let listed = TIME_COLUMNS
                    .iter()
                    .find(|(t, c, _)| t == table && *c == column);
                if looks_like_time(&column) {
                    assert!(listed.is_some(), "{table}.{column} is not listed");
                }
                let Some((_, _, unit)) = listed else { continue };
                let line = sql
                    .lines()
                    .map(str::trim_start)
                    .find(|line| line.split_whitespace().next() == Some(column.as_str()))
                    .unwrap_or_else(|| panic!("{table}.{column} has a definition line"));
                let comment = line.split_once("--").map(|(_, c)| c).unwrap_or_default();
                assert!(comment.contains(unit), "{table}.{column}: {line}");
            }
        }
    }

    /// The 0-or-1 flag columns and the ack columns reject values outside
    /// their range. Without the checks, a bad write reads back as `true` or
    /// fails every later read of the row as corrupt.
    #[test]
    fn flag_and_ack_columns_reject_out_of_range_values() {
        const FLAGS: &[(&str, &str)] = &[
            ("chats", "archived"),
            ("chats", "pinned"),
            ("messages", "from_me"),
            ("messages", "has_media"),
            ("messages", "revoked"),
            ("contacts", "is_my_contact"),
            ("contacts", "is_blocked"),
        ];
        const ACKS: &[(&str, &str)] = &[("messages", "ack"), ("receipts", "ack")];
        let dir = TempDir::new("checks");
        let conn = migrated(&dir, 1);
        let server = support::server_id(1);
        conn.execute(
            "INSERT INTO servers (id, name, base_url, engine, tier) \
             VALUES (?1, 'S', 'http://localhost:3000', 'UNKNOWN', 'UNKNOWN')",
            [server.to_string()],
        )
        .expect("inserts the server");
        support::fill_every_child_table(&conn, server);

        let set = |table: &str, column: &str, value: Option<i64>| {
            conn.execute(&format!("UPDATE {table} SET {column} = ?1"), [value])
        };
        let checks = FLAGS
            .iter()
            .map(|column| (column, &[Some(0), Some(1)][..], &[Some(2), Some(-1)][..]))
            .chain(ACKS.iter().map(|column| {
                (
                    column,
                    &[Some(-1), Some(0), Some(4)][..],
                    &[Some(-2), Some(5)][..],
                )
            }));
        for ((table, column), valid, invalid) in checks {
            for value in valid {
                assert_eq!(
                    set(table, column, *value).expect("in range"),
                    1,
                    "{table}.{column} = {value:?}"
                );
            }
            for value in invalid {
                let error = set(table, column, *value).expect_err("out of range");
                assert_eq!(
                    error.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::ConstraintViolation),
                    "{table}.{column} = {value:?}: {error}"
                );
            }
        }
        assert_eq!(
            set("messages", "ack", None).expect("WAHA can send no ack"),
            1
        );
    }

    /// The columns the repositories read into a narrower Rust type reject
    /// values that type can't hold: the unread counts are `u32` and the
    /// session color is `u8`. Without the checks, one bad write fails every
    /// later read of the row as corrupt.
    #[test]
    fn count_and_color_columns_reject_values_their_types_cannot_hold() {
        const U32_MAX: i64 = 4_294_967_295;
        let dir = TempDir::new("range-checks");
        let conn = migrated(&dir, 1);
        let server = support::server_id(1);
        conn.execute(
            "INSERT INTO servers (id, name, base_url, engine, tier) \
             VALUES (?1, 'S', 'http://localhost:3000', 'UNKNOWN', 'UNKNOWN')",
            [server.to_string()],
        )
        .expect("inserts the server");
        support::fill_every_child_table(&conn, server);

        let set = |table: &str, column: &str, value: Option<i64>| {
            conn.execute(&format!("UPDATE {table} SET {column} = ?1"), [value])
        };
        /// Values to write into one column.
        type Values = &'static [Option<i64>];
        let checks: &[(&str, &str, Values, Values)] = &[
            (
                "chats",
                "unread",
                &[Some(0), Some(U32_MAX)],
                &[Some(-1), Some(U32_MAX + 1)],
            ),
            (
                "chats",
                "unread_mentions",
                &[Some(0), Some(U32_MAX)],
                &[Some(-1), Some(U32_MAX + 1)],
            ),
            (
                "sessions",
                "color",
                &[Some(0), Some(255), None],
                &[Some(-1), Some(256)],
            ),
        ];
        for (table, column, valid, invalid) in checks {
            for value in *valid {
                assert_eq!(
                    set(table, column, *value).expect("in range"),
                    1,
                    "{table}.{column} = {value:?}"
                );
            }
            for value in *invalid {
                let error = set(table, column, *value).expect_err("out of range");
                assert_eq!(
                    error.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::ConstraintViolation),
                    "{table}.{column} = {value:?}: {error}"
                );
            }
        }
    }

    /// One table's keys: primary key columns, UNIQUE constraints and named
    /// indexes, as SQLite reports them.
    #[derive(Debug, PartialEq, Eq)]
    struct Keys {
        primary: Vec<String>,
        unique: BTreeSet<Vec<String>>,
        indexes: BTreeSet<(String, Vec<String>)>,
    }

    fn keys(conn: &Connection, table: &str) -> Keys {
        let mut primary: Vec<(i64, String)> = {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT pk, name FROM pragma_table_info('{table}') WHERE pk > 0"
                ))
                .expect("prepares");
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
                .expect("queries")
                .collect::<Result<_, _>>()
                .expect("reads")
        };
        primary.sort();
        let index_columns = |index: &str| {
            strings(
                conn,
                &format!("SELECT name FROM pragma_index_info('{index}') ORDER BY seqno"),
            )
        };
        let mut unique = BTreeSet::new();
        let mut indexes = BTreeSet::new();
        let mut stmt = conn
            .prepare(&format!(
                "SELECT name, origin FROM pragma_index_list('{table}')"
            ))
            .expect("prepares");
        let list: Vec<(String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        for (name, origin) in list {
            match origin.as_str() {
                "u" => {
                    unique.insert(index_columns(&name));
                }
                "c" => {
                    let columns = index_columns(&name);
                    indexes.insert((name, columns));
                }
                _ => {}
            }
        }
        Keys {
            primary: primary.into_iter().map(|(_, name)| name).collect(),
            unique,
            indexes,
        }
    }

    fn owned(columns: &[&str]) -> Vec<String> {
        columns.iter().map(|c| (*c).to_owned()).collect()
    }

    /// R4: the keys, uniques and indexes of every table.
    #[test]
    fn keys_and_uniques_match_the_spec() {
        type Spec<'a> = (
            &'a str,
            &'a [&'a str],
            &'a [&'a [&'a str]],
            &'a [(&'a str, &'a [&'a str])],
        );
        const SPEC: &[Spec<'static>] = &[
            ("servers", &["id"], &[], &[]),
            ("sessions", &["server_id", "name"], &[], &[]),
            (
                "chats",
                &["pk"],
                &[&["server_id", "session", "chat_id"]],
                &[
                    ("chats_by_last_ts", &["last_ts", "pk"]),
                    (
                        "chats_by_session_last_ts",
                        &["server_id", "session", "last_ts", "pk"],
                    ),
                ],
            ),
            (
                "chat_aliases",
                &["server_id", "session", "alias_id"],
                &[],
                &[("chat_aliases_by_chat", &["server_id", "session", "chat_id"])],
            ),
            (
                "messages",
                &["pk"],
                &[&["server_id", "session", "msg_id"]],
                &[
                    (
                        "messages_by_short_id",
                        &["server_id", "session", "short_id"],
                    ),
                    (
                        "messages_by_chat_ts",
                        &["server_id", "session", "chat_id", "ts", "pk"],
                    ),
                ],
            ),
            ("reactions", &["message_pk", "sender_id"], &[], &[]),
            ("receipts", &["message_pk", "participant"], &[], &[]),
            ("contacts", &["server_id", "session", "id"], &[], &[]),
            ("groups", &["pk"], &[&["server_id", "session", "id"]], &[]),
            (
                "group_participants",
                &["group_pk", "participant_id"],
                &[],
                &[],
            ),
            ("labels", &["pk"], &[&["server_id", "session", "id"]], &[]),
            (
                "chat_labels",
                &["chat_pk", "label_pk"],
                &[],
                &[("chat_labels_by_label", &["label_pk"])],
            ),
            ("media", &["hash"], &[], &[]),
            (
                "outbox",
                &["pk"],
                &[&["temp_id"]],
                &[("outbox_by_session", &["server_id", "session", "pk"])],
            ),
            ("sync_state", &["server_id", "session"], &[], &[]),
            ("settings", &["key"], &[], &[]),
        ];
        assert_eq!(SPEC.len(), TABLES.len(), "every table has a key spec");

        let dir = TempDir::new("keys");
        let conn = migrated(&dir, 1);
        for (table, primary, unique, indexes) in SPEC {
            let expected = Keys {
                primary: owned(primary),
                unique: unique.iter().map(|u| owned(u)).collect(),
                indexes: indexes
                    .iter()
                    .map(|(name, columns)| ((*name).to_owned(), owned(columns)))
                    .collect(),
            };
            assert_eq!(keys(&conn, table), expected, "{table}");
        }
    }

    /// R4: every foreign key cascades on delete, and every table with a
    /// `server_id` hangs off `servers`.
    #[test]
    fn every_child_table_cascades_from_its_parent() {
        const LINKS: &[(&str, &str, &str, &str)] = &[
            ("sessions", "server_id", "servers", "id"),
            ("chats", "server_id", "servers", "id"),
            ("chat_aliases", "server_id", "servers", "id"),
            ("messages", "server_id", "servers", "id"),
            ("reactions", "message_pk", "messages", "pk"),
            ("receipts", "message_pk", "messages", "pk"),
            ("contacts", "server_id", "servers", "id"),
            ("groups", "server_id", "servers", "id"),
            ("group_participants", "group_pk", "groups", "pk"),
            ("labels", "server_id", "servers", "id"),
            ("chat_labels", "chat_pk", "chats", "pk"),
            ("chat_labels", "label_pk", "labels", "pk"),
            ("outbox", "server_id", "servers", "id"),
            ("sync_state", "server_id", "servers", "id"),
        ];
        let dir = TempDir::new("cascades");
        let conn = migrated(&dir, 1);
        let mut found = BTreeSet::new();
        for (table, columns) in TABLES {
            let mut stmt = conn
                .prepare(&format!(
                    "SELECT \"from\", \"table\", \"to\", on_delete \
                     FROM pragma_foreign_key_list('{table}')"
                ))
                .expect("prepares");
            let links: Vec<(String, String, String, String)> = stmt
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .expect("queries")
                .collect::<Result<_, _>>()
                .expect("reads");
            for (from, parent, to, on_delete) in links {
                assert_eq!(on_delete, "CASCADE", "{table}.{from}");
                found.insert(((*table).to_owned(), from, parent, to));
            }
            if columns.contains(&"server_id") {
                assert!(
                    found.contains(&(
                        (*table).to_owned(),
                        "server_id".to_owned(),
                        "servers".to_owned(),
                        "id".to_owned()
                    )),
                    "{table}.server_id references servers"
                );
            }
        }
        let expected: BTreeSet<_> = LINKS
            .iter()
            .map(|(t, f, p, c)| {
                (
                    (*t).to_owned(),
                    (*f).to_owned(),
                    (*p).to_owned(),
                    (*c).to_owned(),
                )
            })
            .collect();
        assert_eq!(found, expected);
    }

    /// The schema (every table, index and trigger) as text, for snapshots.
    fn schema_text(conn: &Connection) -> String {
        let mut stmt = conn
            .prepare(
                "SELECT type, name, sql FROM sqlite_master \
                 WHERE sql IS NOT NULL ORDER BY type DESC, name",
            )
            .expect("prepares");
        stmt.query_map([], |row| {
            Ok(format!(
                "-- {} {}\n{};\n",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?
            ))
        })
        .expect("queries")
        .collect::<Result<Vec<_>, _>>()
        .expect("reads")
        .join("\n")
    }

    /// Spec M1-11, R3: schema v2 is frozen in a snapshot, FTS5's shadow
    /// tables included (their SQL comes from the bundled SQLite).
    #[test]
    fn schema_v2_matches_snapshot() {
        let dir = TempDir::new("snapshot-v2");
        let conn = migrated(&dir, 2);
        insta::assert_snapshot!("schema_v2", schema_text(&conn));
    }

    /// Spec M1-11, R3: `message_search` holds the raw sender name and the
    /// normalized text, and `messages_fts` is an external-content FTS5 table
    /// over it with the Plan §4.5 tokenizer.
    #[test]
    fn migration_2_adds_message_search_and_an_external_content_fts5_table() {
        let dir = TempDir::new("v2-tables");
        let conn = migrated(&dir, 2);
        assert_eq!(
            columns(&conn, "message_search"),
            ["pk", "sender_name", "body_norm", "sender_norm"]
        );
        assert!(
            table_sql(&conn, "message_search")
                .trim_end()
                .ends_with("STRICT"),
            "message_search is STRICT"
        );
        assert_eq!(keys(&conn, "message_search").primary, ["pk"]);
        assert_eq!(columns(&conn, "messages_fts"), ["body_norm", "sender_norm"]);
        let fts = table_sql(&conn, "messages_fts");
        for option in [
            "USING fts5",
            "content = 'message_search'",
            "content_rowid = 'pk'",
            "tokenize = 'unicode61 remove_diacritics 2'",
        ] {
            assert!(fts.contains(option), "{option} in {fts}");
        }
        let triggers = strings(
            &conn,
            "SELECT name FROM sqlite_master WHERE type = 'trigger' \
             AND tbl_name = 'message_search' ORDER BY name",
        );
        assert_eq!(
            triggers,
            [
                "message_search_after_delete",
                "message_search_after_insert",
                "message_search_after_update"
            ]
        );
    }

    /// Spec M1-14, R9: schema v3 adds `servers.insecure_http`, a 0-or-1 flag.
    /// A server stored before it counts as not insecure.
    #[test]
    fn migration_3_adds_an_insecure_http_flag_to_servers() {
        let dir = TempDir::new("v3-flag");
        let mut conn = migrated(&dir, 2);
        insert_message(&conn, "A");
        MIGRATIONS.to_version(&mut conn, 3).expect("migrates");
        assert_eq!(
            columns(&conn, "servers").last().map(String::as_str),
            Some("insecure_http")
        );
        let flag = || {
            conn.query_row("SELECT insecure_http FROM servers", [], |row| {
                row.get::<_, i64>(0)
            })
        };
        assert_eq!(flag().expect("reads"), 0, "the server from schema v2");

        let set =
            |value: Option<i64>| conn.execute("UPDATE servers SET insecure_http = ?1", [value]);
        assert_eq!(set(Some(1)).expect("in range"), 1);
        for value in [Some(2), Some(-1), None] {
            let error = set(value).expect_err("not a flag");
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ConstraintViolation),
                "{value:?}: {error}"
            );
        }
        assert_eq!(flag().expect("reads"), 1);
    }

    /// Schema v3 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v3_matches_snapshot() {
        let dir = TempDir::new("snapshot-v3");
        let conn = migrated(&dir, 3);
        insta::assert_snapshot!("schema_v3", schema_text(&conn));
    }

    /// Spec M1-15, R3: schema v4 adds `sessions.status_at`, the time of the
    /// stored status. It isn't known for a session stored before it.
    #[test]
    fn migration_4_adds_the_time_of_the_status_to_sessions() {
        let dir = TempDir::new("v4-status-at");
        let mut conn = migrated(&dir, 3);
        insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO sessions (server_id, name, status) SELECT id, 'default', 'WORKING' FROM servers",
            [],
        )
        .expect("inserts the session");
        MIGRATIONS.to_version(&mut conn, 4).expect("migrates");
        assert_eq!(
            columns(&conn, "sessions").last().map(String::as_str),
            Some("status_at")
        );
        let at: Option<i64> = conn
            .query_row("SELECT status_at FROM sessions", [], |row| row.get(0))
            .expect("the session from schema v3");
        assert_eq!(at, None);
    }

    /// Schema v4 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v4_matches_snapshot() {
        let dir = TempDir::new("snapshot-v4");
        let conn = migrated(&dir, 4);
        insta::assert_snapshot!("schema_v4", schema_text(&conn));
    }

    /// Spec M1-15b, R2: schema v5 adds `session_accounts`. What is stored for a
    /// session belongs to the account its row names. A row without a plain
    /// phone id says nothing: the next `me` does.
    #[test]
    fn migration_5_remembers_the_account_of_each_session() {
        let dir = TempDir::new("v5-accounts");
        let mut conn = migrated(&dir, 4);
        insert_message(&conn, "A");
        for (name, me_id, me_lid) in [
            ("both", Some("1@c.us"), Some("9@lid")),
            ("phone", Some("2@c.us"), None),
            ("device", Some("3:12@c.us"), None),
            ("lid", Some("8@lid"), None),
            ("nobody", None, None),
        ] {
            conn.execute(
                "INSERT INTO sessions (server_id, name, status, me_id, me_lid) \
                 SELECT id, ?1, 'STOPPED', ?2, ?3 FROM servers",
                [Some(name), me_id, me_lid],
            )
            .expect("inserts the session");
        }
        MIGRATIONS.to_version(&mut conn, 5).expect("migrates");
        assert_eq!(
            columns(&conn, "session_accounts"),
            ["pk", "server_id", "name", "session", "pn", "lid"]
        );
        let rows = strings(
            &conn,
            "SELECT name || ' ' || session || ' ' || pn || ' ' || coalesce(lid, '-') \
             FROM session_accounts ORDER BY name",
        );
        assert_eq!(rows, ["both both 1@c.us 9@lid", "phone phone 2@c.us -"]);
        assert_eq!(
            keys(&conn, "session_accounts"),
            Keys {
                primary: owned(&["pk"]),
                unique: BTreeSet::from([owned(&["server_id", "session"])]),
                indexes: BTreeSet::new(),
            }
        );
        conn.execute("UPDATE session_accounts SET pn = NULL", [])
            .expect_err("an account has at least one id");
    }

    /// Schema v5 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v5_matches_snapshot() {
        let dir = TempDir::new("snapshot-v5");
        let conn = migrated(&dir, 5);
        insta::assert_snapshot!("schema_v5", schema_text(&conn));
    }

    /// Spec M2-03, R1: schema v6 adds `session_status_history`, one row for
    /// each status a session went into and when, unique on the session, the
    /// status and the time. `source` says what told the app. The rows go
    /// with their session. Three columns of `sessions` hold more of what
    /// WAHA says about a session (R6, R7). A session stored before has none
    /// of them.
    #[test]
    fn migration_6_adds_the_status_history_of_each_session() {
        let dir = TempDir::new("v6-history");
        let mut conn = migrated(&dir, 5);
        insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO sessions (server_id, name, status) SELECT id, 'default', 'WORKING' FROM servers",
            [],
        )
        .expect("inserts the session");
        MIGRATIONS.to_version(&mut conn, 6).expect("migrates");

        let sessions = columns(&conn, "sessions");
        assert_eq!(
            sessions[sessions.len() - 3..],
            ["me_jid", "assigned_worker", "me_restrictions_json"]
        );
        let added: (Option<String>, Option<String>, Option<String>) = conn
            .query_row(
                "SELECT me_jid, assigned_worker, me_restrictions_json FROM sessions",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .expect("the session from schema v5");
        assert_eq!(added, (None, None, None));

        assert_eq!(
            columns(&conn, "session_status_history"),
            [
                "pk",
                "server_id",
                "session",
                "status",
                "ts_ms",
                "data_json",
                "source"
            ]
        );
        let sql = table_sql(&conn, "session_status_history");
        assert!(sql.trim_end().ends_with("STRICT"), "{sql}");
        let ts_line = sql
            .lines()
            .map(str::trim_start)
            .find(|line| line.starts_with("ts_ms"));
        assert!(
            ts_line.is_some_and(|line| line.contains("milliseconds")),
            "{ts_line:?}"
        );
        assert_eq!(
            keys(&conn, "session_status_history"),
            Keys {
                primary: owned(&["pk"]),
                unique: BTreeSet::from([owned(&["server_id", "session", "status", "ts_ms"])]),
                indexes: BTreeSet::from([(
                    "session_status_history_by_session_ts".to_owned(),
                    owned(&["server_id", "session", "ts_ms", "pk"]),
                )]),
            }
        );
        let mut stmt = conn
            .prepare(
                "SELECT \"from\", \"table\", \"to\", on_delete \
                 FROM pragma_foreign_key_list('session_status_history') ORDER BY seq",
            )
            .expect("prepares");
        let links: Vec<(String, String, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let link = |from: &str, to: &str| {
            let owned = |text: &str| text.to_owned();
            (owned(from), owned("sessions"), owned(to), owned("CASCADE"))
        };
        assert_eq!(
            links,
            [link("server_id", "server_id"), link("session", "name")]
        );

        let add = |status: &str, source: &str| {
            conn.execute(
                "INSERT INTO session_status_history (server_id, session, status, ts_ms, source) \
                 SELECT id, 'default', ?1, 1, ?2 FROM servers",
                [status, source],
            )
        };
        for (status, source) in [
            ("STOPPED", "event"),
            ("STARTING", "statuses"),
            ("WORKING", "local"),
        ] {
            assert_eq!(add(status, source).expect("a source"), 1, "{source}");
        }
        for (status, source) in [("FAILED", "guess"), ("STOPPED", "local")] {
            let error = add(status, source).expect_err("refused");
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ConstraintViolation),
                "{status} {source}: {error}"
            );
        }
        conn.execute("DELETE FROM sessions", []).expect("deletes");
        let left: i64 = conn
            .query_row("SELECT count(*) FROM session_status_history", [], |row| {
                row.get(0)
            })
            .expect("counts");
        assert_eq!(left, 0, "the history goes with its session");
    }

    /// Schema v6 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v6_matches_snapshot() {
        let dir = TempDir::new("snapshot-v6");
        let conn = migrated(&dir, 6);
        insta::assert_snapshot!("schema_v6", schema_text(&conn));
    }

    /// Spec M2-03b, R1 and R4: schema v7 adds `deleted_sessions`, one row for
    /// each session the app deleted on its server, by server and name, with
    /// the time of the Delete. A row goes with its server.
    #[test]
    fn migration_7_adds_the_marks_of_deleted_sessions() {
        let dir = TempDir::new("v7-deleted");
        let mut conn = migrated(&dir, 6);
        insert_message(&conn, "A");
        MIGRATIONS.to_version(&mut conn, 7).expect("migrates");

        assert_eq!(
            columns(&conn, "deleted_sessions"),
            ["server_id", "name", "deleted_at"]
        );
        let sql = table_sql(&conn, "deleted_sessions");
        assert!(sql.trim_end().ends_with("STRICT"), "{sql}");
        let at_line = sql
            .lines()
            .map(str::trim_start)
            .find(|line| line.starts_with("deleted_at"));
        assert!(
            at_line.is_some_and(|line| line.contains("milliseconds")),
            "{at_line:?}"
        );
        assert_eq!(
            keys(&conn, "deleted_sessions"),
            Keys {
                primary: owned(&["server_id", "name"]),
                unique: BTreeSet::new(),
                indexes: BTreeSet::new(),
            }
        );
        let mut stmt = conn
            .prepare(
                "SELECT \"from\", \"table\", \"to\", on_delete \
                 FROM pragma_foreign_key_list('deleted_sessions')",
            )
            .expect("prepares");
        let links: Vec<(String, String, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let owned = |text: &str| text.to_owned();
        assert_eq!(
            links,
            [(
                owned("server_id"),
                owned("servers"),
                owned("id"),
                owned("CASCADE")
            )]
        );

        let mark = |name: &str| {
            conn.execute(
                "INSERT INTO deleted_sessions (server_id, name, deleted_at) \
                 SELECT id, ?1, 1 FROM servers",
                [name],
            )
        };
        assert_eq!(mark("default").expect("marks"), 1);
        let error = mark("default").expect_err("one mark per session");
        assert_eq!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation),
            "{error}"
        );
        conn.execute("DELETE FROM servers", []).expect("deletes");
        let left: i64 = conn
            .query_row("SELECT count(*) FROM deleted_sessions", [], |row| {
                row.get(0)
            })
            .expect("counts");
        assert_eq!(left, 0, "the marks go with their server");
    }

    /// Schema v7 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v7_matches_snapshot() {
        let dir = TempDir::new("snapshot-v7");
        let conn = migrated(&dir, 7);
        insta::assert_snapshot!("schema_v7", schema_text(&conn));
    }

    /// Spec M3-06, R6: schema v8 adds `chats.history_start_reached`, a 0-or-1
    /// flag. A chat stored before it hasn't reached the start of its history.
    #[test]
    fn migration_8_adds_whether_a_chat_reached_the_start_of_its_history() {
        let dir = TempDir::new("v8-history-start");
        let mut conn = migrated(&dir, 7);
        insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO chats (server_id, session, chat_id, kind) \
             SELECT id, 'default', '22222222222@c.us', 'contact' FROM servers",
            [],
        )
        .expect("inserts a chat");
        MIGRATIONS.to_version(&mut conn, 8).expect("migrates");
        assert_eq!(
            columns(&conn, "chats").last().map(String::as_str),
            Some("history_start_reached")
        );
        let flag = || {
            conn.query_row("SELECT history_start_reached FROM chats", [], |row| {
                row.get::<_, i64>(0)
            })
        };
        assert_eq!(flag().expect("reads"), 0, "the chat from schema v7");

        let set = |value: Option<i64>| {
            conn.execute("UPDATE chats SET history_start_reached = ?1", [value])
        };
        assert_eq!(set(Some(1)).expect("in range"), 1);
        for value in [Some(2), Some(-1), None] {
            let error = set(value).expect_err("not a flag");
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ConstraintViolation),
                "{value:?}: {error}"
            );
        }
    }

    /// Schema v8 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v8_matches_snapshot() {
        let dir = TempDir::new("snapshot-v8");
        let conn = migrated(&dir, 8);
        insta::assert_snapshot!("schema_v8", schema_text(&conn));
    }

    /// Spec M3-06b, R1: schema v9 adds where a chat's head refresh goes on,
    /// `chats.head_newest` and `chats.head_offset`: both set, or both NULL as
    /// on a chat stored before it, and never a negative offset.
    #[test]
    fn migration_9_adds_where_a_chats_head_refresh_goes_on() {
        let dir = TempDir::new("v9-head-refresh");
        let mut conn = migrated(&dir, 8);
        insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO chats (server_id, session, chat_id, kind) \
             SELECT id, 'default', '22222222222@c.us', 'contact' FROM servers",
            [],
        )
        .expect("inserts a chat");
        MIGRATIONS.to_version(&mut conn, 9).expect("migrates");
        let names = columns(&conn, "chats");
        assert_eq!(names[names.len() - 2..], ["head_newest", "head_offset"]);
        let cursor = || {
            conn.query_row("SELECT head_newest, head_offset FROM chats", [], |row| {
                Ok((row.get::<_, Option<i64>>(0)?, row.get::<_, Option<i64>>(1)?))
            })
        };
        assert_eq!(cursor().expect("reads"), (None, None), "the chat from v8");

        let set = |newest: Option<i64>, offset: Option<i64>| {
            conn.execute(
                "UPDATE chats SET head_newest = ?1, head_offset = ?2",
                [newest, offset],
            )
        };
        assert_eq!(set(Some(100), Some(50)).expect("both"), 1);
        assert_eq!(set(Some(100), Some(0)).expect("from the top"), 1);
        assert_eq!(set(None, None).expect("neither"), 1);
        for (newest, offset) in [(Some(100), None), (None, Some(50)), (Some(100), Some(-1))] {
            let error = set(newest, offset).expect_err("not a cursor");
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ConstraintViolation),
                "{newest:?}, {offset:?}: {error}"
            );
        }
    }

    /// Schema v9 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v9_matches_snapshot() {
        let dir = TempDir::new("snapshot-v9");
        let conn = migrated(&dir, 9);
        insta::assert_snapshot!("schema_v9", schema_text(&conn));
    }

    /// Spec M3-07b: schema v10 adds `uncounted_messages`, the messages a
    /// first sync stored without counting them, one row per message by its
    /// pk. A row goes with its message, and so with its server.
    #[test]
    fn migration_10_adds_the_messages_a_first_sync_did_not_count() {
        let dir = TempDir::new("v10-uncounted");
        let mut conn = migrated(&dir, 9);
        let pk = insert_message(&conn, "A");
        MIGRATIONS.to_version(&mut conn, 10).expect("migrates");

        assert_eq!(columns(&conn, "uncounted_messages"), ["message_pk"]);
        let sql = table_sql(&conn, "uncounted_messages");
        assert!(sql.trim_end().ends_with("STRICT"), "{sql}");
        assert_eq!(
            keys(&conn, "uncounted_messages"),
            Keys {
                primary: owned(&["message_pk"]),
                unique: BTreeSet::new(),
                indexes: BTreeSet::new(),
            }
        );
        let mut stmt = conn
            .prepare(
                "SELECT \"from\", \"table\", \"to\", on_delete \
                 FROM pragma_foreign_key_list('uncounted_messages')",
            )
            .expect("prepares");
        let links: Vec<(String, String, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let owned = |text: &str| text.to_owned();
        assert_eq!(
            links,
            [(
                owned("message_pk"),
                owned("messages"),
                owned("pk"),
                owned("CASCADE")
            )]
        );

        let mark = |pk: i64| {
            conn.execute(
                "INSERT INTO uncounted_messages (message_pk) VALUES (?1)",
                [pk],
            )
        };
        let left = || -> i64 {
            conn.query_row("SELECT count(*) FROM uncounted_messages", [], |row| {
                row.get(0)
            })
            .expect("counts")
        };
        assert_eq!(mark(pk).expect("marks"), 1);
        for (case, pk) in [("one mark per message", pk), ("no such message", pk + 1)] {
            let error = mark(pk).expect_err(case);
            assert_eq!(
                error.sqlite_error_code(),
                Some(rusqlite::ErrorCode::ConstraintViolation),
                "{case}: {error}"
            );
        }
        conn.execute("DELETE FROM messages WHERE pk = ?1", [pk])
            .expect("deletes");
        assert_eq!(left(), 0, "the mark goes with its message");

        let pk = insert_message(&conn, "B");
        mark(pk).expect("marks");
        conn.execute("DELETE FROM servers", []).expect("deletes");
        assert_eq!(left(), 0, "and with its server");
    }

    /// Schema v10 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v10_matches_snapshot() {
        let dir = TempDir::new("snapshot-v10");
        let conn = migrated(&dir, 10);
        insta::assert_snapshot!("schema_v10", schema_text(&conn));
    }

    /// Spec M3-06e, AC6 (R4): schema v11 adds `ord` to `messages`, where a
    /// message sorts among its chat's messages of its second, and orders a
    /// chat's messages by `(ts, ord, pk)`. Every stored row stays, with
    /// `ord` 0, in the order it had by `(ts, pk)`: in seconds that several
    /// rows share, in other chats, and in other sessions.
    #[test]
    fn migration_11_adds_where_a_message_sorts_in_its_second() {
        let dir = TempDir::new("v11-ord");
        let mut conn = migrated(&dir, 10);
        insert_message(&conn, "A");
        let rows = [
            ("default", "1@c.us", "B", 7),
            ("default", "1@c.us", "C", 3),
            ("default", "1@c.us", "D", 7),
            ("default", "2@c.us", "E", 7),
            ("default", "1@c.us", "F", 1),
            ("other", "1@c.us", "G", 7),
            ("default", "1@c.us", "H", 3),
            ("default", "1@c.us", "I", 7),
        ];
        for (session, chat, bare, ts) in rows {
            conn.execute(
                "INSERT INTO messages (server_id, session, chat_id, msg_id, short_id, from_me, ts, kind) \
                 VALUES (?1, ?2, ?3, 'false_' || ?3 || '_' || ?4, ?4, 0, ?5, 'text')",
                rusqlite::params![support::server_id(1).to_string(), session, chat, bare, ts],
            )
            .expect("inserts a message");
        }
        let order = |conn: &Connection, by: &str| {
            strings(
                conn,
                &format!(
                    "SELECT session || ' ' || chat_id || ' ' || short_id FROM messages \
                     ORDER BY server_id, session, chat_id, {by}"
                ),
            )
        };
        let before = order(&conn, "ts, pk");
        MIGRATIONS.to_version(&mut conn, 11).expect("migrates");

        let names = columns(&conn, "messages");
        assert_eq!(names.last().map(String::as_str), Some("ord"));
        assert_eq!(
            order(&conn, "ts, ord, pk"),
            before,
            "every row, in its order"
        );
        let ords: Vec<i64> = {
            let mut stmt = conn.prepare("SELECT ord FROM messages").expect("prepares");
            stmt.query_map([], |row| row.get(0))
                .expect("queries")
                .collect::<Result<_, _>>()
                .expect("reads")
        };
        assert_eq!(ords, vec![0; rows.len() + 1]);
        let indexes = keys(&conn, "messages").indexes;
        let chat_order = owned(&["server_id", "session", "chat_id", "ts", "ord"]);
        assert!(
            indexes.iter().any(|(_, columns)| *columns == chat_order),
            "{indexes:?}"
        );
        let old = owned(&["server_id", "session", "chat_id", "ts", "pk"]);
        assert!(
            indexes.iter().all(|(_, columns)| *columns != old),
            "{indexes:?}"
        );
        // A row sorts at 0, newest last, or under its second's rows.
        conn.execute("UPDATE messages SET ord = -3 WHERE short_id = 'B'", [])
            .expect("under its second");
        let error = conn
            .execute("UPDATE messages SET ord = 1 WHERE short_id = 'B'", [])
            .expect_err("never over 0");
        assert_eq!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::ConstraintViolation),
            "{error}"
        );
    }

    /// Schema v11 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v11_matches_snapshot() {
        let dir = TempDir::new("snapshot-v11");
        let conn = migrated(&dir, 11);
        insta::assert_snapshot!("schema_v11", schema_text(&conn));
    }

    /// Spec M3-12, R2: schema v12 indexes `media` by `last_access_at`, so
    /// eviction finds the least recently used files without a scan. The
    /// rows stay as they were.
    #[test]
    fn migration_12_indexes_media_by_when_it_was_last_read() {
        let dir = TempDir::new("v12-media");
        let mut conn = migrated(&dir, 11);
        conn.execute(
            "INSERT INTO media (hash, mime, bytes, path, last_access_at) \
             VALUES ('aa11', 'image/jpeg', 100, '/cache/media/aa/aa11', 10)",
            [],
        )
        .expect("inserts a row");
        MIGRATIONS.to_version(&mut conn, 12).expect("migrates");
        let indexes = keys(&conn, "media").indexes;
        assert!(
            indexes
                .iter()
                .any(|(name, columns)| name == "media_by_last_access"
                    && *columns == owned(&["last_access_at"])),
            "{indexes:?}"
        );
        let kept: (String, i64, i64) = conn
            .query_row("SELECT hash, bytes, last_access_at FROM media", [], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .expect("reads");
        assert_eq!(kept, ("aa11".to_owned(), 100, 10));
    }

    /// Schema v12 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v12_matches_snapshot() {
        let dir = TempDir::new("snapshot-v12");
        let conn = migrated(&dir, 12);
        insta::assert_snapshot!("schema_v12", schema_text(&conn));
    }

    /// Spec M3-13, R6: schema v13 indexes the messages with a file by its
    /// hash, with their chat's key, so clearing the cache finds each chat
    /// that showed a file without a scan. Messages without one aren't in it.
    /// The rows stay as they were.
    #[test]
    fn migration_13_indexes_messages_by_their_file() {
        let dir = TempDir::new("v13-messages");
        let mut conn = migrated(&dir, 12);
        let pk = insert_message(&conn, "A");
        conn.execute(
            "UPDATE messages SET media_hash = 'aa11' WHERE pk = ?1",
            [pk],
        )
        .expect("links a file");
        insert_message(&conn, "B");
        MIGRATIONS.to_version(&mut conn, 13).expect("migrates");
        let indexes = keys(&conn, "messages").indexes;
        assert!(
            indexes
                .iter()
                .any(|(name, columns)| name == "messages_by_media_hash"
                    && *columns == owned(&["media_hash", "server_id", "session", "chat_id"])),
            "{indexes:?}"
        );
        let entries: i64 = conn
            .query_row(
                "SELECT count(*) FROM messages INDEXED BY messages_by_media_hash \
                 WHERE media_hash IS NOT NULL",
                [],
                |row| row.get(0),
            )
            .expect("counts");
        assert_eq!(entries, 1, "only the message with a file");
        let kept: (i64, Option<String>) = conn
            .query_row(
                "SELECT count(*), max(media_hash) FROM messages",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("reads");
        assert_eq!(kept, (2, Some("aa11".to_owned())));
    }

    /// Schema v13 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v13_matches_snapshot() {
        let dir = TempDir::new("snapshot-v13");
        let conn = migrated(&dir, 13);
        insta::assert_snapshot!("schema_v13", schema_text(&conn));
    }

    /// Spec M3-17, R3: schema v14 gives chats `avatar_fetched_at`, NULL for
    /// the chats that were there, which have never fetched an avatar. Their
    /// rows stay as they were.
    #[test]
    fn migration_14_gives_chats_when_their_avatar_was_fetched() {
        let dir = TempDir::new("v14-chats");
        let mut conn = migrated(&dir, 13);
        insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO chats (server_id, session, chat_id, kind, avatar_media) \
             VALUES (?1, 'default', '1@c.us', 'contact', 'aa11')",
            [support::server_id(1).to_string()],
        )
        .expect("inserts a chat");
        MIGRATIONS.to_version(&mut conn, 14).expect("migrates");
        assert!(columns(&conn, "chats").contains(&"avatar_fetched_at".to_owned()));
        assert!(
            table_sql(&conn, "chats").contains("avatar_fetched_at INTEGER"),
            "{}",
            table_sql(&conn, "chats")
        );
        let kept: (String, Option<i64>) = conn
            .query_row(
                "SELECT avatar_media, avatar_fetched_at FROM chats",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .expect("reads");
        assert_eq!(kept, ("aa11".to_owned(), None));
    }

    /// Schema v14 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v14_matches_snapshot() {
        let dir = TempDir::new("snapshot-v14");
        let conn = migrated(&dir, 14);
        insta::assert_snapshot!("schema_v14", schema_text(&conn));
    }

    /// Spec M3-22, R2, R8: schema v15 gives groups their invite link and
    /// when the account stopped being a member, NULL for the groups that
    /// were there: their members and rows stay as they were.
    #[test]
    fn migration_15_gives_groups_an_invite_and_when_the_account_left() {
        let dir = TempDir::new("v15-groups");
        let mut conn = migrated(&dir, 14);
        insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO groups (server_id, session, id, subject, fetched_at) \
             VALUES (?1, 'default', '1@g.us', 'Team', 100)",
            [support::server_id(1).to_string()],
        )
        .expect("inserts a group");
        conn.execute(
            "INSERT INTO group_participants (group_pk, participant_id, role) \
             SELECT pk, '2@lid', 'admin' FROM groups",
            [],
        )
        .expect("inserts a member");
        MIGRATIONS.to_version(&mut conn, 15).expect("migrates");
        let groups = columns(&conn, "groups");
        assert!(groups.ends_with(&["invite".to_owned(), "left_at".to_owned()]));
        let sql = table_sql(&conn, "groups");
        assert!(sql.contains("invite TEXT"), "{sql}");
        assert!(sql.contains("left_at INTEGER"), "{sql}");
        let kept: (String, Option<i64>, Option<String>, Option<i64>) = conn
            .query_row(
                "SELECT subject, fetched_at, invite, left_at FROM groups",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .expect("reads");
        assert_eq!(kept, ("Team".to_owned(), Some(100), None, None));
        let members: i64 = conn
            .query_row("SELECT count(*) FROM group_participants", [], |row| {
                row.get(0)
            })
            .expect("counts");
        assert_eq!(members, 1);
    }

    /// Schema v15 is frozen in a snapshot, like the ones before it.
    #[test]
    fn schema_v15_matches_snapshot() {
        let dir = TempDir::new("snapshot-v15");
        let conn = migrated(&dir, 15);
        insta::assert_snapshot!("schema_v15", schema_text(&conn));
    }

    /// One server, session and message, as raw rows. Returns the message pk.
    fn insert_message(conn: &Connection, bare: &str) -> i64 {
        conn.execute(
            "INSERT OR IGNORE INTO servers (id, name, base_url, engine, tier) \
             VALUES (?1, 'S', 'http://localhost:3000', 'UNKNOWN', 'UNKNOWN')",
            [support::server_id(1).to_string()],
        )
        .expect("inserts the server");
        conn.query_row(
            "INSERT INTO messages (server_id, session, chat_id, msg_id, short_id, from_me, ts, kind) \
             VALUES (?1, 'default', '1@c.us', 'false_1@c.us_' || ?2, ?2, 0, 1, 'text') RETURNING pk",
            [support::server_id(1).to_string(), bare.to_owned()],
            |row| row.get(0),
        )
        .expect("inserts the message")
    }

    fn fts_count(conn: &Connection, query: &str) -> i64 {
        conn.query_row(
            "SELECT count(*) FROM messages_fts WHERE messages_fts MATCH ?1",
            [query],
            |row| row.get(0),
        )
        .expect("matches")
    }

    /// Spec M1-11, R3, AC4: a `message_search` row cascades from its message.
    #[test]
    fn message_search_rows_cascade_from_messages() {
        let dir = TempDir::new("v2-cascade");
        let conn = migrated(&dir, 2);
        let mut stmt = conn
            .prepare(
                "SELECT \"from\", \"table\", \"to\", on_delete \
                 FROM pragma_foreign_key_list('message_search')",
            )
            .expect("prepares");
        let links: Vec<(String, String, String, String)> = stmt
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        assert_eq!(
            links,
            [(
                "pk".to_owned(),
                "messages".to_owned(),
                "pk".to_owned(),
                "CASCADE".to_owned()
            )]
        );

        let pk = insert_message(&conn, "A");
        conn.execute(
            "INSERT INTO message_search (pk, body_norm) VALUES (?1, 'hello')",
            [pk],
        )
        .expect("indexes");
        conn.execute("DELETE FROM messages WHERE pk = ?1", [pk])
            .expect("deletes");
        let left: i64 = conn
            .query_row("SELECT count(*) FROM message_search", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(left, 0);
    }

    /// Spec M1-11, R3, AC4: the triggers keep `messages_fts` in step with
    /// `message_search` through inserts, upserts, deletes and cascades, and
    /// FTS5's own integrity check agrees.
    #[test]
    fn message_search_triggers_keep_messages_fts_in_sync() {
        let dir = TempDir::new("v2-triggers");
        let conn = migrated(&dir, 2);
        let one = insert_message(&conn, "ONE");
        let two = insert_message(&conn, "TWO");
        conn.execute(
            "INSERT INTO message_search (pk, sender_name, body_norm, sender_norm) \
             VALUES (?1, 'Sara', 'first words', 'sara'), (?2, NULL, 'second words', '')",
            [one, two],
        )
        .expect("indexes");
        assert_eq!(fts_count(&conn, "words"), 2);
        assert_eq!(fts_count(&conn, "sara"), 1);
        support::fts_integrity_check(&conn);

        conn.execute(
            "INSERT INTO message_search (pk, body_norm) VALUES (?1, 'edited text') \
             ON CONFLICT (pk) DO UPDATE SET body_norm = excluded.body_norm",
            [one],
        )
        .expect("upserts");
        assert_eq!(fts_count(&conn, "first"), 0, "the old text is gone");
        assert_eq!(fts_count(&conn, "edited"), 1);
        assert_eq!(fts_count(&conn, "sara"), 1, "the sender is kept");
        support::fts_integrity_check(&conn);

        conn.execute("DELETE FROM message_search WHERE pk = ?1", [two])
            .expect("deletes");
        assert_eq!(fts_count(&conn, "second"), 0);
        conn.execute("DELETE FROM messages WHERE pk = ?1", [one])
            .expect("cascades");
        assert_eq!(fts_count(&conn, "edited"), 0);
        assert_eq!(fts_count(&conn, "sara"), 0);
        support::fts_integrity_check(&conn);
    }
}
