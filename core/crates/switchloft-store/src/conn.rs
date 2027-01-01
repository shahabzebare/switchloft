//! Opening connections (spec R2), and the connection types repositories
//! take.

use std::ops::Deref;
use std::path::Path;
use std::time::Duration;

use rusqlite::{Connection, OpenFlags};

use crate::StoreError;
use crate::search::NormalizeOptions;

/// `PRAGMA mmap_size` on every connection: 256 MiB (spec R2).
pub(crate) const MMAP_SIZE: i64 = 256 * 1024 * 1024;
/// How long a connection waits for a lock before it reports `SQLITE_BUSY`.
pub(crate) const BUSY_TIMEOUT: Duration = Duration::from_secs(5);
/// Prepared statements cached per connection. rusqlite's default, 16, is
/// fewer than the repositories use.
pub(crate) const STATEMENT_CACHE_CAPACITY: usize = 64;

/// Which side of the store a connection serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    /// The writer thread's read-write connection.
    Writer,
    /// A read-only pool connection.
    Reader,
}

/// Opens (or creates) the writer's connection and applies the pragmas.
pub(crate) fn open_writer(path: &Path) -> Result<Connection, StoreError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    apply_pragmas(&conn, Role::Writer)?;
    Ok(conn)
}

/// Opens a read-only connection and applies the pragmas. The writer must have
/// opened the file first: only it can switch the file to WAL.
pub(crate) fn open_reader(path: &Path) -> Result<Connection, StoreError> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    apply_pragmas(&conn, Role::Reader)?;
    Ok(conn)
}

/// Sets WAL, foreign keys, mmap and the busy timeout on `conn`, plus
/// `synchronous=NORMAL` on the writer.
///
/// A read-only connection can't switch a file to WAL, but `journal_mode=WAL`
/// on it reports `wal` once the writer has, so both roles run the same
/// check. Foreign keys are switched on explicitly, although the bundled
/// SQLite already defaults them on.
pub(crate) fn apply_pragmas(conn: &Connection, role: Role) -> Result<(), StoreError> {
    let mode: String =
        conn.pragma_update_and_check(None, "journal_mode", "WAL", |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(StoreError::NotWal);
    }
    if role == Role::Writer {
        conn.pragma_update(None, "synchronous", "NORMAL")?;
    }
    conn.pragma_update(None, "foreign_keys", "ON")?;
    let _: i64 = conn.pragma_update_and_check(None, "mmap_size", MMAP_SIZE, |row| row.get(0))?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.set_prepared_statement_cache_capacity(STATEMENT_CACHE_CAPACITY);
    Ok(())
}

/// A connection that can only read: what [`Store::read`](crate::Store::read)
/// hands to its closure, and what read functions in [`repo`](crate::repo)
/// and [`search`](crate::search) take.
pub struct ReadConn<'c> {
    pub(crate) inner: &'c Connection,
    /// The store's search normalization options (spec M1-11, R2): the
    /// search functions normalize with these, never with options a caller
    /// passes.
    pub(crate) search: NormalizeOptions,
}

impl<'c> ReadConn<'c> {
    /// A connection with the default search options, for tests.
    #[cfg(test)]
    pub(crate) fn new(inner: &'c Connection) -> Self {
        Self::with_search(inner, NormalizeOptions::default())
    }

    /// A connection that searches with the store's options.
    pub(crate) fn with_search(inner: &'c Connection, search: NormalizeOptions) -> Self {
        Self { inner, search }
    }

    /// The store's search normalization options: the ones the index was
    /// built with, which [`search`](crate::search::search) normalizes
    /// queries with (spec M3-21, D2: a hit's highlights use them too).
    pub fn search_options(&self) -> NormalizeOptions {
        self.search
    }
}

/// The writer's connection, inside the batch's transaction: what
/// [`Store::write`](crate::Store::write) hands to its closure, and what write
/// functions in [`repo`](crate::repo) and [`search`](crate::search) take. It
/// also derefs to [`ReadConn`], so an operation can read before it writes.
pub struct WriteConn<'c> {
    read: ReadConn<'c>,
}

impl<'c> WriteConn<'c> {
    /// A connection with the default search options, for tests.
    #[cfg(test)]
    pub(crate) fn new(inner: &'c Connection) -> Self {
        Self::with_search(inner, NormalizeOptions::default())
    }

    /// A connection that indexes with the store's search options.
    pub(crate) fn with_search(inner: &'c Connection, search: NormalizeOptions) -> Self {
        Self {
            read: ReadConn::with_search(inner, search),
        }
    }
}

impl WriteConn<'_> {
    /// Runs `op` in a savepoint of its own, inside the operation's: when it
    /// fails, only what it wrote is rolled back, and the operation goes on.
    /// So one part of a batch, such as one event that ingest stores (spec
    /// M3-04), can fail without the others.
    ///
    /// # Errors
    ///
    /// `op`'s own error, once its writes are rolled back, or the SQLite error
    /// of the savepoint itself.
    pub fn savepoint<T>(
        &self,
        op: impl FnOnce(&WriteConn<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.inner.execute_batch("SAVEPOINT part")?;
        match op(self) {
            Ok(value) => {
                self.inner.execute_batch("RELEASE part")?;
                Ok(value)
            }
            Err(error) => {
                self.inner.execute_batch("ROLLBACK TO part; RELEASE part")?;
                Err(error)
            }
        }
    }
}

impl<'c> Deref for WriteConn<'c> {
    type Target = ReadConn<'c>;

    fn deref(&self) -> &ReadConn<'c> {
        &self.read
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn pragma_i64(conn: &Connection, name: &str) -> i64 {
        conn.pragma_query_value(None, name, |row| row.get(0))
            .expect("pragma reads")
    }

    /// R2: the store turns foreign keys on itself. The bundled SQLite already
    /// defaults them on (`SQLITE_DEFAULT_FOREIGN_KEYS=1`), so this starts from
    /// a connection with them switched off.
    #[test]
    fn pragmas_turn_foreign_keys_on_even_when_they_start_off() {
        let dir = TempDir::new("pragmas-fk");
        let path = dir.path().join("fk.db");
        let writer = Connection::open(&path).expect("opens");
        writer
            .pragma_update(None, "foreign_keys", false)
            .expect("switches off");
        assert_eq!(pragma_i64(&writer, "foreign_keys"), 0);
        apply_pragmas(&writer, Role::Writer).expect("applies");
        assert_eq!(pragma_i64(&writer, "foreign_keys"), 1);
        assert_eq!(pragma_i64(&writer, "synchronous"), 1, "NORMAL");

        let reader = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("opens read-only");
        reader
            .pragma_update(None, "foreign_keys", false)
            .expect("switches off");
        apply_pragmas(&reader, Role::Reader).expect("applies");
        assert_eq!(pragma_i64(&reader, "foreign_keys"), 1);
        assert_eq!(pragma_i64(&reader, "mmap_size"), MMAP_SIZE);
        assert_eq!(
            pragma_i64(&reader, "busy_timeout"),
            i64::try_from(BUSY_TIMEOUT.as_millis()).expect("fits")
        );
    }

    /// Spec M3-04: a part of an operation that fails rolls back its own
    /// writes only. The operation goes on, and what it wrote before and after
    /// stays. Parts nest.
    #[test]
    fn a_failing_savepoint_rolls_back_only_its_own_writes() {
        let dir = TempDir::new("savepoint");
        let conn = crate::test_support::migrated_conn(&dir);
        let write = WriteConn::new(&conn);
        let set = |conn: &WriteConn<'_>, key: &str| -> Result<(), StoreError> {
            conn.inner.execute(
                "INSERT INTO settings (key, value_json) VALUES (?1, 'true')",
                [key],
            )?;
            Ok(())
        };
        conn.execute_batch("BEGIN").expect("begins");
        set(&write, "before").expect("writes");
        let failed = write.savepoint(|conn| {
            set(conn, "in the failed part")?;
            Err::<(), _>(StoreError::NotFound)
        });
        assert!(matches!(failed, Err(StoreError::NotFound)), "{failed:?}");
        let kept = write.savepoint(|conn| {
            set(conn, "in the kept part")?;
            let inner = conn.savepoint(|conn| {
                set(conn, "in a failed inner part")?;
                Err::<(), _>(StoreError::NotFound)
            });
            assert!(inner.is_err());
            Ok(7)
        });
        assert_eq!(kept.expect("the part succeeds"), 7);
        set(&write, "after").expect("writes");
        conn.execute_batch("COMMIT").expect("commits");
        let keys: Vec<String> = conn
            .prepare("SELECT key FROM settings ORDER BY key")
            .expect("prepares")
            .query_map([], |row| row.get(0))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        assert_eq!(keys, ["after", "before", "in the kept part"]);
    }

    #[test]
    fn mmap_size_is_256_mib() {
        assert_eq!(MMAP_SIZE, 268_435_456);
    }

    /// AC7 (spec M1-11): the bundled SQLite is compiled with FTS5, on the
    /// store's own connections and on a plain in-memory one.
    #[test]
    fn bundled_sqlite_has_fts5() {
        let dir = TempDir::new("fts5");
        let path = dir.path().join("fts5.db");
        let writer = open_writer(&path).expect("opens the writer");
        let reader = open_reader(&path).expect("opens a reader");
        for conn in [&writer, &reader] {
            let enabled: i64 = conn
                .query_row(
                    "SELECT sqlite_compileoption_used('ENABLE_FTS5')",
                    [],
                    |row| row.get(0),
                )
                .expect("reads the compile option");
            assert_eq!(enabled, 1, "SQLITE_ENABLE_FTS5");
        }
        let memory = Connection::open_in_memory().expect("opens");
        memory
            .execute_batch(
                "CREATE VIRTUAL TABLE probe USING fts5 (body, tokenize = 'unicode61 remove_diacritics 2');
                 INSERT INTO probe (body) VALUES ('fts five');",
            )
            .expect("creates an FTS5 table");
        let found: i64 = memory
            .query_row(
                "SELECT count(*) FROM probe WHERE probe MATCH 'fiv*'",
                [],
                |row| row.get(0),
            )
            .expect("matches");
        assert_eq!(found, 1);
    }
}
