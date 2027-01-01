//! The presence policy, "Keep phone notifications" (spec M3-19; Plan §4.9
//! `presence`, §14).
//!
//! Every request that reaches WhatsApp shows the account online for 90 s,
//! and while it is online, WhatsApp sends the user's phone no notifications
//! (research receiving §5.3 and gotcha 19; sending §8: "send offline after
//! all presence you send"). So:
//!
//! - Once the window has been blurred, or has had no input, for [`IDLE`],
//!   whichever comes first, the app is not in use, and each WORKING session
//!   is told `offline`, once (R2). So the minute counts from the last focus,
//!   or input while focused: a blur doesn't start it again, it only makes
//!   later input count for nothing.
//! - While the app is not in use, a request for a session that reaches
//!   WhatsApp is followed by `offline` for that session, and a session that
//!   turns WORKING gets one too (R3). `waha-api` marks those requests, and
//!   each server's client tells the policy through its [`WhatsAppTap`]: the
//!   callers know nothing of presence.
//! - When the window is used again, each WORKING session is told `online`,
//!   but only with [`ONLINE_ON_FOCUS`] on (R4).
//!
//! Nothing runs on a timer. While the app is in use, one deadline waits for
//! the minute to end; while it isn't, none (R5). The policy's own calls go
//! through a client without the tap, so they never set it off again. A call
//! that fails with a network or server error is tried once more after
//! [`RETRY_AFTER`], then logged (R6). Any other failure is only logged: a
//! 4xx or a 501 would get the same answer again, and WhatsApp's 463 and 475
//! are never retried automatically, whatever status WAHA gives them.
//!
//! Only a WORKING session is ever told (R2): a request heard for a session
//! that isn't WORKING is followed by nothing, and a session that stopped
//! while its call waited for the retry isn't called again.
//!
//! [`KEEP_PHONE_NOTIFICATIONS`] and [`ONLINE_ON_FOCUS`] are read from the
//! store each time the policy decides, so a change counts at once.
//!
//! NOWEB sessions also need `markOnline: false` in their config. The session
//! presets set that (#50), not this.

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde_json::Value;
use switchloft_store::Store;
use switchloft_store::repo::{servers, sessions, settings};
use tokio::sync::{Notify, watch};
use tokio::task::JoinSet;
use tokio::time::Instant;
use tracing::Instrument;
use waha_api::{ApiError, Presence, WahaClient, WhatsAppTap};
use waha_types::{ServerId, SessionKey, SessionStatus};

use crate::events::{UiEvent, Watcher};
use crate::servers::WeakServers;

/// How long after the last focus, or input while focused, the app is not in
/// use any more, blurred or not (R2).
pub(crate) const IDLE: Duration = Duration::from_secs(60);

/// How long a failed presence call waits for its one retry (R6).
pub(crate) const RETRY_AFTER: Duration = Duration::from_secs(5);

/// The setting that keeps the phone notifying: a JSON bool, `true` when it
/// was never stored (R2).
pub(crate) const KEEP_PHONE_NOTIFICATIONS: &str = "privacy.keep_phone_notifications";

/// The setting that shows the account online while the window is used: a
/// JSON bool, `false` when it was never stored (R4).
pub(crate) const ONLINE_ON_FOCUS: &str = "privacy.online_on_focus";

/// What the window has done, as the policy sees it. The read receipts read
/// its focus too (spec M3-18): [`Window::is_focused`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Window {
    /// Whether it has the keyboard focus.
    focused: bool,
    /// The last focus, or input while focused: what puts the app in use.
    used: Instant,
    /// How many of those there were. The app is back in use once there is
    /// one more than when it went idle: two of them can come at one instant.
    uses: u64,
}

impl Window {
    /// Whether the window has the keyboard focus, as the app last said.
    pub(crate) fn is_focused(&self) -> bool {
        self.focused
    }

    /// A focused window, used at `now`: the app has just started. Until the
    /// app says otherwise, the minute counts from here.
    fn new(now: Instant) -> Self {
        Self {
            focused: true,
            used: now,
            uses: 0,
        }
    }

    /// The window is used at `now`.
    fn use_at(&mut self, now: Instant) {
        self.used = now;
        self.uses += 1;
    }

    /// The window got or lost the focus at `now`. A focus starts the minute
    /// again; a blur doesn't move it (R2).
    fn focus(&mut self, focused: bool, now: Instant) {
        self.focused = focused;
        if focused {
            self.use_at(now);
        }
    }

    /// Input at `now`. It counts only while the window is focused: a blurred
    /// window is not in use, whatever the pointer does over it (R2). Returns
    /// whether it counted.
    fn input(&mut self, now: Instant) -> bool {
        if self.focused {
            self.use_at(now);
        }
        self.focused
    }

    /// When the app stops being in use, unless a focus or input comes first.
    fn idle_at(&self) -> Instant {
        self.used + IDLE
    }
}

/// What the policy hears: from the app, from the store's events and from
/// the clients' taps.
pub(crate) struct Signals {
    window: watch::Sender<Window>,
    heard: Mutex<Heard>,
    /// Wakes the policy when `heard` has something new.
    notify: Notify,
    /// How many decisions and calls are going on, for tests, which wait
    /// until there are none.
    busy: AtomicUsize,
}

/// What came from the store's events and the taps since the policy last
/// looked.
#[derive(Default)]
struct Heard {
    /// The sessions whose requests reached WhatsApp (R3).
    reached: HashSet<SessionKey>,
    /// How the sessions came to WORKING and left it.
    turns: Turns,
    /// Whether each session was WORKING as the events last said, so only a
    /// change wakes the policy. WAHA says WORKING again whenever a
    /// restriction changes.
    known: HashMap<SessionKey, bool>,
}

/// How sessions turned WORKING and left it since the policy last looked.
/// Every change counts, not only the last status: a session that fails and
/// works again in between turned WORKING again, and gets its offline (R3).
#[derive(Default)]
struct Turns {
    /// The sessions that left WORKING, at least once.
    left: HashSet<SessionKey>,
    /// The sessions whose last change was to WORKING.
    turned: HashSet<SessionKey>,
}

impl Signals {
    /// The signals of a policy that hasn't started: the window counts as
    /// focused and used now.
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            window: watch::Sender::new(Window::new(Instant::now())),
            heard: Mutex::default(),
            notify: Notify::new(),
            busy: AtomicUsize::new(0),
        })
    }

    /// The window, now and after each change: the one copy of its focus,
    /// which the read receipts read too (spec M3-18).
    pub(crate) fn window(&self) -> watch::Receiver<Window> {
        self.window.subscribe()
    }

    /// A poisoned lock is recovered: nothing panics while it is held.
    fn heard(&self) -> MutexGuard<'_, Heard> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn focus(&self, focused: bool) {
        let now = Instant::now();
        self.window.send_modify(|window| window.focus(focused, now));
    }

    fn input(&self) {
        let now = Instant::now();
        self.window.send_if_modified(|window| window.input(now));
    }

    /// A request for `session` reached WhatsApp.
    fn reached(&self, session: SessionKey) {
        self.heard().reached.insert(session);
        self.notify.notify_one();
    }

    /// The store says whether `session` is WORKING.
    fn status(&self, session: &SessionKey, is_working: bool) {
        let mut heard = self.heard();
        if heard.known.insert(session.clone(), is_working) == Some(is_working) {
            return;
        }
        let turns = &mut heard.turns;
        if is_working {
            turns.turned.insert(session.clone());
        } else {
            turns.turned.remove(session);
            turns.left.insert(session.clone());
        }
        drop(heard);
        self.notify.notify_one();
    }

    /// `session` is gone. One of the same name later is another session.
    fn removed(&self, session: &SessionKey) {
        self.status(session, false);
        self.heard().known.remove(session);
    }

    /// Hears the store's events, for [`Changes`](crate::events::Changes):
    /// which sessions are WORKING.
    pub(crate) fn watcher(self: &Arc<Self>) -> Watcher {
        let signals = Arc::clone(self);
        Arc::new(move |event| match event {
            UiEvent::SessionStatus {
                session, status, ..
            } => signals.status(session, *status == SessionStatus::Working),
            UiEvent::SessionUpsert { session } => {
                signals.status(&session.key, session.status == SessionStatus::Working);
            }
            UiEvent::SessionRemoved { session } => signals.removed(session),
            _ => {}
        })
    }

    /// The tap for the clients of `server`.
    pub(crate) fn tap(self: &Arc<Self>, server: ServerId) -> WhatsAppTap {
        let signals = Arc::clone(self);
        WhatsAppTap::new(move |name, _| {
            signals.reached(SessionKey {
                server,
                name: name.to_owned(),
            });
        })
    }

    /// Takes what was heard: the sessions whose requests reached WhatsApp,
    /// and how sessions turned WORKING and left it.
    fn take(&self) -> (HashSet<SessionKey>, Turns) {
        let mut heard = self.heard();
        let reached = std::mem::take(&mut heard.reached);
        (reached, std::mem::take(&mut heard.turns))
    }
}

/// Counts as busy while it lives.
struct Busy(Arc<Signals>);

impl Busy {
    fn new(signals: &Arc<Signals>) -> Self {
        signals.busy.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(signals))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The running policy. When it is dropped, it stops, and so do its calls.
pub(crate) struct PresencePolicy {
    signals: Arc<Signals>,
    _task: JoinSet<()>,
}

impl PresencePolicy {
    /// Starts the policy. The store's events and the clients' taps must tell
    /// `signals` ([`Signals::watcher`], [`Signals::tap`]). It reads the
    /// settings and the sessions from `store`, and sends through the clients
    /// of `servers`.
    pub(crate) fn start(signals: Arc<Signals>, store: Store, servers: WeakServers) -> Self {
        let task = Task {
            window: signals.window.subscribe(),
            signals: Arc::clone(&signals),
            store,
            servers,
            sends: JoinSet::new(),
            mode: Mode::InUse,
        };
        let mut tasks = JoinSet::new();
        // It runs for as long as the app: no caller's span.
        tasks.spawn(
            task.run()
                .instrument(tracing::debug_span!(parent: None, "presence")),
        );
        Self {
            signals,
            _task: tasks,
        }
    }

    /// The window got or lost the focus (R1).
    pub(crate) fn focus(&self, focused: bool) {
        self.signals.focus(focused);
    }

    /// The user typed, clicked or scrolled (R1).
    pub(crate) fn input(&self) {
        self.signals.input();
    }

    /// Whether it is deciding something, or a call of its own is on its way.
    #[cfg(test)]
    pub(crate) fn is_busy(&self) -> bool {
        self.signals.busy.load(Ordering::SeqCst) > 0
    }
}

/// Whether the app is in use.
enum Mode {
    /// The minute runs.
    InUse,
    /// Not in use since the window's use number `since`.
    Idle {
        since: u64,
        /// The sessions known to be WORKING. One that turns WORKING gets its
        /// offline (R3).
        working: HashSet<SessionKey>,
    },
}

/// What the policy tells a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shown {
    Online,
    Offline,
}

impl Shown {
    fn presence(self) -> Presence {
        match self {
            Self::Online => Presence::Online,
            Self::Offline => Presence::Offline,
        }
    }
}

/// The policy's task.
struct Task {
    signals: Arc<Signals>,
    window: watch::Receiver<Window>,
    store: Store,
    servers: WeakServers,
    /// The calls on their way, each with its retry.
    sends: JoinSet<()>,
    mode: Mode,
}

impl Task {
    async fn run(mut self) {
        let mut is_heard = false;
        loop {
            let busy = Busy::new(&self.signals);
            if is_heard {
                self.on_heard().await;
            }
            self.catch_up().await;
            drop(busy);
            is_heard = false;
            let idle_at = match self.mode {
                Mode::InUse => Some(self.window.borrow().idle_at()),
                Mode::Idle { .. } => None,
            };
            tokio::select! {
                () = sleep_until(idle_at) => {}
                changed = self.window.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                () = self.signals.notify.notified() => is_heard = true,
                Some(_) = self.sends.join_next() => {}
            }
        }
    }

    /// Goes idle once the minute is over, and back in use after a focus or
    /// input, by the window as it is now.
    async fn catch_up(&mut self) {
        loop {
            let window = *self.window.borrow_and_update();
            match &self.mode {
                Mode::InUse if Instant::now() >= window.idle_at() => {
                    self.go_idle(window.uses).await;
                }
                Mode::Idle { since, .. } if window.uses > *since => self.come_back().await,
                Mode::InUse | Mode::Idle { .. } => return,
            }
        }
    }

    /// The minute is over: offline for each WORKING session, once (R2).
    /// `since` is the window's use number then.
    async fn go_idle(&mut self, since: u64) {
        // What came while the app was in use is no newer than the store.
        let _ = self.signals.take();
        self.sends.abort_all();
        let working = self.working().await;
        let is_kept = self.setting(KEEP_PHONE_NOTIFICATIONS, true).await;
        tracing::debug!(sessions = working.len(), is_kept, "the app is not in use");
        if is_kept {
            for session in &working {
                self.set(session.clone(), Shown::Offline);
            }
        }
        self.mode = Mode::Idle { since, working };
    }

    /// The window is used again: online for each WORKING session, if the
    /// user wants that (R4).
    async fn come_back(&mut self) {
        let _ = self.signals.take();
        // An offline that waits for its retry has no point any more.
        self.sends.abort_all();
        self.mode = Mode::InUse;
        let is_online = self.setting(ONLINE_ON_FOCUS, false).await;
        tracing::debug!(is_online, "the app is in use again");
        if is_online {
            for session in self.working().await {
                self.set(session, Shown::Online);
            }
        }
    }

    /// While the app is not in use: offline after a request that reached
    /// WhatsApp, and for a session that turned WORKING (R3). In use, what
    /// was heard doesn't matter.
    async fn on_heard(&mut self) {
        let (reached, turns) = self.signals.take();
        let Mode::Idle { working, .. } = &mut self.mode else {
            return;
        };
        let mut offline = reached;
        // Left first, then turned: one that left and came back is WORKING
        // anew.
        for session in &turns.left {
            working.remove(session);
        }
        for session in turns.turned {
            if working.insert(session.clone()) {
                offline.insert(session);
            }
        }
        // Only a WORKING session is told (R2). The tap hears a request
        // whatever its answer: also one for a session that isn't WORKING,
        // or that stopped since, as `turns` says.
        offline.retain(|session| working.contains(session));
        if offline.is_empty() || !self.setting(KEEP_PHONE_NOTIFICATIONS, true).await {
            return;
        }
        for session in offline {
            self.set(session, Shown::Offline);
        }
    }

    /// Tells the session, in a task of its own.
    fn set(&mut self, session: SessionKey, shown: Shown) {
        let busy = Busy::new(&self.signals);
        let send = send(
            busy,
            self.store.clone(),
            self.servers.clone(),
            session,
            shown,
        );
        self.sends.spawn(send.in_current_span());
    }

    /// The WORKING sessions as the store has them now: the sessions module
    /// keeps them up to date. None when the store can't be read.
    async fn working(&self) -> HashSet<SessionKey> {
        let read = self.store.read(|conn| {
            let mut working = HashSet::new();
            for server in servers::list(conn)? {
                for session in sessions::list_by_server(conn, server.id)? {
                    if session.status == SessionStatus::Working {
                        working.insert(session.key);
                    }
                }
            }
            Ok(working)
        });
        read.await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the sessions were not read");
            HashSet::new()
        })
    }

    /// A privacy setting as it is stored now: `default` when it was never
    /// stored, or isn't a bool.
    async fn setting(&self, key: &'static str, default: bool) -> bool {
        match self.store.read(move |conn| settings::get(conn, key)).await {
            Ok(Some(Value::Bool(value))) => value,
            Ok(_) => default,
            Err(error) => {
                tracing::warn!(%error, key, "a privacy setting was not read");
                default
            }
        }
    }
}

/// Tells one session `shown`, and once more after [`RETRY_AFTER`] if that
/// fails in a way that can pass by then (R6), unless the store says by then
/// that the session isn't WORKING (R2). The client has no tap: the policy's
/// own calls must never set it off again (R5). It is busy while it decides
/// or a request is on its way, not while it waits for the retry.
async fn send(busy: Busy, store: Store, servers: WeakServers, session: SessionKey, shown: Shown) {
    let server = session.server;
    let Some(client) = client(&servers, server).await else {
        tracing::debug!(%server, "the server has no connection to tell the presence through");
        return;
    };
    let presence = shown.presence();
    let Err(error) = client.set_presence(&session.name, &presence).await else {
        return;
    };
    if !is_worth_a_retry(&error) {
        tracing::warn!(%server, ?shown, %error, "the presence was not set");
        return;
    }
    tracing::debug!(
        %server,
        ?shown,
        %error,
        "the presence was not set, it is tried again in {} s",
        RETRY_AFTER.as_secs()
    );
    let signals = Arc::clone(&busy.0);
    drop(busy);
    tokio::time::sleep(RETRY_AFTER).await;
    let _busy = Busy::new(&signals);
    if !is_working(&store, &session).await {
        tracing::debug!(%server, ?shown, "the session is not WORKING any more: no retry");
        return;
    }
    if let Err(error) = client.set_presence(&session.name, &presence).await {
        tracing::warn!(%server, ?shown, %error, "the presence was not set");
    }
}

/// Whether a call that failed with `error` may go well [`RETRY_AFTER`]
/// later (R6): a network error or timeout, or a server error (5xx). A client
/// error (4xx) would get the same answer, and WhatsApp's reach-out timelock
/// (463) and message capping (475) are never retried automatically, whatever
/// their status (CLAUDE.md, WAHA pitfalls). Nor is a 501: the server doesn't
/// do this.
fn is_worth_a_retry(error: &ApiError) -> bool {
    matches!(error, ApiError::Network { .. } | ApiError::Server { .. })
}

/// Whether the store has `session`, WORKING, now. Not when the store can't
/// be read, like [`Task::working`].
async fn is_working(store: &Store, session: &SessionKey) -> bool {
    let key = session.clone();
    match store.read(move |conn| sessions::get(conn, &key)).await {
        Ok(found) => found.is_some_and(|session| session.status == SessionStatus::Working),
        Err(error) => {
            tracing::warn!(server = %session.server, %error, "the session was not read");
            false
        }
    }
}

/// The server's client, without the tap.
async fn client(servers: &WeakServers, server: ServerId) -> Option<WahaClient> {
    let servers = servers.upgrade()?;
    let client = servers.client(server).await?;
    Some(client.without_tap())
}

/// Waits until `deadline`, or forever without one.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
