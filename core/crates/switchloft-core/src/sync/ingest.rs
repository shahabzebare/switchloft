//! The one way into the message store (spec M3-04; Plan §6.4).
//!
//! [`Ingest`] takes what a server's socket sends ([`Ingest::event`]:
//! `message.any`, `group.v2.join`, `group.v2.update` and
//! `group.v2.participants`, with [`Origin::Live`]), and pages of messages
//! from REST ([`Ingest::page`], tagged [`Origin::GapFill`],
//! [`Origin::Initial`] or [`Origin::History`], and [`Ingest::older_page`]
//! for a page of older history). It also takes the events
//! that change a stored message (`message.ack`, `message.ack.group`,
//! `message.reaction`, `message.edited` and `message.revoked`), which
//! `sync::patches` reads and applies (spec M3-05).
//!
//! **A message** is filed under the chat its full id names (`fromMe ? to :
//! from` when the id is only the bare id), and in a group under the sender
//! that `participant`, else `author`, else the id names. An incoming message
//! without one is the chat's own in a direct chat or a channel, and has no
//! known sender elsewhere. Both go through
//! #66's canonical ids, and a pair the payload carries (GOWS `SenderAlt`) is
//! learned first. Its kind comes from [`kinds`](super::kinds). The row, the
//! chat's last message and the search index are written together, keyed by
//! `msg_id`: a message that comes again updates its row, but never lowers its
//! ack, undoes a revoke, puts back the text from before an edit, or gives a
//! message deleted for everyone its content back (R4). A copy that differs
//! only in its payload (`raw_json`) changes nothing.
//!
//! **Where a new row sorts** among its chat's rows of its second (spec
//! M3-06e): over them, newest last, but for a page of older history, whose
//! rows go under them in the order the page has them, newest first
//! ([`Place`]). A row that comes again keeps its place. The chat's last
//! message is its newest by that order, `(ts, ord, pk)`.
//!
//! **Groups.** `group.v2.join` adds the group's chat with its subject,
//! `group.v2.update` renames it, and `group.v2.participants` writes one
//! [`MessageKind::System`] row with the action and the members' ids. An exact
//! repeat (WAHA can send one's own join or leave twice) is the same row.
//! Each also keeps the group's cache for its drawer current (spec M3-22,
//! R4), idempotently: a join stores the whole `GroupInfo` and its members,
//! replacing what it doesn't carry; an update stores only the fields it
//! carries; a member change applies to the stored members; and
//! `group.v2.leave`, or a `leave` of the account's own id, says since when
//! the account is no longer a member (R8) and drops its own rows from the
//! members. A join of its own as a member clears that; one that comes as
//! `left` records it, unless a leave is stored, and drops its rows too. The
//! members' pairs of ids are learned like senders'. The UI hears the
//! group's chat for each.
//!
//! **Batches.** One task writes everything, in order. It takes what comes in
//! the [`WINDOW`] after a batch's first item, up to [`MAX_MESSAGES`], and
//! writes it in one operation, so in one writer transaction. Each event or
//! page has a savepoint of its own: one that fails is rolled back alone, and
//! a page that fails is stored not at all. After each message, the patches
//! that waited for it apply (`sync::pending`), then the [`TxHook`]s run in
//! that transaction, with the row as the patches left it, and once more at
//! the end of the batch. Once it is committed, the UI hears
//! [`UiEvent::MessagesUpsert`], one [`UiEvent::MessagePatch`] per patched
//! message and [`UiEvent::ChatsUpsert`], with each row once, by its pk, then
//! what the hooks tell, and every new or changed row is published as an
//! [`Ingested`]. A chat that a hook changed, such as by counting a message
//! that changed nothing itself (#229), is in the `ChatsUpsert` too.
//!
//! **A caller's write** can go through the queue too
//! ([`Ingest::write_in_order`]): it runs in a batch's transaction, in a
//! savepoint, after every event and page queued before it and before every
//! one queued after. The end of a first sync is one (spec M3-07c, R1).
//!
//! **Patches whose message isn't stored** wait for it. For an edit, a revoke
//! or a reaction, the task also asks the session's server for the message
//! once per bare id, and stores what comes as a page of
//! [`Origin::History`] (spec M3-05, R9). A server is asked for
//! [`FETCHES_PER_SERVER`] messages at most at once, and the fetches stop
//! with the task.
//!
//! **Accounts.** An event names the account it came for (`me`). One that is
//! no longer the session's is not stored (spec M1-15b): its rows would land in
//! the new account's chats. A page has no `me`; its caller fetched it for the
//! account the session has.
//!
//! **Deleted sessions.** Nothing is stored for a session that was deleted on
//! its server, until something brings it back under its name or the app
//! starts again (spec M2-03b):
//! an event that waited in the window, or came on the socket, while the
//! Delete was stored, and a page that was on its way. Its rows would belong
//! to no session, and the next account of the name would take them over. The
//! check is in the batch's write, so it sees the Delete in order. A session
//! that never had a row, as before the first list, is not deleted.
//!
//! **Privacy:** what goes through here is message text and phone numbers. It
//! is logged at `debug` at most, and never its content.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::json;
use sha2::{Digest, Sha256};
use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::{self, Chat, StoredChat};
use switchloft_store::repo::groups::{
    self as groups_repo, GroupFields, GroupSettings, InfoWrite, ParticipantChange,
};
use switchloft_store::repo::messages::{self, Message, MessageCursor, MessagePk, Place};
use switchloft_store::repo::reactions;
use switchloft_store::repo::sessions;
use switchloft_store::search;
use switchloft_store::{StoreError, WriteConn};
use tokio::sync::{Semaphore, broadcast, mpsc, oneshot};
use tokio::task::JoinSet;
use tokio::time::{Instant, sleep_until};
use tracing::Instrument;
use waha_types::{
    Ack, ChatId, Engine, GroupParticipant, MeInfo, MessageId, ServerId, SessionKey, WaMessage,
    WahaEnvironment,
};
use waha_ws::{Envelope, Event, GroupInfo, GroupParticipantsEvent, ParticipantsChange};

use super::kinds::{self, MessageKind};
use super::patches::{self, Fetch, Outcome, Patch, Route};
use super::pending::Pending;
use crate::events::{Changes, ChatRef, StoredMessage, UiEvent};
use crate::normalize::{AliasSource, Normalizer, sender_lid_pair, without_device};
use crate::people::groups as people;
use crate::sessions::is_current_account;
use crate::sleep::Clock;
#[cfg(test)]
use crate::sleep::SystemClock;

/// How long a batch waits for more after its first item (Plan §2,
/// Threading; §4.5): everything that comes for one chat in this time is one
/// [`UiEvent::ChatsUpsert`].
pub const WINDOW: Duration = Duration::from_millis(16);

/// The most messages one batch writes (Plan §4.5). A page counts with all
/// of its messages, and is never split.
pub const MAX_MESSAGES: usize = 500;

/// How many items may wait for the task. With more, [`Ingest::event`],
/// [`Ingest::page`] and [`Ingest::write_in_order`] wait too.
const QUEUE_CAPACITY: usize = 1024;

/// How many [`Ingested`] signals a slow receiver may miss before it lags.
const SIGNAL_CAPACITY: usize = 1024;

/// How many messages that patches wait for ingest asks one server for at
/// once (spec M3-05, R9). The others wait for their turn.
pub(crate) const FETCHES_PER_SERVER: usize = 4;

/// Where a message came from (R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A server's socket.
    Live,
    /// A REST page that fills what a closed socket missed.
    GapFill,
    /// A REST page of a session's first sync.
    Initial,
    /// A REST page of older messages, or one message fetched by id.
    History,
}

/// A message row that a batch stored new or changed (R8). An exact repeat of
/// a stored message changes nothing, and has none.
///
/// **Privacy:** the chat id holds a phone number. Never log its `Debug`
/// output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ingested {
    /// The message's row.
    pub pk: MessagePk,
    /// The chat it is filed under.
    pub chat: ChatRef,
    /// Whether the row is new. `false` when a stored message changed.
    pub inserted: bool,
    /// Where it came from.
    pub origin: Origin,
}

/// Work that runs in the write transaction of a batch, after each message row
/// (R7), such as unread counts (#70).
pub trait TxHook: Send + Sync {
    /// Called once for each message of a batch, in order, also for one that
    /// changed nothing. `row` is the message as the transaction holds it
    /// then: after its upsert, and after the patches that waited for it
    /// applied (#68), so an edit's text or a revoke is already there. The
    /// message's chat is stored by then. An error rolls back the event or
    /// page the message came with.
    ///
    /// Returns whether the hook changed the message's chat row. The batch's
    /// [`UiEvent::ChatsUpsert`] then has the chat, as the batch leaves it,
    /// also when the message itself changed nothing (#229). That holds
    /// unless the event or page is rolled back.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    fn after_upsert(
        &self,
        conn: &WriteConn<'_>,
        row: &StoredMessage,
        inserted: bool,
        origin: Origin,
    ) -> Result<bool, StoreError>;

    /// Called once at the end of each batch's write, after every message and
    /// the batch's own events were read, in the same transaction: for work
    /// that sums up the batch, such as one session's unread totals (#70).
    /// The events it returns go to the UI after the batch's own, once the
    /// batch is committed. It is also called for a batch whose events or
    /// pages all failed. An error fails the whole batch. None by default.
    ///
    /// # Errors
    ///
    /// Any [`StoreError`].
    fn after_batch(&self, _conn: &WriteConn<'_>) -> Result<Vec<UiEvent>, StoreError> {
        Ok(Vec::new())
    }
}

/// Why a page, or a write in order with the queue, wasn't stored.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum IngestError {
    /// The database failed. It is shared by everything that was in the batch.
    #[error(transparent)]
    Store(Arc<StoreError>),
    /// The app is shutting down.
    #[error("ingest has stopped")]
    Stopped,
}

impl From<StoreError> for IngestError {
    fn from(error: StoreError) -> Self {
        Self::Store(Arc::new(error))
    }
}

/// The ingest task's other end. Clones share it; once every clone is dropped,
/// the task writes what waits and stops.
#[derive(Clone)]
pub struct Ingest {
    queue: mpsc::Sender<Item>,
    signals: broadcast::Sender<Ingested>,
    /// A hold on the task's next batch, in tests.
    #[cfg(test)]
    hold: Arc<std::sync::Mutex<Option<BatchHold>>>,
}

/// A hold on the next batch, before its write ([`Ingest::hold_next_batch`]).
#[cfg(test)]
struct BatchHold {
    /// Told once the batch is held.
    held: oneshot::Sender<()>,
    /// Lets it go, as does an item queued meanwhile.
    release: oneshot::Receiver<()>,
}

impl Ingest {
    /// Starts the task. It writes through `changes`, so the UI hears about
    /// every batch once it is committed, learns the pairs payloads carry with
    /// `normalizer`, and runs `hooks` in each batch's transaction, in this
    /// order, after the waiting patches applied. It fetches nothing that
    /// patches wait for, and they age by the computer's clock.
    #[cfg(test)]
    pub(crate) fn start(
        changes: Changes,
        normalizer: Normalizer,
        hooks: Vec<Arc<dyn TxHook>>,
    ) -> Self {
        Self::start_with(changes, normalizer, hooks, None, Arc::new(SystemClock))
    }

    /// [`Ingest::start`], asking `fetch` for the messages that patches wait
    /// for (spec M3-05, R9), whose wait is timed by `clock` (R8).
    pub(crate) fn start_with(
        changes: Changes,
        normalizer: Normalizer,
        hooks: Vec<Arc<dyn TxHook>>,
        fetch: Option<Arc<dyn Fetch>>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let (queue, items) = mpsc::channel(QUEUE_CAPACITY);
        let (signals, _) = broadcast::channel(SIGNAL_CAPACITY);
        #[cfg(test)]
        let hold = Arc::default();
        let pending = Arc::new(Pending::new(clock));
        let worker = Worker {
            changes,
            normalizer,
            hooks: hooks.into(),
            pending,
            fetch,
            fetching: JoinSet::new(),
            turns: HashMap::new(),
            queue: queue.downgrade(),
            signals: signals.clone(),
            #[cfg(test)]
            hold: Arc::clone(&hold),
        };
        tokio::spawn(worker.run(items));
        Self {
            queue,
            signals,
            #[cfg(test)]
            hold,
        }
    }

    /// Holds the task's next batch, once it is cut, before its write: until
    /// `release` fires or is dropped, or another item is queued, which then
    /// goes in the batch after it. `held` fires once the batch is held. A
    /// hold that no batch used yet is replaced, and its `held` then errs.
    #[cfg(test)]
    pub(crate) fn hold_next_batch(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (held, is_held) = oneshot::channel();
        let (release, released) = oneshot::channel();
        *self
            .hold
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(BatchHold {
            held,
            release: released,
        });
        (is_held, release)
    }

    /// Every row a batch stores new or changed, once it is committed. A
    /// receiver that falls more than 1024 behind misses the oldest.
    pub fn subscribe(&self) -> broadcast::Receiver<Ingested> {
        self.signals.subscribe()
    }

    /// Queues an event from `server`'s socket ([`Origin::Live`]). Other events
    /// are ignored, and so is a message without an id that can name it, and
    /// a patch that can't name its message or changes nothing (`ack: null`).
    /// It waits while the queue is full.
    pub async fn event(&self, server: ServerId, envelope: Envelope) {
        let Envelope {
            timestamp,
            session,
            me,
            engine,
            environment,
            payload,
            ..
        } = envelope;
        let session = SessionKey {
            server,
            name: session,
        };
        let engine = engine_of(engine, environment.as_ref());
        let what = match payload {
            Event::MessageAny(message) => {
                let messages = prepare(&session, engine, vec![*message]);
                if messages.is_empty() {
                    return;
                }
                What::Messages {
                    messages,
                    place: Place::Above,
                }
            }
            Event::GroupJoin(join) => {
                let members = join.group.participants.clone();
                let change = GroupChange::Join {
                    fields: fields_of(&join.group),
                    members,
                };
                let Some(group) = group(&join.group.id, change) else {
                    return;
                };
                group
            }
            Event::GroupLeave(leave) => {
                let at = leave.timestamp.unwrap_or(timestamp.div_euclid(1000));
                let Some(group) = group(&leave.group.id, GroupChange::Leave { at }) else {
                    return;
                };
                group
            }
            Event::GroupUpdate(update) => {
                let change = GroupChange::Update {
                    fields: fields_of(&update.group),
                };
                let Some(group) = group(&update.group.id, change) else {
                    return;
                };
                group
            }
            Event::GroupParticipants(change) => {
                let members = change.participants.clone();
                let sent_at = timestamp.div_euclid(1000);
                let at = change.timestamp.unwrap_or(sent_at);
                let id = change.group.id.clone();
                let kind = match change.change {
                    ParticipantsChange::Join => ParticipantChange::Join,
                    ParticipantsChange::Leave => ParticipantChange::Leave,
                    ParticipantsChange::Promote => ParticipantChange::Promote,
                    ParticipantsChange::Demote => ParticipantChange::Demote,
                    ParticipantsChange::Unknown(_) => return,
                };
                let Some(row) = system(change, sent_at) else {
                    return;
                };
                let change = GroupChange::Members {
                    change: kind,
                    members,
                    at,
                    row: Box::new(row),
                };
                let Some(group) = group(&id, change) else {
                    return;
                };
                group
            }
            Event::MessageAck(ack) | Event::MessageAckGroup(ack) => {
                let Some(patch) = Patch::ack(ack, timestamp) else {
                    return;
                };
                What::Patch { patch, engine }
            }
            Event::MessageReaction(reaction) => {
                let Some(patch) = Patch::reaction(reaction) else {
                    return;
                };
                What::Patch { patch, engine }
            }
            Event::MessageEdited(edited) => {
                let Some(patch) = Patch::edit(*edited) else {
                    return;
                };
                What::Patch { patch, engine }
            }
            Event::MessageRevoked(revoked) => {
                let Some(patch) = Patch::revoke(*revoked) else {
                    return;
                };
                What::Patch { patch, engine }
            }
            _ => return,
        };
        let work = Work {
            session,
            origin: Origin::Live,
            account: me,
            what,
        };
        // An error means that the app is shutting down.
        let _ = self.queue.send(Item { work, reply: None }).await;
    }

    /// Runs `write` in a batch's transaction, in order with the queue: after
    /// every event and page queued before it, and before every one queued
    /// after (spec M3-07c, R1). Returns whether it ran: not for a session
    /// that was deleted meanwhile, as for a page (spec M2-03b). Once queued,
    /// it runs even when the caller stops waiting. The UI hears nothing of
    /// it.
    ///
    /// `write` must not panic, which would fail the whole batch, nor change
    /// a session's deleted mark or account: the batch reads each once. Never
    /// call it from ingest's task or a hook, which would wait for itself.
    ///
    /// # Errors
    ///
    /// [`IngestError`]. Nothing of it is stored then.
    pub(crate) async fn write_in_order(
        &self,
        session: SessionKey,
        write: impl FnOnce(&WriteConn<'_>) -> Result<(), StoreError> + Send + Sync + 'static,
    ) -> Result<bool, IngestError> {
        let ran = Arc::new(AtomicBool::new(false));
        let work = Work {
            session,
            // A write never reads it.
            origin: Origin::Initial,
            account: None,
            what: What::Write {
                write: Box::new(write),
                ran: Arc::clone(&ran),
            },
        };
        let (reply, answer) = oneshot::channel();
        let item = Item {
            work,
            reply: Some(reply),
        };
        self.queue
            .send(item)
            .await
            .map_err(|_| IngestError::Stopped)?;
        answer.await.unwrap_or(Err(IngestError::Stopped))?;
        // Set in the transaction, which is committed once the answer is Ok.
        Ok(ran.load(Ordering::Acquire))
    }

    /// Stores a page of messages from REST, and returns the rows that are new
    /// or changed once it is committed. A message without an id that can name
    /// it is left out; an empty page waits for what was queued before it.
    /// Once queued, the page is stored even when the caller stops waiting. A
    /// page of a session that was deleted meanwhile stores nothing (spec
    /// M2-03b). Each new row sorts over its chat's rows of its second
    /// ([`Place::Above`]).
    ///
    /// # Errors
    ///
    /// [`IngestError`]. Nothing of the page is stored then.
    pub async fn page(
        &self,
        session: SessionKey,
        engine: Engine,
        origin: Origin,
        messages: Vec<WaMessage>,
    ) -> Result<Vec<Ingested>, IngestError> {
        self.queue_page(session, engine, origin, Place::Above, messages)
            .await
    }

    /// [`Ingest::page`] for a page of older history, newest first, as WAHA
    /// sends it, stored as [`Origin::History`]: each new row sorts under
    /// its chat's rows of its second, so they keep the page's order among
    /// themselves ([`Place::Below`]; spec M3-06e, R1).
    ///
    /// # Errors
    ///
    /// [`IngestError`]. Nothing of the page is stored then.
    pub(crate) async fn older_page(
        &self,
        session: SessionKey,
        engine: Engine,
        messages: Vec<WaMessage>,
    ) -> Result<Vec<Ingested>, IngestError> {
        self.queue_page(session, engine, Origin::History, Place::Below, messages)
            .await
    }

    /// Queues a page whose new rows sort at `place`, and waits for it.
    async fn queue_page(
        &self,
        session: SessionKey,
        engine: Engine,
        origin: Origin,
        place: Place,
        messages: Vec<WaMessage>,
    ) -> Result<Vec<Ingested>, IngestError> {
        let messages = prepare(&session, engine, messages);
        let work = Work {
            session,
            origin,
            account: None,
            what: What::Messages { messages, place },
        };
        let (reply, answer) = oneshot::channel();
        let item = Item {
            work,
            reply: Some(reply),
        };
        self.queue
            .send(item)
            .await
            .map_err(|_| IngestError::Stopped)?;
        answer.await.unwrap_or(Err(IngestError::Stopped))
    }
}

/// The engine an envelope names: its environment's, else its own (like the
/// server's row, `servers::pump`).
fn engine_of(engine: Option<Engine>, environment: Option<&WahaEnvironment>) -> Engine {
    environment
        .map(|environment| environment.engine)
        .filter(|engine| *engine != Engine::Unknown)
        .or(engine)
        .unwrap_or(Engine::Unknown)
}

// ---- What is queued ------------------------------------------------------------

/// What [`Ingest::page`] and [`Ingest::write_in_order`] wait for.
type Reply = oneshot::Sender<Result<Vec<Ingested>, IngestError>>;

/// One event, page or write, and who waits for it.
struct Item {
    work: Work,
    reply: Option<Reply>,
}

/// One event, page or write, read and ready for the writer.
struct Work {
    session: SessionKey,
    origin: Origin,
    /// The account the event came for. `None` for a page.
    account: Option<MeInfo>,
    what: What,
}

impl Work {
    /// How much of a batch it takes.
    fn size(&self) -> usize {
        match &self.what {
            What::Messages { messages, .. } => messages.len().max(1),
            What::Group { .. } | What::Patch { .. } | What::Write { .. } => 1,
        }
    }
}

enum What {
    /// Messages, in the order they came, and where their new rows sort.
    Messages {
        messages: Vec<Prepared>,
        place: Place,
    },
    /// A change of a group (R6; spec M3-22, R4).
    Group { id: ChatId, change: GroupChange },
    /// A change to a stored message, from a server of `engine`.
    Patch { patch: Patch, engine: Engine },
    /// A caller's write ([`Ingest::write_in_order`]), and where to say that
    /// it ran.
    Write {
        write: OrderedWrite,
        ran: Arc<AtomicBool>,
    },
}

/// What a group event says (spec M3-22, R4).
enum GroupChange {
    /// `group.v2.join`: the account is in the group, which is as this says:
    /// the whole group when it has a subject, else only what it carries.
    Join {
        fields: GroupFields,
        /// The members, when sent.
        members: Option<Vec<GroupParticipant>>,
    },
    /// `group.v2.leave`: the account left, or was removed, at `at` (Unix
    /// seconds).
    Leave { at: i64 },
    /// `group.v2.update`: the fields that changed.
    Update { fields: GroupFields },
    /// `group.v2.participants`: members changed at `at`, which its system
    /// row tells (R6).
    Members {
        change: ParticipantChange,
        members: Vec<GroupParticipant>,
        at: i64,
        row: Box<Prepared>,
    },
}

impl GroupChange {
    /// The members it names, with their pairs of ids.
    fn members(&self) -> &[GroupParticipant] {
        match self {
            Self::Join {
                members: Some(members),
                ..
            }
            | Self::Members { members, .. } => members,
            _ => &[],
        }
    }
}

/// A caller's write that runs in order with the queue. `Sync`, as a batch
/// is borrowed across an await before its write.
type OrderedWrite = Box<dyn FnOnce(&WriteConn<'_>) -> Result<(), StoreError> + Send + Sync>;

/// A message that patches wait for, to ask the session's server for once
/// the batch's write is done (spec M3-05, R9).
pub(crate) struct FetchRequest {
    /// The session whose server is asked.
    pub(crate) session: SessionKey,
    /// The engine of the event that asked: what the fetched message is read
    /// with.
    pub(crate) engine: Engine,
    /// How the server is asked.
    pub(crate) route: Route,
}

/// One message, read from its payload. The ids aren't canonical yet: that
/// happens in the write, which sees the aliases as they are then.
struct Prepared {
    id: MessageId,
    chat: ChatId,
    sender: Option<ChatId>,
    ts: i64,
    kind: MessageKind,
    body: Option<String>,
    has_media: bool,
    quoted_msg_id: Option<String>,
    quoted_body: Option<String>,
    ack: Option<Ack>,
    source: Option<String>,
    extra_json: Option<String>,
    raw_json: Option<String>,
    /// The sender's `@lid` and phone id, when the payload names both (#66).
    pair: Option<(ChatId, ChatId)>,
}

/// The messages that have an id that can name them, in order.
fn prepare(session: &SessionKey, engine: Engine, messages: Vec<WaMessage>) -> Vec<Prepared> {
    let total = messages.len();
    let prepared: Vec<Prepared> = messages
        .into_iter()
        .filter_map(|message| Prepared::of(engine, message))
        .collect();
    let skipped = total - prepared.len();
    if skipped > 0 {
        tracing::debug!(server = %session.server, skipped, "messages without a usable id were left out");
    }
    prepared
}

impl Prepared {
    /// `None` when the message's id can't name it.
    fn of(engine: Engine, message: WaMessage) -> Option<Self> {
        let id = full_id(&message)?;
        let chat = id.chat().clone();
        let from_me = id.from_me();
        // R2: the group sender is `participant`, else `author`, else the one
        // the id names. Without one, an incoming message is the chat's own
        // only where research says so: in a direct chat, and in a channel,
        // whose posts have no `participant` or `author` (research channels
        // §3.5). A group or a status without one has no known sender.
        let named = [message.participant.as_deref(), message.author.as_deref()];
        let group_sender = named
            .into_iter()
            .flatten()
            .find_map(|sender| ChatId::parse(sender).ok())
            .or_else(|| id.participant().cloned())
            .and_then(|sender| without_device(&sender));
        let chat_is_sender = !from_me && chat_writes_alone(&chat);
        let sender = group_sender.or_else(|| chat_is_sender.then(|| chat.clone()));
        let kind = kinds::infer(engine, &message);
        let pair = sender_lid_pair(&message);
        let extra_json = extra_json(&message);
        // The payload as it was decoded: `_data` stays as sent.
        let raw_json = serde_json::to_string(&message).ok();
        // R5: the quoted message's bare id when there is one, and always its
        // text, so the quote renders without it.
        let (quoted_msg_id, quoted_body) = match message.reply_to {
            Some(reply) => (reply.id.filter(|id| !id.is_empty()), reply.body),
            None => (None, None),
        };
        Some(Self {
            id,
            chat,
            sender,
            ts: message.timestamp,
            kind,
            body: message.body,
            has_media: message.has_media,
            quoted_msg_id,
            quoted_body,
            ack: message.ack,
            source: message.source,
            extra_json,
            raw_json,
            pair,
        })
    }
}

/// Whether everything the other side sends in this chat comes from the chat
/// itself: a person's direct chat, or a channel.
fn chat_writes_alone(chat: &ChatId) -> bool {
    match chat {
        ChatId::Contact(_) | ChatId::Lid(_) | ChatId::Newsletter(_) => true,
        ChatId::Group(_) | ChatId::Status | ChatId::Broadcast(_) => false,
    }
}

/// The message's full id. When `id` is only the bare id, the chat is `to` for
/// one's own message and `from` otherwise (R2).
pub(super) fn full_id(message: &WaMessage) -> Option<MessageId> {
    if let Ok(id) = MessageId::parse(&message.id) {
        return Some(id);
    }
    let from_me = message.from_me?;
    let chat = if from_me { &message.to } else { &message.from };
    let chat = ChatId::parse(chat.as_deref()?).ok()?;
    MessageId::parse(&format!("{from_me}_{chat}_{}", message.id)).ok()
}

/// `location` and `vCards` as sent, for #79 to read.
fn extra_json(message: &WaMessage) -> Option<String> {
    let cards = message.v_cards.as_ref().filter(|cards| !cards.is_empty());
    let extra = match (&message.location, cards) {
        (None, None) => return None,
        (Some(location), None) => json!({ "location": location }),
        (None, Some(cards)) => json!({ "vCards": cards }),
        (Some(location), Some(cards)) => json!({ "location": location, "vCards": cards }),
    };
    Some(sorted_json(extra))
}

/// JSON text with every object's keys sorted, so the same value is the same
/// text whether or not a crate in the build turns serde_json's
/// `preserve_order` on (as `sessions::resync` does).
pub(super) fn sorted_json(mut value: serde_json::Value) -> String {
    value.sort_all_objects();
    value.to_string()
}

/// A change of the group the event names by `id`.
fn group(id: &str, change: GroupChange) -> Option<What> {
    let id = ChatId::parse(id).ok()?;
    Some(What::Group { id, change })
}

/// What a `GroupInfo` says, as the cache keeps it: each field it carries.
fn fields_of(group: &GroupInfo) -> GroupFields {
    GroupFields {
        subject: group.subject.clone(),
        description: group.description.clone(),
        owner: None,
        invite: group.invite.clone(),
        settings: GroupSettings {
            members_can_send_messages: group.members_can_send_messages,
            members_can_add_new_member: group.members_can_add_new_member,
            new_members_approval_required: group.new_members_approval_required,
        },
    }
}

/// The system row for a change of a group's members (R6), or `None` for a
/// change this build doesn't know. Its id comes from what it says, so an exact
/// repeat is the same row.
fn system(change: GroupParticipantsEvent, sent_at: i64) -> Option<Prepared> {
    let action = match change.change {
        ParticipantsChange::Join => "join",
        ParticipantsChange::Leave => "leave",
        ParticipantsChange::Promote => "promote",
        ParticipantsChange::Demote => "demote",
        ParticipantsChange::Unknown(_) => return None,
    };
    let group = ChatId::parse(&change.group.id).ok()?;
    let ts = change.timestamp.unwrap_or(sent_at);
    let id = system_id(&group, action, ts, &change.participants)?;
    let participants: Vec<_> = change
        .participants
        .iter()
        .map(|member| json!({ "id": member.id, "pn": member.pn }))
        .collect();
    let extra = json!({ "action": action, "participants": participants });
    Some(Prepared {
        id,
        chat: group,
        sender: None,
        ts,
        kind: MessageKind::System,
        body: None,
        has_media: false,
        quoted_msg_id: None,
        quoted_body: None,
        ack: None,
        source: None,
        extra_json: Some(sorted_json(extra)),
        raw_json: None,
        pair: None,
    })
}

/// `false_{group}_sl-{action}-{ts}-{digest}`: the digest is of the action,
/// the time and the members' ids, sorted. Research shows WhatsApp's own ids
/// as letters and digits (`3EB0…`), so the `sl-` and the dashes keep this one
/// apart from theirs.
fn system_id(
    group: &ChatId,
    action: &str,
    ts: i64,
    participants: &[GroupParticipant],
) -> Option<MessageId> {
    let mut ids: Vec<&str> = participants
        .iter()
        .map(|member| member.id.as_str())
        .collect();
    ids.sort_unstable();
    let digest = Sha256::digest(format!("{action}\n{ts}\n{}", ids.join("\n")));
    let digest: String = digest
        .iter()
        .take(8)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    MessageId::parse(&format!("false_{group}_sl-{action}-{ts}-{digest}")).ok()
}

// ---- The task ------------------------------------------------------------------

struct Worker {
    changes: Changes,
    normalizer: Normalizer,
    /// The caller's hooks, which run after the waiting patches applied.
    hooks: Arc<[Arc<dyn TxHook>]>,
    pending: Arc<Pending>,
    fetch: Option<Arc<dyn Fetch>>,
    /// The fetches of messages that patches wait for, asking or waiting for
    /// their turn. They are the task's own: when it stops, they are aborted.
    fetching: JoinSet<()>,
    /// Each server's turns to be asked: [`FETCHES_PER_SERVER`] at once.
    turns: HashMap<ServerId, Arc<Semaphore>>,
    /// The task's own queue, for the messages it fetches. Weak, so the task
    /// still stops once every [`Ingest`] is dropped.
    queue: mpsc::WeakSender<Item>,
    signals: broadcast::Sender<Ingested>,
    /// A hold on the next batch, in tests ([`Ingest::hold_next_batch`]).
    #[cfg(test)]
    hold: Arc<std::sync::Mutex<Option<BatchHold>>>,
}

impl Worker {
    async fn run(mut self, mut queue: mpsc::Receiver<Item>) {
        // An item that came while a test held the batch before it.
        let mut next: Option<Item> = None;
        loop {
            let first = match next.take() {
                Some(item) => item,
                None => match queue.recv().await {
                    Some(item) => item,
                    None => break,
                },
            };
            let mut size = first.work.size();
            let mut batch = vec![first];
            let window = sleep_until(Instant::now() + WINDOW);
            tokio::pin!(window);
            while size < MAX_MESSAGES {
                tokio::select! {
                    biased;
                    item = queue.recv() => match item {
                        Some(item) => {
                            size += item.work.size();
                            batch.push(item);
                        }
                        None => break,
                    },
                    () = &mut window => break,
                }
            }
            #[cfg(test)]
            {
                next = self.held(&mut queue).await;
            }
            self.ingest(batch).await;
            // Forget the fetches that are done.
            while let Some(done) = self.fetching.try_join_next() {
                if let Err(error) = done
                    && error.is_panic()
                {
                    tracing::warn!("a fetch of a message that patches wait for panicked");
                }
            }
        }
    }

    /// Waits while a test holds the batch that was just cut
    /// ([`Ingest::hold_next_batch`]). Returns an item that was queued
    /// meanwhile, for the next batch.
    #[cfg(test)]
    async fn held(&self, queue: &mut mpsc::Receiver<Item>) -> Option<Item> {
        let hold = self
            .hold
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()?;
        let _ = hold.held.send(());
        tokio::select! {
            _ = hold.release => None,
            item = queue.recv() => item,
        }
    }

    /// Writes one batch, then publishes what it stored and answers whoever
    /// waits.
    async fn ingest(&mut self, batch: Vec<Item>) {
        let (works, replies): (Vec<Work>, Vec<Option<Reply>>) = batch
            .into_iter()
            .map(|item| (item.work, item.reply))
            .unzip();
        self.learn_pairs(&works).await;
        let hooks = Arc::clone(&self.hooks);
        let pending = Arc::clone(&self.pending);
        let stored = self
            .changes
            .write(move |conn| write_batch(conn, works, &hooks, &pending))
            .await;
        // The fetches go either way: the patches that asked for them wait
        // on, even when the batch's write failed.
        let (results, fetches) = match stored {
            Ok(results) => {
                // What the batch applied of the waiting patches is stored.
                let fetches = self.pending.commit();
                let results = results
                    .into_iter()
                    .map(|result| result.map_err(IngestError::from))
                    .collect();
                (results, fetches)
            }
            Err(error) => {
                // Nothing of the batch is stored: the patches it applied wait
                // again.
                let fetches = self.pending.rollback();
                tracing::warn!(%error, "an ingest batch was not stored");
                let error = IngestError::from(error);
                (vec![Err(error); replies.len()], fetches)
            }
        };
        for request in fetches {
            self.fetch(request);
        }
        for (result, reply) in results.into_iter().zip(replies) {
            match &result {
                Ok(signals) => {
                    for signal in signals {
                        // Nobody may listen.
                        let _ = self.signals.send(signal.clone());
                    }
                }
                Err(error) if reply.is_none() => {
                    tracing::warn!(%error, "an event was not stored");
                }
                Err(_) => {}
            }
            if let Some(reply) = reply {
                // The caller may have stopped waiting.
                let _ = reply.send(result);
            }
        }
    }

    /// Asks the session's server for a message that patches wait for, in a
    /// task of its own once the server has a free turn, and stores what
    /// comes as a page of [`Origin::History`], whose write applies them
    /// (spec M3-05, R9).
    fn fetch(&mut self, request: FetchRequest) {
        let Some(fetch) = &self.fetch else {
            return;
        };
        let fetch = Arc::clone(fetch);
        let FetchRequest {
            session,
            engine,
            route,
        } = request;
        let turns = self
            .turns
            .entry(session.server)
            .or_insert_with(|| Arc::new(Semaphore::new(FETCHES_PER_SERVER)));
        let turns = Arc::clone(turns);
        let (queue, signals) = (self.queue.clone(), self.signals.clone());
        let task = async move {
            let fetched = {
                // Never closed: the semaphore is only ever dropped.
                let Ok(_turn) = turns.acquire().await else {
                    return;
                };
                fetch.message(session.clone(), route).await
            };
            let Some(message) = fetched else {
                return;
            };
            // Gone when the app is shutting down.
            let Some(queue) = queue.upgrade() else {
                return;
            };
            let ingest = Ingest {
                queue,
                signals,
                #[cfg(test)]
                hold: Arc::default(),
            };
            let server = session.server;
            if let Err(error) = ingest
                .page(session, engine, Origin::History, vec![message])
                .await
            {
                tracing::warn!(%server, %error, "a fetched message was not stored");
            }
        };
        self.fetching.spawn(task.in_current_span());
    }

    /// Learns the pairs of ids that payloads carry (#66, R3), before the
    /// batch files anything under them. All of a session's pairs go in one
    /// call, so one read and at most one write: each write waits for the
    /// store's batch window, and everything queued here waits with it.
    async fn learn_pairs(&self, works: &[Work]) {
        let mut sessions: Vec<(&SessionKey, Vec<(ChatId, ChatId)>)> = Vec::new();
        for work in works {
            let pairs: Vec<_> = match &work.what {
                What::Messages { messages, .. } => messages
                    .iter()
                    .filter_map(|message| message.pair.clone())
                    .collect(),
                // A group's members carry theirs (spec M3-22, R3).
                What::Group { change, .. } => people::pairs(change.members()),
                What::Patch { .. } | What::Write { .. } => continue,
            };
            match sessions
                .iter_mut()
                .find(|(session, _)| *session == &work.session)
            {
                Some((_, known)) => known.extend(pairs),
                None => sessions.push((&work.session, pairs)),
            }
        }
        for (session, pairs) in sessions {
            if pairs.is_empty() {
                continue;
            }
            let learned = self
                .normalizer
                .learn_aliases(session, pairs, AliasSource::Payload)
                .await;
            if let Err(error) = learned {
                let server = session.server;
                tracing::warn!(%server, %error, "senders' two ids were not learned");
            }
        }
    }
}

// ---- The write -----------------------------------------------------------------

/// What one event, page or write stored.
type Stored = Result<Vec<Ingested>, StoreError>;

/// Stores a batch, each event, page or write in a savepoint of its own, and
/// returns what each stored, with the UI's events: the batch's own, then the
/// hooks' ([`TxHook::after_batch`]). What the waiting patches did in a
/// savepoint that is rolled back is undone with it. When the whole write fails,
/// [`Worker::ingest`] undoes what they did in all of it.
fn write_batch(
    conn: &WriteConn<'_>,
    works: Vec<Work>,
    hooks: &[Arc<dyn TxHook>],
    pending: &Pending,
) -> Result<(Vec<Stored>, Vec<UiEvent>), StoreError> {
    let mut batch = Batch::default();
    let mut results = Vec::with_capacity(works.len());
    for work in works {
        let mut part = Touched::default();
        pending.begin();
        let stored = conn.savepoint(|conn| batch.store(conn, work, hooks, pending, &mut part));
        if stored.is_ok() {
            batch.touched.add(part);
        } else {
            pending.undo();
        }
        results.push(stored);
    }
    batch.touched.patched.extend(pending.take_changed());
    let mut events = batch.touched.events(conn)?;
    for hook in hooks {
        events.extend(hook.after_batch(conn)?);
    }
    Ok((results, events))
}

/// What a batch has seen so far.
#[derive(Default)]
struct Batch {
    /// Whether a session was deleted. Nothing in the batch changes it.
    deleted: HashMap<SessionKey, bool>,
    /// Whether an account is the session's, by session and account id.
    accounts: HashMap<(SessionKey, String), bool>,
    touched: Touched,
}

/// The rows the UI hears about. [`Touched::events`] reads each row once, as
/// the batch leaves it, and lists them by pk.
#[derive(Default)]
struct Touched {
    messages: Vec<(SessionKey, MessageId)>,
    /// The messages that patches changed (spec M3-05, R10).
    patched: Vec<(SessionKey, MessageId)>,
    chats: Vec<ChatRef>,
}

impl Touched {
    fn add(&mut self, other: Self) {
        self.messages.extend(other.messages);
        self.patched.extend(other.patched);
        self.chats.extend(other.chats);
    }

    /// The rows as they are at the end of the batch, after the hooks.
    fn events(self, conn: &WriteConn<'_>) -> Result<Vec<UiEvent>, StoreError> {
        let mut seen = HashSet::new();
        let mut messages = BTreeMap::new();
        for (session, id) in self.messages {
            if seen.insert((session.clone(), id.clone()))
                && let Some(row) = messages::get(conn, &session, &id)?
            {
                messages.insert(row.pk, row);
            }
        }
        let mut seen = HashSet::new();
        let mut patched = BTreeMap::new();
        for (session, id) in self.patched {
            if seen.insert((session.clone(), id.clone()))
                && let Some(row) = messages::get(conn, &session, &id)?
            {
                let reactions = reactions::list(conn, row.pk)?;
                patched.insert(row.pk, (row, reactions));
            }
        }
        let mut seen = HashSet::new();
        let mut chats: BTreeMap<_, StoredChat> = BTreeMap::new();
        for chat in self.chats {
            if seen.insert(chat.clone())
                && let Some(row) = chats::get(conn, &chat.session, &chat.chat_id)?
            {
                chats.insert(row.pk, row);
            }
        }
        let mut events = Vec::new();
        if !messages.is_empty() {
            let messages = messages.into_values().collect();
            events.push(UiEvent::MessagesUpsert { messages });
        }
        for (message, reactions) in patched.into_values() {
            events.push(UiEvent::MessagePatch { message, reactions });
        }
        if !chats.is_empty() {
            let chats = chats.into_values().collect();
            events.push(UiEvent::ChatsUpsert { chats });
        }
        Ok(events)
    }
}

impl Batch {
    /// Stores one event or page.
    fn store(
        &mut self,
        conn: &WriteConn<'_>,
        work: Work,
        hooks: &[Arc<dyn TxHook>],
        pending: &Pending,
        touched: &mut Touched,
    ) -> Result<Vec<Ingested>, StoreError> {
        let Work {
            session,
            origin,
            account,
            what,
        } = work;
        if self.is_deleted(conn, &session)? {
            let server = session.server;
            tracing::debug!(%server, "what came for a deleted session was left out");
            return Ok(Vec::new());
        }
        if let Some(me) = account
            && !self.is_current(conn, &session, &me)?
        {
            let server = session.server;
            tracing::debug!(%server, "an event of an earlier account of a session was left out");
            return Ok(Vec::new());
        }
        match what {
            What::Messages { messages, place } => {
                let mut signals = Vec::new();
                for prepared in messages {
                    let row = new_row(conn, &session, prepared)?;
                    let at = Arrival { origin, place };
                    let stored = store_message(conn, row, at, pending, hooks, touched)?;
                    signals.extend(stored);
                }
                Ok(signals)
            }
            What::Group { id, change } => {
                let at = Arrival {
                    origin,
                    place: Place::Above,
                };
                let context = Context {
                    pending,
                    hooks,
                    touched,
                };
                store_group_change(conn, &session, &id, change, at, context)
            }
            What::Patch { patch, engine } => {
                store_patch(conn, session, patch, engine, pending, touched)?;
                Ok(Vec::new())
            }
            What::Write { write, ran } => {
                write(conn)?;
                ran.store(true, Ordering::Release);
                Ok(Vec::new())
            }
        }
    }

    fn is_deleted(
        &mut self,
        conn: &WriteConn<'_>,
        session: &SessionKey,
    ) -> Result<bool, StoreError> {
        if let Some(known) = self.deleted.get(session) {
            return Ok(*known);
        }
        let deleted = sessions::is_deleted(conn, session)?;
        self.deleted.insert(session.clone(), deleted);
        Ok(deleted)
    }

    fn is_current(
        &mut self,
        conn: &WriteConn<'_>,
        session: &SessionKey,
        me: &MeInfo,
    ) -> Result<bool, StoreError> {
        let key = (session.clone(), me.id.clone());
        if let Some(known) = self.accounts.get(&key) {
            return Ok(*known);
        }
        let current = is_current_account(conn, session, me)?;
        self.accounts.insert(key, current);
        Ok(current)
    }
}

/// The row a prepared message is, with its chat and sender canonical (R2).
fn new_row(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    prepared: Prepared,
) -> Result<Message, StoreError> {
    let chat_id = aliases::canonical(conn, session, &prepared.chat)?;
    let sender_id = prepared
        .sender
        .map(|sender| aliases::canonical(conn, session, &sender))
        .transpose()?;
    Ok(Message {
        session: session.clone(),
        chat_id,
        id: prepared.id,
        temp_id: None,
        sender_id,
        ts: prepared.ts,
        kind: prepared.kind.as_str().to_owned(),
        body: prepared.body,
        has_media: prepared.has_media,
        media_hash: None,
        quoted_msg_id: prepared.quoted_msg_id,
        quoted_body: prepared.quoted_body,
        ack: prepared.ack,
        edited_at: None,
        revoked: false,
        source: prepared.source,
        extra_json: prepared.extra_json,
        raw_json: prepared.raw_json,
    })
}

/// Where a message came from, and where its row sorts if it is new.
#[derive(Clone, Copy)]
struct Arrival {
    origin: Origin,
    place: Place,
}

/// Stores a message by its `msg_id`, a new row at `at.place`, with its
/// chat's last message and its text in the search index, applies the
/// patches that waited for it, then runs the hooks with the row as those
/// left it. The UI hears the chat when the message or the chat changed, or
/// a hook changed the chat. Returns its signal when the row is new or
/// changed. A changed row takes the payload [`merge`] gives it, and keeps
/// its place.
fn store_message(
    conn: &WriteConn<'_>,
    new: Message,
    at: Arrival,
    pending: &Pending,
    hooks: &[Arc<dyn TxHook>],
    touched: &mut Touched,
) -> Result<Option<Ingested>, StoreError> {
    let Arrival { origin, place } = at;
    let stored = messages::get(conn, &new.session, &new.id)?;
    let (row, inserted, changed) = match stored {
        None => {
            let MessageCursor { pk, ord, .. } = messages::upsert_at(conn, &new, place)?;
            search::index_body(conn, pk, new.body.as_deref())?;
            let row = StoredMessage {
                pk,
                ord,
                message: new,
            };
            (row, true, true)
        }
        Some(stored) => {
            let mut merged = merge(&stored.message, new);
            // A copy that differs only in its payload changes nothing: the
            // REST copy of a message from the socket has no `source`, and
            // its engine data can differ. The payload stored first stays.
            let payload = std::mem::replace(&mut merged.raw_json, stored.message.raw_json.clone());
            if merged == stored.message {
                (stored, false, false)
            } else {
                merged.raw_json = payload;
                let pk = messages::upsert(conn, &merged)?;
                if merged.body != stored.message.body {
                    search::index_body(conn, pk, merged.body.as_deref())?;
                }
                let row = StoredMessage {
                    pk,
                    ord: stored.ord,
                    message: merged,
                };
                (row, false, true)
            }
        }
    };
    let chat_changed = bump_chat(conn, &row)?;
    // A waiting edit or revoke changes the row: the hooks get it as it is
    // now (spec M3-05).
    let row = if pending.apply_waiting(conn, &row)? {
        let patched = messages::get(conn, &row.message.session, &row.message.id)?;
        patched.unwrap_or(row)
    } else {
        row
    };
    let mut hook_changed_chat = false;
    for hook in hooks {
        hook_changed_chat |= hook.after_upsert(conn, &row, inserted, origin)?;
    }
    let message = row.message;
    let chat = ChatRef {
        session: message.session.clone(),
        chat_id: message.chat_id,
    };
    if chat_changed || changed || hook_changed_chat {
        touched.chats.push(chat.clone());
    }
    if !changed {
        return Ok(None);
    }
    touched.messages.push((message.session, message.id));
    Ok(Some(Ingested {
        pk: row.pk,
        chat,
        inserted,
        origin,
    }))
}

/// A stored message as a new copy of it makes it (R4). The ack never goes
/// down, a revoke stays, and so does an edit the app knows about, unless the
/// copy is a newer edit. A revoked or edited row keeps its text and its own
/// payload (`raw_json`), since the copy's holds the text from before. A
/// revoked row whose text is gone gets none of its content back, as when two
/// chats merge (M3-03): not its kind, media flag, quote or `extra_json`.
/// What the copy leaves out keeps its stored value, and so do the app's own
/// columns.
fn merge(stored: &Message, new: Message) -> Message {
    let ack = match (stored.ack, new.ack) {
        (Some(stored), Some(new)) => Some(stored.merge(new)),
        (stored, new) => new.or(stored),
    };
    let unknown = new.kind == MessageKind::Unknown.as_str();
    let mut merged = Message {
        temp_id: stored.temp_id.clone(),
        media_hash: stored.media_hash.clone(),
        sender_id: new.sender_id.or_else(|| stored.sender_id.clone()),
        kind: if unknown {
            stored.kind.clone()
        } else {
            new.kind
        },
        // Text goes only by an edit or a revoke (#68).
        body: new.body.or_else(|| stored.body.clone()),
        has_media: new.has_media || stored.has_media,
        quoted_msg_id: new.quoted_msg_id.or_else(|| stored.quoted_msg_id.clone()),
        quoted_body: new.quoted_body.or_else(|| stored.quoted_body.clone()),
        ack,
        revoked: new.revoked || stored.revoked,
        source: new.source.or_else(|| stored.source.clone()),
        extra_json: new.extra_json.or_else(|| stored.extra_json.clone()),
        raw_json: new.raw_json.or_else(|| stored.raw_json.clone()),
        ..new
    };
    let keeps_edit = stored
        .edited_at
        .is_some_and(|edited| merged.edited_at.is_none_or(|new| new < edited));
    if stored.revoked || keeps_edit {
        merged.body = stored.body.clone();
        merged.edited_at = stored.edited_at;
        merged.raw_json = stored.raw_json.clone();
    }
    if stored.revoked && is_blank(stored.body.as_deref()) {
        // Deleted for everyone, and the text is gone. No column that can
        // hold it, its media or what it quoted may bring that back.
        merged.kind = stored.kind.clone();
        merged.has_media = stored.has_media;
        merged.quoted_msg_id = stored.quoted_msg_id.clone();
        merged.quoted_body = stored.quoted_body.clone();
        merged.extra_json = stored.extra_json.clone();
    }
    merged
}

/// Whether a text column holds no text: NULL, or an empty string.
fn is_blank(text: Option<&str>) -> bool {
    text.is_none_or(str::is_empty)
}

/// Makes the message its chat's last one when it is the newest, by the
/// order the thread shows, `(ts, ord, pk)`, and adds the chat when there is
/// none. Returns whether the chat changed.
fn bump_chat(conn: &WriteConn<'_>, row: &StoredMessage) -> Result<bool, StoreError> {
    let message = &row.message;
    let chat = match chats::get(conn, &message.session, &message.chat_id)? {
        None => Chat {
            last_msg_pk: Some(row.pk),
            last_ts: message.ts,
            ..new_chat(&message.session, message.chat_id.clone())
        },
        Some(stored) => {
            // The last message sorts where it is stored (spec M3-06e, R2),
            // which matters only in its second. One that isn't stored sorts
            // at 0, as it did by row id; a chat that names none, from its
            // overview, has only its time.
            let last = match stored.chat.last_msg_pk {
                Some(pk) => {
                    let ord = if message.ts == stored.chat.last_ts {
                        messages::cursor_of(conn, pk)?.map_or(0, |cursor| cursor.ord)
                    } else {
                        0
                    };
                    MessageCursor {
                        ts: stored.chat.last_ts,
                        ord,
                        pk,
                    }
                }
                None => MessageCursor {
                    ts: stored.chat.last_ts,
                    ord: i64::MIN,
                    pk: MessagePk::new(i64::MIN),
                },
            };
            if row.cursor() <= last {
                return Ok(false);
            }
            Chat {
                last_msg_pk: Some(row.pk),
                last_ts: message.ts,
                ..stored.chat
            }
        }
    };
    chats::upsert(conn, &chat)?;
    Ok(true)
}

/// Applies a patch to its message, or keeps it waiting for the message, and
/// asks for the message when it is the first that can (spec M3-05, R8, R9).
fn store_patch(
    conn: &WriteConn<'_>,
    session: SessionKey,
    patch: Patch,
    engine: Engine,
    pending: &Pending,
    touched: &mut Touched,
) -> Result<(), StoreError> {
    match patches::apply(conn, &session, &patch)? {
        Outcome::Changed(id) => touched.patched.push((session, id)),
        Outcome::Unchanged => {}
        Outcome::Missing => {
            let request = patch.route(engine).map(|route| FetchRequest {
                session: session.clone(),
                engine,
                route,
            });
            pending.add(&session, patch, request);
        }
    }
    Ok(())
}

/// What storing a message needs besides the row.
struct Context<'a> {
    pending: &'a Pending,
    hooks: &'a [Arc<dyn TxHook>],
    touched: &'a mut Touched,
}

/// Stores a group event (R6; spec M3-22, R4, R8): the chat and its name, the
/// system row of a member change, and the group's cache, then tells the
/// group's chat. Returns the system row's signal.
fn store_group_change(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    change: GroupChange,
    at: Arrival,
    context: Context<'_>,
) -> Result<Vec<Ingested>, StoreError> {
    let Context {
        pending,
        hooks,
        touched,
    } = context;
    let mut signals = Vec::new();
    match change {
        GroupChange::Join { fields, members } => {
            store_group(conn, session, id, fields.subject.clone(), touched)?;
            // The whole group: what it no longer has goes (fix round 2, M2).
            // GroupInfo always has a subject; a join without one isn't
            // whole, and keeps what it doesn't carry (review of fix round 2,
            // Low 2).
            let how = if fields.subject.is_some() {
                InfoWrite::Replace
            } else {
                InfoWrite::Patch
            };
            groups_repo::upsert_info(conn, session, id, &fields, how, None)?;
            if let Some(members) = members.filter(|members| !members.is_empty()) {
                let members: Vec<_> = members.iter().map(people::participant).collect();
                groups_repo::replace_participants(conn, session, id, &members)?;
            }
            groups_repo::set_left(conn, session, id, None)?;
        }
        GroupChange::Leave { at } => {
            groups_repo::set_left(conn, session, id, Some(at))?;
            // As an own leave in `group.v2.participants` does (fix round 2,
            // L4).
            people::drop_own_members(conn, session, id)?;
        }
        GroupChange::Update { fields } => {
            // Only a new subject changes the chat's name.
            if fields.subject.is_some() {
                store_group(conn, session, id, fields.subject.clone(), touched)?;
            }
            groups_repo::upsert_info(conn, session, id, &fields, InfoWrite::Patch, None)?;
        }
        GroupChange::Members {
            change,
            members,
            at: when,
            row,
        } => {
            let row = new_row(conn, session, *row)?;
            signals.extend(store_message(conn, row, at, pending, hooks, touched)?);
            let stored: Vec<_> = members.iter().map(people::participant).collect();
            groups_repo::apply_participants(conn, session, id, change, &stored)?;
            // WAHA can repeat them (research contacts gotcha 13): each write
            // is the same again.
            let own = people::own_in(conn, session, &members)?;
            match (change, own) {
                (_, people::Own::Absent) => {}
                // Each out also drops the account's rows by its own ids, which
                // the event may name another way (review of fix round 3, L-4).
                (ParticipantChange::Leave, _) => {
                    groups_repo::set_left(conn, session, id, Some(when))?;
                    people::drop_own_members(conn, session, id)?;
                }
                (ParticipantChange::Join, people::Own::Member) => {
                    groups_repo::set_left(conn, session, id, None)?;
                }
                // A join that comes as `left` is out: it records a leave
                // unless one is stored (fix round 3, M1).
                (ParticipantChange::Join, people::Own::Left) => {
                    groups_repo::mark_left(conn, session, id, when)?;
                    people::drop_own_members(conn, session, id)?;
                }
                (ParticipantChange::Promote | ParticipantChange::Demote, _) => {}
            }
        }
    }
    touched.chats.push(ChatRef {
        session: session.clone(),
        chat_id: aliases::canonical(conn, session, id)?,
    });
    Ok(signals)
}

/// Adds a group's chat, or gives it a new name (R6).
fn store_group(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    subject: Option<String>,
    touched: &mut Touched,
) -> Result<(), StoreError> {
    let chat_id = aliases::canonical(conn, session, id)?;
    let chat = match chats::get(conn, session, &chat_id)? {
        None => Chat {
            name: subject,
            ..new_chat(session, chat_id.clone())
        },
        Some(stored) if subject.is_some() && subject != stored.chat.name => Chat {
            name: subject,
            ..stored.chat
        },
        Some(_) => return Ok(()),
    };
    chats::upsert(conn, &chat)?;
    touched.chats.push(ChatRef {
        session: session.clone(),
        chat_id,
    });
    Ok(())
}

/// A chat without messages, name or anything the app keeps.
pub(super) fn new_chat(session: &SessionKey, chat_id: ChatId) -> Chat {
    Chat {
        session: session.clone(),
        chat_id,
        name: None,
        avatar_media: None,
        last_msg_pk: None,
        last_ts: 0,
        unread: 0,
        unread_mentions: 0,
        archived: false,
        pinned: false,
        muted_until: None,
        draft: None,
        raw_json: None,
    }
}
