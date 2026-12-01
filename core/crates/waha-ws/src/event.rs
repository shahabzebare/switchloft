//! [`Event`]: an envelope's payload, typed by the event's name (spec R8).

use serde::Deserialize;
use serde_json::Value;
use waha_types::{SessionStatusBody, WaMessage};

use crate::payload::{
    CallData, ChatArchive, ChatPresences, GroupJoin, GroupLeave, GroupParticipantsEvent,
    GroupUpdate, Label, LabelChatAssociation, MessageAck, MessageEdited, MessageReaction,
    MessageRevoked, PollVotePayload,
};

/// One event's payload: a typed variant for each event in
/// [`crate::DEFAULT_EVENTS`], in that order, plus [`Event::Unknown`].
///
/// The payload is picked by the envelope's `event` name, never by its
/// shape. An event this build doesn't know, or a known event whose payload
/// doesn't decode, is [`Event::Unknown`] with the payload as sent, so a
/// newer WAHA never loses an envelope.
///
/// **Privacy:** `Debug` prints message text and phone numbers. Never log it
/// at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// `session.status`.
    SessionStatus(Box<SessionStatusBody>),
    /// `message.any`: a message created in a chat, incoming or this
    /// account's own (`source` tells `app` from `api`).
    MessageAny(Box<WaMessage>),
    /// `message.ack`: ticks in a direct chat. The group form can also
    /// arrive under this name (research §4.3); `participant` tells.
    MessageAck(MessageAck),
    /// `message.ack.group`: one reader's ticks in a group.
    MessageAckGroup(MessageAck),
    /// `message.reaction`.
    MessageReaction(MessageReaction),
    /// `message.edited`.
    MessageEdited(Box<MessageEdited>),
    /// `message.revoked`.
    MessageRevoked(Box<MessageRevoked>),
    /// `presence.update`.
    PresenceUpdate(ChatPresences),
    /// `group.v2.join`.
    GroupJoin(Box<GroupJoin>),
    /// `group.v2.leave`.
    GroupLeave(GroupLeave),
    /// `group.v2.update`.
    GroupUpdate(Box<GroupUpdate>),
    /// `group.v2.participants`.
    GroupParticipants(GroupParticipantsEvent),
    /// `chat.archive` (WEBJS only).
    ChatArchive(ChatArchive),
    /// `label.upsert`.
    LabelUpsert(Label),
    /// `label.deleted`.
    LabelDeleted(Label),
    /// `label.chat.added`.
    LabelChatAdded(LabelChatAssociation),
    /// `label.chat.deleted`.
    LabelChatDeleted(LabelChatAssociation),
    /// `call.received`.
    CallReceived(CallData),
    /// `call.accepted`.
    CallAccepted(CallData),
    /// `call.rejected`.
    CallRejected(CallData),
    /// `poll.vote`.
    PollVote(PollVotePayload),
    /// `poll.vote.failed`: the vote couldn't be decrypted.
    PollVoteFailed(PollVotePayload),
    /// An event this build doesn't type, or a known one whose payload didn't
    /// decode. `payload` is the JSON as sent (`null` when missing).
    Unknown {
        /// The event's name as sent.
        event: String,
        /// The payload as sent.
        payload: Value,
    },
}

/// Why a payload isn't typed.
pub(crate) enum PayloadError {
    /// The name has no typed variant. The payload comes back untouched.
    UnknownName(Value),
    /// The name is known but the payload doesn't fit its type. The payload
    /// was consumed by the attempt; the caller reads it again from the frame
    /// if it needs it.
    Invalid,
}

impl Event {
    /// The event's wire name, for example `message.any`.
    pub fn name(&self) -> &str {
        match self {
            Event::Unknown { event, .. } => event,
            _ => "",
        }
    }

    /// Types `payload` by the event's exact wire name. The payload is moved
    /// into the typed value, never cloned.
    pub(crate) fn from_payload(name: &str, payload: Value) -> Result<Event, PayloadError> {
        let _ = (name, <Value as Deserialize>::deserialize(Value::Null));
        Err(PayloadError::UnknownName(payload))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_EVENTS;
    use serde_json::json;

    /// The smallest payload each event accepts.
    fn minimal(name: &str) -> Value {
        let message = json!({ "id": "false_1@c.us_A", "timestamp": 1 });
        match name {
            "session.status" => json!({ "status": "WORKING" }),
            "message.any" => message,
            "message.ack" | "message.ack.group" => json!({ "id": "true_1@c.us_A" }),
            "message.reaction" => {
                json!({ "id": "R", "reaction": { "text": "x", "messageId": "M" } })
            }
            "message.edited" => message,
            "message.revoked" => json!({}),
            "presence.update" => json!({ "id": "1@c.us" }),
            "group.v2.join" | "group.v2.update" => json!({ "group": { "id": "1@g.us" } }),
            "group.v2.leave" => json!({ "group": { "id": "1@g.us" } }),
            "group.v2.participants" => json!({ "type": "join", "group": { "id": "1@g.us" } }),
            "chat.archive" => json!({ "id": "1@c.us", "archived": true }),
            "label.upsert" | "label.deleted" => json!({ "id": "1" }),
            "label.chat.added" | "label.chat.deleted" => {
                json!({ "labelId": "1", "chatId": "1@c.us" })
            }
            "call.received" | "call.accepted" | "call.rejected" => json!({ "id": "C" }),
            "poll.vote" | "poll.vote.failed" => {
                json!({ "vote": { "id": "V" }, "poll": { "id": "P" } })
            }
            other => panic!("no minimal payload for {other}"),
        }
    }

    #[test]
    fn every_default_event_name_has_a_typed_variant() {
        for name in DEFAULT_EVENTS {
            let event = Event::from_payload(name, minimal(name))
                .unwrap_or_else(|_| panic!("{name} should decode to a typed variant"));
            assert!(!matches!(event, Event::Unknown { .. }), "{name}");
            assert_eq!(event.name(), name);
        }
    }

    #[test]
    fn names_are_matched_exactly() {
        for name in [
            "message",
            "MESSAGE.ANY",
            "engine.event",
            "message.any ",
            "group.v2.participants.tag",
        ] {
            match Event::from_payload(name, json!({ "keep": name })) {
                Err(PayloadError::UnknownName(payload)) => {
                    assert_eq!(payload, json!({ "keep": name }))
                }
                _ => panic!("{name:?} should not be typed"),
            }
        }
    }

    #[test]
    fn a_payload_that_does_not_fit_is_invalid() {
        for (name, payload) in [
            ("message.any", json!({ "id": 5, "timestamp": 1 })),
            ("chat.archive", json!({ "id": "1@c.us" })),
            ("session.status", json!(["WORKING"])),
            ("poll.vote", Value::Null),
        ] {
            assert!(
                matches!(
                    Event::from_payload(name, payload),
                    Err(PayloadError::Invalid)
                ),
                "{name}"
            );
        }
    }
}
