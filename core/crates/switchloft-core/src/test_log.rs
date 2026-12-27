//! What a test logs, for the test to read (tests only).
//!
//! One subscriber serves every test of the crate, and writes each line to
//! the capture of the thread that logged it. A subscriber per test
//! (`set_default`) misses lines while other tests run: `tracing` caches
//! process-wide which callsites are on, and the most verbose level any
//! subscriber wants, so a test on another thread, with no subscriber or a
//! quieter one, can switch the captured lines off. A test and the tasks it
//! spawns on its current-thread runtime run on one thread.

use std::cell::RefCell;
use std::io;
use std::sync::Once;

thread_local! {
    /// What this thread has logged since [`capture_log`].
    static LOG: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// Writes to the capture of the thread that logs, if it has one.
struct ThreadLog;

impl io::Write for ThreadLog {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        LOG.with_borrow_mut(|log| log.iter_mut().for_each(|log| log.extend(bytes)));
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Keeps every line this thread logs from now on, at every level.
pub(crate) fn capture_log() {
    static SUBSCRIBER: Once = Once::new();
    // One for all tests: `tracing` remembers process-wide who listens.
    SUBSCRIBER.call_once(|| {
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(|| ThreadLog)
            .init();
    });
    LOG.set(Some(Vec::new()));
}

/// What this thread logged since [`capture_log`], which it ends.
pub(crate) fn captured_log() -> String {
    String::from_utf8(LOG.take().expect("a capture")).expect("UTF-8")
}
