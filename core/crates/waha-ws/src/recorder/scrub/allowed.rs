//! The allow-list (spec M3-01, R3): the only values a scrubbed file keeps as
//! they came. Each entry needs a known field **and** a value of the expected
//! form, because names repeat: a contact's "about" text is a `status` too.
//!
//! The names and values come from `docs/research/` (receiving §2 to §5,
//! sessions §4, contacts §4). `type`, `subtype` and `messageStubType` are the
//! exceptions: engines mark stickers, polls and system messages with values
//! nobody has documented yet, which is what the captures are for. They keep
//! any value that looks like an enum name, such as `poll_creation`.

use serde_json::Number;
use waha_types::WahaVersion;

use super::{MIN_NUMBER_DIGITS, SUFFIXES, longest_digit_run};
use crate::config::DEFAULT_EVENTS;

/// Fields that hold a Unix time, in seconds or milliseconds.
const TIMES: [&str; 11] = [
    "timestamp",
    "timestampMs",
    "messageTimestamp",
    "conversationTimestamp",
    "lastSeen",
    "timeEnforcementEnds",
    "cycleStart",
    "cycleEnd",
    "startTime",
    "endTime",
    "eventTimestamp",
];

/// Unix seconds a time may have: 2009, when WhatsApp started, to 2033. No
/// phone number fits: with ten digits, national numbers start with 2 or more.
const TIME_RANGE: std::ops::RangeInclusive<f64> = 1.230_768e9..=2.0e9;

/// Fields that hold an enum or a small count.
const SMALL_NUMBERS: [&str; 8] = [
    "ack",
    "type",
    "color",
    "messageStubType",
    "totalQuota",
    "usedQuota",
    "extraGuestCount",
    "serverId",
];

/// The largest number kept under [`SMALL_NUMBERS`], in either direction.
const SMALL: i64 = 99_999;

/// Whether `number` may stay under `field`.
pub(super) fn number(field: &str, number: &Number) -> bool {
    if TIMES.contains(&field) {
        return number
            .as_f64()
            .is_some_and(|n| TIME_RANGE.contains(&n) || TIME_RANGE.contains(&(n / 1000.0)));
    }
    SMALL_NUMBERS.contains(&field)
        && number
            .as_i64()
            .is_some_and(|n| (-SMALL..=SMALL).contains(&n))
}

/// Whether `text` may stay under `field`.
pub(super) fn text(field: &str, text: &str) -> bool {
    match field {
        "event" => DEFAULT_EVENTS.contains(&text),
        "engine" => ["WEBJS", "WPP", "NOWEB", "GOWS"].contains(&text),
        "tier" => ["CORE", "PLUS"].contains(&text),
        "version" => is_version(text),
        "platform" => is_platform(text),
        // A session is named by its owner; only WAHA's own default stays.
        "session" => text == "default",
        "status" => [
            "STOPPED",
            "STARTING",
            "SCAN_QR_CODE",
            "PASSKEY_REQUIRED",
            "PASSKEY_CONFIRMATION_REQUIRED",
            "WORKING",
            "FAILED",
        ]
        .contains(&text),
        "ackName" => [
            "ERROR", "PENDING", "SERVER", "DEVICE", "READ", "PLAYED", "UNKNOWN",
        ]
        .contains(&text),
        "source" => ["app", "api"].contains(&text),
        "role" => ["left", "participant", "admin", "superadmin"].contains(&text),
        "lastKnownPresence" => {
            ["online", "offline", "typing", "recording", "paused"].contains(&text)
        }
        "action" => ["created", "rejected", "revoked"].contains(&text),
        "server" => SUFFIXES.contains(&text),
        "enforcementType" | "cappingStatus" | "mvStatus" | "oteStatus" => {
            text.len() <= 40 && text.bytes().all(|b| b.is_ascii_uppercase() || b == b'_')
        }
        "mimetype" | "mimeType" => is_mimetype(text),
        "type" | "subtype" | "messageStubType" => is_enum_name(text),
        _ => false,
    }
}

fn is_version(text: &str) -> bool {
    text.len() <= 12
        && longest_digit_run(text) < MIN_NUMBER_DIGITS
        && WahaVersion::parse(text).is_ok()
}

/// `linux/x86`: an operating system and a processor.
fn is_platform(text: &str) -> bool {
    text.split_once('/').is_some_and(|(system, processor)| {
        ["linux", "darwin", "win32", "windows"].contains(&system)
            && ["x86", "x64", "ia32", "amd64", "arm", "arm64", "aarch64"].contains(&processor)
    })
}

/// `image/jpeg` or `audio/ogg; codecs=opus`.
fn is_mimetype(text: &str) -> bool {
    let essence = text.strip_suffix("; codecs=opus").unwrap_or(text);
    essence.split_once('/').is_some_and(|(kind, name)| {
        ["application", "audio", "image", "text", "video"].contains(&kind)
            && !name.is_empty()
            && name.len() <= 80
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b".+-".contains(&b))
            && longest_digit_run(name) < MIN_NUMBER_DIGITS
    })
}

/// `poll_creation`, `gp2` or `CIPHERTEXT`: one word in one case with at most
/// two digits. `Buffer` is how Node.js marks bytes in JSON.
fn is_enum_name(text: &str) -> bool {
    let one_case = |is_letter: fn(&u8) -> bool| {
        text.as_bytes().first().is_some_and(is_letter)
            && text
                .bytes()
                .all(|b| is_letter(&b) || b.is_ascii_digit() || b == b'_')
    };
    let digits = text.bytes().filter(u8::is_ascii_digit).count();
    text == "Buffer"
        || (text.len() <= 32
            && digits <= 2
            && (one_case(u8::is_ascii_lowercase) || one_case(u8::is_ascii_uppercase)))
}
