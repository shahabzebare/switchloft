//! Which samples count as the same kind (spec M3-01, R1): the recorder keeps
//! at most five per event and kind.

use serde_json::Value;

/// The kind of `payload`, only to count samples: it is never written.
pub(crate) fn sample_kind(_event: &str, _payload: &Value) -> String {
    String::new()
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
