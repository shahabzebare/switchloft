//! Object keys (spec M3-01, R3): a field name stays, because finding those is
//! what the captures are for. A key that is somebody's name, number or id,
//! plain or encoded, does not.
//!
//! The names are common first names and the numbers are made up.

use super::*;

/// People's names in the spellings a programmer would also use.
const NAMES: [&str; 30] = [
    "alice",
    "Alice",
    "ALICE",
    "AliceSmith",
    "aliceSmith",
    "alice_smith",
    "ALICE_SMITH",
    "_alice",
    "alice.smith",
    "alice-smith",
    "alice2",
    "Alice99",
    "Bob",
    "Ali",
    "Ian",
    "Fatima",
    "ahmed",
    "mohammedAli",
    "JohnDoe",
    "Maria",
    "Mark",
    "max",
    "Grace",
    "Rose",
    "Will",
    "May",
    "April",
    "Bill",
    "Rich",
    "Frank",
];

/// Fields that every list of known names has, so that the rest of the object
/// is judged among them.
fn among_known_fields(key: &str) -> Value {
    let mut record = json!({
        "id": null, "from": null, "to": null, "name": null, "timestamp": null, "body": null,
    });
    record[key] = json!(true);
    record
}

fn keys(value: &Value) -> Vec<String> {
    let map = value.as_object().expect("an object");
    map.keys().cloned().collect()
}

/// Whether `key` is replaced even among known fields. What it becomes depends
/// on what it looks like: a number in hex is a longer number.
fn is_replaced_everywhere(key: &str) -> bool {
    let scrubbed = scrub(among_known_fields(key));
    scrubbed.get(key).is_none() && keys(&scrubbed).len() == 7
}

/// Whether `key` is a placeholder: no field can have that name.
fn is_placeholder(key: &str) -> bool {
    key.strip_prefix("key-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_uppercase()))
}

/// A map keyed by people: alone, all together, and with a field that most
/// objects have.
#[test]
fn a_persons_name_is_not_kept_as_a_key() {
    for name in NAMES {
        let scrubbed = scrub(json!({ name: 1 }));
        assert_eq!(scrubbed, json!({ "key-A": 0 }), "{name}");
        let scrubbed = scrub(json!({ "id": null, name: 1 }));
        assert_eq!(scrubbed, json!({ "id": null, "key-A": 0 }), "{name}");
    }
    let mut everyone: Map<String, Value> = NAMES
        .iter()
        .map(|&name| (name.to_owned(), json!(1)))
        .collect();
    for known in ["id", "name", "timestamp"] {
        everyone.insert(known.to_owned(), json!(null));
    }
    let scrubbed = scrub(Value::Object(everyone));
    let kept: Vec<String> = keys(&scrubbed)
        .into_iter()
        .filter(|key| !is_placeholder(key))
        .collect();
    assert_eq!(kept, ["id", "name", "timestamp"]);
    assert_eq!(keys(&scrubbed).len(), NAMES.len() + 3);
}

/// R6: every name in the fixtures and in the pinned OpenAPI document, and the
/// ones the research and the spec expect in `_data`, also as the only field.
#[test]
fn real_field_names_are_kept() {
    fn collect(value: &Value, properties_only: bool, out: &mut BTreeSet<String>) {
        match value {
            Value::Object(map) => {
                for (key, item) in map {
                    // The session's own metadata, which the scrubber replaces.
                    if !properties_only && key != "user.id" {
                        out.insert(key.clone());
                    }
                    if properties_only
                        && key == "properties"
                        && let Some(properties) = item.as_object()
                    {
                        out.extend(properties.keys().cloned());
                    }
                    collect(item, properties_only, out);
                }
            }
            Value::Array(items) => items
                .iter()
                .for_each(|item| collect(item, properties_only, out)),
            _ => {}
        }
    }
    let mut names = BTreeSet::new();
    for (_, fixture) in fixtures() {
        collect(&fixture, false, &mut names);
    }
    let openapi = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/openapi");
    let document = std::fs::read_dir(openapi)
        .expect("tools/openapi")
        .map(|entry| entry.expect("an entry").path())
        .find(|path| path.extension().is_some_and(|ext| ext == "json"))
        .expect("the pinned document");
    let document = std::fs::read_to_string(document).expect("the pinned document");
    let document = serde_json::from_str(&document).expect("JSON");
    collect(&document, true, &mut names);
    // Settings such as `markAsRead`, which no event or recorded response
    // holds. `mark` is not a known word, because it is a first name.
    names.retain(|name| !name.starts_with("mark"));
    assert!(names.len() > 270, "only {} names", names.len());
    names.extend(
        [
            "Info",
            "Message",
            "SenderAlt",
            "PushName",
            "ServerID",
            "IsFromMe",
            "MediaType",
            "ID",
            "_serialized",
            "__x_id",
            "remoteJid",
            "messageTimestamp",
            "conversationTimestamp",
            "messageStubType",
            "messageStubParameters",
            "mentionedIds",
            "mentionedJid",
            "mentionedJidList",
            "mentionedJIDs",
            "contextInfo",
            "extendedTextMessage",
            "stickerMessage",
            "pollCreationMessageV3",
            "pollName",
            "pollOptions",
            "pollUpdateMessage",
            "selectableOptionsCount",
            "protocolMessage",
            "jpegThumbnail",
            "JPEGThumbnail",
            "fileSha256",
            "fileSHA256",
            "fileEncSha256",
            "mediaKeyTimestamp",
            "degreesLatitude",
            "isAnimated",
            "isMyContact",
            "isWAContact",
            "lottieStickerMessage",
            "documentWithCaptionMessage",
            // Named by the review from WhatsApp's public message format.
            "accessibilityLabel",
            "stickerPackMessage",
            "viewOnceMessageV2Extension",
            "scheduledCallCreationMessage",
            "externalAdReply",
            "smbClientCampaignId",
            "t",
            "0",
            "12",
            "x-api-key",
            "X-Api-Key",
        ]
        .map(str::to_owned),
    );
    let lost: Vec<String> = names
        .into_iter()
        .filter(|name| keys(&scrub(json!({ name: null }))) != [name.as_str()])
        .collect();
    assert_eq!(
        lost, [""; 0],
        "the captures would lose these names: add their words to WORDS in field_names.rs"
    );
}

/// A field nobody has documented is kept among fields that are known, so that
/// the capture can show it. A word nobody knows has nothing to vouch for it
/// anywhere else.
///
/// This is also what can still stay: a single name among mostly known fields
/// looks just like a new field. `docs/fixtures.md` says to look for it.
#[test]
fn an_unknown_field_is_kept_only_among_known_fields() {
    let go_names = json!({ "ID": null, "Chat": null, "Sender": null, "PushName": null });
    let records = [
        (
            among_known_fields(""),
            ["wobbleMode", "wobble_count", "isWobbled", "alice"],
        ),
        (go_names, ["WobbleMode", "Wobble", "WOBBLE", "Alice"]),
    ];
    for (record, names) in records {
        for new in names {
            let mut record = record.clone();
            record[new] = json!(true);
            let scrubbed = scrub(record);
            assert_eq!(scrubbed[new], json!(true), "{new}: {scrubbed}");
            for few in [
                json!({ new: 1 }),
                json!({ "id": null, new: 1 }),
                json!({ "id": null, "name": null, new: 1, "gadget": 2 }),
                json!({ "id": null, "name": null, new: 1, "12025550143@c.us": 2 }),
            ] {
                let scrubbed = scrub(few);
                assert!(scrubbed.get(new).is_none(), "{new}: {scrubbed}");
            }
        }
    }
}

/// Names are mostly written with a capital, and the fields of one object
/// mostly in one style. A word in the other one is not a field.
#[test]
fn a_capital_among_small_letters_is_no_field() {
    for name in ["Alice", "ALICE", "AliceSmith", "Wobble", "_Alice"] {
        assert!(is_replaced_everywhere(name), "{name}");
    }
    let go_names = json!({ "ID": null, "Chat": null, "Sender": null, "alice": 1 });
    let scrubbed = scrub(go_names);
    assert_eq!(
        keys(&scrubbed),
        ["Chat", "ID", "Sender", "key-A"],
        "a small letter among capitals"
    );
    // A known field stays in any style.
    assert!(!is_replaced_everywhere("MediaType"));
}

/// What has not the form of a field name goes even among known fields.
#[test]
fn a_key_of_another_form_is_replaced_everywhere() {
    for key in [
        "alice.smith",
        "alice-smith",
        "user.id",
        "Alice Smith",
        "alice@example.com",
        "ليلى",
        "élise",
        "$alice",
        "alice$",
        "_",
        "__",
        "___id",
        "id_",
        "from__me",
        "2fa",
        "a1b2c3",
        "tel0143",
        "id2025",
        "id_20_25",
        "tel_202_555_0143",
        "alice7",
        "Bcdfgh",
        "xy",
        "Jo",
        "pneumonoultramicroscopicsilicovolcanoconiosis",
        "wobbleWobbleWobbleWobbleWobbleWobbleWobbleWobbleWobbleWobbleWobble",
    ] {
        let scrubbed = scrub(among_known_fields(key));
        assert_eq!(scrubbed["key-A"], json!(true), "{key}: {scrubbed}");
        assert!(scrubbed.get(key).is_none(), "{key}: {scrubbed}");
    }
}

/// Base64 of three bytes at a time; `url` for the URL-safe alphabet.
fn base64(bytes: &[u8], url: bool, padded: bool) -> String {
    let mut alphabet: Vec<char> = ('A'..='Z').chain('a'..='z').chain('0'..='9').collect();
    alphabet.extend(if url { ['-', '_'] } else { ['+', '/'] });
    encode(bytes, &alphabet, 6, if padded { 4 } else { 1 })
}

fn base32(bytes: &[u8]) -> String {
    let alphabet: Vec<char> = ('A'..='Z').chain('2'..='7').collect();
    encode(bytes, &alphabet, 5, 1)
}

/// `bytes` in groups of `bits` bits, padded with `=` to whole `block`s.
fn encode(bytes: &[u8], alphabet: &[char], bits: usize, block: usize) -> String {
    let all: Vec<bool> = bytes
        .iter()
        .flat_map(|byte| (0..8).rev().map(move |bit| byte >> bit & 1 == 1))
        .collect();
    let mut out: String = all
        .chunks(bits)
        .map(|chunk| {
            let value = chunk.iter().fold(0, |n, &bit| n * 2 + usize::from(bit));
            alphabet[value << (bits - chunk.len())]
        })
        .collect();
    while !out.len().is_multiple_of(block) {
        out.push('=');
    }
    out
}

/// `text` in the encodings a key could hold it in.
fn encodings(text: &str) -> Vec<String> {
    let bytes = text.as_bytes();
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    vec![
        base64(bytes, false, true),
        base64(bytes, false, false),
        base64(bytes, true, false),
        base32(bytes),
        base32(bytes).to_lowercase(),
        hex.to_uppercase(),
        hex,
    ]
}

/// A phone number in base64 has only letters and a few digits, like a field
/// name. Not even known fields around it may vouch for it.
#[test]
fn an_encoded_number_or_name_is_not_kept_as_a_key() {
    assert_eq!(base64(b"12025550143", false, false), "MTIwMjU1NTAxNDM");
    assert_eq!(base64(b"Alice", false, true), "QWxpY2U=");
    assert_eq!(base32(b"12345"), "GEZDGNBV");
    for text in [
        "12025550143",
        "+12025550143",
        "9647501234567",
        "100000000000099",
        "12025550143@c.us",
        "Alice",
        "alice smith",
        "Fatima",
        "ليلى",
    ] {
        for key in encodings(text) {
            assert!(is_replaced_everywhere(&key), "{text} as {key}");
        }
    }
}

/// One placeholder per key, the same one everywhere in a run, and never the
/// name of a field or of another key.
#[test]
fn placeholder_keys_are_unique_and_the_same_in_the_whole_run() {
    let mut scrubber = Scrubber::new();
    let first = scrubber.scrub(json!({ "Alice": 1, "Bob": 2 }));
    assert_eq!(keys(&first), ["key-A", "key-B"]);
    let again = scrubber.scrub(json!({ "list": [{ "Bob": 1 }, { "Alice": 2 }] }));
    assert_eq!(again, json!({ "list": [{ "key-B": 0 }, { "key-A": 0 }] }));
    // Somebody's key may look like a placeholder, or be a short id: fakes of
    // so few digits repeat.
    for map in [
        json!({ "key-A": 1, "key-B": 2, "keyA": 3, "Alice": 4, "keyID": 5 }),
        json!({ "1@c.us": 1, "2@c.us": 2, "3@c.us": 3, "true_1@c.us_AB": 4, "true_2@c.us_CD": 5 }),
    ] {
        let scrubbed = scrub(map.clone());
        assert_eq!(keys(&scrubbed).len(), 5, "{map} -> {scrubbed}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Whatever number it is, no encoding of it passes as a field name.
    #[test]
    fn no_encoded_number_survives_as_a_key(number in arb_phone(), plus in any::<bool>()) {
        let text = if plus { format!("+{number}") } else { number };
        for key in encodings(&text) {
            prop_assert!(is_replaced_everywhere(&key), "{} as {}", text, key);
        }
    }

    /// No two keys of an object fall together, whatever they are.
    #[test]
    fn an_object_keeps_its_number_of_keys(
        keys in prop::collection::btree_set(
            prop_oneof![arb_text(), "[0-9]{1,7}@(c\\.us|lid)", "key-?[A-Z]{1,2}"], 0..12),
    ) {
        let before: Map<String, Value> = keys.iter().map(|key| (key.clone(), Value::Null)).collect();
        let after = scrub(Value::Object(before));
        prop_assert_eq!(after.as_object().map(Map::len), Some(keys.len()), "{:?} -> {}", keys, after);
    }
}
