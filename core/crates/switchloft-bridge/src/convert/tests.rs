//! What Dart gets, and what it never gets (spec M1-16, R3 and R5).

use serde_json::{Value, json};
use switchloft_core::events::{StoredChat, StoredMessage};
use switchloft_core::unread::UnreadTotals;

use super::*;
use crate::dto::{AppInfo, CapsDto, SettingDto, UiEventBatch};

const SERVER: &str = "01JD2V6Q9ZKX3Y8B5N7M4P1R0T";
const KEY_REF: &str = "waha-api-key/01JD2V6Q9ZKX3Y8B5N7M4P1R0T";

fn key() -> SessionKey {
    SessionKey {
        server: SERVER.parse().expect("a ULID"),
        name: "default".to_owned(),
    }
}

fn server_view(state: Option<ServerState>) -> ServerView {
    ServerView {
        server: Server {
            id: key().server,
            name: "Office".to_owned(),
            base_url: "http://waha.example.com".to_owned(),
            engine: Engine::Gows,
            version: Some("2026.10.1".parse().expect("a version")),
            tier: Tier::Plus,
            worker_id: Some("worker-1".to_owned()),
            key_ref: Some(KEY_REF.to_owned()),
            key_scope: Some("session:default".to_owned()),
            tls_mode: Some("system".to_owned()),
            insecure_http: true,
            ssh_profile_id: None,
            last_seen_at: Some(1_767_139_200),
        },
        state,
        session_count: 3,
    }
}

fn session_view(status: SessionStatus, data: Value) -> SessionView {
    SessionView {
        key: key(),
        data: StatusData::from_parts(&status, Some(data)),
        status,
        status_at: Some(1_767_225_647_123),
        me_id: Some("15550001111@c.us".parse().expect("an id")),
        me_lid: Some("100000000000001@lid".parse().expect("an id")),
        me_pushname: Some("Me".to_owned()),
        metadata_json: Some(r#"{"team":"sales"}"#.to_owned()),
        color: Some(4),
        last_activity_at: Some(1_767_139_200),
        unread: UnreadTotals {
            chats: 2,
            messages: 5,
            mentions: 1,
        },
    }
}

/// A DTO as JSON, with the names of its fields.
fn json_of(dto: &impl serde::Serialize) -> Value {
    serde_json::to_value(dto).expect("plain data")
}

#[test]
fn a_server_has_everything_but_its_keychain_entry() {
    assert_eq!(
        json_of(&server(server_view(Some(ServerState::Connected)))),
        json!({
            "id": SERVER,
            "name": "Office",
            "base_url": "http://waha.example.com",
            "engine": "Gows",
            "version": "2026.10.1",
            "tier": "Plus",
            "worker_id": "worker-1",
            "key_scope": { "Session": { "name": "default" } },
            "connection": "Connected",
            "insecure_http": true,
            "session_count": 3,
            "last_seen_at": 1_767_139_200,
        })
    );
    let engines = [
        (Engine::Webjs, "Webjs"),
        (Engine::Wpp, "Wpp"),
        (Engine::Noweb, "Noweb"),
        (Engine::Gows, "Gows"),
        (Engine::Unknown, "Unknown"),
    ];
    for (engine, name) in engines {
        let mut view = server_view(None);
        view.server.engine = engine;
        assert_eq!(json_of(&server(view))["engine"], name);
    }
    for (tier, name) in [
        (Tier::Core, "Core"),
        (Tier::Plus, "Plus"),
        (Tier::Unknown, "Unknown"),
    ] {
        let mut view = server_view(None);
        view.server.tier = tier;
        assert_eq!(json_of(&server(view))["tier"], name);
    }
    for (stored, scope) in [
        (Some("admin"), json!("Admin")),
        (Some("a newer app wrote this"), Value::Null),
        (None, Value::Null),
    ] {
        let mut view = server_view(None);
        view.server.key_scope = stored.map(str::to_owned);
        assert_eq!(json_of(&server(view))["key_scope"], scope);
    }
}

/// Every state the core has, with what the UI needs to tell them apart.
#[test]
fn each_connection_state_keeps_what_the_ui_needs() {
    let reconnecting = |reason| ServerState::Reconnecting { attempt: 7, reason };
    let dropped = |reason| ConnectionDto::Reconnecting { attempt: 7, reason };
    for (state, expected) in [
        (None, ConnectionDto::NotStarted),
        (Some(ServerState::Connecting), ConnectionDto::Connecting),
        (Some(ServerState::Connected), ConnectionDto::Connected),
        (Some(ServerState::AuthFailed), ConnectionDto::AuthFailed),
        (Some(ServerState::KeyMissing), ConnectionDto::KeyMissing),
        (Some(ServerState::Unusable), ConnectionDto::Unusable),
        (
            Some(reconnecting(DisconnectReason::Unauthorized)),
            dropped(DisconnectReasonDto::Unauthorized),
        ),
        (
            Some(reconnecting(DisconnectReason::Forbidden)),
            dropped(DisconnectReasonDto::Forbidden),
        ),
        (
            Some(reconnecting(DisconnectReason::HandshakeRejected {
                status: 502,
            })),
            dropped(DisconnectReasonDto::Rejected { status: 502 }),
        ),
        (
            Some(reconnecting(DisconnectReason::Closed {
                code: 1001,
                reason: "bye 15550001111".to_owned(),
            })),
            dropped(DisconnectReasonDto::Closed { code: 1001 }),
        ),
        (
            Some(reconnecting(DisconnectReason::PingTimeout)),
            dropped(DisconnectReasonDto::TimedOut),
        ),
        (
            Some(reconnecting(DisconnectReason::Network {
                message: "refused".to_owned(),
            })),
            dropped(DisconnectReasonDto::Network),
        ),
        (
            Some(reconnecting(DisconnectReason::ReconnectRequested)),
            dropped(DisconnectReasonDto::Reopening),
        ),
    ] {
        let what = format!("{state:?}");
        assert_eq!(server(server_view(state)).connection, expected, "{what}");
    }
}

/// `KeyUnavailable` itself is in `bridge/tests.rs`, where a keychain refuses.
#[test]
fn each_key_problem_has_its_dto() {
    for (problem, expected) in [
        (KeyProblem::Locked, KeyProblemDto::Locked),
        (KeyProblem::AccessDenied, KeyProblemDto::AccessDenied),
        (KeyProblem::NoKeychain, KeyProblemDto::NoKeychain),
        (KeyProblem::Failed, KeyProblemDto::Failed),
    ] {
        assert_eq!(key_problem(problem), expected);
    }
}

#[test]
fn a_session_has_its_status_and_its_account() {
    let view = session_view(SessionStatus::Stopped, Value::Null);
    assert_eq!(
        json_of(&session(view)),
        json!({
            "server_id": SERVER,
            "name": "default",
            "status": "Stopped",
            "status_data": "None",
            "status_at": 1_767_225_647_123_i64,
            "me_id": "15550001111@c.us",
            "me_pushname": "Me",
            "metadata": r#"{"team":"sales"}"#,
            "color": 4,
            "last_activity_at": 1_767_139_200,
            "unread_chats": 2,
            "unread_messages": 5,
            "unread_mentions": 1,
        })
    );
}

/// Spec M3-07, R7: each session's counts by its server and name, and the
/// sums, as the core has them.
#[test]
fn an_unread_summary_has_each_session_and_the_sums() {
    let work = SessionKey {
        name: "work".to_owned(),
        ..key()
    };
    let summary = UnreadSummary {
        per_session: vec![
            (
                key(),
                UnreadTotals {
                    chats: 2,
                    messages: 5,
                    mentions: 1,
                },
            ),
            (work, UnreadTotals::default()),
        ],
        total: UnreadTotals {
            chats: 2,
            messages: 5,
            mentions: 1,
        },
    };
    assert_eq!(
        json_of(&unread_summary(summary)),
        json!({
            "per_session": [
                {
                    "session": { "server_id": SERVER, "name": "default" },
                    "unread_chats": 2, "unread_messages": 5, "unread_mentions": 1,
                },
                {
                    "session": { "server_id": SERVER, "name": "work" },
                    "unread_chats": 0, "unread_messages": 0, "unread_mentions": 0,
                },
            ],
            "total_chats": 2,
            "total_messages": 5,
            "total_mentions": 1,
        })
    );
}

/// What comes with each status. The shapes are WAHA's (research sessions §4).
#[test]
fn each_status_brings_its_data() {
    let timelock = json!({ "reachoutTimelock": {
        "enforcementType": "RESTRICT_ALL_COMPANIONS", "isActive": true,
        "timeEnforcementEnds": 1_767_312_000 } });
    let capping = json!({ "messageCapping": {
        "cappingStatus": "SECOND_WARNING", "totalQuota": 100, "usedQuota": 90,
        "cycleStart": 1, "cycleEnd": 2 } });
    let ban = json!({ "reason": {
        "event": "TemporaryBan", "Code": 101, "Expire": 86_400_000_000_000_i64,
        "Message": "banned", "Raw": { "secret": "raw" } } });
    let logged_out = json!({ "reason": { "event": "LoggedOut", "Reason": 401 } });
    let cases = [
        (
            SessionStatus::Starting,
            json!(null),
            json!("Starting"),
            json!("None"),
        ),
        (
            SessionStatus::ScanQrCode,
            json!(null),
            json!("ScanQrCode"),
            json!("None"),
        ),
        (
            SessionStatus::Working,
            json!(null),
            json!("Working"),
            json!("None"),
        ),
        (
            SessionStatus::Working,
            timelock,
            json!("Working"),
            json!({ "Restricted": {
                "reachout_timelock": { "enforcement_type": "RESTRICT_ALL_COMPANIONS",
                    "is_active": true, "ends_at": 1_767_312_000 },
                "message_capping": null } }),
        ),
        (
            SessionStatus::Working,
            capping,
            json!("Working"),
            json!({ "Restricted": {
                "reachout_timelock": null,
                "message_capping": { "status": "SecondWarning", "total_quota": 100,
                    "used_quota": 90, "cycle_start": 1, "cycle_end": 2 } } }),
        ),
        (
            SessionStatus::PasskeyConfirmationRequired,
            json!({ "code": "1234" }),
            json!("PasskeyConfirmationRequired"),
            json!({ "PasskeyConfirmation": { "code": "1234" } }),
        ),
        (
            SessionStatus::Failed,
            ban,
            json!("Failed"),
            json!({ "Failed": { "reason": { "event": "TemporaryBan", "failure_code": null,
                "ban_code": 101, "ban_seconds": 86_400, "message": "banned" } } }),
        ),
        (
            SessionStatus::Failed,
            logged_out,
            json!("Failed"),
            json!({ "Failed": { "reason": { "event": "LoggedOut", "failure_code": 401,
                "ban_code": null, "ban_seconds": null, "message": null } } }),
        ),
        (
            SessionStatus::Failed,
            json!({ "reason": null }),
            json!("Failed"),
            json!({ "Failed": { "reason": null } }),
        ),
        (
            SessionStatus::from_wire("NEW_STATUS"),
            json!(null),
            json!({ "Unknown": { "status": "NEW_STATUS" } }),
            json!("None"),
        ),
    ];
    for (status, data, expected_status, expected_data) in cases {
        let view = session_view(status.clone(), data.clone());
        let dto = json_of(&session(view));
        assert_eq!(dto["status"], expected_status);
        assert_eq!(dto["status_data"], expected_data, "{status:?}");

        let told = event(core::UiEvent::SessionStatus {
            session: key(),
            data: StatusData::from_parts(&status, Some(data)),
            status,
            status_at: Some(5),
        });
        assert_eq!(
            json_of(&told),
            json!([{ "SessionStatus": {
                "session": { "server_id": SERVER, "name": "default" },
                "status": expected_status,
                "status_data": expected_data,
                "status_at": 5,
            } }])
        );
    }
}

/// The core keeps both back already. If one ever gets here, it ends here.
#[test]
fn a_passkey_challenge_and_unknown_data_never_reach_dart() {
    for (status, data) in [
        (
            SessionStatus::PasskeyRequired,
            json!({ "challenge": "CHALLENGE", "rpId": "web.whatsapp.com" }),
        ),
        (SessionStatus::ScanQrCode, json!({ "new": "CHALLENGE" })),
    ] {
        let dto = session(session_view(status, data));
        assert_eq!(dto.status_data, StatusDataDto::None);
    }
}

#[test]
fn the_other_events_name_their_session_and_no_messages_tell_nothing() {
    let gone = event(core::UiEvent::SessionRemoved { session: key() });
    let session = SessionRef {
        server_id: SERVER.to_owned(),
        name: "default".to_owned(),
    };
    assert_eq!(gone, [UiEvent::SessionRemoved(session)]);
    let changed = event(core::UiEvent::ServerChanged {
        server: server_view(None),
    });
    assert_eq!(changed, [UiEvent::ServerChanged(server(server_view(None)))]);
    let view = session_view(SessionStatus::Working, Value::Null);
    let upsert = event(core::UiEvent::SessionUpsert {
        session: view.clone(),
    });
    assert_eq!(upsert, [UiEvent::SessionUpsert(super::session(view))]);

    let messages: Vec<StoredMessage> = Vec::new();
    assert_eq!(event(core::UiEvent::MessagesUpsert { messages }), []);
}

/// A stored text `bare` of `chat` in [`key`]'s session, with the row id
/// `pk`.
fn stored_message(chat: &str, bare: &str, pk: i64) -> StoredMessage {
    use switchloft_core::events::Message;
    use switchloft_core::inbox::MessagePk;

    let chat_id: ChatId = chat.parse().expect("a chat id");
    StoredMessage {
        pk: MessagePk::new(pk),
        ord: 0,
        message: Message {
            session: key(),
            chat_id: chat_id.clone(),
            id: MessageId::parse(&format!("false_{chat}_{bare}")).expect("an id"),
            temp_id: None,
            sender_id: Some(chat_id),
            ts: 1_767_139_200 + pk,
            kind: "text".to_owned(),
            body: Some("a private text".to_owned()),
            has_media: false,
            media_hash: None,
            quoted_msg_id: None,
            quoted_body: None,
            ack: None,
            edited_at: None,
            revoked: false,
            source: None,
            extra_json: None,
            raw_json: Some("{}".to_owned()),
        },
    }
}

/// Spec M3-10, AC8 (R10): an upsert of messages in two chats is one
/// `MessagesChanged` per chat, in the order each chat first comes, with
/// its messages' row ids in the upsert's order. Nothing of the messages
/// themselves goes with it: Dart reads the ones it shows.
#[test]
fn a_messages_upsert_tells_each_chat_its_row_ids() {
    let (a, b) = ("15550001111@c.us", "120363000000000001@g.us");
    let messages = vec![
        stored_message(a, "A1", 11),
        stored_message(b, "B1", 12),
        stored_message(a, "A2", 13),
    ];
    let told = event(core::UiEvent::MessagesUpsert { messages });
    assert_eq!(
        told,
        [
            UiEvent::MessagesChanged {
                chat: chat_dto(a),
                pks: vec![11, 13],
            },
            UiEvent::MessagesChanged {
                chat: chat_dto(b),
                pks: vec![12],
            },
        ]
    );
    let text = serde_json::to_string(&told).expect("serializes");
    assert!(!text.contains("a private text"), "{text}");
}

/// Spec M3-10, AC8 (R10): a patch tells its message's chat its row id. A
/// patch and an upsert of the same message are told once each here; the
/// batch has its row id once (see `coalesce`).
#[test]
fn a_message_patch_tells_its_chat_its_row_id() {
    let a = "15550001111@c.us";
    let patched = event(core::UiEvent::MessagePatch {
        message: stored_message(a, "A1", 11),
        reactions: Vec::new(),
    });
    let changed = UiEvent::MessagesChanged {
        chat: chat_dto(a),
        pks: vec![11],
    };
    assert_eq!(patched, std::slice::from_ref(&changed));
    let upsert = event(core::UiEvent::MessagesUpsert {
        messages: vec![stored_message(a, "A1", 11)],
    });
    assert_eq!(upsert, [changed]);
}

/// Spec M3-10, AC8 (R10): a status update and a channel post send nothing,
/// as their chats send no `ChatChanged`; a chat the inbox lists in the
/// same upsert still is told.
#[test]
fn a_status_update_or_a_channel_post_sends_no_messages_changed() {
    let status = "status@broadcast";
    let channel = "120363000000000003@newsletter";
    for chat in [status, channel] {
        let upsert = event(core::UiEvent::MessagesUpsert {
            messages: vec![stored_message(chat, "S1", 21)],
        });
        assert_eq!(upsert, [], "{chat}");
        let patch = event(core::UiEvent::MessagePatch {
            message: stored_message(chat, "S1", 21),
            reactions: Vec::new(),
        });
        assert_eq!(patch, [], "{chat}");
    }
    let a = "15550001111@c.us";
    let mixed = event(core::UiEvent::MessagesUpsert {
        messages: vec![
            stored_message(status, "S2", 22),
            stored_message(a, "A1", 23),
        ],
    });
    assert_eq!(
        mixed,
        [UiEvent::MessagesChanged {
            chat: chat_dto(a),
            pks: vec![23],
        }]
    );
}

/// Spec M3-10, R10: one upsert of more than 500 messages of a chat tells it
/// with an empty list: read again what is shown.
#[test]
fn an_upsert_of_more_than_500_messages_of_a_chat_tells_an_empty_list() {
    let a = "15550001111@c.us";
    let at_most: Vec<StoredMessage> = (1..=500)
        .map(|pk| stored_message(a, &format!("M{pk}"), pk))
        .collect();
    let told = event(core::UiEvent::MessagesUpsert { messages: at_most });
    let [UiEvent::MessagesChanged { pks, .. }] = told.as_slice() else {
        panic!("one event: {told:?}");
    };
    assert_eq!(pks.len(), 500);
    let more: Vec<StoredMessage> = (1..=501)
        .map(|pk| stored_message(a, &format!("M{pk}"), pk))
        .collect();
    let told = event(core::UiEvent::MessagesUpsert { messages: more });
    assert_eq!(
        told,
        [UiEvent::MessagesChanged {
            chat: chat_dto(a),
            pks: Vec::new(),
        }]
    );
}

/// A stored chat of [`key`]'s session with this row id and time.
fn stored_chat(id: &str, pk: i64, last_ts: i64) -> StoredChat {
    use switchloft_core::events::Chat;
    use switchloft_core::inbox::ChatPk;

    StoredChat {
        pk: ChatPk::new(pk),
        chat: Chat {
            session: key(),
            chat_id: id.parse().expect("a chat id"),
            name: Some("a name".to_owned()),
            avatar_media: None,
            last_msg_pk: None,
            last_ts,
            unread: 1,
            unread_mentions: 0,
            archived: false,
            pinned: false,
            muted_until: None,
            draft: Some("a draft".to_owned()),
            raw_json: Some("{}".to_owned()),
        },
    }
}

/// The DTO of a chat of [`key`]'s session.
fn chat_dto(id: &str) -> ChatRef {
    ChatRef {
        server_id: SERVER.to_owned(),
        session: "default".to_owned(),
        chat_id: id.to_owned(),
    }
}

/// Spec M3-09, R11 (AC7): each chat of an upsert that the inbox can list is
/// one `ChatChanged`, in the upsert's order, with where it goes. A status
/// chat and a channel send none, and none of the chat's own data goes with
/// it: Dart reads its row.
#[test]
fn a_chats_upsert_tells_each_chat_the_inbox_can_list() {
    let chats = vec![
        stored_chat("15550001111@c.us", 4, 1_767_139_200),
        stored_chat("status@broadcast", 5, 1_767_139_300),
        stored_chat("120363000000000001@g.us", 6, 1_767_139_100),
        stored_chat("120363000000000003@newsletter", 7, 1_767_139_400),
    ];
    let told = event(core::UiEvent::ChatsUpsert { chats });
    assert_eq!(
        told,
        [
            UiEvent::ChatChanged {
                chat: chat_dto("15550001111@c.us"),
                last_ts: 1_767_139_200,
                pk: 4,
            },
            UiEvent::ChatChanged {
                chat: chat_dto("120363000000000001@g.us"),
                last_ts: 1_767_139_100,
                pk: 6,
            },
        ]
    );
    let text = serde_json::to_string(&told).expect("serializes");
    for private in ["a name", "a draft"] {
        assert!(!text.contains(private), "{private}");
    }
    let none: Vec<StoredChat> = Vec::new();
    assert_eq!(event(core::UiEvent::ChatsUpsert { chats: none }), []);
}

/// Spec M3-09, R11: a removed chat reaches Dart with the chat it was merged
/// into, when there is one, and then the survivor's messages changed, all of
/// them (spec M3-10, review M1). A chat gone for good tells nothing more.
#[test]
fn a_chat_removal_reaches_dart_with_its_survivor() {
    let lid = "100000000000001@lid";
    let phone = "15550001111@c.us";
    let merged = event(core::UiEvent::ChatRemoved {
        chat: chat_of(lid),
        merged_into: Some(chat_of(phone)),
    });
    assert_eq!(
        merged,
        [
            UiEvent::ChatRemoved {
                chat: chat_dto(lid),
                merged_into: Some(chat_dto(phone)),
            },
            // Spec M3-10, R10 (review M1): the merge moved the old chat's
            // messages into the survivor without telling them, so a thread
            // of it reads again what it shows.
            UiEvent::MessagesChanged {
                chat: chat_dto(phone),
                pks: Vec::new(),
            },
        ]
    );
    let gone = event(core::UiEvent::ChatRemoved {
        chat: chat_of(phone),
        merged_into: None,
    });
    assert_eq!(
        gone,
        [UiEvent::ChatRemoved {
            chat: chat_dto(phone),
            merged_into: None,
        }]
    );
}

/// Spec M3-03b, R2: a thread that a merge changed reaches Dart as all of
/// its messages changed, so a view of it reads again what it shows. A chat
/// the inbox doesn't list has no thread there, and tells nothing.
#[test]
fn a_changed_thread_reaches_dart_as_all_its_messages() {
    let phone = "15550001111@c.us";
    assert_eq!(
        event(core::UiEvent::ThreadChanged {
            chat: chat_of(phone)
        }),
        [UiEvent::MessagesChanged {
            chat: chat_dto(phone),
            pks: Vec::new(),
        }]
    );
    for unlisted in ["status@broadcast", "120363000000000003@newsletter"] {
        let told = event(core::UiEvent::ThreadChanged {
            chat: chat_of(unlisted),
        });
        assert_eq!(told, [], "{unlisted}");
    }
}

/// The two lists have the same actions in the same order, by name.
#[test]
fn every_action_has_its_dto() {
    for action in Action::ALL {
        let dto = capability((action, Capability::Yes));
        assert_eq!(json_of(&dto.action), format!("{action:?}"));
        assert_eq!(dto.support, SupportDto::Yes);
    }
    let support = |answer| capability((Action::Merge, answer)).support;
    assert_eq!(support(Capability::Unknown), SupportDto::Unknown);
    for (reason, expected) in [
        (Reason::EngineUnsupported, UnsupportedReasonDto::Engine),
        (
            Reason::VersionTooOld {
                min: "2026.3.1".parse().expect("a version"),
            },
            UnsupportedReasonDto::VersionTooOld {
                min: "2026.3.1".to_owned(),
            },
        ),
        (Reason::TierLimit, UnsupportedReasonDto::Tier),
        (Reason::SessionConfig, UnsupportedReasonDto::SessionConfig),
        (Reason::LearnedUnsupported, UnsupportedReasonDto::Learned),
        (Reason::KeyScope, UnsupportedReasonDto::KeyScope),
    ] {
        let expected = SupportDto::No { reason: expected };
        assert_eq!(support(Capability::No(reason)), expected);
    }
}

/// Spec M2-02, R10: each action Dart names is the core's.
#[test]
fn every_session_action_has_its_core_action() {
    for (dto, expected) in [
        (SessionActionDto::Start, SessionAction::Start),
        (SessionActionDto::Stop, SessionAction::Stop),
        (SessionActionDto::Restart, SessionAction::Restart),
        (
            SessionActionDto::Logout { purge_apps: false },
            SessionAction::Logout { purge_apps: false },
        ),
        (
            SessionActionDto::Logout { purge_apps: true },
            SessionAction::Logout { purge_apps: true },
        ),
        (SessionActionDto::Delete, SessionAction::Delete),
    ] {
        assert_eq!(session_action(dto), expected, "{dto:?}");
    }
}

#[test]
fn each_probe_step_and_state_has_its_dto() {
    for step in [
        ProbeStep::Normalize,
        ProbeStep::Ping,
        ProbeStep::Version,
        ProbeStep::Sessions,
        ProbeStep::SaveKey,
        ProbeStep::Connect,
    ] {
        for state in [StepState::Running, StepState::Done, StepState::Failed] {
            let event = progress("req-1".to_owned(), step, state);
            assert_eq!(
                json_of(&event),
                json!({ "ProbeProgress": { "request_id": "req-1",
                    "step": format!("{step:?}"), "state": format!("{state:?}") } })
            );
        }
    }
}

// ---- From Dart -----------------------------------------------------------------

#[test]
fn an_id_from_dart_that_is_not_one_is_invalid_input() {
    assert_eq!(server_id(SERVER), Ok(key().server));
    for text in ["", "default", "01JD2V6Q9ZKX3Y8B5N7M4P1R0"] {
        let error = server_id(text).expect_err("not an id");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{text:?}");
    }
    let chat = |chat_id: &str| ChatRef {
        server_id: SERVER.to_owned(),
        session: "default".to_owned(),
        chat_id: chat_id.to_owned(),
    };
    let expected = core::ChatRef {
        session: key(),
        chat_id: ChatId::parse("15550001111@c.us").expect("an id"),
    };
    assert_eq!(chat_ref(chat("15550001111@c.us")), Ok(expected));
    let error = chat_ref(chat("15550001111")).expect_err("not a chat id");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(!error.message.contains("15550001111"), "{error:?}");
}

// ---- The inbox and its threads (spec M3-08) -----------------------------------------

use proptest::prelude::*;
use switchloft_core::inbox::{
    ChatKind, ChatRow, MediaInfo, MediaState, MessagePk, MessageView, Person, Preview, Quoted,
    ReactionCount,
};
use switchloft_core::sync::kinds::MessageKind;
use waha_types::Ack;

use crate::dto::{
    AckDto, ChatKindDto, ChatRowDto, MediaDto, MediaStateDto, MessageDto, MessageKindDto,
    PersonDto, PreviewDto, QuotedDto, ReactionDto,
};

fn chat_of(id: &str) -> core::ChatRef {
    core::ChatRef {
        session: key(),
        chat_id: id.parse().expect("a chat id"),
    }
}

/// An inbox row with every field set.
fn chat_row() -> ChatRow {
    ChatRow {
        chat: chat_of("120363000000000001@g.us"),
        pk: switchloft_core::inbox::ChatPk::new(9),
        kind: ChatKind::Group,
        display_name: "Switchloft Team".to_owned(),
        avatar_path: Some("/cache/avatars/team.jpg".to_owned()),
        session_color: Some(4),
        last_ts: 1_767_139_200,
        preview: Some(Preview {
            kind: MessageKind::Voice,
            text: Some("listen".to_owned()),
            from_me: false,
            sender_name: Some("Alex Rivera".to_owned()),
            ack: Some(Ack::Device),
            revoked: false,
        }),
        unread: 3,
        unread_mentions: 1,
        archived: true,
        muted: true,
    }
}

/// The chat of [`message_view`].
fn thread() -> core::ChatRef {
    core::ChatRef {
        session: key(),
        chat_id: ChatId::parse("120363000000000001@g.us").expect("an id"),
    }
}

/// A message with every field set.
fn message_view() -> MessageView {
    let id = "false_120363000000000001@g.us_3EB0AAAA_15550002222@c.us";
    let quoted = "true_120363000000000001@g.us_3EB0BBBB";
    MessageView {
        pk: MessagePk::new(42),
        id: id.parse().expect("a message id"),
        from_me: false,
        sender: Some(Person {
            id: "15550002222@c.us".parse().expect("an id"),
            display_name: "+15550002222".to_owned(),
        }),
        ts: 1_767_139_200,
        kind: MessageKind::Image,
        body: Some("the plan".to_owned()),
        mentions: vec![Person {
            id: "15550001111@c.us".parse().expect("an id"),
            display_name: "Me".to_owned(),
        }],
        ack: Some(Ack::Read),
        failed: false,
        edited: true,
        revoked: false,
        quoted: Some(Quoted {
            msg: Some(MessageRef {
                session: key(),
                id: quoted.parse().expect("a message id"),
            }),
            sender_name: Some("Me".to_owned()),
            body: Some("send it".to_owned()),
            kind: MessageKind::Text,
        }),
        reactions: vec![ReactionCount {
            emoji: "👍".to_owned(),
            count: 2,
            mine: true,
        }],
        media: Some(MediaInfo {
            mime: Some("image/jpeg".to_owned()),
            filename: Some("plan.jpg".to_owned()),
            size: Some(1_024),
            width: Some(640),
            height: Some(480),
            duration_ms: None,
            state: MediaState::Ready,
            path: Some("/cache/media/ab/abcdef".to_owned()),
            thumb_path: Some("/cache/media/ab/abcdef-thumb".to_owned()),
        }),
    }
}

/// R6: an inbox row reaches Dart with every field, and its session's name.
#[test]
fn an_inbox_row_keeps_every_field() {
    let page = chat_page(inbox::ChatPage {
        items: vec![chat_row()],
        next: Some(ChatCursor {
            last_ts: 1_767_139_200,
            pk: switchloft_core::inbox::ChatPk::new(7),
        }),
    });
    let chat = ChatRef {
        server_id: SERVER.to_owned(),
        session: "default".to_owned(),
        chat_id: "120363000000000001@g.us".to_owned(),
    };
    assert_eq!(
        page.items,
        [ChatRowDto {
            chat,
            pk: 9,
            kind: ChatKindDto::Group,
            display_name: "Switchloft Team".to_owned(),
            avatar_path: Some("/cache/avatars/team.jpg".to_owned()),
            session_name: "default".to_owned(),
            session_color: Some(4),
            last_ts: 1_767_139_200,
            preview: Some(PreviewDto {
                kind: MessageKindDto::Voice,
                text: Some("listen".to_owned()),
                from_me: false,
                sender_name: Some("Alex Rivera".to_owned()),
                ack: Some(AckDto::Device),
                revoked: false,
            }),
            unread: 3,
            unread_mentions: 1,
            archived: true,
            muted: true,
        }]
    );
    let next = page.next.expect("a cursor");
    assert_eq!(
        chat_cursor(next),
        Ok(ChatCursor {
            last_ts: 1_767_139_200,
            pk: switchloft_core::inbox::ChatPk::new(7),
        })
    );
}

/// R7: a message reaches Dart with every field. What later tasks fill is
/// empty.
#[test]
fn a_message_keeps_every_field() {
    let cursor = |pk| MessageCursor {
        ts: 1_767_139_200,
        ord: -3,
        pk: MessagePk::new(pk),
    };
    let page = message_page(
        inbox::MessagePage {
            items: vec![message_view()],
            older: Some(cursor(42)),
            newer: None,
        },
        &thread(),
    );
    let person = |id: &str, name: &str| PersonDto {
        id: id.to_owned(),
        display_name: name.to_owned(),
    };
    assert_eq!(
        page.items,
        [MessageDto {
            pk: 42,
            msg_id: "false_120363000000000001@g.us_3EB0AAAA_15550002222@c.us".to_owned(),
            from_me: false,
            sender: Some(person("15550002222@c.us", "+15550002222")),
            ts: 1_767_139_200,
            kind: MessageKindDto::Image,
            body: Some("the plan".to_owned()),
            mentions: vec![person("15550001111@c.us", "Me")],
            ack: Some(AckDto::Read),
            failed: false,
            edited: true,
            revoked: false,
            quoted: Some(QuotedDto {
                msg: Some(MsgRef {
                    server_id: SERVER.to_owned(),
                    session: "default".to_owned(),
                    msg_id: "true_120363000000000001@g.us_3EB0BBBB".to_owned(),
                }),
                sender_name: Some("Me".to_owned()),
                body: Some("send it".to_owned()),
                kind: MessageKindDto::Text,
            }),
            reactions: vec![ReactionDto {
                emoji: "👍".to_owned(),
                count: 2,
                mine: true,
            }],
            media: Some(MediaDto {
                mime: Some("image/jpeg".to_owned()),
                filename: Some("plan.jpg".to_owned()),
                size: Some(1_024),
                width: Some(640),
                height: Some(480),
                duration_ms: None,
                state: MediaStateDto::Ready,
                path: Some("/cache/media/ab/abcdef".to_owned()),
                thumb_path: Some("/cache/media/ab/abcdef-thumb".to_owned()),
            }),
            location: None,
            vcards: None,
            poll: None,
            system: None,
        }]
    );
    assert_eq!(page.newer, None);
    let older = page.older.map(|older| message_cursor(older, &thread()));
    assert_eq!(older, Some(Ok(cursor(42))));
}

/// The kinds, ticks, chat kinds, media states and directions have their
/// DTOs, by name.
#[test]
fn every_kind_and_tick_has_its_dto() {
    for kind in MessageKind::ALL {
        let dto = message_kind(kind);
        let name = json_of(&dto);
        let expected = match kind {
            MessageKind::VCard => "VCard".to_owned(),
            kind => format!("{kind:?}"),
        };
        assert_eq!(name, expected);
    }
    for ack in [
        Ack::Error,
        Ack::Pending,
        Ack::Server,
        Ack::Device,
        Ack::Read,
        Ack::Played,
    ] {
        assert_eq!(json_of(&self::ack(ack)), format!("{ack:?}"));
    }
    for kind in [
        ChatKind::Direct,
        ChatKind::Group,
        ChatKind::Channel,
        ChatKind::Broadcast,
        ChatKind::Status,
    ] {
        assert_eq!(json_of(&chat_kind(kind)), format!("{kind:?}"));
    }
    for state in [
        MediaState::NotDownloaded,
        MediaState::Ready,
        MediaState::Failed,
        MediaState::Unavailable,
    ] {
        assert_eq!(json_of(&media_state(state)), format!("{state:?}"));
    }
    assert_eq!(direction(Direction::Older), inbox::Direction::Older);
    assert_eq!(direction(Direction::Newer), inbox::Direction::Newer);
}

/// R1, design notes: a cursor is opaque to Dart, and comes back as it
/// went, at either end of the ranges.
#[test]
fn a_cursor_comes_back_as_it_went() {
    use switchloft_core::inbox::ChatPk;

    for (ts, ord, pk) in [
        (0, 0, 1),
        (-5, -1, 2),
        (1_767_139_200, -40, 9_000),
        (i64::MIN, i64::MIN, i64::MAX),
    ] {
        let chat = ChatCursor {
            last_ts: ts,
            pk: ChatPk::new(pk),
        };
        assert_eq!(chat_cursor(chat_cursor_dto(chat)), Ok(chat));
        let message = MessageCursor {
            ts,
            ord,
            pk: MessagePk::new(pk),
        };
        let dto = message_cursor_dto(message, &thread());
        assert_eq!(message_cursor(dto, &thread()), Ok(message));
    }
}

/// A cursor that isn't one, or one of the other list, is `InvalidInput`.
#[test]
fn a_cursor_that_is_not_one_is_invalid_input() {
    use switchloft_core::inbox::ChatPk;

    let chat = chat_cursor_dto(ChatCursor {
        last_ts: 1,
        pk: ChatPk::new(2),
    });
    let message = message_cursor_dto(
        MessageCursor {
            ts: 1,
            ord: 0,
            pk: MessagePk::new(2),
        },
        &thread(),
    );
    assert_ne!(chat.value, message.value);
    let text = |value: &str| Cursor {
        value: value.to_owned(),
    };
    for bad in [
        text(""),
        text("garbage"),
        text("c1:1"),
        text("c1:1:2:3"),
        text("c1:x:2"),
        message.clone(),
    ] {
        let error = chat_cursor(bad.clone()).expect_err("not a chat cursor");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{bad:?}");
    }
    // `m1:` is the format before a cursor named its chat (spec M3-08b, R2),
    // and `m2:` the one before its keyset had where a message sorts in its
    // second (spec M3-06e).
    let scope = chat_scope(&thread());
    for bad in [
        text(""),
        text("m1:1:x"),
        text("m1:1:2"),
        text(&format!("m2:1:2:{scope}")),
        text("m3:1:0:2"),
        text("m3:1:0:2:"),
        text(&format!("m3:1:2:{scope}")),
        text(&format!("m3:x:0:2:{scope}")),
        text(&format!("m3:1:x:2:{scope}")),
        text(&format!("m3::0:2:{scope}")),
        text(&format!("m3:1::2:{scope}")),
        text(&format!("m3:1:0::{scope}")),
        chat,
    ] {
        let error = message_cursor(bad.clone(), &thread()).expect_err("not a message cursor");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{bad:?}");
    }
}

/// Spec M3-08b, AC2 (R2): a thread cursor names its chat. With another
/// chat, the same chat of another session, or of another server, it is
/// `InvalidInput`, like a cursor of the wrong kind. With its own chat it
/// comes back as it went, also when Dart names the chat in another form of
/// the same id.
#[test]
fn a_message_cursor_of_another_chat_is_invalid_input() {
    let chat = |server: &str, session: &str, id: &str| core::ChatRef {
        session: SessionKey {
            server: server.parse().expect("a ULID"),
            name: session.to_owned(),
        },
        chat_id: ChatId::parse(id).expect("an id"),
    };
    let mine = chat(SERVER, "default", "15550001111@c.us");
    let at = MessageCursor {
        ts: 1_767_139_200,
        ord: -7,
        pk: MessagePk::new(42),
    };
    let cursor = message_cursor_dto(at, &mine);
    assert_eq!(message_cursor(cursor.clone(), &mine), Ok(at));
    let same = chat(SERVER, "default", "15550001111@s.whatsapp.net");
    assert_eq!(message_cursor(cursor.clone(), &same), Ok(at));

    for other in [
        chat(SERVER, "default", "15550002222@c.us"),
        chat(SERVER, "default", "15550001111@lid"),
        chat(SERVER, "work", "15550001111@c.us"),
        chat("01JD2V6Q9ZKX3Y8B5N7M4P1R0V", "default", "15550001111@c.us"),
    ] {
        let error = message_cursor(cursor.clone(), &other).expect_err("of another chat");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{other:?}");
        assert!(!error.message.contains("15550001111"), "{error:?}");
    }
}

/// Spec M3-08b, R2: where a device's `:` in a chat id meets a `:` in a
/// session name, two chats still have different cursors. The chat id comes
/// before the session name in the text for this: the other way round, both
/// of these would be `x:1:2@lid`.
#[test]
fn a_device_and_a_session_name_never_run_together() {
    let chat = |name: &str, id: &str| core::ChatRef {
        session: SessionKey {
            server: SERVER.parse().expect("a ULID"),
            name: name.to_owned(),
        },
        chat_id: ChatId::parse(id).expect("an id"),
    };
    let (one, two) = (chat("x", "1:2@lid"), chat("x:1", "2@lid"));
    assert_ne!(chat_scope(&one), chat_scope(&two));
    let at = MessageCursor {
        ts: 1,
        ord: 0,
        pk: MessagePk::new(2),
    };
    let error = message_cursor(message_cursor_dto(at, &one), &two).expect_err("another chat");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

/// A chat of a session, from few letters, so that two chats often share
/// parts: a user part that can hold `:`, as a device's does, and a session
/// name that can hold `:` and `@`.
fn arb_chat() -> impl Strategy<Value = core::ChatRef> {
    let server = prop_oneof![Just(SERVER), Just("01JD2V6Q9ZKX3Y8B5N7M4P1R0V")];
    let suffix = prop_oneof![
        Just("c.us"),
        Just("s.whatsapp.net"),
        Just("lid"),
        Just("g.us")
    ];
    (server, "[0-9:]{1,4}", suffix, "[0-9a-z:@.]{0,5}").prop_map(|(server, user, suffix, name)| {
        core::ChatRef {
            session: SessionKey {
                server: server.parse().expect("a ULID"),
                name,
            },
            chat_id: ChatId::parse(&format!("{user}@{suffix}")).expect("an id"),
        }
    })
}

/// A chat, and one that differs from it in one part only, or in both its
/// chat id and its session name, where the text between them could move.
fn arb_neighbours() -> impl Strategy<Value = (core::ChatRef, core::ChatRef)> {
    (arb_chat(), arb_chat(), 0..4_u8).prop_map(|(mine, other, part)| {
        let mut near = mine.clone();
        match part {
            0 => near.session.server = other.session.server,
            1 => near.session.name = other.session.name,
            2 => near.chat_id = other.chat_id,
            _ => {
                near.session.name = other.session.name;
                near.chat_id = other.chat_id;
            }
        }
        (mine, near)
    })
}

/// Two chats whose user part and session name, joined by `:`, are one text
/// split at another `:`: the session `n` with the chat `a:b@s`, and the
/// session `n:a` with the chat `b@s`, either way round. Put the session
/// name before the chat id, and both would be `<server>:n:a:b@s`.
fn arb_shifted() -> impl Strategy<Value = (core::ChatRef, core::ChatRef)> {
    let suffix = prop_oneof![Just("c.us"), Just("lid"), Just("g.us")];
    (
        "[0-9:]{1,2}",
        "[0-9]{1,2}",
        "[0-9a-z:@.]{0,3}",
        suffix,
        any::<bool>(),
    )
        .prop_map(|(a, b, n, suffix, swap)| {
            let chat = |name: String, id: String| core::ChatRef {
                session: SessionKey {
                    server: SERVER.parse().expect("a ULID"),
                    name,
                },
                chat_id: ChatId::parse(&id).expect("an id"),
            };
            let one = chat(n.clone(), format!("{a}:{b}@{suffix}"));
            let two = chat(format!("{n}:{a}"), format!("{b}@{suffix}"));
            if swap { (two, one) } else { (one, two) }
        })
}

proptest! {
    /// Spec M3-08b, R2: any text sent back as a thread cursor is a cursor or
    /// `InvalidInput`, never a panic.
    #[test]
    fn any_text_is_a_thread_cursor_or_invalid_input(
        text in "\\PC{0,40}|m3:-?[0-9]{0,3}:-?[0-9]{0,3}:[0-9]{0,3}:[0-9A-Z]{0,26}:\\PC{0,20}",
        chat in arb_chat(),
    ) {
        if let Err(error) = message_cursor(Cursor { value: text }, &chat) {
            prop_assert_eq!(error.code, ErrorCode::InvalidInput);
        }
    }

    /// Spec M3-08b, R2, with spec M3-06e: text with this chat's scope is a
    /// cursor only when its three numbers parse and nothing follows the
    /// scope.
    #[test]
    fn a_cursor_with_its_chats_scope_is_taken_only_whole(
        ts in "-?[0-9]{0,3}",
        ord in "-?[0-9]{0,3}",
        pk in "-?[0-9]{0,3}",
        tail in prop_oneof![Just(String::new()), "\\PC{1,10}"],
        chat in arb_chat(),
    ) {
        let text = format!("m3:{ts}:{ord}:{pk}:{}{tail}", chat_scope(&chat));
        let whole = tail.is_empty()
            && ts.parse::<i64>().is_ok()
            && ord.parse::<i64>().is_ok()
            && pk.parse::<i64>().is_ok();
        let result = message_cursor(Cursor { value: text }, &chat);
        if whole {
            let at = MessageCursor {
                ts: ts.parse().expect("parsed above"),
                ord: ord.parse().expect("parsed above"),
                pk: MessagePk::new(pk.parse().expect("parsed above")),
            };
            prop_assert_eq!(result, Ok(at));
        } else {
            prop_assert_eq!(result.map_err(|error| error.code), Err(ErrorCode::InvalidInput));
        }
    }

    /// Spec M3-08b, R2: a thread cursor comes back as it went with its own
    /// chat, and is `InvalidInput` with any other, whose id the error
    /// doesn't repeat. The other chat differs in one part, in both its chat
    /// id and its session name, or is the same text split at another `:`
    /// ([`arb_shifted`]). So no two chats share a cursor's text, even when a
    /// user part holds `:` and a session name holds `:` and `@`.
    #[test]
    fn a_thread_cursor_is_for_its_own_chat_only(
        ts in any::<i64>(),
        ord in any::<i64>(),
        pk in any::<i64>(),
        (mine, other) in prop_oneof![arb_neighbours(), arb_shifted()],
    ) {
        let at = MessageCursor { ts, ord, pk: MessagePk::new(pk) };
        let cursor = message_cursor_dto(at, &mine);
        prop_assert_eq!(message_cursor(cursor.clone(), &mine), Ok(at));
        if other != mine {
            let result = message_cursor(cursor, &other);
            prop_assert!(
                matches!(
                    &result,
                    Err(error) if error.code == ErrorCode::InvalidInput && !error.message.contains('@')
                ),
                "{:?}",
                result
            );
        }
    }
}

/// R2: Dart's query reaches the core as it was, its sessions and cursor
/// parsed.
#[test]
fn an_inbox_query_reaches_the_core() {
    use switchloft_core::inbox::ChatPk;

    let cursor = ChatCursor {
        last_ts: 10,
        pk: ChatPk::new(3),
    };
    let query = InboxQuery {
        sessions: vec![SessionRef {
            server_id: SERVER.to_owned(),
            name: "default".to_owned(),
        }],
        unread_only: true,
        groups_only: true,
        label_id: Some("7".to_owned()),
        archived: true,
        cursor: Some(chat_cursor_dto(cursor)),
        limit: 25,
    };
    assert_eq!(
        inbox_query(query.clone()),
        Ok(inbox::InboxQuery {
            sessions: vec![key()],
            unread_only: true,
            groups_only: true,
            label_id: Some("7".to_owned()),
            archived: true,
            cursor: Some(cursor),
            limit: 25,
        })
    );
    let elsewhere = InboxQuery {
        sessions: vec![SessionRef {
            server_id: "not a server".to_owned(),
            name: "default".to_owned(),
        }],
        ..query
    };
    let error = inbox_query(elsewhere).expect_err("not a server");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

/// R4: the message Dart names is in the chat's session, or it is
/// `InvalidInput`; and a stored message goes to Dart by its session.
#[test]
fn a_message_reference_is_in_its_chats_session() {
    let chat = chat_of("15550002222@c.us");
    let id = "false_15550002222@c.us_3EB0AAAA";
    let msg = |server_id: &str, session: &str, msg_id: &str| MsgRef {
        server_id: server_id.to_owned(),
        session: session.to_owned(),
        msg_id: msg_id.to_owned(),
    };
    assert_eq!(
        message_id(msg(SERVER, "default", id), &chat),
        Ok(id.parse().expect("an id"))
    );
    for bad in [
        msg(SERVER, "work", id),
        msg("01JD2V6Q9ZKX3Y8B5N7M4P1R0V", "default", id),
        msg(SERVER, "default", "3EB0AAAA"),
    ] {
        let error = message_id(bad, &chat).expect_err("not this session's");
        assert_eq!(error.code, ErrorCode::InvalidInput);
    }
    let stored = MessageRef {
        session: key(),
        id: id.parse().expect("an id"),
    };
    assert_eq!(msg_ref(stored), msg(SERVER, "default", id));
}

// ---- No key for Dart (AC3) ---------------------------------------------------------

/// The names no field that goes to Dart may have.
const FORBIDDEN: [&str; 5] = ["key", "api_key", "key_ref", "secret", "passphrase"];

/// The names of every field in `value`, at any depth.
fn fields(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (name, value) in map {
                found.push(name.clone());
                fields(value, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| fields(item, found)),
        _ => {}
    }
}

/// AC3 (R5): no type that a function or an event returns has a field for a
/// key, and the one the core has in its row is nowhere in the values.
#[test]
fn nothing_that_goes_to_dart_has_a_field_for_a_key() {
    let failed = session_view(
        SessionStatus::Failed,
        json!({ "reason": { "event": "LoggedOut" } }),
    );
    let working = session_view(
        SessionStatus::Working,
        json!({
            "reachoutTimelock": { "enforcementType": "A", "isActive": true },
            "messageCapping": { "cappingStatus": "X", "totalQuota": 1, "usedQuota": 1 } }),
    );
    let problem = BridgeError {
        code: ErrorCode::Keychain,
        message: "the keychain failed".to_owned(),
        trace_id: Some("trace".to_owned()),
        retry_after_secs: None,
    };
    let min = "2026.3.1".parse().expect("a version");
    let status = core::UiEvent::SessionStatus {
        session: key(),
        status: SessionStatus::Working,
        data: StatusData::None,
        status_at: None,
    };
    let samples = [
        json_of(&AppInfo {
            app_version: "0.0.0".to_owned(),
            core_version: "0.0.0".to_owned(),
            schema_version: 5,
        }),
        json_of(&vec![server(server_view(Some(
            ServerState::Reconnecting {
                attempt: 1,
                reason: DisconnectReason::Closed {
                    code: 1001,
                    reason: String::new(),
                },
            },
        )))]),
        json_of(&vec![session(failed), session(working.clone())]),
        json_of(&CapsDto {
            capabilities: vec![capability((
                Action::Merge,
                Capability::No(Reason::VersionTooOld { min }),
            ))],
        }),
        json_of(&vec![SettingDto {
            name: "language".to_owned(),
            value_json: "\"ar\"".to_owned(),
        }]),
        json_of(&problem),
        json_of(&chat_page(inbox::ChatPage {
            items: vec![chat_row()],
            next: None,
        })),
        json_of(&message_page(
            inbox::MessagePage {
                items: vec![message_view()],
                older: None,
                newer: None,
            },
            &thread(),
        )),
        json_of(&UiEventBatch {
            events: [
                vec![
                    UiEvent::ServerChanged(server(server_view(None))),
                    UiEvent::SessionUpsert(session(working)),
                ],
                event(status),
                event(core::UiEvent::SessionRemoved { session: key() }),
                vec![
                    progress("req-1".to_owned(), ProbeStep::SaveKey, StepState::Running),
                    UiEvent::Error(problem),
                ],
            ]
            .concat(),
        }),
    ];
    for sample in &samples {
        let mut found = Vec::new();
        fields(sample, &mut found);
        assert!(!found.is_empty());
        for name in found {
            assert!(!FORBIDDEN.contains(&name.as_str()), "{name} in {sample}");
        }
        assert!(!sample.to_string().contains("waha-api-key"), "{sample}");
    }
}

/// The samples above are made by hand. This reads the source, so a type or a
/// field that somebody adds later counts too.
#[test]
fn only_the_two_inputs_declare_a_field_for_a_key() {
    let source = include_str!("../dto.rs");
    let mut item = "";
    let mut found = Vec::new();
    for line in source.lines() {
        if let Some(rest) = line
            .strip_prefix("pub struct ")
            .or(line.strip_prefix("pub enum "))
        {
            item = rest.split([' ', '<']).next().unwrap_or_default();
        }
        let field = line.trim().trim_start_matches("pub ").split_once(": ");
        if let Some((name, _)) = field
            && FORBIDDEN.contains(&name)
        {
            found.push((item, name));
        }
    }
    assert_eq!(
        found,
        [
            ("AddServerInput", "api_key"),
            ("ServerPatchInput", "api_key"),
        ]
    );
}

/// R5: a log line or a panic that prints an input has nothing of it.
#[test]
fn the_debug_of_an_input_hides_what_was_typed() {
    use crate::dto::{AddServerInput, ServerPatchInput};

    let typed = "https://me:PASSWORD@waha.example.com/?x-api-key=URL-KEY";
    let add = AddServerInput {
        request_id: "req-1".to_owned(),
        name: None,
        base_url: typed.to_owned(),
        api_key: "SECRET-KEY".to_owned(),
        session_name: Some("default".to_owned()),
    };
    let patch = ServerPatchInput {
        name: Some("Office".to_owned()),
        base_url: Some(typed.to_owned()),
        api_key: Some("SECRET-KEY".to_owned()),
    };
    let empty = ServerPatchInput {
        name: None,
        base_url: None,
        api_key: None,
    };
    for debug in [format!("{add:?}"), format!("{patch:?}")] {
        for secret in ["SECRET-KEY", "PASSWORD", "URL-KEY"] {
            assert!(!debug.contains(secret), "{debug}");
        }
        assert!(debug.contains("***"), "{debug}");
    }
    assert!(format!("{add:?}").contains("req-1"));
    assert!(!format!("{empty:?}").contains("***"), "{empty:?}");
}

// ---- Media (spec M3-12) -------------------------------------------------------------

use crate::dto::{MediaFileDto, MediaVariant};

fn media_msg() -> MessageRef {
    MessageRef {
        session: key(),
        id: MessageId::parse("false_15550001111@c.us_3EB0MEDIA").expect("an id"),
    }
}

fn media_msg_dto() -> MsgRef {
    MsgRef {
        server_id: SERVER.to_owned(),
        session: "default".to_owned(),
        msg_id: "false_15550001111@c.us_3EB0MEDIA".to_owned(),
    }
}

/// R10, R11: `MediaReady` reaches Dart with its message, variant, local path
/// and size, and nothing else.
#[test]
fn media_ready_reaches_dart_with_a_local_path() {
    for (variant, dto) in [
        (media::MediaVariant::Original, MediaVariant::Original),
        (media::MediaVariant::Thumb, MediaVariant::Thumb),
        (media::MediaVariant::Preview, MediaVariant::Preview),
    ] {
        let ready = event(core::UiEvent::MediaReady {
            msg: media_msg(),
            variant,
            path: "/cache/media/ab/abcd".to_owned(),
            width: Some(64),
            height: Some(48),
        });
        assert_eq!(
            ready,
            [UiEvent::MediaReady {
                msg: media_msg_dto(),
                variant: dto,
                path: "/cache/media/ab/abcd".to_owned(),
                width: Some(64),
                height: Some(48),
            }]
        );
    }
}

/// R8: the variant Dart names is the core's, and a file comes back whole.
#[test]
fn a_media_variant_and_a_media_file_convert() {
    assert_eq!(
        media_variant(MediaVariant::Original),
        media::MediaVariant::Original
    );
    assert_eq!(
        media_variant(MediaVariant::Thumb),
        media::MediaVariant::Thumb
    );
    assert_eq!(
        media_variant(MediaVariant::Preview),
        media::MediaVariant::Preview
    );
    let file = media_file(media::MediaFile {
        path: "/cache/media/ab/abcd-thumb".to_owned(),
        width: Some(640),
        height: Some(480),
        bytes: 1234,
        mime: Some("image/jpeg".to_owned()),
    });
    assert_eq!(
        file,
        MediaFileDto {
            path: "/cache/media/ab/abcd-thumb".to_owned(),
            width: Some(640),
            height: Some(480),
            bytes: 1234,
            mime: Some("image/jpeg".to_owned()),
        }
    );
    assert_eq!(
        json_of(&media_state(MediaState::Unavailable)),
        json!("Unavailable")
    );
}

/// R8: a message Dart names is the core's; one that isn't is invalid input,
/// and the error doesn't repeat it.
#[test]
fn a_message_from_dart_is_the_cores_or_invalid_input() {
    assert_eq!(message_ref(media_msg_dto()), Ok(media_msg()));
    for bad in [
        MsgRef {
            msg_id: "3EB0MEDIA".to_owned(),
            ..media_msg_dto()
        },
        MsgRef {
            server_id: "nope".to_owned(),
            ..media_msg_dto()
        },
    ] {
        let error = message_ref(bad).expect_err("not a message");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert!(!error.message.contains("15550001111"), "{error:?}");
    }
}

// ---- Search (spec M3-21) -------------------------------------------------------

fn search_dto(text: &str) -> SearchQueryDto {
    SearchQueryDto {
        text: text.to_owned(),
        sessions: vec![SessionRef {
            server_id: SERVER.to_owned(),
            name: "default".to_owned(),
        }],
        chat: None,
        sender: None,
        from_ts: None,
        to_ts: None,
        cursor: None,
        limit: 20,
    }
}

fn hit(ts: i64) -> search::SearchHit {
    search::SearchHit {
        msg: MessageRef {
            session: key(),
            id: MessageId::parse("false_15550001111@c.us_ABC").expect("an id"),
        },
        chat: thread(),
        chat_name: "Layla".to_owned(),
        session_name: "default".to_owned(),
        session_color: Some(2),
        sender_name: Some("Layla".to_owned()),
        ts,
        snippet: search::Snippet {
            text: "…see you at the café…".to_owned(),
            highlights: vec![search::Highlight { start: 17, end: 21 }],
        },
    }
}

/// R1, R4: a page's hits go to Dart field by field, with their message,
/// chat, names, color and snippet; its cursor names the query.
#[test]
fn a_search_page_goes_to_dart_field_by_field() {
    let (query, scope) = search_query(search_dto("café")).expect("a query");
    assert_eq!(query.sessions, [key()]);
    let at = MessageCursor {
        ts: 7,
        ord: -1,
        pk: MessagePk::new(42),
    };
    let page = search_page(
        search::SearchPage {
            items: vec![hit(7)],
            next: Some(at),
            total: Some(1_000),
        },
        &scope,
    );
    assert_eq!(
        serde_json::to_value(&page.items).expect("plain data"),
        json!([{
            "msg": {
                "server_id": SERVER,
                "session": "default",
                "msg_id": "false_15550001111@c.us_ABC",
            },
            "chat": {
                "server_id": SERVER,
                "session": "default",
                "chat_id": thread().chat_id.to_string(),
            },
            "chat_name": "Layla",
            "session_name": "default",
            "session_color": 2,
            "sender_name": "Layla",
            "ts": 7,
            "snippet": {
                "text": "…see you at the café…",
                "highlights": [{ "start": 17, "end": 21 }],
            },
        }])
    );
    assert_eq!(page.total, Some(1_000));
    let next = page.next.expect("a cursor");
    let again = SearchQueryDto {
        cursor: Some(next),
        ..search_dto("café")
    };
    assert_eq!(
        search_query(again).expect("the same query").0.cursor,
        Some(at)
    );
}

/// D3: a search cursor is for its query only. With another text, sessions,
/// chat, sender or dates it is `InvalidInput`, and so is a thread's cursor
/// or text that isn't one; the same query with another limit takes it, and
/// so does a sender of only white space, which is no sender (review 2, L6),
/// or the same sender with white space around it.
#[test]
fn a_search_cursor_of_another_query_is_invalid_input() {
    let (_, scope) = search_query(search_dto("hello")).expect("a query");
    let at = MessageCursor {
        ts: 1_767_139_200,
        ord: 0,
        pk: MessagePk::new(9),
    };
    let cursor = search_cursor_dto(at, &scope);
    let with = |dto: SearchQueryDto| SearchQueryDto {
        cursor: Some(cursor.clone()),
        ..dto
    };
    assert_eq!(
        search_query(with(SearchQueryDto {
            limit: 5,
            ..search_dto("hello")
        }))
        .map(|(query, _)| query.cursor),
        Ok(Some(at))
    );
    for blank in ["", "  "] {
        let same = search_query(with(SearchQueryDto {
            sender: Some(blank.to_owned()),
            ..search_dto("hello")
        }));
        assert_eq!(
            same.map(|(query, _)| (query.cursor, query.sender)),
            Ok((Some(at), None)),
            "{blank:?} is no sender"
        );
    }
    let (_, layla) = search_query(SearchQueryDto {
        sender: Some("layla".to_owned()),
        ..search_dto("hello")
    })
    .expect("a query");
    let padded = SearchQueryDto {
        sender: Some(" layla ".to_owned()),
        cursor: Some(search_cursor_dto(at, &layla)),
        ..search_dto("hello")
    };
    assert_eq!(
        search_query(padded).map(|(query, _)| query.sender),
        Ok(Some("layla".to_owned()))
    );
    let others = [
        search_dto("hello world"),
        search_dto("Hello"),
        SearchQueryDto {
            sessions: vec![],
            ..search_dto("hello")
        },
        SearchQueryDto {
            chat: Some(ChatRef {
                server_id: SERVER.to_owned(),
                session: "default".to_owned(),
                chat_id: "15550001111@c.us".to_owned(),
            }),
            ..search_dto("hello")
        },
        SearchQueryDto {
            sender: Some("layla".to_owned()),
            ..search_dto("hello")
        },
        SearchQueryDto {
            from_ts: Some(0),
            ..search_dto("hello")
        },
        SearchQueryDto {
            to_ts: Some(0),
            ..search_dto("hello")
        },
    ];
    for other in others {
        let error = search_query(with(other)).expect_err("another query");
        assert_eq!(error.code, ErrorCode::InvalidInput);
    }
    let thread_cursor = message_cursor_dto(at, &thread());
    for bad in [
        thread_cursor,
        Cursor {
            value: "garbage".to_owned(),
        },
        Cursor {
            value: format!("s1:1:2:x:{scope}"),
        },
    ] {
        let error = search_query(SearchQueryDto {
            cursor: Some(bad),
            ..search_dto("hello")
        })
        .expect_err("not a search cursor");
        assert_eq!(error.code, ErrorCode::InvalidInput);
    }
}

/// R1: a session or chat that isn't one is `InvalidInput`.
#[test]
fn a_search_with_a_bad_session_or_chat_is_invalid_input() {
    let bad_session = SearchQueryDto {
        sessions: vec![SessionRef {
            server_id: "not a ulid".to_owned(),
            name: "default".to_owned(),
        }],
        ..search_dto("hello")
    };
    let bad_chat = SearchQueryDto {
        chat: Some(ChatRef {
            server_id: SERVER.to_owned(),
            session: "default".to_owned(),
            chat_id: "not a chat".to_owned(),
        }),
        ..search_dto("hello")
    };
    for bad in [bad_session, bad_chat] {
        let error = search_query(bad).expect_err("invalid");
        assert_eq!(error.code, ErrorCode::InvalidInput);
    }
}

proptest! {
    /// D3: any text sent back as a search cursor is a cursor or
    /// `InvalidInput`, never a panic.
    #[test]
    fn any_text_is_a_search_cursor_or_invalid_input(
        text in "\\PC{0,40}|s1:-?[0-9]{0,3}:-?[0-9]{0,3}:[0-9]{0,3}:[0-9a-f]{0,16}\\PC{0,4}",
        words in "\\PC{0,12}",
    ) {
        let query = SearchQueryDto {
            cursor: Some(Cursor { value: text }),
            ..search_dto(&words)
        };
        if let Err(error) = search_query(query) {
            prop_assert_eq!(error.code, ErrorCode::InvalidInput);
        }
    }
}
