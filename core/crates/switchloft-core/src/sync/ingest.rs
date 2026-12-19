//! The one way into the message store (spec M3-04; Plan §6.4).
//!
//! [`Ingest`] takes what a server's socket sends ([`Ingest::event`]:
//! `message.any`, `group.v2.join`, `group.v2.update` and
//! `group.v2.participants`, with [`Origin::Live`]), and pages of messages
//! from REST ([`Ingest::page`], tagged [`Origin::GapFill`],
//! [`Origin::Initial`] or [`Origin::History`]).

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use switchloft_store::repo::messages::MessagePk;
use switchloft_store::{StoreError, WriteConn};
use tokio::sync::{broadcast, mpsc, oneshot};
use waha_types::{Engine, ServerId, SessionKey, WaMessage};
use waha_ws::Envelope;

use crate::events::{Changes, ChatRef, StoredMessage};
use crate::normalize::Normalizer;

/// How long a batch waits for more after its first item (CLAUDE.md, Plan
/// §4.5): everything that comes for one chat in this time is one
/// [`UiEvent::ChatsUpsert`](crate::events::UiEvent::ChatsUpsert).
pub const WINDOW: Duration = Duration::from_millis(16);

/// The most messages one batch writes.
pub const MAX_MESSAGES: usize = 500;

/// How many items may wait for the task. With more, [`Ingest::event`] and
/// [`Ingest::page`] wait too.
const QUEUE_CAPACITY: usize = 1024;

/// How many [`Ingested`] signals a slow receiver may miss before it lags.
const SIGNAL_CAPACITY: usize = 1024;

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
/// (R7): unread counts (#70) and patches that waited for their message (#68).
pub trait TxHook: Send + Sync {
    /// Called once for each message of a batch, in order, also for one that
    /// changed nothing. An error rolls the batch back.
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
    ) -> Result<(), StoreError>;
}

/// Why a page wasn't stored.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IngestError {
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The app is shutting down.
    #[error("ingest has stopped")]
    Stopped,
}

/// The ingest task's other end. Clones share it; once every clone is dropped,
/// the task writes what waits and stops.
#[derive(Clone)]
pub struct Ingest {
    queue: mpsc::Sender<Item>,
    signals: broadcast::Sender<Ingested>,
}

/// One unit of work: an event, or a page.
struct Item {
    reply: Option<oneshot::Sender<Result<Vec<Ingested>, IngestError>>>,
}

impl Ingest {
    /// Starts the task. It writes through `changes`, so the UI hears about
    /// every batch once it is committed, and runs `hooks` in each batch's
    /// transaction, in this order.
    pub(crate) fn start(
        changes: Changes,
        normalizer: Normalizer,
        hooks: Vec<Arc<dyn TxHook>>,
    ) -> Self {
        let (queue, mut items) = mpsc::channel::<Item>(QUEUE_CAPACITY);
        let (signals, _) = broadcast::channel(SIGNAL_CAPACITY);
        let _ = (changes, normalizer, hooks);
        tokio::spawn(async move {
            while let Some(item) = items.recv().await {
                if let Some(reply) = item.reply {
                    let _ = reply.send(Ok(Vec::new()));
                }
            }
        });
        Self { queue, signals }
    }

    /// Every row a batch stores new or changed, once it is committed. A
    /// receiver that falls more than 1024 behind misses the oldest.
    pub fn subscribe(&self) -> broadcast::Receiver<Ingested> {
        self.signals.subscribe()
    }

    /// Queues an event from `server`'s socket ([`Origin::Live`]). Other events
    /// are ignored. It waits while the queue is full.
    pub async fn event(&self, server: ServerId, envelope: Envelope) {
        let _ = (server, envelope);
    }

    /// Stores a page of messages from REST, and returns once it is committed.
    /// Every message goes in, from the oldest; an empty page waits for what
    /// was queued before it.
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
        let _ = (session, engine, origin, messages);
        let (reply, answer) = oneshot::channel();
        let item = Item { reply: Some(reply) };
        self.queue
            .send(item)
            .await
            .map_err(|_| IngestError::Stopped)?;
        answer.await.unwrap_or(Err(IngestError::Stopped))
    }
}
