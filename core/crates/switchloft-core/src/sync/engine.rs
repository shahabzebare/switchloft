//! The sync engine (spec M3-06; Plan §4.9 `sync`, §6.1, §6.7): one state
//! machine per session ([`SyncPhase`]), so that each `WORKING` session has its
//! history in the store, and the user reads what is cached without waiting on
//! the network.
//!
//! **Triggers** (R10: there is no other, and no timer):
//!
//! - A session reaches `WORKING` without a `sync_state` row: [`Initial`]
//!   pages the chat list and fetches the newest messages of the 30 newest
//!   direct and group chats (R2, `initial`).
//! - A server's sessions were resynced after a connect: what is `WORKING` and
//!   synced fills the gap since its last event (R4, `gapfill`); what isn't
//!   synced runs [`Initial`]. A wake opens every socket again
//!   ([`crate::sleep`]), so it comes the same way.
//! - The user pages back through a chat or opens one (R6, R7, `history`).
//!
//! **Gaps.** A socket that opens, drops or opens again opens a gap for each
//! synced session of its server: the gap cursor becomes the session's
//! `last_event_ts`, unless a gap is open already (`sync_state`). That happens
//! before the socket's next event is stored, so nothing newer than the gap
//! moves it. A gap-fill moves the cursor as it stores each page, and closes it
//! at the end, so one that stops half-way goes on from there (R5). A gap that
//! opens while a gap-fill runs stays open, and so does one that opens during
//! the first sync: the next gap-fill fills it.
//!
//! **Bounds** (spec M3-06b, R1). A call that pages WAHA asks for at most
//! [`PAGES_PER_CALL`] pages and stores each page as it comes, in a batch of
//! its own. A gap-fill makes as many calls as its gap needs, each from where
//! the last one stopped, but at most [`CROWDED_CALLS`] within one crowded
//! second, where the next gap-fill of the run goes on (spec M3-06c, R1);
//! [`SyncEngine::refresh_head`] makes one, and its next call goes on from
//! there, which the chat's row keeps (schema v9), so a call that is
//! cancelled or an app that quits leaves no hole.
//!
//! **Progress** goes to the UI as [`UiEvent::SyncProgress`]: on every phase
//! change, and within a phase at most every 250 ms, by the engine's clock
//! (R8), but for the last event of a phase, `done == total`, which always
//! goes (spec M3-06b, R3).
//!
//! **Stopping.** A session that is removed, or whose server is, stops at
//! once: [`forget_removed`] hears it from [`Changes`], aborts the session's
//! task and drops its machine (spec M3-06b, R4). [`SyncEngine::stop`] stops
//! every session, and no trigger starts anything after it.
//!
//! [`Initial`]: SyncPhase::Initial
//! [`CROWDED_CALLS`]: super::gapfill::CROWDED_CALLS

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::{self, Chat, HeadCursor};
use switchloft_store::repo::messages::MessageCursor;
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::sync_state::{self, SyncState};
use switchloft_store::{StoreError, WriteConn};
use tokio::sync::broadcast;
use tokio::task::{AbortHandle, JoinSet};
use tracing::Instrument;
use waha_api::ChatSummary;
use waha_types::{ChatId, Engine, ServerId, SessionKey, SessionStatus};
use waha_ws::{Event, WsOutput, WsSignal};

use super::ingest::{self, Ingest, IngestError, Origin, TxHook};
use super::remote::{Remote, RemoteError};
use crate::caps::{Action, Capability, Caps, Reason, ServerFacts, SessionFacts};
use crate::events::{Changes, ChatRef, StoredMessage, UiEvent, Watcher};
use crate::sleep::{Clock, unix_ms};

/// How many of the newest chats the first sync fetches messages for (R2).
pub(super) const INITIAL_CHATS: usize = 30;

/// How many chats an overview page has, and how many messages a page of one
/// chat has (R2, R4, R7).
pub(super) const PAGE: u32 = 50;

/// How many messages a page of every chat has (R4).
pub(super) const ALL_PAGE: u32 = 100;

/// The most pages one call of [`SyncEngine::refresh_head`], or of a
/// gap-fill's `newest_since` and `fill_all`, asks WAHA for (spec M3-06b,
/// R1): 500 messages of one chat, or 1,000 of every chat. Small enough that
/// one call stays short and holds little, so a chat that opens shows its
/// newest messages soon; big enough that most gaps fill in one call.
pub(super) const PAGES_PER_CALL: u32 = 10;

/// How far one call that pages WAHA got (spec M3-06b, R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Paged<C> {
    /// Every page is in.
    Done,
    /// It stopped at [`PAGES_PER_CALL`]: the next call goes on from here.
    More(C),
}

/// The least time between two progress events of one phase (R8).
pub const PROGRESS_EVERY: Duration = Duration::from_millis(250);

/// Where one session's sync is (R1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum SyncPhase {
    /// Nothing has started it in this run.
    #[default]
    Idle,
    /// The first sync: the chat list, then the newest messages of the newest
    /// chats.
    Initial,
    /// Up to date: the socket brings what is new. A session whose gap-fill
    /// failed is never `Live` until a gap-fill fills its gap (spec M3-06b,
    /// R4): it is `Idle` till then. One whose gap-fill stalled is `Live` at
    /// once, its gap open at the second it stalled on (spec M3-06c, R1).
    Live,
    /// Filling what the socket missed while it was closed.
    GapFill,
    /// The session can't serve chats, so sync asks its server nothing.
    Unavailable(Unavailable),
}

/// Why a session can't serve chats (R9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unavailable {
    /// A NOWEB session without `config.noweb.store.enabled` (research engines
    /// §2.5): its chat and message calls return nothing.
    NowebStore,
    /// A GOWS session with `config.gows.storage.chats` or
    /// `config.gows.storage.messages` off.
    GowsStorage,
    /// The capability registry says no to the chats API.
    Capability(Reason),
}

/// One page of a chat's history (R6), newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryPage {
    /// The messages, newest first. A page can hold a few more than asked
    /// for: it ends in the middle of a second only at 500 rows (spec M3-06b,
    /// R2). The next page starts before its oldest message. An incomplete
    /// page can be empty short of the start, as when WAHA can't be reached:
    /// the next call goes on from the same place.
    pub messages: Vec<StoredMessage>,
    /// Whether the page ends with the chat's first message: nothing is older.
    pub at_start: bool,
    /// Whether older messages may exist that the page doesn't have: the call
    /// to WAHA failed, the session can't serve chats, a page from WAHA added
    /// nothing to the chat, the most pages a call asks for didn't fill it,
    /// or the most it asks for to page through a crowded second didn't get
    /// past it (spec M3-06c, R2). The page has what the store has. It can
    /// end inside a second the store lacks more of: what a later call
    /// stores of it sorts under the page's last row, so paging back from
    /// there shows it (spec M3-06e, R1).
    pub incomplete: bool,
    /// Where the chat's head refresh goes on, read with the messages
    /// ([`chats::head_cursor`]): while it is `Some`, the store has a hole
    /// under the newest pages, which a page with messages on both sides of
    /// it crosses (spec M3-08b, R1).
    pub(crate) head: Option<HeadCursor>,
}

/// Why a sync step or a history call didn't finish.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SyncError {
    /// No such session is stored.
    #[error("no such session")]
    UnknownSession,
    /// The session can't serve chats (R9). Nothing was asked.
    #[error("the session can't serve chats")]
    Unavailable(Unavailable),
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// What came wasn't stored.
    #[error(transparent)]
    Ingest(#[from] IngestError),
    /// WAHA brought nothing.
    #[error(transparent)]
    Remote(#[from] RemoteError),
    /// A gap-fill's pages didn't get past one second: the most calls it
    /// makes from one second, each of [`PAGES_PER_CALL`] pages, had only
    /// messages of that second (spec M3-06b, R1; spec M3-06c, R1). The gap
    /// stays open there, and the session goes `Live`; the next gap-fill of
    /// the run goes on where this one stopped.
    #[error("the pages didn't get past one second")]
    Stalled,
}

/// A [`SyncEngine`] that may be gone.
#[derive(Clone)]
pub(crate) struct WeakSyncEngine(Weak<Shared>);

impl WeakSyncEngine {
    /// The engine, while it runs.
    pub(crate) fn upgrade(&self) -> Option<SyncEngine> {
        self.0.upgrade().map(|shared| SyncEngine { shared })
    }
}

/// A [`Watcher`] that stops the sync of each session the UI hears was
/// removed (spec M3-06b, R4), once `engine` is set: the engine starts after
/// the [`Changes`] that tell. It returns at once.
pub(crate) fn forget_removed(engine: Arc<OnceLock<WeakSyncEngine>>) -> Watcher {
    Arc::new(move |event| {
        if let UiEvent::SessionRemoved { session } = event
            && let Some(sync) = engine.get().and_then(WeakSyncEngine::upgrade)
        {
            sync.forget(session);
        }
    })
}

/// Keeps `sync_state.last_event_ts` at the newest message from the socket
/// and from gap-fills (R5): a [`TxHook`], so in the transaction that stores
/// the message. A session whose first sync isn't done has no row, and gets
/// none from here.
pub(crate) struct LastEventTs;

impl TxHook for LastEventTs {
    fn after_upsert(
        &self,
        conn: &WriteConn<'_>,
        row: &StoredMessage,
        _inserted: bool,
        origin: Origin,
    ) -> Result<bool, StoreError> {
        if matches!(origin, Origin::Live | Origin::GapFill) {
            sync_state::raise_last_event_ts(conn, &row.message.session, row.message.ts)?;
        }
        Ok(false)
    }
}

/// The sync engine. Clones share it; [`SyncEngine::stop`] stops it.
#[derive(Clone)]
pub(crate) struct SyncEngine {
    shared: Arc<Shared>,
}

pub(super) struct Shared {
    pub(super) changes: Changes,
    pub(super) ingest: Ingest,
    pub(super) caps: Arc<Caps>,
    pub(super) remote: Arc<dyn Remote>,
    /// For the progress throttle (R8) and `last_overview_at`.
    pub(super) clock: Arc<dyn Clock>,
    /// Each session's machine. Never held across an `.await`. Lock it
    /// before `tasks` when both are needed.
    machines: Mutex<HashMap<SessionKey, Machine>>,
    /// The task of each session that has work, until it is done.
    tasks: Mutex<Tasks>,
    /// Orders opening gaps with the end of a gap-fill or a first sync, so a
    /// gap that opens meanwhile is never closed with it. The end of a first
    /// sync holds it across ingest's queue (spec M3-07c): nothing that
    /// ingest's task awaits may take it.
    pub(super) gaps: tokio::sync::Mutex<()>,
    /// What a test runs the next time a trigger comes.
    #[cfg(test)]
    race: Mutex<Option<Box<dyn FnOnce() + Send>>>,
    /// What the next first sync awaits after its last page, before its end
    /// is written, in tests.
    #[cfg(test)]
    pub(super) before_end: Mutex<Option<std::pin::Pin<Box<dyn Future<Output = ()> + Send>>>>,
    /// The most calls a gap-fill makes from one second, in tests: a test
    /// lowers it from [`CROWDED_CALLS`](super::gapfill::CROWDED_CALLS), so
    /// a stall takes few messages.
    #[cfg(test)]
    pub(super) crowded_calls: std::sync::atomic::AtomicU32,
}

/// The sessions' tasks.
#[derive(Default)]
struct Tasks {
    set: JoinSet<()>,
    /// The number of the last task started.
    last: u64,
    /// Whether the engine stopped: no task starts any more.
    stopped: bool,
}

/// What can start a session's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Trigger {
    /// The session went `WORKING`: a first sync if it has none.
    Working,
    /// Its server's sessions were resynced after a connect: a first sync if
    /// it has none, else a gap-fill.
    Resynced,
}

/// One session's machine.
#[derive(Debug, Default)]
pub(super) struct Machine {
    phase: SyncPhase,
    /// What the session's task does next.
    pub(super) next: Option<Trigger>,
    /// The task that works for the session, while one does: its number, and
    /// how to abort it.
    task: Option<(u64, AbortHandle)>,
    /// Whether a gap opened while a gap-fill ran: its cursor stays.
    pub(super) reopened: bool,
    /// Whether the session's last gap-fill in this run failed, but for a
    /// stall (spec M3-06c, R1): its gap is open, and the session isn't
    /// `Live` until a gap-fill fills it (spec M3-06b, R4). A first sync
    /// that stores the session's row clears it (spec M3-06c, R3).
    pub(super) gap_failed: bool,
    /// Where a gap-fill of the session last stalled, in this run (spec
    /// M3-06c, R1). The next gap-fill from that second goes on there, while
    /// the second is as it was. A gap-fill of every chat takes it as it
    /// starts. It keeps where it stalls instead, if it stalls again, and
    /// puts it back when asking for the stall's last page again, or storing
    /// it, fails, but not on a 404 or 501 to that page. Any other failure
    /// after it went on drops it. A gap-fill that fills its gap drops it,
    /// and so does a first sync; one that fails before it asks every chat,
    /// or fails chat by chat, leaves it.
    pub(super) stalled: Option<Stall>,
    /// The session's newest message time when a gap opened during its first
    /// sync: `Some(None)` when it had none yet.
    pub(super) gap_from: Option<Option<i64>>,
    /// When progress was last told, by the engine's clock.
    told: Option<SystemTime>,
}

/// Where a gap-fill of every chat stalled (spec M3-06c, R1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stall {
    /// The second it stalled on: the cursor its last calls asked from.
    pub(super) second: i64,
    /// The last page its last call read, which the next gap-fill from that
    /// second asks for again.
    pub(super) page: LastPage,
}

/// A page of every chat that had messages, read by a gap-fill (spec
/// M3-06c, R1).
#[derive(Clone, PartialEq, Eq)]
pub(super) struct LastPage {
    /// Its offset.
    pub(super) offset: u32,
    /// How many messages it had: it can be short, as a call goes on until a
    /// page is empty.
    pub(super) rows: usize,
    /// Its last message's id, as WAHA sent it. The id names a chat, so it
    /// can hold a phone number: `Debug` prints `***` for it.
    pub(super) last: String,
}

impl std::fmt::Debug for LastPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LastPage")
            .field("offset", &self.offset)
            .field("rows", &self.rows)
            .field("last", &format_args!("***"))
            .finish()
    }
}

/// What the store says about a session, for one step.
pub(super) struct Facts {
    status: SessionStatus,
    /// What the session's server runs, as the capability registry reads it.
    pub(super) server: ServerFacts,
    pub(super) engine: Engine,
    /// The session's `sync_state` row: `None` before its first sync.
    pub(super) state: Option<SyncState>,
    pub(super) unavailable: Option<Unavailable>,
    /// Whether the gap-fill pages every chat at once (NOWEB, GOWS).
    pub(super) all_messages: bool,
}

/// An overview row, as a gap-fill compares it with the store.
pub(super) struct Head {
    /// The chat id as the server sent it.
    pub(super) chat: ChatId,
    /// `lastMessage.timestamp`, in Unix seconds.
    pub(super) last_message_ts: Option<i64>,
    /// The time of the newest stored message of the chat; 0 without one.
    pub(super) cached_ts: i64,
}

impl SyncEngine {
    /// Starts the engine. It stores through `ingest` and `changes`, tells
    /// through `changes`, asks `caps` what a session can do and `remote` for
    /// what WAHA has, and times its progress by `clock`.
    pub(crate) fn start(
        changes: Changes,
        ingest: Ingest,
        caps: Arc<Caps>,
        remote: Arc<dyn Remote>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let shared = Shared {
            changes,
            ingest,
            caps,
            remote,
            clock,
            machines: Mutex::default(),
            tasks: Mutex::default(),
            gaps: tokio::sync::Mutex::new(()),
            #[cfg(test)]
            race: Mutex::default(),
            #[cfg(test)]
            before_end: Mutex::default(),
            #[cfg(test)]
            crowded_calls: super::gapfill::CROWDED_CALLS.into(),
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    /// Stops every session's work at once, and starts none from now on. A
    /// trigger that races it either starts its task first, which is aborted
    /// here, or finds the engine stopped (spec M3-06b, R4).
    pub(crate) fn stop(&self) {
        let mut tasks = self.shared.tasks();
        tasks.stopped = true;
        tasks.set.abort_all();
    }

    /// Stops the session's work and forgets its machine: the session or its
    /// server was removed (spec M3-06b, R4). It returns at once: the
    /// session's task is aborted, not waited for.
    pub(crate) fn forget(&self, session: &SessionKey) {
        let machine = self.shared.machines().remove(session);
        if let Some((_, task)) = machine.and_then(|machine| machine.task) {
            task.abort();
        }
    }

    /// A handle that doesn't keep the engine running.
    pub(crate) fn downgrade(&self) -> WeakSyncEngine {
        WeakSyncEngine(Arc::downgrade(&self.shared))
    }

    /// Whether the engine has a machine for the session.
    #[cfg(test)]
    pub(crate) fn has_machine(&self, session: &SessionKey) -> bool {
        self.shared.machines().contains_key(session)
    }

    /// How many tasks the engine holds, done or not.
    #[cfg(test)]
    pub(crate) fn task_count(&self) -> usize {
        self.shared.tasks().set.len()
    }

    /// Returns once every task it holds now has ended.
    #[cfg(test)]
    pub(crate) async fn settle(&self) {
        let mut set = std::mem::take(&mut self.shared.tasks().set);
        while set.join_next().await.is_some() {}
    }

    /// Makes the next first sync await `pause` after its last page, before
    /// its end is written.
    #[cfg(test)]
    pub(crate) fn pause_before_end(&self, pause: impl Future<Output = ()> + Send + 'static) {
        *self
            .shared
            .before_end
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Box::pin(pause));
    }

    /// Runs `race` once, the next time a trigger comes, before it is looked
    /// at.
    #[cfg(test)]
    pub(crate) fn on_next_start(&self, race: impl FnOnce() + Send + 'static) {
        *self
            .shared
            .race
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Box::new(race));
    }

    /// Stops it, and returns once nothing of it runs any more.
    #[cfg(test)]
    pub(crate) async fn shutdown(&self) {
        self.stop();
        let mut set = std::mem::take(&mut self.shared.tasks().set);
        set.shutdown().await;
    }

    /// What a server's socket sent, before what comes after it is stored.
    /// Every open or drop opens the gaps of the server's synced sessions; a
    /// session that went `WORKING` gets its first sync if it has none.
    pub(crate) async fn on_output(&self, server: ServerId, output: &WsOutput) {
        match output {
            WsOutput::Signal(
                WsSignal::Connected { .. }
                | WsSignal::Disconnected { .. }
                | WsSignal::Reconnected { .. },
            ) => self.shared.open_gaps(server).await,
            WsOutput::Event(envelope) => {
                if let Event::SessionStatus(body) = &envelope.payload
                    && body.status == SessionStatus::Working
                {
                    let session = SessionKey {
                        server,
                        name: envelope.session.clone(),
                    };
                    self.want(session, Trigger::Working);
                }
            }
        }
    }

    /// The server's sessions were resynced after a connect (spec M1-15): each
    /// `WORKING` one runs its first sync, or fills its gap.
    pub(crate) async fn on_resynced(&self, server: ServerId) {
        let listed = self
            .shared
            .changes
            .store
            .read(move |conn| sessions::list_by_server(conn, server))
            .await;
        match listed {
            Ok(rows) => {
                for row in rows {
                    if row.status == SessionStatus::Working {
                        self.want(row.key, Trigger::Resynced);
                    }
                }
            }
            Err(error) => tracing::warn!(%server, %error, "the sessions to sync were not read"),
        }
    }

    /// Hands each resync of `resynced` to [`SyncEngine::on_resynced`], until the
    /// servers are gone. A receiver that lagged behind takes every server.
    pub(crate) async fn listen(self, mut resynced: broadcast::Receiver<ServerId>) {
        loop {
            match resynced.recv().await {
                Ok(server) => self.on_resynced(server).await,
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let listed = self.shared.changes.store.read(servers::list).await;
                    match listed {
                        Ok(rows) => {
                            for row in rows {
                                self.on_resynced(row.id).await;
                            }
                        }
                        Err(error) => tracing::warn!(%error, "the servers were not read"),
                    }
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    }

    /// One page of the chat's history, newest first, of what comes before
    /// `before` by `(ts, ord, pk)`, or the newest page with `None` (R6): to
    /// page back, pass the oldest message of the last page. The store
    /// answers first. Only when it has fewer than `limit` messages, or its
    /// oldest one is in the page, WAHA is asked for older ones, which are
    /// stored, and the page is read again. `limit` is capped at 500, and so
    /// is the page (spec M3-06b, R2). One call asks WAHA at most
    /// [`MAX_FETCHES`] + [`MAX_CROWDED_FETCHES`] times, whatever `limit` is
    /// (spec M3-06c, R2). What WAHA sends is stored under what the store
    /// has of its second, so a page that ends inside a second the store
    /// lacks more of hides nothing from paging back (spec M3-06e, R1). A
    /// page can be empty short of the start, as when WAHA can't be reached:
    /// pass the same `before` again.
    ///
    /// [`MAX_FETCHES`]: super::history::MAX_FETCHES
    /// [`MAX_CROWDED_FETCHES`]: super::history::MAX_CROWDED_FETCHES
    ///
    /// # Errors
    ///
    /// [`SyncError`]: the session isn't stored, the database failed, or what
    /// came wasn't stored. A call to WAHA that fails is no error: the page
    /// has what the store has, and says so ([`HistoryPage::incomplete`]).
    pub(crate) async fn history_page(
        &self,
        chat: ChatRef,
        before: Option<MessageCursor>,
        limit: u32,
    ) -> Result<HistoryPage, SyncError> {
        self.shared.history_page(chat, before, limit).await
    }

    /// Brings the chat's newest messages: the newest page, then the next ones
    /// by offset until a page reaches the newest stored message (R7), each
    /// stored as it comes. Call it when the chat opens. A call asks for at
    /// most [`PAGES_PER_CALL`] pages (spec M3-06b, R1), and returns whether
    /// it stopped there before it reached the stored messages: the next call
    /// goes on from there. Where it goes on is in the store before a page
    /// past it is, so a call that is cancelled, or an app that quits, leaves
    /// no hole between the newest pages and the older stored messages.
    /// Until a call returns `false`, [`SyncEngine::history_page`] may page
    /// across that hole.
    ///
    /// # Errors
    ///
    /// [`SyncError`]. The pages before the error are stored, and the next
    /// call goes on after them. [`SyncError::UnknownSession`] when the
    /// session isn't stored, or the chat's row went meanwhile, as with its
    /// session: the call stops there.
    pub(crate) async fn refresh_head(&self, chat: ChatRef) -> Result<bool, SyncError> {
        self.shared.refresh_head(chat).await
    }

    /// Tells the UI how far paging back through `chat` got for a jump to a
    /// date (spec M3-08, R5): `done` messages so far, and `total` once it
    /// is over, when it is `done`. Like the progress of a phase (R8), at
    /// most every [`PROGRESS_EVERY`] by the engine's clock since `told`,
    /// but for the last event, which always goes. The event has the
    /// session's phase, which this doesn't change.
    pub(crate) async fn history_progress(
        &self,
        chat: &ChatRef,
        done: usize,
        total: usize,
        told: &mut Option<SystemTime>,
    ) {
        let now = self.shared.clock.now();
        let is_last = total > 0 && done >= total;
        // A clock that was set back counts as time enough.
        let is_due = told.is_none_or(|told| match now.duration_since(told) {
            Ok(since) => since >= PROGRESS_EVERY,
            Err(_) => true,
        });
        if !is_due && !is_last {
            return;
        }
        *told = Some(now);
        let phase = {
            let machines = self.shared.machines();
            machines
                .get(&chat.session)
                .map(|machine| machine.phase.clone())
                .unwrap_or_default()
        };
        let event = UiEvent::SyncProgress {
            session: chat.session.clone(),
            chat: Some(chat.chat_id.clone()),
            phase,
            done: u32::try_from(done).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
        };
        self.shared.changes.tell(event).await;
    }

    /// The session's phase now.
    #[cfg(test)]
    pub(crate) fn phase(&self, session: &SessionKey) -> SyncPhase {
        let machines = self.shared.machines();
        machines
            .get(session)
            .map(|machine| machine.phase.clone())
            .unwrap_or_default()
    }

    /// Asks the session's task for `trigger`, and starts the task if none
    /// runs.
    fn want(&self, session: SessionKey, trigger: Trigger) {
        let shared = &self.shared;
        #[cfg(test)]
        {
            let race = shared
                .race
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            if let Some(race) = race {
                race();
            }
        }
        let mut machines = shared.machines();
        // Under the lock `stop` takes, so a trigger that races it either
        // starts its task before, and `stop` aborts it, or starts none (spec
        // M3-06b, R4).
        let mut tasks = shared.tasks();
        if tasks.stopped {
            return;
        }
        let machine = machines.entry(session.clone()).or_default();
        machine.next = machine.next.max(Some(trigger));
        if machine.task.is_none() {
            tasks.last += 1;
            let id = tasks.last;
            let span =
                tracing::info_span!("sync", server = %session.server, session = %session.name);
            let task = work(Arc::clone(shared), session, id).instrument(span);
            // Forget the ones that are done.
            while tasks.set.try_join_next().is_some() {}
            machine.task = Some((id, tasks.set.spawn(task)));
        }
    }
}

/// A session's task, number `id`: it does what is asked of it, one thing
/// after the other, until nothing is, or the session is forgotten.
async fn work(shared: Arc<Shared>, session: SessionKey, id: u64) {
    let mut running = Running {
        shared: Arc::clone(&shared),
        session: session.clone(),
        id,
        done: false,
    };
    loop {
        let trigger = {
            let mut machines = shared.machines();
            // Forgotten (R4): the machine is gone, or another task's.
            let Some(machine) = machines
                .get_mut(&session)
                .filter(|machine| machine.is_worked_by(id))
            else {
                running.done = true;
                return;
            };
            match machine.next.take() {
                Some(trigger) => trigger,
                None => {
                    machine.task = None;
                    running.done = true;
                    return;
                }
            }
        };
        if let Err(error) = shared.step(&session, trigger).await {
            tracing::warn!(server = %session.server, %error, "a sync step failed");
        }
    }
}

impl Machine {
    /// Whether task number `id` works for the session.
    fn is_worked_by(&self, id: u64) -> bool {
        self.task.as_ref().is_some_and(|(task, _)| *task == id)
    }
}

/// Says that a session's task stopped when it is aborted or panics, so the
/// next trigger starts another.
struct Running {
    shared: Arc<Shared>,
    session: SessionKey,
    /// The task's number: a machine that another task works for since is
    /// left alone.
    id: u64,
    /// Whether it stopped on its own, and said so.
    done: bool,
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.done {
            return;
        }
        let mut machines = self.shared.machines();
        if let Some(machine) = machines.get_mut(&self.session)
            && machine.is_worked_by(self.id)
        {
            machine.task = None;
        }
    }
}

impl Shared {
    /// A poisoned lock is recovered: every change is a few field writes.
    pub(super) fn machines(&self) -> MutexGuard<'_, HashMap<SessionKey, Machine>> {
        self.machines.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tasks(&self) -> MutexGuard<'_, Tasks> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Does what `trigger` asks of the session, as the store has it now: a
    /// session that isn't `WORKING` is left alone, one that can't serve chats
    /// is `Unavailable`, one without a first sync gets it, and a resync of a
    /// synced one fills its gap.
    async fn step(&self, session: &SessionKey, trigger: Trigger) -> Result<(), SyncError> {
        let Some(facts) = self.facts(session).await? else {
            return Ok(());
        };
        if facts.status != SessionStatus::Working {
            return Ok(());
        }
        if let Some(reason) = facts.unavailable.clone() {
            self.enter(session, SyncPhase::Unavailable(reason)).await;
            return Ok(());
        }
        match (&facts.state, trigger) {
            (None, _) => {
                let synced = self.initial(session, &facts).await;
                if synced.is_err() {
                    self.enter(session, SyncPhase::Idle).await;
                }
                synced
            }
            (Some(_), Trigger::Resynced) => self.gap_fill(session, &facts).await,
            (Some(_), Trigger::Working) => {
                let (phase, gap_failed) = {
                    let machines = self.machines();
                    machines
                        .get(session)
                        .map_or_else(Default::default, |machine| {
                            (machine.phase.clone(), machine.gap_failed)
                        })
                };
                if matches!(phase, SyncPhase::Idle | SyncPhase::Unavailable(_)) {
                    // The gap of a gap-fill that failed waits for the next
                    // gap-fill: the session isn't up to date (spec M3-06b,
                    // R4). A gap that only a socket opened doesn't hold it
                    // (open question 3), nor does one whose gap-fill
                    // stalled: that gap-fill went `Live` (spec M3-06c, R1).
                    let next = if gap_failed {
                        SyncPhase::Idle
                    } else {
                        SyncPhase::Live
                    };
                    self.enter(session, next).await;
                }
                Ok(())
            }
        }
    }

    /// Opens a gap for each synced session of the server: its socket opened
    /// or dropped (R5). A session in a gap-fill keeps its gap open after it.
    /// A session in its first sync gets its gap once that is done, from the
    /// newest message stored now.
    async fn open_gaps(&self, server: ServerId) {
        let _gaps = self.gaps.lock().await;
        let initial: Vec<SessionKey> = self
            .machines()
            .iter()
            .filter(|(key, machine)| key.server == server && machine.phase == SyncPhase::Initial)
            .map(|(key, _)| key.clone())
            .collect();
        let opened = self.changes.write(move |conn| {
            sync_state::open_gaps(conn, server)?;
            let mut newest = Vec::new();
            for session in initial {
                let ts = chats::newest_ts(conn, &session)?;
                newest.push((session, ts));
            }
            Ok((newest, Vec::new()))
        });
        match opened.await {
            Ok(newest) => {
                let mut machines = self.machines();
                for (key, machine) in machines.iter_mut() {
                    if key.server == server && machine.phase == SyncPhase::GapFill {
                        machine.reopened = true;
                    }
                }
                for (session, ts) in newest {
                    if let Some(machine) = machines.get_mut(&session) {
                        machine.gap_from.get_or_insert(ts);
                    }
                }
            }
            Err(error) => tracing::warn!(%server, %error, "the gaps were not opened"),
        }
    }

    /// What the store says about the session. `None` when the session or its
    /// server isn't stored.
    pub(super) async fn facts(&self, session: &SessionKey) -> Result<Option<Facts>, StoreError> {
        let key = session.clone();
        let read = self.changes.store.read(move |conn| {
            let server = servers::get(conn, key.server)?;
            let row = sessions::get(conn, &key)?;
            let state = sync_state::get(conn, &key)?;
            Ok(server.zip(row).map(|(server, row)| (server, row, state)))
        });
        let facts = read.await?;
        Ok(facts.map(|(server, row, state)| judge(&self.caps, &server, &row, state)))
    }

    /// Enters `phase`, and tells the UI when that is a change (R8). A
    /// session that was forgotten meanwhile enters nothing (spec M3-06b, R4).
    pub(super) async fn enter(&self, session: &SessionKey, phase: SyncPhase) {
        let now = self.clock.now();
        let changed = {
            let mut machines = self.machines();
            let Some(machine) = machines.get_mut(session) else {
                return;
            };
            if machine.phase == phase {
                false
            } else {
                machine.phase = phase.clone();
                machine.told = Some(now);
                true
            }
        };
        if changed {
            let event = UiEvent::SyncProgress {
                session: session.clone(),
                chat: None,
                phase,
                done: 0,
                total: 0,
            };
            self.changes.tell(event).await;
        }
    }

    /// Tells the UI how far the phase got, unless it did less than
    /// [`PROGRESS_EVERY`] ago (R8). `total` is 0 while it isn't known. The
    /// last event of a phase, with `done == total`, always goes (spec
    /// M3-06b, R3).
    pub(super) async fn progress(&self, session: &SessionKey, done: usize, total: usize) {
        let now = self.clock.now();
        let is_last = total > 0 && done >= total;
        let phase = {
            let mut machines = self.machines();
            let Some(machine) = machines.get_mut(session) else {
                return;
            };
            // A clock that was set back counts as time enough.
            let is_due = machine
                .told
                .is_none_or(|told| match now.duration_since(told) {
                    Ok(since) => since >= PROGRESS_EVERY,
                    Err(_) => true,
                });
            if !is_due && !is_last {
                return;
            }
            machine.told = Some(now);
            machine.phase.clone()
        };
        let event = UiEvent::SyncProgress {
            session: session.clone(),
            chat: None,
            phase,
            done: u32::try_from(done).unwrap_or(u32::MAX),
            total: u32::try_from(total).unwrap_or(u32::MAX),
        };
        self.changes.tell(event).await;
    }

    /// Stores overview rows (R3): each chat with its name, and its picture
    /// and `lastMessage` as its `raw_json`. `lastMessage` is no message
    /// row: it is the chat's preview until a newer message is stored. A
    /// chat without a stored last message takes the preview's time as its
    /// `last_ts`, so the stored chat list keeps the overview's order.
    /// Returns each row as a gap-fill compares it, in the server's order.
    pub(super) async fn store_overview(
        &self,
        session: &SessionKey,
        rows: Vec<ChatSummary>,
    ) -> Result<Vec<Head>, StoreError> {
        let key = session.clone();
        self.changes
            .write(move |conn| store_overview(conn, &key, rows))
            .await
    }

    /// The server's own chat id as the store keeps it.
    pub(super) async fn canonical(&self, chat: &ChatRef) -> Result<ChatId, StoreError> {
        let chat = chat.clone();
        self.changes
            .store
            .read(move |conn| aliases::canonical(conn, &chat.session, &chat.chat_id))
            .await
    }
}

/// What the store says about a session, with what `caps` says of it.
fn judge(caps: &Caps, server: &Server, row: &Session, state: Option<SyncState>) -> Facts {
    let server_facts = ServerFacts::of(server);
    let config = row.config_json.as_deref();
    let session_facts = SessionFacts::from_config_json(config);
    let can = |action| caps.can(&server_facts, Some(&session_facts), action);
    let unavailable = messages_unreadable(caps, &server_facts, config);
    let all_messages = can(Action::GapFillAllMessages) == Capability::Yes;
    Facts {
        status: row.status.clone(),
        server: server_facts,
        engine: server.engine,
        state,
        unavailable,
        all_messages,
    }
}

/// Why a session can't read its chats and messages, if it can't (R9): its
/// config turns its store off ([`storage_off`]), or the capability registry
/// says no to the chats API. An answer that isn't a definite no can read.
///
/// The one rule for this: sync, media's new links (spec M3-12) and the
/// inbox's media state all ask it.
pub(crate) fn messages_unreadable(
    caps: &Caps,
    server: &ServerFacts,
    config_json: Option<&str>,
) -> Option<Unavailable> {
    let session = SessionFacts::from_config_json(config_json);
    storage_off(server.engine, config_json).or_else(|| {
        match caps.can(server, Some(&session), Action::ChatsApi) {
            Capability::No(reason) => Some(Unavailable::Capability(reason)),
            Capability::Yes | Capability::Unknown => None,
        }
    })
}

/// Whether the session's config turns its store off (R9): NOWEB without
/// `config.noweb.store.enabled` (anything but `true` is off, research engines
/// §8.1), GOWS with `config.gows.storage.chats` or `.messages` `false`
/// (missing or `null` is on, research engines §2.5).
fn storage_off(engine: Engine, config_json: Option<&str>) -> Option<Unavailable> {
    let config: Value = config_json
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null);
    let is = |pointer: &str, value: bool| config.pointer(pointer) == Some(&Value::Bool(value));
    match engine {
        Engine::Noweb if !is("/noweb/store/enabled", true) => Some(Unavailable::NowebStore),
        Engine::Gows if is("/gows/storage/chats", false) || is("/gows/storage/messages", false) => {
            Some(Unavailable::GowsStorage)
        }
        _ => None,
    }
}

/// See [`Shared::store_overview`]. A session that was deleted meanwhile
/// stores nothing (spec M2-03b).
fn store_overview(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    rows: Vec<ChatSummary>,
) -> Result<(Vec<Head>, Vec<UiEvent>), StoreError> {
    if sessions::is_deleted(conn, session)? {
        return Ok((Vec::new(), Vec::new()));
    }
    let mut heads = Vec::with_capacity(rows.len());
    let mut changed = Vec::new();
    for row in rows {
        let Ok(sent) = ChatId::parse(&row.id) else {
            tracing::debug!(server = %session.server, "an overview row without a chat id was left out");
            continue;
        };
        let chat_id = aliases::canonical(conn, session, &sent)?;
        let last_message_ts = row
            .last_message
            .as_ref()
            .and_then(|message| message.get("timestamp"))
            .and_then(seconds);
        let preview = ingest::sorted_json(json!({
            "picture": row.picture,
            "lastMessage": row.last_message,
        }));
        let (next, cached_ts) = match chats::get(conn, session, &chat_id)? {
            None => {
                let chat = Chat {
                    name: row.name,
                    // The preview's time, so the list keeps the overview's
                    // order. No message is the last one yet.
                    last_ts: last_message_ts.unwrap_or(0),
                    raw_json: Some(preview),
                    ..ingest::new_chat(session, chat_id.clone())
                };
                (Some(chat), 0)
            }
            Some(stored) => {
                // A chat with a last message keeps its time: the message
                // that is stored next moves it. One without takes the
                // preview's, and never goes back (`merge_into` does the
                // same): the first message stored at or after it becomes
                // the last one.
                let (last_ts, cached_ts) = if stored.chat.last_msg_pk.is_some() {
                    (stored.chat.last_ts, stored.chat.last_ts)
                } else {
                    let last_ts = last_message_ts
                        .map_or(stored.chat.last_ts, |ts| ts.max(stored.chat.last_ts));
                    (last_ts, 0)
                };
                let chat = Chat {
                    name: row.name.or_else(|| stored.chat.name.clone()),
                    last_ts,
                    raw_json: Some(preview),
                    ..stored.chat.clone()
                };
                ((chat != stored.chat).then_some(chat), cached_ts)
            }
        };
        if let Some(chat) = next {
            chats::upsert(conn, &chat)?;
            changed.push(chat_id);
        }
        heads.push(Head {
            chat: sent,
            last_message_ts,
            cached_ts,
        });
    }
    let mut stored = BTreeMap::new();
    for chat_id in changed {
        if let Some(row) = chats::get(conn, session, &chat_id)? {
            stored.insert(row.pk, row);
        }
    }
    let events = if stored.is_empty() {
        Vec::new()
    } else {
        let chats = stored.into_values().collect();
        vec![UiEvent::ChatsUpsert { chats }]
    };
    Ok((heads, events))
}

/// A message time in Unix seconds, also when it comes as a fraction.
fn seconds(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| value.as_f64().map(|seconds| seconds.floor() as i64))
}

/// The time now, in Unix seconds.
pub(super) fn unix_s(clock: &dyn Clock) -> i64 {
    unix_ms(clock.now()) / 1000
}
