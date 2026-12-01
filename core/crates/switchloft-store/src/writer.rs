//! The writer (spec R5, R6; Plan §4.5): one OS thread owns the write
//! connection. It takes queued operations off a bounded channel and commits
//! them in batches.
//!
//! A batch is one `BEGIN IMMEDIATE … COMMIT`. It ends when it holds
//! [`BATCH_MAX_ROWS`] operations, or when its window closes,
//! [`BATCH_WINDOW`] after its first operation was queued. Once the window
//! has closed, operations already waiting in the queue still join the batch
//! (up to the row limit), so a backlog commits in full batches instead of
//! one transaction per operation.
//!
//! Each operation runs inside its own `SAVEPOINT`: if it fails or panics,
//! only its own writes are rolled back and the rest of the batch commits
//! (R6). Callers get their result only after the batch commits.

use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rusqlite::Connection;
use tokio::sync::{mpsc, oneshot};

use crate::search::NormalizeOptions;
use crate::{StoreError, WriteConn};

/// The most operations one batch commits (spec R5). One queued operation
/// counts as one row, however many rows it writes.
pub(crate) const BATCH_MAX_ROWS: usize = 500;
/// How long after its first operation was queued a batch commits (spec R5).
pub(crate) const BATCH_WINDOW: Duration = Duration::from_millis(16);
/// How many operations can wait in the queue before `Store::write` waits.
pub(crate) const QUEUE_CAPACITY: usize = 1024;
/// The writer thread's name, as debuggers and profilers show it.
const WRITER_THREAD_NAME: &str = "switchloft-store-writer";

/// What closes a batch's window.
pub(crate) enum BatchWindow {
    /// A timer from the batch's first queued operation.
    Timer(Duration),
    /// Tests close the window by hand.
    #[cfg(test)]
    Manual(Arc<tokio::sync::Notify>),
}

/// What the writer reports to tests.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriterEvent {
    /// An operation ran; `ok` is false when it failed or panicked.
    Ran { ok: bool },
    /// A batch ended: `ok` when its `COMMIT` succeeded.
    Committed { ops: usize, ok: bool },
}

/// How the writer batches.
pub(crate) struct WriterConfig {
    pub(crate) max_rows: usize,
    pub(crate) window: BatchWindow,
    pub(crate) queue_capacity: usize,
    #[cfg(test)]
    pub(crate) probe: Option<mpsc::UnboundedSender<WriterEvent>>,
}

impl Default for WriterConfig {
    fn default() -> Self {
        Self {
            max_rows: BATCH_MAX_ROWS,
            window: BatchWindow::Timer(BATCH_WINDOW),
            queue_capacity: QUEUE_CAPACITY,
            #[cfg(test)]
            probe: None,
        }
    }
}

/// When a batch whose first operation was queued at `first_queued_at`
/// commits.
pub(crate) fn batch_deadline(first_queued_at: Instant, window: Duration) -> Instant {
    first_queued_at
        .checked_add(window)
        .unwrap_or(first_queued_at)
}

/// A queued operation, with its reply channel.
pub(crate) struct WriteOp {
    queued_at: Instant,
    job: Box<dyn Job>,
}

impl WriteOp {
    pub(crate) fn new<T, F>(
        queued_at: Instant,
        op: F,
        reply: oneshot::Sender<Result<T, StoreError>>,
    ) -> Self
    where
        T: Send + 'static,
        F: FnOnce(&WriteConn<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        Self {
            queued_at,
            job: Box::new(TypedJob {
                op: Some(op),
                result: None,
                reply,
            }),
        }
    }
}

/// How a batch ended.
enum BatchOutcome {
    Committed,
    CommitFailed(Arc<rusqlite::Error>),
    Aborted,
}

/// An operation with its result type erased.
trait Job: Send {
    /// Runs the operation and keeps its result. Returns whether it
    /// succeeded.
    fn run(&mut self, conn: &WriteConn<'_>) -> bool;
    /// Replies with the kept result, or the batch's error.
    fn finish(self: Box<Self>, outcome: &BatchOutcome);
    /// Replies with `error` without running.
    fn fail(self: Box<Self>, error: StoreError);
}

struct TypedJob<T, F> {
    op: Option<F>,
    result: Option<Result<T, StoreError>>,
    reply: oneshot::Sender<Result<T, StoreError>>,
}

impl<T, F> Job for TypedJob<T, F>
where
    T: Send + 'static,
    F: FnOnce(&WriteConn<'_>) -> Result<T, StoreError> + Send + 'static,
{
    fn run(&mut self, conn: &WriteConn<'_>) -> bool {
        let Some(op) = self.op.take() else {
            return false;
        };
        // The savepoint undoes a panicking operation's writes, so the
        // connection is left consistent and the batch can go on.
        let result =
            catch_unwind(AssertUnwindSafe(|| op(conn))).unwrap_or(Err(StoreError::OpPanicked));
        let ok = result.is_ok();
        self.result = Some(result);
        ok
    }

    fn finish(self: Box<Self>, outcome: &BatchOutcome) {
        let TypedJob { result, reply, .. } = *self;
        let result = match (result, outcome) {
            (Some(Err(error)), _) => Err(error),
            (Some(Ok(value)), BatchOutcome::Committed) => Ok(value),
            (Some(Ok(_)), BatchOutcome::CommitFailed(error)) => {
                Err(StoreError::CommitFailed(Arc::clone(error)))
            }
            (Some(Ok(_)), BatchOutcome::Aborted) | (None, _) => Err(StoreError::BatchAborted),
        };
        // The caller may have stopped waiting; nothing to do then.
        let _ = reply.send(result);
    }

    fn fail(self: Box<Self>, error: StoreError) {
        let _ = self.reply.send(Err(error));
    }
}

/// Starts the writer thread with `conn`, and returns the queue's sender.
/// Every operation gets a [`WriteConn`] with the store's search options.
pub(crate) fn spawn(
    conn: Connection,
    config: WriterConfig,
    search: NormalizeOptions,
) -> Result<mpsc::Sender<WriteOp>, StoreError> {
    // Built here so a failure surfaces from `Store::open`. The thread's own
    // runtime only drives the batch timer: SQLite work stays on this thread.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    let (sender, queue) = mpsc::channel(config.queue_capacity.max(1));
    std::thread::Builder::new()
        .name(WRITER_THREAD_NAME.to_owned())
        .spawn(move || {
            let mut writer = Writer {
                conn,
                config,
                search,
            };
            runtime.block_on(writer.serve(queue));
        })?;
    Ok(sender)
}

/// The writer thread's state.
struct Writer {
    conn: Connection,
    config: WriterConfig,
    search: NormalizeOptions,
}

impl Writer {
    /// Runs batches until every sender is gone and the queue is empty.
    async fn serve(&mut self, mut queue: mpsc::Receiver<WriteOp>) {
        while let Some(first) = queue.recv().await {
            self.batch(first, &mut queue).await;
        }
    }

    /// One batch: `BEGIN IMMEDIATE`, operations until the row limit or the
    /// window, then `COMMIT` and the replies.
    async fn batch(&mut self, first: WriteOp, queue: &mut mpsc::Receiver<WriteOp>) {
        if !self.conn.is_autocommit() {
            // An earlier ROLLBACK failed and left a transaction open. Its
            // callers were already told it failed, so undo it: otherwise
            // every BEGIN from now on would fail.
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        if let Err(error) = self.conn.execute_batch("BEGIN IMMEDIATE") {
            // Nothing ran: this operation fails alone, the next one retries.
            first.job.fail(StoreError::Sqlite(error));
            return;
        }
        let mut window = self.window(first.queued_at);
        let mut window_closed = false;
        let mut done: Vec<Box<dyn Job>> = Vec::new();
        let mut op = first;
        let in_transaction = loop {
            if !self.run(op, &mut done) {
                break false;
            }
            if done.len() >= self.config.max_rows {
                break true;
            }
            let next = if window_closed {
                queue.try_recv().ok()
            } else {
                tokio::select! {
                    biased;
                    () = &mut window => {
                        // Past the window, only take what is already queued.
                        window_closed = true;
                        queue.try_recv().ok()
                    }
                    next = queue.recv() => next,
                }
            };
            match next {
                Some(next) => op = next,
                None => break true,
            }
        };
        self.finish(done, in_transaction);
    }

    /// The future that resolves when the batch's window closes.
    fn window(&self, first_queued_at: Instant) -> Pin<Box<dyn Future<Output = ()>>> {
        match &self.config.window {
            BatchWindow::Timer(window) => {
                let deadline = batch_deadline(first_queued_at, *window);
                Box::pin(tokio::time::sleep_until(tokio::time::Instant::from_std(
                    deadline,
                )))
            }
            #[cfg(test)]
            BatchWindow::Manual(notify) => {
                let notify = Arc::clone(notify);
                Box::pin(async move { notify.notified().await })
            }
        }
    }

    /// Runs one operation inside its own savepoint (R6) and adds it to
    /// `done`. Returns false when the batch's transaction is gone, so the
    /// batch must not commit.
    fn run(&mut self, op: WriteOp, done: &mut Vec<Box<dyn Job>>) -> bool {
        let mut job = op.job;
        if let Err(error) = self.conn.execute_batch("SAVEPOINT op") {
            job.fail(StoreError::Sqlite(error));
            return !self.conn.is_autocommit();
        }
        let ok = job.run(&WriteConn::with_search(&self.conn, self.search));
        let settled = if ok {
            self.conn.execute_batch("RELEASE op")
        } else {
            self.conn.execute_batch("ROLLBACK TO op; RELEASE op")
        };
        #[cfg(test)]
        self.emit(WriterEvent::Ran { ok });
        done.push(job);
        if settled.is_ok() && !self.conn.is_autocommit() {
            return true;
        }
        // The savepoint couldn't be settled, or SQLite (or the operation)
        // ended the transaction: nothing in this batch may report success.
        if !self.conn.is_autocommit() {
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        false
    }

    /// Commits the batch (unless its transaction is gone) and replies to
    /// every caller.
    fn finish(&mut self, done: Vec<Box<dyn Job>>, in_transaction: bool) {
        let outcome = if !in_transaction {
            BatchOutcome::Aborted
        } else {
            match self.conn.execute_batch("COMMIT") {
                Ok(()) => BatchOutcome::Committed,
                Err(error) => {
                    // A failed COMMIT (a deferred foreign key, SQLITE_BUSY)
                    // leaves the transaction open.
                    if !self.conn.is_autocommit() {
                        let _ = self.conn.execute_batch("ROLLBACK");
                    }
                    BatchOutcome::CommitFailed(Arc::new(error))
                }
            }
        };
        #[cfg(test)]
        self.emit(WriterEvent::Committed {
            ops: done.len(),
            ok: matches!(outcome, BatchOutcome::Committed),
        });
        for job in done {
            job.finish(&outcome);
        }
    }

    #[cfg(test)]
    fn emit(&self, event: WriterEvent) {
        if let Some(probe) = &self.config.probe {
            let _ = probe.send(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::sync::atomic::{AtomicBool, Ordering};

    use rusqlite::ErrorCode;
    use tokio::sync::mpsc::UnboundedReceiver;
    use tokio::task::JoinSet;

    use super::*;
    use crate::repo::{messages, servers, settings};
    use crate::test_support::{self as support, TempDir};
    use crate::{ReadConn, Store, StoreOptions};

    /// How long a test waits for the writer before it fails. Only reached
    /// when something is broken.
    const WAIT: Duration = Duration::from_secs(20);

    async fn within<T>(future: impl Future<Output = T>) -> T {
        tokio::time::timeout(WAIT, future)
            .await
            .expect("finishes in time")
    }

    async fn event(probe: &mut UnboundedReceiver<WriterEvent>) -> WriterEvent {
        within(probe.recv()).await.expect("the writer is running")
    }

    /// A store whose writer reports to the returned probe.
    fn probed(
        dir: &TempDir,
        window: BatchWindow,
        queue_capacity: usize,
    ) -> (Store, UnboundedReceiver<WriterEvent>) {
        let (probe, events) = mpsc::unbounded_channel();
        let config = WriterConfig {
            max_rows: BATCH_MAX_ROWS,
            window,
            queue_capacity,
            probe: Some(probe),
        };
        let store =
            Store::open_blocking(dir.path(), StoreOptions::default(), config).expect("opens");
        (store, events)
    }

    /// A store whose batches commit only when the test says so (or at 500).
    struct Manual {
        store: Store,
        window: Arc<tokio::sync::Notify>,
        probe: UnboundedReceiver<WriterEvent>,
    }

    impl Manual {
        fn open(dir: &TempDir) -> Self {
            let window = Arc::new(tokio::sync::Notify::new());
            let (store, probe) = probed(
                dir,
                BatchWindow::Manual(Arc::clone(&window)),
                QUEUE_CAPACITY,
            );
            Self {
                store,
                window,
                probe,
            }
        }

        /// Runs `op` as a batch of its own.
        async fn alone<T: Send + 'static>(
            &mut self,
            op: impl FnOnce(&WriteConn<'_>) -> Result<T, StoreError> + Send + 'static,
        ) -> Result<T, StoreError> {
            let result = tokio::spawn(self.store.write(op));
            let ran = event(&mut self.probe).await;
            assert!(matches!(ran, WriterEvent::Ran { .. }), "{ran:?}");
            self.window.notify_one();
            let committed = event(&mut self.probe).await;
            assert!(
                matches!(committed, WriterEvent::Committed { ops: 1, .. }),
                "{committed:?}"
            );
            within(result).await.expect("the task finishes")
        }
    }

    fn server_exists(store_conn: &ReadConn<'_>, n: u8) -> Result<bool, StoreError> {
        Ok(servers::get(store_conn, support::server_id(n))?.is_some())
    }

    async fn servers_present(store: &Store, ns: &'static [u8]) -> Vec<bool> {
        store
            .read(move |conn| ns.iter().map(|n| server_exists(conn, *n)).collect())
            .await
            .expect("reads")
    }

    #[test]
    fn batch_limits_are_500_rows_and_16_ms() {
        assert_eq!(BATCH_MAX_ROWS, 500);
        assert_eq!(BATCH_WINDOW, Duration::from_millis(16));
        let config = WriterConfig::default();
        assert_eq!(config.max_rows, 500);
        assert!(matches!(config.window, BatchWindow::Timer(w) if w == Duration::from_millis(16)));
        let queued = Instant::now();
        assert_eq!(
            batch_deadline(queued, BATCH_WINDOW),
            queued + Duration::from_millis(16)
        );
        assert_eq!(batch_deadline(queued, Duration::ZERO), queued);
    }

    /// AC4, R5: 1 200 upserts queued at once commit as 500, 500, then 200
    /// when the window closes. The probe counts the operations per commit.
    #[tokio::test]
    async fn queued_upserts_commit_in_batches_of_at_most_500() {
        let dir = TempDir::new("batches-manual");
        let mut manual = Manual::open(&dir);
        let key = manual.alone(support::seed_session_in).await.expect("seeds");
        let chat = support::chat_id("15550001111");
        let mut writes = JoinSet::new();
        for n in 0..1200_i64 {
            let message = support::message(&key, &chat, &format!("M{n:04}"), 1_700_000_000 + n);
            writes.spawn(
                manual
                    .store
                    .write(move |conn| messages::upsert(conn, &message)),
            );
        }

        let mut commits = Vec::new();
        let mut ran = 0;
        while ran < 1200 {
            match event(&mut manual.probe).await {
                WriterEvent::Ran { ok } => {
                    assert!(ok);
                    ran += 1;
                }
                WriterEvent::Committed { ops, ok } => {
                    assert!(ok);
                    commits.push(ops);
                }
            }
        }
        assert_eq!(commits, [500, 500]);
        assert!(
            manual.probe.try_recv().is_err(),
            "the last 200 wait for the window"
        );
        manual.window.notify_one();
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 200, ok: true }
        );
        while let Some(done) = within(writes.join_next()).await {
            done.expect("the task finishes")
                .expect("the upsert commits");
        }
        let stored: i64 = manual
            .store
            .read(|conn| {
                Ok(conn
                    .inner
                    .query_row("SELECT count(*) FROM messages", [], |r| r.get(0))?)
            })
            .await
            .expect("reads");
        assert_eq!(stored, 1200);
    }

    /// AC4 with the real 16 ms timer: however the timing falls, 1 200
    /// upserts take at least 3 commits and none holds more than 500.
    #[tokio::test]
    async fn queued_upserts_with_the_16ms_window_never_exceed_500_rows() {
        let dir = TempDir::new("batches-timer");
        let (store, mut probe) = probed(&dir, BatchWindow::Timer(BATCH_WINDOW), QUEUE_CAPACITY);
        let key = within(store.write(support::seed_session_in))
            .await
            .expect("seeds");
        assert_eq!(event(&mut probe).await, WriterEvent::Ran { ok: true });
        assert_eq!(
            event(&mut probe).await,
            WriterEvent::Committed { ops: 1, ok: true }
        );

        let chat = support::chat_id("15550001111");
        let mut writes = JoinSet::new();
        for n in 0..1200_i64 {
            let message = support::message(&key, &chat, &format!("M{n:04}"), n);
            writes.spawn(store.write(move |conn| messages::upsert(conn, &message)));
        }
        let mut commits = Vec::new();
        while commits.iter().sum::<usize>() < 1200 {
            if let WriterEvent::Committed { ops, ok } = event(&mut probe).await {
                assert!(ok);
                commits.push(ops);
            }
        }
        assert!(commits.len() >= 3, "{commits:?}");
        assert!(commits.iter().all(|&ops| ops <= 500), "{commits:?}");
        while let Some(done) = within(writes.join_next()).await {
            done.expect("the task finishes")
                .expect("the upsert commits");
        }
    }

    /// R5: when the window has already closed (a backlog behind a slow
    /// operation), the writer still fills each batch from the queue instead
    /// of committing one operation at a time.
    #[tokio::test]
    async fn a_backlog_commits_in_full_batches_after_the_window_closes() {
        let dir = TempDir::new("batches-backlog");
        let (store, mut probe) = probed(&dir, BatchWindow::Timer(Duration::ZERO), 2048);
        let (started, has_started) = oneshot::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let gate = tokio::spawn(store.write(move |_conn| {
            let _ = started.send(());
            let _ = released.recv();
            Ok(())
        }));
        within(has_started).await.expect("the gate runs");

        let mut writes = JoinSet::new();
        for n in 0..1199_u32 {
            writes.spawn(store.write(move |conn| support::insert_setting(conn, &format!("k{n}"))));
        }
        within(async {
            while store.queued() < 1199 {
                tokio::task::yield_now().await;
            }
        })
        .await;
        release.send(()).expect("the gate is waiting");

        let mut commits = Vec::new();
        while commits.iter().sum::<usize>() < 1200 {
            if let WriterEvent::Committed { ops, ok } = event(&mut probe).await {
                assert!(ok);
                commits.push(ops);
            }
        }
        assert_eq!(commits, [500, 500, 200]);
        within(gate)
            .await
            .expect("the task finishes")
            .expect("the gate commits");
        while let Some(done) = within(writes.join_next()).await {
            done.expect("the task finishes").expect("the write commits");
        }
    }

    #[tokio::test]
    async fn a_batch_commits_when_its_window_closes() {
        let dir = TempDir::new("window-closes");
        let mut manual = Manual::open(&dir);
        let mut writes = JoinSet::new();
        for n in 0..3_u8 {
            writes.spawn(
                manual
                    .store
                    .write(move |conn| support::insert_setting(conn, &format!("k{n}"))),
            );
        }
        for _ in 0..3 {
            assert_eq!(
                event(&mut manual.probe).await,
                WriterEvent::Ran { ok: true }
            );
        }
        assert!(
            manual.probe.try_recv().is_err(),
            "no commit before the window closes"
        );
        manual.window.notify_one();
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 3, ok: true }
        );
        while let Some(done) = within(writes.join_next()).await {
            done.expect("the task finishes").expect("the write commits");
        }
    }

    /// R5: in one batch, each caller gets its own value or error.
    #[tokio::test]
    async fn each_caller_gets_its_own_result() {
        let dir = TempDir::new("own-results");
        let mut manual = Manual::open(&dir);
        let one = tokio::spawn(manual.store.write(|_conn| Ok(1_u32)));
        let two = tokio::spawn(
            manual
                .store
                .write(|_conn| -> Result<String, _> { Err(StoreError::NotFound) }),
        );
        let three = tokio::spawn(manual.store.write(|_conn| Ok("three".to_owned())));
        for ok in [true, false, true] {
            assert_eq!(event(&mut manual.probe).await, WriterEvent::Ran { ok });
        }
        manual.window.notify_one();
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 3, ok: true }
        );
        assert_eq!(within(one).await.expect("finishes").expect("ok"), 1);
        assert!(matches!(
            within(two).await.expect("finishes"),
            Err(StoreError::NotFound)
        ));
        assert_eq!(within(three).await.expect("finishes").expect("ok"), "three");
    }

    /// AC5, R6: the middle operation writes server 3, then hits a duplicate
    /// key. Its own write is undone; the operations around it commit.
    #[tokio::test]
    async fn one_constraint_violation_fails_only_its_op() {
        let dir = TempDir::new("constraint");
        let mut manual = Manual::open(&dir);
        manual
            .alone(|conn| servers::insert(conn, &support::server(1)))
            .await
            .expect("seeds server 1");

        let first = tokio::spawn(
            manual
                .store
                .write(|conn| servers::insert(conn, &support::server(2))),
        );
        let failing = tokio::spawn(manual.store.write(|conn| {
            servers::insert(conn, &support::server(3))?;
            servers::insert(conn, &support::server(1))
        }));
        let last = tokio::spawn(
            manual
                .store
                .write(|conn| servers::insert(conn, &support::server(4))),
        );
        for ok in [true, false, true] {
            assert_eq!(event(&mut manual.probe).await, WriterEvent::Ran { ok });
        }
        manual.window.notify_one();
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 3, ok: true }
        );

        within(first).await.expect("finishes").expect("commits");
        let error = within(failing)
            .await
            .expect("finishes")
            .expect_err("duplicate id");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
        within(last).await.expect("finishes").expect("commits");
        assert_eq!(
            servers_present(&manual.store, &[1, 2, 3, 4]).await,
            [true, true, false, true],
            "server 3 was rolled back with its failed op"
        );
    }

    /// R6: a panicking operation fails alone, its writes are undone, and the
    /// writer keeps going.
    #[tokio::test]
    async fn a_panicking_op_fails_alone() {
        let dir = TempDir::new("panicking-op");
        let mut manual = Manual::open(&dir);
        let first = tokio::spawn(
            manual
                .store
                .write(|conn| servers::insert(conn, &support::server(1))),
        );
        let panicking = tokio::spawn(manual.store.write(|conn| -> Result<(), StoreError> {
            servers::insert(conn, &support::server(2))?;
            panic!("an operation panics after writing");
        }));
        let last = tokio::spawn(
            manual
                .store
                .write(|conn| servers::insert(conn, &support::server(3))),
        );
        for ok in [true, false, true] {
            assert_eq!(event(&mut manual.probe).await, WriterEvent::Ran { ok });
        }
        manual.window.notify_one();
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 3, ok: true }
        );
        within(first).await.expect("finishes").expect("commits");
        assert!(matches!(
            within(panicking).await.expect("finishes"),
            Err(StoreError::OpPanicked)
        ));
        within(last).await.expect("finishes").expect("commits");
        assert_eq!(
            servers_present(&manual.store, &[1, 2, 3]).await,
            [true, false, true]
        );
        manual
            .alone(|conn| servers::insert(conn, &support::server(4)))
            .await
            .expect("the writer still runs");
    }

    /// R5: when `COMMIT` fails, every operation in the batch gets the error
    /// and nothing is written.
    #[tokio::test]
    async fn a_failed_commit_fails_every_op_in_its_batch() {
        let dir = TempDir::new("commit-fails");
        let mut manual = Manual::open(&dir);
        let first = tokio::spawn(
            manual
                .store
                .write(|conn| servers::insert(conn, &support::server(1))),
        );
        // A deferred foreign key check fails only at COMMIT.
        let dangling = tokio::spawn(manual.store.write(|conn| {
            conn.inner.execute_batch(
                "PRAGMA defer_foreign_keys = ON;
                 INSERT INTO sessions (server_id, name, status) VALUES ('NO-SUCH-SERVER', 'x', 'STOPPED');",
            )?;
            Ok(())
        }));
        for _ in 0..2 {
            assert_eq!(
                event(&mut manual.probe).await,
                WriterEvent::Ran { ok: true }
            );
        }
        manual.window.notify_one();
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 2, ok: false }
        );
        for task in [first, dangling] {
            let error = within(task)
                .await
                .expect("finishes")
                .expect_err("the commit failed");
            assert!(matches!(error, StoreError::CommitFailed(_)), "{error:?}");
            assert_eq!(error.sqlite_code(), Some(ErrorCode::ConstraintViolation));
        }
        assert_eq!(servers_present(&manual.store, &[1]).await, [false]);
        manual
            .alone(|conn| servers::insert(conn, &support::server(2)))
            .await
            .expect("the next batch commits");
    }

    /// R5, R6: if an operation ends the transaction itself, no operation in
    /// that batch is told it committed.
    #[tokio::test]
    async fn an_op_that_aborts_the_transaction_fails_its_whole_batch() {
        let dir = TempDir::new("aborted");
        let mut manual = Manual::open(&dir);
        let first = tokio::spawn(
            manual
                .store
                .write(|conn| servers::insert(conn, &support::server(1))),
        );
        let rollback = tokio::spawn(manual.store.write(|conn| {
            conn.inner.execute_batch("ROLLBACK")?;
            Ok(())
        }));
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Ran { ok: true }
        );
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Ran { ok: true }
        );
        assert_eq!(
            event(&mut manual.probe).await,
            WriterEvent::Committed { ops: 2, ok: false }
        );
        for task in [first, rollback] {
            let error = within(task)
                .await
                .expect("finishes")
                .expect_err("rolled back");
            assert!(matches!(error, StoreError::BatchAborted), "{error:?}");
        }
        assert_eq!(servers_present(&manual.store, &[1]).await, [false]);
        manual
            .alone(|conn| servers::insert(conn, &support::server(2)))
            .await
            .expect("the next batch commits");
    }

    /// When `BEGIN` fails (another connection holds the write lock), that
    /// operation fails without running and the next one still commits.
    #[tokio::test]
    async fn a_failed_begin_fails_only_that_op_and_runs_nothing() {
        let dir = TempDir::new("begin-fails");
        let mut manual = Manual::open(&dir);
        manual
            .alone(|conn| Ok(conn.inner.busy_timeout(Duration::ZERO)?))
            .await
            .expect("drops the busy timeout");
        let locker = rusqlite::Connection::open(dir.path().join(crate::STORE_FILE_NAME))
            .expect("opens a second connection");
        locker
            .execute_batch("BEGIN IMMEDIATE")
            .expect("takes the write lock");

        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        let error = within(manual.store.write(move |conn| {
            flag.store(true, Ordering::SeqCst);
            servers::insert(conn, &support::server(1))
        }))
        .await
        .expect_err("BEGIN is busy");
        assert_eq!(error.sqlite_code(), Some(ErrorCode::DatabaseBusy));
        assert!(!ran.load(Ordering::SeqCst), "the operation never ran");

        locker.execute_batch("ROLLBACK").expect("releases the lock");
        manual
            .alone(|conn| servers::insert(conn, &support::server(2)))
            .await
            .expect("the next batch commits");
        assert_eq!(servers_present(&manual.store, &[1, 2]).await, [false, true]);
    }

    /// If a failed `ROLLBACK` ever leaves the write connection inside a
    /// transaction, the next batch undoes it instead of failing at `BEGIN`,
    /// so the writer doesn't stay broken for good.
    #[tokio::test]
    async fn a_leftover_transaction_does_not_break_later_batches() {
        let dir = TempDir::new("leftover-transaction");
        let conn = support::migrated_conn(&dir);
        conn.execute_batch(
            "BEGIN; INSERT INTO settings (key, value_json) VALUES ('stale', 'true');",
        )
        .expect("leaves a transaction open");
        let config = WriterConfig {
            window: BatchWindow::Timer(Duration::ZERO),
            ..WriterConfig::default()
        };
        let writer = spawn(conn, config, NormalizeOptions::default()).expect("starts the writer");
        for n in 1..=2_u8 {
            let (reply, result) = oneshot::channel();
            let op = WriteOp::new(
                Instant::now(),
                move |conn: &WriteConn<'_>| servers::insert(conn, &support::server(n)),
                reply,
            );
            within(writer.send(op))
                .await
                .unwrap_or_else(|_| panic!("the writer takes op {n}"));
            within(result)
                .await
                .expect("the writer answers")
                .unwrap_or_else(|error| panic!("op {n} commits: {error:?}"));
        }
        drop(writer);

        let check = rusqlite::Connection::open(dir.path().join(crate::STORE_FILE_NAME))
            .expect("opens a second connection");
        let count =
            |sql: &str| -> i64 { check.query_row(sql, [], |row| row.get(0)).expect("counts") };
        assert_eq!(count("SELECT count(*) FROM servers"), 2);
        assert_eq!(
            count("SELECT count(*) FROM settings WHERE key = 'stale'"),
            0,
            "the leftover transaction was rolled back, not committed"
        );
    }

    /// Dropping every `Store` closes the queue: the writer commits the open
    /// batch, answers its callers, then stops.
    #[tokio::test]
    async fn dropping_the_store_commits_the_open_batch() {
        let dir = TempDir::new("drop-commits");
        let mut manual = Manual::open(&dir);
        let mut writes = JoinSet::new();
        for n in 1..=3_u8 {
            writes.spawn(
                manual
                    .store
                    .write(move |conn| servers::insert(conn, &support::server(n))),
            );
        }
        for _ in 0..3 {
            assert_eq!(
                event(&mut manual.probe).await,
                WriterEvent::Ran { ok: true }
            );
        }
        let Manual {
            store, mut probe, ..
        } = manual;
        drop(store);
        assert_eq!(
            event(&mut probe).await,
            WriterEvent::Committed { ops: 3, ok: true }
        );
        while let Some(done) = within(writes.join_next()).await {
            done.expect("the task finishes").expect("the write commits");
        }
        let reopened = Store::open(dir.path()).await.expect("reopens");
        assert_eq!(
            servers_present(&reopened, &[1, 2, 3]).await,
            [true, true, true]
        );
        let read_back = reopened
            .read(|conn| settings::get(conn, "missing"))
            .await
            .expect("reads");
        assert_eq!(read_back, None);
    }
}
