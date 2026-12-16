//! Which samples count as the same kind (spec M3-01, R1): the recorder keeps
//! at most five per event and kind.

use serde_json::Value;

/// The kind of `payload`, only to count samples: it is never written.
pub(crate) fn sample_kind(event: &str, payload: &Value) -> String {
    let text = |pointer: &str| {
        payload
            .pointer(pointer)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    match event {
        "message.any" | "message.edited" => message_kind(payload),
        // An empty text means the reaction was removed.
        "message.reaction" if text("/reaction/text").is_empty() => "removed".to_owned(),
        "message.reaction" => "added".to_owned(),
        "message.ack" | "message.ack.group" => text("/ackName").to_owned(),
        "session.status" => text("/status").to_owned(),
        "group.v2.participants" => text("/type").to_owned(),
        _ => String::new(),
    }
}

/// A `WAMessage` has no type field (research receiving §4.2): its kind is
/// where it was sent, what the documented fields say it holds, and what the
/// engine's own data calls it.
fn message_kind(payload: &Value) -> String {
    let field = |name: &str| payload.get(name).filter(|value| !value.is_null());
    let ids = ["from", "to"].map(|name| field(name).and_then(Value::as_str));
    let in_group = ids.into_iter().flatten().any(|id| id.ends_with("@g.us"));
    let body = field("body").and_then(Value::as_str).unwrap_or_default();
    let mimetype = payload.pointer("/media/mimetype").and_then(Value::as_str);
    let content = if field("location").is_some() {
        "location"
    } else if field("vCards").is_some() {
        "vcard"
    } else if let Some(mimetype) = mimetype {
        mimetype.split(';').next().unwrap_or_default()
    } else if field("hasMedia").and_then(Value::as_bool) == Some(true) {
        "media"
    } else if body.is_empty() {
        "empty"
    } else {
        "text"
    };
    format!(
        "{}|{content}|{}|{}|{}",
        if in_group { "group" } else { "direct" },
        if has_mention(body) { "mention" } else { "" },
        if field("replyTo").is_some() {
            "reply"
        } else {
            ""
        },
        engine_type(payload)
    )
}

/// Whether `body` has an `@<number>` token.
fn has_mention(body: &str) -> bool {
    body.split('@').skip(1).any(|after| {
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        digits >= 6
    })
}

/// What `_data` calls the message, so that a poll or a system message doesn't
/// count as plain text: its `type`, or the fields named `…Message` in the
/// objects right inside it. No source documents either. A wrong guess only
/// changes which samples are counted together, never what is saved.
fn engine_type(payload: &Value) -> String {
    let Some(data) = payload.get("_data").and_then(Value::as_object) else {
        return String::new();
    };
    if let Some(kind) = data.get("type").and_then(Value::as_str) {
        return kind.to_owned();
    }
    let names: Vec<&str> = data
        .values()
        .filter_map(Value::as_object)
        .flat_map(|inner| inner.keys())
        .map(String::as_str)
        .filter(|name| name.contains("Message"))
        .collect();
    names.join("+")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn message(change: Value) -> Value {
        let mut base = json!({
            "id": "false_22222222222@c.us_AAAA", "from": "22222222222@c.us", "to": "11111111111@c.us",
            "fromMe": false, "participant": null, "body": "Hi", "hasMedia": false, "media": null,
            "replyTo": null, "_data": {},
        });
        for (key, value) in change.as_object().expect("an object") {
            base[key] = value.clone();
        }
        base
    }

    /// The messages the owner sends in a capture (spec, "Needs the owner")
    /// must not push each other out of the five places.
    #[test]
    fn each_message_of_the_capture_list_is_its_own_kind() {
        let media = |mimetype: &str| json!({ "hasMedia": true, "media": { "mimetype": mimetype } });
        let cases = [
            message(json!({})),
            message(json!({ "body": "Hey @100000000000099" })),
            message(json!({ "replyTo": { "id": "AAAA" } })),
            message(
                json!({ "from": "120363000000000001@g.us", "participant": "100000000000099@lid" }),
            ),
            message(media("image/jpeg")),
            message(media("image/webp")),
            message(media("video/mp4")),
            message(media("audio/ogg; codecs=opus")),
            message(media("application/pdf")),
            message(json!({ "hasMedia": true })),
            message(json!({ "location": { "latitude": "1" } })),
            message(json!({ "vCards": ["BEGIN:VCARD"] })),
            message(json!({ "body": "" })),
            message(json!({ "_data": { "type": "poll_creation" } })),
            message(json!({ "_data": { "message": { "pollCreationMessage": {} } } })),
        ];
        let kinds: std::collections::BTreeSet<String> = cases
            .iter()
            .map(|payload| sample_kind("message.any", payload))
            .collect();
        assert_eq!(kinds.len(), cases.len(), "{kinds:?}");
    }

    #[test]
    fn who_sent_it_and_what_it_says_do_not_make_a_kind() {
        let one = message(json!({}));
        let other = message(
            json!({ "fromMe": true, "from": "11111111111@c.us", "to": "33333333333@c.us", "body": "Other" }),
        );
        assert_eq!(
            sample_kind("message.any", &one),
            sample_kind("message.any", &other)
        );
        // The codec is not part of the kind.
        let voice = |m: &str| message(json!({ "hasMedia": true, "media": { "mimetype": m } }));
        assert_eq!(
            sample_kind("message.any", &voice("audio/ogg; codecs=opus")),
            sample_kind("message.any", &voice("audio/ogg"))
        );
    }

    #[test]
    fn other_events_are_told_apart_by_their_documented_state() {
        for (event, one, other) in [
            (
                "message.reaction",
                json!({ "reaction": { "text": "👍" } }),
                json!({ "reaction": { "text": "" } }),
            ),
            (
                "message.ack",
                json!({ "ackName": "READ" }),
                json!({ "ackName": "DEVICE" }),
            ),
            (
                "message.ack.group",
                json!({ "ackName": "READ" }),
                json!({ "ackName": "DEVICE" }),
            ),
            (
                "session.status",
                json!({ "status": "WORKING" }),
                json!({ "status": "STARTING" }),
            ),
            (
                "group.v2.participants",
                json!({ "type": "join" }),
                json!({ "type": "promote" }),
            ),
        ] {
            assert_ne!(
                sample_kind(event, &one),
                sample_kind(event, &other),
                "{event}"
            );
            assert_eq!(
                sample_kind(event, &one),
                sample_kind(event, &one.clone()),
                "{event}"
            );
        }
        assert_eq!(
            sample_kind("chat.archive", &json!({ "archived": true })),
            sample_kind("chat.archive", &json!({ "archived": false }))
        );
    }

    #[test]
    fn odd_payloads_have_a_kind_too() {
        for payload in [
            Value::Null,
            json!([]),
            json!("x"),
            json!({ "media": 5, "_data": [] }),
        ] {
            sample_kind("message.any", &payload);
        }
    }
}
