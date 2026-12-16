//! What a session can do.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, CapsDto, SessionRef};

/// What can be done with a session, by its server's engine and version, by its
/// own config, and by what the server said before.
///
/// Ask again after the server changed: the answer goes with the engine and
/// the version.
///
/// # Errors
/// `NotFound` when there is no such session.
pub async fn capabilities(s: SessionRef) -> Result<CapsDto, BridgeError> {
    BRIDGE.core()?.capabilities(s).await
}
