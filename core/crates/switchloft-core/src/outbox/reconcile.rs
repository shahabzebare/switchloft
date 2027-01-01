//! Reconciliation: the account's own message, as WAHA tells it, is the
//! outbox's message of a send (spec M4-01, R4 and its design notes).
//!
//! Ingest calls [`adopt`] in its write, before it stores such a message
//! under an id the store doesn't have. The send's message is found by its
//! bare id first: the pre-generated id, or the id WAHA's answer named it
//! by. Else, for a message from the API, it is the oldest send of the same
//! chat that went out, that WAHA hasn't named yet, and that has the same
//! kind and text. That message takes the new id in place, so it keeps
//! its row id, and ingest updates it: it is never stored twice, whether the
//! echo comes before WAHA's answer or after it. The send is `SENT` then.
//!
//! A message that the store has under its id already, such as a send's whose
//! id WAHA pre-generated, confirms its send the same way ([`echoed`]).
//!
//! The text is compared here, in Rust, and never logged.

use switchloft_store::repo::messages::{self, Message, StoredMessage};
use switchloft_store::repo::outbox::{self, OutboxEntry, OutboxState};
use switchloft_store::{StoreError, WriteConn};
use waha_types::{Ack, MessageId, TempId};

use super::worker::message_of;
use super::{Payload, state};

/// The outbox's message that `new` is, with `new`'s id now, or `None` when
/// it is no send of this app's. Only the account's own messages can be: one
/// from the phone or another device (`source: "app"`) never is, and only one
/// from the API (`source: "api"`) is matched by its text.
///
/// # Errors
///
/// Any [`StoreError`].
pub(crate) fn adopt(
    conn: &WriteConn<'_>,
    new: &Message,
) -> Result<Option<StoredMessage>, StoreError> {
    if !new.id.from_me() {
        return Ok(None);
    }
    let source = new.source.as_deref();
    if source == Some("app") {
        return Ok(None);
    }
    let found = match by_id(conn, new)? {
        Some(found) => Some(found),
        None if source == Some("api") => by_text(conn, new)?,
        None => None,
    };
    let Some(row) = found else {
        return Ok(None);
    };
    messages::set_id(conn, row.pk, &new.id)?;
    let temp = row
        .message
        .temp_id
        .as_deref()
        .and_then(|temp| temp.parse::<TempId>().ok());
    if let Some(temp) = temp {
        confirm(conn, temp, &row, &new.id)?;
    }
    Ok(Some(messages::get_by_pk(conn, row.pk)?))
}

/// `new` came for `stored`, a message the store has under `new`'s id: when
/// that is a send's message, as after WAHA pre-generated its id, the send
/// went out (R4). Returns the message as it is then, when that changed it.
/// A copy from the phone says nothing of a send.
///
/// # Errors
///
/// Any [`StoreError`].
pub(crate) fn echoed(
    conn: &WriteConn<'_>,
    stored: &StoredMessage,
    new: &Message,
) -> Result<Option<StoredMessage>, StoreError> {
    if !new.id.from_me() || new.source.as_deref() == Some("app") {
        return Ok(None);
    }
    let temp = stored
        .message
        .temp_id
        .as_deref()
        .and_then(|temp| temp.parse::<TempId>().ok());
    let Some(temp) = temp else {
        return Ok(None);
    };
    match outbox::get(conn, &temp)? {
        Some(send)
            if send.entry.state != OutboxState::Sent || send.entry.server_msg_id.is_none() =>
        {
            confirm(conn, temp, stored, &new.id)?;
            Ok(Some(messages::get_by_pk(conn, stored.pk)?))
        }
        _ => Ok(None),
    }
}

/// A send's message with `new`'s bare id, of its chat if there is one.
fn by_id(conn: &WriteConn<'_>, new: &Message) -> Result<Option<StoredMessage>, StoreError> {
    let sends: Vec<StoredMessage> = messages::find_by_short_id(conn, &new.session, new.id.bare())?
        .into_iter()
        .filter(|row| row.message.temp_id.is_some())
        .collect();
    let same_chat = sends
        .iter()
        .position(|row| row.message.chat_id == new.chat_id);
    Ok(match same_chat {
        Some(index) => sends.into_iter().nth(index),
        None => sends.into_iter().next(),
    })
}

/// The message of the oldest send of `new`'s chat that may have gone out,
/// that WAHA hasn't named, and that has `new`'s kind and text. A send on
/// its way comes first, then one that went without a name, and a failed
/// one last: that is the likeliest order of what an echo is. A send WAHA
/// refused for good never went out, and is never taken (review M6).
fn by_text(conn: &WriteConn<'_>, new: &Message) -> Result<Option<StoredMessage>, StoreError> {
    let mut sends: Vec<OutboxEntry> =
        outbox::unconfirmed_in_chat(conn, &new.session, &new.chat_id)?
            .into_iter()
            .map(|stored| stored.entry)
            .filter(|entry| entry.kind == new.kind && went_out(entry))
            .collect();
    // Stable: each state's sends stay oldest first. `went_out` leaves the
    // queued ones out.
    sends.sort_by_key(|entry| match entry.state {
        OutboxState::Sending => 0,
        OutboxState::Sent => 1,
        OutboxState::Failed | OutboxState::Queued => 2,
    });
    for entry in sends {
        let Some(payload) = Payload::parse(&entry.payload_json) else {
            continue;
        };
        if new.body.as_deref() != Some(payload.text.body.as_str()) {
            continue;
        }
        let temp = entry.temp_id.to_string();
        if let Some(row) = message_of(conn, payload.message_pk)?
            && row.message.temp_id.as_deref() == Some(temp.as_str())
        {
            return Ok(Some(row));
        }
    }
    Ok(None)
}

/// Whether a send may have reached WhatsApp: only such a send can have an
/// echo. One on its way (a try that may have gone out keeps it so), one
/// that went, or one that failed after it may have. A queued one never went
/// as far as WhatsApp, whatever it failed with before (review 2, M2): a try
/// that may have gone out never puts a send back in the queue unless a
/// lookup didn't find it. One that WAHA refused for good never went either.
fn went_out(entry: &OutboxEntry) -> bool {
    match entry.state {
        OutboxState::Sending | OutboxState::Sent => true,
        OutboxState::Failed => !state::refused(entry.last_error.as_deref()),
        OutboxState::Queued => false,
    }
}

/// The send went out: WAHA named its message `id`, and its message, `row`,
/// is on the server. An ERROR from a failed try goes: the echo came after it
/// (review M4).
fn confirm(
    conn: &WriteConn<'_>,
    temp: TempId,
    row: &StoredMessage,
    id: &MessageId,
) -> Result<(), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok(());
    };
    let entry = OutboxEntry {
        state: OutboxState::Sent,
        server_msg_id: Some(id.canonical_string()),
        last_error: None,
        ..stored.entry
    };
    outbox::update(conn, &entry)?;
    messages::set_ack(conn, row.pk, Ack::Server)?;
    Ok(())
}
