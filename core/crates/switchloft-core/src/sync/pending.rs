//! Patches that wait for their message (spec M3-05, R8; research receiving
//! §4.3).
//!
//! An ack can come before its message, for one sent from the phone, and an
//! edit, a revoke or a reaction can name a message the app never stored. Each
//! session keeps such patches by bare id, in the order they came, for
//! [`EXPIRY`] at most, and [`MAX_WAITING`] of them at most: past that the
//! oldest goes.
//!
//! When ingest stores a message with a bare id that patches wait for, it
//! applies them in the same transaction ([`Pending::apply_waiting`]), before
//! its [`TxHook`](super::ingest::TxHook)s, which then see the row as the
//! patches left it. One whose chat isn't the message's waits on.
//!
//! Everything here runs on the store's writer thread, inside ingest's write,
//! so the lock is never held across an `.await`.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use switchloft_store::{StoreError, WriteConn};
use waha_types::{MessageId, SessionKey};

use super::patches::{self, Outcome, Patch};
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
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    sessions: HashMap<SessionKey, Buffer>,
    /// The messages [`Pending::apply_waiting`] changed, for the batch's
    /// `MessagePatch` events.
    changed: Vec<(SessionKey, MessageId)>,
    /// What [`Pending::apply_waiting`] took out since [`Pending::begin`], as
    /// it was.
    taken: Vec<(SessionKey, String, Entry)>,
    /// How many of `changed` were there at [`Pending::begin`].
    changed_before: usize,
}

/// One session's waiting patches.
#[derive(Default)]
struct Buffer {
    /// By bare id.
    entries: HashMap<String, Entry>,
    /// Every waiting patch's bare id and arrival time, by arrival: the
    /// oldest go first.
    order: BTreeMap<u64, (String, SystemTime)>,
    /// The next arrival number.
    next: u64,
}

/// The patches that wait for one bare id.
#[derive(Clone, Default)]
struct Entry {
    waiting: Vec<Waiting>,
    /// Whether one of them asked for the message (R9).
    asked: bool,
}

#[derive(Clone)]
struct Waiting {
    /// Its arrival number in [`Buffer::order`].
    seq: u64,
    /// When it came, by the buffer's clock.
    at: SystemTime,
    patch: Patch,
}

impl Buffer {
    /// Drops the patches that waited longer than [`EXPIRY`] by `now`. A clock
    /// that went back keeps them.
    fn expire(&mut self, now: SystemTime) {
        while let Some((&seq, (_, at))) = self.order.first_key_value() {
            let waited = now.duration_since(*at).unwrap_or_default();
            if waited <= EXPIRY {
                return;
            }
            self.remove_seq(seq);
        }
    }

    /// Drops the oldest patches past [`MAX_WAITING`].
    fn trim(&mut self) {
        while self.order.len() > MAX_WAITING {
            let Some((&seq, _)) = self.order.first_key_value() else {
                return;
            };
            self.remove_seq(seq);
        }
    }

    fn remove_seq(&mut self, seq: u64) {
        let Some((bare, _)) = self.order.remove(&seq) else {
            return;
        };
        if let Some(entry) = self.entries.get_mut(&bare) {
            entry.waiting.retain(|waiting| waiting.seq != seq);
            if entry.waiting.is_empty() {
                self.entries.remove(&bare);
            }
        }
    }

    /// Takes the entry of a bare id out of the buffer.
    fn take(&mut self, bare: &str) -> Option<Entry> {
        let entry = self.entries.remove(bare)?;
        for waiting in &entry.waiting {
            self.order.remove(&waiting.seq);
        }
        Some(entry)
    }

    /// Puts an entry back, each patch in its place in line. Whatever is
    /// there for the bare id goes.
    fn restore(&mut self, bare: &str, entry: Entry) {
        let _ = self.take(bare);
        if entry.waiting.is_empty() {
            return;
        }
        for waiting in &entry.waiting {
            self.order
                .insert(waiting.seq, (bare.to_owned(), waiting.at));
        }
        self.entries.insert(bare.to_owned(), entry);
    }
}

impl Pending {
    /// An empty buffer whose patches age by `clock`.
    pub(crate) fn new(clock: Arc<dyn Clock>) -> Self {
        Self {
            clock,
            state: Mutex::default(),
        }
    }

    /// A poisoned lock is recovered: each change keeps the buffer whole.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps a patch whose message isn't stored. Returns whether to ask for
    /// the message now (R9): when it is `fetchable` and no patch for the same
    /// bare id asked before.
    pub(crate) fn add(&self, session: &SessionKey, patch: Patch, fetchable: bool) -> bool {
        let now = self.clock.now();
        let mut state = self.state();
        let buffer = state.sessions.entry(session.clone()).or_default();
        buffer.expire(now);
        let seq = buffer.next;
        buffer.next += 1;
        let bare = patch.bare().to_owned();
        buffer.order.insert(seq, (bare.clone(), now));
        let entry = buffer.entries.entry(bare).or_default();
        entry.waiting.push(Waiting {
            seq,
            at: now,
            patch,
        });
        let ask = fetchable && !entry.asked;
        entry.asked |= ask;
        buffer.trim();
        ask
    }

    /// A write of one event or page starts: what [`Pending::apply_waiting`]
    /// takes from here on can be put back by [`Pending::undo`].
    pub(crate) fn begin(&self) {
        let mut state = self.state();
        state.taken.clear();
        state.changed_before = state.changed.len();
    }

    /// The write since [`Pending::begin`] was rolled back: the patches
    /// applied in it wait again, and the messages they changed are
    /// forgotten.
    pub(crate) fn undo(&self) {
        let mut state = self.state();
        let before = state.changed_before;
        state.changed.truncate(before);
        let taken = std::mem::take(&mut state.taken);
        // The newest first, so each bare id ends as it was at `begin`.
        for (session, bare, entry) in taken.into_iter().rev() {
            let buffer = state.sessions.entry(session).or_default();
            buffer.restore(&bare, entry);
        }
    }

    /// The messages [`Pending::apply_waiting`] changed since this was last
    /// called. A batch calls it once it has written every event and page, so
    /// the undo log, which holds message text, goes too.
    pub(crate) fn take_changed(&self) -> Vec<(SessionKey, MessageId)> {
        let mut state = self.state();
        state.taken.clear();
        std::mem::take(&mut state.changed)
    }

    /// Whether patches still wait for the bare id in the session.
    pub(crate) fn waits_for(&self, session: &SessionKey, bare: &str) -> bool {
        self.state()
            .sessions
            .get(session)
            .is_some_and(|buffer| buffer.entries.contains_key(bare))
    }

    /// The bare ids of the session's waiting patches, oldest first, once per
    /// patch.
    #[cfg(test)]
    pub(crate) fn waiting(&self, session: &SessionKey) -> Vec<String> {
        self.state()
            .sessions
            .get(session)
            .map(|buffer| {
                buffer
                    .order
                    .values()
                    .map(|(bare, _)| bare.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Applies what waits for the message's bare id, in the order it came,
    /// in ingest's write of the message, before its
    /// [`TxHook`](super::ingest::TxHook)s. A patch whose chat isn't the
    /// message's waits on. Returns whether a patch changed the message, so
    /// the hooks get the row as it is now.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`]. The write of the message's event or page is
    /// rolled back then, and [`Pending::undo`] puts back what this took.
    pub(crate) fn apply_waiting(
        &self,
        conn: &WriteConn<'_>,
        row: &StoredMessage,
    ) -> Result<bool, StoreError> {
        let session = &row.message.session;
        let bare = row.message.id.bare();
        let now = self.clock.now();
        let taken = {
            let mut state = self.state();
            let Some(buffer) = state.sessions.get_mut(session) else {
                return Ok(false);
            };
            buffer.expire(now);
            let taken = buffer.take(bare);
            if let Some(entry) = &taken {
                state
                    .taken
                    .push((session.clone(), bare.to_owned(), entry.clone()));
            }
            taken
        };
        let Some(entry) = taken else {
            return Ok(false);
        };
        let mut left = Entry {
            waiting: Vec::new(),
            asked: entry.asked,
        };
        let mut changed_row = false;
        for waiting in entry.waiting {
            match patches::apply(conn, session, &waiting.patch)? {
                Outcome::Changed(id) => {
                    changed_row |= id == row.message.id;
                    self.state().changed.push((session.clone(), id));
                }
                Outcome::Unchanged => {}
                Outcome::Missing => left.waiting.push(waiting),
            }
        }
        if !left.waiting.is_empty() {
            let mut state = self.state();
            let buffer = state.sessions.entry(session.clone()).or_default();
            buffer.restore(bare, left);
        }
        Ok(changed_row)
    }
}

#[cfg(test)]
pub(super) mod tests;
