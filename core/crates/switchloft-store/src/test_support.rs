//! Test helpers: temp folders, migrated connections and row builders.
//!
//! Test databases live under the system temp folder, never in the repo: the
//! repo may sit in a synced folder where SQLite files don't behave.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use rusqlite::Connection;
use waha_types::{ChatId, Engine, MessageId, ServerId, SessionKey, SessionStatus, Tier};

use crate::conn::open_writer;
use crate::migrations::MIGRATIONS;
use crate::repo::chats::Chat;
use crate::repo::messages::{Message, MessagePk};
use crate::repo::servers::{self, Server};
use crate::repo::sessions::{self, Session};
use crate::repo::settings;
use crate::search::{self, SearchQuery};
use crate::{ReadConn, STORE_FILE_NAME, StoreError, WriteConn};

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop. Removal
/// errors are ignored: on Windows the writer thread can still hold the
/// files for a moment after the store is dropped.
pub(crate) struct TempDir(PathBuf);

impl TempDir {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-store-{name}-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A writer connection on a fresh, migrated `store.db` in `dir`.
pub(crate) fn migrated_conn(dir: &TempDir) -> Connection {
    let mut conn = open_writer(&dir.path().join(STORE_FILE_NAME)).expect("opens");
    MIGRATIONS.to_latest(&mut conn).expect("migrates");
    conn
}

/// A fixed server id: `n` as a 26-digit ULID.
pub(crate) fn server_id(n: u8) -> ServerId {
    format!("{n:026}").parse().expect("a valid ULID")
}

/// A server with only the required columns set.
pub(crate) fn server(n: u8) -> Server {
    Server {
        id: server_id(n),
        name: format!("Server {n}"),
        base_url: format!("http://localhost:{}", 3000 + u16::from(n)),
        engine: Engine::Unknown,
        version: None,
        tier: Tier::Unknown,
        worker_id: None,
        key_ref: None,
        key_scope: None,
        tls_mode: None,
        insecure_http: false,
        ssh_profile_id: None,
        last_seen_at: None,
    }
}

pub(crate) fn session_key(server: ServerId, name: &str) -> SessionKey {
    SessionKey {
        server,
        name: name.to_owned(),
    }
}

/// A session with only the required columns set.
pub(crate) fn session(key: SessionKey) -> Session {
    Session {
        key,
        status: SessionStatus::Stopped,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
        me_pushname: None,
        metadata_json: None,
        config_json: None,
        config_hash: None,
        color: None,
        last_activity_at: None,
        me_jid: None,
        assigned_worker: None,
        me_restrictions_json: None,
    }
}

/// Server 1 and its `default` session, inside a write operation.
pub(crate) fn seed_session_in(conn: &WriteConn<'_>) -> Result<SessionKey, StoreError> {
    servers::insert(conn, &server(1))?;
    let key = session_key(server_id(1), "default");
    sessions::upsert(conn, &session(key.clone()))?;
    Ok(key)
}

/// Server 1 and its `default` session, on a plain connection.
pub(crate) fn seed_session(conn: &Connection) -> SessionKey {
    seed_session_in(&WriteConn::new(conn)).expect("seeds")
}

/// A contact chat id for a phone number.
pub(crate) fn chat_id(number: &str) -> ChatId {
    ChatId::parse(&format!("{number}@c.us")).expect("a valid chat id")
}

/// A chat id for someone known by their LID.
pub(crate) fn lid(number: &str) -> ChatId {
    ChatId::parse(&format!("{number}@lid")).expect("a valid chat id")
}

/// A chat with only the required columns set.
pub(crate) fn chat(session: &SessionKey, chat_id: &ChatId, last_ts: i64) -> Chat {
    Chat {
        session: session.clone(),
        chat_id: chat_id.clone(),
        name: None,
        avatar_media: None,
        last_msg_pk: None,
        last_ts,
        unread: 0,
        unread_mentions: 0,
        archived: false,
        pinned: false,
        muted_until: None,
        draft: None,
        raw_json: None,
    }
}

/// An incoming text message `false_{chat}_{bare}`.
pub(crate) fn message(session: &SessionKey, chat_id: &ChatId, bare: &str, ts: i64) -> Message {
    Message {
        session: session.clone(),
        chat_id: chat_id.clone(),
        id: MessageId::parse(&format!("false_{chat_id}_{bare}")).expect("a valid message id"),
        temp_id: None,
        sender_id: Some(chat_id.clone()),
        ts,
        kind: "text".to_owned(),
        body: Some(format!("body {bare}")),
        has_media: false,
        media_hash: None,
        quoted_msg_id: None,
        quoted_body: None,
        ack: None,
        edited_at: None,
        revoked: false,
        source: None,
        extra_json: None,
        raw_json: None,
    }
}

/// [`message`] with `body` as its text.
pub(crate) fn message_with_body(
    session: &SessionKey,
    chat_id: &ChatId,
    bare: &str,
    ts: i64,
    body: &str,
) -> Message {
    Message {
        body: Some(body.to_owned()),
        ..message(session, chat_id, bare, ts)
    }
}

/// Stores the message and indexes its body and `sender`, as ingest will:
/// both in the same write operation. Returns the message's row id.
pub(crate) fn store_and_index(
    conn: &WriteConn<'_>,
    message: &Message,
    sender: Option<&str>,
) -> Result<MessagePk, StoreError> {
    let pk = crate::repo::messages::upsert(conn, message)?;
    search::index_message(conn, pk, message.body.as_deref(), sender)?;
    Ok(pk)
}

/// The row ids `text` finds, newest first, in one page of up to 500.
pub(crate) fn search_pks(conn: &ReadConn<'_>, text: &str) -> Vec<MessagePk> {
    search::search(conn, &SearchQuery::new(text, crate::repo::MAX_PAGE_LIMIT))
        .expect("searches")
        .items
        .into_iter()
        .map(|hit| hit.pk)
        .collect()
}

/// FTS5's own check that `messages_fts` matches `message_search`, its
/// content table. Panics when it doesn't.
pub(crate) fn fts_integrity_check(conn: &Connection) {
    conn.execute(
        "INSERT INTO messages_fts (messages_fts, rank) VALUES ('integrity-check', 1)",
        [],
    )
    .expect("messages_fts matches message_search");
}

/// Stores `true` under `key` in `settings`.
pub(crate) fn insert_setting(conn: &WriteConn<'_>, key: &str) -> Result<(), StoreError> {
    settings::set(conn, key, &serde_json::Value::Bool(true))
}

/// One raw row in every table that cascades from the server.
pub(crate) fn fill_every_child_table(conn: &Connection, server: ServerId) {
    let id = server.to_string();
    conn.execute_batch(&format!(
        "INSERT INTO sessions (server_id, name, status) VALUES ('{id}', 'default', 'WORKING');
         INSERT INTO chats (server_id, session, chat_id, kind) VALUES ('{id}', 'default', '1@c.us', 'contact');
         INSERT INTO chat_aliases (server_id, session, alias_id, chat_id) VALUES ('{id}', 'default', '9@lid', '1@c.us');
         INSERT INTO messages (server_id, session, chat_id, msg_id, short_id, from_me, ts, kind)
             VALUES ('{id}', 'default', '1@c.us', 'false_1@c.us_A', 'A', 0, 1, 'text');
         INSERT INTO reactions (message_pk, sender_id, emoji)
             VALUES ((SELECT pk FROM messages WHERE server_id = '{id}'), '1@c.us', 'x');
         INSERT INTO receipts (message_pk, participant, ack)
             VALUES ((SELECT pk FROM messages WHERE server_id = '{id}'), '1@c.us', 3);
         INSERT INTO contacts (server_id, session, id) VALUES ('{id}', 'default', '1@c.us');
         INSERT INTO groups (server_id, session, id) VALUES ('{id}', 'default', '2@g.us');
         INSERT INTO group_participants (group_pk, participant_id)
             VALUES ((SELECT pk FROM groups WHERE server_id = '{id}'), '1@c.us');
         INSERT INTO labels (server_id, session, id, name) VALUES ('{id}', 'default', '1', 'New');
         INSERT INTO chat_labels (chat_pk, label_pk)
             VALUES ((SELECT pk FROM chats WHERE server_id = '{id}'), (SELECT pk FROM labels WHERE server_id = '{id}'));
         INSERT INTO outbox (temp_id, server_id, session, chat_id, kind, payload_json, state, created_at)
             VALUES ('tmp-{id}', '{id}', 'default', '1@c.us', 'text', '{{}}', 'queued', 1);
         INSERT INTO sync_state (server_id, session) VALUES ('{id}', 'default');"
    ))
    .expect("fills the child tables");
    // Schema v2 (spec M1-11) adds message_search. The v1 schema tests use
    // this helper too, so it is filled only when the table exists.
    let has_search: bool = conn
        .query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'message_search'",
            [],
            |row| row.get(0),
        )
        .expect("reads the schema");
    if has_search {
        conn.execute(
            "INSERT INTO message_search (pk, sender_name, body_norm, sender_norm) \
             VALUES ((SELECT pk FROM messages WHERE server_id = ?1), 'Sara', 'body', 'sara')",
            [&id],
        )
        .expect("fills message_search");
    }
    // Schema v5 (spec M1-15b) adds session_accounts.
    let has_accounts: bool = conn
        .query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'session_accounts'",
            [],
            |row| row.get(0),
        )
        .expect("reads the schema");
    if has_accounts {
        conn.execute(
            "INSERT INTO session_accounts (server_id, name, session, pn) \
             VALUES (?1, 'old', 'old', '1@c.us')",
            [&id],
        )
        .expect("fills session_accounts");
    }
    // Schema v6 (spec M2-03) adds session_status_history.
    let has_history: bool = conn
        .query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'session_status_history'",
            [],
            |row| row.get(0),
        )
        .expect("reads the schema");
    if has_history {
        conn.execute(
            "INSERT INTO session_status_history (server_id, session, status, ts_ms, source) \
             VALUES (?1, 'default', 'WORKING', 1, 'event')",
            [&id],
        )
        .expect("fills session_status_history");
    }
    // Schema v7 (spec M2-03b) adds deleted_sessions. A deleted session has
    // no row in sessions, so the mark is another session's.
    let has_deleted: bool = conn
        .query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'deleted_sessions'",
            [],
            |row| row.get(0),
        )
        .expect("reads the schema");
    if has_deleted {
        conn.execute(
            "INSERT INTO deleted_sessions (server_id, name, deleted_at) VALUES (?1, 'gone', 1)",
            [&id],
        )
        .expect("fills deleted_sessions");
    }
    // Schema v10 (spec M3-07b) adds uncounted_messages, which hangs off a
    // message.
    let has_uncounted: bool = conn
        .query_row(
            "SELECT count(*) > 0 FROM sqlite_master WHERE name = 'uncounted_messages'",
            [],
            |row| row.get(0),
        )
        .expect("reads the schema");
    if has_uncounted {
        conn.execute(
            "INSERT INTO uncounted_messages (message_pk) \
             VALUES ((SELECT pk FROM messages WHERE server_id = ?1))",
            [&id],
        )
        .expect("fills uncounted_messages");
    }
}

/// `EXPLAIN QUERY PLAN` for `sql`, one step per line.
pub(crate) fn query_plan(conn: &Connection, sql: &str) -> String {
    let mut stmt = conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
        .expect("prepares");
    let nulls = vec![rusqlite::types::Null; stmt.parameter_count()];
    let steps: Vec<String> = stmt
        .query_map(rusqlite::params_from_iter(nulls), |row| {
            row.get::<_, String>(3)
        })
        .expect("queries")
        .collect::<Result<_, _>>()
        .expect("reads");
    steps.join("\n")
}
