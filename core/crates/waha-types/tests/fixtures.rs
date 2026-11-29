//! Decodes every committed event fixture (`tools/fixtures/events`, spec P0-08)
//! into the shared models, with insta snapshots of the result (spec M1-01,
//! AC2 and AC6).
//!
//! The fixtures are synthetic: built from the research examples, with `_data`
//! always `{}` until #42 records real traffic.

use std::collections::BTreeMap;
use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde_json::Value;
use waha_types::{MeInfo, MessageId, SessionStatusBody, WaMessage, WahaEnvironment};

const ENGINES: [&str; 3] = ["gows", "noweb", "webjs"];

fn events_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/events")
}

/// `(case, envelope)` for every `<engine>/<event>/*.json`, sorted by case.
fn envelopes(engine: &str, event: &str) -> Vec<(String, Value)> {
    let dir = events_dir().join(engine).join(event);
    let entries = fs::read_dir(&dir).unwrap_or_else(|e| panic!("read {}: {e}", dir.display()));
    let mut out = Vec::new();
    for entry in entries {
        let path = entry
            .unwrap_or_else(|e| panic!("list {}: {e}", dir.display()))
            .path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let case = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_else(|| panic!("fixture name {}", path.display()))
            .to_owned();
        let text =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        let envelope =
            serde_json::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()));
        out.push((case, envelope));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(!out.is_empty(), "no fixtures in {}", dir.display());
    out
}

/// A payload decoded together with the envelope's `me` and `environment`.
#[derive(Debug)]
#[expect(dead_code, reason = "read through Debug for the snapshots")]
struct Decoded<T> {
    payload: T,
    me: Option<MeInfo>,
    environment: WahaEnvironment,
}

fn decode_as<T: DeserializeOwned>(value: &Value, what: &str) -> T {
    T::deserialize(value).unwrap_or_else(|e| panic!("{what} should decode: {e}\n{value:#}"))
}

fn decode_envelope<T: DeserializeOwned + Debug>(envelope: &Value, what: &str) -> Decoded<T> {
    Decoded {
        payload: decode_as(&envelope["payload"], &format!("{what} payload")),
        me: decode_as(&envelope["me"], &format!("{what} me")),
        environment: decode_as(&envelope["environment"], &format!("{what} environment")),
    }
}

/// AC6: every `message.any` fixture decodes into `WaMessage`.
#[test]
fn every_message_any_fixture_decodes() {
    for engine in ENGINES {
        let decoded: BTreeMap<String, Decoded<WaMessage>> = envelopes(engine, "message.any")
            .into_iter()
            .map(|(case, envelope)| {
                let what = format!("{engine}/message.any/{case}");
                let decoded = decode_envelope(&envelope, &what);
                (case, decoded)
            })
            .collect();
        insta::assert_debug_snapshot!(format!("message_any_{engine}"), decoded);
    }
}

/// AC4, AC6: every `session.status` fixture decodes into `SessionStatusBody`,
/// including GOWS's passkey and `failed-temporary-ban` cases.
#[test]
fn every_session_status_fixture_decodes() {
    for engine in ENGINES {
        let decoded: BTreeMap<String, Decoded<SessionStatusBody>> =
            envelopes(engine, "session.status")
                .into_iter()
                .map(|(case, envelope)| {
                    let what = format!("{engine}/session.status/{case}");
                    let decoded = decode_envelope(&envelope, &what);
                    (case, decoded)
                })
                .collect();
        insta::assert_debug_snapshot!(format!("session_status_{engine}"), decoded);
    }
}

/// AC6: re-encoding a decoded fixture message leaves `_data` (and
/// `replyTo._data`) unchanged.
#[test]
fn message_any_fixtures_reencode_data_unchanged() {
    for engine in ENGINES {
        for (case, envelope) in envelopes(engine, "message.any") {
            let what = format!("{engine}/message.any/{case}");
            let payload = &envelope["payload"];
            let message: WaMessage = decode_as(payload, &what);
            let reencoded =
                serde_json::to_value(&message).unwrap_or_else(|e| panic!("{what} encodes: {e}"));
            assert_eq!(reencoded["_data"], payload["_data"], "{what}");
            assert_eq!(
                reencoded["replyTo"]["_data"], payload["replyTo"]["_data"],
                "{what}"
            );
            assert_eq!(
                serde_json::from_value::<WaMessage>(reencoded).ok(),
                Some(message),
                "{what}"
            );
        }
    }
}

/// AC2: every message id in the fixtures parses and formats back unchanged.
#[test]
fn every_fixture_message_id_parses() {
    let mut checked = 0;
    for engine in ENGINES {
        for event in [
            "message.any",
            "message.ack",
            "message.ack.group",
            "message.reaction",
        ] {
            for (case, envelope) in envelopes(engine, event) {
                let payload = &envelope["payload"];
                let ids = [&payload["id"], &payload["reaction"]["messageId"]];
                for id in ids.into_iter().filter_map(Value::as_str) {
                    let parsed = MessageId::parse(id).unwrap_or_else(|e| {
                        panic!("{engine}/{event}/{case}: {id} should parse: {e}")
                    });
                    assert_eq!(parsed.to_string(), id);
                    assert!(!parsed.path_encoded().contains('@'));
                    if event == "message.ack.group" {
                        assert!(
                            parsed.participant().is_some(),
                            "{engine}/{event}/{case}: {id}"
                        );
                    }
                    checked += 1;
                }
            }
        }
    }
    assert!(checked >= 30, "only {checked} ids checked");
}
