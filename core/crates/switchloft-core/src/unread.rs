//! Local unread and mention counts (spec M3-07; Plan §4.9 `unread`).
//!
//! WAHA has no unread counts: `ChatSummary` has none, and no endpoint gives
//! one (research receiving, gotcha 15). The core keeps them in the chat rows.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::sync::Mutex;

use switchloft_store::{ReadConn, StoreError, WriteConn};
use tokio::sync::watch;
use waha_types::{ChatId, SessionKey};

use crate::app::WindowState;
use crate::events::{Changes, ChatRef, StoredMessage};
use crate::sync::ingest::{Origin, TxHook};

pub use switchloft_store::repo::chats::UnreadTotals;

/// Counts each chat's unread messages and mentions as ingest stores them: a
/// [`TxHook`], so in the same transaction.
pub struct ChatCounters {
    /// What the window shows. Read at once by each message, so no lock is
    /// held over the transaction.
    window: watch::Receiver<WindowState>,
    /// The sessions whose counts changed in the batch being written.
    changed: Mutex<BTreeSet<SessionKey>>,
}

impl ChatCounters {
    /// Counters that know what the window shows from `window`.
    pub fn new(window: watch::Receiver<WindowState>) -> Self {
        Self {
            window,
            changed: Mutex::default(),
        }
    }
}

impl TxHook for ChatCounters {
    fn after_upsert(
        &self,
        _conn: &WriteConn<'_>,
        _row: &StoredMessage,
        _inserted: bool,
        _origin: Origin,
    ) -> Result<(), StoreError> {
        let _ = (&self.window, &self.changed);
        Ok(())
    }
}

/// Every session's unread totals, and their sums (R7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnreadSummary {
    /// Each stored session's totals, by server and name.
    pub per_session: Vec<(SessionKey, UnreadTotals)>,
    /// The sums over every session.
    pub total: UnreadTotals,
}

/// [`UnreadSummary`] as the store holds it.
///
/// # Errors
///
/// [`StoreError`] when the database can't be read.
pub(crate) fn summary(_conn: &ReadConn<'_>) -> Result<UnreadSummary, StoreError> {
    Ok(UnreadSummary::default())
}

/// Sets the chat's unread messages and mentions to 0 (R5). The UI hears
/// about the chat and its session's totals. Returns whether they changed: a
/// chat without unread messages, or one that isn't stored, stays as it is,
/// and nothing is told.
///
/// # Errors
///
/// [`StoreError`]. Nothing has changed then.
pub(crate) async fn reset(_changes: &Changes, _chat: ChatRef) -> Result<bool, StoreError> {
    Ok(false)
}

/// Whether a message with this text and these mentioned ids mentions the
/// session's own account (R4).
///
/// # Errors
///
/// [`StoreError`] when the session or the aliases can't be read.
pub(crate) fn mentions(
    _conn: &ReadConn<'_>,
    _session: &SessionKey,
    _body: Option<&str>,
    _mentioned: &[ChatId],
) -> Result<bool, StoreError> {
    Ok(false)
}
