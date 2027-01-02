//! Settings › About › Diagnostics (spec M5-05): the report and the logs
//! folder.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, DiagnosticsAppDto};

/// The diagnostics report, as plain text to show, copy or save (R4): the
/// versions, this computer, every server and session with what it can do,
/// and the last errors. It holds no URL, host, chat or message id, phone
/// number or message content, and no API key the app holds: one the
/// keychain didn't give it can't be masked in a name. Servers and sessions
/// are `server-1`,
/// `session-1` and so on; with `include_names`, their names follow, each
/// only when it is plain (letters, spaces, `-`, `_` and two digits at most,
/// once a known host, URL or id is out), else as `(name hidden)`; every
/// name is hidden while the servers wait for the keychain (R5). It never
/// waits for the keychain itself.
///
/// `app` is what Dart knows: Flutter, Dart, the OS and the UI's language.
/// Build it again after the servers or sessions change: it is read when it
/// is asked for.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn diagnostics_report(
    include_names: bool,
    app: DiagnosticsAppDto,
) -> Result<String, BridgeError> {
    BRIDGE.core()?.diagnostics_report(include_names, app).await
}

/// The folder the core writes its log files in: the one `init` got (R7).
/// The app opens it in the OS's file manager.
///
/// # Errors
/// None after `init`.
pub fn logs_dir() -> Result<String, BridgeError> {
    Ok(BRIDGE.core()?.logs_dir().to_owned())
}
