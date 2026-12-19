//! The WhatsApp sessions on the servers.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, SessionDto, SessionFilter};

/// The sessions as they are stored, by server and name. A server that isn't
/// there has none.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn list_sessions(filter: SessionFilter) -> Result<Vec<SessionDto>, BridgeError> {
    BRIDGE.core()?.list_sessions(filter).await
}
