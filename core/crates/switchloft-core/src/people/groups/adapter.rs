//! `GET /api/{session}/groups/{id}` read per engine (spec M3-22, R2).
//!
//! WAHA documents this answer as untyped and engine-specific (research
//! contacts §3.4, gotcha 1), and no real capture of it exists yet: #64's
//! REST captures wait on #207, and research §10 lists the shapes as
//! unknown. So every engine's arm reads the documented `GroupInfo` fields
//! (research §4.6) until then: `subject`, `description`, `invite` and the
//! three settings. `owner` is read only from a top-level string field of
//! that name, which `GroupInfo` doesn't document. The real shapes come with
//! #207, and #210, which checks the adapters against the captures, covers
//! this one too.
//!
//! The members never come from here: `participants/v2` has them in one
//! shape on every engine (gotcha 1), so this answer's `participants` is
//! left unread.
//!
//! A field that is missing, `null` or of another type is `None`: reading
//! never fails. **Privacy:** the answer holds phone numbers and user
//! content; nothing here logs it.

use serde_json::Value;
use switchloft_store::repo::groups::{GroupFields, GroupSettings};
use waha_types::Engine;

/// What the answer says about the group, read the way `engine` sends it.
pub(crate) fn adapt(engine: Engine, raw: &Value) -> GroupFields {
    match engine {
        // Each engine's arm reads what that engine is known to send: so far,
        // only the documented shape is known for any of them (see the
        // module docs).
        Engine::Webjs => documented(raw),
        Engine::Wpp => documented(raw),
        Engine::Noweb => documented(raw),
        Engine::Gows => documented(raw),
        Engine::Unknown => documented(raw),
    }
}

/// Whether the answer says nothing about a group: not an object, or an
/// empty one. GOWS with its group storage off can answer so (research
/// receiving §8).
pub(crate) fn is_empty(raw: &Value) -> bool {
    raw.as_object().is_none_or(serde_json::Map::is_empty)
}

/// The documented `GroupInfo` fields (research contacts §4.6).
fn documented(raw: &Value) -> GroupFields {
    let text = |name: &str| raw.get(name).and_then(Value::as_str).map(str::to_owned);
    let flag = |name: &str| raw.get(name).and_then(Value::as_bool);
    GroupFields {
        subject: text("subject"),
        description: text("description"),
        owner: text("owner"),
        invite: text("invite"),
        settings: GroupSettings {
            members_can_send_messages: flag("membersCanSendMessages"),
            members_can_add_new_member: flag("membersCanAddNewMember"),
            new_members_approval_required: flag("newMembersApprovalRequired"),
        },
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ENGINES: [Engine; 5] = [
        Engine::Webjs,
        Engine::Wpp,
        Engine::Noweb,
        Engine::Gows,
        Engine::Unknown,
    ];

    /// Spec M3-22, R2: every engine reads the documented fields; `owner`
    /// only as a top-level string.
    #[test]
    fn every_engine_reads_the_documented_fields() {
        let raw = json!({
            "id": "1@g.us",
            "subject": "Team",
            "description": "Plans",
            "owner": "2@c.us",
            "invite": "https://chat.whatsapp.com/X",
            "membersCanSendMessages": false,
            "membersCanAddNewMember": true,
            "newMembersApprovalRequired": false,
            "participants": [{ "id": "3@lid", "role": "admin" }],
        });
        for engine in ENGINES {
            assert_eq!(
                adapt(engine, &raw),
                GroupFields {
                    subject: Some("Team".to_owned()),
                    description: Some("Plans".to_owned()),
                    owner: Some("2@c.us".to_owned()),
                    invite: Some("https://chat.whatsapp.com/X".to_owned()),
                    settings: GroupSettings {
                        members_can_send_messages: Some(false),
                        members_can_add_new_member: Some(true),
                        new_members_approval_required: Some(false),
                    },
                },
                "{engine:?}"
            );
        }
    }

    /// Spec M3-22, R2: a field that is missing, `null` or of another type
    /// is `None`, and no answer fails, not even one that isn't an object.
    #[test]
    fn what_is_missing_or_odd_is_none() {
        let odd = json!({
            "subject": 7,
            "description": null,
            "owner": { "server": "c.us", "user": "2" },
            "membersCanSendMessages": "false",
        });
        for raw in [odd, json!(null), json!([]), json!("x"), json!({})] {
            for engine in ENGINES {
                assert_eq!(
                    adapt(engine, &raw),
                    GroupFields::default(),
                    "{raw} {engine:?}"
                );
            }
        }
    }

    /// Spec M3-22, R9: an answer that isn't an object, or an empty one,
    /// says nothing about the group.
    #[test]
    fn an_empty_answer_is_empty() {
        for raw in [json!(null), json!({}), json!([]), json!("")] {
            assert!(is_empty(&raw), "{raw}");
        }
        assert!(!is_empty(&json!({ "id": "1@g.us" })));
    }
}
