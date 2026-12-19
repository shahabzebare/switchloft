//! `switchloft-store`: SQLite store: schema, migrations, the batched writer task, read pool, repositories and FTS5 search.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.
//!
//! [`Store::open`] opens (or creates) `<app data dir>/store.db`, migrates it
//! to the latest schema, starts one writer thread and opens a small pool of
//! read-only connections (Plan §4.5, §2 Threading). Every write goes through
//! [`Store::write`] and every read through [`Store::read`]; the functions in
//! [`repo`] and [`search`] run inside them.
//!
//! [`search`] keeps a full-text index of message bodies and sender names
//! (spec M1-11). Opening the store rebuilds it when the search normalization
//! or its options changed since it was built.
//!
//! **Privacy:** the store holds message history, phone numbers and names.
//! It never logs row values, and its errors never repeat them. Never log the
//! `Debug` output of a repository row at `info` or above.

#![warn(missing_docs)]

mod conn;
mod error;
mod migrations;
mod pool;
pub mod repo;
pub mod search;
#[cfg(test)]
mod test_support;
mod writer;

use std::fmt;
use std::future::Future;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::{mpsc, oneshot};

pub use conn::{ReadConn, WriteConn};
pub use error::StoreError;
pub use migrations::SCHEMA_VERSION;

use pool::ReadPool;
use writer::{WriteOp, WriterConfig};

/// The database file's name inside the app data dir (Plan §4.5).
pub const STORE_FILE_NAME: &str = "store.db";

/// How many read-only connections the pool keeps: 2 to 4, 3 by default
/// (spec R7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReaderCount(u8);

impl ReaderCount {
    /// The fewest readers.
    pub const MIN: u8 = 2;
    /// The most readers.
    pub const MAX: u8 = 4;

    /// The count, or `None` outside 2 to 4.
    pub const fn new(count: u8) -> Option<Self> {
        if count >= Self::MIN && count <= Self::MAX {
            Some(Self(count))
        } else {
            None
        }
    }

    /// The count.
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl Default for ReaderCount {
    /// 3 readers.
    fn default() -> Self {
        Self(3)
    }
}

/// Options for [`Store::open_with`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreOptions {
    /// The read pool's size.
    pub readers: ReaderCount,
    /// How search text is normalized (spec M1-11, R2). Every write and read
    /// uses these: indexing and querying never take options of their own.
    /// When they differ from the ones the index was built with, opening
    /// rebuilds the index.
    pub search: search::NormalizeOptions,
}

/// The store: one batching writer and a read-only pool over `store.db`.
///
/// Clones are cheap and share the writer and the pool. When the last clone
/// is dropped, the writer commits its open batch, answers its callers and
/// stops.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

struct Inner {
    writer: mpsc::Sender<WriteOp>,
    readers: Arc<ReadPool>,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store")
            .field("readers", &self.inner.readers.size())
            .finish_non_exhaustive()
    }
}

impl Store {
    /// Opens or creates `store.db` in `data_dir`, creating the folder if
    /// needed, and migrates it before returning (spec R1). Uses
    /// [`StoreOptions::default`].
    ///
    /// When the search index was built with another normalization version or
    /// other options, it is rebuilt before this returns (spec M1-11, R2):
    /// rare, but on a large store it takes a while.
    ///
    /// # Errors
    ///
    /// [`StoreError::Io`] when the folder can't be created,
    /// [`StoreError::Migration`] when a migration fails or the file has a
    /// newer schema than this build, or any SQLite error.
    pub async fn open(data_dir: impl AsRef<Path>) -> Result<Store, StoreError> {
        Self::open_with(data_dir, StoreOptions::default()).await
    }

    /// [`Store::open`] with options.
    ///
    /// # Errors
    ///
    /// As [`Store::open`].
    pub async fn open_with(
        data_dir: impl AsRef<Path>,
        options: StoreOptions,
    ) -> Result<Store, StoreError> {
        let data_dir = data_dir.as_ref().to_path_buf();
        tokio::task::spawn_blocking(move || {
            Self::open_blocking(&data_dir, options, WriterConfig::default())
        })
        .await
        .map_err(|_| StoreError::TaskFailed)?
    }

    /// The blocking part of opening, with the writer's config.
    pub(crate) fn open_blocking(
        data_dir: &Path,
        options: StoreOptions,
        config: WriterConfig,
    ) -> Result<Store, StoreError> {
        std::fs::create_dir_all(data_dir)?;
        let path = data_dir.join(STORE_FILE_NAME);
        let mut writer = conn::open_writer(&path)?;
        migrations::MIGRATIONS.to_latest(&mut writer)?;
        // Before the writer thread starts and the readers open, so nothing
        // else writes or reads a half-rebuilt index.
        search::ensure_current(&mut writer, &search::IndexMarker::current(options.search))?;
        let readers = (0..options.readers.get())
            .map(|_| conn::open_reader(&path))
            .collect::<Result<Vec<_>, _>>()?;
        let writer = writer::spawn(writer, config, options.search)?;
        Ok(Store {
            inner: Arc::new(Inner {
                writer,
                readers: Arc::new(ReadPool::new(readers, options.search)),
            }),
        })
    }

    /// Queues `op` for the writer and resolves once its batch has committed
    /// (spec R5). The operation runs on the writer thread inside its own
    /// savepoint: if it returns an error or panics, only its own writes are
    /// rolled back (R6).
    ///
    /// **Latency:** a batch commits up to 16 ms after its first operation
    /// was queued, or once it holds 500 operations. Awaiting writes one by
    /// one therefore costs up to 16 ms each: queue independent writes
    /// together (spawn or join them). One operation counts as one row
    /// towards the 500, however many rows it writes.
    ///
    /// The returned future doesn't borrow the store. Dropping it once the
    /// operation is queued doesn't cancel the operation: it still runs and
    /// commits, and only its result is lost.
    ///
    /// # Errors
    ///
    /// The operation's own error; [`StoreError::OpPanicked`];
    /// [`StoreError::CommitFailed`] or [`StoreError::BatchAborted`] when the
    /// batch didn't commit; [`StoreError::WriterGone`] when the writer has
    /// stopped.
    pub fn write<T, F>(&self, op: F) -> impl Future<Output = Result<T, StoreError>> + Send + 'static
    where
        T: Send + 'static,
        F: FnOnce(&WriteConn<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        let writer = self.inner.writer.clone();
        async move {
            let (reply, result) = oneshot::channel();
            let slot = writer.reserve().await.map_err(|_| StoreError::WriterGone)?;
            // Stamped once the operation has a place in the queue: the batch
            // window counts from here.
            slot.send(WriteOp::new(Instant::now(), op, reply));
            // Holding a sender while waiting would keep the queue open after
            // every Store is dropped.
            drop(writer);
            result.await.map_err(|_| StoreError::WriterGone)?
        }
    }

    /// Runs `op` on a read-only pool connection, on a blocking thread (spec
    /// R7). Waits while every connection is busy.
    ///
    /// # Errors
    ///
    /// The operation's own error; [`StoreError::ReadPanicked`] when it
    /// panicked; [`StoreError::TaskFailed`] when its blocking task was
    /// cancelled (the runtime is shutting down) or the pool was closed.
    pub async fn read<T, F>(&self, op: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&ReadConn<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        self.inner.readers.read(op).await
    }

    /// The read pool's size.
    #[cfg(test)]
    pub(crate) fn reader_count(&self) -> usize {
        self.inner.readers.size()
    }

    /// Operations waiting in the writer's queue.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> usize {
        self.inner.writer.max_capacity() - self.inner.writer.capacity()
    }
}

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// The internal crates this crate depends on, in the direction Plan §2 allows.
/// Checked by `just check-deps`; the list grows only by editing that table first.
pub fn internal_dependencies() -> [&'static str; 1] {
    [waha_types::crate_name()]
}

#[cfg(test)]
mod tests {
    use rusqlite::ErrorCode;

    use super::*;
    use crate::conn::{BUSY_TIMEOUT, MMAP_SIZE};
    use crate::repo::{chats, messages, servers, sessions, settings};
    use crate::test_support::{self as support, TempDir};

    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "switchloft-store");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(super::internal_dependencies(), ["waha-types"]);
    }

    /// R1: `open` creates the folder and `store.db`, migrated to the latest
    /// schema.
    #[tokio::test]
    async fn open_creates_store_db_in_the_data_dir() {
        let dir = TempDir::new("open-creates");
        let data_dir = dir.path().join("nested").join("data");
        let store = Store::open(&data_dir).await.expect("opens");
        assert!(data_dir.join(STORE_FILE_NAME).is_file());
        let version: i64 = store
            .read(|conn| {
                Ok(conn
                    .inner
                    .pragma_query_value(None, "user_version", |r| r.get(0))?)
            })
            .await
            .expect("reads");
        assert_eq!(version, migrations::SCHEMA_VERSION);
    }

    /// R1: reopening keeps the data, and an up-to-date file isn't migrated
    /// again.
    #[tokio::test]
    async fn reopening_keeps_data_and_does_not_migrate_again() {
        let dir = TempDir::new("reopen");
        let store = Store::open(dir.path()).await.expect("opens");
        store
            .write(|conn| servers::insert(conn, &support::server(1)))
            .await
            .expect("writes");
        drop(store);
        let store = Store::open(dir.path()).await.expect("reopens");
        let (exists, version) = store
            .read(|conn| {
                let exists = servers::get(conn, support::server_id(1))?.is_some();
                let version: i64 = conn
                    .inner
                    .pragma_query_value(None, "user_version", |r| r.get(0))?;
                Ok((exists, version))
            })
            .await
            .expect("reads");
        assert_eq!((exists, version), (true, migrations::SCHEMA_VERSION));
    }

    /// Spec M1-11, R2: opening stores the normalization version, the options
    /// and the Unicode versions the index was built with.
    #[tokio::test]
    async fn open_stores_the_normalize_version_and_options_in_settings() {
        for fold_teh_marbuta in [false, true] {
            let dir = TempDir::new("search-marker");
            let options = StoreOptions {
                search: search::NormalizeOptions { fold_teh_marbuta },
                ..StoreOptions::default()
            };
            let store = Store::open_with(dir.path(), options).await.expect("opens");
            let marker = store
                .read(|conn| settings::get(conn, search::NORMALIZE_SETTINGS_KEY))
                .await
                .expect("reads");
            let unicode =
                |(major, minor, update): (u8, u8, u8)| format!("{major}.{minor}.{update}");
            assert_eq!(
                marker,
                Some(serde_json::json!({
                    "version": search::NORMALIZE_VERSION,
                    "fold_teh_marbuta": fold_teh_marbuta,
                    "unicode": unicode(char::UNICODE_VERSION),
                    "unicode_normalization": unicode(unicode_normalization::UNICODE_VERSION),
                })),
                "fold_teh_marbuta = {fold_teh_marbuta}"
            );
        }
    }

    /// R1: a file from a newer build refuses to open instead of being
    /// changed.
    #[tokio::test]
    async fn a_newer_schema_version_refuses_to_open() {
        let dir = TempDir::new("too-new");
        let path = dir.path().join(STORE_FILE_NAME);
        let conn = rusqlite::Connection::open(&path).expect("creates");
        conn.pragma_update(None, "user_version", 99)
            .expect("sets the version");
        drop(conn);
        let error = Store::open(dir.path()).await.expect_err("too new");
        assert!(
            matches!(
                error,
                StoreError::Migration(rusqlite_migration::Error::MigrationDefinition(
                    rusqlite_migration::MigrationDefinitionError::DatabaseTooFarAhead
                ))
            ),
            "{error:?}"
        );
    }

    /// AC2, R2: WAL, foreign keys and mmap on the writer and on a reader,
    /// `synchronous=NORMAL` on the writer and a busy timeout on readers.
    #[tokio::test]
    async fn writer_and_readers_use_wal_foreign_keys_and_mmap() {
        let dir = TempDir::new("pragmas");
        let store = Store::open(dir.path()).await.expect("opens");
        let pragmas =
            |conn: &rusqlite::Connection| -> Result<(String, i64, i64, i64, i64), StoreError> {
                let text =
                    |name: &str| conn.pragma_query_value(None, name, |r| r.get::<_, String>(0));
                let int = |name: &str| conn.pragma_query_value(None, name, |r| r.get::<_, i64>(0));
                Ok((
                    text("journal_mode")?,
                    int("foreign_keys")?,
                    int("mmap_size")?,
                    int("synchronous")?,
                    int("busy_timeout")?,
                ))
            };
        let busy = i64::try_from(BUSY_TIMEOUT.as_millis()).expect("fits");
        let writer = store
            .write(move |conn| pragmas(conn.inner))
            .await
            .expect("writes");
        assert_eq!(writer, ("wal".to_owned(), 1, MMAP_SIZE, 1, busy));
        let reader = store
            .read(move |conn| pragmas(conn.inner))
            .await
            .expect("reads");
        assert_eq!(
            (reader.0.as_str(), reader.1, reader.2, reader.4),
            ("wal", 1, MMAP_SIZE, busy)
        );
    }

    /// AC2, R2: readers are opened read-only, so a write fails.
    #[tokio::test]
    async fn read_connection_rejects_writes() {
        let dir = TempDir::new("read-only");
        let store = Store::open(dir.path()).await.expect("opens");
        let error = store
            .read(|conn| {
                conn.inner.execute(
                    "INSERT INTO settings (key, value_json) VALUES ('k', 'null')",
                    [],
                )?;
                Ok(())
            })
            .await
            .expect_err("read-only");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ReadOnly));
    }

    /// AC3, R4: deleting a server removes its sessions, chats and messages;
    /// another server's data stays.
    #[tokio::test]
    async fn deleting_a_server_removes_its_sessions_chats_and_messages() {
        let dir = TempDir::new("delete-server");
        let store = Store::open(dir.path()).await.expect("opens");
        let seeded = store
            .write(|conn| {
                let mut keys = Vec::new();
                for n in [1, 2] {
                    servers::insert(conn, &support::server(n))?;
                    let key = support::session_key(support::server_id(n), "default");
                    sessions::upsert(conn, &support::session(key.clone()))?;
                    let chat = support::chat_id("15550001111");
                    chats::upsert(conn, &support::chat(&key, &chat, 10))?;
                    messages::upsert(conn, &support::message(&key, &chat, "AAAA", 10))?;
                    keys.push(key);
                }
                Ok(keys)
            })
            .await
            .expect("seeds");
        let deleted = store
            .write(|conn| servers::delete(conn, support::server_id(1)))
            .await
            .expect("deletes");
        assert!(deleted);

        let counts = store
            .read(|conn| {
                let mut counts = Vec::new();
                for table in ["sessions", "chats", "messages"] {
                    for n in [1, 2] {
                        let id = support::server_id(n).to_string();
                        let count: i64 = conn.inner.query_row(
                            &format!("SELECT count(*) FROM {table} WHERE server_id = ?1"),
                            [id],
                            |row| row.get(0),
                        )?;
                        counts.push((table, n, count));
                    }
                }
                Ok(counts)
            })
            .await
            .expect("reads");
        assert_eq!(
            counts,
            [
                ("sessions", 1, 0),
                ("sessions", 2, 1),
                ("chats", 1, 0),
                ("chats", 2, 1),
                ("messages", 1, 0),
                ("messages", 2, 1),
            ]
        );
        let kept = seeded[1].clone();
        let still_there = store
            .read(move |conn| sessions::get(conn, &kept))
            .await
            .expect("reads");
        assert!(still_there.is_some());
    }
}
