//! Event payload builders: equal to the #9 fixtures where those exist, and
//! snapshotted per engine (M3-02: R6, AC4).

use std::fs;

use serde_json::{Map, Value, json};
use waha_mock::Engine;
use waha_mock::builders::{
    Ack, Edit, GroupInfo, Participant, ParticipantsChange, PollVote, Reaction, Revoke, Role,
    group_v2_join, group_v2_leave, group_v2_participants, group_v2_update, message_ack,
    message_ack_group, message_edited, message_reaction, message_revoked, poll_vote,
    poll_vote_failed,
};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, LID_CHAT, ME, SESSION, UNKNOWN_LID};

use crate::common::{ENGINES, next_event, repo_root, start_engine, ws};

/// The payload of `tools/fixtures/events/{engine}/{event}/{case}.json`.
fn fixture_payload(engine: &str, event: &str, case: &str) -> Value {
    let path = repo_root()
        .join("tools/fixtures/events")
        .join(engine)
        .join(event)
        .join(format!("{case}.json"));
    let text = fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let envelope: Value = serde_json::from_str(&text).expect("a JSON fixture");
    envelope["payload"].clone()
}

const SENT: &str = "true_22222222222@c.us_AAAAAAAAAAAAAAAAAA10";

fn reaction(timestamp: f64, text: &str) -> Reaction {
    Reaction {
        id: "false_22222222222@c.us_AAAAAAAAAAAAAAAAAA20".to_owned(),
        from: ENGLISH_CHAT.to_owned(),
        from_me: false,
        participant: Some(ENGLISH_CHAT.to_owned()),
        to: ME.to_owned(),
        timestamp,
        text: text.to_owned(),
        message_id: SENT.to_owned(),
    }
}

#[test]
fn builders_reproduce_the_fixture_payloads() {
    // The fixtures differ per engine only in the reaction's timestamp.
    for (engine, folder, added_at, removed_at) in [
        (Engine::Webjs, "webjs", 1_767_225_608.853, 1_767_225_609.853),
        (Engine::Noweb, "noweb", 1_767_225_626.853, 1_767_225_627.853),
        (Engine::Gows, "gows", 1_767_225_644.853, 1_767_225_645.853),
    ] {
        assert_eq!(
            message_ack(engine, SENT, ENGLISH_CHAT, ME, Ack::Read),
            fixture_payload(folder, "message.ack", "read"),
            "{folder}"
        );
        assert_eq!(
            message_ack_group(
                engine,
                "true_120363000000000001@g.us_AAAAAAAAAAAAAAAAAA11",
                GROUP_CHAT,
                ME,
                UNKNOWN_LID,
                Ack::Read,
            ),
            fixture_payload(folder, "message.ack.group", "read"),
            "{folder}"
        );
        assert_eq!(
            message_reaction(engine, &reaction(added_at, "🙏")),
            fixture_payload(folder, "message.reaction", "add"),
            "{folder}"
        );
        assert_eq!(
            message_reaction(engine, &reaction(removed_at, "")),
            fixture_payload(folder, "message.reaction", "remove"),
            "{folder}"
        );
    }
}

/// One payload per engine, keyed by its name, as sorted pretty JSON.
fn per_engine(build: impl Fn(Engine) -> Value) -> String {
    let mut by_engine = Map::new();
    for engine in ENGINES {
        by_engine.insert(engine.as_str().to_owned(), build(engine));
    }
    let mut value = Value::Object(by_engine);
    value.sort_all_objects();
    serde_json::to_string_pretty(&value).expect("JSON")
}

const AT: i64 = 1_767_225_600;

fn edit() -> Edit {
    Edit {
        chat: GROUP_CHAT.to_owned(),
        me: ME.to_owned(),
        from_me: false,
        participant: Some(LID_CHAT.to_owned()),
        edited_message_id: "3EB0000000000000EDIT".to_owned(),
        action_id: "3EB0000000000ACTION1".to_owned(),
        body: "Edited text".to_owned(),
        timestamp: AT,
    }
}

fn revoke() -> Revoke {
    Revoke {
        chat: ENGLISH_CHAT.to_owned(),
        me: ME.to_owned(),
        from_me: false,
        participant: None,
        revoked_message_id: "3EB00000000000REVOKE".to_owned(),
        action_id: "3EB0000000000ACTION2".to_owned(),
        timestamp: AT,
    }
}

fn group() -> GroupInfo {
    GroupInfo {
        id: GROUP_CHAT.to_owned(),
        subject: "Switchloft Team".to_owned(),
        description: "Planning and updates.".to_owned(),
        invite: Some("https://chat.whatsapp.com/MOCKINVITE0001".to_owned()),
        members_can_add_new_member: false,
        members_can_send_messages: true,
        new_members_approval_required: false,
        participants: participants(),
    }
}

fn participants() -> Vec<Participant> {
    vec![
        Participant {
            id: LID_CHAT.to_owned(),
            pn: Some(ENGLISH_CHAT.to_owned()),
            role: Role::Admin,
        },
        Participant {
            id: UNKNOWN_LID.to_owned(),
            pn: None,
            role: Role::Participant,
        },
    ]
}

fn vote() -> PollVote {
    PollVote {
        chat: GROUP_CHAT.to_owned(),
        me: ME.to_owned(),
        poll_id: format!("true_{GROUP_CHAT}_3EB000000000000POLL1"),
        vote_id: format!("false_{GROUP_CHAT}_3EB000000000000VOTE1_{LID_CHAT}"),
        from_me: false,
        participant: Some(LID_CHAT.to_owned()),
        selected_options: vec!["Monday".to_owned()],
        timestamp: AT,
    }
}

#[test]
fn message_ack_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| message_ack(
        engine,
        SENT,
        ENGLISH_CHAT,
        ME,
        Ack::Device
    )));
}

#[test]
fn message_ack_group_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| message_ack_group(
        engine,
        &format!("true_{GROUP_CHAT}_3EB0000000000000ACK1"),
        GROUP_CHAT,
        ME,
        LID_CHAT,
        Ack::Read
    )));
}

#[test]
fn message_reaction_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| message_reaction(
        engine,
        &reaction(1_767_225_600.5, "👍")
    )));
}

#[test]
fn message_edited_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| message_edited(engine, &edit())));
}

#[test]
fn message_revoked_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| message_revoked(engine, &revoke())));
}

#[test]
fn group_v2_join_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| group_v2_join(engine, &group(), AT)));
}

#[test]
fn group_v2_leave_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| group_v2_leave(engine, GROUP_CHAT, AT)));
}

#[test]
fn group_v2_update_payload_per_engine() {
    let mut changes = Map::new();
    changes.insert("subject".to_owned(), json!("Switchloft Core Team"));
    insta::assert_snapshot!(per_engine(|engine| group_v2_update(
        engine, GROUP_CHAT, &changes, AT
    )));
}

#[test]
fn group_v2_participants_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| group_v2_participants(
        engine,
        GROUP_CHAT,
        ParticipantsChange::Promote,
        &participants(),
        AT
    )));
}

#[test]
fn poll_vote_payload_per_engine() {
    insta::assert_snapshot!(per_engine(|engine| poll_vote(engine, &vote())));
}

#[test]
fn poll_vote_failed_payload_per_engine() {
    insta::assert_snapshot!(per_engine(
        |engine| poll_vote_failed(engine, &vote()).unwrap_or(Value::Null)
    ));
}

#[test]
fn edited_payload_id_is_the_edited_message_on_webjs_only() {
    let edit = edit();
    for engine in ENGINES {
        let payload = message_edited(engine, &edit);
        let id = payload["id"].as_str().expect("an id");
        let wa_id = id.split('_').nth(2).expect("a serialized id");
        let expected = if engine == Engine::Webjs {
            &edit.edited_message_id
        } else {
            &edit.action_id
        };
        assert_eq!(wa_id, expected, "{engine}");
        assert_eq!(payload["editedMessageId"], edit.edited_message_id.as_str());
    }
}

#[test]
fn poll_vote_failed_is_never_built_for_wpp() {
    assert_eq!(poll_vote_failed(Engine::Wpp, &vote()), None);
    for engine in [Engine::Webjs, Engine::Noweb, Engine::Gows] {
        let failed = poll_vote_failed(engine, &vote()).expect("this engine emits it");
        assert_eq!(failed["vote"]["selectedOptions"], json!([]), "{engine}");
    }
}

#[tokio::test]
async fn a_built_payload_reaches_sockets_through_emit() {
    let mock = start_engine(Engine::Noweb).await;
    assert_eq!(mock.engine(), Engine::Noweb);
    let mut socket = ws(&mock, "x-api-key=dev-key&session=*&events=message.revoked").await;
    let payload = message_revoked(mock.engine(), &revoke());
    mock.emit(SESSION, "message.revoked", payload.clone())
        .expect("emit");
    let envelope = next_event(&mut socket).await;
    assert_eq!(envelope["event"], "message.revoked");
    assert_eq!(envelope["engine"], "NOWEB");
    assert_eq!(envelope["payload"], payload);
}
