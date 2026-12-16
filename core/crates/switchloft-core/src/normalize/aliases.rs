//! Reading `@lid` and phone id pairs out of what WAHA sends (spec R3).

use waha_types::{ChatId, MessageId, WaMessage};

/// Where a pair came from (spec R3).
///
/// GOWS before 2026.10.1 returned the account's own number for some LIDs
/// (research contacts §3.2). Learning such a pair would pour a stranger's
/// thread into the chat with oneself. So a pair with one of the account's own
/// ids counts only when the session's `me` has both, except from
/// [`AliasSource::Me`] itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AliasSource {
    /// The session's own account: `me.id` and `me.lid`.
    Me,
    /// A message or event that carries both ids ([`sender_lid_pair`]).
    Payload,
    /// A group member in `participants/v2`: `id` and `pn` (#85).
    Participants,
    /// `GET /api/contacts/check-exists`: `chatId` and `pn` (#96).
    CheckExists,
    /// A page of `GET /api/{session}/lids`.
    LidList,
    /// `GET /api/{session}/lids/{lid}`.
    LidLookup,
}

/// The pair `(lid, phone id)` in two ids of one person, whichever comes
/// first, without device numbers. `None` when they aren't one `@lid` and one
/// phone id.
///
/// It reads the pairs in `me` (`id`, `lid`), `participants/v2` (`id`, `pn`),
/// check-exists (`chatId`, `pn`) and `/lids` (`lid`, `pn`).
pub fn lid_pair(one: &str, other: &str) -> Option<(ChatId, ChatId)> {
    let (one, other) = (ChatId::parse(one).ok()?, ChatId::parse(other).ok()?);
    person_pair(&one, &other).or_else(|| person_pair(&other, &one))
}

/// The pair `(lid, phone id)` of who sent an incoming message: GOWS names
/// the sender's other id in `_data.Info.SenderAlt` since 2026.8.1 (research
/// contacts §2). `None` for every message without it.
///
/// Also `None` for a message of one's own: its `from` is "the chat id, or me"
/// (research receiving §4.2), so it isn't clear whose other id it carries.
pub fn sender_lid_pair(message: &WaMessage) -> Option<(ChatId, ChatId)> {
    if is_from_me(message) {
        return None;
    }
    let other_id = message.data.pointer("/Info/SenderAlt")?.as_str()?;
    let group_sender = message.participant.as_deref().or(message.author.as_deref());
    lid_pair(group_sender.or(message.from.as_deref())?, other_id)
}

/// Whether this account sent the message, as `fromMe` or the full id says.
/// When neither does, it counts as sent by it.
fn is_from_me(message: &WaMessage) -> bool {
    message
        .from_me
        .or_else(|| MessageId::parse(&message.id).ok().map(|id| id.from_me()))
        .unwrap_or(true)
}

/// The ids without device numbers when they are a `@lid` and a phone id, in
/// this order.
pub(super) fn person_pair(lid: &ChatId, pn: &ChatId) -> Option<(ChatId, ChatId)> {
    match (lid, pn) {
        (ChatId::Lid(_), ChatId::Contact(_)) => Some((without_device(lid)?, without_device(pn)?)),
        _ => None,
    }
}

/// `123@c.us` for `123:12@c.us`. A JID, such as the ones in engine data, can
/// name a device of the person (research contacts §2); a chat never does.
pub(crate) fn without_device(id: &ChatId) -> Option<ChatId> {
    let text = id.to_string();
    let Some((user, device)) = text.split_once(':') else {
        return Some(id.clone());
    };
    let (_, suffix) = device.split_once('@')?;
    ChatId::parse(&format!("{user}@{suffix}")).ok()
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
