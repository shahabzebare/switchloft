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

use serde_json::{Map, Value, json};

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
        let mut participant = json!({ "id": self.id, "role": self.role.as_str() });
        if let Some(pn) = &self.pn {
            participant["pn"] = json!(pn);
        }
        participant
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
        let participants: Vec<Value> = self.participants.iter().map(Participant::to_json).collect();
        json!({
            "id": self.id,
            "subject": self.subject,
            "description": self.description,
            "invite": self.invite,
            "membersCanAddNewMember": self.members_can_add_new_member,
            "membersCanSendMessages": self.members_can_send_messages,
            "newMembersApprovalRequired": self.new_members_approval_required,
            "participants": participants,
        })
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

/// `{fromMe}_{chat}_{waId}[_{participant}]`.
fn serialized(from_me: bool, chat: &str, wa_id: &str, participant: Option<&str>) -> String {
    match participant {
        Some(participant) => format!("{from_me}_{chat}_{wa_id}_{participant}"),
        None => format!("{from_me}_{chat}_{wa_id}"),
    }
}

/// `(from, to)` of a message in `chat`: I send to the chat, the chat sends to me.
fn direction<'a>(from_me: bool, chat: &'a str, me: &'a str) -> (&'a str, &'a str) {
    if from_me { (me, chat) } else { (chat, me) }
}

/// The `{participant}` part of a serialized id, if it has one.
fn participant_of(id: &str) -> Option<&str> {
    id.splitn(4, '_').nth(3)
}

/// A `WAMessage` for an action (an edit or a revoke) with no media.
fn action_message(
    id: String,
    timestamp: i64,
    (chat, me): (&str, &str),
    from_me: bool,
    participant: Option<&str>,
    body: &str,
) -> Value {
    let (from, to) = direction(from_me, chat, me);
    let ack = Ack::Device;
    json!({
        "id": id,
        "timestamp": timestamp,
        "from": from,
        "fromMe": from_me,
        "to": to,
        "participant": participant,
        "body": body,
        "hasMedia": false,
        "media": null,
        "ack": ack.value(),
        "ackName": ack.name(),
        "replyTo": null,
        "_data": {},
    })
}

/// `message.ack`: the other side of a direct chat got or read my message.
pub fn message_ack(_engine: Engine, message_id: &str, chat: &str, me: &str, ack: Ack) -> Value {
    json!({
        "id": message_id,
        "from": chat,
        "to": me,
        "participant": null,
        "fromMe": message_id.starts_with("true_"),
        "ack": ack.value(),
        "ackName": ack.name(),
        "_data": {},
    })
}

/// `message.ack.group`: `reader` got or read my message in `group`. The id
/// is `{message_id}_{reader}`.
pub fn message_ack_group(
    _engine: Engine,
    message_id: &str,
    group: &str,
    me: &str,
    reader: &str,
    ack: Ack,
) -> Value {
    json!({
        "id": format!("{message_id}_{reader}"),
        "from": group,
        "to": me,
        "participant": reader,
        "fromMe": message_id.starts_with("true_"),
        "ack": ack.value(),
        "ackName": ack.name(),
        "_data": {},
    })
}

/// `message.reaction`. It has no `_data`, like the fixtures.
pub fn message_reaction(_engine: Engine, reaction: &Reaction) -> Value {
    json!({
        "id": reaction.id,
        "from": reaction.from,
        "fromMe": reaction.from_me,
        "participant": reaction.participant,
        "to": reaction.to,
        "timestamp": reaction.timestamp,
        "reaction": { "text": reaction.text, "messageId": reaction.message_id },
    })
}

/// `message.edited`: the `WAMessage` fields plus `editedMessageId` (bare).
/// The `id` is the edit action's; on WEBJS it is the edited message's.
pub fn message_edited(engine: Engine, edit: &Edit) -> Value {
    let wa_id = match engine {
        Engine::Webjs => &edit.edited_message_id,
        Engine::Wpp | Engine::Noweb | Engine::Gows => &edit.action_id,
    };
    let participant = edit.participant.as_deref();
    let id = serialized(edit.from_me, &edit.chat, wa_id, participant);
    let mut payload = action_message(
        id,
        edit.timestamp,
        (&edit.chat, &edit.me),
        edit.from_me,
        participant,
        &edit.body,
    );
    payload["editedMessageId"] = json!(edit.edited_message_id);
    payload
}

/// `message.revoked`: `{after, revokedMessageId, before: null, _data}`.
/// `after.id` is the revoke action's id.
pub fn message_revoked(_engine: Engine, revoke: &Revoke) -> Value {
    let participant = revoke.participant.as_deref();
    let id = serialized(revoke.from_me, &revoke.chat, &revoke.action_id, participant);
    let after = action_message(
        id,
        revoke.timestamp,
        (&revoke.chat, &revoke.me),
        revoke.from_me,
        participant,
        "",
    );
    json!({
        "after": after,
        "revokedMessageId": revoke.revoked_message_id,
        "before": null,
        "_data": {},
    })
}

/// `group.v2.join`: I joined or was added to `group`.
pub fn group_v2_join(_engine: Engine, group: &GroupInfo, timestamp: i64) -> Value {
    json!({ "timestamp": timestamp, "group": group.to_json(), "_data": {} })
}

/// `group.v2.leave`: I left or was removed from the group.
pub fn group_v2_leave(_engine: Engine, group_id: &str, timestamp: i64) -> Value {
    json!({ "timestamp": timestamp, "group": { "id": group_id }, "_data": {} })
}

/// `group.v2.update`: `changes` (for example `subject`) patched into
/// `group`, next to its `id`.
pub fn group_v2_update(
    _engine: Engine,
    group_id: &str,
    changes: &Map<String, Value>,
    timestamp: i64,
) -> Value {
    let mut group = changes.clone();
    group.insert("id".to_owned(), json!(group_id));
    json!({ "timestamp": timestamp, "group": group, "_data": {} })
}

/// `group.v2.participants`: only the members that changed.
pub fn group_v2_participants(
    _engine: Engine,
    group_id: &str,
    change: ParticipantsChange,
    participants: &[Participant],
    timestamp: i64,
) -> Value {
    let participants: Vec<Value> = participants.iter().map(Participant::to_json).collect();
    json!({
        "type": change.as_str(),
        "timestamp": timestamp,
        "group": { "id": group_id },
        "participants": participants,
        "_data": {},
    })
}

/// `poll.vote`.
pub fn poll_vote(_engine: Engine, vote: &PollVote) -> Value {
    let (from, to) = direction(vote.from_me, &vote.chat, &vote.me);
    let mut cast = json!({
        "id": vote.vote_id,
        "selectedOptions": vote.selected_options,
        "timestamp": vote.timestamp,
        "to": to,
        "from": from,
        "fromMe": vote.from_me,
    });
    if let Some(participant) = &vote.participant {
        cast["participant"] = json!(participant);
    }
    let poll_from_me = vote.poll_id.starts_with("true_");
    let (poll_from, poll_to) = direction(poll_from_me, &vote.chat, &vote.me);
    let mut poll = json!({
        "id": vote.poll_id,
        "to": poll_to,
        "from": poll_from,
        "fromMe": poll_from_me,
    });
    if let Some(author) = participant_of(&vote.poll_id) {
        poll["participant"] = json!(author);
    }
    json!({ "vote": cast, "poll": poll, "_data": {} })
}

/// `poll.vote.failed`: a vote that couldn't be decrypted, so
/// `selectedOptions` is empty. `None` on WPP, which never emits it.
pub fn poll_vote_failed(engine: Engine, vote: &PollVote) -> Option<Value> {
    if engine == Engine::Wpp {
        return None;
    }
    let failed = PollVote {
        selected_options: Vec::new(),
        ..vote.clone()
    };
    Some(poll_vote(engine, &failed))
}
