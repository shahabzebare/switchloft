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
//! An answer whose `subject` isn't a string is in a shape this build
//! doesn't know (`GroupInfo` always has one): it is no group's details, as
//! storing it would replace what is known with nothing. Any other field
//! that is missing, `null` or of another type is `None`: reading never
//! fails. **Privacy:** the answer holds phone numbers and user content;
//! nothing here logs it, and [`Answer::Unrecognised`] keeps only the names
//! of its top-level fields.

use serde_json::Value;
use switchloft_store::repo::groups::{GroupFields, GroupSettings};
use waha_types::Engine;

/// The most field names [`Answer::Unrecognised`] keeps.
const MAX_KEYS: usize = 20;

/// What an answer is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    /// It says nothing about a group: not an object, or an empty one. GOWS
    /// with its group storage off can answer so (research receiving §8).
    Empty,
    /// An object in a shape this build doesn't know, with the names of its
    /// top-level fields (at most [`MAX_KEYS`]), never their values.
    Unrecognised(Vec<String>),
    /// The group's details.
    Group(GroupFields),
}

/// What the answer says about the group, read the way `engine` sends it.
pub(crate) fn read(engine: Engine, raw: &Value) -> Answer {
    let Some(object) = raw.as_object().filter(|object| !object.is_empty()) else {
        return Answer::Empty;
    };
    let fields = match engine {
        // Each engine's arm reads what that engine is known to send: so far,
        // only the documented shape is known for any of them (see the
        // module docs).
        Engine::Webjs => documented(raw),
        Engine::Wpp => documented(raw),
        Engine::Noweb => documented(raw),
        Engine::Gows => documented(raw),
        Engine::Unknown => documented(raw),
    };
    match fields {
        Some(fields) => Answer::Group(fields),
        None => Answer::Unrecognised(object.keys().take(MAX_KEYS).cloned().collect()),
    }
}

/// The documented `GroupInfo` fields (research contacts §4.6), or `None`
/// when it has no `subject` string.
fn documented(raw: &Value) -> Option<GroupFields> {
    let text = |name: &str| raw.get(name).and_then(Value::as_str).map(str::to_owned);
    let flag = |name: &str| raw.get(name).and_then(Value::as_bool);
    Some(GroupFields {
        subject: Some(text("subject")?),
        description: text("description"),
        owner: text("owner"),
        invite: text("invite"),
        settings: GroupSettings {
            members_can_send_messages: flag("membersCanSendMessages"),
            members_can_add_new_member: flag("membersCanAddNewMember"),
            new_members_approval_required: flag("newMembersApprovalRequired"),
        },
    })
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
                read(engine, &raw),
                Answer::Group(GroupFields {
                    subject: Some("Team".to_owned()),
                    description: Some("Plans".to_owned()),
                    owner: Some("2@c.us".to_owned()),
                    invite: Some("https://chat.whatsapp.com/X".to_owned()),
                    settings: GroupSettings {
                        members_can_send_messages: Some(false),
                        members_can_add_new_member: Some(true),
                        new_members_approval_required: Some(false),
                    },
                }),
                "{engine:?}"
            );
        }
    }

    /// Spec M3-22, R2: with a `subject` string, any other field that is
    /// missing, `null` or of another type is `None`.
    #[test]
    fn what_is_missing_or_odd_is_none() {
        let odd = json!({
            "subject": "Team",
            "description": null,
            "owner": { "server": "c.us", "user": "2" },
            "membersCanSendMessages": "false",
        });
        for engine in ENGINES {
            assert_eq!(
                read(engine, &odd),
                Answer::Group(GroupFields {
                    subject: Some("Team".to_owned()),
                    ..GroupFields::default()
                }),
                "{engine:?}"
            );
        }
    }

    /// Spec M3-22, R9: an answer that isn't an object, or an empty one,
    /// says nothing about the group.
    #[test]
    fn an_empty_answer_is_empty() {
        for raw in [json!(null), json!({}), json!([]), json!(""), json!(7)] {
            for engine in ENGINES {
                assert_eq!(read(engine, &raw), Answer::Empty, "{raw} {engine:?}");
            }
        }
    }

    /// Fix round 2, M1: an object without a `subject` string is in a shape
    /// this build doesn't know: only its field names are kept.
    #[test]
    fn a_foreign_shape_is_unrecognised_with_its_field_names_only() {
        let foreign = json!({ "JID": "1@g.us", "Name": "Team", "Topic": "Plans" });
        let numbered = json!({ "subject": 7, "description": "Plans" });
        for engine in ENGINES {
            assert_eq!(
                read(engine, &foreign),
                Answer::Unrecognised(vec![
                    "JID".to_owned(),
                    "Name".to_owned(),
                    "Topic".to_owned()
                ]),
                "{engine:?}"
            );
            assert!(matches!(read(engine, &numbered), Answer::Unrecognised(_)));
        }
        let many: serde_json::Map<String, Value> =
            (0..50).map(|n| (format!("k{n:02}"), json!(n))).collect();
        let Answer::Unrecognised(keys) = read(Engine::Gows, &Value::Object(many)) else {
            panic!("unrecognised");
        };
        assert_eq!(keys.len(), MAX_KEYS);
    }
}
