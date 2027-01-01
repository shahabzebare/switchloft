//! What the core tells the UI (Plan §4.10, `UiEvent`).
//!
//! Only the variants something sends so far. The bridge maps them to its
//! DTOs and coalesces them into batches (#36); each later task adds the
//! variants it needs.
//!
//! One channel carries them all: whoever starts the core makes it, gives its
//! sender to [`Servers`](crate::servers::Servers),
//! [`Normalizer`](crate::normalize::Normalizer) and
//! [`Ingest`](crate::sync::ingest::Ingest), and reads the other end.

#[cfg(test)]
mod tests;

use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use switchloft_store::repo::chats::{self, UnreadTotals};
use switchloft_store::repo::sessions::Session;
use switchloft_store::{ReadConn, Store, StoreError, WriteConn};
use tokio::sync::{RwLock, mpsc, oneshot};
use tracing::Instrument;
use waha_types::{ChatId, SessionKey, SessionStatus, StatusData};

/// A chat's stored row, as [`StoredChat::chat`] has it.
pub use switchloft_store::repo::chats::Chat;
/// A stored chat and its row id, as [`UiEvent::ChatsUpsert`] has it.
pub use switchloft_store::repo::chats::StoredChat;
/// A message's stored row, as [`StoredMessage::message`] has it.
pub use switchloft_store::repo::messages::Message;
/// A message's row id, as [`UiEvent::MessageRemoved`] has it.
pub use switchloft_store::repo::messages::MessagePk;
pub use switchloft_store::repo::messages::StoredMessage;
pub use switchloft_store::repo::reactions::Reaction;
pub use switchloft_store::repo::servers::Server;

use crate::inbox::MessageRef;
use crate::media::MediaVariant;
use crate::outbox::Restriction;
use crate::servers::ServerState;
use crate::sync::SyncPhase;

/// One chat of one session. A chat id alone doesn't name a chat: two
/// sessions can talk to the same person.
///
/// **Privacy:** the id holds a phone number. Never log this type's `Debug`
/// output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChatRef {
    /// The session.
    pub session: SessionKey,
    /// The chat in it.
    pub chat_id: ChatId,
}

/// A change the UI shows. It is sent after the change is committed, so a
/// listener that reads the store finds it there.
///
/// No variant holds a secret: not a key, not a session's config, and not
/// what a passkey is signed with.
///
/// **Privacy:** it holds phone numbers, names and drafts. Never log its
/// `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiEvent {
    /// This server is new, or its row, its connection or the number of its
    /// sessions changed.
    ServerChanged {
        /// The server as it is now.
        server: ServerView,
    },
    /// This session is new, more than its status changed, or its unread
    /// totals changed (spec M3-07, R6). When it belongs to another account
    /// than before, its chats are other ones now: a view that shows them reads
    /// them again (spec M1-15b, R2).
    SessionUpsert {
        /// The session as it is stored now, its status included.
        session: SessionView,
    },
    /// This session has a new status or new data for it, and nothing else
    /// changed. The same status again is not a reconnect: WAHA repeats
    /// `WORKING` when a restriction changes (spec M1-15, R4).
    SessionStatus {
        /// The session.
        session: SessionKey,
        /// Its status.
        status: SessionStatus,
        /// What comes with it, like [`SessionView::data`].
        data: StatusData,
        /// When WAHA sent it, like [`SessionView::status_at`].
        status_at: Option<i64>,
    },
    /// This session is gone from its server, or went with it when the server
    /// was removed.
    SessionRemoved {
        /// The session that is gone.
        session: SessionKey,
    },
    /// These chats are new or changed.
    ChatsUpsert {
        /// The chats as they are stored now.
        chats: Vec<StoredChat>,
    },
    /// These messages are new or changed (spec M3-04, R8). Each one is in the
    /// list once.
    MessagesUpsert {
        /// The messages as they are stored now.
        messages: Vec<StoredMessage>,
    },
    /// This message's ticks, text, deletion, reactions or group receipts
    /// changed (spec M3-05, R10). A burst for one message within ingest's
    /// batch window is one of these.
    MessagePatch {
        /// The message as it is stored now.
        message: StoredMessage,
        /// Its reactions, as [`reactions::list`] gives them.
        ///
        /// [`reactions::list`]: switchloft_store::repo::reactions::list
        reactions: Vec<Reaction>,
    },
    /// How this session's sync goes (spec M3-06, R8): sent when its phase
    /// changes, and within a phase at most every 250 ms, but for its last
    /// event, `done == total`, which always comes (spec M3-06b, R3).
    ///
    /// With a `chat`, it is how far paging back through that chat's history
    /// got, for a jump to a date (spec M3-08, R5): the same timing, and the
    /// session's phase stays what it is.
    SyncProgress {
        /// The session.
        session: SessionKey,
        /// The chat whose history is paged for a jump, as the store keeps
        /// its id. `None` for the session's own sync.
        chat: Option<ChatId>,
        /// Its phase now.
        phase: SyncPhase,
        /// How much of the phase is done: chats for a first sync and for a
        /// gap-fill chat by chat, messages for a gap-fill of every chat at
        /// once and for a jump. 0 when a phase starts.
        done: u32,
        /// How much there is to do, in the same unit. 0 while it isn't
        /// known: a gap-fill of every chat and a jump know it only at their
        /// end.
        total: u32,
    },
    /// A message's media file, or one of its variants, is in the cache now
    /// (spec M3-12, R10). An original comes with a [`UiEvent::MessagePatch`]
    /// of its message too. Never a URL: the file is on this computer.
    MediaReady {
        /// The message.
        msg: MessageRef,
        /// Which file.
        variant: MediaVariant,
        /// Where it is: an absolute path.
        path: String,
        /// The original's width in pixels, for an image or a sticker.
        width: Option<u32>,
        /// The original's height in pixels, for an image or a sticker.
        height: Option<u32>,
    },
    /// This chat is gone.
    ChatRemoved {
        /// The chat that is gone.
        chat: ChatRef,
        /// The chat of the same person that its messages are in now. A view
        /// that shows the old one switches to it.
        merged_into: Option<ChatRef>,
    },
    /// This message is gone (spec M4-01): the user cancelled its send
    /// before it went out (R10), or it was a send's row whose message WAHA's
    /// answer named as one stored already, which stays (R4). A view drops
    /// its row.
    MessageRemoved {
        /// The chat it was in.
        chat: ChatRef,
        /// Its row id.
        pk: MessagePk,
    },
    /// WhatsApp refused a send for one of the account's restrictions (spec
    /// M4-01, R7): one event per refused send, which is `FAILED` and is not
    /// sent again by itself. A banner says so, and never suggests a restart
    /// or a logout (Plan §6.5).
    SendRestricted {
        /// The session that sent it.
        session: SessionKey,
        /// Which restriction.
        restriction: Restriction,
        /// When it ends, in Unix seconds, when the session's stored
        /// restriction says: `timeEnforcementEnds` of the timelock,
        /// `cycleEnd` of the capping. `None` otherwise.
        resets_at: Option<i64>,
    },
    /// This chat's messages changed in a way no other event tells: a merge
    /// moved another thread's messages into it, folded copies into its
    /// messages, or filed reactions or receipts in it under another id (spec
    /// M3-03b, R2); or the media cache deleted files of its messages, which
    /// read as not downloaded now, after a lower limit or a clear (spec
    /// M3-13). A view of its messages reads again what it shows.
    ThreadChanged {
        /// The chat.
        chat: ChatRef,
    },
}

/// A server for the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerView {
    /// The stored row.
    ///
    /// **Secrets:** its `key_ref` is for this process only. It never goes to
    /// the UI (Plan §4.10).
    pub server: Server,
    /// Its connection. `None` when nothing has tried to connect it in this
    /// run.
    pub state: Option<ServerState>,
    /// How many sessions it has.
    pub session_count: u32,
}

/// A session for the UI: its stored row without the config, which can hold a
/// proxy password and webhook keys.
///
/// **Privacy:** it identifies the account, and `metadata_json` is free-form
/// user data, which `Debug` prints only as its length. Never log it at
/// `info` or above.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionView {
    /// The server and session name.
    pub key: SessionKey,
    /// The last status WAHA reported.
    pub status: SessionStatus,
    /// What comes with the status: a restriction, why it failed, or the code
    /// to compare with the phone. [`StatusData::None`] for a passkey
    /// challenge, which never leaves Rust, and for data this build can't
    /// type, because it can be anything. The stored row has both.
    pub data: StatusData,
    /// When WAHA sent the status, by the server's clock, in Unix
    /// **milliseconds**. `None` when that isn't known.
    pub status_at: Option<i64>,
    /// The account's `@c.us` id, also while the session is stopped.
    pub me_id: Option<ChatId>,
    /// The account's `@lid` id.
    pub me_lid: Option<ChatId>,
    /// The account's display name.
    pub me_pushname: Option<String>,
    /// The session's metadata, as JSON text.
    pub metadata_json: Option<String>,
    /// The session's color: an index into the six session colors.
    pub color: Option<u8>,
    /// The last activity, in Unix seconds.
    pub last_activity_at: Option<i64>,
    /// Its unread counts, summed over its chats (spec M3-07, R6).
    pub unread: UnreadTotals,
}

impl SessionView {
    /// What the UI may see of a stored session, with its unread totals as
    /// they are stored: one query on the session's chats.
    ///
    /// # Errors
    ///
    /// [`StoreError`] when the totals can't be read.
    pub(crate) fn read(conn: &ReadConn<'_>, row: &Session) -> Result<Self, StoreError> {
        Ok(Self::of(row, chats::unread_totals(conn, &row.key)?))
    }

    /// What the UI may see of a stored session whose unread totals are
    /// `unread`.
    pub(crate) fn of(row: &Session, unread: UnreadTotals) -> Self {
        Self {
            key: row.key.clone(),
            status: row.status.clone(),
            data: shown_data(row),
            status_at: row.status_at,
            me_id: row.me_id.clone(),
            me_lid: row.me_lid.clone(),
            me_pushname: row.me_pushname.clone(),
            metadata_json: row.metadata_json.clone(),
            color: row.color,
            last_activity_at: row.last_activity_at,
            unread,
        }
    }
}

/// The data of the row's status, as far as the UI may have it: see
/// [`SessionView::data`].
fn shown_data(row: &Session) -> StatusData {
    let json = row.status_data_json.as_deref();
    let stored = json.and_then(|json| serde_json::from_str(json).ok());
    match StatusData::from_parts(&row.status, stored) {
        StatusData::PasskeyChallenge(_) | StatusData::Raw(_) => StatusData::None,
        data => data,
    }
}

impl fmt::Debug for SessionView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            key,
            status,
            data,
            status_at,
            me_id,
            me_lid,
            me_pushname,
            metadata_json,
            color,
            last_activity_at,
            unread,
        } = self;
        f.debug_struct("SessionView")
            .field("key", key)
            .field("status", status)
            .field("data", data)
            .field("status_at", status_at)
            .field("me_id", me_id)
            .field("me_lid", me_lid)
            .field("me_pushname", me_pushname)
            .field("metadata_bytes", &metadata_json.as_ref().map(String::len))
            .field("color", color)
            .field("last_activity_at", last_activity_at)
            .field("unread", unread)
            .finish()
    }
}

/// Hears every event just before the UI does, in the same order: for a part
/// of the core that acts on what changed, such as the presence policy (spec
/// M3-19, R3). It must return at once.
pub(crate) type Watcher = Arc<dyn Fn(&UiEvent) + Send + Sync>;

/// The store, and the channel that hears about every change in it.
///
/// **Order.** The events of its writes go out in the order the writes ran on
/// the store's writer thread, which is the order they are committed in, also
/// when two writers' batches commit together. An event tells its thing as a
/// write read it, and the bridge keeps the newest event of each thing, so a
/// write's events must not overtake those of one that ran before it. Every
/// writer whose events are about the same things shares one `Changes` (or a
/// clone of it).
#[derive(Clone)]
pub(crate) struct Changes {
    pub(crate) store: Store,
    events: mpsc::Sender<UiEvent>,
    /// Every [`Changes::write`] shares it until its events are sent, so
    /// [`Changes::tell_after`] can wait for them.
    telling: Arc<RwLock<()>>,
    /// The turns of the writes to tell, in the order they ran.
    turns: Arc<Turns>,
    /// Hears each event before the UI does.
    watcher: Option<Watcher>,
}

impl Changes {
    pub(crate) fn new(store: Store, events: mpsc::Sender<UiEvent>) -> Self {
        Self {
            store,
            events,
            telling: Arc::default(),
            turns: Arc::default(),
            watcher: None,
        }
    }

    /// [`Changes::new`], with `watcher` hearing each event just before the UI
    /// does.
    pub(crate) fn watched(store: Store, events: mpsc::Sender<UiEvent>, watcher: Watcher) -> Self {
        Self {
            watcher: Some(watcher),
            ..Self::new(store, events)
        }
    }

    /// Runs `op`, and sends the events it returns once its writes are
    /// committed, after the events of every write that ran before it (see
    /// [`Changes`]). Both happen even when the caller stops waiting: the write
    /// does anyway ([`Store::write`]), and the UI must hear about it.
    ///
    /// It returns once its events are sent. A write without events also waits
    /// for the writes that ran before it to tell theirs.
    pub(crate) async fn write<T, F>(&self, op: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&WriteConn<'_>) -> Result<(T, Vec<UiEvent>), StoreError> + Send + 'static,
    {
        let this = self.clone();
        let task = async move {
            let _telling = this.telling.read().await;
            // Taken on the writer thread as `op` runs, so the turns are in the
            // order the writes ran: in a batch too.
            let taken = Arc::new(Mutex::new(None));
            let (turns, turn) = (Arc::clone(&this.turns), Arc::clone(&taken));
            let written = this
                .store
                .write(move |conn| {
                    *turn.lock().unwrap_or_else(PoisonError::into_inner) = Some(turns.take());
                    op(conn)
                })
                .await;
            let (result, events) = match written {
                Ok((value, events)) => (Ok(value), events),
                Err(error) => (Err(error), Vec::new()),
            };
            // A write whose `op` never ran has no turn, and nothing to tell.
            // One that ran and failed waits for its turn all the same: the
            // writes after it wait for it.
            let turn = taken.lock().unwrap_or_else(PoisonError::into_inner).take();
            if let Some(mut turn) = turn {
                turn.wait().await;
                for event in events {
                    this.tell(event).await;
                }
                // The next write tells now.
                drop(turn);
            }
            result
        };
        tokio::spawn(task.in_current_span())
            .await
            .unwrap_or(Err(StoreError::TaskFailed))
    }

    /// Sends the events of a change that is committed, for a caller that can't
    /// wait for a slow UI: it returns at once. They come after the events of
    /// every [`Changes::write`] that was committed before.
    pub(crate) fn tell_after(&self, events: Vec<UiEvent>) {
        let this = self.clone();
        let task = async move {
            // Whoever wrote before has told everything once this is free. A
            // later write finds the change.
            drop(this.telling.write().await);
            for event in events {
                this.tell(event).await;
            }
        };
        tokio::spawn(task.in_current_span());
    }

    /// Whether the events of `other`'s writes keep their order with those of
    /// this one's.
    #[cfg(test)]
    pub(crate) fn shares_order_with(&self, other: &Changes) -> bool {
        Arc::ptr_eq(&self.turns, &other.turns)
    }

    /// Sends one event, for what isn't stored. It waits while the channel is
    /// full.
    pub(crate) async fn tell(&self, event: UiEvent) {
        if let Some(watcher) = &self.watcher {
            watcher(&event);
        }
        // Nobody listens any more: the app is shutting down.
        let _ = self.events.send(event).await;
    }
}

/// The order in which [`Changes::write`] tells: each write's turn comes after
/// the turn of the write that ran before it.
#[derive(Default)]
struct Turns {
    /// Ends once the last write that ran has told its events, or is gone.
    last: Mutex<Option<oneshot::Receiver<()>>>,
}

impl Turns {
    /// The turn of the write that runs now, after the last one. Only the
    /// store's writer thread takes turns, as it runs each write.
    fn take(&self) -> Turn {
        let (done, next) = oneshot::channel();
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        Turn {
            before: last.replace(next),
            _done: done,
        }
    }
}

/// One write's place in the order. Once it is dropped, the next write tells:
/// also when its task panicked or was cancelled.
struct Turn {
    /// Ends once the write before it has told its events.
    before: Option<oneshot::Receiver<()>>,
    /// Dropped with the turn, which ends the next turn's `before`.
    _done: oneshot::Sender<()>,
}

impl Turn {
    /// Waits until the write that ran before it has told its events.
    async fn wait(&mut self) {
        if let Some(before) = self.before.take() {
            // The error is what it waits for: the sender is dropped.
            let _ = before.await;
        }
    }
}
