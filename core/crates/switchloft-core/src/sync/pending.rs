//! Patches that wait for their message (spec M3-05, R8; research receiving
//! §4.3).
//!
//! An ack can come before its message, for one sent from the phone, and an
//! edit, a revoke or a reaction can name a message the app never stored. Each
//! session keeps such patches by bare id, in the order they came, for
//! [`EXPIRY`] at most, and [`MAX_WAITING`] of them at most: past that the
//! oldest goes.
//!
//! [`Pending`] is also a [`TxHook`]: when ingest stores a message with a bare
//! id that patches wait for, it applies them in the same transaction. One
//! whose chat isn't the message's waits on.
//!
//! Everything here runs on the store's writer thread, inside ingest's write,
//! so the lock is never held across an `.await`.

use std::sync::Arc;
use std::time::Duration;

use switchloft_store::{StoreError, WriteConn};
use waha_types::{MessageId, SessionKey};

use super::ingest::{Origin, TxHook};
use super::patches::Patch;
use crate::events::StoredMessage;
use crate::sleep::Clock;

/// How many patches one session keeps waiting at most (spec M3-05, design
/// notes). A new one past it pushes the oldest out.
pub(crate) const MAX_WAITING: usize = 10_000;

/// How long a patch waits for its message at most (R8).
pub(crate) const EXPIRY: Duration = Duration::from_secs(10 * 60);

/// The patches that wait, by session and bare id.
pub(crate) struct Pending {
    clock: Arc<dyn Clock>,
}

impl Pending {
    /// An empty buffer whose patches age by `clock`.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self { clock }
    }

    /// Keeps a patch whose message isn't stored. Returns whether to ask for
    /// the message now (R9): when it is `fetchable` and no patch for the same
    /// bare id asked before.
    pub(crate) fn add(&self, session: &SessionKey, patch: Patch, fetchable: bool) -> bool {
        let _ = (&self.clock, session, patch, fetchable);
        false
    }

    /// A write of one event or page starts: what the hook takes from here on
    /// can be put back by [`Pending::undo`].
    pub(crate) fn begin(&self) {}

    /// The write since [`Pending::begin`] was rolled back: the patches the
    /// hook applied in it wait again, and the messages it changed are
    /// forgotten.
    pub(crate) fn undo(&self) {}

    /// The messages the hook changed since this was last called.
    pub(crate) fn take_changed(&self) -> Vec<(SessionKey, MessageId)> {
        Vec::new()
    }

    /// The bare ids of the session's waiting patches, oldest first, once per
    /// patch.
    #[cfg(test)]
    pub(crate) fn waiting(&self, session: &SessionKey) -> Vec<String> {
        let _ = session;
        Vec::new()
    }
}

impl TxHook for Pending {
    fn after_upsert(
        &self,
        conn: &WriteConn<'_>,
        row: &StoredMessage,
        inserted: bool,
        origin: Origin,
    ) -> Result<(), StoreError> {
        let _ = (conn, row, inserted, origin);
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests;
