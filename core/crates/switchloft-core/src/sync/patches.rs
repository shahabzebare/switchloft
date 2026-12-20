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
//!   the text too, the location, vCard or poll data and the quoted text,
//!   and takes the message out of the search index (R6).
//! - A reaction keeps one emoji per reactor (`participant`, else `from`); an
//!   empty one removes it (R7).
//!
//! **A target that isn't stored** waits in the [pending
//! buffer](super::pending) until the message comes (R8). For an edit, a
//! revoke or a reaction, ingest also asks for the message once per bare id
//! ([`Fetch`], R9), unless it came later in the same batch: by its bare id
//! on GOWS and NOWEB, by its full id on WEBJS and WPP when the event has it
//! (reactions). Acks never ask. The servers make the call only when the
//! capability registry allows it.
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

use switchloft_store::repo::aliases;
use switchloft_store::repo::messages::{self, MessageKey, StoredMessage};
use switchloft_store::repo::reactions::{self, Reaction};
use switchloft_store::repo::receipts::{self, Receipt};
use switchloft_store::search;
use switchloft_store::{StoreError, WriteConn};
use waha_api::WahaClient;
use waha_types::{Ack, ChatId, Engine, MessageId, SessionKey, WaMessage};
use waha_ws::{MessageAck, MessageEdited, MessageReaction, MessageRevoked};

use super::ingest::full_id;
use crate::caps::{Action, Capability};
use crate::normalize::without_device;
use crate::servers::{Servers, WeakServers};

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
        // R3: `ack: null` (`ackName: "UNKNOWN"`) says nothing.
        let value = ack.ack?;
        let id = MessageId::parse(&ack.id).ok()?;
        // R4: the group form names its reader, whatever the event's name.
        let change = match non_empty(ack.participant.as_deref()) {
            Some(participant) => Change::Receipt {
                participant: person(participant)?,
                ack: value,
                ts: sent_at_ms.div_euclid(1000),
            },
            None => Change::Ack(value),
        };
        Some(Self::of(id, change))
    }

    /// A `message.reaction` payload. `None` when the target's id or the
    /// reactor can't be read.
    pub(crate) fn reaction(reaction: MessageReaction) -> Option<Self> {
        let id = MessageId::parse(&reaction.reaction.message_id).ok()?;
        // R7: the reactor is `participant`, else `from`.
        let reactor = non_empty(reaction.participant.as_deref())
            .or(non_empty(reaction.from.as_deref()))
            .and_then(person)?;
        let change = Change::Reaction {
            reactor,
            emoji: reaction.reaction.text,
            // WAHA sends float seconds; waha-ws reads them as milliseconds.
            ts: reaction.timestamp_ms.map(|ms| ms.div_euclid(1000)),
        };
        Some(Self::of(id, change))
    }

    /// A `message.edited` payload. `None` without `editedMessageId` or a new
    /// text, or when the edit's chat can't be read.
    pub(crate) fn edit(edited: MessageEdited) -> Option<Self> {
        let MessageEdited {
            message,
            edited_message_id,
        } = edited;
        let bare = edited_message_id.filter(|bare| !bare.is_empty())?;
        // R5: `id` is the edit action's. Only its chat is the message's.
        let action = full_id(&message)?;
        let change = Change::Edit {
            body: message.body?,
            at: message.timestamp,
        };
        Some(Self {
            chat: action.chat().clone(),
            bare,
            full: None,
            change,
        })
    }

    /// A `message.revoked` payload. `None` when neither `revokedMessageId`
    /// nor `after.id` names the message, or the chat can't be read.
    pub(crate) fn revoke(revoked: MessageRevoked) -> Option<Self> {
        // R6: `after.id` is the revoke action's, and names the chat. Older
        // servers leave `revokedMessageId` out; then `after.id` is all there
        // is (research receiving §4.6).
        let action = full_id(revoked.after.as_ref()?)?;
        let bare = revoked
            .revoked_message_id
            .filter(|bare| !bare.is_empty())
            .unwrap_or_else(|| action.bare().to_owned());
        Some(Self {
            chat: action.chat().clone(),
            bare,
            full: None,
            change: Change::Revoke,
        })
    }

    /// The patch of the message `id` names.
    fn of(id: MessageId, change: Change) -> Self {
        Self {
            chat: id.chat().clone(),
            bare: id.bare().to_owned(),
            full: Some(id),
            change,
        }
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
        if matches!(self.change, Change::Ack(_) | Change::Receipt { .. }) {
            return None;
        }
        match engine {
            Engine::Gows | Engine::Noweb => Some(Route::BareId(self.bare.clone())),
            Engine::Webjs | Engine::Wpp => self.full.clone().map(Route::FullId),
            Engine::Unknown => None,
        }
    }
}

/// The text, unless it is missing or empty.
fn non_empty(text: Option<&str>) -> Option<&str> {
    text.filter(|text| !text.is_empty())
}

/// A person's id as the core files senders: without a device number. Their
/// canonical id is found in the write.
fn person(text: &str) -> Option<ChatId> {
    without_device(&ChatId::parse(text).ok()?)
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
    let Some(key) = find(conn, session, &patch.chat, &patch.bare)? else {
        return Ok(Outcome::Missing);
    };
    let changed = match &patch.change {
        // Only the ack column: an ack never reads or writes the content.
        Change::Ack(ack) => messages::set_ack(conn, key.pk, *ack)?,
        Change::Receipt {
            participant,
            ack,
            ts,
        } => {
            let participant = aliases::canonical(conn, session, participant)?;
            let receipt = Receipt {
                participant,
                ack: *ack,
                ts: Some(*ts),
            };
            receipts::record(conn, key.pk, &receipt)?
        }
        Change::Edit { body, at } => {
            let Some(row) = messages::get(conn, session, &key.id)? else {
                return Ok(Outcome::Missing);
            };
            edit(conn, row, body, *at)?
        }
        Change::Revoke => {
            let Some(row) = messages::get(conn, session, &key.id)? else {
                return Ok(Outcome::Missing);
            };
            revoke(conn, row)?
        }
        Change::Reaction { reactor, emoji, ts } => {
            let sender_id = aliases::canonical(conn, session, reactor)?;
            if emoji.is_empty() {
                reactions::remove(conn, key.pk, &sender_id)?
            } else {
                let reaction = Reaction {
                    sender_id,
                    emoji: emoji.clone(),
                    ts: *ts,
                };
                reactions::set(conn, key.pk, &reaction)?
            }
        }
    };
    Ok(if changed {
        Outcome::Changed(key.id)
    } else {
        Outcome::Unchanged
    })
}

/// The key of the session's message with this bare id in the chat, by its
/// canonical id (R2). Bare ids aren't proven unique in a session, so the
/// chat picks. Only the key and the ack are read: an edit or a revoke reads
/// the rest of its row itself.
fn find(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat: &ChatId,
    bare: &str,
) -> Result<Option<MessageKey>, StoreError> {
    let chat = aliases::canonical(conn, session, chat)?;
    let keys = messages::find_keys_by_short_id(conn, session, bare)?;
    Ok(keys.into_iter().find(|key| key.chat_id == chat))
}

/// R5: new text at `at`, unless the message is revoked or has a newer edit.
/// Returns whether it changed.
fn edit(
    conn: &WriteConn<'_>,
    mut row: StoredMessage,
    body: &str,
    at: i64,
) -> Result<bool, StoreError> {
    let message = &mut row.message;
    let older = message.edited_at.is_some_and(|edited| at < edited);
    if message.revoked || older {
        return Ok(false);
    }
    let new_text = message.body.as_deref() != Some(body);
    if !new_text && message.edited_at == Some(at) {
        return Ok(false);
    }
    message.body = Some(body.to_owned());
    message.edited_at = Some(at);
    messages::upsert(conn, message)?;
    if new_text {
        search::index_body(conn, row.pk, Some(body))?;
    }
    Ok(true)
}

/// R6: deleted for everyone. The content goes: the text, the payload that
/// holds it too, the location, vCard or poll data and the quoted text, which
/// hold names and phone numbers (the columns ingest's `merge` never gives a
/// revoked message back). So does the message's search row. Returns whether
/// it changed.
fn revoke(conn: &WriteConn<'_>, mut row: StoredMessage) -> Result<bool, StoreError> {
    let message = &mut row.message;
    let content = [
        &message.body,
        &message.raw_json,
        &message.extra_json,
        &message.quoted_body,
    ];
    if message.revoked && content.iter().all(|column| column.is_none()) {
        return Ok(false);
    }
    message.revoked = true;
    message.body = None;
    message.raw_json = None;
    message.extra_json = None;
    message.quoted_body = None;
    // The kind and the quote's id stay, so the UI can show a deleted bubble
    // in its place. So do `has_media` and `media_hash`: the media cache, and
    // what it keeps of a revoked message, is #75's.
    messages::upsert(conn, message)?;
    search::remove_message(conn, row.pk)?;
    Ok(true)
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

impl Route {
    /// The bare id of the message it names.
    pub(crate) fn bare(&self) -> &str {
        match self {
            Self::BareId(bare) => bare,
            Self::FullId(id) => id.bare(),
        }
    }
}

/// A message fetched by [`Route`], or `None` when there is none.
pub(crate) type Fetched = Pin<Box<dyn Future<Output = Option<WaMessage>> + Send>>;

/// Fetches one message from a session's server (R9).
pub(crate) trait Fetch: Send + Sync {
    /// The message `route` names in `session`, without its media. `None`
    /// when it can't be had: the server has no socket, a capability says
    /// no, or the call failed. Ingest calls it in a task of its own once the
    /// server has a free turn, and aborts the task when it stops.
    fn message(&self, session: SessionKey, route: Route) -> Fetched;
}

impl Fetch for WeakServers {
    fn message(&self, session: SessionKey, route: Route) -> Fetched {
        let servers = self.clone();
        Box::pin(async move {
            // The servers only while they say how to ask: the call itself
            // runs on the socket's client, so a slow server never keeps them
            // running.
            let client = {
                // The app is shutting down when they are gone.
                let servers = servers.upgrade()?;
                client_for(&servers, &session, &route).await?
            };
            ask(&client, &session, &route).await
        })
    }
}

/// The REST client of the session's server's socket, when the capability
/// registry allows the call `route` makes.
async fn client_for(servers: &Servers, session: &SessionKey, route: &Route) -> Option<WahaClient> {
    let server = session.server;
    let facts = match servers.facts(session.clone()).await {
        Ok(facts) => facts?,
        Err(error) => {
            tracing::warn!(%server, %error, "a message that patches wait for was not fetched");
            return None;
        }
    };
    let (server_facts, session_facts) = facts;
    let allowed = |action| {
        let answer = servers
            .caps()
            .can(&server_facts, Some(&session_facts), action);
        !matches!(answer, Capability::No(_))
    };
    // NOWEB without its store has no messages to give.
    if !allowed(Action::ChatsApi) {
        return None;
    }
    // The bare-id lookup is the `all` chat's, like gap-fill's.
    if matches!(route, Route::BareId(_)) && !allowed(Action::GapFillAllMessages) {
        return None;
    }
    servers.client(server).await
}

/// Asks the server for the message.
async fn ask(client: &WahaClient, session: &SessionKey, route: &Route) -> Option<WaMessage> {
    let fetched = match route {
        Route::BareId(bare) => client.message_by_bare_id(&session.name, bare).await,
        Route::FullId(id) => client.message(&session.name, id.chat(), id, false).await,
    };
    match fetched {
        Ok(message) => Some(message),
        Err(error) => {
            let server = session.server;
            tracing::debug!(%server, %error, "a message that patches wait for was not fetched");
            None
        }
    }
}
