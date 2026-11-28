//! The 10,000-message chat: determinism, content and loading (P0-08: R4–R10, AC3, AC4, AC6).

use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::Value;
use waha_mock::fixtures::tenk::{self, CHAT_ID, DEFAULT_SEED, MESSAGE_COUNT};
use waha_mock::seed::{ENGLISH_CHAT, SESSION};
use waha_mock::{MockConfig, Seed};

use crate::common::{get, repo_root, start_with};

/// sha256 of `messages.jsonl` for [`DEFAULT_SEED`]. A change here means every
/// consumer of the fixture sees different data: update it on purpose only.
const EXPECTED_SHA256: &str = "94018c427e114f10f3b731fe1e746991c4e691e3de15b28959f4399baeb3ed9c";

const DAY_S: i64 = 86_400;

fn text(message: &Value) -> &str {
    message["body"].as_str().unwrap_or("")
}

fn is_arabic(c: char) -> bool {
    ('\u{0600}'..='\u{06FF}').contains(&c)
}

fn is_emoji(c: char) -> bool {
    ('\u{1F300}'..='\u{1FAFF}').contains(&c) || ('\u{2600}'..='\u{27BF}').contains(&c)
}

fn is_flag_letter(c: char) -> bool {
    ('\u{1F1E6}'..='\u{1F1FF}').contains(&c)
}

/// `marker` + non-space … non-space + `marker`, like `*bold*`.
fn has_wrapped(body: &str, marker: char) -> bool {
    body.split(marker).enumerate().any(|(i, part)| {
        i % 2 == 1
            && !part.is_empty()
            && !part.starts_with(' ')
            && !part.ends_with(' ')
            && !part.contains('\n')
    }) && body.matches(marker).count() >= 2
}

/// The content kinds R5 lists, counted from the output itself.
fn content_counts(messages: &[Value]) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    let mut add = |kind: &'static str, yes: bool| {
        *counts.entry(kind).or_insert(0) += usize::from(yes);
    };
    for message in messages {
        let body = text(message);
        let arabic = body.chars().any(is_arabic);
        let latin = body.chars().any(|c| c.is_ascii_alphabetic());
        add("arabic text", arabic && !latin);
        add("english text", latin && !arabic);
        add("mixed-direction text", arabic && latin);
        add("*bold*", has_wrapped(body, '*'));
        add("_italic_", has_wrapped(body, '_'));
        add("~strike~", has_wrapped(body, '~'));
        add("`code`", !body.contains("```") && has_wrapped(body, '`'));
        add("```block```", body.matches("```").count() >= 2);
        add("> quote", body.lines().any(|line| line.starts_with("> ")));
        add("- list", body.lines().any(|line| line.starts_with("- ")));
        add("1. list", body.lines().any(|line| line.starts_with("1. ")));
        add("link", body.contains("https://"));
        add(
            "@mention",
            body.match_indices('@')
                .any(|(at, _)| body[at + 1..].starts_with(|c: char| c.is_ascii_digit())),
        );
        add("reply", message["replyTo"].is_object());
        add("emoji", body.chars().any(is_emoji));
        add(
            "country flag",
            body.chars().filter(|c| is_flag_letter(*c)).count() >= 2,
        );
        add("very long", body.chars().count() > 1_000);
        add(
            "single emoji",
            !body.is_empty()
                && body.chars().count() <= 4
                && body.chars().all(|c| {
                    is_emoji(c) || is_flag_letter(c) || c == '\u{FE0F}' || c == '\u{200D}'
                }),
        );
        let mimetype = message["media"]["mimetype"].as_str().unwrap_or("");
        add(
            "image",
            message["hasMedia"] == true && mimetype == "image/jpeg",
        );
        add("voice note", mimetype == "audio/ogg; codecs=opus");
        add("own message", message["fromMe"] == true);
        add(
            "@lid sender",
            message["participant"]
                .as_str()
                .is_some_and(|p| p.ends_with("@lid")),
        );
    }
    counts
}

#[test]
fn the_same_seed_gives_the_same_bytes_and_the_pinned_hash() {
    let first = tenk::generate(DEFAULT_SEED);
    let second = tenk::generate(DEFAULT_SEED);
    assert_eq!(first.messages.len(), MESSAGE_COUNT);
    assert!(
        first.messages_jsonl() == second.messages_jsonl(),
        "two runs differ"
    );
    assert_eq!(first.sha256(), EXPECTED_SHA256);
    assert_ne!(
        tenk::generate(DEFAULT_SEED + 1).sha256(),
        first.sha256(),
        "the seed matters"
    );
}

#[test]
fn messages_jsonl_has_one_message_per_line_oldest_first() {
    let chat = tenk::generate(DEFAULT_SEED);
    let jsonl = chat.messages_jsonl();
    assert!(jsonl.ends_with('\n'));
    let lines: Vec<&str> = jsonl.lines().collect();
    assert_eq!(lines.len(), MESSAGE_COUNT);
    let mut ids = HashSet::new();
    let mut previous = i64::MIN;
    for line in lines {
        let message: Value = serde_json::from_str(line).expect("each line is JSON");
        let id = message["id"].as_str().expect("an id");
        assert!(ids.insert(id.to_owned()), "duplicate id {id}");
        assert!(id.contains(CHAT_ID), "{id}");
        if message["fromMe"] == true {
            assert!(id.starts_with("true_"), "{id}");
            assert_eq!(message["to"], CHAT_ID, "{id}: own messages go to the group");
        } else {
            assert_eq!(
                message["from"], CHAT_ID,
                "{id}: others' messages come from the group"
            );
            let participant = message["participant"].as_str().expect("a sender");
            assert!(
                id.starts_with("false_") && id.ends_with(participant),
                "{id}"
            );
        }
        let at = message["timestamp"].as_i64().expect("a timestamp in s");
        assert!(at >= previous, "oldest first");
        previous = at;
    }
}

#[test]
fn every_content_kind_is_present() {
    let chat = tenk::generate(DEFAULT_SEED);
    let counts = content_counts(&chat.messages);
    let missing: Vec<_> = counts.iter().filter(|(_, n)| **n == 0).collect();
    assert!(
        missing.is_empty(),
        "missing content: {missing:?}\nall: {counts:#?}"
    );
    assert_eq!(counts.len(), 22, "every kind was counted: {counts:#?}");

    let senders: BTreeSet<&str> = chat
        .messages
        .iter()
        .filter(|m| m["fromMe"] == false)
        .filter_map(|m| m["participant"].as_str())
        .collect();
    // "About eight senders": the others plus the account itself.
    assert!((6..=10).contains(&(senders.len() + 1)), "{senders:?}");

    let times: Vec<i64> = chat
        .messages
        .iter()
        .map(|m| m["timestamp"].as_i64().expect("a timestamp"))
        .collect();
    let span = times[times.len() - 1] - times[0];
    assert!(
        (360 * DAY_S..=366 * DAY_S).contains(&span),
        "spans a year: {span} s"
    );
    let gaps: Vec<i64> = times.windows(2).map(|pair| pair[1] - pair[0]).collect();
    assert!(gaps.iter().any(|gap| *gap >= 2 * DAY_S), "a multi-day gap");
    assert!(gaps.contains(&0), "some equal timestamps");
}

#[test]
fn replies_point_at_earlier_messages_by_bare_id() {
    let chat = tenk::generate(DEFAULT_SEED);
    let mut seen = HashSet::new();
    for message in &chat.messages {
        if let Some(reply) = message["replyTo"].as_object() {
            let bare = reply["id"].as_str().expect("replyTo.id");
            assert!(
                !bare.contains('_') && !bare.contains('@'),
                "bare id: {bare}"
            );
            assert!(seen.contains(bare), "{bare} isn't an earlier message");
        }
        let full = message["id"].as_str().expect("an id");
        let bare = full.split('_').nth(2).expect("{fromMe}_{chat}_{id}");
        seen.insert(bare.to_owned());
    }
}

#[test]
fn every_voice_note_points_at_a_committed_tone() {
    let voice_dir = repo_root().join("tools/fixtures/voice");
    let chat = tenk::generate(DEFAULT_SEED);
    let files: BTreeSet<&str> = chat
        .messages
        .iter()
        .filter(|m| m["media"]["mimetype"] == "audio/ogg; codecs=opus")
        .filter_map(|m| m["media"]["url"].as_str())
        .filter_map(|url| url.rsplit('/').next())
        .collect();
    assert_eq!(files.len(), 4, "four tone lengths: {files:?}");
    for file in files {
        assert!(
            voice_dir.join(file).is_file(),
            "{file} isn't in tools/fixtures/voice/"
        );
    }
}

#[test]
fn the_chat_summary_matches_the_last_message() {
    let chat = tenk::generate(DEFAULT_SEED);
    let last = chat.messages.last().expect("messages");
    assert_eq!(chat.chat["id"], CHAT_ID);
    assert!(chat.chat["name"].is_string());
    assert_eq!(chat.chat["lastMessage"]["id"], last["id"]);
    assert_eq!(chat.chat["lastMessage"]["media"], Value::Null);
}

#[test]
fn write_creates_the_files_and_reuses_images() {
    let dir = std::env::temp_dir().join(format!("waha-mock-tenk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let report = tenk::write(&dir, DEFAULT_SEED).expect("the first write");
    let jsonl = std::fs::read_to_string(dir.join("messages.jsonl")).expect("messages.jsonl");
    let manifest: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("manifest.json")).expect("manifest.json"),
    )
    .expect("JSON");
    assert_eq!(manifest, report.manifest);
    assert_eq!(manifest["messages"], MESSAGE_COUNT);
    // As a hex string: a JSON number this big loses precision in JavaScript or jq.
    assert_eq!(manifest["seed"], format!("{DEFAULT_SEED:#018x}"));
    assert_eq!(manifest["sha256"], tenk::generate(DEFAULT_SEED).sha256());
    assert_eq!(jsonl, tenk::generate(DEFAULT_SEED).messages_jsonl());
    let chat_json: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("chat.json")).expect("chat.json"))
            .expect("JSON");
    assert_eq!(chat_json, tenk::generate(DEFAULT_SEED).chat);
    assert!(report.images_written > 0);
    for image in manifest["images"].as_array().expect("images") {
        let file = dir
            .join("media")
            .join(image["file"].as_str().expect("a file name"));
        let size = image::image_dimensions(&file).expect("a readable JPEG");
        assert_eq!(
            (Some(u64::from(size.0)), Some(u64::from(size.1))),
            (image["width"].as_u64(), image["height"].as_u64())
        );
    }

    let again = tenk::write(&dir, DEFAULT_SEED).expect("the second write");
    assert_eq!(
        again.images_written, 0,
        "images are reused by their content hash"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn the_mock_serves_the_tenk_chat_with_seed_tenk() {
    let mock = start_with(MockConfig {
        seed: Seed::TenK,
        ..MockConfig::default()
    })
    .await;
    let path = format!(
        "/api/{SESSION}/chats/{}/messages?limit=50",
        CHAT_ID.replace('@', "%40")
    );
    let (status, page) = get(&mock, &path).await;
    assert_eq!(status, 200);
    assert_eq!(page.as_array().map(Vec::len), Some(50));
    let (_, overview) = get(&mock, &format!("/api/{SESSION}/chats/overview?limit=100")).await;
    let ids: Vec<&str> = overview
        .as_array()
        .expect("a list")
        .iter()
        .filter_map(|chat| chat["id"].as_str())
        .collect();
    assert!(ids.contains(&CHAT_ID), "{ids:?}");
    assert!(
        ids.contains(&ENGLISH_CHAT),
        "the built-in chats stay: {ids:?}"
    );
}

#[tokio::test]
async fn the_builtin_seed_has_no_tenk_chat() {
    let mock = start_with(MockConfig::default()).await;
    let (_, overview) = get(&mock, &format!("/api/{SESSION}/chats/overview?limit=100")).await;
    assert!(
        overview
            .as_array()
            .expect("a list")
            .iter()
            .all(|chat| chat["id"] != CHAT_ID)
    );
}

/// A crash or a full disk mid-write must not leave a broken image that later
/// runs reuse forever.
#[test]
fn a_truncated_cached_image_is_rendered_again() {
    let dir = std::env::temp_dir().join(format!("waha-mock-tenk-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let report = tenk::write(&dir, DEFAULT_SEED).expect("the first write");
    let first = report.manifest["images"][0]["file"]
        .as_str()
        .expect("an image")
        .to_owned();
    let path = dir.join("media").join(&first);
    let whole = std::fs::read(&path).expect("the image");
    std::fs::write(&path, &whole[..whole.len() / 2]).expect("cut it in half");

    let again = tenk::write(&dir, DEFAULT_SEED).expect("the second write");
    assert_eq!(
        again.images_written, 1,
        "only the broken image is rendered again"
    );
    assert_eq!(std::fs::read(&path).expect("the image"), whole);
    let leftovers: Vec<_> = std::fs::read_dir(dir.join("media"))
        .expect("media")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".partial"))
        .collect();
    assert!(
        leftovers.is_empty(),
        "no temp files are left: {leftovers:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
