//! [`Event`]: an envelope's payload, typed by the event's name (spec R8).

use serde::de::DeserializeOwned;
use serde_json::Value;
use waha_types::{SessionStatusBody, Shape, WaMessage, WireType};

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

/// A typed event and the fields of its payload, for the contract test (spec
/// M1-07).
#[derive(Debug, Clone, Copy)]
pub struct EventModel {
    /// The event's wire name, for example `message.any`.
    pub event: &'static str,
    /// The payload's model.
    pub payload: fn() -> Shape,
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

/// The model of the payload that `variant` holds.
const fn payload_of<T: WireType>(_variant: fn(T) -> Event) -> fn() -> Shape {
    T::shape
}

/// Pairs each wire name with its variant, once for every use of the two.
macro_rules! typed_events {
    ($($name:literal => $variant:ident),+ $(,)?) => {
        /// Every typed event, in the order of [`crate::DEFAULT_EVENTS`].
        pub static EVENT_MODELS: &[EventModel] = &[
            $(EventModel { event: $name, payload: payload_of(Event::$variant) }),+
        ];

        impl Event {
            /// The event's wire name, for example `message.any`.
            pub fn name(&self) -> &str {
                match self {
                    $(Event::$variant(_) => $name,)+
                    Event::Unknown { event, .. } => event,
                }
            }

            /// Types `payload` by the event's exact wire name. The payload is
            /// moved into the typed value, never cloned.
            pub(crate) fn from_payload(name: &str, payload: Value) -> Result<Event, PayloadError> {
                Ok(match name {
                    $($name => Event::$variant(typed(payload)?),)+
                    _ => return Err(PayloadError::UnknownName(payload)),
                })
            }
        }
    };
}

typed_events! {
    "session.status" => SessionStatus,
    "message.any" => MessageAny,
    "message.ack" => MessageAck,
    "message.ack.group" => MessageAckGroup,
    "message.reaction" => MessageReaction,
    "message.edited" => MessageEdited,
    "message.revoked" => MessageRevoked,
    "presence.update" => PresenceUpdate,
    "group.v2.join" => GroupJoin,
    "group.v2.leave" => GroupLeave,
    "group.v2.update" => GroupUpdate,
    "group.v2.participants" => GroupParticipants,
    "chat.archive" => ChatArchive,
    "label.upsert" => LabelUpsert,
    "label.deleted" => LabelDeleted,
    "label.chat.added" => LabelChatAdded,
    "label.chat.deleted" => LabelChatDeleted,
    "call.received" => CallReceived,
    "call.accepted" => CallAccepted,
    "call.rejected" => CallRejected,
    "poll.vote" => PollVote,
    "poll.vote.failed" => PollVoteFailed,
}

/// Moves `payload` into `T`. The serde error is dropped unread: its text
/// can quote message content.
fn typed<T: DeserializeOwned>(payload: Value) -> Result<T, PayloadError> {
    T::deserialize(payload).map_err(|_| PayloadError::Invalid)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DEFAULT_EVENTS;
    use serde_json::json;
    use waha_types::Model;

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

    fn payload_model(name: &str) -> Model {
        let model = EVENT_MODELS.iter().find(|model| model.event == name);
        let model = model.unwrap_or_else(|| panic!("{name} has no model"));
        match (model.payload)() {
            Shape::Object(model) => model,
            other => panic!("{name}: expected an object, got {other:?}"),
        }
    }

    #[test]
    fn every_default_event_has_a_payload_model() {
        let names: Vec<&str> = EVENT_MODELS.iter().map(|model| model.event).collect();
        assert_eq!(names, DEFAULT_EVENTS);
        // The model is the one that the name decodes to.
        for (name, model) in [
            ("session.status", "SessionStatusBody"),
            ("message.any", "WaMessage"),
            ("message.ack.group", "MessageAck"),
            ("presence.update", "ChatPresences"),
            ("poll.vote.failed", "PollVotePayload"),
        ] {
            assert_eq!(payload_model(name).name, model, "{name}");
        }
    }

    /// `MessageEdited` flattens a message, so serde can't list its names.
    #[test]
    fn the_edited_message_model_has_the_message_and_the_edited_id() {
        let names = |model: Model| -> Vec<String> {
            let fields = model.fields.into_iter();
            fields.map(|field| field.name).collect()
        };
        let mut expected = names(payload_model("message.any"));
        expected.push("editedMessageId".to_owned());
        assert_eq!(names(payload_model("message.edited")), expected);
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
