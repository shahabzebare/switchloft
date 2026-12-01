//! The read pool (spec R7): 2 to 4 read-only connections. Each read takes a
//! semaphore permit, then runs on `spawn_blocking`, off the async threads.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rusqlite::Connection;
use tokio::sync::Semaphore;

use crate::search::NormalizeOptions;
use crate::{ReadConn, StoreError};

/// The read-only connections, and one permit per connection.
pub(crate) struct ReadPool {
    conns: Mutex<Vec<Connection>>,
    permits: Arc<Semaphore>,
    size: usize,
    /// The store's search options, handed to every read.
    search: NormalizeOptions,
}

impl ReadPool {
    pub(crate) fn new(conns: Vec<Connection>, search: NormalizeOptions) -> Self {
        let size = conns.len();
        Self {
            conns: Mutex::new(conns),
            permits: Arc::new(Semaphore::new(size)),
            size,
            search,
        }
    }

    /// How many connections the pool holds.
    pub(crate) fn size(&self) -> usize {
        self.size
    }

    /// Runs `op` on a free connection, on a blocking thread.
    pub(crate) async fn read<T, F>(self: &Arc<Self>, op: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&ReadConn<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        let permit = Arc::clone(&self.permits)
            .acquire_owned()
            .await
            .map_err(|_| StoreError::TaskFailed)?;
        let pool = Arc::clone(self);
        let search = self.search;
        let task = tokio::task::spawn_blocking(move || {
            // Dropped last: the connection goes back before the permit does.
            let _permit = permit;
            let pooled = pool.checkout()?;
            let Some(conn) = pooled.conn.as_ref() else {
                return Err(StoreError::TaskFailed);
            };
            op(&ReadConn::with_search(conn, search))
        });
        match task.await {
            Ok(result) => result,
            Err(error) if error.is_panic() => Err(StoreError::ReadPanicked),
            Err(_) => Err(StoreError::TaskFailed),
        }
    }

    /// Takes a free connection. Holding a permit guarantees there is one.
    fn checkout(&self) -> Result<PooledConn<'_>, StoreError> {
        let conn = self.lock().pop().ok_or(StoreError::TaskFailed)?;
        Ok(PooledConn {
            pool: self,
            conn: Some(conn),
        })
    }

    /// The free connections. A panic while the lock was held can't leave the
    /// list half-changed (push and pop are the only edits), so a poisoned
    /// lock is used as is.
    fn lock(&self) -> MutexGuard<'_, Vec<Connection>> {
        self.conns.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A connection taken from the pool. It goes back on drop, also when the
/// read panics, with any transaction the read left open rolled back, so no
/// reader keeps an old snapshot.
struct PooledConn<'p> {
    pool: &'p ReadPool,
    conn: Option<Connection>,
}

impl Drop for PooledConn<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            if !conn.is_autocommit() {
                let _ = conn.execute_batch("ROLLBACK");
            }
            self.pool.lock().push(conn);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use super::*;
    use crate::test_support::{self as support, TempDir};
    use crate::{ReaderCount, Store, StoreOptions};

    /// AC2, R7: three reads are inside their closures at once. Each waits
    /// (with a timeout, so a serial pool fails instead of hanging) until all
    /// three have arrived.
    #[tokio::test]
    async fn three_reads_run_in_parallel() {
        let dir = TempDir::new("parallel-reads");
        let store = Store::open(dir.path()).await.expect("opens");
        let arrived = Arc::new((Mutex::new(0_usize), Condvar::new()));
        let read = |arrived: Arc<(Mutex<usize>, Condvar)>| {
            store.read(move |_conn| {
                let (count, all_here) = &*arrived;
                let mut count = count
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *count += 1;
                all_here.notify_all();
                let (count, timeout) = all_here
                    .wait_timeout_while(count, Duration::from_secs(10), |count| *count < 3)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                Ok(!timeout.timed_out() && *count == 3)
            })
        };
        let (a, b, c) = tokio::join!(
            read(Arc::clone(&arrived)),
            read(Arc::clone(&arrived)),
            read(Arc::clone(&arrived))
        );
        assert_eq!(
            (a.expect("reads"), b.expect("reads"), c.expect("reads")),
            (true, true, true),
            "all three reads were in flight together"
        );
    }

    #[tokio::test]
    async fn reads_run_off_the_async_thread() {
        let dir = TempDir::new("blocking-reads");
        let store = Store::open(dir.path()).await.expect("opens");
        let async_thread = std::thread::current().id();
        let read_thread = store
            .read(|_conn| Ok(std::thread::current().id()))
            .await
            .expect("reads");
        assert_ne!(read_thread, async_thread);
    }

    #[tokio::test]
    async fn reader_count_is_2_to_4_and_defaults_to_3() {
        assert_eq!(ReaderCount::new(1), None);
        assert_eq!(ReaderCount::new(5), None);
        assert_eq!(ReaderCount::default().get(), 3);
        let dir = TempDir::new("reader-count");
        let store = Store::open(dir.path()).await.expect("opens");
        assert_eq!(store.reader_count(), 3);
        drop(store);
        for count in [2, 3, 4] {
            let readers = ReaderCount::new(count).expect("in range");
            let dir = TempDir::new("reader-count-n");
            let options = StoreOptions {
                readers,
                ..StoreOptions::default()
            };
            let store = Store::open_with(dir.path(), options).await.expect("opens");
            assert_eq!(store.reader_count(), usize::from(count));
        }
    }

    /// A read that panics inside an open transaction gives its connection
    /// back rolled back, so later reads see new writes.
    #[tokio::test]
    async fn a_panicking_read_returns_its_connection_without_an_open_transaction() {
        // Opening also stores the search index's marker in settings.
        const OWN_KEYS: &str = "SELECT count(*) FROM settings WHERE key IN ('before', 'after')";
        let dir = TempDir::new("panicking-read");
        let store = Store::open(dir.path()).await.expect("opens");
        store
            .write(|conn| support::insert_setting(conn, "before"))
            .await
            .expect("writes");
        let error = store
            .read(|conn| -> Result<(), StoreError> {
                conn.inner.execute_batch("BEGIN")?;
                let _: i64 = conn.inner.query_row(OWN_KEYS, [], |row| row.get(0))?;
                panic!("a read panics with its snapshot open");
            })
            .await
            .expect_err("the read panicked");
        assert!(matches!(error, StoreError::ReadPanicked), "{error:?}");

        store
            .write(|conn| support::insert_setting(conn, "after"))
            .await
            .expect("writes");
        for _ in 0..ReaderCount::MAX {
            let (autocommit, count) = store
                .read(|conn| {
                    let count: i64 = conn.inner.query_row(OWN_KEYS, [], |row| row.get(0))?;
                    Ok((conn.inner.is_autocommit(), count))
                })
                .await
                .expect("reads");
            assert!(autocommit, "no reader is left inside a transaction");
            assert_eq!(count, 2, "every reader sees the new write");
        }
    }
}
