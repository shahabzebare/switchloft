//! Event payload builders (spec M3-02, R6): `payload` values for
//! [`crate::MockHandle::emit`], shaped per engine.
//!
//! `message.ack`, `message.ack.group` and `message.reaction` reproduce the
//! #9 fixtures in `tools/fixtures/events/`. The others follow
//! `docs/research/receiving-chats-events.md` (§4.5, §4.6, §4.10, §4.11) until
//! real captures (#64) replace them. Only two engine differences are
//! modelled: on WEBJS the `message.edited` id is the edited message's id
//! (research: it "can coincide"; the mock makes it always do), and WPP never
//! emits `poll.vote.failed`.
//!
//! Ids are serialized WAHA ids, `{fromMe}_{chatId}_{waId}[_{participant}]`,
//! unless a field says it is a bare `waId`.

use serde_json::{Map, Value};

use crate::config::Engine;

/// A message's delivery state, as `ack` and `ackName` show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ack {
    /// `-1`, `ERROR`.
    Error,
    /// `0`, `PENDING`.
    Pending,
    /// `1`, `SERVER`: one tick.
    Server,
    /// `2`, `DEVICE`: two ticks.
    Device,
    /// `3`, `READ`: blue ticks.
    Read,
    /// `4`, `PLAYED`: a voice note was played.
    Played,
}

impl Ack {
    /// The number WAHA sends in `ack`.
    pub fn value(self) -> i8 {
        match self {
            Self::Error => -1,
            Self::Pending => 0,
            Self::Server => 1,
            Self::Device => 2,
            Self::Read => 3,
            Self::Played => 4,
        }
    }

    /// The name WAHA sends in `ackName`.
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Pending => "PENDING",
            Self::Server => "SERVER",
            Self::Device => "DEVICE",
            Self::Read => "READ",
            Self::Played => "PLAYED",
        }
    }
}

/// A group member's role in `participants/v2` and `group.v2.*` events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// No longer a member.
    Left,
    /// A member without admin rights.
    Participant,
    /// An admin.
    Admin,
    /// The group's creator.
    Superadmin,
}

impl Role {
    /// The name WAHA sends in `role`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Participant => "participant",
            Self::Admin => "admin",
            Self::Superadmin => "superadmin",
        }
    }
}

/// One `GroupParticipant`: `{id, pn?, role}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// `…@lid` or `…@c.us`.
    pub id: String,
    /// The phone id (`…@c.us`) when known; left out of the JSON otherwise.
    pub pn: Option<String>,
    /// The member's role.
    pub role: Role,
}

impl Participant {
    /// The participant as WAHA's JSON.
    pub fn to_json(&self) -> Value {
        Value::Null
    }
}

/// `GroupInfo`, as `group.v2.join` and `GET /api/{session}/groups/{id}` show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupInfo {
    /// `…@g.us`.
    pub id: String,
    /// The group's name.
    pub subject: String,
    /// The group's description.
    pub description: String,
    /// The invite link (`https://chat.whatsapp.com/…`), if known.
    pub invite: Option<String>,
    /// Whether every member may add members.
    pub members_can_add_new_member: bool,
    /// Whether every member may send messages.
    pub members_can_send_messages: bool,
    /// Whether admins must approve new members.
    pub new_members_approval_required: bool,
    /// The members.
    pub participants: Vec<Participant>,
}

impl GroupInfo {
    /// The group as WAHA's JSON.
    pub fn to_json(&self) -> Value {
        Value::Null
    }
}

/// A `message.reaction` payload.
#[derive(Debug, Clone, PartialEq)]
pub struct Reaction {
    /// The reaction message's own id.
    pub id: String,
    /// The chat (or me, for my own reaction).
    pub from: String,
    /// Whether I reacted.
    pub from_me: bool,
    /// Who reacted.
    pub participant: Option<String>,
    /// The other side of `from`.
    pub to: String,
    /// Unix seconds with a fraction, as WAHA sends them.
    pub timestamp: f64,
    /// The emoji; empty means the reaction was removed.
    pub text: String,
    /// The serialized id of the message reacted to.
    pub message_id: String,
}

/// A `message.edited` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    /// The chat the edit happened in.
    pub chat: String,
    /// The session's own id.
    pub me: String,
    /// Whether I edited my own message.
    pub from_me: bool,
    /// In groups, who edited.
    pub participant: Option<String>,
    /// The bare id of the edited message.
    pub edited_message_id: String,
    /// The bare id of the edit action.
    pub action_id: String,
    /// The new text.
    pub body: String,
    /// Unix seconds.
    pub timestamp: i64,
}

/// A `message.revoked` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revoke {
    /// The chat the message was deleted in.
    pub chat: String,
    /// The session's own id.
    pub me: String,
    /// Whether I deleted my own message.
    pub from_me: bool,
    /// In groups, who deleted it.
    pub participant: Option<String>,
    /// The bare id of the deleted message.
    pub revoked_message_id: String,
    /// The bare id of the revoke action.
    pub action_id: String,
    /// Unix seconds.
    pub timestamp: i64,
}

/// What a `group.v2.participants` event reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantsChange {
    /// Members joined or were added.
    Join,
    /// Members left or were removed.
    Leave,
    /// Members became admins.
    Promote,
    /// Members stopped being admins.
    Demote,
}

impl ParticipantsChange {
    /// The name WAHA sends in `type`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Join => "join",
            Self::Leave => "leave",
            Self::Promote => "promote",
            Self::Demote => "demote",
        }
    }
}

/// A `poll.vote` or `poll.vote.failed` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollVote {
    /// The chat the poll is in.
    pub chat: String,
    /// The session's own id.
    pub me: String,
    /// The poll message's serialized id.
    pub poll_id: String,
    /// The vote's serialized id.
    pub vote_id: String,
    /// Whether I voted.
    pub from_me: bool,
    /// In groups, who voted.
    pub participant: Option<String>,
    /// The chosen option names.
    pub selected_options: Vec<String>,
    /// Unix seconds (the schema says ms, the docs' example is in seconds).
    pub timestamp: i64,
}

/// `message.ack`: the other side of a direct chat got or read my message.
pub fn message_ack(engine: Engine, message_id: &str, chat: &str, me: &str, ack: Ack) -> Value {
    let _ = (engine, message_id, chat, me, ack);
    Value::Null
}

/// `message.ack.group`: `reader` got or read my message in `group`. The id
/// is `{message_id}_{reader}`.
pub fn message_ack_group(
    engine: Engine,
    message_id: &str,
    group: &str,
    me: &str,
    reader: &str,
    ack: Ack,
) -> Value {
    let _ = (engine, message_id, group, me, reader, ack);
    Value::Null
}

/// `message.reaction`. It has no `_data`, like the fixtures.
pub fn message_reaction(engine: Engine, reaction: &Reaction) -> Value {
    let _ = (engine, reaction);
    Value::Null
}

/// `message.edited`: the `WAMessage` fields plus `editedMessageId` (bare).
pub fn message_edited(engine: Engine, edit: &Edit) -> Value {
    let _ = (engine, edit);
    Value::Null
}

/// `message.revoked`: `{after, revokedMessageId, before: null, _data}`.
pub fn message_revoked(engine: Engine, revoke: &Revoke) -> Value {
    let _ = (engine, revoke);
    Value::Null
}

/// `group.v2.join`: I joined or was added to `group`.
pub fn group_v2_join(engine: Engine, group: &GroupInfo, timestamp: i64) -> Value {
    let _ = (engine, group, timestamp);
    Value::Null
}

/// `group.v2.leave`: I left or was removed from the group.
pub fn group_v2_leave(engine: Engine, group_id: &str, timestamp: i64) -> Value {
    let _ = (engine, group_id, timestamp);
    Value::Null
}

/// `group.v2.update`: `changes` (for example `subject`) patched into
/// `group`, next to its `id`.
pub fn group_v2_update(
    engine: Engine,
    group_id: &str,
    changes: &Map<String, Value>,
    timestamp: i64,
) -> Value {
    let _ = (engine, group_id, changes, timestamp);
    Value::Null
}

/// `group.v2.participants`: only the members that changed.
pub fn group_v2_participants(
    engine: Engine,
    group_id: &str,
    change: ParticipantsChange,
    participants: &[Participant],
    timestamp: i64,
) -> Value {
    let _ = (engine, group_id, change, participants, timestamp);
    Value::Null
}

/// `poll.vote`.
pub fn poll_vote(engine: Engine, vote: &PollVote) -> Value {
    let _ = (engine, vote);
    Value::Null
}

/// `poll.vote.failed`: a vote that couldn't be decrypted, so
/// `selectedOptions` is empty. `None` on WPP, which never emits it.
pub fn poll_vote_failed(engine: Engine, vote: &PollVote) -> Option<Value> {
    let _ = (engine, vote);
    None
}
