//! Reading `@lid` and phone id pairs out of what WAHA sends (spec R3).

use waha_types::{ChatId, WaMessage};

/// Where a pair came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AliasSource {
    /// The session's own account: `me.id` and `me.lid`.
    Me,
    /// A message or event that carries both ids ([`sender_lid_pair`]).
    Payload,
    /// A group member of `participants/v2`: `id` and `pn` (#85).
    Participants,
    /// `GET /api/contacts/check-exists`: `chatId` and `pn` (#96).
    CheckExists,
    /// A page of `GET /api/{session}/lids`.
    LidList,
    /// `GET /api/{session}/lids/{lid}`.
    LidLookup,
}

/// `(lid, phone id)` from two ids of one person, whichever comes first.
pub fn lid_pair(one: &str, other: &str) -> Option<(ChatId, ChatId)> {
    let _ = (one, other);
    None
}

/// `(lid, phone id)` of who sent a message.
pub fn sender_lid_pair(message: &WaMessage) -> Option<(ChatId, ChatId)> {
    let _ = message;
    None
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn texts(pair: Option<(ChatId, ChatId)>) -> Option<(String, String)> {
        pair.map(|(lid, pn)| (lid.to_string(), pn.to_string()))
    }

    fn ids(lid: &str, pn: &str) -> Option<(String, String)> {
        Some((lid.to_owned(), pn.to_owned()))
    }

    /// R3: `me`, `participants/v2`, check-exists and `/lids` all name the two
    /// ids as text, in either field.
    #[test]
    fn a_lid_and_a_phone_id_are_a_pair_in_either_order() {
        for (one, other) in [
            ("123@lid", "456@c.us"),
            ("456@c.us", "123@lid"),
            ("123@lid", "456@s.whatsapp.net"),
            // JIDs carry a device number (research contacts §2). The chat is
            // the person's, not the device's.
            ("456:12@s.whatsapp.net", "123:7@lid"),
        ] {
            assert_eq!(
                texts(lid_pair(one, other)),
                ids("123@lid", "456@c.us"),
                "{one} and {other}"
            );
        }
        for (one, other) in [
            ("123@lid", "124@lid"),
            ("456@c.us", "457@c.us"),
            ("123@lid", "1@g.us"),
            ("123@lid", ""),
            ("123@lid", "456"),
            (":7@lid", "456@c.us"),
            ("status@broadcast", "123@lid"),
        ] {
            assert_eq!(lid_pair(one, other), None, "{one:?} and {other:?}");
        }
    }

    fn message(fields: Value) -> WaMessage {
        let mut message = json!({
            "id": "false_123@lid_AAAA",
            "timestamp": 1_767_139_200,
            "from": "123@lid",
            "fromMe": false,
            "to": "999@c.us",
            "_data": { "Info": { "SenderAlt": "456@s.whatsapp.net" } },
        });
        let object = message.as_object_mut().expect("an object");
        for (name, value) in fields.as_object().expect("an object") {
            object.insert(name.clone(), value.clone());
        }
        serde_json::from_value(message).expect("decodes")
    }

    /// R3: GOWS puts the sender's other id in `_data.Info.SenderAlt`. The
    /// sender is the participant in a group and the chat otherwise.
    #[test]
    fn a_gows_payload_gives_the_senders_pair() {
        let direct = message(json!({}));
        assert_eq!(
            texts(sender_lid_pair(&direct)),
            ids("123@lid", "456@c.us"),
            "a direct chat"
        );
        let by_phone = message(json!({
            "id": "false_456@c.us_AAAA", "from": "456@c.us",
            "_data": { "Info": { "SenderAlt": "123:3@lid" } },
        }));
        assert_eq!(
            texts(sender_lid_pair(&by_phone)),
            ids("123@lid", "456@c.us"),
            "the other way round"
        );
        for field in ["participant", "author"] {
            let mut fields = json!({ "id": "false_1@g.us_AAAA_123@lid", "from": "1@g.us" });
            fields[field] = json!("123@lid");
            assert_eq!(
                texts(sender_lid_pair(&message(fields))),
                ids("123@lid", "456@c.us"),
                "a group, with {field}"
            );
        }
    }

    /// A message of one's own names the chat or the account in `from`
    /// (research receiving §4.2), so which id `SenderAlt` belongs to isn't
    /// clear, and a wrong pair would mix two people's threads. The account's
    /// own pair comes from `me`.
    #[test]
    fn a_payload_without_a_clear_sender_gives_no_pair() {
        for fields in [
            json!({ "fromMe": true }),
            json!({ "fromMe": null, "id": "true_123@lid_AAAA" }),
            json!({ "fromMe": null, "id": "not a full id" }),
            json!({ "from": "1@g.us" }),
            json!({ "from": null }),
            json!({ "_data": {} }),
            json!({ "_data": null }),
            json!({ "_data": { "Info": { "SenderAlt": "" } } }),
            json!({ "_data": { "Info": { "SenderAlt": { "User": "456" } } } }),
            json!({ "_data": { "Info": { "SenderAlt": "124@lid" } } }),
        ] {
            assert_eq!(sender_lid_pair(&message(fields.clone())), None, "{fields}");
        }
        // The id says who sent it when `fromMe` is missing.
        assert_eq!(
            texts(sender_lid_pair(&message(json!({ "fromMe": null })))),
            ids("123@lid", "456@c.us")
        );
    }
}
