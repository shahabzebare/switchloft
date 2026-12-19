//! The log files, once per process.

use std::path::PathBuf;
use std::sync::OnceLock;

use switchloft_core::logging::{self, LogConfig, LogGuard, LogInitError};

/// Keeps the log files being written until the app quits.
static GUARD: OnceLock<LogGuard> = OnceLock::new();

/// Starts the log files in `dir`. It blocks for a moment. The app runs without
/// a log rather than not at all, so this can't fail.
pub(crate) fn start(dir: PathBuf) {
    match logging::init(LogConfig::new(dir)) {
        Ok(guard) => {
            let _ = GUARD.set(guard);
        }
        // An `init` that failed later on is being tried again.
        Err(LogInitError::AlreadyInitialized) => {}
        Err(error) => tracing::warn!(%error, "there are no log files"),
    }
}
