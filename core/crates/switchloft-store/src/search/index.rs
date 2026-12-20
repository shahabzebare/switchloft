//! Writing `message_search` (spec R3, R4), and rebuilding it when the
//! normalization changes (R2).

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use crate::repo::messages::MessagePk;
use crate::repo::settings;
use crate::search::{
    NORMALIZE_SETTINGS_KEY, NORMALIZE_VERSION, NormalizeOptions, normalize_for_search,
};
use crate::{ReadConn, StoreError, WriteConn};

/// How many messages one rebuild transaction recomputes.
pub(crate) const REBUILD_CHUNK_ROWS: usize = 500;

/// Writes one row. Never `INSERT OR REPLACE`: its implicit delete skips the
/// delete trigger and would leave the old words in `messages_fts`. An
/// unchanged row isn't written at all, so its index entries aren't churned.
const UPSERT: &str = "INSERT INTO message_search (pk, sender_name, body_norm, sender_norm) \
     VALUES (?1, ?2, ?3, ?4) \
     ON CONFLICT (pk) DO UPDATE SET sender_name = excluded.sender_name, \
     body_norm = excluded.body_norm, sender_norm = excluded.sender_norm \
     WHERE message_search.sender_name IS NOT excluded.sender_name \
     OR message_search.body_norm IS NOT excluded.body_norm \
     OR message_search.sender_norm IS NOT excluded.sender_norm";

/// Removes a message's row; the delete trigger takes its words out of
/// `messages_fts`.
const REMOVE: &str = "DELETE FROM message_search WHERE pk = ?1";

/// The sender name indexed for a message.
const SENDER: &str = "SELECT sender_name FROM message_search WHERE pk = ?1";

/// The sender name for a message that absorbed a second copy of itself: its
/// own, or the copy's when it has none. No row when neither is indexed.
const MERGED_SENDER: &str = "SELECT sender_name FROM message_search WHERE pk IN (?1, ?2) \
     ORDER BY sender_name IS NULL, pk = ?2 LIMIT 1";

/// The next rebuild chunk: messages after a row id, with the sender name
/// stored for them (NULL when they have no search row yet).
const REBUILD_CHUNK: &str = "SELECT m.pk, m.body, s.sender_name FROM messages AS m \
     LEFT JOIN message_search AS s ON s.pk = m.pk \
     WHERE m.pk > ?1 ORDER BY m.pk LIMIT ?2";

/// Removes the stored marker before a rebuild changes any row.
const REMOVE_MARKER: &str = "DELETE FROM settings WHERE key = ?1";

/// Indexes a message: stores its body and sender name, normalized with the
/// store's options, in `message_search`, replacing what was indexed for it
/// before. A `None` body or sender name is indexed as empty text, and a
/// `None` sender name is stored as unknown.
///
/// Call it in the same write operation as
/// [`messages::upsert`](crate::repo::messages::upsert), every time a
/// message is stored or edited (spec R4), so a message and its index row
/// commit or roll back together. Pass the body that was stored: a rebuild
/// recomputes the row from `messages.body` and the stored sender name, so
/// any other text would change what is found after the next rebuild.
/// Messages stored without being indexed are only found after a rebuild.
///
/// [`search`](crate::search::search) leaves out messages whose `revoked`
/// flag is set, whatever their row holds. A revoke also takes the row out
/// with [`remove_message`].
///
/// # Errors
///
/// A foreign key violation when no message has `pk`, or any SQLite error.
pub fn index_message(
    conn: &WriteConn<'_>,
    pk: MessagePk,
    body: Option<&str>,
    sender_name: Option<&str>,
) -> Result<(), StoreError> {
    write_row(conn.inner, &conn.search, pk.get(), body, sender_name)
}

/// Indexes a message's body like [`index_message`], and keeps the sender name
/// that is indexed for it: ingest (spec M3-04) knows the text, not the name.
/// A message without a search row gets one without a name.
///
/// # Errors
///
/// A foreign key violation when no message has `pk`, or any SQLite error.
pub fn index_body(
    conn: &WriteConn<'_>,
    pk: MessagePk,
    body: Option<&str>,
) -> Result<(), StoreError> {
    let sender: Option<Option<String>> = conn
        .inner
        .prepare_cached(SENDER)?
        .query_row([pk.get()], |row| row.get(0))
        .optional()?;
    write_row(
        conn.inner,
        &conn.search,
        pk.get(),
        body,
        sender.flatten().as_deref(),
    )
}

/// Takes a message out of the search index: its row in `message_search`,
/// and with it the words `messages_fts` holds for it. For a message deleted
/// for everyone (spec M3-05, R6), whose text is gone.
///
/// # Errors
///
/// Any SQLite error.
pub fn remove_message(conn: &WriteConn<'_>, pk: MessagePk) -> Result<(), StoreError> {
    conn.inner.prepare_cached(REMOVE)?.execute([pk.get()])?;
    Ok(())
}

/// Indexes the message `kept` again after it absorbed `dropped`, a second
/// copy of the same message: `body` is its text now, and the sender name is
/// the copy's when it had none. Call it before `dropped` is deleted, which
/// removes that row from the index.
///
/// When neither was indexed, `kept` stays unindexed.
pub(crate) fn index_merged(
    conn: &WriteConn<'_>,
    kept: MessagePk,
    dropped: MessagePk,
    body: Option<&str>,
) -> Result<(), StoreError> {
    let sender: Option<Option<String>> = conn
        .inner
        .prepare_cached(MERGED_SENDER)?
        .query_row([kept.get(), dropped.get()], |row| row.get(0))
        .optional()?;
    match sender {
        Some(sender) => index_message(conn, kept, body, sender.as_deref()),
        None => Ok(()),
    }
}

/// Normalizes and writes one `message_search` row.
fn write_row(
    conn: &Connection,
    options: &NormalizeOptions,
    pk: i64,
    body: Option<&str>,
    sender_name: Option<&str>,
) -> Result<(), StoreError> {
    let normalize = |text: Option<&str>| {
        text.map(|text| normalize_for_search(text, options))
            .unwrap_or_default()
    };
    conn.prepare_cached(UPSERT)?.execute(rusqlite::params![
        pk,
        sender_name,
        normalize(body),
        normalize(sender_name)
    ])?;
    Ok(())
}

/// What the search index was built with: stored in `settings`, and checked
/// each time the store opens (spec R2).
///
/// Besides the version and the options, it records the Unicode versions of
/// the tables [`normalize_for_search`] uses (the standard library's case
/// tables, unicode-normalization's tables): a toolchain or crate update can
/// change its results without a new [`NORMALIZE_VERSION`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IndexMarker {
    /// [`NORMALIZE_VERSION`].
    pub(crate) version: u32,
    /// The store's options.
    pub(crate) options: NormalizeOptions,
    /// The Unicode version of the standard library's case tables.
    pub(crate) unicode: (u8, u8, u8),
    /// The Unicode version of unicode-normalization's tables.
    pub(crate) unicode_normalization: (u8, u8, u8),
}

impl IndexMarker {
    /// The marker for this build, with `options`.
    pub(crate) fn current(options: NormalizeOptions) -> Self {
        Self {
            version: NORMALIZE_VERSION,
            options,
            unicode: char::UNICODE_VERSION,
            unicode_normalization: unicode_normalization::UNICODE_VERSION,
        }
    }

    /// The marker as it is stored in `settings`.
    pub(crate) fn to_json(self) -> serde_json::Value {
        // Destructured, so a new field or option doesn't compile until it is
        // stored here too: changing it must rebuild the index (R2).
        let Self {
            version,
            options: NormalizeOptions { fold_teh_marbuta },
            unicode,
            unicode_normalization,
        } = self;
        let unicode_version =
            |(major, minor, update): (u8, u8, u8)| format!("{major}.{minor}.{update}");
        serde_json::json!({
            "version": version,
            "fold_teh_marbuta": fold_teh_marbuta,
            "unicode": unicode_version(unicode),
            "unicode_normalization": unicode_version(unicode_normalization),
        })
    }
}

/// What [`ensure_current`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IndexCheck {
    /// The index was built with the marker already.
    Current,
    /// The index was rebuilt: `rows` messages in `chunks` transactions.
    Rebuilt { rows: usize, chunks: usize },
}

/// Rebuilds the search index unless `settings` says it was built with
/// `marker` (spec R2). A missing marker, or one that doesn't decode, counts
/// as different.
///
/// The rebuild recomputes `message_search` from `messages.body` and the
/// stored sender names, [`REBUILD_CHUNK_ROWS`] messages per `BEGIN
/// IMMEDIATE` transaction (giving messages without a search row one), then
/// rebuilds `messages_fts` from it and stores the new marker in one last
/// transaction.
///
/// Before the first chunk, it removes the stored marker in a transaction
/// of its own. If the rebuild stops part way, the index then holds rows
/// from two normalizations and no marker, so the next open rebuilds it
/// again, whatever options it opens with. (Had the old marker stayed,
/// opening with the old options would skip the rebuild and leave the rows
/// already rewritten unfindable.)
///
/// It runs on the writer's connection before the writer thread starts and
/// the readers open (see [`Store::open`](crate::Store::open)), so nothing
/// else writes or reads meanwhile.
pub(crate) fn ensure_current(
    conn: &mut Connection,
    marker: &IndexMarker,
) -> Result<IndexCheck, StoreError> {
    let expected = marker.to_json();
    let stored = match settings::get(
        &ReadConn::with_search(conn, marker.options),
        NORMALIZE_SETTINGS_KEY,
    ) {
        Ok(stored) => stored,
        Err(StoreError::Corrupt { .. }) => None,
        Err(error) => return Err(error),
    };
    if stored.as_ref() == Some(&expected) {
        return Ok(IndexCheck::Current);
    }

    // Autocommit: it commits before the first chunk starts.
    conn.prepare_cached(REMOVE_MARKER)?
        .execute([NORMALIZE_SETTINGS_KEY])?;

    let fetch = i64::try_from(REBUILD_CHUNK_ROWS).unwrap_or(i64::MAX);
    let mut after = i64::MIN;
    let (mut rows, mut chunks) = (0, 0);
    loop {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let chunk: Vec<(i64, Option<String>, Option<String>)> = tx
            .prepare_cached(REBUILD_CHUNK)?
            .query_map(rusqlite::params![after, fetch], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<_, _>>()?;
        let Some(&(last, _, _)) = chunk.last() else {
            break;
        };
        for (pk, body, sender_name) in &chunk {
            write_row(
                &tx,
                &marker.options,
                *pk,
                body.as_deref(),
                sender_name.as_deref(),
            )?;
        }
        tx.commit()?;
        rows += chunk.len();
        chunks += 1;
        after = last;
        if chunk.len() < REBUILD_CHUNK_ROWS {
            break;
        }
    }

    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch("INSERT INTO messages_fts (messages_fts) VALUES ('rebuild')")?;
    settings::set(
        &WriteConn::with_search(&tx, marker.options),
        NORMALIZE_SETTINGS_KEY,
        &expected,
    )?;
    tx.commit()?;
    Ok(IndexCheck::Rebuilt { rows, chunks })
}

#[cfg(test)]
mod tests {
    use rusqlite::ErrorCode;
    use waha_types::ChatId;

    use super::*;
    use crate::repo::messages::{self, Message};
    use crate::repo::{servers, settings};
    use crate::search::{NORMALIZE_SETTINGS_KEY, NORMALIZE_VERSION, normalize_for_search};
    use crate::test_support::{self as support, TempDir};
    use crate::{ReadConn, Store, StoreOptions};

    /// One `message_search` row: sender name, normalized body and sender.
    type SearchRow = (Option<String>, String, String);

    fn search_row(conn: &Connection, pk: MessagePk) -> Option<SearchRow> {
        conn.query_row(
            "SELECT sender_name, body_norm, sender_norm FROM message_search WHERE pk = ?1",
            [pk.get()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()
        .expect("reads")
    }

    fn count(conn: &Connection, sql: &str) -> i64 {
        conn.query_row(sql, [], |row| row.get(0)).expect("counts")
    }

    fn chat() -> ChatId {
        support::chat_id("15550001111")
    }

    /// A migrated connection with server 1's `default` session.
    fn seeded(dir: &TempDir) -> (Connection, waha_types::SessionKey) {
        let conn = support::migrated_conn(dir);
        let key = support::seed_session(&conn);
        (conn, key)
    }

    /// Stores and indexes a message on a plain connection.
    fn store(conn: &Connection, message: &Message, sender: Option<&str>) -> MessagePk {
        support::store_and_index(&WriteConn::new(conn), message, sender).expect("stores")
    }

    /// R4: indexing is part of the write operation that stores the message.
    /// When the operation fails, neither row is kept; when it succeeds, the
    /// message is searchable as soon as the write returns.
    #[tokio::test]
    async fn index_message_is_written_in_the_same_transaction_as_the_message() {
        let dir = TempDir::new("index-same-transaction");
        let store = Store::open(dir.path()).await.expect("opens");
        let key = store.write(support::seed_session_in).await.expect("seeds");
        let failing = support::message_with_body(&key, &chat(), "FAILS", 1, "lost words");
        let error = store
            .write(move |conn| {
                support::store_and_index(conn, &failing, Some("Sara"))?;
                Err::<(), _>(StoreError::NotFound)
            })
            .await
            .expect_err("the operation fails");
        assert!(matches!(error, StoreError::NotFound), "{error:?}");
        let kept = support::message_with_body(&key, &chat(), "KEPT", 2, "kept words");
        let pk = store
            .write(move |conn| support::store_and_index(conn, &kept, Some("Sara")))
            .await
            .expect("stores");

        let (rows, found) = store
            .read(|conn| {
                let rows: (i64, i64) = conn.inner.query_row(
                    "SELECT (SELECT count(*) FROM messages), (SELECT count(*) FROM message_search)",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                Ok((rows, support::search_pks(conn, "words")))
            })
            .await
            .expect("reads");
        assert_eq!(rows, (1, 1), "the failed operation left no rows");
        assert_eq!(found, [pk]);
    }

    /// R4, AC4: indexing a message again replaces its row, and the old text
    /// is no longer found.
    #[test]
    fn reindexing_a_message_replaces_its_search_row() {
        let dir = TempDir::new("index-replaces");
        let (conn, key) = seeded(&dir);
        let message = support::message_with_body(&key, &chat(), "A", 1, "Old Words");
        let pk = store(&conn, &message, Some("Sara"));
        assert_eq!(
            search_row(&conn, pk),
            Some((
                Some("Sara".to_owned()),
                "old words".to_owned(),
                "sara".to_owned()
            ))
        );
        index_message(&WriteConn::new(&conn), pk, Some("New Text"), Some("Omar"))
            .expect("indexes again");
        assert_eq!(
            search_row(&conn, pk),
            Some((
                Some("Omar".to_owned()),
                "new text".to_owned(),
                "omar".to_owned()
            ))
        );
        let read = ReadConn::new(&conn);
        assert_eq!(support::search_pks(&read, "old"), []);
        assert_eq!(support::search_pks(&read, "sara"), []);
        assert_eq!(support::search_pks(&read, "new"), [pk]);
        assert_eq!(support::search_pks(&read, "omar"), [pk]);
        assert_eq!(count(&conn, "SELECT count(*) FROM message_search"), 1);
        support::fts_integrity_check(&conn);
    }

    /// Spec M3-04: a new body is indexed with the sender name that was
    /// indexed before, and the old text is no longer found. A message
    /// without a search row gets one without a name.
    #[test]
    fn index_body_keeps_the_indexed_sender_name() {
        let dir = TempDir::new("index-body");
        let (conn, key) = seeded(&dir);
        let message = support::message_with_body(&key, &chat(), "A", 1, "Old Words");
        let pk = store(&conn, &message, Some("Sara"));
        index_body(&WriteConn::new(&conn), pk, Some("New Text")).expect("indexes again");
        assert_eq!(
            search_row(&conn, pk),
            Some((
                Some("Sara".to_owned()),
                "new text".to_owned(),
                "sara".to_owned()
            ))
        );
        let read = ReadConn::new(&conn);
        assert_eq!(support::search_pks(&read, "old"), []);
        assert_eq!(support::search_pks(&read, "new"), [pk]);
        assert_eq!(support::search_pks(&read, "sara"), [pk]);

        let unindexed = support::message_with_body(&key, &chat(), "B", 2, "unused");
        let other = messages::upsert(&WriteConn::new(&conn), &unindexed).expect("stores");
        index_body(&WriteConn::new(&conn), other, Some("Fresh Words")).expect("indexes");
        assert_eq!(
            search_row(&conn, other),
            Some((None, "fresh words".to_owned(), String::new()))
        );
        support::fts_integrity_check(&conn);
    }

    /// Spec M3-05, R6: removing a message takes its row and its words out of
    /// the index; other messages stay found.
    #[test]
    fn remove_message_takes_its_row_and_words_out() {
        let dir = TempDir::new("remove-message");
        let (conn, key) = seeded(&dir);
        let gone = store(
            &conn,
            &support::message_with_body(&key, &chat(), "A", 1, "secret words"),
            Some("Sara"),
        );
        let kept = store(
            &conn,
            &support::message_with_body(&key, &chat(), "B", 2, "other words"),
            Some("Sara"),
        );
        remove_message(&WriteConn::new(&conn), gone).expect("removes");
        assert_eq!(search_row(&conn, gone), None);
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM messages_fts WHERE messages_fts MATCH 'secret'"
            ),
            0
        );
        let read = ReadConn::new(&conn);
        assert_eq!(support::search_pks(&read, "words"), [kept]);
        support::fts_integrity_check(&conn);
    }

    /// R4: a message without text or without a sender name is indexed with
    /// empty text, and the sender name is stored as given.
    #[test]
    fn index_message_without_body_or_sender_indexes_empty_text() {
        let dir = TempDir::new("index-empty");
        let (conn, key) = seeded(&dir);
        let message = Message {
            body: None,
            ..support::message(&key, &chat(), "MEDIA", 1)
        };
        let pk = store(&conn, &message, None);
        assert_eq!(
            search_row(&conn, pk),
            Some((None, String::new(), String::new()))
        );
        support::fts_integrity_check(&conn);
    }

    /// R3, R4: `message_search` rows belong to a message.
    #[test]
    fn index_message_for_a_missing_message_fails_with_a_foreign_key_error() {
        let dir = TempDir::new("index-missing");
        let (conn, _key) = seeded(&dir);
        let error = index_message(
            &WriteConn::new(&conn),
            MessagePk::new(404),
            Some("text"),
            None,
        )
        .expect_err("no such message");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
        assert_eq!(count(&conn, "SELECT count(*) FROM message_search"), 0);
    }

    /// R4: indexing the same text again writes nothing, so the FTS5 index
    /// isn't churned when WAHA delivers a message twice.
    #[test]
    fn an_unchanged_reindex_does_not_touch_the_fts_index() {
        let dir = TempDir::new("index-unchanged");
        let (conn, key) = seeded(&dir);
        let message = support::message_with_body(&key, &chat(), "A", 1, "same text");
        let pk = store(&conn, &message, Some("Sara"));
        let before = conn.total_changes();
        index_message(&WriteConn::new(&conn), pk, Some("same text"), Some("Sara"))
            .expect("indexes again");
        assert_eq!(
            conn.total_changes(),
            before,
            "no row of message_search or messages_fts changed"
        );
        support::fts_integrity_check(&conn);
    }

    /// AC4, R3: a deleted message disappears from results, whether its row
    /// is deleted directly or through its server's cascade.
    #[tokio::test]
    async fn deleted_message_disappears_from_results() {
        let dir = TempDir::new("index-deleted");
        let store = Store::open(dir.path()).await.expect("opens");
        let (one, two) = store
            .write(|conn| {
                let key = support::seed_session_in(conn)?;
                let one = support::store_and_index(
                    conn,
                    &support::message_with_body(&key, &chat(), "ONE", 1, "doomed hello"),
                    Some("Sara"),
                )?;
                let two = support::store_and_index(
                    conn,
                    &support::message_with_body(&key, &chat(), "TWO", 2, "hello again"),
                    Some("Sara"),
                )?;
                Ok((one, two))
            })
            .await
            .expect("seeds");
        let found =
            |text: &'static str| store.read(move |conn| Ok(support::search_pks(conn, text)));
        assert_eq!(found("hello").await.expect("searches"), [two, one]);

        store
            .write(move |conn| {
                conn.inner
                    .execute("DELETE FROM messages WHERE pk = ?1", [one.get()])?;
                Ok(())
            })
            .await
            .expect("deletes");
        assert_eq!(found("hello").await.expect("searches"), [two]);
        assert_eq!(found("doomed").await.expect("searches"), []);

        store
            .write(|conn| servers::delete(conn, support::server_id(1)))
            .await
            .expect("deletes the server");
        assert_eq!(found("hello").await.expect("searches"), []);
        assert_eq!(found("sara").await.expect("searches"), []);
        // The integrity check is an FTS5 command, so it runs on the writer.
        store
            .write(|conn| {
                support::fts_integrity_check(conn.inner);
                Ok(())
            })
            .await
            .expect("checks");
    }

    /// AC4, R4: after an edit is stored and indexed, the message is found
    /// by its new text and not by its old.
    #[tokio::test]
    async fn edited_body_is_found_by_its_new_text_and_not_its_old() {
        let dir = TempDir::new("index-edited");
        let store = Store::open(dir.path()).await.expect("opens");
        let key = store.write(support::seed_session_in).await.expect("seeds");
        let original = support::message_with_body(&key, &chat(), "A", 1, "see you at nine");
        let edited = Message {
            edited_at: Some(5),
            ..support::message_with_body(&key, &chat(), "A", 1, "see you at ten")
        };
        let pk = store
            .write(move |conn| support::store_and_index(conn, &original, Some("Sara")))
            .await
            .expect("stores");
        let again = store
            .write(move |conn| support::store_and_index(conn, &edited, Some("Sara")))
            .await
            .expect("stores the edit");
        assert_eq!(again, pk, "the edit keeps the row");
        let (ten, nine) = store
            .read(|conn| {
                Ok((
                    support::search_pks(conn, "ten"),
                    support::search_pks(conn, "nine"),
                ))
            })
            .await
            .expect("searches");
        assert_eq!(ten, [pk]);
        assert_eq!(nine, []);
    }

    /// Writes a body_norm that no normalization would give, so a test can
    /// see whether a rebuild recomputed it.
    fn plant_stale_text(conn: &Connection) {
        conn.execute("UPDATE message_search SET body_norm = 'stale ' || pk", [])
            .expect("plants stale text");
    }

    fn marker_json(conn: &Connection) -> Option<serde_json::Value> {
        settings::get(&ReadConn::new(conn), NORMALIZE_SETTINGS_KEY).expect("reads the marker")
    }

    /// Three messages, indexed and then given stale text, with the current
    /// marker stored.
    fn stale_index(dir: &TempDir) -> (Connection, Vec<MessagePk>) {
        let (mut conn, key) = seeded(dir);
        let pks = [
            ("A", 1, "Café au lait"),
            ("B", 2, "مُحَمَّد هنا"),
            ("C", 3, "أحمد هناك"),
        ]
        .iter()
        .map(|(bare, ts, body)| {
            store(
                &conn,
                &support::message_with_body(&key, &chat(), bare, *ts, body),
                Some("Sara"),
            )
        })
        .collect();
        ensure_current(
            &mut conn,
            &IndexMarker::current(NormalizeOptions::default()),
        )
        .expect("writes the marker");
        plant_stale_text(&conn);
        (conn, pks)
    }

    /// AC5, R2: a new NORMALIZE_VERSION rebuilds the index, and searches give
    /// the right messages again.
    #[test]
    fn bumping_normalize_version_rebuilds_the_index() {
        let dir = TempDir::new("rebuild-version");
        let (mut conn, pks) = stale_index(&dir);
        let read = ReadConn::new(&conn);
        assert_eq!(support::search_pks(&read, "stale").len(), 3);
        let bumped = IndexMarker {
            version: NORMALIZE_VERSION + 1,
            ..IndexMarker::current(NormalizeOptions::default())
        };
        assert_eq!(
            ensure_current(&mut conn, &bumped).expect("rebuilds"),
            IndexCheck::Rebuilt { rows: 3, chunks: 1 }
        );
        let read = ReadConn::new(&conn);
        assert_eq!(support::search_pks(&read, "stale"), []);
        assert_eq!(support::search_pks(&read, "cafe"), [pks[0]]);
        assert_eq!(support::search_pks(&read, "محمد"), [pks[1]]);
        assert_eq!(support::search_pks(&read, "احمد"), [pks[2]]);
        assert_eq!(support::search_pks(&read, "sara"), [pks[2], pks[1], pks[0]]);
        assert_eq!(
            marker_json(&conn).and_then(|m| m.get("version").cloned()),
            Some(serde_json::json!(NORMALIZE_VERSION + 1))
        );
        support::fts_integrity_check(&conn);
    }

    /// R2: the same version and options leave the index alone.
    #[test]
    fn an_unchanged_version_and_options_skip_the_rebuild() {
        let dir = TempDir::new("rebuild-skip");
        let (mut conn, _pks) = stale_index(&dir);
        assert_eq!(
            ensure_current(
                &mut conn,
                &IndexMarker::current(NormalizeOptions::default())
            )
            .expect("checks"),
            IndexCheck::Current
        );
        assert_eq!(support::search_pks(&ReadConn::new(&conn), "stale").len(), 3);
    }

    /// R2: a new Unicode version in either table source changes what the
    /// normalization gives, so it rebuilds too.
    #[test]
    fn a_new_unicode_version_rebuilds_the_index() {
        let current = IndexMarker::current(NormalizeOptions::default());
        for marker in [
            IndexMarker {
                unicode: (99, 0, 0),
                ..current
            },
            IndexMarker {
                unicode_normalization: (99, 0, 0),
                ..current
            },
        ] {
            let dir = TempDir::new("rebuild-unicode");
            let (mut conn, _pks) = stale_index(&dir);
            assert_eq!(
                ensure_current(&mut conn, &marker).expect("rebuilds"),
                IndexCheck::Rebuilt { rows: 3, chunks: 1 },
                "{marker:?}"
            );
            assert_eq!(support::search_pks(&ReadConn::new(&conn), "stale"), []);
        }
    }

    /// AC5, R2: opening a store whose marker names an older version rebuilds
    /// the index before `open` returns.
    #[tokio::test]
    async fn reopening_with_an_older_stored_version_rebuilds_on_open() {
        let dir = TempDir::new("rebuild-on-open");
        let pks = {
            let (conn, pks) = stale_index(&dir);
            let mut older = IndexMarker::current(NormalizeOptions::default()).to_json();
            older["version"] = serde_json::json!(0);
            settings::set(&WriteConn::new(&conn), NORMALIZE_SETTINGS_KEY, &older)
                .expect("plants an older marker");
            pks
        };
        let store = Store::open(dir.path()).await.expect("opens");
        let (stale, cafe, marker) = store
            .read(|conn| {
                Ok((
                    support::search_pks(conn, "stale"),
                    support::search_pks(conn, "CAFE"),
                    settings::get(conn, NORMALIZE_SETTINGS_KEY)?,
                ))
            })
            .await
            .expect("reads");
        assert_eq!(stale, []);
        assert_eq!(cafe, [pks[0]]);
        assert_eq!(
            marker,
            Some(IndexMarker::current(NormalizeOptions::default()).to_json())
        );
    }

    /// AC5, R2: opening with other options rebuilds with them: with teh
    /// marbuta folding on, `مدرسه` finds `مدرسة`.
    #[tokio::test]
    async fn changing_normalize_options_rebuilds_the_index() {
        let dir = TempDir::new("rebuild-options");
        let store = Store::open(dir.path()).await.expect("opens");
        let pk = store
            .write(|conn| {
                let key = support::seed_session_in(conn)?;
                support::store_and_index(
                    conn,
                    &support::message_with_body(&key, &chat(), "A", 1, "مدرسة البنات"),
                    None,
                )
            })
            .await
            .expect("stores");
        let heh = store
            .read(|conn| Ok(support::search_pks(conn, "مدرسه")))
            .await
            .expect("searches");
        assert_eq!(heh, [], "folding is off by default");
        drop(store);

        let folding = NormalizeOptions {
            fold_teh_marbuta: true,
        };
        let store = Store::open_with(
            dir.path(),
            StoreOptions {
                search: folding,
                ..StoreOptions::default()
            },
        )
        .await
        .expect("reopens");
        let (heh, teh, marker) = store
            .read(|conn| {
                Ok((
                    support::search_pks(conn, "مدرسه"),
                    support::search_pks(conn, "مدرسة"),
                    settings::get(conn, NORMALIZE_SETTINGS_KEY)?,
                ))
            })
            .await
            .expect("searches");
        assert_eq!(heh, [pk]);
        assert_eq!(teh, [pk]);
        assert_eq!(marker, Some(IndexMarker::current(folding).to_json()));
    }

    /// R2: the rebuild recomputes 500 messages per transaction.
    #[test]
    fn rebuild_recomputes_in_chunks_of_500() {
        let dir = TempDir::new("rebuild-chunks");
        let (mut conn, key) = seeded(&dir);
        conn.execute_batch("BEGIN").expect("begins");
        for n in 0..1201 {
            let message =
                support::message_with_body(&key, &chat(), &format!("M{n:05}"), n, "hello");
            store(&conn, &message, None);
        }
        conn.execute_batch("COMMIT").expect("commits");
        plant_stale_text(&conn);
        assert_eq!(REBUILD_CHUNK_ROWS, 500);
        assert_eq!(
            ensure_current(
                &mut conn,
                &IndexMarker::current(NormalizeOptions::default())
            )
            .expect("rebuilds"),
            IndexCheck::Rebuilt {
                rows: 1201,
                chunks: 3
            }
        );
        assert_eq!(
            count(
                &conn,
                "SELECT count(*) FROM message_search WHERE body_norm = 'hello'"
            ),
            1201
        );
        support::fts_integrity_check(&conn);
    }

    /// R2: a rebuild that stops after a chunk has committed leaves rows
    /// normalized with the new options. Opening again with the old options
    /// must redo it: if the old marker survived, the open would skip the
    /// rebuild and those rows would stay unfindable with the old options.
    #[tokio::test]
    async fn an_interrupted_rebuild_is_redone_when_reopened_with_the_old_options() {
        let dir = TempDir::new("rebuild-interrupted");
        let total = REBUILD_CHUNK_ROWS + 1;
        {
            let (mut conn, key) = seeded(&dir);
            conn.execute_batch("BEGIN").expect("begins");
            let pks: Vec<MessagePk> = (0..total)
                .map(|n| {
                    let ts = i64::try_from(n).expect("fits");
                    let message =
                        support::message_with_body(&key, &chat(), &format!("M{n:05}"), ts, "مدرسة");
                    store(&conn, &message, None)
                })
                .collect();
            conn.execute_batch("COMMIT").expect("commits");
            ensure_current(
                &mut conn,
                &IndexMarker::current(NormalizeOptions::default()),
            )
            .expect("stores the marker for folding off");

            // Stops the rebuild in its second chunk, after the first has
            // committed. A temporary trigger goes away with the connection,
            // as a crash would leave things.
            let last = pks.last().expect("has messages").get();
            conn.execute_batch(&format!(
                "CREATE TEMP TRIGGER interrupt BEFORE UPDATE ON message_search \
                 WHEN NEW.pk = {last} BEGIN SELECT RAISE(ABORT, 'interrupted'); END"
            ))
            .expect("plants the interruption");
            let folding = NormalizeOptions {
                fold_teh_marbuta: true,
            };
            ensure_current(&mut conn, &IndexMarker::current(folding))
                .expect_err("the rebuild stops in its second chunk");
            assert_eq!(
                count(
                    &conn,
                    "SELECT count(*) FROM message_search WHERE body_norm = 'مدرسه'"
                ),
                i64::try_from(REBUILD_CHUNK_ROWS).expect("fits"),
                "the first chunk committed with folding on"
            );
        }

        let store = Store::open(dir.path())
            .await
            .expect("reopens with folding off");
        let (found, folded) = store
            .read(|conn| {
                let folded: i64 = conn.inner.query_row(
                    "SELECT count(*) FROM message_search WHERE body_norm = 'مدرسه'",
                    [],
                    |row| row.get(0),
                )?;
                Ok((support::search_pks(conn, "مدرسة").len(), folded))
            })
            .await
            .expect("reads");
        assert_eq!(folded, 0, "no row is left normalized with folding on");
        assert_eq!(found, crate::repo::MAX_PAGE_LIMIT, "a full page of hits");
    }

    /// R2, R3: messages stored before they had a search row (or by a caller
    /// that forgot to index them) get one from the rebuild.
    #[test]
    fn rebuild_backfills_messages_without_a_search_row() {
        let dir = TempDir::new("rebuild-backfill");
        let (mut conn, key) = seeded(&dir);
        let message = support::message_with_body(&key, &chat(), "A", 1, "Unindexed Words");
        let pk = messages::upsert(&WriteConn::new(&conn), &message).expect("stores");
        assert_eq!(search_row(&conn, pk), None);
        ensure_current(
            &mut conn,
            &IndexMarker::current(NormalizeOptions::default()),
        )
        .expect("rebuilds");
        assert_eq!(
            search_row(&conn, pk),
            Some((None, "unindexed words".to_owned(), String::new()))
        );
        assert_eq!(
            support::search_pks(&ReadConn::new(&conn), "unindexed"),
            [pk]
        );
    }

    /// R2: a marker that isn't JSON rebuilds the index instead of keeping
    /// the store from opening.
    #[test]
    fn an_unreadable_marker_rebuilds_instead_of_failing_open() {
        let dir = TempDir::new("rebuild-unreadable");
        let (mut conn, _pks) = stale_index(&dir);
        conn.execute(
            "UPDATE settings SET value_json = 'not json' WHERE key = ?1",
            [NORMALIZE_SETTINGS_KEY],
        )
        .expect("damages the marker");
        assert_eq!(
            ensure_current(
                &mut conn,
                &IndexMarker::current(NormalizeOptions::default())
            )
            .expect("rebuilds"),
            IndexCheck::Rebuilt { rows: 3, chunks: 1 }
        );
        assert_eq!(
            marker_json(&conn),
            Some(IndexMarker::current(NormalizeOptions::default()).to_json())
        );
    }

    /// R2, R4: indexing and the rebuild compute the same row from the same
    /// message, so a rebuild never changes what is searchable. (Callers must
    /// pass the stored body to [`index_message`].)
    #[test]
    fn index_message_and_a_rebuild_write_the_same_row() {
        let dir = TempDir::new("rebuild-same-row");
        let (mut conn, key) = seeded(&dir);
        let options = NormalizeOptions {
            fold_teh_marbuta: true,
        };
        let bodies = ["مُحَمَّد في المدرسة", "CAFÉ\u{0}crème", "", "ﻻ مـرحبا"];
        let mut indexed = Vec::new();
        for (n, body) in bodies.iter().enumerate() {
            let message = support::message_with_body(&key, &chat(), &format!("M{n}"), 1, body);
            let pk = messages::upsert(&WriteConn::new(&conn), &message).expect("stores");
            index_message(
                &WriteConn::with_search(&conn, options),
                pk,
                Some(body),
                Some("Ahmad Ali"),
            )
            .expect("indexes");
            let row = search_row(&conn, pk).expect("indexed");
            assert_eq!(row.1, normalize_for_search(body, &options));
            indexed.push((pk, row));
        }
        conn.execute(
            "UPDATE message_search SET body_norm = 'x', sender_norm = 'y'",
            [],
        )
        .expect("plants stale text");
        let marker = IndexMarker::current(options);
        ensure_current(&mut conn, &marker).expect("rebuilds");
        for (pk, row) in indexed {
            assert_eq!(search_row(&conn, pk), Some(row));
        }
        support::fts_integrity_check(&conn);
    }
}
