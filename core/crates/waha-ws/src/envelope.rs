//! Decoding one frame into an [`Envelope`] (spec R7, R9), in two steps: the
//! envelope with its payload as raw JSON, then the payload typed by the
//! `event` name. There is no `#[serde(tag)]`, so a payload that doesn't fit
//! never loses its envelope.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use waha_types::{Engine, MeInfo, WahaEnvironment, wire_leaf, wire_model};

use crate::event::{Event, PayloadError};

/// One event as WAHA sends it on `/ws` (research receiving §2).
///
/// **Privacy:** `Debug` prints message text and phone numbers (`me`,
/// `payload`). Never log it at `info` or above; log `event` and `id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// The event's unique id, `evt_` plus a lowercase ULID. The dedupe key.
    pub id: String,
    /// When WAHA sent it, in Unix **milliseconds**.
    pub timestamp: i64,
    /// The event's name as sent, for example `message.any`.
    pub event: String,
    /// The session it belongs to.
    pub session: String,
    /// The session's `config.metadata`, echoed back. `None` when missing or
    /// not an object.
    pub metadata: Option<Map<String, Value>>,
    /// This account, when the session is authenticated. `None` when missing,
    /// `null`, or not a valid `MeInfo`.
    pub me: Option<MeInfo>,
    /// The engine. `None` when missing or not a string; an unknown name is
    /// [`Engine::Unknown`].
    pub engine: Option<Engine>,
    /// The server's version, engine and tier. `None` when missing or not an
    /// object.
    pub environment: Option<WahaEnvironment>,
    /// The payload, typed by `event`.
    pub payload: Event,
}

wire_model!(response Envelope as RawEnvelope {
    id, timestamp, event, session, metadata, me, engine, environment, payload,
});

// The contract test compares the payload's own model, `EVENT_MODELS`.
wire_leaf!(Event);

/// Why a frame was dropped. Logged by category only: a serde error's text
/// can quote message content.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameError {
    /// Not JSON.
    NotJson,
    /// JSON, but without a string `id`, `event` and `session` and a numeric
    /// `timestamp`.
    NotAnEnvelope,
}

impl FrameError {
    /// The category, for logs.
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            FrameError::NotJson => "not JSON",
            FrameError::NotAnEnvelope => "not an event envelope",
        }
    }
}

/// The envelope's fields before they are typed.
#[derive(Deserialize)]
struct RawEnvelope {
    id: String,
    #[serde(deserialize_with = "unix_ms")]
    timestamp: i64,
    event: String,
    session: String,
    #[serde(default)]
    metadata: Value,
    #[serde(default)]
    me: Value,
    #[serde(default)]
    engine: Value,
    #[serde(default)]
    environment: Value,
    #[serde(default)]
    payload: Value,
}

/// The envelope timestamp: a number, a float rounded down.
fn unix_ms<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::Number(number) => crate::de::whole_number(&number)
            .ok_or_else(|| serde::de::Error::custom("timestamp is out of range")),
        _ => Err(serde::de::Error::custom("timestamp is not a number")),
    }
}

/// Decodes one text frame. A payload that doesn't fit its event becomes
/// [`Event::Unknown`] with the payload as sent, and a warning names only the
/// event and the envelope id (R9).
pub(crate) fn decode(text: &str) -> Result<Envelope, FrameError> {
    let raw: RawEnvelope = serde_json::from_str(text).map_err(|error| {
        // The error's text can quote the frame; only its category is used.
        if error.is_data() {
            FrameError::NotAnEnvelope
        } else {
            FrameError::NotJson
        }
    })?;
    let payload = match Event::from_payload(&raw.event, raw.payload) {
        Ok(event) => event,
        Err(PayloadError::UnknownName(payload)) => Event::Unknown {
            event: raw.event.clone(),
            payload,
        },
        Err(PayloadError::Invalid) => {
            tracing::warn!(
                event = %raw.event,
                id = %raw.id,
                "the payload doesn't fit its event; kept as Unknown"
            );
            Event::Unknown {
                event: raw.event.clone(),
                payload: payload_again(text),
            }
        }
    };
    Ok(Envelope {
        id: raw.id,
        timestamp: raw.timestamp,
        event: raw.event,
        session: raw.session,
        metadata: match raw.metadata {
            Value::Object(map) => Some(map),
            _ => None,
        },
        me: lenient(raw.me),
        engine: match raw.engine {
            engine @ Value::String(_) => lenient(engine),
            _ => None,
        },
        environment: match raw.environment {
            environment @ Value::Object(_) => lenient(environment),
            _ => None,
        },
        payload,
    })
}

/// `value` as a `T`, or `None` when it is `null` or doesn't fit.
fn lenient<T: DeserializeOwned>(value: Value) -> Option<T> {
    if value.is_null() {
        return None;
    }
    T::deserialize(value).ok()
}

/// The payload read again from the frame, for a payload whose typed decode
/// consumed it. Only a payload that doesn't fit takes this path, so the
/// common case never copies the payload.
fn payload_again(text: &str) -> Value {
    #[derive(Deserialize)]
    struct PayloadOnly {
        #[serde(default)]
        payload: Value,
    }
    serde_json::from_str::<PayloadOnly>(text).map_or(Value::Null, |only| only.payload)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};

    use serde_json::json;

    use super::*;
    use crate::testing::capture_logs;

    /// Each engine's folder and how many fixtures it had when this was
    /// written (spec P0-08). Recordings added later (#42) only raise it.
    const ENGINES: [(&str, usize); 3] = [("gows", 21), ("noweb", 18), ("webjs", 18)];

    fn events_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/events")
    }

    /// Every `*.json` under `dir`, as `(path relative to dir with '/', text)`,
    /// sorted by path so the snapshot is the same on every OS.
    fn fixtures(dir: &Path) -> Vec<(String, String)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
            let entries =
                std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
            for entry in entries {
                let path = entry.expect("a directory entry").path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else if path.extension().is_some_and(|ext| ext == "json") {
                    let relative = path
                        .strip_prefix(root)
                        .expect("under the root")
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/");
                    let text = std::fs::read_to_string(&path)
                        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
                    out.push((relative, text));
                }
            }
        }
        let mut out = Vec::new();
        walk(dir, dir, &mut out);
        out.sort();
        out
    }

    fn decoded(text: &str, what: &str) -> Envelope {
        decode(text).unwrap_or_else(|e| panic!("{what} should decode: {}", e.as_str()))
    }

    fn envelope_text(event: &str, payload: Value) -> String {
        json!({
            "id": "evt_01kdvdpqwrhfh8nqntnn13rf99",
            "timestamp": 1_767_225_647_000_i64,
            "event": event,
            "session": "default",
            "metadata": { "user.id": "123" },
            "me": { "id": "11111111111@c.us", "pushName": "Switchloft Fixture" },
            "payload": payload,
            "engine": "GOWS",
            "environment": { "version": "2026.10.1", "engine": "GOWS", "tier": "CORE" }
        })
        .to_string()
    }

    fn every_fixture_decodes_to_a_typed_event(engine: &str, at_least: usize) {
        let files = fixtures(&events_dir().join(engine));
        assert!(
            files.len() >= at_least,
            "{engine}: found {} fixtures, expected at least {at_least}",
            files.len()
        );
        let mut by_name = BTreeMap::new();
        let mut events = std::collections::BTreeSet::new();
        for (path, text) in files {
            let envelope = decoded(&text, &format!("{engine}/{path}"));
            assert!(
                !matches!(envelope.payload, Event::Unknown { .. }),
                "{engine}/{path} decoded to Unknown"
            );
            assert_eq!(envelope.payload.name(), envelope.event, "{engine}/{path}");
            events.insert(envelope.event.clone());
            by_name.insert(path, envelope);
        }
        assert!(events.contains("message.ack.group"), "{engine}: {events:?}");
        insta::assert_debug_snapshot!(format!("fixtures_{engine}"), by_name);
    }

    /// AC2: every #9 fixture, per engine.
    #[test]
    fn every_fixture_decodes_to_a_typed_event_gows() {
        let (engine, count) = ENGINES[0];
        every_fixture_decodes_to_a_typed_event(engine, count);
    }

    #[test]
    fn every_fixture_decodes_to_a_typed_event_noweb() {
        let (engine, count) = ENGINES[1];
        every_fixture_decodes_to_a_typed_event(engine, count);
    }

    #[test]
    fn every_fixture_decodes_to_a_typed_event_webjs() {
        let (engine, count) = ENGINES[2];
        every_fixture_decodes_to_a_typed_event(engine, count);
    }

    /// The payload examples in research receiving §4.3–§4.11 that no
    /// fixture covers yet, with placeholders made concrete.
    fn research_examples() -> Vec<(&'static str, &'static str, Value)> {
        let group_info = json!({
            "id": "120363000000000001@g.us",
            "subject": "Team",
            "description": "Our group",
            "invite": "https://chat.whatsapp.com/AAAA",
            "membersCanAddNewMember": true,
            "membersCanSendMessages": true,
            "newMembersApprovalRequired": false,
            "participants": [
                { "id": "100000000000001@lid", "pn": "11111111111@c.us", "role": "superadmin" },
                { "id": "44444444444@c.us", "role": "participant" }
            ]
        });
        vec![
            (
                "ack-group-form-named-message-ack",
                "message.ack",
                json!({ "id": "true_120363000000000001@g.us_4CC5AAAA_9999@lid", "from": "120363000000000001@g.us",
                        "to": "11111111111@c.us", "participant": "9999@lid", "fromMe": true, "ack": 3, "ackName": "READ", "_data": {} }),
            ),
            (
                "edited",
                "message.edited",
                json!({ "id": "false_11111111111@c.us_EDITACTION01", "timestamp": 1_767_225_700, "from": "11111111111@c.us",
                        "fromMe": false, "to": "22222222222@c.us", "body": "fixed typo", "hasMedia": false,
                        "ack": 2, "ackName": "DEVICE", "replyTo": null, "editedMessageId": "ORIGINAL0001", "_data": {} }),
            ),
            (
                "revoked",
                "message.revoked",
                json!({ "after": { "id": "false_1231243123@c.us_BBBBREVOKE01_33333333333@lid", "timestamp": 1_767_225_800,
                                   "from": "1231243123@c.us", "fromMe": false, "body": "", "hasMedia": false, "_data": {} },
                        "revokedMessageId": "AAAAREVOKED1", "before": null, "_data": {} }),
            ),
            (
                "revoked-old-form",
                "message.revoked",
                json!({ "before": { "id": "false_1231243123@c.us_AAAAREVOKED1", "timestamp": 1_767_225_790, "body": "oops" },
                        "after": { "id": "false_1231243123@c.us_BBBBREVOKE01", "timestamp": 1_767_225_800, "body": "" } }),
            ),
            (
                "presence",
                "presence.update",
                json!({ "id": "111111111111111111@g.us", "presences": [
                    { "participant": "11111111111@c.us", "lastKnownPresence": "typing", "lastSeen": null },
                    { "participant": "22222222222@c.us", "lastKnownPresence": "offline", "lastSeen": 1_767_225_000 }
                ] }),
            ),
            (
                "group-join",
                "group.v2.join",
                json!({ "timestamp": 1_767_225_900, "group": group_info, "_data": {} }),
            ),
            (
                "group-leave",
                "group.v2.leave",
                json!({ "timestamp": 1_767_225_901, "group": { "id": "120363000000000001@g.us" }, "_data": {} }),
            ),
            (
                "group-update",
                "group.v2.update",
                json!({ "timestamp": 1_767_225_902, "group": { "id": "120363000000000001@g.us", "subject": "New name" }, "_data": {} }),
            ),
            (
                "group-participants",
                "group.v2.participants",
                json!({ "type": "promote", "timestamp": 1_767_225_903, "group": { "id": "120363000000000001@g.us" },
                        "participants": [ { "id": "100000000000044@lid", "pn": "44444444444@c.us", "role": "admin" } ], "_data": {} }),
            ),
            (
                "chat-archive",
                "chat.archive",
                json!({ "id": "123123123@c.us", "timestamp": 1_667_561_485, "archived": true }),
            ),
            (
                "label-upsert",
                "label.upsert",
                json!({ "id": "1", "name": "Lead", "color": 3, "colorHex": "#ff9485", "type": 16, "isActive": true }),
            ),
            (
                "label-deleted",
                "label.deleted",
                json!({ "id": "1", "name": "Lead", "color": 3, "colorHex": "#ff9485" }),
            ),
            (
                "label-chat-added",
                "label.chat.added",
                json!({ "labelId": "1", "chatId": "22222222222@c.us", "label": { "id": "1", "name": "Lead", "color": 3, "colorHex": "#ff9485" } }),
            ),
            (
                "label-chat-deleted-label-null",
                "label.chat.deleted",
                json!({ "labelId": "1", "chatId": "22222222222@c.us", "label": null }),
            ),
            (
                "call-received",
                "call.received",
                json!({ "id": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "from": "22222222222@c.us", "timestamp": 1_721_374_000,
                        "isVideo": false, "isGroup": false, "_data": {} }),
            ),
            (
                "call-accepted",
                "call.accepted",
                json!({ "id": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "timestamp": 1_721_374_005, "isVideo": true, "isGroup": false, "_data": {} }),
            ),
            (
                "call-rejected",
                "call.rejected",
                json!({ "id": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "from": "22222222222@c.us", "timestamp": 1_721_374_010,
                        "isVideo": false, "isGroup": true, "_data": {} }),
            ),
            (
                "poll-vote",
                "poll.vote",
                json!({ "vote": { "id": "false_22222222222@c.us_VOTE0001", "selectedOptions": ["Yes"], "timestamp": 1_692_861_427,
                                  "to": "11111111111@c.us", "from": "22222222222@c.us", "fromMe": false },
                        "poll": { "id": "true_22222222222@c.us_POLL0001", "to": "22222222222@c.us", "from": "11111111111@c.us", "fromMe": true },
                        "_data": {} }),
            ),
            (
                "poll-vote-failed",
                "poll.vote.failed",
                json!({ "vote": { "id": "false_120363000000000001@g.us_VOTE0002", "selectedOptions": [], "timestamp": 1_692_861_427_000_i64,
                                  "to": "11111111111@c.us", "from": "120363000000000001@g.us", "fromMe": false, "participant": "44444444444@c.us" },
                        "poll": { "id": "true_120363000000000001@g.us_POLL0002", "to": "120363000000000001@g.us", "from": "11111111111@c.us", "fromMe": true },
                        "_data": {} }),
            ),
        ]
    }

    /// AC2: the research examples.
    #[test]
    fn research_examples_decode() {
        let mut by_name = BTreeMap::new();
        for (case, event, payload) in research_examples() {
            let envelope = decoded(&envelope_text(event, payload), case);
            assert!(
                !matches!(envelope.payload, Event::Unknown { .. }),
                "{case} decoded to Unknown"
            );
            assert_eq!(envelope.payload.name(), event, "{case}");
            by_name.insert(case, envelope.payload);
        }
        insta::assert_debug_snapshot!(by_name);
    }

    /// AC2: an event this build doesn't know keeps its name and payload.
    #[test]
    fn an_unknown_event_keeps_its_name_and_payload() {
        let payload = json!({ "group": { "id": "1@g.us" }, "participant": { "id": "1@lid" }, "tag": "Manager", "n": 1.5 });
        let envelope = decoded(
            &envelope_text("group.v2.participants.tag", payload.clone()),
            "tag",
        );
        assert_eq!(
            envelope.payload,
            Event::Unknown {
                event: "group.v2.participants.tag".to_owned(),
                payload
            }
        );
        insta::assert_debug_snapshot!(envelope);
    }

    /// AC2, R9: a `message.any` whose payload doesn't fit is kept as
    /// `Unknown`, and the log names the event and id, never the payload.
    #[test]
    fn a_broken_message_any_becomes_unknown_and_logs_only_name_and_id() {
        let payload = json!({ "id": 42, "timestamp": "SECRET-TIMESTAMP-TEXT", "body": "SECRET BODY TEXT", "_data": { "x": 1 } });
        let text = envelope_text("message.any", payload.clone());
        let (envelope, logs) = capture_logs(|| decoded(&text, "broken message.any"));
        assert_eq!(
            envelope.payload,
            Event::Unknown {
                event: "message.any".to_owned(),
                payload
            }
        );
        assert!(logs.contains("message.any"), "{logs}");
        assert!(logs.contains("evt_01kdvdpqwrhfh8nqntnn13rf99"), "{logs}");
        for secret in ["SECRET BODY TEXT", "SECRET-TIMESTAMP-TEXT", "11111111111"] {
            assert!(!logs.contains(secret), "the log leaks {secret:?}: {logs}");
        }
        insta::assert_debug_snapshot!(envelope);
    }

    #[test]
    fn envelope_timestamp_is_ms_and_optional_fields_may_be_missing() {
        let bare = json!({ "id": "evt_1", "timestamp": 1_767_225_647_000_i64, "event": "chat.archive", "session": "s",
                           "payload": { "id": "1@c.us", "archived": false } });
        let envelope = decoded(&bare.to_string(), "bare");
        assert_eq!(envelope.timestamp, 1_767_225_647_000);
        assert_eq!(
            (
                envelope.metadata,
                envelope.me,
                envelope.engine,
                envelope.environment
            ),
            (None, None, None, None)
        );
        let float = json!({ "id": "evt_2", "timestamp": 1_767_225_647_000.9, "event": "x", "session": "s" });
        let envelope = decoded(&float.to_string(), "float timestamp");
        assert_eq!(envelope.timestamp, 1_767_225_647_000);
        assert_eq!(
            envelope.payload,
            Event::Unknown {
                event: "x".to_owned(),
                payload: Value::Null
            }
        );
    }

    #[test]
    fn a_malformed_me_engine_or_environment_does_not_lose_the_envelope() {
        let odd = json!({ "id": "evt_3", "timestamp": 1, "event": "chat.archive", "session": "s",
                          "metadata": ["not", "an", "object"], "me": { "id": 5 }, "engine": 7, "environment": "2026.10.1",
                          "payload": { "id": "1@c.us", "archived": true } });
        let envelope = decoded(&odd.to_string(), "odd");
        assert_eq!(
            (
                envelope.metadata,
                envelope.me,
                envelope.engine,
                envelope.environment
            ),
            (None, None, None, None)
        );
        assert!(matches!(envelope.payload, Event::ChatArchive(_)));
        let newer = json!({ "id": "evt_4", "timestamp": 1, "event": "x", "session": "s", "engine": "QUANTUM" });
        assert_eq!(
            decoded(&newer.to_string(), "newer").engine,
            Some(Engine::Unknown)
        );
    }

    #[test]
    fn extra_fields_never_fail_decoding() {
        let text = json!({ "id": "evt_5", "timestamp": 1, "event": "call.received", "session": "s", "newTopLevel": [1],
                           "me": { "id": "1@c.us", "newField": true },
                           "environment": { "version": "2027.1.1", "engine": "GOWS", "tier": "CORE", "region": "eu" },
                           "payload": { "id": "C", "from": "1@c.us", "isVideo": false, "isGroup": false, "ringtone": "x", "_data": {} } })
        .to_string();
        let envelope = decoded(&text, "extra fields");
        assert!(matches!(envelope.payload, Event::CallReceived(_)));
        assert!(envelope.me.is_some() && envelope.environment.is_some());
    }

    #[test]
    fn frames_that_are_not_envelopes_are_rejected() {
        assert_eq!(decode("not json at all").err(), Some(FrameError::NotJson));
        assert_eq!(decode("").err(), Some(FrameError::NotJson));
        for bad in [
            json!([1, 2]),
            json!({ "timestamp": 1, "event": "x", "session": "s" }),
            json!({ "id": "evt", "event": "x", "session": "s" }),
            json!({ "id": "evt", "timestamp": "soon", "event": "x", "session": "s" }),
            json!({ "id": "evt", "timestamp": 1, "session": "s" }),
            json!({ "id": "evt", "timestamp": 1, "event": "x" }),
            json!({ "id": 1, "timestamp": 1, "event": "x", "session": "s" }),
        ] {
            assert_eq!(
                decode(&bad.to_string()).err(),
                Some(FrameError::NotAnEnvelope),
                "{bad}"
            );
        }
    }
}
