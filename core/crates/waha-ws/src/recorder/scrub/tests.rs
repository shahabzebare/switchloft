//! The scrubber on the #9 fixtures (spec M3-01, AC1), on every shape personal
//! data can hide in, and on arbitrary JSON (property tests).
//!
//! The numbers here are made up: the docs' style (`11111111111`), or US
//! numbers from the 555-01xx range kept for fiction.
//!
//! Every test but one moves times by the fixed [`shift`], never by the
//! operating system's randomness, so that each run does the same.

mod keys;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use proptest::prelude::*;
use serde_json::{Map, Value, json};

use super::*;

const PHONE: &str = "12025550143";
const LID: &str = "100000000000099";

/// What the tests pass for a random draw: a shift of 542 days and change.
const DRAW: u64 = 12_345_678;

/// The time shift of the tests.
fn shift() -> TimeShift {
    TimeShift::from_draw(DRAW)
}

/// A scrubber for one run of the tests.
fn scrubber() -> Scrubber {
    Scrubber::with_shift(shift())
}

fn scrub(value: Value) -> Value {
    scrubber().scrub(value)
}

/// A time in seconds as the tests' shift moves it.
fn moved(seconds: i64) -> i64 {
    seconds - shift().seconds()
}

/// `value` scrubbed under a field name no allow-list knows.
fn unknown(value: Value) -> Value {
    scrub(json!({ "newField": value }))["newField"].clone()
}

/// Every JSON string and object key in `value`.
fn strings(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    fn walk(value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(text) => out.push(text.clone()),
            Value::Array(items) => items.iter().for_each(|item| walk(item, out)),
            Value::Object(map) => map.iter().for_each(|(key, item)| {
                out.push(key.clone());
                walk(item, out);
            }),
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    walk(value, &mut out);
    out
}

/// The maximal runs of ASCII digits in `text`.
fn digit_runs(text: &str) -> Vec<&str> {
    text.split(|c: char| !c.is_ascii_digit())
        .filter(|run| !run.is_empty())
        .collect()
}

// ---- the #9 fixtures (AC1) --------------------------------------------------

fn fixtures() -> Vec<(String, Value)> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("the fixtures folder") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|ext| ext == "json") {
                out.push(path);
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/events");
    let mut paths = Vec::new();
    walk(&root, &mut paths);
    paths.sort();
    assert!(paths.len() >= 57, "found only {} fixtures", paths.len());
    paths
        .into_iter()
        .map(|path| {
            let text = std::fs::read_to_string(&path).expect("a fixture");
            let name = path.display().to_string();
            (name, serde_json::from_str(&text).expect("JSON"))
        })
        .collect()
}

/// Splits `…:device@suffix` into `(digits, device, suffix)`.
fn split_jid(id: &str) -> (&str, &str, &str) {
    let (user, suffix) = id.rsplit_once('@').expect("an id");
    let (digits, device) = user.split_once(':').unwrap_or((user, ""));
    (digits, device, suffix)
}

/// AC1: ids keep their suffix and length.
#[test]
fn fixture_ids_keep_their_suffix_and_length_and_start_with_000() {
    let mut scrubber = scrubber();
    let mut seen = 0;
    for (name, fixture) in fixtures() {
        let scrubbed = scrubber.scrub(fixture.clone());
        for pointer in [
            "/me/id",
            "/me/lid",
            "/me/jid",
            "/payload/from",
            "/payload/to",
            "/payload/participant",
            "/payload/replyTo/participant",
        ] {
            let Some(before) = fixture.pointer(pointer).and_then(Value::as_str) else {
                continue;
            };
            let after = scrubbed
                .pointer(pointer)
                .and_then(Value::as_str)
                .unwrap_or_else(|| panic!("{name}{pointer} is still a string"));
            let (digits, device, suffix) = split_jid(before);
            let (fake, fake_device, fake_suffix) = split_jid(after);
            assert_eq!(
                (fake.len(), fake_device, fake_suffix),
                (digits.len(), device, suffix),
                "{name}{pointer}: {after}"
            );
            assert!(fake.starts_with("000"), "{name}{pointer}: {after}");
            assert!(fake.bytes().all(|b| b.is_ascii_digit()), "{after}");
            seen += 1;
        }
    }
    assert!(seen > 100, "only {seen} ids were checked");
}

/// AC1: full message ids keep their form, and each part follows the id maps.
#[test]
fn fixture_message_ids_keep_their_form_and_follow_the_id_map() {
    let mut scrubber = scrubber();
    for (name, fixture) in fixtures() {
        let Some(before) = fixture.pointer("/payload/id").and_then(Value::as_str) else {
            continue;
        };
        let scrubbed = scrubber.scrub(fixture.clone());
        let after = scrubbed["payload"]["id"].as_str().expect("a string");
        let parts: Vec<&str> = before.split('_').collect();
        let fakes: Vec<&str> = after.split('_').collect();
        assert_eq!(fakes.len(), parts.len(), "{name}: {after}");
        assert_eq!(fakes[0], parts[0], "{name}: fromMe");
        assert_eq!(after.len(), before.len(), "{name}: {after}");
        for (part, fake) in parts.iter().zip(&fakes).skip(1) {
            let again = scrubber.scrub(json!({ "id": part }));
            assert_eq!(again["id"], json!(fake), "{name}: {part}");
        }
    }
}

/// AC1: the same input gives the same output, in one run and in another
/// with the same time shift.
#[test]
fn the_same_input_maps_to_the_same_output() {
    let mut first = scrubber();
    let mut second = scrubber();
    for (name, fixture) in fixtures() {
        let once = first.scrub(fixture.clone());
        assert_eq!(once, first.scrub(fixture.clone()), "{name}: same run");
        assert_eq!(once, second.scrub(fixture), "{name}: another run");
    }
}

/// R3: no text, name, number or file name of any fixture is left, and what
/// the decoders need is. Times are there, moved.
#[test]
fn fixtures_lose_their_personal_data_and_keep_their_structure() {
    let mut scrubber = scrubber();
    for (name, fixture) in fixtures() {
        let scrubbed = scrubber.scrub(fixture.clone());
        let text = scrubbed.to_string();
        for personal in [
            "11111111111",
            "22222222222",
            "120363000000000001",
            "100000000000099",
            "Switchloft Fixture",
            "Hi there",
            "Sounds good",
            "Check this out",
            "Look at this",
            "Sent from the API",
            "Hello group",
            "report",
            "localhost",
            "chromium",
            "user.id",
            "9WVUYm9AsQ",
            "AX8bTgH2",
            "1234\"",
            "🙏",
        ] {
            assert!(
                !text.contains(personal),
                "{name} keeps {personal:?}: {text}"
            );
        }
        for kept in [
            "/event",
            "/engine",
            "/environment/version",
            "/environment/engine",
            "/environment/tier",
            "/environment/platform",
            "/payload/fromMe",
            "/payload/hasMedia",
            "/payload/ack",
            "/payload/ackName",
            "/payload/source",
            "/payload/status",
            "/payload/statuses/0/status",
            "/payload/statuses/2/status",
            "/payload/media/mimetype",
            "/payload/media/error",
            "/me/reachoutTimelock/enforcementType",
            "/me/messageCapping/cappingStatus",
        ] {
            assert_eq!(
                scrubbed.pointer(kept),
                fixture.pointer(kept),
                "{name}{kept}"
            );
        }
        for (time, per_second) in [
            ("/timestamp", 1000),
            ("/payload/timestamp", 1),
            ("/payload/statuses/0/timestamp", 1000),
            ("/payload/statuses/2/timestamp", 1000),
            ("/me/reachoutTimelock/timeEnforcementEnds", 1),
        ] {
            let Some(before) = fixture.pointer(time).and_then(Value::as_i64) else {
                continue;
            };
            let after = scrubbed.pointer(time).and_then(Value::as_i64);
            assert_eq!(
                after,
                Some(before - shift().seconds() * per_second),
                "{name}{time}"
            );
        }
        for cycle in [
            "/me/messageCapping/cycleStart",
            "/me/messageCapping/cycleEnd",
        ] {
            if fixture.pointer(cycle).is_some() {
                assert_eq!(scrubbed.pointer(cycle), Some(&json!(0)), "{name}{cycle}");
            }
        }
    }
}

/// The point of the fixtures: a scrubbed payload still decodes to its type.
#[test]
fn scrubbed_fixtures_still_decode_to_typed_events() {
    let mut scrubber = scrubber();
    for (name, fixture) in fixtures() {
        let text = scrubber.scrub(fixture).to_string();
        let envelope =
            crate::envelope::decode(&text).unwrap_or_else(|e| panic!("{name}: {}", e.as_str()));
        assert!(
            !matches!(envelope.payload, crate::Event::Unknown { .. }),
            "{name} decoded to Unknown: {text}"
        );
        assert!(envelope.environment.is_some(), "{name}");
    }
}

/// AC1: `@<number>` mentions in a body follow the id map, for phone numbers
/// and LIDs, so they still match `participant`, `mentionedIds` and the rest.
#[test]
fn mention_tokens_in_bodies_follow_the_id_map() {
    let (_, mut fixture) = fixtures()
        .into_iter()
        .find(|(name, _)| {
            name.replace('\\', "/")
                .ends_with("gows/message.any/group-text.json")
        })
        .expect("the group text fixture");
    fixture["payload"]["body"] = json!(format!("Hey @{LID}, ask *@11111111111*!"));
    let scrubbed = scrub(fixture);
    let payload = &scrubbed["payload"];
    let (lid, _, _) = split_jid(payload["participant"].as_str().expect("a participant"));
    let (me, _, _) = split_jid(payload["to"].as_str().expect("to"));
    assert_eq!(lid.len(), LID.len());
    assert_ne!(lid, me);
    let body = payload["body"].as_str().expect("a body");
    assert!(body.contains(&format!("@{lid}")), "{body}");
    assert!(body.contains(&format!("*@{me}")), "{body}");
    assert!(!body.contains("Hey") && !body.contains("ask"), "{body}");
}

// ---- ids --------------------------------------------------------------------

/// R3: the number is the same wherever it appears, whatever is around it.
#[test]
fn a_number_is_the_same_fake_in_every_form() {
    let scrubbed = scrub(json!({
        "chat": format!("{PHONE}@c.us"),
        "jid": format!("{PHONE}:12@s.whatsapp.net"),
        "pn": PHONE,
        "key": { "remoteJid": format!("{PHONE}@s.whatsapp.net") },
        "id": format!("false_{PHONE}@c.us_3EB0C767D097B7C7C030"),
        "body": format!("call {PHONE} or +{PHONE}"),
        "participants": { format!("{PHONE}@c.us"): { "isAdmin": true } },
    }));
    let (fake, _, _) = split_jid(scrubbed["chat"].as_str().expect("an id"));
    assert_eq!(fake.len(), PHONE.len());
    assert_eq!(scrubbed["jid"], json!(format!("{fake}:12@s.whatsapp.net")));
    assert_eq!(scrubbed["pn"], json!(fake));
    assert_eq!(
        scrubbed["key"]["remoteJid"],
        json!(format!("{fake}@s.whatsapp.net"))
    );
    let id = scrubbed["id"].as_str().expect("an id");
    assert!(id.starts_with(&format!("false_{fake}@c.us_")), "{id}");
    let body = scrubbed["body"].as_str().expect("a body");
    assert_eq!(body.matches(fake).count(), 2, "{body}");
    assert!(scrubbed["participants"][format!("{fake}@c.us")].is_object());
}

#[test]
fn different_numbers_stay_different() {
    let mut scrubber = scrubber();
    let fakes: BTreeSet<String> = (0..200)
        .map(|n| {
            let id = format!("1202555{n:04}@c.us");
            let scrubbed = scrubber.scrub(json!(id));
            scrubbed.as_str().expect("an id").to_owned()
        })
        .collect();
    assert_eq!(fakes.len(), 200);
}

/// The mapping is a counter, never a function of the number: a hash of a
/// phone number can be reversed by trying every number.
#[test]
fn the_fake_does_not_depend_on_the_number() {
    let fake = |phone: &str| scrub(json!(format!("{phone}@c.us")));
    assert_eq!(fake("12025550143"), fake("12025550199"));
    assert_eq!(
        scrub(json!({ "name": "Alice" })),
        scrub(json!({ "name": "Bob" }))
    );
}

/// An old group id starts with its creator's phone number.
#[test]
fn an_old_group_id_loses_the_creators_number() {
    let mut scrubber = scrubber();
    let group = scrubber.scrub(json!(format!("{PHONE}-1466943582@g.us")));
    let creator = scrubber.scrub(json!(format!("{PHONE}@c.us")));
    let (fake, _, _) = split_jid(creator.as_str().expect("an id"));
    let group = group.as_str().expect("an id");
    assert!(group.starts_with(&format!("{fake}-000")), "{group}");
    assert!(
        group.ends_with("@g.us") && group.len() == PHONE.len() + 16,
        "{group}"
    );
}

#[test]
fn ids_without_a_number_keep_their_meaning() {
    assert_eq!(scrub(json!("status@broadcast")), json!("status@broadcast"));
    assert_eq!(
        scrub(json!({ "server": "c.us" })),
        json!({ "server": "c.us" })
    );
}

/// `replyTo.id`, `editedMessageId`, `revokedMessageId` and engine keys use
/// the bare id: it must still match the one inside the full id.
#[test]
fn a_bare_message_id_matches_the_full_one() {
    for bare in ["3EB0C767D097B7C7C030", "ORIGINAL0001"] {
        let scrubbed = scrub(json!({
            "id": format!("true_120363000000000001@g.us_{bare}_{LID}@lid"),
            "editedMessageId": bare,
            "replyTo": { "id": bare },
            "_data": { "key": { "id": bare } },
        }));
        let full = scrubbed["id"].as_str().expect("an id");
        let fake = full.split('_').nth(2).expect("the bare part");
        assert_eq!(fake.len(), bare.len(), "{full}");
        assert_ne!(fake, bare);
        for pointer in ["/editedMessageId", "/replyTo/id", "/_data/key/id"] {
            assert_eq!(scrubbed.pointer(pointer), Some(&json!(fake)), "{pointer}");
        }
    }
}

/// `evt_…` is the dedupe key: it keeps its form and stays unique.
#[test]
fn envelope_ids_stay_unique() {
    let mut scrubber = scrubber();
    let mut fake = |id: &str| {
        let scrubbed = scrubber.scrub(json!({ "id": id }));
        scrubbed["id"].as_str().expect("an id").to_owned()
    };
    let first = fake("evt_01kdvdpkzrbqm0fwj6zmrzmxbe");
    let second = fake("evt_01kdvdncxrp5cbj8rr1ndhd8n9");
    assert_ne!(first, second);
    assert_eq!(first, fake("evt_01kdvdpkzrbqm0fwj6zmrzmxbe"));
    assert!(first.starts_with("evt_") && first.len() == 30, "{first}");
    assert!(!first.contains("kdvd"), "{first}");
}

// ---- text -------------------------------------------------------------------

/// R3: WhatsApp's formatting survives, the words don't.
#[test]
fn formatting_markers_survive_and_words_do_not() {
    let body = "*Alice* said _hello_ ~Bob~ `code`\n> quoted line\n- first\n1. one\n2. two\n```let x = 5```";
    let scrubbed = scrub(json!({ "body": body }));
    let text = scrubbed["body"].as_str().expect("a body");
    assert_eq!(
        text,
        "*textA* lorem _ipsum_ ~dolor~ `sit`\n> amet consectetur\n- adipiscing\n1. elit\n2. lorem\n```ipsum dolor sit amet```"
    );
}

/// The reply's quoted body is still the body it quotes, and a poll vote still
/// names its option.
#[test]
fn equal_texts_stay_equal_and_different_texts_stay_different() {
    let scrubbed = scrub(json!({
        "body": "Pizza tonight?",
        "replyTo": { "body": "Pizza tonight?" },
        "options": ["Yes", "No", "Maybe later"],
        "selectedOptions": ["No"],
    }));
    assert_eq!(scrubbed["body"], scrubbed["replyTo"]["body"]);
    assert_eq!(scrubbed["options"][1], scrubbed["selectedOptions"][0]);
    let options: BTreeSet<String> = strings(&scrubbed["options"]).into_iter().collect();
    assert_eq!(options.len(), 3, "{options:?}");
}

/// A removed reaction is `""` and must stay so; an emoji becomes one emoji.
#[test]
fn empty_text_stays_empty_and_emoji_become_a_fixed_one() {
    assert_eq!(scrub(json!({ "text": "" })), json!({ "text": "" }));
    for emoji in ["🙏", "❤️", "👩‍👩‍👧", "🇮🇶", "👍🏽"] {
        assert_eq!(
            scrub(json!({ "text": emoji })),
            json!({ "text": "👍" }),
            "{emoji}"
        );
    }
}

/// A phone number in free text, in any spelling, including digits that are
/// not ASCII.
#[test]
fn a_phone_number_in_free_text_is_gone() {
    for text in [
        "call 12025550143",
        "call +12025550143 now",
        "call +1 202 555 0143",
        "call (202) 555-0143",
        "202.555.0143",
        "202-555-0143",
        "my number:12025550143.",
        "1 2 0 2 5 5 5 0 1 4 3",
        "اتصل بي ١٢٠٢٥٥٥٠١٤٣",
        "call １２０２５５５０１４３",
        "1. 2. 0. 2",
        "12.\n02.\n55.\n50.\n14.\n3.",
        "12. a\n02. b\n55. c\n50. d\n14. e\n3. f",
        "a@12025550143.com",
        "wa.me/12025550143",
        "tel:+12025550143",
        "x12025550143x",
    ] {
        let scrubbed = scrub(json!({ "body": text }));
        let body = scrubbed["body"].as_str().expect("a body");
        let digits: String = body.chars().filter(char::is_ascii_digit).collect();
        for part in ["2025550143", "12025", "5550143", "555", "0143"] {
            assert!(!digits.contains(part), "{text:?} -> {body:?}");
        }
        assert!(
            body.chars().all(|c| c.is_ascii_digit() || !c.is_numeric()),
            "{text:?} -> {body:?}"
        );
    }
}

/// A link in a body, with its preview.
#[test]
fn a_link_preview_is_gone() {
    let scrubbed = scrub(json!({
        "body": "see https://shop.example.com/alice?phone=12025550143 *now*",
        "_data": {
            "matchedText": "https://shop.example.com/alice?phone=12025550143",
            "canonicalUrl": "https://shop.example.com/alice",
            "title": "Alice's shop",
            "description": "Call +1 202 555 0143",
            "jpegThumbnail": "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAYEBQYFBAYGBQYHBwYIChAKCgkJChQODwwQFxQYGBcUFhYaHSUf",
        },
    }));
    let text = scrubbed.to_string();
    for leak in ["shop", "alice", "Alice", "2025550143", "SkZJRg", "0143"] {
        assert!(!text.contains(leak), "{leak}: {text}");
    }
    let body = scrubbed["body"].as_str().expect("a body");
    assert!(body.contains("https://example.invalid/"), "{body}");
    assert!(body.ends_with('*'), "{body}");
    assert_eq!(scrubbed["_data"]["jpegThumbnail"], json!("/9j/AAAA"));
}

#[test]
fn a_file_name_keeps_only_a_known_extension() {
    let filename = |name: &str| {
        let scrubbed = scrub(json!({ "filename": name }));
        scrubbed["filename"].as_str().expect("a name").to_owned()
    };
    assert_eq!(filename("Alice Smith contract.pdf"), "textA.pdf");
    assert_eq!(filename("12025550143.jpg"), "textA.jpg");
    for odd in ["notes.alice", "alice", "x.pdf/alice", "Alice.PDFalice"] {
        let name = filename(odd);
        assert!(!name.to_lowercase().contains("alice"), "{odd} -> {name}");
    }
}

// ---- shapes -----------------------------------------------------------------

#[test]
fn a_vcard_becomes_a_placeholder_vcard_with_the_mapped_number() {
    let vcard = "BEGIN:VCARD\r\nVERSION:3.0\r\nN:Smith;Alice;;;\r\nFN:Alice Smith\r\nORG:Acme;\r\n\
                 TEL;type=CELL;type=VOICE;waid=12025550143:+1 202 555 0143\r\nEMAIL:alice@example.com\r\n\
                 ADR:;;1 Main St;Springfield;;;\r\nPHOTO;BASE64:SkZJRg==\r\nNOTE:likes tea\r\nEND:VCARD";
    let scrubbed = scrub(json!({
        "from": format!("{PHONE}@c.us"),
        "vCards": [vcard],
        "body": vcard,
    }));
    let (fake, _, _) = split_jid(scrubbed["from"].as_str().expect("an id"));
    let card = scrubbed["vCards"][0].as_str().expect("a card");
    assert!(card.starts_with("BEGIN:VCARD\nVERSION:3.0\n"), "{card}");
    assert!(card.ends_with("END:VCARD"), "{card}");
    assert!(card.contains(&format!("waid={fake}:+{fake}")), "{card}");
    assert_eq!(scrubbed["body"], scrubbed["vCards"][0]);
    for leak in [
        "Alice",
        "Smith",
        "Acme",
        "202",
        "example",
        "Main",
        "Springfield",
        "SkZJRg",
        "tea",
    ] {
        assert!(!card.contains(leak), "{leak}: {card}");
    }
}

/// A location: coordinates as JSON numbers and as strings, and the address.
#[test]
fn a_location_is_gone() {
    let scrubbed = scrub(json!({
        "location": {
            "latitude": 36.191_113, "longitude": "44.009167", "live": false,
            "name": "Alice's home", "address": "12 Main St", "url": "https://maps.example/?q=36.19,44.00",
            "description": "Alice's home\n12 Main St", "thumbnail": "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAYEBQYF",
        },
        "_data": { "degreesLatitude": 36.191_113, "degreesLongitude": 44, "lat": -36, "lng": "-44.5" },
    }));
    assert_eq!(
        scrubbed["location"],
        json!({
            "latitude": 0.0, "longitude": "0.0", "live": false,
            "name": "textC lorem", "address": "textA lorem ipsum", "url": "https://example.invalid/file",
            "description": "textB lorem\nipsum dolor sit", "thumbnail": "/9j/AAAA",
        })
    );
    assert_eq!(
        scrubbed["_data"],
        json!({ "degreesLatitude": 0.0, "degreesLongitude": 0, "lat": 0, "lng": "0.0" })
    );
}

/// A number stored as a JSON number, under names nobody listed and under
/// names that are allowed to hold a time or a small number.
#[test]
fn a_phone_number_stored_as_a_json_number_is_gone() {
    let scrubbed = scrub(json!({
        "phone": 12_025_550_143_i64, "user": 9_647_501_234_567_u64, "list": [12_025_550_143_i64, 5],
        "big": 1.2e30, "age": 42, "code": 1234,
        "timestamp": 12_025_550_143_i64, "lastSeen": 9_647_501_234_567_u64, "ack": 12_025_550_143_i64,
        "type": 12_025_550_143_i64, "color": 2_025_550_143_i64,
    }));
    assert_eq!(
        scrubbed,
        json!({
            "phone": 0, "user": 0, "list": [0, 0], "big": 0.0, "age": 0, "code": 0,
            "timestamp": 0, "lastSeen": 0, "ack": 0, "type": 0, "color": 0,
        })
    );
}

/// Times and small enum numbers are what the decoders are tested with. The
/// numbers stay as they are, and the times move back by the run's shift.
#[test]
fn times_and_small_structural_numbers_are_kept() {
    let kept = json!({ "ack": -1, "color": 3, "type": 16, "messageStubType": 27 });
    assert_eq!(scrub(kept.clone()), kept);
    let times = json!({
        "timestamp": 1_767_225_643_000_i64, "messageTimestamp": 1_767_225_643,
        "lastSeen": 1_767_225_000, "conversationTimestamp": 1_767_225_643,
        "timestampMs": 1_767_225_643_001_i64, "timeEnforcementEnds": 1_784_477_333,
        "statuses": [{ "status": "WORKING", "timestamp": 1_767_225_643_000_i64 }],
    });
    assert_eq!(
        scrub(times),
        json!({
            "timestamp": moved(1_767_225_643) * 1000, "messageTimestamp": moved(1_767_225_643),
            "lastSeen": moved(1_767_225_000), "conversationTimestamp": moved(1_767_225_643),
            "timestampMs": moved(1_767_225_643) * 1000 + 1, "timeEnforcementEnds": moved(1_784_477_333),
            "statuses": [{ "status": "WORKING", "timestamp": moved(1_767_225_643) * 1000 }],
        })
    );
    let reaction = scrub(json!({ "timestamp": 1_710_481_111.853 }));
    assert_eq!(
        reaction["timestamp"].to_string(),
        format!("{}.853", moved(1_710_481_111))
    );
}

/// A JSON document inside a string is scrubbed like one, at any depth, and
/// its field names go too: someone may have typed it.
#[test]
fn a_nested_json_string_is_scrubbed_inside() {
    let inner = json!({
        "phone": 12_025_550_143_i64, "name": "Alice", "jid": format!("{PHONE}@c.us"),
        "timestamp": 1_767_225_643, "type": "alice", "Alice": true,
    })
    .to_string();
    let middle = json!({ "params": inner }).to_string();
    let scrubbed = scrub(json!({ "chat": format!("{PHONE}@c.us"), "buttonParamsJson": middle }));
    let text = scrubbed["buttonParamsJson"].as_str().expect("a string");
    let parsed: Value = serde_json::from_str(text).expect("still JSON");
    let nested = strings(&parsed);
    let deepest: Value = nested
        .iter()
        .find_map(|text| {
            serde_json::from_str::<Value>(text)
                .ok()
                .filter(Value::is_object)
        })
        .expect("still JSON inside");
    assert_eq!(deepest.as_object().map(Map::len), Some(6));
    let chat = scrubbed["chat"].as_str().expect("an id");
    assert!(
        text.contains(chat),
        "the id map reaches nested JSON: {text}"
    );
    for leak in ["2025550143", "Alice", "alice", "1767225643"] {
        assert!(!text.contains(leak), "{leak}: {text}");
    }
}

/// The owner's `metadata` stays theirs inside a string, and so does
/// `metadata` that someone typed. The key header keeps its name only where
/// WAHA writes it, the way `just check-fixtures` expects it.
#[test]
fn metadata_and_the_key_header_inside_a_string_lose_their_keys() {
    for value in [
        json!({ "metadata": "{\"Page\": 1}" }),
        json!({ "body": "{\"metadata\": {\"Page\": 1}}" }),
        json!({ "headersJson": "{\"X-Api-Key\": \"k3y\"}" }),
    ] {
        let text = scrub(value.clone()).to_string();
        for gone in ["Page", "Api-Key", "k3y"] {
            assert!(!text.contains(gone), "{value} -> {text}");
        }
    }
}

/// R6: engines write some data as JSON inside a string, such as the members
/// of a system message. Its known field names stay, so the capture shows
/// them. Nothing vouches for an unknown one there, and the values go as the
/// owner's own words do.
#[test]
fn known_field_names_stay_in_json_inside_a_string() {
    let member =
        json!({ "id": format!("{PHONE}@s.whatsapp.net"), "admin": null, "pushName": "Alice" });
    let scrubbed = scrub(json!({ "messageStubParameters": [member.to_string()] }));
    let inner = scrubbed["messageStubParameters"][0]
        .as_str()
        .expect("a string");
    let inner: Value = serde_json::from_str(inner).expect("still JSON");
    let keys: Vec<&String> = inner.as_object().expect("an object").keys().collect();
    assert_eq!(keys, ["admin", "id", "pushName"], "{inner}");
    let id = inner["id"].as_str().expect("an id");
    assert!(
        id.starts_with("000") && id.ends_with("@s.whatsapp.net"),
        "{id}"
    );
    assert_ne!(inner["pushName"], json!("Alice"));

    let typed =
        json!({ "id": 1, "name": 2, "from": 3, "wobbleMode": 4, "Alice": 5, "type": "alice" });
    let scrubbed = scrub(json!({ "params": typed.to_string() }));
    let inner: Value =
        serde_json::from_str(scrubbed["params"].as_str().expect("a string")).expect("JSON");
    for kept in ["id", "name", "from", "type"] {
        assert!(inner.get(kept).is_some(), "{kept}: {inner}");
    }
    let text = inner.to_string();
    for gone in ["wobble", "Alice", "alice"] {
        assert!(!text.contains(gone), "{gone}: {inner}");
    }
}

/// Base64, hex and data URIs become short ones of the same kind.
#[test]
fn blobs_become_short_placeholders_of_the_same_kind() {
    let base64 = "q83vEjRWeJCrze8SNFZ4kKvN7xI0VniQq83vEjRWeJA=";
    let hex = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08";
    assert_eq!(unknown(json!(base64)), json!("AAAA"));
    assert_eq!(unknown(json!(base64.repeat(500))), json!("AAAA"));
    assert_eq!(unknown(json!(hex)), json!("00000000"));
    assert_eq!(
        unknown(json!(format!("data:image/png;base64,{base64}"))),
        json!("data:application/octet-stream;base64,AAAA")
    );
    assert_eq!(
        unknown(json!({ "type": "Buffer", "data": [12, 34, 56, 78, 90] })),
        json!({ "type": "Buffer", "data": [0, 0, 0] })
    );
    // A typed array as `JSON.stringify` writes it.
    let typed: Map<String, Value> = (0..64).map(|n| (n.to_string(), json!(n + 1))).collect();
    assert_eq!(
        unknown(Value::Object(typed)),
        json!({ "0": 0, "1": 0, "2": 0 })
    );
}

#[test]
fn media_urls_and_s3_keys_become_placeholders() {
    let scrubbed = scrub(json!({ "media": {
        "url": format!("http://localhost:3000/api/files/false_{PHONE}@c.us_AAAA.jpeg"),
        "mimetype": "image/jpeg", "filename": null, "error": null,
        "s3": { "Bucket": "alice-bucket", "Key": format!("default/{PHONE}.jpeg") },
    }}));
    assert_eq!(
        scrubbed["media"],
        json!({
            "url": "https://example.invalid/file", "mimetype": "image/jpeg", "filename": null,
            "error": null, "s3": { "Bucket": "placeholder", "Key": "placeholder" },
        })
    );
}

/// A key that is known only for its structural values is no way around the
/// scrubber: anything else under it is replaced.
#[test]
fn an_allowed_key_only_keeps_allowed_values() {
    let personal = [
        "Alice",
        "Alice Smith",
        "alice@example.com",
        "12025550143",
        "+1 202 555 0143",
    ];
    for key in [
        "event",
        "engine",
        "tier",
        "version",
        "platform",
        "session",
        "status",
        "ackName",
        "source",
        "role",
        "lastKnownPresence",
        "action",
        "mimetype",
        "type",
        "subtype",
        "server",
        "enforcementType",
        "cappingStatus",
        "colorHex",
    ] {
        for value in personal {
            let scrubbed = scrub(json!({ key: value }));
            let text = scrubbed[key].as_str().expect("a string");
            assert!(!text.contains("lice"), "{key}: {value} -> {text}");
            assert!(!text.contains("202"), "{key}: {value} -> {text}");
        }
    }
    // Each form is tight enough that a spelled-out number doesn't fit it.
    for (key, value) in [
        ("version", "202.555.0143"),
        ("version", "2025550.1.1"),
        ("mimetype", "image/202-555-0143"),
        ("type", "a202"),
        ("platform", "linux/alice"),
    ] {
        let scrubbed = scrub(json!({ key: value }));
        assert_ne!(scrubbed[key], json!(value), "{key}");
    }
    // A contact's "about" text is called `status` too.
    assert_ne!(
        scrub(json!({ "status": "married" })),
        json!({ "status": "married" })
    );
}

/// R6: what marks a sticker, a poll or a system message must survive under the
/// names each engine gives it. GOWS is written in Go, whose field names start
/// with a capital. Only an enum name or a small number stays.
#[test]
fn type_markers_are_kept_whatever_the_case_of_their_field() {
    for field in [
        "type",
        "Type",
        "mediaType",
        "MediaType",
        "mediatype",
        "subtype",
        "SubType",
        "messageStubType",
        "MessageStubType",
    ] {
        for marker in [
            json!("sticker"),
            json!("poll_creation"),
            json!("CIPHERTEXT"),
            json!("gp2"),
            json!(16),
        ] {
            assert_eq!(
                scrub(json!({ field: marker })),
                json!({ field: marker }),
                "{field}"
            );
        }
        for personal in [
            json!("Alice"),
            json!("alice smith"),
            json!("alice@example.com"),
            json!("a2025550143"),
            json!("12025550143"),
            json!("+1 202 555 0143"),
            json!(12_025_550_143_i64),
        ] {
            let text = scrub(json!({ field: personal })).to_string();
            assert!(
                !text.contains("lice") && !text.contains("202"),
                "{field}: {personal} -> {text}"
            );
        }
    }
}

/// System messages have long enum names.
#[test]
fn a_long_upper_case_marker_is_kept() {
    let long = "GROUP_PARTICIPANT_LINKED_GROUP_JOIN";
    let kept = json!({ "messageStubType": long });
    assert_eq!(scrub(kept.clone()), kept);
    let too_long = json!({ "type": "A".repeat(65) });
    assert_ne!(scrub(too_long.clone()), too_long);
}

/// `just check-fixtures` accepts a time with up to 6 decimals, so the
/// scrubber never writes one with more.
#[test]
fn a_time_keeps_at_most_six_decimals() {
    let scrubbed = scrub(json!({ "timestamp": 1_710_481_111.853_123_4 }));
    let seconds = moved(1_710_481_111);
    assert_eq!(
        scrubbed["timestamp"].to_string(),
        format!("{seconds}.853123")
    );
    let exact = scrub(json!({ "timestamp": 1_710_481_111.853 }));
    assert_eq!(exact["timestamp"].to_string(), format!("{seconds}.853"));
}

// ---- the time shift ---------------------------------------------------------

/// Seconds in a day.
const DAY: i64 = 86_400;

/// Every Unix time that `before` has and `after` kept, as `(where, before,
/// after)`: a number of 10 or more digits that is not 0 after scrubbing.
fn kept_times(before: &Value, after: &Value) -> Vec<(String, f64, f64)> {
    fn walk(before: &Value, after: &Value, at: &str, out: &mut Vec<(String, f64, f64)>) {
        match (before, after) {
            (Value::Number(b), Value::Number(a)) => {
                let (b, a) = (b.as_f64().unwrap_or(0.0), a.as_f64().unwrap_or(0.0));
                if b >= 1e9 && a != 0.0 {
                    out.push((at.to_owned(), b, a));
                }
            }
            (Value::Array(b), Value::Array(a)) => {
                for (n, (b, a)) in b.iter().zip(a).enumerate() {
                    walk(b, a, &format!("{at}/{n}"), out);
                }
            }
            (Value::Object(b), Value::Object(a)) => {
                for (key, b) in b {
                    if let Some(a) = a.get(key) {
                        walk(b, a, &format!("{at}/{key}"), out);
                    }
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(before, after, "", &mut out);
    out
}

/// Within one run the times keep their order and the gaps between them, in
/// seconds and in milliseconds. Another run, with another shift, moves them
/// elsewhere.
#[test]
fn two_runs_move_times_differently_and_each_keeps_their_order_and_gaps() {
    let seconds = [
        1_767_225_643_i64,
        1_767_225_650,
        1_767_139_200,
        1_785_553_199,
    ];
    let input: Value = seconds
        .iter()
        .map(|&s| json!({ "messageTimestamp": s, "timestamp": s * 1000 + 853, "lastSeen": s }))
        .collect();
    let mut firsts = BTreeSet::new();
    for draw in [0, DRAW, u64::MAX] {
        let run = Scrubber::with_shift(TimeShift::from_draw(draw)).scrub(input.clone());
        let read = |field: &str| -> Vec<i64> {
            let list = run.as_array().expect("a list");
            list.iter()
                .map(|item| item[field].as_i64().expect("a time"))
                .collect()
        };
        let (s, ms, seen) = (
            read("messageTimestamp"),
            read("timestamp"),
            read("lastSeen"),
        );
        for n in 0..seconds.len() {
            assert_eq!(s[n] - s[0], seconds[n] - seconds[0], "{run}");
            assert_eq!(ms[n] - ms[0], (seconds[n] - seconds[0]) * 1000, "{run}");
            // One shift for every field and both units.
            assert_eq!(ms[n], s[n] * 1000 + 853, "{run}");
            assert_eq!(seen[n], s[n], "{run}");
        }
        firsts.insert(s[0]);
    }
    assert_eq!(firsts.len(), 3, "each run moves its times by its own shift");
}

/// No kept time is the real one: each moves back by at least
/// `MIN_DAYS` and by less than `MAX_DAYS`, with the shortest and the
/// longest shift too.
#[test]
fn no_kept_time_is_its_real_one_and_each_moves_back_at_least_the_minimum() {
    let (min, max) = (times::MIN_DAYS, times::MAX_DAYS);
    let longest = u64::from(max - min) * 86_400 - 1;
    let range = i64::from(min) * DAY..i64::from(max) * DAY;
    for draw in [0, DRAW, longest, u64::MAX] {
        let shift = TimeShift::from_draw(draw);
        assert!(range.contains(&shift.seconds()), "{draw}: {shift:?}");
        let mut scrubber = Scrubber::with_shift(shift);
        let (mut seconds, mut milliseconds) = (0, 0);
        for (name, fixture) in fixtures() {
            let scrubbed = scrubber.scrub(fixture.clone());
            for (at, before, after) in kept_times(&fixture, &scrubbed) {
                assert_ne!(after, before, "{name}{at}");
                let per_second = if before >= 1e12 { 1000.0 } else { 1.0 };
                let by = (before - after) / per_second;
                assert_eq!(
                    by,
                    shift.seconds() as f64,
                    "{name}{at}: {before} -> {after}"
                );
                if per_second > 1.0 {
                    milliseconds += 1;
                } else {
                    seconds += 1;
                }
            }
        }
        assert!(
            seconds >= 30 && milliseconds >= 100,
            "{seconds} and {milliseconds} times"
        );
    }
    assert_eq!(TimeShift::from_draw(0).seconds(), i64::from(min) * DAY);
    assert_eq!(
        TimeShift::from_draw(longest).seconds(),
        i64::from(max) * DAY - 1
    );
}

/// The one test that reads the operating system's randomness, as a run does.
/// Whatever it draws, the shift is in its range. Three equal draws out of
/// 311,040,000 would take more luck than any test run has (one in 10^17).
#[test]
fn a_new_scrubber_draws_its_own_shift_from_the_operating_system() {
    let range = i64::from(times::MIN_DAYS) * DAY..i64::from(times::MAX_DAYS) * DAY;
    let real = 1_767_225_643_i64;
    let shifts: Vec<i64> = (0..3)
        .map(|_| {
            let mut scrubber = Scrubber::new().expect("the operating system has randomness");
            let time = scrubber.scrub(json!({ "timestamp": real }))["timestamp"].as_i64();
            real - time.expect("a time")
        })
        .collect();
    for shift in &shifts {
        assert!(range.contains(shift), "{shift}");
    }
    assert!(shifts.iter().any(|shift| *shift != shifts[0]), "{shifts:?}");
}

/// GOWS is written in Go, whose field names start with a capital. Its
/// `Timestamp` holds a time as much as `timestamp` does, and the read path
/// orders by them (#67, #70, #79).
#[test]
fn a_time_field_counts_in_any_case() {
    let real = 1_767_225_643_i64;
    let scrubbed = scrub(json!({
        "timestamp": real, "Timestamp": real, "TIMESTAMP": real, "LastSeen": real,
        "MessageTimestamp": real * 1000, "TimestampMS": real * 1000 + 1,
    }));
    assert_eq!(
        scrubbed,
        json!({
            "timestamp": moved(real), "Timestamp": moved(real), "TIMESTAMP": moved(real),
            "LastSeen": moved(real), "MessageTimestamp": moved(real) * 1000,
            "TimestampMS": moved(real) * 1000 + 1,
        })
    );
    // `LASTSEEN` would lose its name: in capitals it is one unknown word.
    let phone = scrub(json!({ "Timestamp": 12_025_550_143_i64, "LastSeen": 2_025_550_143 }));
    assert_eq!(phone, json!({ "Timestamp": 0, "LastSeen": 0 }));
}

/// A capping cycle starts and ends on calendar boundaries: the research's
/// example is one month from midnight in UTC+3. Kept and moved with the other
/// times, the gaps to it would give away the day of the month and the local
/// time of every event, and with them the shift. So it isn't kept. A
/// timelock's end has no such boundary, and is.
#[test]
fn a_capping_cycle_loses_its_times() {
    let scrubbed = scrub(json!({
        "messageCapping": { "cycleStart": 1_782_874_800, "cycleEnd": 1_785_553_199, "CycleEnd": 1_785_553_199 },
        "reachoutTimelock": { "timeEnforcementEnds": 1_784_477_333 },
    }));
    assert_eq!(
        scrubbed,
        json!({
            "messageCapping": { "cycleStart": 0, "cycleEnd": 0, "CycleEnd": 0 },
            "reachoutTimelock": { "timeEnforcementEnds": moved(1_784_477_333) },
        })
    );
}

/// A key that loses its name loses what its name allowed. `LASTSEEN` is one
/// unknown word, so it becomes `key-A`; a time there would be a number that
/// `just check-fixtures` rejects, in a file the recorder wrote itself.
#[test]
fn a_value_under_a_key_that_loses_its_name_is_not_kept() {
    let scrubbed = scrub(json!({
        "LASTSEEN": 1_767_225_643, "MESSAGETIMESTAMP": 1_767_225_643_000_i64,
    }));
    assert_eq!(scrubbed, json!({ "key-A": 0, "key-B": 0 }));
}

/// A time that the shift would move before 2009 isn't kept: it becomes 0,
/// as a number that is no time does.
#[test]
fn a_time_moved_out_of_range_becomes_zero() {
    // 2009-02-01: whatever the shift, it moves this before 2009.
    let early = 1_233_446_400_i64;
    let scrubbed = scrub(json!({
        "timestamp": early, "timestampMs": early * 1000, "lastSeen": early as f64 + 0.5,
    }));
    assert_eq!(
        scrubbed,
        json!({ "timestamp": 0, "timestampMs": 0, "lastSeen": 0.0 })
    );
}

/// The session's `metadata` is the owner's own data, names included, and so
/// are the session's name and the worker's id.
#[test]
fn metadata_session_names_and_the_worker_are_scrubbed() {
    let scrubbed = scrub(json!({
        "session": "alice-shop",
        "metadata": { "alice.smith": "crm-1", "type": "lead", "nested": { "alice": 1 } },
        "environment": { "worker": { "id": "alice-laptop" }, "browser": "/home/alice/chrome" },
    }));
    let text = scrubbed.to_string();
    for leak in ["alice", "crm", "lead", "nested", "laptop", "chrome"] {
        assert!(!text.contains(leak), "{leak}: {text}");
    }
    assert_eq!(
        scrub(json!({ "session": "default" })),
        json!({ "session": "default" })
    );
}

/// A map keyed by an id, a sentence or a message id.
#[test]
fn object_keys_are_scrubbed_unless_they_are_field_names() {
    let scrubbed = scrub(json!({
        format!("{PHONE}@c.us"): 1, PHONE: 2, "Alice Smith": 3, "ليلى": 4, "3EB0C767D097B7C7C030": 5,
        "a12025550143": 6, "pollCreationMessageV3": {}, "_data": {}, "user.id": 0, "x-api-key": "k3y",
        "alice": 7,
    }));
    let keys: Vec<String> = scrubbed
        .as_object()
        .expect("an object")
        .keys()
        .cloned()
        .collect();
    let text = keys.join(" ");
    for leak in ["202", "lice", "ليلى", "3EB0", "user"] {
        assert!(!text.contains(leak), "{leak}: {text}");
    }
    for kept in ["pollCreationMessageV3", "_data", "x-api-key"] {
        assert!(keys.iter().any(|key| key == kept), "{kept}: {text}");
    }
    assert_eq!(keys.len(), 11, "no two keys fell together: {text}");
    assert_eq!(scrubbed["x-api-key"], json!("***"));
}

/// Digits spread over a key are still a number.
#[test]
fn a_number_spread_over_an_object_key_is_gone() {
    for key in [
        "tel-202-555-0143",
        "tel_202_555_0143",
        "t2.0.2.5.5.5.0.1.4.3",
    ] {
        let scrubbed = scrub(json!({ key: true }));
        assert_eq!(scrubbed, json!({ "key-A": true }), "{key}");
    }
}

/// Anyone can send any text, so no length or depth may stop a capture.
#[test]
fn very_long_and_very_deep_values_do_not_panic() {
    for text in [
        "7".repeat(200_000),
        "@7".repeat(50_000),
        "*_~`".repeat(50_000),
        "a ".repeat(50_000),
        "1. x\n".repeat(50_000),
        "é".repeat(50_000),
        "[".repeat(50_000),
        format!("evt_{}", "0".repeat(100_000)),
        format!("true_{0}@c.us_{0}_{0}@lid", "7".repeat(100_000)),
    ] {
        let scrubbed = scrub(json!({ "id": text, "body": text, "new": text }));
        // A list is numbered again, so a lone 7 may come out.
        assert!(!scrubbed.to_string().contains("777"));
    }
    let mut deep = json!({ "x": PHONE });
    for _ in 0..6 {
        for _ in 0..40 {
            deep = json!([deep]);
        }
        deep = json!(deep.to_string());
    }
    assert!(
        !scrub(json!({ "new": deep }))
            .to_string()
            .contains("2025550143")
    );
}

/// The server's time zone says where its owner is.
#[test]
fn an_iso_time_loses_its_value_and_time_zone() {
    for time in ["2026-12-16T23:17:05+03:00", "2026-12-16T23:17:05.123Z"] {
        assert_eq!(
            unknown(json!(time)),
            json!("2026-01-01T00:00:00Z"),
            "{time}"
        );
    }
    assert_eq!(unknown(json!("1990-05-17")), json!("textA"));
}

#[test]
fn debug_output_never_shows_what_was_mapped_or_the_shift() {
    let mut scrubber = scrubber();
    scrubber.scrub(json!({ "from": format!("{PHONE}@c.us"), "name": "Alice" }));
    let printed = format!("{scrubber:?}");
    let seconds = shift().seconds().to_string();
    assert!(
        !printed.contains(PHONE) && !printed.contains("Alice") && !printed.contains(&seconds),
        "{printed}"
    );
    assert_eq!(format!("{:?}", shift()), "TimeShift(***)");
}

// ---- properties ---------------------------------------------------------------

/// Words the scrubber may write. A string under an unknown field may hold
/// nothing else, whatever went in.
fn is_placeholder_word(word: &str) -> bool {
    const WORDS: [&str; 21] = [
        "lorem",
        "ipsum",
        "dolor",
        "sit",
        "amet",
        "consectetur",
        "adipiscing",
        "elit",
        "https",
        "example",
        "invalid",
        "file",
        "AAAA",
        "j",
        "BEGIN",
        "END",
        "VCARD",
        "VERSION",
        "FN",
        "TEL",
        "waid",
    ];
    WORDS.contains(&word)
        || word
            .strip_prefix("text")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_uppercase()))
        || (!word.is_empty() && word.bytes().all(|b| b == b'A'))
        || [
            "data",
            "application",
            "octet",
            "stream",
            "base",
            "type",
            "CELL",
            "N",
            "T",
            "Z",
            "evt",
        ]
        .contains(&word)
        || [
            "c",
            "us",
            "s",
            "whatsapp",
            "net",
            "lid",
            "g",
            "newsletter",
            "broadcast",
            "true",
            "false",
            "status",
        ]
        .contains(&word)
}

/// Digits the scrubber may write: a fake number or a message id's counter,
/// and the short ones of a list, a device, a placeholder or the fixed date.
fn is_placeholder_number(run: &str) -> bool {
    run.starts_with("000") || run.bytes().all(|b| b == b'0') || run.len() <= 3 || run == "2026"
}

/// Checks `text`, a string from under an unknown field, against the words and
/// numbers above, one run of letters or digits at a time.
fn unsafe_part(text: &str) -> Option<String> {
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        let same = |c: char| {
            if first.is_ascii_digit() {
                c.is_ascii_digit()
            } else if first.is_alphabetic() {
                c.is_alphabetic()
            } else {
                false
            }
        };
        let end = rest
            .char_indices()
            .find(|&(at, c)| at > 0 && !same(c))
            .map_or(rest.len(), |(at, _)| at);
        let run = &rest[..end];
        let ok = if first.is_ascii_digit() {
            is_placeholder_number(run)
        } else if first.is_alphabetic() {
            is_placeholder_word(run)
        } else {
            " \n*_~`@:/.,;=+->👍".contains(first)
        };
        if !ok {
            return Some(run.to_owned());
        }
        rest = &rest[end..];
    }
    None
}

/// Ten digits or more that could be a phone number.
fn arb_phone() -> impl Strategy<Value = String> {
    "[1-9][0-9]{9,13}"
}

/// Text of every kind: anything at all, words, markers, numbers, links,
/// blobs, ids and JSON.
fn arb_text() -> impl Strategy<Value = String> {
    let leaf = prop_oneof![
        any::<String>(),
        "[ -~]{0,40}",
        "[a-zA-Z0-9+/]{0,90}={0,2}",
        "[0-9a-f]{0,80}",
        "[0-9A-F]{0,40}",
        "[a-z][a-zA-Z0-9_]{0,20}",
        "[*_~` \n>0-9.@:-]{0,30}",
        "[a-z]{3,9}\\.[a-z]{2,5}",
        "https?://[a-z0-9./?=&%_@-]{0,40}",
        "[\\p{Arabic}0-9٠-٩ ]{0,30}",
        "BEGIN:VCARD\n[ -~\n]{0,80}",
        arb_phone(),
        arb_phone().prop_map(|n| format!("{n}@c.us")),
        arb_phone().prop_map(|n| format!("{n}:12@s.whatsapp.net")),
        arb_phone().prop_map(|n| format!("{n}@unknown.suffix")),
        arb_phone().prop_map(|n| format!("true_{n}@lid_3EB0ABCDEF012345_{n}@c.us")),
        arb_phone().prop_map(|n| format!("Info: {n}, or +{n}@{n}")),
        arb_phone().prop_map(|n| json!({ "type": n, "deep": [n.parse::<u64>().ok()] }).to_string()),
    ];
    prop::collection::vec(leaf, 1..4).prop_flat_map(|parts| {
        prop_oneof![
            Just(parts.concat()),
            Just(parts.join(" ")),
            Just(parts.join("\n")),
            Just(json!(parts).to_string()),
            Just(json!({ "params": json!(parts).to_string() }).to_string()),
        ]
    })
}

/// Field names that stay wherever they are and allow no value.
const FIELD_NAMES: [&str; 8] = [
    "Info",
    "_data",
    "contextInfo",
    "fileSha256",
    "newField",
    "pollName",
    "SenderAlt",
    "sticker_message",
];

/// Any JSON under field names the allow-lists don't know.
fn arb_unknown_json() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>().prop_map(|n| if n.is_finite() { json!(n) } else { json!(1.5) }),
        arb_text().prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 24, 5, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..5).prop_map(Value::from),
            prop::collection::vec((arb_key(), inner), 0..5)
                .prop_map(|fields| Value::Object(fields.into_iter().collect())),
        ]
    })
}

/// A field name, or anything else somebody used as a key.
fn arb_key() -> impl Strategy<Value = String> {
    let field = prop::sample::select(&FIELD_NAMES[..]).prop_map(str::to_owned);
    prop_oneof![field, arb_text()]
}

fn same_type(before: &Value, after: &Value) -> bool {
    match (before, after) {
        (Value::Null, Value::Null) | (Value::String(_), Value::String(_)) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Number(a), Value::Number(b)) => a.is_f64() == b.is_f64(),
        (Value::Array(_), Value::Array(_)) | (Value::Object(_), Value::Object(_)) => true,
        _ => false,
    }
}

/// Checks everything below an unknown field: strings and keys hold only
/// placeholders, numbers are zero.
fn check_unknown(value: &Value) -> Result<(), String> {
    match value {
        Value::Null | Value::Bool(_) => Ok(()),
        Value::Number(n) if n.as_f64() == Some(0.0) => Ok(()),
        Value::Number(n) => Err(format!("the number {n}")),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(nested @ (Value::Array(_) | Value::Object(_))) => check_unknown(&nested),
            _ => unsafe_part(text).map_or(Ok(()), |part| Err(format!("{part:?} in {text:?}"))),
        },
        Value::Array(items) => items.iter().try_for_each(check_unknown),
        Value::Object(map) => map.iter().try_for_each(|(key, item)| {
            if !may_be_kept_as_a_key(key) {
                return Err(format!("the key {key:?}"));
            }
            check_unknown(item)
        }),
    }
}

/// What the property tests accept as a key: a placeholder, an index, an id of
/// placeholders, or the form of a field name. Which of those stay where is
/// what the tests in `keys` are about.
fn may_be_kept_as_a_key(key: &str) -> bool {
    let is_placeholder = key
        .strip_prefix("key-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_uppercase()));
    let has_the_form = key.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && key.len() <= 40
        && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        && key.bytes().filter(u8::is_ascii_digit).count() <= 3
        && !is_hex_message_id(key);
    is_placeholder || has_the_form || unsafe_part(key).is_none()
}

#[test]
fn the_property_checks_know_a_key_that_should_be_gone() {
    for key in [
        "key-A",
        "key-QZ",
        "12",
        "contextInfo",
        "fileSha256",
        "00000000001@c.us",
    ] {
        assert_eq!(check_unknown(&json!([{ key: 0 }])), Ok(()), "{key}");
    }
    for key in [
        "a4355",
        "tel-202-55",
        "ABCDEFABCDEF",
        "a.b",
        "Alice Smith",
        "12025550143",
    ] {
        assert!(
            check_unknown(&json!([{ key: 0 }])).is_err(),
            "{key} would pass"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Scrubbed by default: under a field no list knows, nothing but
    /// placeholders comes out, for any JSON at all.
    #[test]
    fn an_unknown_field_holds_only_placeholders(value in arb_unknown_json()) {
        let scrubbed = scrub(json!({ "newField": value }));
        if let Err(leak) = check_unknown(&scrubbed["newField"]) {
            prop_assert!(false, "{} in {}", leak, scrubbed);
        }
    }

    /// The same for text under every content field of WAHA's payloads.
    #[test]
    fn content_fields_hold_only_placeholders(
        key in prop::sample::select(vec![
            "body", "caption", "name", "pushName", "pushname", "subject", "description", "text",
            "title", "address", "displayName", "number", "pn", "participant", "invite", "tag",
        ]),
        text in arb_text(),
    ) {
        let scrubbed = scrub(json!({ key: text }));
        if let Err(leak) = check_unknown(&scrubbed[key]) {
            prop_assert!(false, "{} in {}", leak, scrubbed);
        }
    }

    /// A phone number planted in any #9 fixture, in any field and any
    /// wrapping, is gone, and so is a name.
    #[test]
    fn a_planted_number_or_name_never_survives(
        (index, place, wrapping) in (any::<prop::sample::Index>(), any::<prop::sample::Index>(), 0..12_usize),
        phone in "[2-9][1-9]{9,12}",
        name in "Zq[a-z]{6}",
    ) {
        let all = fixtures();
        let (_, mut fixture) = all[index.index(all.len())].clone();
        let planted = match wrapping {
            0 => json!(phone.parse::<u64>().expect("fits")),
            1 => json!(phone),
            2 => json!(format!("{phone}@c.us")),
            3 => json!(format!("{name} +{phone} {name}")),
            4 => json!(json!({ "type": name, name.as_str(): phone }).to_string()),
            5 => json!(format!("BEGIN:VCARD\nFN:{name}\nTEL;waid={phone}:+{phone}\nEND:VCARD")),
            6 => json!({ "title": name, "canonicalUrl": format!("https://{name}.com/{phone}") }),
            7 => json!(format!("{name}-{phone}.pdf")),
            8 => json!({ "latitude": format!("{phone}.5"), "name": name }),
            9 => json!({ format!("{phone}@lid"): { format!("{name} x"): name } }),
            10 => json!([phone.parse::<f64>().expect("a number"), name]),
            _ => json!(format!("false_{phone}@c.us_3EB0{name}_{phone}@lid")),
        };
        let mut pointers = Vec::new();
        fn walk(value: &Value, at: String, out: &mut Vec<String>) {
            match value {
                Value::Object(map) => map.iter().for_each(|(key, item)| walk(item, format!("{at}/{key}"), out)),
                Value::Array(items) => items.iter().enumerate().for_each(|(n, item)| walk(item, format!("{at}/{n}"), out)),
                _ => {}
            }
            out.push(at);
        }
        walk(&fixture, String::new(), &mut pointers);
        let pointer = &pointers[place.index(pointers.len())];
        *fixture.pointer_mut(pointer).expect("a place") = planted;
        let scrubbed = scrub(fixture);
        let text = scrubbed.to_string();
        // What `just check-fixtures` asks of every string.
        for part in strings(&scrubbed) {
            for run in digit_runs(&part).into_iter().filter(|run| run.len() >= 6) {
                prop_assert!(run.starts_with("000"), "{} at {:?}: {}", run, pointer, text);
            }
        }
        prop_assert!(!text.contains(&phone), "{} at {:?}: {}", phone, pointer, text);
        prop_assert!(!text.contains(&phone[1..8]), "{} at {:?}: {}", phone, pointer, text);
        prop_assert!(!text.contains(&name), "{} at {:?}: {}", name, pointer, text);
    }

    /// The shape of a payload survives: same types, same number of items, and
    /// plain field names.
    #[test]
    fn the_structure_survives(
        fields in prop::collection::btree_map(prop::sample::select(&FIELD_NAMES[..]), arb_unknown_json(), 0..6),
    ) {
        let before: Map<String, Value> =
            fields.into_iter().map(|(key, value)| (key.to_owned(), value)).collect();
        let before = Value::Object(before);
        let after = scrub(before.clone());
        let (before, after) = (before.as_object().expect("an object"), after.as_object().expect("an object"));
        prop_assert_eq!(before.keys().collect::<Vec<_>>(), after.keys().collect::<Vec<_>>());
        for (key, value) in before {
            prop_assert!(same_type(value, &after[key]), "{}: {} -> {}", key, value, after[key]);
        }
    }

    /// One run maps one number one way, whatever it has seen in between.
    #[test]
    fn the_map_is_consistent_within_a_run(
        phones in prop::collection::btree_set(arb_phone(), 1..12),
        noise in arb_unknown_json(),
    ) {
        let mut scrubber = scrubber();
        let mut map = |phone: &String| scrubber.scrub(json!(format!("{phone}@c.us")));
        let first: Vec<Value> = phones.iter().map(&mut map).collect();
        scrubber.scrub(noise);
        let mut map = |phone: &String| scrubber.scrub(json!(format!("{phone}@c.us")));
        let again: Vec<Value> = phones.iter().map(&mut map).collect();
        prop_assert_eq!(&first, &again);
        let distinct: BTreeSet<String> = first.iter().map(Value::to_string).collect();
        prop_assert_eq!(distinct.len(), phones.len());
        for (phone, fake) in phones.iter().zip(&first) {
            let fake = fake.as_str().expect("an id");
            prop_assert_eq!(fake.len(), phone.len() + 5);
            prop_assert!(fake.starts_with("000") && fake.ends_with("@c.us"), "{}", fake);
        }
    }
}
