//! Starting the core, its events, and what the window shows.

use switchloft_core::app::Keys;

use crate::bridge::BRIDGE;
use crate::dto::{AppInfo, BridgeError, ChatRef, InitConfig, UiEventBatch};
use crate::frb_generated::StreamSink;
use crate::logs;
use crate::runtime::RUNTIME;

/// Starts the core: the log files, the database and everything stored in it.
/// The servers connect in the background, so this doesn't wait for a network.
///
/// Calling it again, as a Flutter hot restart does, starts nothing and returns
/// the same [`AppInfo`]. After an error it can be tried again.
///
/// # Errors
/// `Store` when the database can't be opened, `InvalidInput` for a folder that
/// isn't an absolute path, and `Internal` when the OS has no threads left.
pub async fn init(cfg: InitConfig) -> Result<AppInfo, BridgeError> {
    // This call runs on it already, unless it couldn't be started.
    RUNTIME.get()?;
    let keys = Keys::of_this_computer(&cfg.app_data_dir);
    BRIDGE.init(cfg, keys, logs::start).await
}

/// The one stream of everything that changes, in batches: every 16 ms while
/// the window is visible, every 250 ms while it is hidden, and none while
/// nothing happens.
///
/// Listen first, then ask for the lists: what changes in between comes as an
/// event. Calling it again ends the stream before. Events that came while
/// nobody listened come with the first batch.
///
/// # Errors
/// None: before [`init`] has finished, the stream gets one batch with a
/// `UiEvent::Error` that says `NotInitialized`, and ends. The generated Dart
/// function doesn't wait for this result, so an error here would be an
/// uncaught one.
pub fn ui_events(sink: StreamSink<UiEventBatch>) -> Result<(), BridgeError> {
    BRIDGE.ui_events(sink);
    Ok(())
}

/// Says whether the window is on screen, and which chat the user looks at.
///
/// # Errors
/// `InvalidInput` when the chat isn't one.
pub async fn set_window_state(
    visible: bool,
    focused_chat: Option<ChatRef>,
) -> Result<(), BridgeError> {
    BRIDGE.core()?.set_window_state(visible, focused_chat)
}

/// Runs on its own when Dart loads this library. It only makes panics carry a
/// backtrace.
#[flutter_rust_bridge::frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}
