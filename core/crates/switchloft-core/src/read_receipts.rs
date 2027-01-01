//! Read receipts (spec M3-18; Plan §4.3, §5.3 Privacy).
//!
//! Marking a chat read resets its counts at once, whatever is decided here
//! ([`crate::unread::reset`], through the inbox's `mark_read`). What is
//! decided here is whether, when and how WAHA hears of it, which turns the
//! sender's ticks blue:
//!
//! - **Whether** (R1, R4, R7). Never for a session that isn't WORKING, nor
//!   for status updates (`status@broadcast`) or a channel (`@newsletter`).
//!   [`ReadReceipts::mark`], which the app calls as the user reads a chat,
//!   goes only with the user's [`SEND_READ_RECEIPTS`] setting on; the user's
//!   own "Mark as read on phone", [`ReadReceipts::mark_on_phone`], goes
//!   whatever the setting says.
//! - **When** (R3). A read can show the account online for 90 s and silence
//!   the user's phone meanwhile (research receiving, gotcha 19), so `mark`
//!   reads a chat at most once in [`GAP`]: the first read at once, and what
//!   is asked in the [`GAP`] after it as one read when the gap ends (the
//!   trailing edge). A `mark` in the gap asks nothing while the read that
//!   went covers it: that read is on its way or succeeded, and no message
//!   from the other side was stored for the chat since it went, whatever the
//!   message's time (reviews 4 and 5). A read that fails covers nothing. A
//!   chat has a timer only while a read waits; nothing polls.
//!   `mark_on_phone` goes at once.
//! - **A read that waited** goes only if, when its turn comes, the setting is
//!   on, the session is WORKING, and the chat still shows in a visible
//!   window that has the keyboard focus ([`Screen`]; R2, R3):
//!   `messages/read` marks read whatever came meanwhile, and the user may
//!   not have seen it. One that doesn't go starts no gap. One dropped
//!   because its chat was out of view is owed: the core sends it once the
//!   chat is back in view, with no new message and no new `mark` (lead
//!   decision, review 3), still only with the setting on, as R7 allows, and
//!   only if the chat still shows just before it goes. One task watches the
//!   window for them, and runs only while a read is owed (review 4: the
//!   app's window calls are synchronous, off the runtime, so they spawn
//!   nothing). It looks at the view at once when a read becomes owed, so a
//!   chat back in view while the read that waited looked at the store gets
//!   it. A look that finds the chat out of view after all, or fails, looks
//!   again at the next change of the window. An owed read is matched by the
//!   id the store keeps its chat under at the look, so an alias learned
//!   meanwhile doesn't strand it. Owed reads are forgotten when the setting
//!   goes off and when their session is removed.
//! - **How** (R5). `POST /api/{session}/chats/{chat}/messages/read`. Where
//!   the capability registry says that the server can't
//!   ([`Action::ReadMessages`]), `POST /api/sendSeen` with the session and
//!   chat instead. A 501 from `messages/read` does the same, and the
//!   registry learns it at once, so later reads go straight to `sendSeen`.
//!   A 404 does the same for that read. The registry learns from it only
//!   where the server's version isn't known, and once `sendSeen` answered,
//!   which shows that the session is there: then the 404 was the route's
//!   (research apps §8.2). On a server whose version is known, the route is
//!   there from 2025.4.2 (older ones never ask it), so the 404 was the
//!   chat's; an unknown engine or a session's config doesn't change that,
//!   and a failure the session's config may explain must not be learned for
//!   the whole server (lead decision, 2027-01-01).
//! - **Failures** (R6). A read of `mark` that fails is logged, without an id,
//!   and the counts stay at 0. It covers nothing: the next `mark` tries
//!   again, at once or when the gap ends. `mark_on_phone` returns its error.
//! - **Quitting.** A read that still waits for its turn, or is owed, when the
//!   app quits is lost, and nothing starts or goes after that; one already on
//!   its way ends with its request, by the REST client's own timeout at the
//!   latest.
//!
//! The clock is tokio's: tests pause it.
//!
//! **Privacy:** chat ids hold phone numbers. None is logged.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::Duration;

use serde_json::Value;
use switchloft_store::repo::{aliases, servers, sessions, settings};
use switchloft_store::{Store, StoreError};
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;
use tokio::time::Instant;
use tracing::Instrument;
use waha_api::ApiError;
use waha_types::{ChatId, SessionKey, SessionStatus};

use crate::app::WindowState;
use crate::caps::{
    Action, Capability, Caps, Learned, ServerFacts, SessionFacts, SettingsLearnedStore,
};
use crate::events::{ChatRef, UiEvent, Watcher};
use crate::inbox::SEND_READ_RECEIPTS;
use crate::presence::Window;
use crate::sync::remote::{Remote, RemoteError};

/// The least time between two reads of a chat that [`ReadReceipts::mark`]
/// sends (R3).
pub(crate) const GAP: Duration = Duration::from_secs(5);

/// What the user can see (R2, R3): the window, as the app last said, and
/// whether it has the keyboard focus, from the presence policy's window
/// (#82's signal, its one copy). A read that waited for its turn goes only
/// for the chat in view.
pub(crate) struct Screen {
    window: watch::Receiver<WindowState>,
    focus: watch::Receiver<Window>,
}

impl Screen {
    /// What `window` and `focus` say.
    pub(crate) fn new(
        window: watch::Receiver<WindowState>,
        focus: watch::Receiver<Window>,
    ) -> Self {
        Self { window, focus }
    }

    /// The chat whose thread shows in a visible window that has the focus,
    /// by the id the app gave.
    fn chat_in_view(&self) -> Option<ChatRef> {
        if !self.focus.borrow().is_focused() {
            return None;
        }
        let window = self.window.borrow();
        window
            .visible
            .then(|| window.focused_chat.clone())
            .flatten()
    }
}

/// Sends read receipts for the chats the user reads. See the module docs.
pub(crate) struct ReadReceipts {
    shared: Arc<Shared>,
}

impl Drop for ReadReceipts {
    /// The reads that wait, and the watch for owed ones, go with it, and
    /// nothing starts or goes after it.
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.closed = true;
        for waiting in state.waiting.values() {
            waiting.task.abort();
        }
        if let Some(watcher) = state.watcher.take() {
            watcher.abort();
        }
    }
}

/// [`ReadReceipts`], for what outlives it: see [`forget_removed`].
#[derive(Clone)]
pub(crate) struct WeakReadReceipts(Weak<Shared>);

/// What the read receipts hear from the store's events: each session the UI
/// hears was removed forgets its owed reads (review 4), and each message
/// from the other side stored for a chat ends what the chat's last read
/// covered (review 5). It only changes maps: it may run on any thread.
pub(crate) fn watcher(receipts: Arc<OnceLock<WeakReadReceipts>>) -> Watcher {
    Arc::new(move |event| {
        let shared = || receipts.get().and_then(|weak| weak.0.upgrade());
        match event {
            UiEvent::SessionRemoved { session } => {
                if let Some(shared) = shared() {
                    shared.forget_session(session);
                }
            }
            UiEvent::MessagesUpsert { messages } => {
                let incoming = messages.iter().filter(|row| !row.message.id.from_me());
                let mut incoming = incoming.peekable();
                if incoming.peek().is_none() {
                    return;
                }
                if let Some(shared) = shared() {
                    let mut state = shared.state();
                    for row in incoming {
                        let chat = ChatRef {
                            session: row.message.session.clone(),
                            chat_id: row.message.chat_id.clone(),
                        };
                        state.turns.stored(&chat);
                    }
                }
            }
            _ => {}
        }
    })
}

struct Shared {
    store: Store,
    caps: Arc<Caps>,
    remote: Arc<dyn Remote>,
    screen: Screen,
    state: Mutex<State>,
    /// Wakes the watch for owed reads when one more is owed.
    owed_added: Notify,
    /// How many reads that waited for their turn are on their way, and how
    /// many looks at the view, for tests.
    #[cfg(test)]
    running: AtomicUsize,
    /// How many calls to WAHA started, for tests.
    #[cfg(test)]
    sent: AtomicUsize,
    /// What the next read that waited waits for after it looked at the store
    /// and the view, before it decides: a test's race.
    #[cfg(test)]
    hold: Mutex<Option<(tokio::sync::oneshot::Sender<()>, Arc<Notify>)>>,
    /// What the look at an owed read waits for, one after the other: before
    /// it checks that the chat still shows, then after: a test's race.
    #[cfg(test)]
    look_holds: Mutex<std::collections::VecDeque<(tokio::sync::oneshot::Sender<()>, Arc<Notify>)>>,
}

#[derive(Default)]
struct State {
    turns: Turns,
    /// Each chat whose read waits for its turn.
    waiting: HashMap<ChatRef, Waiting>,
    /// The chats whose read that waited was dropped because they were out of
    /// view, by the ids the store keeps them under: each gets its read once
    /// it is back in view.
    owed: HashSet<ChatRef>,
    /// The watch for owed reads, while one runs: at most one.
    watcher: Option<AbortHandle>,
    /// Set when [`ReadReceipts`] is dropped: nothing starts or goes after it.
    closed: bool,
}

/// A read that waits for its turn.
struct Waiting {
    /// When it goes, for tests.
    #[cfg(test)]
    at: Instant,
    task: AbortHandle,
}

/// Whose read may go when (R3): the reads of [`ReadReceipts::mark`], by
/// chat, at most one in [`GAP`].
#[derive(Debug, Default)]
struct Turns {
    /// Each chat read less than [`GAP`] ago, or whose read waits.
    chats: HashMap<ChatRef, Turn>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Turn {
    /// When the next read may go: [`GAP`] after the last one went.
    next: Instant,
    /// Whether a read waits for `next`.
    waits: bool,
    /// Whether the last read that went covers the chat: it is on its way or
    /// succeeded, and no message from the other side was stored since.
    covered: bool,
}

/// What a read asked for at some time does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asked {
    /// It goes now.
    Now,
    /// It waits, and goes then, with every read asked meanwhile.
    At(Instant),
    /// A read waits already: it goes with that one.
    Joined,
    /// The last read that went covers it: nothing goes.
    Covered,
}

impl Turns {
    /// A read of `chat` is asked for at `now`.
    fn ask(&mut self, chat: &ChatRef, now: Instant) -> Asked {
        // A chat read at least a gap ago is like one never read.
        self.chats.retain(|_, turn| turn.waits || turn.next > now);
        match self.chats.get_mut(chat) {
            None => {
                let turn = Turn {
                    next: now + GAP,
                    waits: false,
                    covered: true,
                };
                self.chats.insert(chat.clone(), turn);
                Asked::Now
            }
            Some(turn) if turn.waits => Asked::Joined,
            Some(turn) if turn.covered => Asked::Covered,
            Some(turn) => {
                turn.waits = true;
                Asked::At(turn.next)
            }
        }
    }

    /// The read of `chat` that waited didn't go: the chat's next read goes
    /// at once.
    fn dropped(&mut self, chat: &ChatRef) {
        self.chats.remove(chat);
    }

    /// The read of `chat` that waited goes at `now`.
    fn went(&mut self, chat: &ChatRef, now: Instant) {
        let turn = Turn {
            next: now + GAP,
            waits: false,
            covered: true,
        };
        self.chats.insert(chat.clone(), turn);
    }

    /// The read of `chat` that went failed: it covers nothing (R6).
    fn failed(&mut self, chat: &ChatRef) {
        if let Some(turn) = self.chats.get_mut(chat) {
            turn.covered = false;
        }
    }

    /// A message from the other side was stored for `chat`: the last read
    /// doesn't cover it.
    fn stored(&mut self, chat: &ChatRef) {
        if let Some(turn) = self.chats.get_mut(chat) {
            turn.covered = false;
        }
    }
}

/// What a read goes with: the chat as the store keeps it, and what the
/// capability registry needs.
struct Target {
    chat: ChatRef,
    server: ServerFacts,
    facts: SessionFacts,
}

/// Which read it is: the app's, as the user reads, or the user's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reader {
    /// [`ReadReceipts::mark`]: only with the setting on.
    App,
    /// [`ReadReceipts::mark_on_phone`]: whatever the setting says.
    User,
}

/// What a look at the read owed to the chat in view found.
enum Owed {
    /// It goes.
    Go(Target),
    /// It is still owed: the chat isn't in view after all, or the look
    /// failed.
    Later,
    /// None is owed to the chat, or it may not go and is forgotten.
    Nothing,
}

/// What a read that waited does once it looked at the store and the view.
enum Verdict {
    /// It goes.
    Go(Target),
    /// It is owed: the chat was out of view.
    Owed,
    /// It doesn't go, and that is all.
    Not,
}

impl ReadReceipts {
    /// Reads the setting and the session from `store`, asks `caps` which call
    /// the server takes and teaches it, calls WAHA through `remote`, and
    /// asks `screen` whether a read that waited is still wanted.
    pub(crate) fn new(
        store: Store,
        caps: Arc<Caps>,
        remote: Arc<dyn Remote>,
        screen: Screen,
    ) -> Self {
        let shared = Shared {
            store,
            caps,
            remote,
            screen,
            state: Mutex::default(),
            owed_added: Notify::new(),
            #[cfg(test)]
            running: AtomicUsize::new(0),
            #[cfg(test)]
            sent: AtomicUsize::new(0),
            #[cfg(test)]
            hold: Mutex::default(),
            #[cfg(test)]
            look_holds: Mutex::default(),
        };
        Self {
            shared: Arc::new(shared),
        }
    }

    /// For what must not keep it alive: [`forget_removed`].
    pub(crate) fn downgrade(&self) -> WeakReadReceipts {
        WeakReadReceipts(Arc::downgrade(&self.shared))
    }

    /// The user read `chat` (R2, R3): with the setting on, a WORKING session
    /// and a chat that isn't a status or a channel, WAHA hears of it now, or
    /// when the chat's turn comes, if the chat is in view then. A read that
    /// goes now is done when this returns; one that fails is logged (R6).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store can't be read: nothing went.
    pub(crate) async fn mark(&self, chat: ChatRef) -> Result<(), StoreError> {
        self.shared.mark(chat).await
    }

    /// The user's setting went off (R1): the owed reads are forgotten.
    pub(crate) fn setting_off(&self) {
        self.shared.state().owed.clear();
    }

    /// The user's "Mark as read on phone" (R4): WAHA hears that `chat` was
    /// read now, whatever the setting says. Returns whether a read went:
    /// `false` when the session isn't WORKING, the chat is a status or a
    /// channel (R7), or the session or its server isn't stored.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the store can't be read, or [`RemoteError`]
    /// when WAHA failed, in [`ReadError`].
    pub(crate) async fn mark_on_phone(&self, chat: ChatRef) -> Result<bool, ReadError> {
        let Some(target) = self.shared.target(chat, Reader::User).await? else {
            return Ok(false);
        };
        self.shared.send(&target).await?;
        Ok(true)
    }

    /// Whether every read whose turn came is done: none still waits for a
    /// turn that passed, and none that waited is on its way, nor a look at
    /// the view.
    #[cfg(test)]
    pub(crate) fn is_idle(&self) -> bool {
        let state = self.shared.state();
        let now = Instant::now();
        self.shared.running.load(Ordering::SeqCst) == 0
            && state.waiting.values().all(|waiting| waiting.at > now)
    }

    /// How many reads are owed.
    #[cfg(test)]
    pub(crate) fn owed(&self) -> usize {
        self.shared.state().owed.len()
    }

    /// Whether the watch for owed reads runs.
    #[cfg(test)]
    pub(crate) fn is_watching(&self) -> bool {
        self.shared.state().watcher.is_some()
    }

    /// How many calls to WAHA started, and how many reads and looks are on
    /// their way, read after the app is gone.
    #[cfg(test)]
    pub(crate) fn counts(&self) -> impl Fn() -> (usize, usize) + use<> {
        let shared = Arc::clone(&self.shared);
        move || {
            (
                shared.sent.load(Ordering::SeqCst),
                shared.running.load(Ordering::SeqCst),
            )
        }
    }

    /// Makes the next read that waited wait after it looked at the store and
    /// the view, before it decides. The first receiver ends once it waits;
    /// notify the second to let it go on.
    #[cfg(test)]
    pub(crate) fn hold(&self) -> (tokio::sync::oneshot::Receiver<()>, Arc<Notify>) {
        let (reached, held) = tokio::sync::oneshot::channel();
        let release = Arc::new(Notify::new());
        *lock(&self.shared.hold) = Some((reached, Arc::clone(&release)));
        (held, release)
    }

    /// Makes the next look at an owed read wait: the first call's hold
    /// before it checks that the chat still shows, the second's after.
    #[cfg(test)]
    pub(crate) fn hold_look(&self) -> (tokio::sync::oneshot::Receiver<()>, Arc<Notify>) {
        let (reached, held) = tokio::sync::oneshot::channel();
        let release = Arc::new(Notify::new());
        lock(&self.shared.look_holds).push_back((reached, Arc::clone(&release)));
        (held, release)
    }
}

/// A poisoned lock is recovered: every change is a few map writes.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why [`ReadReceipts::mark_on_phone`] failed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadError {
    /// The store can't be read: nothing went.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// WAHA failed.
    #[error(transparent)]
    Remote(#[from] RemoteError),
}

/// Counts a read that waited while it is on its way, or a look at the
/// view, also when it is aborted, for tests. Made while the state is
/// locked, so a read is always either waiting or counted.
#[cfg(test)]
struct Running(Arc<Shared>);

#[cfg(test)]
impl Running {
    fn start(shared: &Arc<Shared>) -> Self {
        shared.running.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(shared))
    }
}

#[cfg(test)]
impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// See [`ReadReceipts::mark`].
    async fn mark(self: &Arc<Self>, chat: ChatRef) -> Result<(), StoreError> {
        let Some(target) = self.target(chat, Reader::App).await? else {
            return Ok(());
        };
        if let Some(target) = self.take_turn(target) {
            self.send_turn(&target).await;
        }
        Ok(())
    }

    /// Asks for `target`'s turn: returns it when its read goes now, or starts
    /// its wait. The chat is owed nothing any more either way: its read
    /// goes, waits, or was covered. Call it on the runtime.
    fn take_turn(self: &Arc<Self>, target: Target) -> Option<Target> {
        let mut state = self.state();
        self.take_turn_locked(&mut state, target)
    }

    /// [`Shared::take_turn`], with the state locked.
    fn take_turn_locked(self: &Arc<Self>, state: &mut State, target: Target) -> Option<Target> {
        if state.closed {
            return None;
        }
        let key = target.chat.clone();
        state.owed.remove(&key);
        match state.turns.ask(&key, Instant::now()) {
            Asked::Now => Some(target),
            Asked::At(at) => {
                let wait = Arc::clone(self).wait_and_send(key.clone(), at);
                let task = tokio::spawn(wait.instrument(detached())).abort_handle();
                let waiting = Waiting {
                    #[cfg(test)]
                    at,
                    task,
                };
                state.waiting.insert(key, waiting);
                None
            }
            Asked::Joined | Asked::Covered => None,
        }
    }

    /// Waits for `chat`'s turn at `at`, then sends its read, if it may go
    /// then: the setting and R7 as for any read, and the chat in view. One
    /// dropped because the chat is out of view is owed. The turn counts only
    /// if the read goes.
    async fn wait_and_send(self: Arc<Self>, chat: ChatRef, at: Instant) {
        tokio::time::sleep_until(at).await;
        #[cfg(test)]
        let _running;
        {
            let mut state = self.state();
            state.waiting.remove(&chat);
            if state.closed {
                return;
            }
            #[cfg(test)]
            {
                _running = Running::start(&self);
            }
        }
        let server = chat.session.server;
        let looked = match self.target(chat.clone(), Reader::App).await {
            Ok(Some(target)) => self
                .shows(&target.chat)
                .await
                .map(|shows| Some((target, shows))),
            Ok(None) => Ok(None),
            Err(error) => Err(error),
        };
        #[cfg(test)]
        self.held().await;
        let verdict = {
            let mut state = self.state();
            if state.closed {
                return;
            }
            match looked {
                Ok(Some((target, true))) if target.chat == chat => {
                    state.turns.went(&chat, Instant::now());
                    Verdict::Go(target)
                }
                Ok(Some((target, true))) => {
                    // An alias learned in the gap filed the LID it waited
                    // for under the phone chat: the read is that chat's now,
                    // and takes that chat's turn, whose gap a read of it
                    // that went or waits may hold (review 6).
                    state.turns.dropped(&chat);
                    match self.take_turn_locked(&mut state, target) {
                        Some(target) => Verdict::Go(target),
                        None => Verdict::Not,
                    }
                }
                Ok(Some((target, false))) => {
                    state.turns.dropped(&chat);
                    // By the id the store keeps it under now. Its read goes
                    // by that chat's turn once it is back in view.
                    state.owed.insert(target.chat);
                    self.watch_owed(&mut state);
                    Verdict::Owed
                }
                Ok(None) => {
                    state.turns.dropped(&chat);
                    Verdict::Not
                }
                Err(error) => {
                    state.turns.dropped(&chat);
                    tracing::warn!(%server, %error, "the read receipts were not sent");
                    Verdict::Not
                }
            }
        };
        if let Verdict::Go(target) = verdict {
            self.send_turn(&target).await;
        }
    }

    /// Waits for what a test set with [`ReadReceipts::hold`], if anything.
    #[cfg(test)]
    async fn held(&self) {
        let hold = lock(&self.hold).take();
        if let Some((reached, release)) = hold {
            let _ = reached.send(());
            release.notified().await;
        }
    }

    /// One more read is owed: starts the watch for owed reads, which looks
    /// at the view at once, or wakes the one that runs to look again. Call
    /// it on the runtime, with the state locked.
    fn watch_owed(self: &Arc<Self>, state: &mut State) {
        if state
            .watcher
            .as_ref()
            .is_some_and(|watcher| !watcher.is_finished())
        {
            self.owed_added.notify_one();
            return;
        }
        let watch = Arc::clone(self).watch();
        state.watcher = Some(tokio::spawn(watch.instrument(detached())).abort_handle());
    }

    /// The watch for owed reads: looks at the view at once, then after each
    /// change of the window, and whenever one more read is owed, and sends
    /// the read owed to the chat in view. It ends once none is owed.
    async fn watch(self: Arc<Self>) {
        let mut window = self.screen.window.clone();
        let mut focus = self.screen.focus.clone();
        window.mark_unchanged();
        focus.mark_unchanged();
        let mut looked_at = None;
        let mut look = true;
        loop {
            let in_view = self.screen.chat_in_view();
            // The window also changes with the user's input: look only when
            // what is in view changed, or one more read is owed.
            if look || in_view != looked_at {
                looked_at.clone_from(&in_view);
                if matches!(self.send_owed(in_view).await, Owed::Later) {
                    // Look again at the next change, whatever is in view.
                    looked_at = None;
                }
            }
            {
                let mut state = self.state();
                if state.owed.is_empty() || state.closed {
                    state.watcher = None;
                    return;
                }
            }
            let woke = tokio::select! {
                changed = window.changed() => changed.map(|()| false),
                changed = focus.changed() => changed.map(|()| false),
                () = self.owed_added.notified() => Ok(true),
            };
            match woke {
                Ok(owed_added) => look = owed_added,
                // The app is gone.
                Err(_) => {
                    self.state().watcher = None;
                    return;
                }
            }
        }
    }

    /// Sends the read owed to `shown`, the chat in view, if it is owed one,
    /// the setting and R7 allow it, and the chat still shows just before it
    /// goes. Returns what it found; a read that went is [`Owed::Nothing`]
    /// (its target is dropped).
    async fn send_owed(self: &Arc<Self>, shown: Option<ChatRef>) -> Owed {
        #[cfg(test)]
        let _running = Running::start(self);
        let Some(shown) = shown else {
            return Owed::Nothing;
        };
        match self.owed_target(shown).await {
            Owed::Go(target) => {
                if let Some(target) = self.take_turn(target) {
                    self.send_turn(&target).await;
                }
                Owed::Nothing
            }
            other => other,
        }
    }

    /// What a look at the read owed to `shown` finds. The session's owed
    /// chats are looked up by the ids the store keeps them under now, as is
    /// `shown`: an alias learned since a read was owed doesn't strand it. One
    /// the setting or R7 stops is forgotten.
    async fn owed_target(&self, shown: ChatRef) -> Owed {
        let server = shown.session.server;
        let session = shown.session.clone();
        let keys: Vec<ChatId> = self
            .state()
            .owed
            .iter()
            .filter(|chat| chat.session == session)
            .map(|chat| chat.chat_id.clone())
            .collect();
        if keys.is_empty() {
            return Owed::Nothing;
        }
        let looked = self
            .store
            .read(move |conn| {
                let canonical = aliases::canonical(conn, &shown.session, &shown.chat_id)?;
                let mut owed = None;
                for key in keys {
                    if aliases::canonical(conn, &shown.session, &key)? == canonical {
                        owed = Some(key);
                        break;
                    }
                }
                Ok(owed.map(|key| (key, canonical)))
            })
            .await;
        let (key, canonical) = match looked {
            Ok(Some(found)) => found,
            Ok(None) => return Owed::Nothing,
            Err(error) => {
                tracing::warn!(%server, %error, "the read receipts were not sent");
                return Owed::Later;
            }
        };
        let chat = ChatRef {
            session,
            chat_id: canonical,
        };
        {
            let mut state = self.state();
            let old = ChatRef {
                session: chat.session.clone(),
                chat_id: key,
            };
            if !state.owed.remove(&old) {
                return Owed::Nothing;
            }
            state.owed.insert(chat.clone());
        }
        let target = match self.target(chat.clone(), Reader::App).await {
            Ok(Some(target)) => target,
            Ok(None) => {
                self.state().owed.remove(&chat);
                return Owed::Nothing;
            }
            Err(error) => {
                tracing::warn!(%server, %error, "the read receipts were not sent");
                return Owed::Later;
            }
        };
        #[cfg(test)]
        self.look_held().await;
        let shows = self.shows(&target.chat).await;
        #[cfg(test)]
        self.look_held().await;
        match shows {
            Ok(true) => Owed::Go(target),
            Ok(false) => Owed::Later,
            Err(error) => {
                tracing::warn!(%server, %error, "the read receipts were not sent");
                Owed::Later
            }
        }
    }

    /// Waits for the next of what a test set with
    /// [`ReadReceipts::hold_look`], if anything.
    #[cfg(test)]
    async fn look_held(&self) {
        let hold = lock(&self.look_holds).pop_front();
        if let Some((reached, release)) = hold {
            let _ = reached.send(());
            release.notified().await;
        }
    }

    /// Forgets the owed reads of `session`, which was removed.
    fn forget_session(&self, session: &SessionKey) {
        self.state().owed.retain(|chat| chat.session != *session);
    }

    /// Whether `chat`, by the id the store keeps it under, shows in a visible
    /// window that has the focus: by the ids as the store keeps them, as the
    /// unread counts tell what is in view.
    async fn shows(&self, chat: &ChatRef) -> Result<bool, StoreError> {
        let Some(shown) = self.screen.chat_in_view() else {
            return Ok(false);
        };
        if shown.session != chat.session {
            return Ok(false);
        }
        let chat = chat.clone();
        self.store
            .read(move |conn| {
                Ok(aliases::canonical(conn, &shown.session, &shown.chat_id)? == chat.chat_id)
            })
            .await
    }

    /// What a read of `chat` goes with, or `None` when none may go (R7;
    /// R1 for the app's).
    async fn target(&self, chat: ChatRef, reader: Reader) -> Result<Option<Target>, StoreError> {
        if chat.chat_id == ChatId::Status || matches!(chat.chat_id, ChatId::Newsletter(_)) {
            return Ok(None);
        }
        self.store
            .read(move |conn| {
                let ChatRef { session, chat_id } = chat;
                if reader == Reader::App
                    && !sends_receipts(settings::get(conn, SEND_READ_RECEIPTS)?.as_ref())
                {
                    return Ok(None);
                }
                let Some(row) = sessions::get(conn, &session)? else {
                    return Ok(None);
                };
                if row.status != SessionStatus::Working {
                    return Ok(None);
                }
                let Some(server) = servers::get(conn, session.server)? else {
                    return Ok(None);
                };
                let chat_id = aliases::canonical(conn, &session, &chat_id)?;
                Ok(Some(Target {
                    chat: ChatRef { session, chat_id },
                    server: ServerFacts::of(&server),
                    facts: SessionFacts::from_config_json(row.config_json.as_deref()),
                }))
            })
            .await
    }

    /// Sends the read whose turn it is. One that fails is logged (R6), and
    /// covers nothing: the chat's next `mark` tries again.
    async fn send_turn(&self, target: &Target) {
        let session = &target.chat.session;
        let sent = self
            .send(target)
            .instrument(tracing::debug_span!("read", server = %session.server))
            .await;
        if let Err(error) = sent {
            tracing::warn!(server = %session.server, %error, "the read receipts were not sent");
            self.state().turns.failed(&target.chat);
        }
    }

    /// Tells WAHA that the chat was read (R5): `messages/read`, or `sendSeen`
    /// where the server can't.
    async fn send(&self, target: &Target) -> Result<(), RemoteError> {
        #[cfg(test)]
        self.sent.fetch_add(1, Ordering::SeqCst);
        let Target {
            chat: ChatRef { session, chat_id },
            server,
            facts,
            ..
        } = target;
        let can = self.caps.can(server, Some(facts), Action::ReadMessages);
        if !matches!(can, Capability::No(_)) {
            match self.remote.read_chat(session, chat_id).await {
                Ok(()) => return Ok(()),
                Err(RemoteError::Api(ApiError::Unsupported { .. })) => {
                    tracing::debug!(server = %session.server, "no messages/read: sendSeen");
                    self.learn_unsupported(server).await;
                }
                Err(RemoteError::Api(ApiError::NotFound { .. })) => {
                    tracing::debug!(server = %session.server, "messages/read not found: sendSeen");
                    self.remote.send_seen(session, chat_id).await?;
                    // On a server whose version is known, the route is there
                    // (older ones never ask it): the 404 was the chat's.
                    // Where the version isn't known, the session is there
                    // (it answered), so the 404 was the route's.
                    if server.version.is_none() && can == Capability::Unknown {
                        self.learn_unsupported(server).await;
                    }
                    return Ok(());
                }
                Err(error) => return Err(error),
            }
        }
        self.remote.send_seen(session, chat_id).await
    }

    /// Records that `server` has no `messages/read` (R5). A save that fails
    /// still holds for this run.
    async fn learn_unsupported(&self, server: &ServerFacts) {
        let learned = SettingsLearnedStore::new(self.store.clone());
        let saved = self
            .caps
            .learn(&learned, server, Action::ReadMessages, Learned::Unsupported)
            .await;
        if let Err(error) = saved {
            tracing::warn!(server = %server.id, %error, "that the server has no messages/read was not saved");
        }
    }
}

/// The span of a task of its own: not the span of the call that started it
/// (as the presence policy's).
fn detached() -> tracing::Span {
    tracing::debug_span!(parent: None, "read receipts")
}

/// Whether the app's reads go to WAHA, by the stored setting (R1): yes when
/// it isn't set. Anything but `true` keeps them back.
fn sends_receipts(setting: Option<&Value>) -> bool {
    setting.is_none_or(|value| *value == Value::Bool(true))
}
