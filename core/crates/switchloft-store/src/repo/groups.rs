//! Groups and their members (spec M3-22; Plan §4.5 `groups`,
//! `group_participants`): what a group's details drawer shows, kept fresh by
//! a REST refresh and by `group.v2.*` events.
//!
//! **Whole or partial writes.** [`upsert_info`] replaces every field with a
//! whole group (a REST refresh, a `group.v2.join` that has a subject), so
//! what the group no longer has goes. It writes only the fields it is given
//! for a `group.v2.update`, which carries only what changed (research
//! contacts gotcha 13), or a join without a subject, so the rest stays. The
//! settings are kept in `settings_json` under `GroupInfo`'s own names
//! (`membersCanSendMessages`, `membersCanAddNewMember`,
//! `newMembersApprovalRequired`), merged key by key by a partial write: the
//! security-settings endpoints name them inverted (gotcha 10), so nothing
//! here phrases them. `fetched_at` is set only by a REST refresh, never by
//! an event.
//!
//! **Members.** Stored as WAHA sends them: `participant_id` is the member's
//! id, `@lid` or `@c.us`, not canonical, and `pn` their phone id when known.
//! A member whose role is `left` isn't stored (R3). An event names a member
//! by the id or the phone id it has then, so it matches every stored row of
//! the person by either, or by another id of theirs in the alias table.
//! Every change here is idempotent: WAHA can repeat a join or a leave of
//! the account's own id.
//!
//! **Privacy:** members' ids are phone numbers, and a group's subject and
//! description are user content. Never log them at `info` or above.

use std::collections::HashSet;

use rusqlite::OptionalExtension;
use serde_json::{Map, Value};
use waha_types::{ChatId, SessionKey};

use crate::repo::aliases;
use crate::{ReadConn, StoreError, WriteConn};

const GET: &str = "SELECT pk, subject, description, owner, invite, settings_json, fetched_at, left_at \
     FROM groups WHERE server_id = ?1 AND session = ?2 AND id = ?3";

const ADD: &str = "INSERT INTO groups (server_id, session, id) VALUES (?1, ?2, ?3) \
     ON CONFLICT (server_id, session, id) DO NOTHING";

const SET_INFO: &str = "UPDATE groups SET \
     subject = coalesce(?2, subject), description = coalesce(?3, description), \
     owner = coalesce(?4, owner), invite = coalesce(?5, invite), \
     settings_json = ?6, fetched_at = coalesce(?7, fetched_at) WHERE pk = ?1";

const LEFT_AT: &str =
    "SELECT left_at FROM groups WHERE server_id = ?1 AND session = ?2 AND id = ?3";

const REPLACE_INFO: &str = "UPDATE groups SET \
     subject = ?2, description = ?3, owner = ?4, invite = ?5, \
     settings_json = ?6, fetched_at = coalesce(?7, fetched_at) WHERE pk = ?1";

const SET_LEFT: &str = "UPDATE groups SET left_at = ?2 WHERE pk = ?1";

const MARK_LEFT: &str = "UPDATE groups SET left_at = coalesce(left_at, ?2) WHERE pk = ?1";

const PK: &str = "SELECT pk FROM groups WHERE server_id = ?1 AND session = ?2 AND id = ?3";

const MEMBERS: &str = "SELECT participant_id, pn, role, tag FROM group_participants \
     WHERE group_pk = ?1 ORDER BY participant_id";

const MEMBER_IDS: &str = "SELECT participant_id, pn FROM group_participants WHERE group_pk = ?1";

const ADD_MEMBER: &str = "INSERT INTO group_participants (group_pk, participant_id, pn, role) \
     VALUES (?1, ?2, ?3, ?4) ON CONFLICT (group_pk, participant_id) DO UPDATE SET \
     pn = coalesce(excluded.pn, pn), role = coalesce(excluded.role, role)";

const SET_MEMBER: &str = "UPDATE group_participants SET \
     pn = coalesce(?3, pn), role = coalesce(?4, role) \
     WHERE group_pk = ?1 AND participant_id = ?2";

const DROP_MEMBER: &str =
    "DELETE FROM group_participants WHERE group_pk = ?1 AND participant_id = ?2";

/// The role of a member who is no longer one (R3): never stored.
pub const ROLE_LEFT: &str = "left";

/// The role of a member who is neither admin nor the group's creator.
pub const ROLE_PARTICIPANT: &str = "participant";

/// The role of an admin.
pub const ROLE_ADMIN: &str = "admin";

/// The role of the group's creator.
pub const ROLE_SUPERADMIN: &str = "superadmin";

/// A group's settings, by `GroupInfo`'s names (research contacts §4.6).
/// `None` is not known, or, in an update, not changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GroupSettings {
    /// `membersCanSendMessages`: `false` means only admins send.
    pub members_can_send_messages: Option<bool>,
    /// `membersCanAddNewMember`: `false` means only admins add members.
    pub members_can_add_new_member: Option<bool>,
    /// `newMembersApprovalRequired`: `true` means admins approve new
    /// members.
    pub new_members_approval_required: Option<bool>,
}

/// What a REST answer or an event says about a group. `None` leaves the
/// stored value as it is.
///
/// **Privacy:** user content. Never log it at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupFields {
    /// The group's name.
    pub subject: Option<String>,
    /// Its description.
    pub description: Option<String>,
    /// Who created it, as WAHA names them.
    pub owner: Option<String>,
    /// Its invite link.
    pub invite: Option<String>,
    /// Its settings, each by itself.
    pub settings: GroupSettings,
}

/// A stored group.
///
/// **Privacy:** user content. Never log it at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StoredGroup {
    /// What is known about it.
    pub fields: GroupFields,
    /// When a REST refresh last stored it, in Unix seconds. `None` when
    /// only events did.
    pub fetched_at: Option<i64>,
    /// When the account stopped being a member, in Unix seconds. `None`
    /// while it is one, or nothing said otherwise (R8).
    pub left_at: Option<i64>,
}

/// A member, as WAHA sends them (`GroupParticipant`).
///
/// **Privacy:** phone numbers. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// Their id, `@lid` or `@c.us`, as sent.
    pub id: String,
    /// Their phone id (`@c.us`), when known.
    pub pn: Option<String>,
    /// Their role as sent: [`ROLE_SUPERADMIN`], [`ROLE_ADMIN`],
    /// [`ROLE_PARTICIPANT`], [`ROLE_LEFT`] or one this build doesn't know.
    /// `None` when it wasn't sent.
    pub role: Option<String>,
}

/// A stored member.
///
/// **Privacy:** phone numbers. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredParticipant {
    /// Their id, as WAHA sent it.
    pub id: String,
    /// Their phone id, when known.
    pub pn: Option<String>,
    /// Their role, as sent. `None` when it never was: read it as
    /// [`ROLE_PARTICIPANT`].
    pub role: Option<String>,
    /// Their member tag (#150). Nothing writes it yet.
    pub tag: Option<String>,
}

/// How [`upsert_info`] writes a group's fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoWrite {
    /// What changed (`group.v2.update`, or a `group.v2.join` without a
    /// subject): only what is `Some` is written, each setting by itself,
    /// and the rest stays (gotcha 13).
    Patch,
    /// The whole group (a REST refresh, a `group.v2.join` that has a
    /// subject): `None` is written as not known, so what the group no
    /// longer has goes.
    Replace,
}

/// What happened to some members (`group.v2.participants`' `type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantChange {
    /// They joined, or were added.
    Join,
    /// They left, or were removed.
    Leave,
    /// They became admins.
    Promote,
    /// They stopped being admins.
    Demote,
}

/// The group, or `None` when nothing is stored about it.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when its settings don't decode, or any SQLite
/// error.
pub fn get(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Option<StoredGroup>, StoreError> {
    Ok(row(conn, session, id)?.map(|(_, group)| group))
}

/// Stores `fields` as `write` says: only what is `Some` for a
/// [`InfoWrite::Patch`], everything for a [`InfoWrite::Replace`]. Sets
/// `fetched_at` only when it is given (a REST refresh). Adds the group when
/// it isn't stored.
///
/// # Errors
///
/// For an [`InfoWrite::Patch`], [`StoreError::Corrupt`] when the stored
/// settings don't decode: a Replace doesn't read them. Any SQLite error.
pub fn upsert_info(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    fields: &GroupFields,
    write: InfoWrite,
    fetched_at: Option<i64>,
) -> Result<(), StoreError> {
    if write == InfoWrite::Replace {
        // What was stored doesn't count, nor whether it decodes (review of
        // fix round 2, Low 4).
        let pk = group_pk(conn, session, id)?;
        conn.inner
            .prepare_cached(REPLACE_INFO)?
            .execute(rusqlite::params![
                pk,
                fields.subject,
                fields.description,
                fields.owner,
                fields.invite,
                settings_json(&fields.settings),
                fetched_at,
            ])?;
        return Ok(());
    }
    let (pk, stored) = match row(conn, session, id)? {
        Some(found) => found,
        None => (add(conn, session, id)?, StoredGroup::default()),
    };
    let was = stored.fields.settings;
    let now = fields.settings;
    let settings = GroupSettings {
        members_can_send_messages: now
            .members_can_send_messages
            .or(was.members_can_send_messages),
        members_can_add_new_member: now
            .members_can_add_new_member
            .or(was.members_can_add_new_member),
        new_members_approval_required: now
            .new_members_approval_required
            .or(was.new_members_approval_required),
    };
    conn.inner
        .prepare_cached(SET_INFO)?
        .execute(rusqlite::params![
            pk,
            fields.subject,
            fields.description,
            fields.owner,
            fields.invite,
            settings_json(&settings),
            fetched_at,
        ])?;
    Ok(())
}

/// Makes `members` the group's members: each is stored, with its role, and
/// every stored member not among them goes, as does each whose role is
/// [`ROLE_LEFT`] (R3). Adds the group when it isn't stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn replace_participants(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    members: &[Participant],
) -> Result<(), StoreError> {
    let pk = group_pk(conn, session, id)?;
    let kept: Vec<&Participant> = members.iter().filter(|member| !has_left(member)).collect();
    let ids: HashSet<&str> = kept.iter().map(|member| member.id.as_str()).collect();
    for (stored, _) in member_ids(conn, pk)? {
        if !ids.contains(stored.as_str()) {
            conn.inner
                .prepare_cached(DROP_MEMBER)?
                .execute(rusqlite::params![pk, stored])?;
        }
    }
    let mut add = conn.inner.prepare_cached(ADD_MEMBER)?;
    for member in kept {
        let role = member.role.as_deref().unwrap_or(ROLE_PARTICIPANT);
        add.execute(rusqlite::params![pk, member.id, member.pn, role])?;
    }
    Ok(())
}

/// Applies a change of some members (R4), idempotently: a join stores them
/// with the role they come with, else as [`ROLE_PARTICIPANT`] when they are
/// new (a repeated join keeps a known role); a leave removes them; a
/// promote makes them admins, and a demote participants, adding those it
/// doesn't know. A member matches a stored one by its id or its phone id,
/// or by another id of the same person in the alias table. A join of a
/// member whose role is [`ROLE_LEFT`] removes them. Adds the group when it
/// isn't stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn apply_participants(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    change: ParticipantChange,
    members: &[Participant],
) -> Result<(), StoreError> {
    let pk = group_pk(conn, session, id)?;
    for member in members {
        let stored = matching(conn, session, pk, member)?;
        let role = match change {
            ParticipantChange::Leave => None,
            ParticipantChange::Join if has_left(member) => None,
            ParticipantChange::Join => Some(member.role.as_deref()),
            ParticipantChange::Promote => Some(Some(ROLE_ADMIN)),
            ParticipantChange::Demote => Some(Some(ROLE_PARTICIPANT)),
        };
        match (role, stored.is_empty()) {
            // Gone: a leave, or a join that says they left. Every row of
            // the person goes (fix round 2, L5).
            (None, false) => {
                for stored in stored {
                    conn.inner
                        .prepare_cached(DROP_MEMBER)?
                        .execute(rusqlite::params![pk, stored])?;
                }
            }
            (None, true) => {}
            (Some(role), false) => {
                for stored in stored {
                    conn.inner
                        .prepare_cached(SET_MEMBER)?
                        .execute(rusqlite::params![pk, stored, member.pn, role])?;
                }
            }
            (Some(role), true) => {
                let role = role.unwrap_or(ROLE_PARTICIPANT);
                conn.inner
                    .prepare_cached(ADD_MEMBER)?
                    .execute(rusqlite::params![pk, member.id, member.pn, role])?;
            }
        }
    }
    Ok(())
}

/// Says since when the account is no longer a member, in Unix seconds, or
/// with `None` that it is one again (R8). Adds the group when it isn't
/// stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn set_left(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    at: Option<i64>,
) -> Result<(), StoreError> {
    let pk = group_pk(conn, session, id)?;
    conn.inner
        .prepare_cached(SET_LEFT)?
        .execute(rusqlite::params![pk, at])?;
    Ok(())
}

/// Records that the account is no longer a member since `at`, in Unix
/// seconds, unless a leave is stored: then its time stays (R8). Idempotent.
/// Adds the group when it isn't stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn mark_left(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    at: i64,
) -> Result<(), StoreError> {
    let pk = group_pk(conn, session, id)?;
    conn.inner
        .prepare_cached(MARK_LEFT)?
        .execute(rusqlite::params![pk, at])?;
    Ok(())
}

/// When the account stopped being a member of the group, in Unix seconds
/// (R8). `None` while it is one, or when nothing is stored about the group.
///
/// # Errors
///
/// Any SQLite error.
pub fn left_at(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Option<i64>, StoreError> {
    let left = conn
        .inner
        .prepare_cached(LEFT_AT)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, id.to_string()],
            |row| row.get::<_, Option<i64>>(0),
        )
        .optional()?;
    Ok(left.flatten())
}

/// Every stored member of the group, by id. None when the group isn't
/// stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn participants(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Vec<StoredParticipant>, StoreError> {
    let Some(pk) = find_pk(conn, session, id)? else {
        return Ok(Vec::new());
    };
    let members = conn
        .inner
        .prepare_cached(MEMBERS)?
        .query_map([pk], |row| {
            Ok(StoredParticipant {
                id: row.get(0)?,
                pn: row.get(1)?,
                role: row.get(2)?,
                tag: row.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(members)
}

/// Whether a member's role says they are no longer one.
fn has_left(member: &Participant) -> bool {
    member.role.as_deref() == Some(ROLE_LEFT)
}

/// The group's row id and row, when it is stored.
fn row(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Option<(i64, StoredGroup)>, StoreError> {
    let raw = conn
        .inner
        .prepare_cached(GET)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, id.to_string()],
            |row| {
                let fields = (
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                );
                Ok((row.get::<_, i64>(0)?, fields, row.get(6)?, row.get(7)?))
            },
        )
        .optional()?;
    let Some((pk, (subject, description, owner, invite, settings), fetched_at, left_at)) = raw
    else {
        return Ok(None);
    };
    let group = StoredGroup {
        fields: GroupFields {
            subject,
            description,
            owner,
            invite,
            settings: settings_of(settings.as_deref())?,
        },
        fetched_at,
        left_at,
    };
    Ok(Some((pk, group)))
}

/// The group's row id, when it is stored.
fn find_pk(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Option<i64>, StoreError> {
    conn.inner
        .prepare_cached(PK)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(StoreError::from)
}

/// Adds the group, with nothing known about it, and returns its row id.
fn add(conn: &WriteConn<'_>, session: &SessionKey, id: &ChatId) -> Result<i64, StoreError> {
    conn.inner.prepare_cached(ADD)?.execute(rusqlite::params![
        session.server.to_string(),
        session.name,
        id.to_string()
    ])?;
    find_pk(conn, session, id)?.ok_or(StoreError::NotFound)
}

/// The group's row id, added first when it isn't stored.
fn group_pk(conn: &WriteConn<'_>, session: &SessionKey, id: &ChatId) -> Result<i64, StoreError> {
    match find_pk(conn, session, id)? {
        Some(pk) => Ok(pk),
        None => add(conn, session, id),
    }
}

/// Every stored member's id and phone id.
fn member_ids(conn: &ReadConn<'_>, pk: i64) -> Result<Vec<(String, Option<String>)>, StoreError> {
    let ids = conn
        .inner
        .prepare_cached(MEMBER_IDS)?
        .query_map([pk], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    Ok(ids)
}

/// The stored ids of the member `member` names: by their id or phone id,
/// as an event can name them by the other one, or by another id of the same
/// person in the alias table (review M1); every row that is them. The
/// person's ids are looked up once, through the table's index by canonical
/// id; the stored members are only compared with them.
fn matching(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    pk: i64,
    member: &Participant,
) -> Result<Vec<String>, StoreError> {
    let names: HashSet<String> = person_ids(conn, session, member)?.into_iter().collect();
    let found = member_ids(conn, pk)?
        .into_iter()
        .filter(|(id, pn)| names.contains(id) || pn.as_ref().is_some_and(|pn| names.contains(pn)))
        .map(|(id, _)| id)
        .collect();
    Ok(found)
}

/// Every id of the person `member` is: as sent, the id the alias table files
/// each under, and every `@lid` it maps to those.
fn person_ids(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    member: &Participant,
) -> Result<Vec<String>, StoreError> {
    let mut ids = vec![member.id.clone()];
    ids.extend(member.pn.clone());
    for sent in [Some(&member.id), member.pn.as_ref()].into_iter().flatten() {
        let Ok(parsed) = ChatId::parse(sent) else {
            continue;
        };
        let canonical = aliases::canonical(conn, session, &parsed)?;
        ids.extend(aliases::aliases_of(conn, session, &canonical)?);
        ids.push(canonical.to_string());
    }
    Ok(ids)
}

/// The settings as `settings_json` keeps them: `GroupInfo`'s names, sorted,
/// each known one.
fn settings_json(settings: &GroupSettings) -> String {
    let mut map = Map::new();
    let known = [
        (
            "membersCanAddNewMember",
            settings.members_can_add_new_member,
        ),
        ("membersCanSendMessages", settings.members_can_send_messages),
        (
            "newMembersApprovalRequired",
            settings.new_members_approval_required,
        ),
    ];
    for (name, value) in known {
        if let Some(value) = value {
            map.insert(name.to_owned(), Value::Bool(value));
        }
    }
    Value::Object(map).to_string()
}

/// The settings in `settings_json`: a key that is missing or not a bool is
/// not known.
fn settings_of(json: Option<&str>) -> Result<GroupSettings, StoreError> {
    let Some(json) = json else {
        return Ok(GroupSettings::default());
    };
    let corrupt = StoreError::Corrupt {
        table: "groups",
        column: "settings_json",
    };
    let value: Value = serde_json::from_str(json).map_err(|_| corrupt)?;
    let flag = |name: &str| value.get(name).and_then(Value::as_bool);
    Ok(GroupSettings {
        members_can_send_messages: flag("membersCanSendMessages"),
        members_can_add_new_member: flag("membersCanAddNewMember"),
        new_members_approval_required: flag("newMembersApprovalRequired"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{self as support, TempDir};

    fn group() -> ChatId {
        ChatId::parse("120363000000000001@g.us").expect("a group id")
    }

    fn member(id: &str, pn: Option<&str>, role: Option<&str>) -> Participant {
        Participant {
            id: id.to_owned(),
            pn: pn.map(str::to_owned),
            role: role.map(str::to_owned),
        }
    }

    /// The stored members as `(id, pn, role)`, by id.
    fn members(
        conn: &rusqlite::Connection,
        key: &SessionKey,
    ) -> Vec<(String, Option<String>, Option<String>)> {
        participants(&ReadConn::new(conn), key, &group())
            .expect("reads")
            .into_iter()
            .map(|member| (member.id, member.pn, member.role))
            .collect()
    }

    fn row(id: &str, pn: Option<&str>, role: &str) -> (String, Option<String>, Option<String>) {
        (id.to_owned(), pn.map(str::to_owned), Some(role.to_owned()))
    }

    /// Spec M3-22, R2: nothing is stored about a group at first. A refresh
    /// stores every field and when it ran; the group reads back as stored.
    #[test]
    fn a_group_is_stored_with_its_fields_and_when_it_was_fetched() {
        let dir = TempDir::new("groups-info");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &group()).expect("reads"),
            None
        );
        let fields = GroupFields {
            subject: Some("Team".to_owned()),
            description: Some("Plans".to_owned()),
            owner: Some("1@c.us".to_owned()),
            invite: Some("https://chat.whatsapp.com/X".to_owned()),
            settings: GroupSettings {
                members_can_send_messages: Some(false),
                members_can_add_new_member: Some(true),
                new_members_approval_required: Some(false),
            },
        };
        upsert_info(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &fields,
            InfoWrite::Replace,
            Some(100),
        )
        .expect("writes");
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &group()).expect("reads"),
            Some(StoredGroup {
                fields,
                fetched_at: Some(100),
                left_at: None,
            })
        );
        let settings: String = conn
            .query_row("SELECT settings_json FROM groups", [], |row| row.get(0))
            .expect("reads");
        assert_eq!(
            settings,
            r#"{"membersCanAddNewMember":true,"membersCanSendMessages":false,"newMembersApprovalRequired":false}"#,
            "GroupInfo's own names"
        );
    }

    /// Spec M3-22, R4, gotcha 13: an update writes only what it carries:
    /// the rest, each setting and when it was fetched stay.
    #[test]
    fn a_partial_update_keeps_what_it_does_not_carry() {
        let dir = TempDir::new("groups-partial");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let full = GroupFields {
            subject: Some("Team".to_owned()),
            description: Some("Plans".to_owned()),
            owner: None,
            invite: Some("https://chat.whatsapp.com/X".to_owned()),
            settings: GroupSettings {
                members_can_send_messages: Some(true),
                members_can_add_new_member: Some(false),
                new_members_approval_required: None,
            },
        };
        upsert_info(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &full,
            InfoWrite::Replace,
            Some(100),
        )
        .expect("writes");
        let patch = GroupFields {
            description: Some("New plans".to_owned()),
            settings: GroupSettings {
                new_members_approval_required: Some(true),
                ..GroupSettings::default()
            },
            ..GroupFields::default()
        };
        upsert_info(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &patch,
            InfoWrite::Patch,
            None,
        )
        .expect("patches");
        let stored = get(&ReadConn::new(&conn), &key, &group())
            .expect("reads")
            .expect("stored");
        assert_eq!(
            stored,
            StoredGroup {
                fields: GroupFields {
                    description: Some("New plans".to_owned()),
                    settings: GroupSettings {
                        new_members_approval_required: Some(true),
                        ..full.settings
                    },
                    ..full
                },
                fetched_at: Some(100),
                left_at: None,
            }
        );
    }

    /// Spec M3-22, R4: an event for a group nothing is stored about adds
    /// it, without a fetch time, so the drawer still refreshes it.
    #[test]
    fn an_event_adds_a_group_without_a_fetch_time() {
        let dir = TempDir::new("groups-event");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let subject = GroupFields {
            subject: Some("Team".to_owned()),
            ..GroupFields::default()
        };
        upsert_info(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &subject,
            InfoWrite::Patch,
            None,
        )
        .expect("writes");
        let stored = get(&ReadConn::new(&conn), &key, &group())
            .expect("reads")
            .expect("stored");
        assert_eq!(stored.fields, subject);
        assert_eq!(stored.fetched_at, None);
    }

    /// Spec M3-22, R3: a refresh's members replace the stored ones; a
    /// member who is `left` isn't stored, and one who went is dropped.
    #[test]
    fn replacing_members_drops_those_who_went_and_those_who_left() {
        let dir = TempDir::new("groups-replace");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let first = [
            member("1@lid", Some("1@c.us"), Some("superadmin")),
            member("2@lid", None, Some("admin")),
            member("3@lid", Some("3@c.us"), Some("participant")),
        ];
        replace_participants(&WriteConn::new(&conn), &key, &group(), &first).expect("writes");
        assert_eq!(
            members(&conn, &key),
            [
                row("1@lid", Some("1@c.us"), "superadmin"),
                row("2@lid", None, "admin"),
                row("3@lid", Some("3@c.us"), "participant"),
            ]
        );
        let second = [
            member("1@lid", Some("1@c.us"), Some("superadmin")),
            member("2@lid", Some("2@c.us"), Some("participant")),
            member("3@lid", Some("3@c.us"), Some("left")),
            member("4@lid", None, Some("weird")),
        ];
        replace_participants(&WriteConn::new(&conn), &key, &group(), &second).expect("writes");
        assert_eq!(
            members(&conn, &key),
            [
                row("1@lid", Some("1@c.us"), "superadmin"),
                row("2@lid", Some("2@c.us"), "participant"),
                row("4@lid", None, "weird"),
            ],
            "an unknown role is kept as sent"
        );
    }

    /// Spec M3-22, R4, gotcha 13: a join, a promote, a demote and a leave,
    /// each applied twice, end as applied once. A member matches by either
    /// of their ids.
    #[test]
    fn member_changes_are_idempotent_and_match_either_id() {
        let dir = TempDir::new("groups-apply");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let apply = |change, members: &[Participant]| {
            for _ in 0..2 {
                apply_participants(&WriteConn::new(&conn), &key, &group(), change, members)
                    .expect("applies");
            }
        };
        replace_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &[member("1@lid", Some("1@c.us"), Some("superadmin"))],
        )
        .expect("writes");

        apply(
            ParticipantChange::Join,
            &[member("2@lid", Some("2@c.us"), None)],
        );
        apply(
            ParticipantChange::Join,
            &[member("3@c.us", None, Some("participant"))],
        );
        assert_eq!(
            members(&conn, &key),
            [
                row("1@lid", Some("1@c.us"), "superadmin"),
                row("2@lid", Some("2@c.us"), "participant"),
                row("3@c.us", None, "participant"),
            ]
        );
        apply(
            ParticipantChange::Join,
            &[member("1@lid", Some("1@c.us"), None)],
        );
        assert_eq!(
            members(&conn, &key)[0],
            row("1@lid", Some("1@c.us"), "superadmin"),
            "a repeated join without a role keeps the creator's"
        );

        apply(ParticipantChange::Promote, &[member("2@c.us", None, None)]);
        assert_eq!(
            members(&conn, &key)[1],
            row("2@lid", Some("2@c.us"), "admin")
        );
        apply(ParticipantChange::Demote, &[member("2@lid", None, None)]);
        assert_eq!(
            members(&conn, &key)[1],
            row("2@lid", Some("2@c.us"), "participant")
        );
        apply(ParticipantChange::Promote, &[member("5@lid", None, None)]);
        assert_eq!(
            members(&conn, &key).last(),
            Some(&row("5@lid", None, "admin")),
            "a promote of someone unknown adds them"
        );

        apply(
            ParticipantChange::Leave,
            &[
                member("3@lid", Some("3@c.us"), None),
                member("2@c.us", None, None),
            ],
        );
        assert_eq!(
            members(&conn, &key),
            [
                row("1@lid", Some("1@c.us"), "superadmin"),
                row("5@lid", None, "admin"),
            ]
        );
    }

    /// Review M1: an event that names a member by the other id of the
    /// same person, known only from the alias table, changes the stored
    /// member: a join adds no second row, and a leave removes them.
    #[test]
    fn a_member_matches_by_the_alias_table_too() {
        let dir = TempDir::new("groups-alias");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (lid, phone) = (
            support::lid("100000000000044"),
            support::chat_id("44444444444"),
        );
        aliases::upsert(&WriteConn::new(&conn), &key, &lid, &phone).expect("learns the pair");
        replace_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &[member(&lid.to_string(), None, Some("admin"))],
        )
        .expect("writes");
        let by_phone = [member(&phone.to_string(), None, None)];
        apply_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            ParticipantChange::Join,
            &by_phone,
        )
        .expect("joins");
        assert_eq!(members(&conn, &key), [row(&lid.to_string(), None, "admin")]);
        apply_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            ParticipantChange::Leave,
            &by_phone,
        )
        .expect("leaves");
        assert_eq!(members(&conn, &key), []);
    }

    /// Fix round 2, M2: a whole group replaces what is stored: what it no
    /// longer has goes, its settings too, and `fetched_at` is kept when it
    /// isn't given (a join). An update keeps what it doesn't carry.
    #[test]
    fn a_whole_group_replaces_and_an_update_patches() {
        let dir = TempDir::new("groups-replace-info");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let full = GroupFields {
            subject: Some("Team".to_owned()),
            description: Some("Plans".to_owned()),
            owner: Some("1@c.us".to_owned()),
            invite: Some("https://chat.whatsapp.com/X".to_owned()),
            settings: GroupSettings {
                members_can_send_messages: Some(false),
                members_can_add_new_member: Some(false),
                new_members_approval_required: Some(true),
            },
        };
        let write = |fields: &GroupFields, how, at| {
            upsert_info(&WriteConn::new(&conn), &key, &group(), fields, how, at).expect("writes");
        };
        let read = || {
            get(&ReadConn::new(&conn), &key, &group())
                .expect("reads")
                .expect("stored")
        };
        write(&full, InfoWrite::Replace, Some(100));
        write(
            &GroupFields {
                description: Some("Still plans".to_owned()),
                ..GroupFields::default()
            },
            InfoWrite::Patch,
            None,
        );
        let patched = read();
        assert_eq!(patched.fields.invite, full.invite, "an update keeps it");
        assert_eq!(patched.fields.description.as_deref(), Some("Still plans"));
        assert_eq!(patched.fields.settings, full.settings);

        let smaller = GroupFields {
            subject: Some("Team".to_owned()),
            settings: GroupSettings {
                members_can_send_messages: Some(true),
                ..GroupSettings::default()
            },
            ..GroupFields::default()
        };
        write(&smaller, InfoWrite::Replace, Some(200));
        assert_eq!(read().fields, smaller, "a refresh replaces it all");
        assert_eq!(read().fetched_at, Some(200));
        write(&full, InfoWrite::Replace, None);
        assert_eq!(read().fields, full, "a join replaces it all");
        assert_eq!(read().fetched_at, Some(200), "and keeps the fetch time");
    }

    /// Review of fix round 2, Low 4: a whole group replaces settings that
    /// don't decode, where a patch can't read them.
    #[test]
    fn a_whole_group_heals_settings_that_do_not_decode() {
        let dir = TempDir::new("groups-heal");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let subject = GroupFields {
            subject: Some("Team".to_owned()),
            ..GroupFields::default()
        };
        let write = |how| upsert_info(&WriteConn::new(&conn), &key, &group(), &subject, how, None);
        write(InfoWrite::Replace).expect("writes");
        conn.execute("UPDATE groups SET settings_json = 'nope'", [])
            .expect("breaks it");
        assert!(write(InfoWrite::Patch).is_err(), "a patch merges");
        write(InfoWrite::Replace).expect("replaces");
        let stored = get(&ReadConn::new(&conn), &key, &group())
            .expect("reads")
            .expect("stored");
        assert_eq!(stored.fields, subject);
    }

    /// Fix round 2, L5: a leave removes every stored row of the person, by
    /// either id, also when two rows name them.
    #[test]
    fn a_leave_removes_every_row_of_the_person() {
        let dir = TempDir::new("groups-leave-all");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (lid, phone) = (
            support::lid("100000000000044"),
            support::chat_id("44444444444"),
        );
        aliases::upsert(&WriteConn::new(&conn), &key, &lid, &phone).expect("learns the pair");
        replace_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &[
                member(&lid.to_string(), None, Some("participant")),
                member(&phone.to_string(), None, Some("participant")),
                member("100000000000055@lid", None, Some("participant")),
            ],
        )
        .expect("writes");
        apply_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            ParticipantChange::Leave,
            &[member(&phone.to_string(), None, None)],
        )
        .expect("leaves");
        assert_eq!(
            members(&conn, &key),
            [row("100000000000055@lid", None, "participant")]
        );
    }

    /// Fix round 2, L10: a join whose member comes as `left` removes them,
    /// and adds nobody it doesn't know.
    #[test]
    fn a_join_as_left_removes_the_member() {
        let dir = TempDir::new("groups-join-left");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        replace_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &[member("1@lid", None, Some("admin"))],
        )
        .expect("writes");
        apply_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            ParticipantChange::Join,
            &[
                member("1@lid", None, Some("left")),
                member("2@lid", None, Some("left")),
            ],
        )
        .expect("joins");
        assert_eq!(members(&conn, &key), []);
    }

    /// Review M1, the other way: a member stored by their phone id matches
    /// an event that names them by their `@lid` alone.
    #[test]
    fn a_member_stored_by_phone_matches_their_lid() {
        let dir = TempDir::new("groups-alias-back");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let (lid, phone) = (
            support::lid("100000000000044"),
            support::chat_id("44444444444"),
        );
        aliases::upsert(&WriteConn::new(&conn), &key, &lid, &phone).expect("learns the pair");
        replace_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &[member(&phone.to_string(), None, Some("participant"))],
        )
        .expect("writes");
        let by_lid = [member(&lid.to_string(), None, None)];
        apply_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            ParticipantChange::Promote,
            &by_lid,
        )
        .expect("promotes");
        assert_eq!(
            members(&conn, &key),
            [row(&phone.to_string(), None, "admin")]
        );
    }

    /// Spec M3-22, R8: the account's leave is stored with its time, and a
    /// join clears it; each is idempotent. A group nothing is stored about
    /// is added.
    #[test]
    fn leaving_and_joining_again_sets_and_clears_left_at() {
        let dir = TempDir::new("groups-left");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let left = |conn: &rusqlite::Connection| {
            get(&ReadConn::new(conn), &key, &group())
                .expect("reads")
                .map(|group| group.left_at)
        };
        for _ in 0..2 {
            set_left(&WriteConn::new(&conn), &key, &group(), Some(500)).expect("writes");
        }
        assert_eq!(left(&conn), Some(Some(500)));
        assert_eq!(
            left_at(&ReadConn::new(&conn), &key, &group()).expect("reads"),
            Some(500)
        );
        for _ in 0..2 {
            set_left(&WriteConn::new(&conn), &key, &group(), None).expect("writes");
        }
        assert_eq!(left(&conn), Some(None));
    }

    /// Fix round 3, M1: `mark_left` records a leave only when none is
    /// stored, keeps the first time, and adds a group it doesn't know.
    #[test]
    fn marking_a_leave_keeps_the_first_time() {
        let dir = TempDir::new("groups-mark-left");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let left = || left_at(&ReadConn::new(&conn), &key, &group()).expect("reads");
        for at in [300, 300, 400] {
            mark_left(&WriteConn::new(&conn), &key, &group(), at).expect("marks");
        }
        assert_eq!(left(), Some(300));
        set_left(&WriteConn::new(&conn), &key, &group(), None).expect("joins");
        mark_left(&WriteConn::new(&conn), &key, &group(), 500).expect("marks");
        assert_eq!(left(), Some(500));
    }

    /// Groups belong to their session: another session's group of the same
    /// id is another group.
    #[test]
    fn a_group_belongs_to_its_session() {
        let dir = TempDir::new("groups-sessions");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let other = support::session_key(key.server, "other");
        crate::repo::sessions::upsert(&WriteConn::new(&conn), &support::session(other.clone()))
            .expect("adds a session");
        replace_participants(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &[member("1@lid", None, Some("admin"))],
        )
        .expect("writes");
        assert!(
            get(&ReadConn::new(&conn), &other, &group())
                .expect("reads")
                .is_none()
        );
        assert!(
            participants(&ReadConn::new(&conn), &other, &group())
                .expect("reads")
                .is_empty()
        );
    }

    /// Settings that don't decode name the place, never the value.
    #[test]
    fn settings_that_do_not_decode_are_corrupt() {
        let dir = TempDir::new("groups-corrupt");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        upsert_info(
            &WriteConn::new(&conn),
            &key,
            &group(),
            &GroupFields::default(),
            InfoWrite::Patch,
            None,
        )
        .expect("writes");
        conn.execute("UPDATE groups SET settings_json = 'nope'", [])
            .expect("breaks it");
        let error = get(&ReadConn::new(&conn), &key, &group()).expect_err("corrupt");
        assert!(
            matches!(
                error,
                StoreError::Corrupt {
                    table: "groups",
                    ..
                }
            ),
            "{error:?}"
        );
    }
}
