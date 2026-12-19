//! Changes to stored messages: ticks, edits, deletions, reactions and group
//! receipts (spec M3-05; Plan §4.9 `normalize`, §6.7; research receiving
//! §4.3 to §4.6).
//!
//! [`Ingest`](super::ingest::Ingest) reads `message.ack`,
//! `message.ack.group`, `message.reaction`, `message.edited` and
//! `message.revoked` into a [`Patch`] and queues it with the messages, so its
//! one task writes both in the order they came (R1): an ack right after its
//! `message.any` finds the message.
//!
//! **The target** (R2) is found by its session, its canonical chat and its
//! bare id, which come from the event: `id` for an ack, `reaction.messageId`,
//! the edit's chat and `editedMessageId`, the revoke's chat and
//! `revokedMessageId` (else `after.id`'s bare id). The id of an edit or a
//! revoke itself is the action's, never the message's (research receiving
//! gotcha 10).
//!
//! **What a patch does:**
//! - An ack without a `participant` keeps the higher of the stored ack and
//!   its own ([`Ack::merge`]), so `-1` marks a message failed and a late one
//!   never hides a delivery. `ack: null` is ignored (R3).
//! - An ack with a `participant` is a group member's, whatever the event's
//!   name: it writes their receipt and leaves the message's ack alone (R4).
//! - An edit sets the text and `edited_at`, and indexes the text again. One
//!   older than the stored edit, or on a revoked message, changes nothing
//!   (R5, R6).
//! - A revoke sets `revoked`, clears the text and the payload, which holds
//!   the text too, and takes the message out of the search index (R6).
//! - A reaction keeps one emoji per reactor (`participant`, else `from`); an
//!   empty one removes it (R7).
//!
//! **A target that isn't stored** waits in the [pending
//! buffer](super::pending) until the message comes (R8). For an edit, a
//! revoke or a reaction, ingest also asks for the message once per bare id
//! ([`Fetch`], R9): by its bare id on GOWS and NOWEB, by its full id on WEBJS
//! and WPP when the event has it (reactions). Acks never ask.
//!
//! **The UI** hears [`UiEvent::MessagePatch`](crate::events::UiEvent) once
//! per changed message per batch (R10).
//!
//! **Privacy:** patches hold message text and phone numbers. Never log their
//! `Debug` output at `info` or above.

#[cfg(test)]
mod tests;

use std::future::Future;
use std::pin::Pin;

use switchloft_store::{StoreError, WriteConn};
use waha_types::{Ack, ChatId, Engine, MessageId, SessionKey, WaMessage};
use waha_ws::{MessageAck, MessageEdited, MessageReaction, MessageRevoked};

use crate::servers::WeakServers;

/// A change to one stored message, read from an event (R2).
///
/// **Privacy:** it holds message text and phone numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Patch {
    /// The chat the event names the message in. Not canonical yet: that
    /// happens in the write, which sees the aliases as they are then.
    chat: ChatId,
    /// The message's bare id.
    bare: String,
    /// The message's full id, when the event names it: acks and reactions.
    full: Option<MessageId>,
    change: Change,
}

/// What a [`Patch`] changes.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Change {
    /// The message's own ack (R3).
    Ack(Ack),
    /// A group member's ack (R4), sent at `ts` (Unix seconds).
    Receipt {
        participant: ChatId,
        ack: Ack,
        ts: i64,
    },
    /// New text (R5), sent at `at` (Unix seconds).
    Edit { body: String, at: i64 },
    /// Deleted for everyone (R6).
    Revoke,
    /// A reaction (R7). An empty emoji removes the reactor's.
    Reaction {
        reactor: ChatId,
        emoji: String,
        ts: Option<i64>,
    },
}

impl Patch {
    /// A `message.ack` or `message.ack.group` payload, sent at `sent_at_ms`
    /// (the envelope's time). `None` for `ack: null`, and for an id that
    /// can't name the message.
    pub(crate) fn ack(ack: MessageAck, sent_at_ms: i64) -> Option<Self> {
        let _ = (ack, sent_at_ms);
        None
    }

    /// A `message.reaction` payload. `None` when the target's id or the
    /// reactor can't be read.
    pub(crate) fn reaction(reaction: MessageReaction) -> Option<Self> {
        let _ = reaction;
        None
    }

    /// A `message.edited` payload. `None` without `editedMessageId` or a new
    /// text, or when the edit's chat can't be read.
    pub(crate) fn edit(edited: MessageEdited) -> Option<Self> {
        let _ = edited;
        None
    }

    /// A `message.revoked` payload. `None` when neither `revokedMessageId`
    /// nor `after.id` names the message, or the chat can't be read.
    pub(crate) fn revoke(revoked: MessageRevoked) -> Option<Self> {
        let _ = revoked;
        None
    }

    /// An ack of the message `bare` in `chat`, for tests.
    #[cfg(test)]
    pub(crate) fn test_ack(chat: ChatId, bare: &str, ack: Ack) -> Self {
        Self {
            chat,
            bare: bare.to_owned(),
            full: None,
            change: Change::Ack(ack),
        }
    }

    /// The bare id of the message it changes.
    pub(crate) fn bare(&self) -> &str {
        &self.bare
    }

    /// How to fetch the message on a server of `engine` when it isn't
    /// stored (R9). `None` for an ack, which never asks, and on WEBJS and WPP
    /// for an edit or a revoke, whose full id isn't known.
    pub(crate) fn route(&self, engine: Engine) -> Option<Route> {
        let _ = engine;
        None
    }
}

/// What [`apply`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The message, whose id this is, changed.
    Changed(MessageId),
    /// The message is stored, and the patch changed nothing.
    Unchanged,
    /// No message of the chat has the bare id.
    Missing,
}

/// Applies the patch to its message in `session`, if the message is stored.
///
/// # Errors
///
/// Any [`StoreError`].
pub(crate) fn apply(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    patch: &Patch,
) -> Result<Outcome, StoreError> {
    let _ = (conn, session, patch);
    Ok(Outcome::Missing)
}

// ---- R9: fetching what patches wait for ----------------------------------------

/// How to fetch a message that patches wait for (R9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Route {
    /// `GET /api/{session}/chats/all/messages/{bareId}` (GOWS, NOWEB).
    BareId(String),
    /// `GET /api/{session}/chats/{chat}/messages/{fullId}`.
    FullId(MessageId),
}

/// A message fetched by [`Route`], or `None` when there is none.
pub(crate) type Fetched = Pin<Box<dyn Future<Output = Option<WaMessage>> + Send>>;

/// Fetches one message from a session's server (R9).
pub(crate) trait Fetch: Send + Sync {
    /// The message `route` names in `session`, without its media. `None`
    /// when it can't be had: the server has no socket, a capability says
    /// no, or the call failed. It is called on ingest's task, and the future
    /// runs in a task of its own.
    fn message(&self, session: SessionKey, route: Route) -> Fetched;
}

impl Fetch for WeakServers {
    fn message(&self, session: SessionKey, route: Route) -> Fetched {
        let _ = (session, route);
        Box::pin(async { None })
    }
}
