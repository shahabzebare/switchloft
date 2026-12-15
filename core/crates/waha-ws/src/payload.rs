//! Event payloads that `waha-types` doesn't model (research receiving
//! §4.3–§4.11). `session.status` and `message.any` reuse
//! [`waha_types::SessionStatusBody`] and [`waha_types::WaMessage`].
//!
//! Decoding is lenient like `waha-types`: unknown fields are ignored,
//! missing and `null` optional fields are `None`, open enums keep unknown
//! names, and every `_data` stays a JSON [`Value`]. Ids and the other plain
//! text fields are strict: a wrong type there fails the payload, which then
//! arrives as [`crate::Event::Unknown`] with its JSON.
//!
//! Ids stay text; the core parses them with [`waha_types::MessageId`] and
//! [`waha_types::ChatId`].
//!
//! **Privacy:** the `Debug` output of every payload prints phone numbers, and
//! some print message text. Never log it at `info` or above.

use serde::{Deserialize, Deserializer};
use serde_json::{Number, Value};
use waha_types::{Ack, Field, GroupParticipant, Shape, WaMessage, WireType, wire_leaf, wire_model};

/// `WAMessageAckBody`: the `message.ack` and `message.ack.group` payload
/// (research §4.3). The group form arrives under either name, so both share
/// this type; `participant` is the reader there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageAck {
    /// The serialized id of the acked message. In the group form it ends in
    /// `_{reader}`: `true_{group}_{msgId}_{reader}`.
    pub id: String,
    /// The chat: the contact, or the group in the group form.
    pub from: Option<String>,
    /// The other side.
    pub to: Option<String>,
    /// The reader in the group form; `null` in a direct chat.
    pub participant: Option<String>,
    /// Whether this account sent the message. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub from_me: Option<bool>,
    /// The new ack. `None` for `null`, a code WAHA doesn't define, or a
    /// non-integer; `ack_name` keeps the name.
    #[serde(default, deserialize_with = "Ack::deserialize_lenient")]
    pub ack: Option<Ack>,
    /// The ack name, for example `READ`.
    pub ack_name: Option<String>,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response MessageAck {
    id, from, to, participant, from_me, ack, ack_name, data = "_data",
});

/// `WAMessageReaction`: the `message.reaction` payload (research §4.4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageReaction {
    /// The reaction message's own serialized id.
    pub id: String,
    /// The chat, or this account for its own reaction.
    pub from: Option<String>,
    /// Whether this account reacted. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub from_me: Option<bool>,
    /// Who reacted, in groups. The reactor is `participant`, else `from`.
    pub participant: Option<String>,
    /// The other side of `from`.
    pub to: Option<String>,
    /// When it happened, in Unix **milliseconds**. WAHA sends float
    /// seconds (`1710481111.853`); `None` when missing or not a number.
    #[serde(
        rename = "timestamp",
        default,
        deserialize_with = "crate::de::secs_to_ms"
    )]
    pub timestamp_ms: Option<i64>,
    /// The emoji and the message it is on.
    pub reaction: Reaction,
    /// `_data`: raw engine data. `null` when missing (the fixtures have none).
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response MessageReaction {
    id, from, from_me, participant, to, timestamp_ms = "timestamp", reaction, data = "_data",
});

impl MessageReaction {
    /// Whether this removes the reactor's reaction: WAHA sends an empty
    /// `text` for that.
    pub fn is_removal(&self) -> bool {
        self.reaction.text.is_empty()
    }
}

/// `reaction` in [`MessageReaction`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reaction {
    /// The emoji. Empty (or `null`, or missing) means the reaction was
    /// removed.
    #[serde(default, deserialize_with = "crate::de::null_as_default")]
    pub text: String,
    /// The serialized id of the message reacted to.
    pub message_id: String,
}

wire_model!(response Reaction { text, message_id });

/// `WAMessageEditedBody`: the `message.edited` payload (research §4.5).
///
/// **Its `message.id` is the edit action's id**, not the edited message's
/// (on WEBJS they can coincide). Find the message by its chat and
/// [`MessageEdited::edited_message_id`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MessageEdited {
    /// Every `WAMessage` field, with the new `body`. `message.id` is the
    /// edit action's serialized id.
    #[serde(flatten)]
    pub message: WaMessage,
    /// The **bare** id of the edited message (no chat, no `true_`/`false_`).
    /// `None` when missing.
    #[serde(rename = "editedMessageId", default)]
    pub edited_message_id: Option<String>,
}

impl WireType for MessageEdited {
    fn shape() -> Shape {
        // Doesn't compile when a field isn't listed.
        let _ = |Self {
                     message: _,
                     edited_message_id: _,
                 }| ();
        WaMessage::shape().with(Field::new::<Option<String>>("editedMessageId"))
    }
}

/// `WAMessageRevokedBody`: the `message.revoked` payload (research §4.6).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageRevoked {
    /// The message after the revoke. **`after.id` is the revoke action's
    /// id**, not the revoked message's. `None` when missing or not a
    /// message.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub after: Option<WaMessage>,
    /// The message before, usually `null`. `None` when missing or not a
    /// message.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub before: Option<WaMessage>,
    /// The **bare** id of the revoked message. Older servers leave it out;
    /// then fall back to parsing `after.id` (research §4.6).
    pub revoked_message_id: Option<String>,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response MessageRevoked { after, before, revoked_message_id, data = "_data" });

/// `WAHAChatPresences`: the `presence.update` payload (research §4.8).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatPresences {
    /// The chat, direct or group.
    pub id: String,
    /// One entry per participant; a direct chat has one. `null` reads as
    /// empty.
    #[serde(default, deserialize_with = "crate::de::null_as_default")]
    pub presences: Vec<Presence>,
}

wire_model!(response ChatPresences { id, presences });

/// One participant in [`ChatPresences`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Presence {
    /// The participant.
    pub participant: String,
    /// What they are doing. `None` when missing or not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub last_known_presence: Option<PresenceStatus>,
    /// Last seen, in Unix **seconds**. `None` when `null` or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub last_seen: Option<i64>,
}

wire_model!(response Presence { participant, last_known_presence, last_seen });

/// `lastKnownPresence`. An open set: unknown names keep their string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PresenceStatus {
    /// `online`
    Online,
    /// `offline`
    Offline,
    /// `typing`
    Typing,
    /// `recording`: recording a voice note.
    Recording,
    /// `paused`: stopped typing.
    Paused,
    /// A name this build doesn't know, as sent.
    Unknown(String),
}

impl<'de> Deserialize<'de> for PresenceStatus {
    /// Any string decodes; anything else is an error, which
    /// [`Presence::last_known_presence`] turns into `None`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match name.as_str() {
            "online" => Self::Online,
            "offline" => Self::Offline,
            "typing" => Self::Typing,
            "recording" => Self::Recording,
            "paused" => Self::Paused,
            _ => Self::Unknown(name),
        })
    }
}

/// `GroupInfo` in `group.v2.join` (every field) and `group.v2.update` (the
/// id and the fields that changed, or all of them on some engines). A field
/// that wasn't sent is `None` (research §4.10).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupInfo {
    /// The group, `…@g.us`.
    pub id: String,
    /// The group's name.
    pub subject: Option<String>,
    /// The group's description.
    pub description: Option<String>,
    /// The invite link, if known.
    pub invite: Option<String>,
    /// Whether every member may add members. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub members_can_add_new_member: Option<bool>,
    /// Whether every member may send messages. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub members_can_send_messages: Option<bool>,
    /// Whether admins approve new members. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub new_members_approval_required: Option<bool>,
    /// The members, when sent. `None` when missing or `null`.
    pub participants: Option<Vec<GroupParticipant>>,
}

wire_model!(response GroupInfo {
    id, subject, description, invite, members_can_add_new_member, members_can_send_messages,
    new_members_approval_required, participants,
});

/// `group: {id}` in `group.v2.leave` and `group.v2.participants`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GroupRef {
    /// The group, `…@g.us`.
    pub id: String,
}

wire_model!(response GroupRef { id });

/// `group.v2.join`: this account joined or was added to a group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GroupJoin {
    /// When, in Unix **seconds**. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
    /// The whole group.
    pub group: GroupInfo,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response GroupJoin { timestamp, group, data = "_data" });

/// `group.v2.leave`: this account left or was removed from a group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GroupLeave {
    /// When, in Unix **seconds**. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
    /// The group.
    pub group: GroupRef,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response GroupLeave { timestamp, group, data = "_data" });

/// `group.v2.update`: the subject, description or settings changed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GroupUpdate {
    /// When, in Unix **seconds**. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
    /// The id and the fields that changed.
    pub group: GroupInfo,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response GroupUpdate { timestamp, group, data = "_data" });

/// `group.v2.participants`: members joined, left, or changed role. It can
/// repeat a join or leave of this account's own id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GroupParticipantsEvent {
    /// What happened (`type`).
    #[serde(rename = "type")]
    pub change: ParticipantsChange,
    /// When, in Unix **seconds**. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
    /// The group.
    pub group: GroupRef,
    /// Only the members that changed. `null` reads as empty.
    #[serde(default, deserialize_with = "crate::de::null_as_default")]
    pub participants: Vec<GroupParticipant>,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response GroupParticipantsEvent {
    change = "type", timestamp, group, participants, data = "_data",
});

/// `type` in [`GroupParticipantsEvent`]. Unknown names keep their string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParticipantsChange {
    /// `join`: joined or added. Also how an approved join request shows.
    Join,
    /// `leave`: left or removed.
    Leave,
    /// `promote`: became admin.
    Promote,
    /// `demote`: stopped being admin.
    Demote,
    /// A change this build doesn't know, as sent.
    Unknown(String),
}

impl<'de> Deserialize<'de> for ParticipantsChange {
    /// Any string decodes; anything else fails the payload.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        Ok(match name.as_str() {
            "join" => Self::Join,
            "leave" => Self::Leave,
            "promote" => Self::Promote,
            "demote" => Self::Demote,
            _ => Self::Unknown(name),
        })
    }
}

/// `ChatArchiveEvent`: `chat.archive`, WEBJS only (research §4.7).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ChatArchive {
    /// The chat.
    pub id: String,
    /// When, in Unix **seconds**. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
    /// Archived (`true`) or unarchived. Required: without it the event
    /// says nothing.
    pub archived: bool,
}

wire_model!(response ChatArchive { id, timestamp, archived });

/// `Label`: the `label.upsert` and `label.deleted` payload, and `label` in
/// [`LabelChatAssociation`] (research §4.11).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    /// The label id.
    pub id: String,
    /// The label's name.
    pub name: Option<String>,
    /// The color, as an index into WhatsApp's palette. `None` when not a
    /// number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub color: Option<i64>,
    /// The color as `#rrggbb`.
    pub color_hex: Option<String>,
    /// The label type code (`type`): 5 custom, 4 predefined, 16 lead,
    /// 1 unread, 2 groups, 3 favorites. `None` when not a number.
    #[serde(rename = "type", default, deserialize_with = "crate::de::lenient_int")]
    pub label_type: Option<i64>,
    /// Whether the label is active. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub is_active: Option<bool>,
}

wire_model!(response Label { id, name, color, color_hex, label_type = "type", is_active });

/// `LabelChatAssociation`: the `label.chat.added` and `label.chat.deleted`
/// payload.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LabelChatAssociation {
    /// The label id.
    pub label_id: String,
    /// The chat.
    pub chat_id: String,
    /// The label. `null` right after a QR scan; `None` then, or when it
    /// doesn't decode.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub label: Option<Label>,
}

wire_model!(response LabelChatAssociation { label_id, chat_id, label });

/// `CallData`: the `call.received`, `call.accepted` and `call.rejected`
/// payload (research §4.9).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CallData {
    /// The call id.
    pub id: String,
    /// The caller. Optional in the schema.
    pub from: Option<String>,
    /// When, in Unix **seconds**. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
    /// Whether it is a video call. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub is_video: Option<bool>,
    /// Whether it is a group call. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub is_group: Option<bool>,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response CallData { id, from, timestamp, is_video, is_group, data = "_data" });

/// `PollVotePayload`: the `poll.vote` and `poll.vote.failed` payload
/// (research §4.11). On `poll.vote.failed` the vote couldn't be decrypted
/// and `selected_options` is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PollVotePayload {
    /// The vote.
    pub vote: PollVote,
    /// The poll message.
    pub poll: PollRef,
    /// `_data`: raw engine data. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response PollVotePayload { vote, poll, data = "_data" });

/// `vote` in [`PollVotePayload`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollVote {
    /// The vote's serialized id.
    pub id: String,
    /// The chosen option names. `null` reads as empty.
    #[serde(default, deserialize_with = "crate::de::null_as_default")]
    pub selected_options: Vec<String>,
    /// When, **exactly as sent**: the schema says milliseconds, the docs'
    /// example is in seconds (research §4.11), so the caller normalizes it
    /// by magnitude. `None` when missing or not a number.
    #[serde(default, deserialize_with = "crate::de::raw_number")]
    pub timestamp: Option<Number>,
    /// The recipient.
    pub to: Option<String>,
    /// The voter's chat, or this account.
    pub from: Option<String>,
    /// Whether this account voted. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub from_me: Option<bool>,
    /// Who voted, in groups.
    pub participant: Option<String>,
}

wire_model!(response PollVote {
    id, selected_options, timestamp, to, from, from_me, participant,
});

/// `poll` in [`PollVotePayload`]: the poll message.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollRef {
    /// The poll message's serialized id.
    pub id: String,
    /// The recipient.
    pub to: Option<String>,
    /// The sender's chat, or this account.
    pub from: Option<String>,
    /// Whether this account sent the poll. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub from_me: Option<bool>,
    /// The poll's author, in groups.
    pub participant: Option<String>,
}

wire_model!(response PollRef { id, to, from, from_me, participant });

wire_leaf!(PresenceStatus, ParticipantsChange);

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::event::Event;

    /// Decodes a payload the way the client does: by the event's name.
    fn event(name: &str, payload: Value) -> Event {
        crate::event::Event::from_payload(name, payload)
            .unwrap_or_else(|_| panic!("{name} should decode"))
    }

    #[test]
    fn message_edited_keeps_the_bare_edited_message_id_apart_from_the_action_id() {
        let payload = json!({
            "id": "false_11111111111@c.us_EDITACTION01",
            "timestamp": 1_767_225_700,
            "from": "11111111111@c.us",
            "fromMe": false,
            "body": "fixed typo",
            "hasMedia": false,
            "editedMessageId": "ORIGINAL0001",
            "_data": { "kept": [1, 2.5] }
        });
        let Event::MessageEdited(edited) = event("message.edited", payload) else {
            panic!("expected MessageEdited");
        };
        assert_eq!(edited.message.id, "false_11111111111@c.us_EDITACTION01");
        assert_eq!(edited.edited_message_id.as_deref(), Some("ORIGINAL0001"));
        assert_eq!(edited.message.body.as_deref(), Some("fixed typo"));
        assert_eq!(edited.message.data, json!({ "kept": [1, 2.5] }));
    }

    #[test]
    fn message_revoked_keeps_revoked_message_id_and_after_id() {
        let payload = json!({
            "after": {
                "id": "false_1231243123@c.us_REVOKEACTION_33333333333@lid",
                "timestamp": 1_767_225_800,
                "from": "1231243123@c.us",
                "fromMe": false,
                "body": "",
                "_data": {}
            },
            "revokedMessageId": "AAAAREVOKED1",
            "before": null,
            "_data": { "raw": true }
        });
        let Event::MessageRevoked(revoked) = event("message.revoked", payload) else {
            panic!("expected MessageRevoked");
        };
        assert_eq!(revoked.revoked_message_id.as_deref(), Some("AAAAREVOKED1"));
        assert_eq!(
            revoked.after.as_ref().map(|after| after.id.as_str()),
            Some("false_1231243123@c.us_REVOKEACTION_33333333333@lid")
        );
        assert_eq!(revoked.before, None);
        assert_eq!(revoked.data, json!({ "raw": true }));
        // The older form: no revokedMessageId, so the caller parses after.id.
        let old = event(
            "message.revoked",
            json!({ "after": { "id": "false_1@c.us_B", "timestamp": 1, "body": "" }, "before": { "id": "false_1@c.us_A", "timestamp": 1, "body": "hi" } }),
        );
        let Event::MessageRevoked(old) = old else {
            panic!("expected MessageRevoked");
        };
        assert_eq!(old.revoked_message_id, None);
        assert_eq!(
            old.after.map(|after| after.id).as_deref(),
            Some("false_1@c.us_B")
        );
    }

    #[test]
    fn reaction_float_seconds_become_ms_and_empty_text_means_removed() {
        let payload = |text: Value| {
            json!({
                "id": "false_79111111@c.us_REACT1",
                "from": "79111111@c.us",
                "fromMe": false,
                "participant": "79111111@c.us",
                "to": "11111111111@c.us",
                "timestamp": 1_710_481_111.853,
                "reaction": { "text": text, "messageId": "true_79111111@c.us_MSG1" }
            })
        };
        let Event::MessageReaction(added) = event("message.reaction", payload(json!("🙏")))
        else {
            panic!("expected MessageReaction");
        };
        assert_eq!(added.timestamp_ms, Some(1_710_481_111_853));
        assert_eq!(added.reaction.text, "🙏");
        assert_eq!(added.reaction.message_id, "true_79111111@c.us_MSG1");
        assert!(!added.is_removal());
        for removed in [json!(""), Value::Null] {
            let Event::MessageReaction(reaction) = event("message.reaction", payload(removed))
            else {
                panic!("expected MessageReaction");
            };
            assert!(reaction.is_removal());
        }
    }

    #[test]
    fn ack_group_body_decodes_under_both_names() {
        let group_form = json!({
            "id": "true_120363000000000001@g.us_4CC5AAAA_9999@lid",
            "from": "120363000000000001@g.us",
            "to": "11111111111@c.us",
            "participant": "9999@lid",
            "fromMe": true,
            "ack": 3,
            "ackName": "READ",
            "_data": {}
        });
        let as_ack = event("message.ack", group_form.clone());
        let as_group = event("message.ack.group", group_form);
        let (Event::MessageAck(ack), Event::MessageAckGroup(group)) = (as_ack, as_group) else {
            panic!("expected MessageAck and MessageAckGroup");
        };
        assert_eq!(ack, group, "one body type for both names");
        assert_eq!(ack.participant.as_deref(), Some("9999@lid"));
        assert_eq!(ack.ack, Some(Ack::Read));
        // An ack code WAHA doesn't define never fails the payload.
        let Event::MessageAck(odd) = event(
            "message.ack",
            json!({ "id": "true_1@c.us_A", "ack": 9, "ackName": "NEW" }),
        ) else {
            panic!("expected MessageAck");
        };
        assert_eq!((odd.ack, odd.ack_name.as_deref()), (None, Some("NEW")));
    }

    #[test]
    fn poll_vote_timestamp_is_kept_raw_in_s_or_ms() {
        for raw in ["1692861427", "1692861427000"] {
            let timestamp: Value = serde_json::from_str(raw).expect("a number");
            let payload = json!({
                "vote": { "id": "false_1@c.us_V", "selectedOptions": ["Yes"], "timestamp": timestamp, "to": "me", "from": "1@c.us", "fromMe": false },
                "poll": { "id": "true_1@c.us_P", "to": "1@c.us", "from": "me", "fromMe": true },
                "_data": {}
            });
            let Event::PollVote(vote) = event("poll.vote", payload) else {
                panic!("expected PollVote");
            };
            assert_eq!(
                vote.vote.timestamp.map(|n| n.to_string()).as_deref(),
                Some(raw)
            );
            assert_eq!(vote.vote.selected_options, ["Yes"]);
        }
        let failed = json!({
            "vote": { "id": "false_1@c.us_V", "selectedOptions": null, "timestamp": 1 },
            "poll": { "id": "true_1@c.us_P" }
        });
        let Event::PollVoteFailed(failed) = event("poll.vote.failed", failed) else {
            panic!("expected PollVoteFailed");
        };
        assert!(failed.vote.selected_options.is_empty());
    }

    #[test]
    fn data_blobs_stay_values_unchanged() {
        let blob = json!({ "nested": { "list": [1, -2, 3.25, "x", null, true] }, "big": 9_007_199_254_740_993_i64 });
        let cases = [
            (
                "message.ack",
                json!({ "id": "true_1@c.us_A", "_data": blob }),
            ),
            ("call.received", json!({ "id": "CALL", "_data": blob })),
            (
                "group.v2.leave",
                json!({ "group": { "id": "1@g.us" }, "_data": blob }),
            ),
            (
                "poll.vote",
                json!({ "vote": { "id": "V" }, "poll": { "id": "P" }, "_data": blob }),
            ),
        ];
        for (name, payload) in cases {
            let data = match event(name, payload) {
                Event::MessageAck(ack) => ack.data,
                Event::CallReceived(call) => call.data,
                Event::GroupLeave(leave) => leave.data,
                Event::PollVote(vote) => vote.data,
                other => panic!("{name}: unexpected {other:?}"),
            };
            assert_eq!(data, blob, "{name}");
        }
    }

    #[test]
    fn open_enums_keep_unknown_names() {
        let Event::PresenceUpdate(presence) = event(
            "presence.update",
            json!({ "id": "1@c.us", "presences": [
                { "participant": "1@c.us", "lastKnownPresence": "typing", "lastSeen": null },
                { "participant": "2@c.us", "lastKnownPresence": "dancing", "lastSeen": 1_700_000_000 },
                { "participant": "3@c.us", "lastKnownPresence": 5 }
            ] }),
        ) else {
            panic!("expected PresenceUpdate");
        };
        let states: Vec<_> = presence
            .presences
            .iter()
            .map(|p| (p.last_known_presence.clone(), p.last_seen))
            .collect();
        assert_eq!(
            states,
            [
                (Some(PresenceStatus::Typing), None),
                (
                    Some(PresenceStatus::Unknown("dancing".to_owned())),
                    Some(1_700_000_000)
                ),
                (None, None),
            ]
        );
        let Event::GroupParticipants(change) = event(
            "group.v2.participants",
            json!({ "type": "kick", "group": { "id": "1@g.us" }, "participants": null }),
        ) else {
            panic!("expected GroupParticipants");
        };
        assert_eq!(
            change.change,
            ParticipantsChange::Unknown("kick".to_owned())
        );
        assert!(change.participants.is_empty());
    }
}
