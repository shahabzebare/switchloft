//! Message and group-member models shared by REST and the WebSocket
//! (research receiving §4.2, sending §5.11, contacts §4.6).
//!
//! Ids stay `String` here: the core calls [`crate::ChatId::parse`] and
//! [`crate::MessageId::parse`] itself, so an id form this build doesn't know
//! never fails a whole message.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::ack::Ack;
use crate::{wire_leaf, wire_model};

/// `WAMessage`: the `message` and `message.any` payload, and the message in
/// chat history (research receiving §4.2, sending §5.11).
///
/// Unknown fields are ignored. `_data` is the engine's raw data, kept as a
/// JSON [`Value`], so re-encoding gives the same JSON value: every string,
/// bool, 64-bit integer and double comes back exactly (serde_json is built
/// with `float_roundtrip`). Two things are not kept: object keys come back
/// sorted, and an integer outside the 64-bit range becomes the nearest
/// double, which is the value a JS engine held anyway. A nested field that
/// doesn't decode (`media`, `location`, `vCards`, `replyTo`) gives `None`
/// instead of failing the message.
///
/// Encoding writes every field, with `null` for the ones that are `None`. It
/// writes the typed values, so an ack code this build doesn't know, or a
/// nested field that didn't decode, is written as `null`: keep the original
/// JSON when the exact payload matters.
///
/// **Privacy:** `Debug` prints the message body and phone numbers. Never log
/// it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaMessage {
    /// The full id, `{fromMe}_{chatId}_{msgId}[_{participant}]`.
    pub id: String,
    /// When the message was sent, in Unix **seconds**. A fractional value is
    /// rounded down.
    #[serde(deserialize_with = "crate::de::unix_secs")]
    pub timestamp: i64,
    /// The chat id, or this account's id when sent by it. Missing from some
    /// channel and status examples (research channels §3.4, §3.8).
    pub from: Option<String>,
    /// Whether this account sent it. Missing from some channel and status
    /// examples; the id carries it too. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub from_me: Option<bool>,
    /// `app` or `api`: where this account sent it from. Events only.
    pub source: Option<String>,
    /// The recipient. Channel posts have none.
    pub to: Option<String>,
    /// The sender in a group (`@c.us` or `@lid`).
    pub participant: Option<String>,
    /// The sender in a group (alternative field).
    pub author: Option<String>,
    /// The text, or a media caption.
    pub body: Option<String>,
    /// Whether the message has media. `false` when missing.
    #[serde(default, deserialize_with = "crate::de::flag")]
    pub has_media: bool,
    /// The media, when downloaded.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub media: Option<WaMedia>,
    /// Deprecated: use `media.url`.
    pub media_url: Option<String>,
    /// The ack. `null`, a code WAHA doesn't define, or a non-integer decodes
    /// to `None`, so a newer WAHA never fails the message; `ack_name` keeps
    /// the name.
    #[serde(default, deserialize_with = "Ack::deserialize_lenient")]
    pub ack: Option<Ack>,
    /// The ack name, for example `READ`, or `UNKNOWN` with a `null` ack.
    pub ack_name: Option<String>,
    /// A shared location.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub location: Option<WaLocation>,
    /// Shared contacts, as vCard text (`vCards`).
    #[serde(
        rename = "vCards",
        default,
        deserialize_with = "crate::de::lenient_option"
    )]
    pub v_cards: Option<Vec<String>>,
    /// The quoted message.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub reply_to: Option<WaReplyTo>,
    /// `_data`: raw engine data, unstable and engine-specific, kept as a
    /// JSON value (see the type's docs for what re-encoding keeps). `null`
    /// when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response WaMessage {
    id, timestamp, from, from_me, source, to, participant, author, body, has_media, media,
    media_url, ack, ack_name, location, v_cards, reply_to, data = "_data",
});

/// `WAMessage.media`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaMedia {
    /// Where to download it. `null` when the server doesn't download media.
    /// The link expires (`WHATSAPP_FILES_LIFETIME`, 180 s by default).
    pub url: Option<String>,
    /// The MIME type, for example `audio/ogg; codecs=opus`.
    pub mimetype: Option<String>,
    /// The file name, for documents.
    pub filename: Option<String>,
    /// `{Bucket, Key}` with S3 storage.
    pub s3: Option<Value>,
    /// Why the download failed, if it did.
    pub error: Option<Value>,
}

wire_model!(response WaMedia { url, mimetype, filename, s3, error });

/// `WALocation`. Received coordinates are strings (research sending §5.4);
/// numbers are accepted too and kept as their decimal text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaLocation {
    /// Latitude, as text.
    #[serde(default, deserialize_with = "crate::de::string_or_number")]
    pub latitude: Option<String>,
    /// Longitude, as text.
    #[serde(default, deserialize_with = "crate::de::string_or_number")]
    pub longitude: Option<String>,
    /// Whether it is a live location. `None` when not a bool.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub live: Option<bool>,
    /// The place name.
    pub name: Option<String>,
    /// The address.
    pub address: Option<String>,
    /// A link.
    pub url: Option<String>,
    /// A description.
    pub description: Option<String>,
    /// A thumbnail, as sent.
    pub thumbnail: Option<String>,
}

wire_model!(response WaLocation {
    latitude, longitude, live, name, address, url, description, thumbnail,
});

/// `WAMessage.replyTo`: the quoted message.
///
/// **Privacy:** `Debug` prints the quoted body. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WaReplyTo {
    /// The **bare** id of the quoted message, not the full id. May be missing.
    pub id: Option<String>,
    /// The quoted message's sender. May be missing.
    pub participant: Option<String>,
    /// The quoted text.
    pub body: Option<String>,
    /// Whether the quoted message has media. `false` when missing.
    #[serde(default, deserialize_with = "crate::de::flag")]
    pub has_media: bool,
    /// The quoted media (since WAHA 2026.4.1).
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub media: Option<WaMedia>,
    /// `_data`: raw engine data, kept as a JSON value like
    /// [`WaMessage::data`]. `null` when missing.
    #[serde(rename = "_data", default)]
    pub data: Value,
}

wire_model!(response WaReplyTo { id, participant, body, has_media, media, data = "_data" });

/// `GroupParticipant` in `participants/v2` and group events (research
/// contacts §4.6, receiving §4.10).
///
/// **Privacy:** it holds phone numbers. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GroupParticipant {
    /// The member's id, `@lid` or `@c.us`. Kept as text.
    pub id: String,
    /// The member's phone id (`@c.us`) when known.
    pub pn: Option<String>,
    /// The member's role. `None` when missing, `null` or not a string, so
    /// one odd member never fails a participants list.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub role: Option<GroupRole>,
}

wire_model!(response GroupParticipant { id, pn, role });

/// A group member's role. Unknown roles keep their string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum GroupRole {
    /// `left`
    Left,
    /// `participant`
    Participant,
    /// `admin`
    Admin,
    /// `superadmin`: the group's creator.
    Superadmin,
    /// A role this build doesn't know, as sent.
    Unknown(String),
}

impl<'de> Deserialize<'de> for GroupRole {
    /// Any string decodes; an unknown one gives [`GroupRole::Unknown`] with
    /// that string. Anything else is an error, which
    /// [`GroupParticipant::role`] turns into `None`.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let role = String::deserialize(deserializer)?;
        Ok(match role.as_str() {
            "left" => GroupRole::Left,
            "participant" => GroupRole::Participant,
            "admin" => GroupRole::Admin,
            "superadmin" => GroupRole::Superadmin,
            _ => GroupRole::Unknown(role),
        })
    }
}

wire_leaf!(GroupRole);

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    fn message(value: Value) -> WaMessage {
        serde_json::from_value(value).unwrap_or_else(|e| panic!("message should decode: {e}"))
    }

    /// AC6: research receiving §4.2, with the placeholders made concrete.
    #[test]
    fn wa_message_decodes_research_example() {
        let decoded = message(json!({
            "id": "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA",
            "timestamp": 1_666_943_582,
            "from": "11111111111@c.us",
            "fromMe": false,
            "source": "app",
            "to": "11111111111@c.us",
            "participant": "33333333333@lid",
            "author": "33333333333@c.us",
            "body": "Hi there!",
            "hasMedia": true,
            "media": {
                "url": "http://HOST/api/files/false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA.jpg",
                "mimetype": "image/jpeg",
                "filename": "doc.pdf",
                "s3": { "Bucket": "bucket", "Key": "key" },
                "error": null
            },
            "mediaUrl": "http://HOST/api/files/old.jpg",
            "ack": 3,
            "ackName": "READ",
            "location": {
                "latitude": "38.8937255", "longitude": "-77.0969763", "live": false,
                "name": "Place", "address": "Street 1", "url": "https://maps.example",
                "description": "Desc", "thumbnail": "base64"
            },
            "vCards": ["BEGIN:VCARD\nVERSION:3.0\nFN:Jane Doe\nEND:VCARD"],
            "replyTo": {
                "id": "AAAAAAAAAAAAAAAAAAA9", "participant": "11111111111@c.us",
                "body": "Check this out!", "hasMedia": true, "media": null, "_data": {}
            },
            "_data": { "engine": "specific" }
        }));
        assert_eq!(
            decoded,
            WaMessage {
                id: "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA".to_owned(),
                timestamp: 1_666_943_582,
                from: Some("11111111111@c.us".to_owned()),
                from_me: Some(false),
                source: Some("app".to_owned()),
                to: Some("11111111111@c.us".to_owned()),
                participant: Some("33333333333@lid".to_owned()),
                author: Some("33333333333@c.us".to_owned()),
                body: Some("Hi there!".to_owned()),
                has_media: true,
                media: Some(WaMedia {
                    url: Some(
                        "http://HOST/api/files/false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA.jpg"
                            .to_owned()
                    ),
                    mimetype: Some("image/jpeg".to_owned()),
                    filename: Some("doc.pdf".to_owned()),
                    s3: Some(json!({ "Bucket": "bucket", "Key": "key" })),
                    error: None,
                }),
                media_url: Some("http://HOST/api/files/old.jpg".to_owned()),
                ack: Some(Ack::Read),
                ack_name: Some("READ".to_owned()),
                location: Some(WaLocation {
                    latitude: Some("38.8937255".to_owned()),
                    longitude: Some("-77.0969763".to_owned()),
                    live: Some(false),
                    name: Some("Place".to_owned()),
                    address: Some("Street 1".to_owned()),
                    url: Some("https://maps.example".to_owned()),
                    description: Some("Desc".to_owned()),
                    thumbnail: Some("base64".to_owned()),
                }),
                v_cards: Some(vec![
                    "BEGIN:VCARD\nVERSION:3.0\nFN:Jane Doe\nEND:VCARD".to_owned()
                ]),
                reply_to: Some(WaReplyTo {
                    id: Some("AAAAAAAAAAAAAAAAAAA9".to_owned()),
                    participant: Some("11111111111@c.us".to_owned()),
                    body: Some("Check this out!".to_owned()),
                    has_media: true,
                    media: None,
                    data: json!({}),
                }),
                data: json!({ "engine": "specific" }),
            }
        );
        // `replyTo: null`, and a `replyTo` without id or participant.
        let no_reply = message(
            json!({ "id": "true_1@c.us_A", "timestamp": 1, "from": "1@c.us",
                                       "fromMe": true, "replyTo": null, "_data": {} }),
        );
        assert_eq!(no_reply.reply_to, None);
        let bare_reply = message(
            json!({ "id": "true_1@c.us_A", "timestamp": 1, "from": "1@c.us",
                                         "fromMe": true, "replyTo": { "body": "x" }, "_data": {} }),
        );
        assert_eq!(
            bare_reply
                .reply_to
                .map(|r| (r.id, r.participant, r.has_media)),
            Some((None, None, false))
        );
    }

    /// AC6: the other message examples in research channels §3.4, §3.5 and §3.8.
    #[test]
    fn channel_and_status_messages_decode() {
        // §3.5 REST history: no `to`, `ack: 0`.
        let history = message(json!({
            "id": "true_111111111111111111@newsletter_1111111111111111111111",
            "timestamp": 1_720_775_833, "from": "111111111111111111@newsletter", "fromMe": true,
            "body": "Caption", "hasMedia": true,
            "media": { "mimetype": "image/jpeg", "filename": null,
                       "url": "http://localhost:3000/api/files/a.jpeg", "error": null },
            "mediaUrl": "http://localhost:3000/api/files/a.jpeg",
            "ack": 0, "ackName": "PENDING", "_data": {}
        }));
        assert_eq!((history.to, history.ack), (None, Some(Ack::Pending)));

        // §3.5 incoming channel post: `ack: null`, `ackName: "UNKNOWN"`.
        let incoming = message(json!({
            "id": "false_123123@newsletter_1111", "timestamp": 1_720_776_511,
            "from": "123123@newsletter", "fromMe": false, "body": "How are you all?! ❤️",
            "hasMedia": false, "ack": null, "ackName": "UNKNOWN", "_data": {}
        }));
        assert_eq!(incoming.ack, None);
        assert_eq!(incoming.ack_name.as_deref(), Some("UNKNOWN"));
        assert_eq!((incoming.to, incoming.participant), (None, None));

        // §3.8 received status: no `from`, `fromMe` or `_data`.
        let status = message(json!({
            "id": "false_status@broadcast_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA_123123@c.us",
            "timestamp": 1_667_561_485, "body": "Check this out!", "hasMedia": true,
            "media": { "url": "http://localhost:3000/api/files/s.jpg", "mimetype": "image/jpeg", "filename": null }
        }));
        assert_eq!((status.from, status.from_me), (None, None));
        assert_eq!(status.data, Value::Null);
        assert_eq!(
            status.media.and_then(|m| m.mimetype).as_deref(),
            Some("image/jpeg")
        );

        // §3.4 channel preview message: no `from` or `fromMe`, no `ack`.
        let preview = message(json!({
            "id": "false_11111111111@c.us_AAAAAAAAAAAAAAAAAAAA", "timestamp": 1_666_943_582,
            "body": "string", "hasMedia": false,
            "media": { "url": "u", "mimetype": "m", "filename": "f", "error": null }
        }));
        assert_eq!((preview.has_media, preview.ack), (false, None));
    }

    #[test]
    fn unknown_ack_code_decodes_to_none_in_messages() {
        for ack in [
            json!(5),
            json!(-2),
            json!("3"),
            json!(2.0),
            json!({ "level": 3 }),
        ] {
            let decoded = message(
                json!({ "id": "true_1@c.us_A", "timestamp": 1, "from": "1@c.us",
                                          "fromMe": true, "ack": ack, "ackName": "NEW", "_data": {} }),
            );
            assert_eq!(decoded.ack, None, "{ack}");
            assert_eq!(decoded.ack_name.as_deref(), Some("NEW"));
        }
        let missing = message(json!({ "id": "true_1@c.us_A", "timestamp": 1, "_data": {} }));
        assert_eq!(missing.ack, None);
        let error =
            message(json!({ "id": "true_1@c.us_A", "timestamp": 1, "ack": -1, "_data": {} }));
        assert_eq!(error.ack, Some(Ack::Error));
    }

    #[test]
    fn timestamp_accepts_integer_and_float_seconds() {
        let at = |t: Value| message(json!({ "id": "true_1@c.us_A", "timestamp": t })).timestamp;
        assert_eq!(at(json!(1_666_943_582)), 1_666_943_582);
        // research receiving §4.4: reaction timestamps are float seconds.
        assert_eq!(at(json!(1_710_481_111.853)), 1_710_481_111);
        assert_eq!(at(json!(-1.5)), -2);
        for bad in [json!("1666943582"), json!(null), json!(1e300)] {
            let result = serde_json::from_value::<WaMessage>(
                json!({ "id": "true_1@c.us_A", "timestamp": bad }),
            );
            assert!(result.is_err(), "{bad}");
        }
    }

    #[test]
    fn location_coordinates_accept_strings_and_numbers() {
        let location = |lat: Value, long: Value| {
            message(json!({ "id": "true_1@c.us_A", "timestamp": 1,
                            "location": { "latitude": lat, "longitude": long } }))
            .location
            .expect("location decodes")
        };
        let strings = location(json!("38.8937255"), json!("-77.0969763"));
        assert_eq!(strings.latitude.as_deref(), Some("38.8937255"));
        assert_eq!(strings.longitude.as_deref(), Some("-77.0969763"));
        let numbers = location(json!(38.8937255), json!(-77));
        assert_eq!(numbers.latitude.as_deref(), Some("38.8937255"));
        assert_eq!(numbers.longitude.as_deref(), Some("-77"));
        let missing = location(json!(null), json!(true));
        assert_eq!((missing.latitude, missing.longitude), (None, None));
    }

    /// Review finding: a malformed nested field drops that field, not the
    /// whole message.
    #[test]
    fn malformed_nested_fields_do_not_lose_the_message() {
        let decoded = message(json!({
            "id": "false_1@c.us_A", "timestamp": 1, "from": "1@c.us", "fromMe": false,
            "body": "still here", "hasMedia": true,
            "media": { "url": "u", "mimetype": "image/jpeg", "filename": 123 },
            "location": { "latitude": "1", "longitude": "2", "name": 5 },
            "vCards": [null],
            "replyTo": { "id": "B", "body": "quoted", "media": { "url": 5 } },
            "_data": {}
        }));
        assert_eq!(decoded.body.as_deref(), Some("still here"));
        assert_eq!(
            (decoded.media, decoded.location, decoded.v_cards),
            (None, None, None)
        );
        let reply = decoded.reply_to.expect("replyTo keeps its good fields");
        assert_eq!((reply.body.as_deref(), reply.media), (Some("quoted"), None));
        let broken_reply =
            message(json!({ "id": "false_1@c.us_A", "timestamp": 1, "replyTo": "B" }));
        assert_eq!(broken_reply.reply_to, None);
    }

    /// Review finding: a non-bool `fromMe` or `live` drops that flag, not
    /// the whole message or location.
    #[test]
    fn non_bool_flags_decode_to_none() {
        for from_me in [json!("true"), json!(1), json!({})] {
            let decoded = serde_json::from_value::<WaMessage>(json!({
                "id": "true_1@c.us_A", "timestamp": 1, "fromMe": from_me, "body": "kept"
            }));
            let decoded = decoded.map(|m| (m.from_me, m.body));
            assert_eq!(
                decoded.ok(),
                Some((None, Some("kept".to_owned()))),
                "{from_me}"
            );
        }
        let location = message(json!({ "id": "true_1@c.us_A", "timestamp": 1,
            "location": { "latitude": "1", "longitude": "2", "live": "false", "name": "Place" } }))
        .location;
        assert_eq!(
            location.map(|l| (l.live, l.name)),
            Some((None, Some("Place".to_owned())))
        );
    }

    #[test]
    fn group_participant_decodes_roles_and_optional_pn() {
        // research contacts §4.6 and receiving §4.10.
        let cases = [
            (
                json!({ "id": "123@lid", "pn": "123@c.us", "role": "admin" }),
                Some("123@c.us"),
                GroupRole::Admin,
            ),
            (
                json!({ "id": "123@lid", "pn": null, "role": "participant" }),
                None,
                GroupRole::Participant,
            ),
            (
                json!({ "id": "123@c.us", "role": "superadmin" }),
                None,
                GroupRole::Superadmin,
            ),
            (
                json!({ "id": "123@lid", "role": "left" }),
                None,
                GroupRole::Left,
            ),
            (
                json!({ "id": "123@lid", "role": "owner" }),
                None,
                GroupRole::Unknown("owner".to_owned()),
            ),
        ];
        for (value, pn, role) in cases {
            let participant: GroupParticipant = serde_json::from_value(value.clone())
                .unwrap_or_else(|e| panic!("{value} should decode: {e}"));
            assert_eq!(participant.pn.as_deref(), pn, "{value}");
            assert_eq!(participant.role, Some(role), "{value}");
        }
    }

    /// Review findings: a `null`, missing or non-string `role` failed the
    /// whole participant, and with it a whole `group.v2.participants`
    /// event (#29). Then it gave the magic value `GroupRole::Unknown("")`;
    /// now it gives `None`.
    #[test]
    fn group_participant_survives_an_odd_or_missing_role() {
        for value in [
            json!({ "id": "123@lid", "pn": "123@c.us", "role": null }),
            json!({ "id": "123@lid", "pn": "123@c.us" }),
            json!({ "id": "123@lid", "pn": "123@c.us", "role": 2 }),
            json!({ "id": "123@lid", "pn": "123@c.us", "role": { "admin": true } }),
        ] {
            let participant = serde_json::from_value::<GroupParticipant>(value.clone());
            let participant = participant.map(|p| (p.id, p.pn, p.role));
            assert_eq!(
                participant.ok(),
                Some(("123@lid".to_owned(), Some("123@c.us".to_owned()), None)),
                "{value}"
            );
        }
        // Every member of a `participants` list survives one odd role.
        let members = serde_json::from_value::<Vec<GroupParticipant>>(json!([
            { "id": "1@lid", "role": "admin" },
            { "id": "2@lid", "role": null },
            { "id": "3@lid" }
        ]));
        let roles = members.map(|members| members.into_iter().map(|m| m.role).collect::<Vec<_>>());
        assert_eq!(roles.ok(), Some(vec![Some(GroupRole::Admin), None, None]));
    }

    /// `GroupRole` decodes any string, keeping an unknown one, and nothing
    /// else, so a missing role is `None` and never a magic value.
    #[test]
    fn group_role_decodes_only_strings() {
        let decode = |value: Value| serde_json::from_value::<GroupRole>(value).ok();
        assert_eq!(decode(json!("admin")), Some(GroupRole::Admin));
        assert_eq!(
            decode(json!("owner")),
            Some(GroupRole::Unknown("owner".to_owned()))
        );
        assert_eq!(decode(json!("")), Some(GroupRole::Unknown(String::new())));
        for value in [json!(null), json!(2), json!(true), json!({ "admin": true })] {
            assert_eq!(decode(value.clone()), None, "{value}");
        }
    }

    /// AC6: `_data` re-encodes to the same JSON. The input text has sorted keys
    /// and shortest-form numbers, so the bytes must match exactly.
    #[test]
    fn reencoding_leaves_data_unchanged() {
        let data = r#"{"a":[1,-2,3.5,null,true,false,[]],"big":9007199254740993,"empty":{},"neg":-9223372036854775808,"nested":{"deep":{"k":["v",{"x":null}]},"emoji":"🙏 مرحبا","escaped":"line\nquote\"\u0001"},"u":18446744073709551615,"z":0.1}"#;
        let reply_data = r#"{"Info":{"ServerID":105},"key":{"server_id":"101"}}"#;
        let text = format!(
            r#"{{"id":"false_1@c.us_A","timestamp":1,"from":"1@c.us","fromMe":false,
                "_data":{data},"replyTo":{{"id":"B","_data":{reply_data}}}}}"#
        );
        let decoded: WaMessage = serde_json::from_str(&text).expect("message decodes");
        assert_eq!(
            serde_json::to_string(&decoded.data).ok().as_deref(),
            Some(data)
        );
        let reply = decoded.reply_to.as_ref().expect("replyTo decodes");
        assert_eq!(
            serde_json::to_string(&reply.data).ok().as_deref(),
            Some(reply_data)
        );

        // The whole message re-encodes with `_data` unchanged and decodes back equal.
        let original: Value = serde_json::from_str(&text).expect("valid JSON");
        let reencoded = serde_json::to_value(&decoded).expect("message encodes");
        assert_eq!(reencoded["_data"], original["_data"]);
        assert_eq!(reencoded["replyTo"]["_data"], original["replyTo"]["_data"]);
        assert_eq!(
            serde_json::to_string(&reencoded["_data"]).ok().as_deref(),
            Some(data)
        );
        assert_eq!(
            serde_json::from_value::<WaMessage>(reencoded).ok(),
            Some(decoded)
        );

        // A `null` `_data` stays `null`.
        let null_data = message(json!({ "id": "true_1@c.us_A", "timestamp": 1, "_data": null }));
        assert_eq!(
            serde_json::to_value(&null_data)
                .ok()
                .map(|v| v["_data"].clone()),
            Some(Value::Null)
        );
    }

    /// Review finding: JS engines write doubles with up to 17 significant
    /// digits, and every one of them must come back as the same double.
    #[test]
    fn reencoding_keeps_full_precision_doubles_in_data() {
        let text = r#"{"id":"false_1@c.us_A","timestamp":1,
            "_data":{"big":18446744073709551616,"lat":0.9529788629959415,"lng":-116.54762680476847}}"#;
        let decoded: WaMessage = serde_json::from_str(text).expect("message decodes");
        assert_eq!(decoded.data["lat"].as_f64(), Some(0.952_978_862_995_941_5));
        assert_eq!(decoded.data["lng"].as_f64(), Some(-116.547_626_804_768_47));
        // Past the 64-bit range an integer is kept as the nearest double,
        // which is the value a JS engine held.
        assert_eq!(decoded.data["big"].as_f64(), Some(2_f64.powi(64)));

        let reencoded = serde_json::to_string(&decoded.data).expect("_data encodes");
        assert!(
            reencoded.contains(r#""lat":0.9529788629959415"#),
            "{reencoded}"
        );
        assert!(
            reencoded.contains(r#""lng":-116.54762680476847"#),
            "{reencoded}"
        );
        let again: Value = serde_json::from_str(&reencoded).expect("valid JSON");
        assert_eq!(again, decoded.data);
    }

    fn arb_double() -> impl Strategy<Value = f64> {
        any::<f64>().prop_filter("JSON has no NaN or infinity", |f| f.is_finite())
    }

    fn arb_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<u64>().prop_map(Value::from),
            arb_double().prop_map(Value::from),
            "\\PC{0,8}".prop_map(Value::from),
            "[\\x00-\\x1f\"\\\\]{0,4}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 48, 6, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
                proptest::collection::btree_map("\\PC{0,6}", inner, 0..5)
                    .prop_map(|m| Value::Object(m.into_iter().collect())),
            ]
        })
    }

    proptest! {
        /// AC6 for any `_data` an engine might send.
        #[test]
        fn prop_reencoding_preserves_arbitrary_data(data in arb_json(), reply_data in arb_json()) {
            let payload = json!({
                "id": "false_1@c.us_A", "timestamp": 1, "from": "1@c.us", "fromMe": false,
                "_data": data.clone(), "replyTo": { "id": "B", "_data": reply_data.clone() }
            });
            let text = serde_json::to_string(&payload).map_err(|e| TestCaseError::fail(e.to_string()))?;
            let decoded: WaMessage = serde_json::from_str(&text).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(&decoded.data, &data);
            let reencoded = serde_json::to_value(&decoded).map_err(|e| TestCaseError::fail(e.to_string()))?;
            prop_assert_eq!(&reencoded["_data"], &data);
            prop_assert_eq!(&reencoded["replyTo"]["_data"], &reply_data);
            prop_assert_eq!(serde_json::to_string(&decoded.data).ok(), serde_json::to_string(&data).ok());
        }

        /// AC6 for every double: the value decoded from `_data` text is the
        /// exact double that was written, bit for bit.
        #[test]
        fn prop_data_keeps_every_double_exactly(double in arb_double()) {
            let text = format!(
                r#"{{"id":"false_1@c.us_A","timestamp":1,"_data":{{"x":{}}}}}"#,
                Value::from(double)
            );
            let decoded: WaMessage = serde_json::from_str(&text).map_err(|e| TestCaseError::fail(e.to_string()))?;
            let back = decoded.data["x"].as_f64();
            prop_assert_eq!(back.map(f64::to_bits), Some(double.to_bits()), "{:?} came back as {:?}", double, back);
        }
    }
}
