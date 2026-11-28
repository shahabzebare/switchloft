//! The 10k chat: one group chat with 10,000 `WAMessage`s, oldest first,
//! generated from a seed (R4, R5, R8).
//!
//! Messages are serialized from structs, so the field order in
//! `messages.jsonl` (and its sha256) doesn't depend on serde_json features.

use std::fs;
use std::io;
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::images::{self, ImageSpec, JPEG_QUALITY, RENDER_VERSION};
use super::prng::SplitMix64;
use super::words;
use crate::clock::CLOCK_START_MS;
use crate::seed::{ME, SESSION};

/// The seed `just fixtures` and `waha-mock --seed tenk` use.
pub const DEFAULT_SEED: u64 = 0x5317_C410_F700_0010;

/// How many messages the chat has.
pub const MESSAGE_COUNT: usize = 10_000;

/// The chat's id: a group, in the docs' id style.
pub const CHAT_ID: &str = "120363000000000002@g.us";

/// The chat's name in `chat.json` and the overview.
pub const CHAT_NAME: &str = "Switchloft 10k";

const DAY_S: i64 = 86_400;

/// Group members besides the account itself: four phone-number ids and
/// three `@lid` ids, with how often each one writes.
const MEMBERS: &[(&str, u64)] = &[
    ("22222222201@c.us", 22),
    ("22222222202@c.us", 18),
    ("22222222203@c.us", 14),
    ("22222222204@c.us", 10),
    ("100000000000021@lid", 14),
    ("100000000000022@lid", 12),
    ("100000000000023@lid", 10),
];

/// Shapes for the images: square, landscape, portrait and very tall, each
/// large and small.
const IMAGE_SHAPES: &[(u32, u32)] = &[
    (1024, 1024),
    (512, 512),
    (1280, 720),
    (640, 360),
    (720, 1280),
    (360, 640),
    (480, 1920),
    (240, 960),
];
const IMAGE_VARIANTS: u64 = 2;

/// Committed Ogg/Opus tones in `tools/fixtures/voice/` (R7), with how often each is used.
pub const VOICE_FILES: &[(&str, u64)] = &[
    ("tone-1s.ogg", 30),
    ("tone-5s.ogg", 40),
    ("tone-30s.ogg", 25),
    ("tone-150s.ogg", 5),
];

const IMAGE_MIMETYPE: &str = "image/jpeg";
const VOICE_MIMETYPE: &str = "audio/ogg; codecs=opus";

/// A generated chat.
#[derive(Clone)]
pub struct TenK {
    /// `WAMessage` objects, oldest first.
    pub messages: Vec<Value>,
    /// The chat's `ChatSummary`.
    pub chat: Value,
    jsonl: String,
    images: Vec<ImageSpec>,
}

/// Shows counts and the hash, not 10 MB of messages.
impl std::fmt::Debug for TenK {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TenK")
            .field("messages", &self.messages.len())
            .field("sha256", &self.sha256())
            .finish_non_exhaustive()
    }
}

impl TenK {
    /// `messages.jsonl`: one message per line, each ending with `\n`.
    pub fn messages_jsonl(&self) -> &str {
        &self.jsonl
    }

    /// The lowercase hex sha256 of [`TenK::messages_jsonl`].
    pub fn sha256(&self) -> String {
        hex(&Sha256::digest(self.jsonl.as_bytes()))
    }
}

/// `{}` in JSON, for the engine-specific `_data`.
#[derive(Serialize, Clone)]
struct Empty {}

#[derive(Serialize, Clone)]
struct Media {
    url: String,
    mimetype: &'static str,
    filename: Option<String>,
    error: Option<String>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ReplyTo {
    id: String,
    participant: Option<String>,
    body: String,
    has_media: bool,
    media: Option<Media>,
    #[serde(rename = "_data")]
    data: Empty,
}

/// A `WAMessage` (research receiving §4.2), in a fixed field order.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Message {
    id: String,
    timestamp: i64,
    from: String,
    from_me: bool,
    to: String,
    participant: Option<String>,
    body: String,
    has_media: bool,
    media: Option<Media>,
    ack: i64,
    ack_name: &'static str,
    reply_to: Option<ReplyTo>,
    #[serde(rename = "_data")]
    data: Empty,
}

/// Generates the chat. The same seed always gives the same bytes.
pub fn generate(seed: u64) -> TenK {
    let (messages, images) = build(seed);
    let mut jsonl = String::with_capacity(MESSAGE_COUNT * 400);
    let mut values = Vec::with_capacity(MESSAGE_COUNT);
    for message in &messages {
        // Plain structs of strings, numbers and options always serialize.
        let line = serde_json::to_string(message).expect("a message serializes");
        jsonl.push_str(&line);
        jsonl.push('\n');
        values.push(serde_json::to_value(message).expect("a message serializes"));
    }
    let last_message = values.last().cloned().map(|mut last| {
        // `ChatSummary.lastMessage` never has media (research receiving §9, item 7).
        last["media"] = Value::Null;
        last
    });
    let chat = json!({
        "id": CHAT_ID,
        "name": CHAT_NAME,
        "picture": null,
        "lastMessage": last_message,
        "_chat": {},
    });
    TenK {
        messages: values,
        chat,
        jsonl,
        images,
    }
}

/// Only the messages, as JSON values: what the mock serves. Skips building
/// the 4 MB JSONL text that [`generate`] makes for files and hashing.
pub(crate) fn messages(seed: u64) -> Vec<Value> {
    build(seed)
        .0
        .iter()
        // Plain structs of strings, numbers and options always serialize.
        .map(|message| serde_json::to_value(message).expect("a message serializes"))
        .collect()
}

fn build(seed: u64) -> (Vec<Message>, Vec<ImageSpec>) {
    let mut rng = SplitMix64::new(seed);
    let times = timestamps(&mut rng);
    let images = image_pool();
    let mut messages: Vec<Message> = Vec::with_capacity(MESSAGE_COUNT);
    for timestamp in times {
        let message = next_message(&mut rng, &messages, &images, timestamp);
        messages.push(message);
    }
    (messages, images)
}

/// Timestamps in seconds, oldest first, spanning exactly 365 days and ending
/// a day before the mock clock starts. Most gaps are seconds to minutes; some
/// are hours, a few are several days, and some are zero (equal timestamps).
fn timestamps(rng: &mut SplitMix64) -> Vec<i64> {
    let end = CLOCK_START_MS / 1000 - DAY_S;
    let start = end - 365 * DAY_S;
    let mut gaps: Vec<i64> = Vec::with_capacity(MESSAGE_COUNT - 1);
    for _ in 1..MESSAGE_COUNT {
        let roll = rng.below(1000);
        let gap = match roll {
            0..30 => 0,
            30..33 => rng.between(2 * 86_400, 7 * 86_400),
            33..90 => rng.between(3_600, 10 * 3_600),
            _ => rng.between(20, 1_200),
        };
        gaps.push(i64::try_from(gap).unwrap_or(0));
    }
    let total: i64 = gaps.iter().sum::<i64>().max(1);
    let span = end - start;
    let mut times = Vec::with_capacity(MESSAGE_COUNT);
    times.push(start);
    let mut elapsed = 0_i64;
    for gap in gaps {
        elapsed += gap;
        // Scale to the span with integer maths: exact and the same everywhere.
        let scaled = i128::from(elapsed) * i128::from(span) / i128::from(total);
        times.push(start + i64::try_from(scaled).unwrap_or(span));
    }
    times
}

fn image_pool() -> Vec<ImageSpec> {
    IMAGE_SHAPES
        .iter()
        .flat_map(|&(width, height)| {
            (0..IMAGE_VARIANTS).map(move |variant| ImageSpec {
                width,
                height,
                variant,
            })
        })
        .collect()
}

/// The file name of an image: its shape, variant and a hash of everything
/// that decides its bytes, so a changed renderer or encoder gets new files.
fn image_file(spec: ImageSpec) -> String {
    let key = format!(
        "waha-mock image v{RENDER_VERSION} q{JPEG_QUALITY} {}x{} {}",
        spec.width, spec.height, spec.variant
    );
    let hash = hex(&Sha256::digest(key.as_bytes()));
    format!(
        "{}x{}-{}-{}.jpg",
        spec.width,
        spec.height,
        spec.variant,
        &hash[..12]
    )
}

fn media_path(file: &str) -> String {
    format!("/api/files/{SESSION}/tenk/{file}")
}

/// An item picked in proportion to its weight.
///
/// # Panics
///
/// If `items` is empty. Every caller passes a non-empty constant.
fn weighted<'a, T>(rng: &mut SplitMix64, items: &'a [(T, u64)]) -> &'a T {
    let total: u64 = items.iter().map(|(_, weight)| weight).sum();
    let mut roll = rng.below(total);
    for (item, weight) in items {
        if roll < *weight {
            return item;
        }
        roll -= weight;
    }
    &items[items.len() - 1].0
}

fn next_message(
    rng: &mut SplitMix64,
    earlier: &[Message],
    images: &[ImageSpec],
    timestamp: i64,
) -> Message {
    let from_me = rng.percent(20);
    let sender = if from_me { ME } else { *weighted(rng, MEMBERS) };
    let wa_id = format!("{:016X}{:04X}", rng.next_u64(), rng.below(0x1_0000));
    let id = if from_me {
        format!("true_{CHAT_ID}_{wa_id}")
    } else {
        format!("false_{CHAT_ID}_{wa_id}_{sender}")
    };

    let roll = rng.below(100);
    let (body, media) = match roll {
        0..77 => (text_body(rng), None),
        77..92 => {
            let spec = *rng.pick(images);
            let caption = if rng.percent(40) {
                sentence(rng)
            } else {
                String::new()
            };
            let media = Media {
                url: media_path(&image_file(spec)),
                mimetype: IMAGE_MIMETYPE,
                filename: None,
                error: None,
            };
            (caption, Some(media))
        }
        _ => {
            let file = *weighted(rng, VOICE_FILES);
            let media = Media {
                url: media_path(&format!("voice/{file}")),
                mimetype: VOICE_MIMETYPE,
                filename: None,
                error: None,
            };
            (String::new(), Some(media))
        }
    };

    let reply_to = if !earlier.is_empty() && rng.percent(10) {
        let window = u64::try_from(earlier.len().min(200)).unwrap_or(1);
        let back = usize::try_from(rng.below(window)).unwrap_or(0);
        let quoted = &earlier[earlier.len() - 1 - back];
        Some(ReplyTo {
            id: bare_id(&quoted.id).to_owned(),
            participant: Some(quoted.participant.clone().unwrap_or_else(|| ME.to_owned())),
            body: quoted.body.clone(),
            has_media: quoted.has_media,
            media: None,
            data: Empty {},
        })
    } else {
        None
    };

    let is_voice = media.as_ref().is_some_and(|m| m.mimetype == VOICE_MIMETYPE);
    let (ack, ack_name) = match (from_me, is_voice && rng.percent(50)) {
        (true, true) => (4, "PLAYED"),
        (true, false) => (3, "READ"),
        (false, _) => (2, "DEVICE"),
    };
    let (from, to) = if from_me {
        (ME.to_owned(), CHAT_ID.to_owned())
    } else {
        (CHAT_ID.to_owned(), ME.to_owned())
    };
    Message {
        id,
        timestamp,
        from,
        from_me,
        to,
        participant: (!from_me).then(|| sender.to_owned()),
        body,
        has_media: media.is_some(),
        media,
        ack,
        ack_name,
        reply_to,
        data: Empty {},
    }
}

/// The bare WhatsApp id inside a full `{fromMe}_{chat}_{id}[_{participant}]` id.
fn bare_id(full: &str) -> &str {
    full.split('_').nth(2).unwrap_or(full)
}

fn capitalised(phrase: &str) -> String {
    let mut chars = phrase.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn english(rng: &mut SplitMix64) -> String {
    let parts = 1 + rng.below(2);
    let phrases: Vec<&str> = (0..parts).map(|_| *rng.pick(words::ENGLISH)).collect();
    capitalised(&phrases.join(", "))
}

fn arabic(rng: &mut SplitMix64) -> String {
    let parts = 1 + rng.below(2);
    let phrases: Vec<&str> = (0..parts).map(|_| *rng.pick(words::ARABIC)).collect();
    phrases.join("، ")
}

fn sentence(rng: &mut SplitMix64) -> String {
    if rng.percent(50) {
        english(rng)
    } else {
        arabic(rng)
    }
}

/// The text of a text message, covering every kind R5 lists.
fn text_body(rng: &mut SplitMix64) -> String {
    match rng.below(100) {
        0..24 => english(rng),
        24..48 => arabic(rng),
        48..58 => {
            // Mixed direction: Arabic inside English, or English inside Arabic.
            if rng.percent(50) {
                format!("{} {}", english(rng), rng.pick(words::ARABIC_WORDS))
            } else {
                format!("{} {}", arabic(rng), rng.pick(words::ENGLISH_WORDS))
            }
        }
        58..64 => {
            let marker = *rng.pick(&['*', '_', '~']);
            let word = if rng.percent(60) {
                *rng.pick(words::ENGLISH_WORDS)
            } else {
                *rng.pick(words::ARABIC_WORDS)
            };
            format!("{} {marker}{word}{marker}", sentence(rng))
        }
        64..66 => format!("{} `{}`", english(rng), rng.pick(words::INLINE_CODE)),
        66..68 => format!("```\n{}\n```", rng.pick(words::CODE_LINES)),
        68..71 => format!("> {}\n{}", sentence(rng), sentence(rng)),
        71..74 => format!(
            "- {}\n- {}\n- {}",
            sentence(rng),
            sentence(rng),
            sentence(rng)
        ),
        74..77 => format!(
            "1. {}\n2. {}\n3. {}",
            sentence(rng),
            sentence(rng),
            sentence(rng)
        ),
        77..82 => {
            let slug = rng
                .pick(words::ENGLISH)
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            format!("{} {}{slug}", sentence(rng), rng.pick(words::LINK_BASES))
        }
        82..87 => {
            let (member, _) = rng.pick(&MEMBERS[..4]);
            let number = member.trim_end_matches("@c.us");
            format!("@{number} {}", sentence(rng))
        }
        87..93 => {
            let symbol = if rng.percent(30) {
                *rng.pick(words::FLAGS)
            } else {
                *rng.pick(words::EMOJI)
            };
            format!("{} {symbol}", sentence(rng))
        }
        93..98 => {
            if rng.percent(25) {
                (*rng.pick(words::FLAGS)).to_owned()
            } else {
                (*rng.pick(words::EMOJI)).to_owned()
            }
        }
        _ => long_text(rng),
    }
}

/// Several paragraphs, alternating languages: about 2,000 characters. A test
/// checks that 300 seeds all stay over 1,000.
fn long_text(rng: &mut SplitMix64) -> String {
    let paragraphs = 6 + rng.below(4);
    let mut out = Vec::new();
    for index in 0..paragraphs {
        let count = 6 + rng.below(6);
        let paragraph: Vec<String> = (0..count)
            .map(|_| {
                if index % 2 == 0 {
                    english(rng)
                } else {
                    arabic(rng)
                }
            })
            .collect();
        let joiner = if index % 2 == 0 { ". " } else { "، " };
        out.push(paragraph.join(joiner));
    }
    out.join("\n\n")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What [`write`] did.
#[derive(Debug, Clone)]
pub struct WriteReport {
    /// The contents of `manifest.json`.
    pub manifest: Value,
    /// Images rendered by this run; the rest already existed.
    pub images_written: usize,
}

/// Writes `messages.jsonl`, `chat.json`, `manifest.json` and the images
/// (`media/*.jpg`) to `dir`. An existing image is reused when it is a whole
/// JPEG: its name hashes everything that decides its bytes. New images are
/// written to a temporary file and renamed, so a crash never leaves a cut file
/// under the real name.
///
/// # Errors
///
/// Fails if a folder or file can't be written, or an image can't be encoded.
pub fn write(dir: &Path, seed: u64) -> io::Result<WriteReport> {
    let chat = generate(seed);
    let media_dir = dir.join("media");
    fs::create_dir_all(&media_dir)?;

    let mut images_written = 0;
    let mut image_list = Vec::new();
    for spec in &chat.images {
        let file = image_file(*spec);
        let path = media_dir.join(&file);
        let reusable = fs::read(&path).is_ok_and(|bytes| images::is_complete_jpeg(&bytes));
        if !reusable {
            let bytes = images::render(*spec).map_err(io::Error::other)?;
            // Per process, so two runs into one folder never share a temp file.
            let partial = media_dir.join(format!("{file}.{}.partial", std::process::id()));
            fs::write(&partial, bytes)?;
            fs::rename(&partial, &path)?;
            images_written += 1;
        }
        image_list.push(json!({ "file": file, "width": spec.width, "height": spec.height }));
    }

    let count = |test: &dyn Fn(&Value) -> bool| chat.messages.iter().filter(|m| test(m)).count();
    let manifest = json!({
        "generator": "waha-mock gen-fixtures (spec P0-08)",
        // Hex text: a JSON number this big loses precision in JavaScript or jq.
        "seed": format!("{seed:#018x}"),
        "chat": CHAT_ID,
        "messages": chat.messages.len(),
        "sha256": chat.sha256(),
        "counts": {
            "text": count(&|m| m["hasMedia"] == false),
            "image": count(&|m| m["media"]["mimetype"] == IMAGE_MIMETYPE),
            "voice": count(&|m| m["media"]["mimetype"] == VOICE_MIMETYPE),
            "own": count(&|m| m["fromMe"] == true),
            "replies": count(&|m| m["replyTo"].is_object()),
        },
        "images": image_list,
        "voice": VOICE_FILES.iter().map(|(file, _)| *file).collect::<Vec<_>>(),
        "voiceSource": "tools/fixtures/voice/",
    });

    fs::write(dir.join("messages.jsonl"), chat.messages_jsonl())?;
    fs::write(dir.join("chat.json"), pretty(&chat.chat))?;
    fs::write(dir.join("manifest.json"), pretty(&manifest))?;
    Ok(WriteReport {
        manifest,
        images_written,
    })
}

fn pretty(value: &Value) -> String {
    // A `Value` built from JSON types always serializes.
    let mut text = serde_json::to_string_pretty(value).expect("JSON serializes");
    text.push('\n');
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_span_365_days_and_end_a_day_before_the_clock() {
        let times = timestamps(&mut SplitMix64::new(DEFAULT_SEED));
        assert_eq!(times.len(), MESSAGE_COUNT);
        assert_eq!(times[MESSAGE_COUNT - 1], CLOCK_START_MS / 1000 - DAY_S);
        assert_eq!(times[MESSAGE_COUNT - 1] - times[0], 365 * DAY_S);
    }

    #[test]
    fn image_names_change_with_every_input() {
        let spec = ImageSpec {
            width: 10,
            height: 20,
            variant: 1,
        };
        let name = image_file(spec);
        assert!(
            name.starts_with("10x20-1-") && name.ends_with(".jpg"),
            "{name}"
        );
        assert_ne!(name, image_file(ImageSpec { variant: 2, ..spec }));
        assert_ne!(name, image_file(ImageSpec { width: 11, ..spec }));
    }

    #[test]
    fn long_text_is_always_over_1000_characters() {
        for seed in 0..300 {
            let text = long_text(&mut SplitMix64::new(seed));
            assert!(
                text.chars().count() > 1_000,
                "seed {seed}: {} chars",
                text.chars().count()
            );
        }
    }

    #[test]
    fn the_mock_serves_the_same_messages_as_the_files() {
        assert_eq!(messages(DEFAULT_SEED), generate(DEFAULT_SEED).messages);
    }

    #[test]
    fn debug_output_stays_short() {
        let printed = format!("{:?}", generate(DEFAULT_SEED));
        assert!(printed.len() < 500, "{} bytes", printed.len());
    }

    #[test]
    fn bare_id_is_the_third_part() {
        assert_eq!(bare_id("false_1@g.us_ABC_2@c.us"), "ABC");
        assert_eq!(bare_id("true_1@g.us_ABC"), "ABC");
    }
}
