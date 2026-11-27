//! The functions and types Dart sees. flutter_rust_bridge scans only this
//! module (`rust_input: crate::api`). Rules (Plan §4.10): plain data,
//! nothing secret, everything paged.
//!
//! These are the Phase 0 demo DTOs (spec P0-05); M1-16 replaces them.

use crate::frb_generated::StreamSink;
use crate::runtime::STATE;

/// What Flutter passes to [`init`].
pub struct InitConfig {
    /// App data directory (for the database, from M1). Unused in Phase 0.
    pub data_dir: String,
    /// The UI locale, for example `en` or `ar`.
    pub locale: String,
}

/// What [`init`] returns: the core version and the platform it runs on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    /// The `switchloft-bridge` crate version.
    pub core_version: String,
    /// The OS the core runs on: `macos`, `windows` or `linux`.
    pub platform: String,
}

/// One push from the core. In Phase 0 it carries demo ticks; real `UiEvent`s
/// replace it in M1-16. `i64`, not `u64`: FRB maps `u64` to Dart `BigInt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiEventBatch {
    /// Batch number on this stream, starting at 1.
    pub seq: i64,
    /// Demo tick counts in this batch, starting at 1 and increasing by one.
    pub ticks: Vec<i64>,
}

/// Errors Dart can receive from the bridge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeError {
    /// A function was called before [`init`].
    NotInitialized,
    /// The core runtime couldn't be started.
    RuntimeFailed,
}

/// Starts the core once: creates the multi-thread Tokio runtime and returns
/// the core version and platform. Calling it again (after a Flutter hot
/// restart) returns the same [`AppInfo`] without a second runtime.
///
/// # Errors
/// [`BridgeError::RuntimeFailed`] if the runtime can't be created.
pub fn init(cfg: InitConfig) -> Result<AppInfo, BridgeError> {
    STATE.init(cfg)
}

/// The single push stream from the core to Flutter. A new call replaces the
/// previous stream and stops its task.
///
/// # Errors
/// Before [`init`], the stream gets [`BridgeError::NotInitialized`] as its
/// error (spec P0-05, R6).
pub fn ui_events(sink: StreamSink<UiEventBatch>) -> Result<(), BridgeError> {
    match STATE.start_ticker(sink) {
        // Already delivered through the stream. Returning it as well would
        // surface in Dart as an uncaught async error: the generated
        // `uiEvents()` doesn't await this call.
        Err(BridgeError::NotInitialized) => Ok(()),
        other => other,
    }
}

/// Runs automatically when Dart calls `RustLib.init()`: FRB's default panic
/// and log handling.
#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
