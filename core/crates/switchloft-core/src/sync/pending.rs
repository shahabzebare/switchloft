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
//! It is used on the store's writer thread, inside ingest's write, and on
//! ingest's task once the write is done ([`Pending::commit`],
//! [`Pending::rollback`]). The lock is never held across an `.await`.
//!
//! **A batch's fate.** What the write of a batch applied of the waiting
//! patches, and the fetches it asked for, wait for the write's result. When
//! the write fails as a whole, the patches it applied wait again. Patches
//! that started waiting in it wait on, and the fetches for them are sent
//! either way.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use switchloft_store::{StoreError, WriteConn};
use waha_types::{MessageId, SessionKey};

use super::ingest::FetchRequest;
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
    /// The batch's undo log: what [`Pending::apply_waiting`] took out since
    /// the last [`Pending::commit`] or [`Pending::rollback`], as it was. It
    /// holds message text, so it goes as soon as the batch's fate is known.
    taken: Vec<(SessionKey, String, Entry)>,
    /// The messages [`Pending::add`] asked for since then: ingest sends the
    /// fetches once the batch's write is done, whatever its result.
    requests: Vec<FetchRequest>,
    /// Where the write of the current event or page started in each log.
    mark: Mark,
}

/// How long each log of [`State`] was at [`Pending::begin`].
#[derive(Clone, Copy, Default)]
struct Mark {
    changed: usize,
    taken: usize,
}

impl State {
    /// Undoes what the logs hold past `mark`: the messages changed are
    /// forgotten, and the patches taken wait again. Patches added since
    /// then wait on, and so do their fetch requests.
    fn rewind(&mut self, mark: Mark) {
        self.changed.truncate(mark.changed);
        let taken = self.taken.split_off(mark.taken.min(self.taken.len()));
        // The newest first, so each bare id ends as it was before.
        for (session, bare, entry) in taken.into_iter().rev() {
            let buffer = self.sessions.entry(session).or_default();
            buffer.put_back(&bare, entry);
        }
    }

    /// The batch is done: its undo log goes, and so do its fetch requests,
    /// which are returned when patches still wait for their messages.
    fn finish(&mut self) -> Vec<FetchRequest> {
        self.changed.clear();
        self.taken.clear();
        self.mark = Mark::default();
        let requests = std::mem::take(&mut self.requests);
        requests
            .into_iter()
            .filter(|request| {
                self.sessions
                    .get(&request.session)
                    .is_some_and(|buffer| buffer.entries.contains_key(request.route.bare()))
            })
            .collect()
    }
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

    /// Puts back the patches of an entry that was taken out, each in its
    /// place in line, with what waits for the bare id now. One that is still
    /// there stays once. The bare id was asked for if either says so.
    fn put_back(&mut self, bare: &str, entry: Entry) {
        if entry.waiting.is_empty() {
            return;
        }
        let Self { entries, order, .. } = self;
        let current = entries.entry(bare.to_owned()).or_default();
        current.asked |= entry.asked;
        for waiting in entry.waiting {
            if current.waiting.iter().any(|known| known.seq == waiting.seq) {
                continue;
            }
            order.insert(waiting.seq, (bare.to_owned(), waiting.at));
            current.waiting.push(waiting);
        }
        current.waiting.sort_by_key(|waiting| waiting.seq);
        self.trim();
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

    /// Keeps a patch whose message isn't stored, with `request`, how to ask
    /// for the message when it can be asked for (R9). Returns whether it is
    /// asked for: when no patch for the same bare id asked before. The
    /// request comes back from [`Pending::commit`] or [`Pending::rollback`]
    /// once the batch's write is done, unless the message came meanwhile.
    pub(crate) fn add(
        &self,
        session: &SessionKey,
        patch: Patch,
        request: Option<FetchRequest>,
    ) -> bool {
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
        let request = request.filter(|_| !entry.asked);
        let ask = request.is_some();
        entry.asked |= ask;
        buffer.trim();
        state.requests.extend(request);
        ask
    }

    /// A write of one event or page starts, in its own savepoint: what
    /// [`Pending::apply_waiting`] does from here on can be undone by
    /// [`Pending::undo`]. Patches added from here on wait whatever comes.
    pub(crate) fn begin(&self) {
        let mut state = self.state();
        state.mark = Mark {
            changed: state.changed.len(),
            taken: state.taken.len(),
        };
    }

    /// The savepoint since [`Pending::begin`] was rolled back: the patches
    /// applied in it wait again, and the messages they changed are
    /// forgotten.
    pub(crate) fn undo(&self) {
        let mut state = self.state();
        let mark = state.mark;
        state.rewind(mark);
    }

    /// The messages [`Pending::apply_waiting`] changed since this was last
    /// called. A batch calls it once it has written every event and page.
    pub(crate) fn take_changed(&self) -> Vec<(SessionKey, MessageId)> {
        std::mem::take(&mut self.state().changed)
    }

    /// The batch is committed: what it applied stays applied. The undo log,
    /// which holds message text, goes. Returns the fetches to send: those
    /// the batch asked for whose messages patches still wait for.
    pub(crate) fn commit(&self) -> Vec<FetchRequest> {
        self.state().finish()
    }

    /// The batch's write failed as a whole, as when its COMMIT fails: the
    /// patches it applied wait again. Patches that started waiting in it
    /// wait on, so the fetches it asked for are returned to send, like
    /// [`Pending::commit`]'s.
    ///
    /// Ingest also calls it when the write's result is lost
    /// (`StoreError::TaskFailed`), though the write may have committed. The
    /// patches it puts back are then stored already, and apply again if
    /// their message is stored again before they expire. Acks, receipts,
    /// edits and revokes change nothing then: an ack never goes down, an
    /// older edit is ignored, a revoke stays. A reaction can:
    /// `reactions::set` has no time check, so a reaction put back can
    /// replace a later one from the same person, or bring back one removed
    /// since. This is rare, and left as it is.
    pub(crate) fn rollback(&self) -> Vec<FetchRequest> {
        let mut state = self.state();
        state.rewind(Mark::default());
        state.finish()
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
    /// rolled back then, and [`Pending::undo`] puts back what this took;
    /// [`Pending::rollback`] does when the whole batch fails.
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
            buffer.put_back(bare, left);
        }
        Ok(changed_row)
    }
}

#[cfg(test)]
pub(super) mod tests;
