//! Uses the public API the way another crate does (waha-ws and waha-api for
//! #29, #25 and #26), so the easy way to use a type is the safe one
//! (spec M1-01, review findings).

use serde::Deserialize;
use waha_types::{
    Ack, ChatId, FailedReason, MessageId, PasskeyChallenge, SessionStatusBody, StatusData, WaMedia,
    WaMessage, WaReplyTo,
};

/// A payload another crate might define, such as a `message.ack` body.
#[derive(Debug, Deserialize)]
struct AckBody {
    #[serde(default, deserialize_with = "Ack::deserialize_lenient")]
    ack: Option<Ack>,
}

fn ack(json: &str) -> Option<Option<Ack>> {
    serde_json::from_str::<AckBody>(json)
        .ok()
        .map(|body| body.ack)
}

/// A new ack code from a newer WAHA must not fail a payload outside this
/// crate either.
#[test]
fn other_crates_decode_acks_leniently_through_the_public_decoder() {
    for json in [
        r#"{"ack":5}"#,
        r#"{"ack":-2}"#,
        r#"{"ack":"3"}"#,
        r#"{"ack":2.0}"#,
        r#"{"ack":null}"#,
        "{}",
    ] {
        assert_eq!(ack(json), Some(None), "{json}");
    }
    for (code, expected) in [
        (-1, Ack::Error),
        (0, Ack::Pending),
        (1, Ack::Server),
        (2, Ack::Device),
        (3, Ack::Read),
        (4, Ack::Played),
    ] {
        assert_eq!(ack(&format!(r#"{{"ack":{code}}}"#)), Some(Some(expected)));
    }
}

/// A store keys messages by text: both forms of one id give one key.
#[test]
fn other_crates_get_one_text_key_per_message() {
    let parse = |s: &str| MessageId::parse(s).unwrap_or_else(|e| panic!("{s}: {e}"));
    let jid = parse("false_123@s.whatsapp.net_AAAA");
    let cus = parse("false_123@c.us_AAAA");
    assert_eq!(jid, cus);
    assert_ne!(jid.as_str(), cus.as_str(), "as_str() keeps what WAHA sent");
    assert_eq!(jid.canonical_string(), cus.canonical_string());
}

/// Review finding: `serde_json::Value` is `Eq`, so the models that hold one
/// are too, and callers can use them where `Eq` is required.
#[test]
fn models_holding_json_values_are_eq() {
    fn assert_eq_bound<T: Eq>() {}
    assert_eq_bound::<StatusData>();
    assert_eq_bound::<SessionStatusBody>();
    assert_eq_bound::<PasskeyChallenge>();
    assert_eq_bound::<FailedReason>();
    assert_eq_bound::<WaMessage>();
    assert_eq_bound::<WaMedia>();
    assert_eq_bound::<WaReplyTo>();
}

/// Review finding: `UserPart` is public and `Clone`, so another crate can
/// build `ChatId::Broadcast` from the user part `status`. That id displays
/// as `status@broadcast`, so it is the same chat as `ChatId::Status`, and a
/// set or map keyed by chat keeps one entry for both.
#[test]
fn other_crates_cannot_build_a_second_status_chat() {
    let Ok(ChatId::Contact(status_user)) = ChatId::parse("status@c.us") else {
        panic!("status@c.us parses as a contact");
    };
    let built = ChatId::Broadcast(status_user);
    assert_eq!(built.to_string(), "status@broadcast");
    assert_eq!(built, ChatId::Status);
    assert_eq!(ChatId::parse(&built.to_string()), Ok(built.clone()));
    let chats: std::collections::HashSet<_> = [built.clone(), ChatId::Status].into_iter().collect();
    assert_eq!(chats.len(), 1);
    let chats: std::collections::BTreeSet<_> = [built, ChatId::Status].into_iter().collect();
    assert_eq!(chats.len(), 1);
}
