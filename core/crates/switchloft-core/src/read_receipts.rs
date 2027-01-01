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
//!   trailing edge). A chat has a timer only while a read waits; nothing
//!   polls. `mark_on_phone` goes at once.
//! - **A read that waited** goes only if, when its turn comes, the setting is
//!   on, the session is WORKING, and the chat still shows in a visible
//!   window that has the keyboard focus ([`Screen`]; R2, R3):
//!   `messages/read` marks read whatever came meanwhile, and the user may
//!   not have seen it. One that doesn't go starts no gap. One dropped
//!   because its chat was out of view is owed: the core sends it once the
//!   chat is back in view ([`ReadReceipts::view_changed`]), with no new
//!   message and no new `mark` (lead decision, review 3), still only with
//!   the setting on and as R7 allows. A `mark` that comes while the one that
//!   waited looks at the store joins it; when that one is owed, the view is
//!   looked at once more at once.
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
//!   and the counts stay at 0: the next `mark` tries again, in its turn.
//!   `mark_on_phone` returns its error.
//! - **Quitting.** A read that still waits for its turn, or is owed, when the
//!   app quits is lost; one already on its way ends with its request, by the
//!   REST client's own timeout at the latest.
//!
//! The clock is tokio's: tests pause it.
//!
//! **Privacy:** chat ids hold phone numbers. None is logged.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use switchloft_store::repo::{aliases, servers, sessions, settings};
use switchloft_store::{Store, StoreError};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio::time::Instant;
use tracing::Instrument;
use waha_api::ApiError;
use waha_types::{ChatId, SessionStatus};

use crate::app::WindowState;
use crate::caps::{
    Action, Capability, Caps, Learned, ServerFacts, SessionFacts, SettingsLearnedStore,
};
use crate::events::ChatRef;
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
    /// The reads that wait, and the looks at the view, go with it.
    fn drop(&mut self) {
        let state = self.shared.state();
        for waiting in state.waiting.values() {
            waiting.task.abort();
        }
        for look in &state.looks {
            look.abort();
        }
    }
}

struct Shared {
    store: Store,
    caps: Arc<Caps>,
    remote: Arc<dyn Remote>,
    screen: Screen,
    state: Mutex<State>,
    /// How many reads that waited for their turn are on their way, and how
    /// many looks at the view, for tests.
    #[cfg(test)]
    running: AtomicUsize,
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
    /// The looks at the view that may still run ([`ReadReceipts::view_changed`]).
    looks: Vec<AbortHandle>,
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
                };
                self.chats.insert(chat.clone(), turn);
                Asked::Now
            }
            Some(turn) if turn.waits => Asked::Joined,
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
        };
        self.chats.insert(chat.clone(), turn);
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
            #[cfg(test)]
            running: AtomicUsize::new(0),
        };
        Self {
            shared: Arc::new(shared),
        }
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

    /// The window changed: what it shows, or whether it shows or has the
    /// focus. When a chat is owed a read, a look at the view sends it if
    /// that chat is in view now. Nothing runs while none is owed.
    pub(crate) fn view_changed(&self) {
        let mut state = self.shared.state();
        if !state.owed.is_empty() {
            self.shared.look(&mut state);
        }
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
    /// A poisoned lock is recovered: every change is a few map writes.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// See [`ReadReceipts::mark`].
    async fn mark(self: &Arc<Self>, chat: ChatRef) -> Result<(), StoreError> {
        let Some(target) = self.target(chat, Reader::App).await? else {
            return Ok(());
        };
        let now = {
            let mut state = self.state();
            let key = target.chat.clone();
            // It goes now, or its read waits for its turn: owed no more.
            state.owed.remove(&key);
            match state.turns.ask(&key, Instant::now()) {
                Asked::Now => true,
                Asked::At(at) => {
                    let wait = Arc::clone(self).wait_and_send(key.clone(), at);
                    let task = tokio::spawn(wait.in_current_span()).abort_handle();
                    let waiting = Waiting {
                        #[cfg(test)]
                        at,
                        task,
                    };
                    state.waiting.insert(key, waiting);
                    false
                }
                Asked::Joined => false,
            }
        };
        if now {
            self.send_logged(&target).await;
        }
        Ok(())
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
        let target = {
            let mut state = self.state();
            match looked {
                Ok(Some((target, true))) => {
                    state.turns.went(&chat, Instant::now());
                    Ok(target)
                }
                Ok(Some((_, false))) => {
                    state.turns.dropped(&chat);
                    state.owed.insert(chat);
                    Err(None)
                }
                Ok(None) => {
                    state.turns.dropped(&chat);
                    return;
                }
                Err(error) => {
                    state.turns.dropped(&chat);
                    Err(Some(error))
                }
            }
        };
        match target {
            Ok(target) => self.send_logged(&target).await,
            // A mark may have joined it while it looked, with the chat back
            // in view by now.
            Err(None) => self.look(&mut self.state()),
            Err(Some(error)) => {
                tracing::warn!(%server, %error, "the read receipts were not sent");
            }
        }
    }

    /// Starts a look at the view: [`Shared::send_owed`], in a task of its
    /// own, which `state` keeps until the app quits or it is done.
    fn look(self: &Arc<Self>, state: &mut State) {
        #[cfg(test)]
        let running = Running::start(self);
        let shared = Arc::clone(self);
        let look = async move {
            #[cfg(test)]
            let _running = running;
            shared.send_owed().await;
        };
        state.looks.retain(|look| !look.is_finished());
        let task = tokio::spawn(look.in_current_span());
        state.looks.push(task.abort_handle());
    }

    /// Sends the read owed to the chat in view now, if it is owed one.
    async fn send_owed(self: &Arc<Self>) {
        let Some(shown) = self.screen.chat_in_view() else {
            return;
        };
        let server = shown.session.server;
        let canonical = self
            .store
            .read(move |conn| {
                let chat_id = aliases::canonical(conn, &shown.session, &shown.chat_id)?;
                Ok(ChatRef {
                    session: shown.session,
                    chat_id,
                })
            })
            .await;
        let chat = match canonical {
            Ok(chat) => chat,
            Err(error) => {
                tracing::warn!(%server, %error, "the read receipts were not sent");
                return;
            }
        };
        if !self.state().owed.remove(&chat) {
            return;
        }
        if let Err(error) = self.mark(chat).await {
            tracing::warn!(%server, %error, "the read receipts were not sent");
        }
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

    /// [`Shared::send`], with a failure logged (R6).
    async fn send_logged(&self, target: &Target) {
        let session = &target.chat.session;
        let sent = self
            .send(target)
            .instrument(tracing::debug_span!("read", server = %session.server))
            .await;
        if let Err(error) = sent {
            tracing::warn!(server = %session.server, %error, "the read receipts were not sent");
        }
    }

    /// Tells WAHA that the chat was read (R5): `messages/read`, or `sendSeen`
    /// where the server can't.
    async fn send(&self, target: &Target) -> Result<(), RemoteError> {
        let Target {
            chat: ChatRef { session, chat_id },
            server,
            facts,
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

/// Whether the app's reads go to WAHA, by the stored setting (R1): yes when
/// it isn't set. Anything but `true` keeps them back.
fn sends_receipts(setting: Option<&Value>) -> bool {
    setting.is_none_or(|value| *value == Value::Bool(true))
}
