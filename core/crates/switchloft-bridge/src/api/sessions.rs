//! The WhatsApp sessions on the servers.

use crate::bridge::BRIDGE;
use crate::dto::{
    BridgeError, SessionActionDto, SessionDetailDto, SessionDto, SessionFilter, SessionRef,
    UnreadSummaryDto,
};

/// The sessions as they are stored, by server and name. A server that isn't
/// there has none.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn list_sessions(filter: SessionFilter) -> Result<Vec<SessionDto>, BridgeError> {
    BRIDGE.core()?.list_sessions(filter).await
}

/// The unread counts of every session, and their sums, for the first paint
/// (spec M3-07). Listen to `ui_events` first: later changes come with each
/// `SessionUpsert`, which has the session's counts.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn unread_summary() -> Result<UnreadSummaryDto, BridgeError> {
    BRIDGE.core()?.unread_summary().await
}

/// Starts, stops, restarts, logs out or deletes a session, and returns once
/// the server's answer is stored. What changes later comes as events.
///
/// Ask `capabilities` first: an action it says No to fails here without a
/// request.
///
/// # Errors
/// Nothing was sent for these: `Unsupported` when the server, its engine or
/// its version can't do it, `Forbidden` when its API key may not (as it said
/// before), `NotFound` for a session that isn't stored, and `Unreachable` when
/// the server isn't connected. Otherwise what the server answered, such as
/// `Forbidden` for a key without the scope.
pub async fn session_action(s: SessionRef, action: SessionActionDto) -> Result<(), BridgeError> {
    BRIDGE.core()?.session_action(s, action).await
}

/// Everything the detail panel shows of a session, as it is stored: its
/// account, its server, its limits, why it failed, and the newest 20 changes
/// of its status. Nothing is asked of the server, and nothing secret comes
/// back.
///
/// # Errors
/// `NotFound` when there is no such session, `InvalidInput` for a server id
/// that isn't one, and `Store` when the database can't be read.
pub async fn session_detail(s: SessionRef) -> Result<SessionDetailDto, BridgeError> {
    BRIDGE.core()?.session_detail(s).await
}
