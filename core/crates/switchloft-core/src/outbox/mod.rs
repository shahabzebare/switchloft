//! The outbox: optimistic sends (spec M4-01; Plan §4.9 `outbox`, §6.5).
//!
//! A send ([`App::send`](crate::app::App::send)) stores the send and its
//! message at once, in one write:
//! an `outbox` row (`QUEUED`) and a `messages` row with the send's
//! [`TempId`], `from_me`, ack `PENDING` and `source = 'api'`. The UI hears
//! [`UiEvent::MessagesUpsert`] before anything goes over the network (R1).
//! The message's id is the app's own, `true_{chat}_sl-out-{temp id}`, until
//! WAHA names it.
//!
//! **One worker per session** (`worker`) sends the queued rows, in queue
//! order per chat, while the session is `WORKING` and its server's socket is
//! open (R9). It waits on a wake-up: a send, a retry, a session that becomes
//! `WORKING`, a server whose sessions were resynced after a connect. Timers
//! run only while a send waits for its next try or is in doubt, and for a
//! few pauses after a database error (Plan §2, principle 7). A worker lives
//! while its session has sends to do, also while the session's row is gone
//! (review 4, M-B). For a text, while the capability registry says yes to
//! [`Action::PregeneratedMessageId`](crate::caps::Action), it first asks
//! WAHA for an id and keeps it for every later try (R2). WAHA's answer
//! names the message, raises its ack to `SERVER` and marks the send `SENT`
//! (R3). What a failed try means is in `state` (R5 to R8, R12).
//!
//! **A try that may have reached WhatsApp** (a timeout, a connection that
//! broke after the request, a server error) never goes again blindly:
//! `sendText` isn't idempotent (review 2, H1). The send stays `SENDING`,
//! and waits a minute (the grace) for its echo. With a pre-generated id, on
//! a server that can look a message up by it (GOWS, NOWEB with its store),
//! it is then looked up, and goes again only when WAHA doesn't have it; a
//! lookup that fails is tried again for two more minutes at most (review 3,
//! M-1, M-2). When nothing settled it by its deadline, it fails as "may have
//! been sent", also while the socket is down, and the user decides. A send
//! the last run left on its way starts its doubt only once its session can
//! send (R11; review 5, M-2).
//!
//! **Reconciliation** (`reconcile`, R4): ingest hands each of the account's
//! own messages from the API to `adopt` before it stores it. The send's
//! message takes the echo's id in place, so it keeps its row id and is
//! never there twice, whether the echo comes before WAHA's answer or after.
//!
//! **The user** can retry a failed send and cancel one that waits or failed
//! (R10). A start of the app checks the sends that were on their way (R11).
//!
//! **Secrets and privacy.** The API key stays in `waha-api`. `last_error`
//! holds the kind of error, its status and its trace id, never a body or a
//! key (R12). Message text is never logged.

mod reconcile;
mod remote;
mod state;
#[cfg(test)]
mod tests;
mod worker;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
#[cfg(test)]
use std::time::Duration;

use serde_json::{Value, json};
use switchloft_store::repo::messages::{self, Message, MessagePk};
use switchloft_store::repo::outbox::{self, OutboxEntry};
use switchloft_store::repo::{aliases, chats, sessions};
use switchloft_store::{StoreError, WriteConn, search};
use tokio::sync::{Notify, broadcast, watch};
use tokio::task::AbortHandle;
use tracing::Instrument;
use waha_api::Mention;
use waha_types::{Ack, ChatId, MessageId, ServerId, SessionKey, SessionStatus};
use waha_ws::{Event, WsOutput};

pub(crate) use reconcile::{adopt, echoed};
pub(crate) use remote::{ServersTransport, Transport};

use crate::caps::Caps;
use crate::events::{Changes, ChatRef, UiEvent};
use crate::sleep::{Clock, unix_ms};
use crate::sync::kinds::MessageKind;

/// What `last_error` says of a send that may have gone out (R11; review 2,
/// H1), for the tests of the running app.
#[cfg(test)]
pub(crate) use state::MAY_HAVE_BEEN_SENT;

/// Where a send is, as the outbox stores it.
pub use switchloft_store::repo::outbox::OutboxState;
/// An optimistic send's own id.
pub use waha_types::TempId;

/// What to send (spec M4-01, design notes). #92 adds media.
///
/// **Privacy:** it holds the message text. Never log its `Debug` output at
/// `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutgoingDraft {
    /// A text.
    Text {
        /// The text.
        body: String,
        /// The message it answers: one of the same session.
        reply_to: Option<MessageId>,
        /// Whom it mentions: `all`, or a user's `@c.us` or `@lid` id. The
        /// text must hold `@<number>` for each user too (research sending
        /// §5.1).
        mentions: Vec<String>,
        /// Whether WAHA adds a link preview.
        link_preview: bool,
    },
}

/// Which of WhatsApp's restrictions refused a send (R7; research sending
/// §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Restriction {
    /// The reach-out timelock: error 463.
    ReachoutTimelock,
    /// Message capping: error 475.
    MessageCapping,
}

/// Why the outbox did nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum OutboxError {
    /// The session isn't stored.
    #[error("no such session")]
    UnknownSession,
    /// There is no send with this temp id.
    #[error("no such send")]
    UnknownSend,
    /// The send can't do that now: only a failed one can be retried, and
    /// only a queued or failed one cancelled, or one the last run left on
    /// its way while it waits for its session to be able to send.
    #[error("the send can't do that now: it is {}", state_name(*.0))]
    WrongState(OutboxState),
    /// A mention is neither `all` nor a user's id.
    #[error("a mention is not `all` or a user's id")]
    InvalidMention,
    /// The text is empty, or only blanks.
    #[error("there is no text to send")]
    EmptyText,
    /// The chat is a status or a channel, which a text send can't go to
    /// (status updates and channel posts have endpoints of their own), or
    /// its id can't name a message.
    #[error("the chat can't be sent to")]
    UnusableChat,
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A state's name, for an error's text.
fn state_name(state: OutboxState) -> &'static str {
    match state {
        OutboxState::Queued => "queued",
        OutboxState::Sending => "being sent",
        OutboxState::Sent => "sent",
        OutboxState::Failed => "failed",
    }
}

/// The outbox. Clones share it. Once the last one is dropped, every
/// session's worker stops.
#[derive(Clone)]
pub(crate) struct Outbox {
    shared: Arc<Shared>,
}

pub(crate) struct Shared {
    changes: Changes,
    caps: Arc<Caps>,
    transport: Arc<dyn Transport>,
    clock: Arc<dyn Clock>,
    workers: Mutex<HashMap<SessionKey, Handle>>,
    /// The sends with a pre-generated id that the last run left on their
    /// way, by session, until their session can send (R11; review 5, M-2).
    recovered: Mutex<HashMap<SessionKey, HashSet<TempId>>>,
    /// Set by [`Outbox::stop`]: no worker starts after it.
    stopped: AtomicBool,
    /// The pause before a send goes again, in tests: `None` is
    /// [`state::backoff`].
    #[cfg(test)]
    backoff: Mutex<Option<Duration>>,
    /// How long a send in doubt waits for its echo, in tests: `None` is
    /// [`state::GRACE`].
    #[cfg(test)]
    grace: Mutex<Option<Duration>>,
    /// Holds a worker that read its session gone, before it asks to end, in
    /// tests: told when it holds, and let go.
    #[cfg(test)]
    gone_hold: Mutex<
        Option<(
            tokio::sync::oneshot::Sender<()>,
            tokio::sync::oneshot::Receiver<()>,
        )>,
    >,
}

/// One session's worker.
struct Handle {
    wake: Arc<Notify>,
    task: AbortHandle,
    /// How many wake-ups were asked for.
    wanted: Arc<AtomicU64>,
    /// The wake-ups the worker had dealt with when it last had nothing to
    /// do now.
    #[cfg_attr(not(test), expect(dead_code, reason = "only tests wait for a worker"))]
    settled: watch::Receiver<u64>,
}

impl Drop for Shared {
    fn drop(&mut self) {
        for handle in lock(&self.workers).values() {
            handle.task.abort();
        }
    }
}

/// A poisoned lock is recovered: every change under it is one map
/// operation.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Outbox {
    /// An outbox that writes through `changes`, asks `caps` and sends
    /// through `transport`. `clock` gives a new send its time.
    pub(crate) fn new(
        changes: Changes,
        caps: Arc<Caps>,
        transport: Arc<dyn Transport>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                changes,
                caps,
                transport,
                clock,
                workers: Mutex::default(),
                recovered: Mutex::default(),
                stopped: AtomicBool::new(false),
                #[cfg(test)]
                backoff: Mutex::default(),
                #[cfg(test)]
                grace: Mutex::default(),
                #[cfg(test)]
                gone_hold: Mutex::default(),
            }),
        }
    }

    /// Queues a send to `chat` (R1): its `outbox` row and its message are
    /// stored in one write, and the UI hears the message, `PENDING`, before
    /// anything goes to WAHA. Returns the send's temp id.
    ///
    /// # Errors
    ///
    /// [`OutboxError`]: the session isn't stored, the text is empty, the chat
    /// is a status or a channel or its id can't name a message, a mention
    /// isn't one, or the database failed. Nothing is stored then.
    pub(crate) async fn send(
        &self,
        chat: ChatRef,
        draft: OutgoingDraft,
    ) -> Result<TempId, OutboxError> {
        let OutgoingDraft::Text {
            body,
            reply_to,
            mentions,
            link_preview,
        } = draft;
        // Refused here, before anything is stored (review 2, L9). No length
        // is checked: WAHA documents none (research sending §8).
        if body.trim().is_empty() {
            return Err(OutboxError::EmptyText);
        }
        if matches!(chat.chat_id, ChatId::Status | ChatId::Newsletter(_)) {
            return Err(OutboxError::UnusableChat);
        }
        let mentions = mentions
            .iter()
            .map(|mention| parse_mention(mention).map(|mention| mention_text(&mention)))
            .collect::<Result<Vec<_>, _>>()?;
        let temp = TempId::new();
        let now = unix_ms(self.shared.clock.now()).div_euclid(1000);
        let session = chat.session.clone();
        let text = Text {
            body,
            reply_to: reply_to.map(|id| id.canonical_string()),
            reply_pk: None,
            mentions,
            link_preview,
        };
        let queued = self
            .shared
            .changes
            .write(move |conn| queue(conn, &chat, temp, text, now))
            .await??;
        self.wake(&session);
        Ok(queued)
    }

    /// Sends a failed send again (R10): it goes back to `QUEUED`, with no
    /// attempts, and its message to `PENDING`.
    ///
    /// # Errors
    ///
    /// [`OutboxError::UnknownSend`], or [`OutboxError::WrongState`] when it
    /// isn't `FAILED`. Nothing changed then.
    pub(crate) async fn retry(&self, temp: TempId) -> Result<(), OutboxError> {
        let session = self
            .shared
            .changes
            .write(move |conn| retry(conn, temp))
            .await??;
        self.wake(&session);
        Ok(())
    }

    /// Drops a send that waits or failed (R10), with its message. The UI
    /// hears [`UiEvent::MessageRemoved`]. A send the last run left on its
    /// way can go too while it waits for its session to be able to send: no
    /// request of it is in flight, and an echo that comes later is stored
    /// as an ordinary message (review 6, L-2). The session's worker is
    /// woken: it ends when that was the last send of a session whose row is
    /// gone (review 5, L-4).
    ///
    /// # Errors
    ///
    /// [`OutboxError::UnknownSend`], or [`OutboxError::WrongState`] when it
    /// is in doubt (a try of this run may have gone out) or went out.
    /// Nothing changed then.
    pub(crate) async fn cancel(&self, temp: TempId) -> Result<(), OutboxError> {
        let waiting = lock(&self.shared.recovered)
            .values()
            .any(|left| left.contains(&temp));
        let session = self
            .shared
            .changes
            .write(move |conn| cancel(conn, temp, waiting))
            .await??;
        {
            let mut recovered = lock(&self.shared.recovered);
            if let Some(left) = recovered.get_mut(&session) {
                left.remove(&temp);
                if left.is_empty() {
                    recovered.remove(&session);
                }
            }
        }
        Shared::wake_running(&self.shared, &session);
        Ok(())
    }

    /// For a start of the app (R11), before any socket connects: a send of
    /// the last run that was on its way without a pre-generated id fails,
    /// as it may have gone out. One with such an id stays on its way, with
    /// no timer, until its session can first send. Then it is in doubt: it
    /// waits the grace, and is looked up by its id where the server can, or
    /// fails as "may have been sent" where it can't (review 5, M-2). The
    /// workers of the sessions with sends to do start, and wait until their
    /// session can send. The sent sends of the last run are forgotten, named
    /// by WAHA or not (review 2, L4).
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the database fails.
    pub(crate) async fn recover(&self) -> Result<(), StoreError> {
        let (sessions, on_their_way) = self.shared.changes.write(recover).await?;
        {
            let mut recovered = lock(&self.shared.recovered);
            for (session, temp) in on_their_way {
                recovered.entry(session).or_default().insert(temp);
            }
        }
        for session in sessions {
            self.wake(&session);
        }
        Ok(())
    }

    /// Wakes the worker of a session that became `WORKING` (R9), and starts
    /// it again if it ended. A session without one has nothing to send: a
    /// worker starts with its session's first send or the app's start, and
    /// ends only once its server is gone, or its session's row is gone and
    /// it has no sends left (review 4, M-B).
    pub(crate) fn on_output(&self, server: ServerId, output: &WsOutput) {
        if let WsOutput::Event(envelope) = output
            && let Event::SessionStatus(body) = &envelope.payload
            && body.status == SessionStatus::Working
        {
            let session = SessionKey {
                server,
                name: envelope.session.clone(),
            };
            Shared::wake_running(&self.shared, &session);
        }
    }

    /// Wakes the workers of each server whose sessions were resynced after
    /// a connect (R9), until the servers stop. It doesn't keep the outbox
    /// running.
    pub(crate) fn listen(&self, mut resynced: broadcast::Receiver<ServerId>) {
        let shared = Arc::downgrade(&self.shared);
        let task = async move {
            loop {
                let server = match resynced.recv().await {
                    Ok(server) => Some(server),
                    // Some were missed: wake every worker.
                    Err(broadcast::error::RecvError::Lagged(_)) => None,
                    Err(broadcast::error::RecvError::Closed) => return,
                };
                let Some(shared) = shared.upgrade() else {
                    return;
                };
                let sessions: Vec<SessionKey> = lock(&shared.workers)
                    .keys()
                    .filter(|session| server.is_none_or(|server| session.server == server))
                    .cloned()
                    .collect();
                for session in sessions {
                    Shared::wake_running(&shared, &session);
                }
            }
        };
        tokio::spawn(task.in_current_span());
    }

    /// Wakes the session's worker, and starts it first if it has none.
    fn wake(&self, session: &SessionKey) {
        Shared::wake(&self.shared, session);
    }

    /// Stops every worker, at once: the app is shutting down. A send on its
    /// way stays `SENDING`, for the next start to check (R11).
    pub(crate) fn stop(&self) {
        self.shared.stopped.store(true, Ordering::Release);
        for (_, handle) in lock(&self.shared.workers).drain() {
            handle.task.abort();
        }
    }

    /// Returns once the session's worker has nothing to do now: every
    /// wake-up asked for before this call was dealt with, and the worker
    /// waits for the next one, or for a send's next try.
    #[cfg(test)]
    pub(crate) async fn settled(&self, session: &SessionKey) {
        let waiting = {
            let workers = lock(&self.shared.workers);
            workers.get(session).map(|handle| {
                (
                    handle.wanted.load(Ordering::Acquire),
                    handle.settled.clone(),
                )
            })
        };
        if let Some((wanted, mut settled)) = waiting {
            let _ = settled.wait_for(|done| *done >= wanted).await;
        }
    }

    /// Makes every pause before a send goes again `pause` long.
    #[cfg(test)]
    pub(crate) fn set_backoff(&self, pause: Duration) {
        *lock(&self.shared.backoff) = Some(pause);
    }

    /// Makes a send in doubt wait `grace` for its echo instead of
    /// [`state::GRACE`].
    #[cfg(test)]
    pub(crate) fn set_grace(&self, grace: Duration) {
        *lock(&self.shared.grace) = Some(grace);
    }

    /// Whether the session has a worker.
    #[cfg(test)]
    pub(crate) fn has_worker(&self, session: &SessionKey) -> bool {
        lock(&self.shared.workers).contains_key(session)
    }

    /// Whether the session has a worker whose task runs.
    #[cfg(test)]
    pub(crate) fn worker_runs(&self, session: &SessionKey) -> bool {
        lock(&self.shared.workers)
            .get(session)
            .is_some_and(|handle| !handle.task.is_finished())
    }

    /// Holds the next worker that reads its session gone, before it asks to
    /// end, until the second value is sent or dropped. The first says that
    /// it holds.
    #[cfg(test)]
    pub(crate) fn hold_when_gone(
        &self,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (held, is_held) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        *lock(&self.shared.gone_hold) = Some((held, released));
        (is_held, release)
    }

    /// Stops the session's worker, as a panic would.
    #[cfg(test)]
    pub(crate) fn abort_worker(&self, session: &SessionKey) {
        if let Some(handle) = lock(&self.shared.workers).get(session) {
            handle.task.abort();
        }
    }
}

impl Shared {
    /// Forgets the session's worker, the task `task`, which read that its
    /// session is gone, having dealt with `seen` wake-ups. Returns whether it
    /// ends: not when it was woken since (review 3, L-1), which may be a send
    /// of the session, back meanwhile. Under the lock that every wake-up
    /// takes, so none is lost. A worker started since stays, and this one
    /// ends. One that ends takes with it what [`Outbox::recover`] left for
    /// its session.
    fn forget_worker(&self, session: &SessionKey, task: tokio::task::Id, seen: u64) -> bool {
        let mut workers = lock(&self.workers);
        let Some(handle) = workers
            .get(session)
            .filter(|handle| handle.task.id() == task)
        else {
            return true;
        };
        if handle.wanted.load(Ordering::Acquire) != seen {
            return false;
        }
        workers.remove(session);
        // Its sends went with its server or were done: none the last run
        // left is still on its way.
        lock(&self.recovered).remove(session);
        true
    }

    /// Waits while a test holds a worker that read its session gone.
    #[cfg(test)]
    async fn held_when_gone(&self) {
        let hold = lock(&self.gone_hold).take();
        if let Some((held, release)) = hold {
            let _ = held.send(());
            let _ = release.await;
        }
    }

    /// How long a send in doubt waits for its echo before it is looked up,
    /// or fails as "may have been sent" where it can't be (review 2, H1;
    /// review 3, M-2).
    fn grace(&self) -> std::time::Duration {
        #[cfg(test)]
        if let Some(grace) = *lock(&self.grace) {
            return grace;
        }
        state::GRACE
    }

    /// Wakes the session's worker, if it has one, and starts it again if
    /// it ended (review 3, L-2).
    fn wake_running(this: &Arc<Self>, session: &SessionKey) {
        let has = lock(&this.workers).contains_key(session);
        if has {
            Self::wake(this, session);
        }
    }

    /// See [`Outbox::wake`].
    fn wake(this: &Arc<Self>, session: &SessionKey) {
        let mut workers = lock(&this.workers);
        if this.stopped.load(Ordering::Acquire) {
            return;
        }
        // A worker that ended (a panic, or its session went meanwhile)
        // starts again (review 2, L1).
        if workers
            .get(session)
            .is_some_and(|handle| handle.task.is_finished())
        {
            workers.remove(session);
        }
        let handle = workers.entry(session.clone()).or_insert_with(|| {
            let wake = Arc::new(Notify::new());
            let wanted = Arc::new(AtomicU64::new(0));
            let (settled_tx, settled) = watch::channel(0);
            let span = tracing::info_span!("outbox", server = %session.server);
            let task = tokio::spawn(
                worker::run(
                    Arc::downgrade(this),
                    session.clone(),
                    Arc::clone(&wake),
                    Arc::clone(&wanted),
                    settled_tx,
                )
                .instrument(span),
            );
            Handle {
                wake,
                task: task.abort_handle(),
                wanted,
                settled,
            }
        });
        handle.wanted.fetch_add(1, Ordering::AcqRel);
        handle.wake.notify_one();
    }
}

/// What a text send holds, as its `payload_json` stores it with its
/// message's row id and its pre-generated id.
///
/// **Privacy:** it holds the text. Never log it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Text {
    pub(crate) body: String,
    /// The answered message's full id.
    pub(crate) reply_to: Option<String>,
    /// The answered message's row id, when it is a send of the outbox too:
    /// its id is the app's own until WAHA names it, so the request reads it
    /// when it goes.
    pub(crate) reply_pk: Option<MessagePk>,
    pub(crate) mentions: Vec<String>,
    pub(crate) link_preview: bool,
}

/// A send's `payload_json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Payload {
    /// The row id of the send's message.
    pub(crate) message_pk: MessagePk,
    pub(crate) text: Text,
    /// The bare id WAHA pre-generated for it, once there is one (R2).
    pub(crate) id: Option<String>,
}

impl Payload {
    pub(crate) fn to_json(&self) -> String {
        let Text {
            body,
            reply_to,
            reply_pk,
            mentions,
            link_preview,
        } = &self.text;
        json!({
            "message_pk": self.message_pk.get(),
            "body": body,
            "reply_to": reply_to,
            "reply_pk": reply_pk.map(MessagePk::get),
            "mentions": mentions,
            "link_preview": link_preview,
            "id": self.id,
        })
        .to_string()
    }

    /// `None` for text that isn't a payload of this build.
    pub(crate) fn parse(json: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(json).ok()?;
        let text = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        let mentions = value
            .get("mentions")?
            .as_array()?
            .iter()
            .map(|mention| mention.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            message_pk: MessagePk::new(value.get("message_pk")?.as_i64()?),
            text: Text {
                body: text("body")?,
                reply_to: text("reply_to"),
                reply_pk: value
                    .get("reply_pk")
                    .and_then(Value::as_i64)
                    .map(MessagePk::new),
                mentions,
                link_preview: value.get("link_preview")?.as_bool()?,
            },
            id: text("id"),
        })
    }
}

/// A mention as the draft names it: `all`, or a user's id.
fn parse_mention(text: &str) -> Result<Mention, OutboxError> {
    if text == "all" {
        return Ok(Mention::All);
    }
    match ChatId::parse(text) {
        Ok(user @ (ChatId::Contact(_) | ChatId::Lid(_))) => Ok(Mention::User(user)),
        _ => Err(OutboxError::InvalidMention),
    }
}

/// A mention as the payload stores it.
fn mention_text(mention: &Mention) -> String {
    match mention {
        Mention::All => "all".to_owned(),
        Mention::User(user) => user.to_string(),
    }
}

/// How the bare id of a send's message starts until WAHA names it.
const TEMP_PREFIX: &str = "sl-out-";

/// The id of a send's message until WAHA names it: the app's own, which no
/// WhatsApp id looks like (like ingest's `sl-` system rows).
fn temp_message_id(chat: &ChatId, temp: TempId) -> Option<MessageId> {
    MessageId::parse(&format!("true_{chat}_{TEMP_PREFIX}{temp}")).ok()
}

/// Whether the id is the app's own, which WAHA doesn't know.
pub(crate) fn is_temp_id(id: &MessageId) -> bool {
    id.bare().starts_with(TEMP_PREFIX)
}

/// The write of [`Outbox::send`]: the send and its message, and the event.
fn queue(
    conn: &WriteConn<'_>,
    chat: &ChatRef,
    temp: TempId,
    text: Text,
    now: i64,
) -> Result<(Result<TempId, OutboxError>, Vec<UiEvent>), StoreError> {
    let session = &chat.session;
    if sessions::get(conn, session)?.is_none() {
        return Ok((Err(OutboxError::UnknownSession), Vec::new()));
    }
    let chat_id = aliases::canonical(conn, session, &chat.chat_id)?;
    let Some(id) = temp_message_id(&chat_id, temp) else {
        return Ok((Err(OutboxError::UnusableChat), Vec::new()));
    };
    let mut text = text;
    let quoted = match &text.reply_to {
        Some(reply_to) => match MessageId::parse(reply_to) {
            Ok(quoted) => {
                let row = messages::get(conn, session, &quoted)?;
                // A send of the outbox: the request reads its id when it
                // goes (review M1).
                text.reply_pk = row
                    .as_ref()
                    .filter(|row| row.message.temp_id.is_some())
                    .map(|row| row.pk);
                let body = row.and_then(|row| row.message.body);
                Some((quoted.bare().to_owned(), body))
            }
            Err(_) => None,
        },
        None => None,
    };
    let (quoted_msg_id, quoted_body) = quoted.unzip();
    let message = Message {
        session: session.clone(),
        chat_id: chat_id.clone(),
        id,
        temp_id: Some(temp.to_string()),
        sender_id: None,
        ts: now,
        kind: MessageKind::Text.as_str().to_owned(),
        body: Some(text.body.clone()),
        has_media: false,
        media_hash: None,
        quoted_msg_id,
        quoted_body: quoted_body.flatten(),
        ack: Some(Ack::Pending),
        edited_at: None,
        revoked: false,
        source: Some("api".to_owned()),
        extra_json: None,
        raw_json: None,
    };
    let pk = messages::upsert(conn, &message)?;
    // Found in a search at once: the echo that confirms it changes no text,
    // so it indexes nothing.
    search::index_body(conn, pk, message.body.as_deref())?;
    let payload = Payload {
        message_pk: pk,
        text,
        id: None,
    };
    let entry = OutboxEntry {
        temp_id: temp,
        session: session.clone(),
        chat_id,
        kind: message.kind.clone(),
        payload_json: payload.to_json(),
        file_path: None,
        state: OutboxState::Queued,
        attempts: 0,
        last_error: None,
        server_msg_id: None,
        created_at: now,
    };
    outbox::insert(conn, &entry)?;
    let row = messages::get_by_pk(conn, pk)?;
    let events = vec![UiEvent::MessagesUpsert {
        messages: vec![row],
    }];
    Ok((Ok(temp), events))
}

/// The write of [`Outbox::retry`]: returns the send's session.
fn retry(
    conn: &WriteConn<'_>,
    temp: TempId,
) -> Result<(Result<SessionKey, OutboxError>, Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok((Err(OutboxError::UnknownSend), Vec::new()));
    };
    let entry = stored.entry;
    if entry.state != OutboxState::Failed {
        return Ok((Err(OutboxError::WrongState(entry.state)), Vec::new()));
    }
    let entry = OutboxEntry {
        state: OutboxState::Queued,
        attempts: 0,
        last_error: None,
        ..entry
    };
    outbox::update(conn, &entry)?;
    let mut events = Vec::new();
    if let Some(payload) = Payload::parse(&entry.payload_json)
        && let Some(row) = worker::message_of(conn, payload.message_pk)?
        && messages::replace_ack(conn, row.pk, Ack::Pending)?
    {
        events.push(worker::patch(conn, row.pk)?);
    }
    Ok((Ok(entry.session), events))
}

/// The write of [`Outbox::cancel`]: returns the send's session. `waiting`
/// says that the send is one the last run left on its way, still waiting
/// for its session to be able to send.
fn cancel(
    conn: &WriteConn<'_>,
    temp: TempId,
    waiting: bool,
) -> Result<(Result<SessionKey, OutboxError>, Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok((Err(OutboxError::UnknownSend), Vec::new()));
    };
    let entry = stored.entry;
    let cancellable = match entry.state {
        OutboxState::Queued | OutboxState::Failed => true,
        OutboxState::Sending => waiting,
        OutboxState::Sent => false,
    };
    if !cancellable {
        return Ok((Err(OutboxError::WrongState(entry.state)), Vec::new()));
    }
    outbox::delete(conn, &temp)?;
    let mut events = Vec::new();
    let text = temp.to_string();
    if let Some(payload) = Payload::parse(&entry.payload_json)
        && let Some(row) = worker::message_of(conn, payload.message_pk)?
        && row.message.temp_id.as_deref() == Some(text.as_str())
    {
        messages::delete(conn, row.pk)?;
        let chat = ChatRef {
            session: entry.session.clone(),
            chat_id: row.message.chat_id,
        };
        events.extend(forget_last(conn, &chat, row.pk)?);
        events.push(UiEvent::MessageRemoved { chat, pk: row.pk });
    }
    Ok((Ok(entry.session), events))
}

/// The sessions with sends to do, and the sends with a pre-generated id
/// that the last run left on their way.
type Recovered = (Vec<SessionKey>, Vec<(SessionKey, TempId)>);

/// The write of [`Outbox::recover`].
fn recover(conn: &WriteConn<'_>) -> Result<(Recovered, Vec<UiEvent>), StoreError> {
    let forgotten = outbox::delete_sent(conn)?;
    tracing::debug!(forgotten, "the sent sends of the last run are forgotten");
    let unreadable = outbox::undecodable(conn)?;
    if unreadable > 0 {
        tracing::warn!(
            unreadable,
            "sends this build can't read are left as they are"
        );
    }
    let mut events = Vec::new();
    let mut on_their_way = Vec::new();
    for stored in outbox::in_state(conn, OutboxState::Sending)? {
        let entry = stored.entry;
        let has_id =
            Payload::parse(&entry.payload_json).is_some_and(|payload| payload.id.is_some());
        if has_id {
            on_their_way.push((entry.session, entry.temp_id));
        } else {
            let ((), told) = worker::interrupted(conn, entry.temp_id)?;
            events.extend(told);
        }
    }
    let mut sessions: Vec<SessionKey> = Vec::new();
    for state in [OutboxState::Sending, OutboxState::Queued] {
        for stored in outbox::in_state(conn, state)? {
            if !sessions.contains(&stored.entry.session) {
                sessions.push(stored.entry.session);
            }
        }
    }
    Ok(((sessions, on_their_way), events))
}

/// Makes another message the chat's last one when `gone`, its last, was
/// deleted: its newest stored one, or none.
fn forget_last(
    conn: &WriteConn<'_>,
    chat: &ChatRef,
    gone: MessagePk,
) -> Result<Option<UiEvent>, StoreError> {
    let Some(stored) = chats::get(conn, &chat.session, &chat.chat_id)? else {
        return Ok(None);
    };
    if stored.chat.last_msg_pk != Some(gone) {
        return Ok(None);
    }
    let newest = messages::newest(conn, &chat.session, &chat.chat_id)?;
    let mut row = stored.chat;
    row.last_msg_pk = newest.map(|cursor| cursor.pk);
    if let Some(cursor) = newest {
        row.last_ts = cursor.ts;
    }
    chats::upsert(conn, &row)?;
    let stored = chats::get(conn, &chat.session, &chat.chat_id)?;
    Ok(stored.map(|chat| UiEvent::ChatsUpsert { chats: vec![chat] }))
}
