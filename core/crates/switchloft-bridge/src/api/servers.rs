//! The WAHA servers the user added.

use crate::bridge::BRIDGE;
use crate::dto::{AddServerInput, BridgeError, ServerDto, ServerPatchInput};

/// Adds a server: asks it step by step, stores the key in the keychain, and
/// starts the live connection. Each step comes as a `ProbeProgress` event.
///
/// # Errors
/// What went wrong, by code. Nothing is stored then.
pub async fn add_server(input: AddServerInput) -> Result<ServerDto, BridgeError> {
    BRIDGE.core()?.add_server(input).await
}

/// Changes a server's name, URL or key. A new URL or key is tried first, like
/// a new server's.
///
/// # Errors
/// As [`add_server`], `NotFound`, or `KeyMissing` when only the URL is new and
/// the keychain has no key to try it with. Nothing has changed then.
pub async fn update_server(id: String, patch: ServerPatchInput) -> Result<ServerDto, BridgeError> {
    BRIDGE.core()?.update_server(id, patch).await
}

/// Removes a server with its key and everything stored about it. Removing one
/// that isn't there does nothing.
///
/// No event says that the server is gone: this result does. The stream doesn't
/// bring it back after that, and tells about each session that went with it.
///
/// # Errors
/// `Keychain` or `Store`. The server is still listed then, and the call can be
/// tried again.
pub async fn remove_server(id: String) -> Result<(), BridgeError> {
    BRIDGE.core()?.remove_server(id).await
}

/// Every server, oldest first.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn list_servers() -> Result<Vec<ServerDto>, BridgeError> {
    BRIDGE.core()?.list_servers().await
}
