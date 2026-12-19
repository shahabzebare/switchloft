//! The allow-list (spec M3-01, R3): the only values a scrubbed file keeps as
//! they came. Each entry needs a known field **and** a value of the expected
//! form, because names repeat: a contact's "about" text is a `status` too.
//!
//! The names and values come from `docs/research/` (receiving §2 to §5,
//! sessions §4, contacts §4). The [`MARKERS`] are the exceptions: engines mark
//! stickers, polls and system messages with values nobody has documented yet,
//! which is what the captures are for. They keep any value that looks like an
//! enum name, such as `poll_creation`.

use serde_json::Number;
use waha_types::WahaVersion;

use super::{SUFFIXES, TimeShift, count_digits};
use crate::config::DEFAULT_EVENTS;

/// Fields that hold a Unix time, in seconds or milliseconds.
const TIMES: [&str; 8] = [
    "timestamp",
    "timestampMs",
    "messageTimestamp",
    "conversationTimestamp",
    "lastSeen",
    "timeEnforcementEnds",
    "cycleStart",
    "cycleEnd",
];

/// Unix seconds a time may have: 2009, when WhatsApp started, to 2033. In
/// seconds or milliseconds that is 10 or 13 digits starting with 1. No phone
/// number with its country code is like that: after +1 come ten more digits.
const TIME_RANGE: std::ops::RangeInclusive<f64> = 1.230_768e9..=2.0e9;

/// The most decimals a time keeps: `just check-fixtures` accepts no more.
const TIME_DECIMALS: usize = 6;

/// Fields that hold an enum or a small count.
const SMALL_NUMBERS: [&str; 5] = ["ack", "color", "totalQuota", "usedQuota", "extraGuestCount"];

/// Where engines may put what marks a sticker, a poll or a system message
/// (R6), as an enum name or its number. Their case doesn't count: GOWS is
/// written in Go, which starts field names with a capital.
const MARKERS: [&str; 4] = ["type", "subtype", "messageStubType", "mediaType"];

/// The largest number kept under [`SMALL_NUMBERS`] and [`MARKERS`], in either
/// direction.
const SMALL: i64 = 99_999;

/// `number` if it may stay under `field`, rounded where a time has more
/// decimals than [`TIME_DECIMALS`].
pub(super) fn number(field: &str, number: &Number, _shift: TimeShift) -> Option<Number> {
    if TIMES.contains(&field) {
        let n = number.as_f64()?;
        if !(TIME_RANGE.contains(&n) || TIME_RANGE.contains(&(n / 1000.0))) {
            return None;
        }
        let decimals = number
            .to_string()
            .split_once('.')
            .map_or(0, |(_, fraction)| fraction.len());
        if decimals <= TIME_DECIMALS {
            return Some(number.clone());
        }
        // Rounded from the exact value. A step of 1e-6 is wider than an f64's
        // at these sizes, so the result is written with 6 decimals at most.
        let rounded = format!("{n:.TIME_DECIMALS$}").parse().ok()?;
        return Number::from_f64(rounded);
    }
    let small = number
        .as_i64()
        .is_some_and(|n| (-SMALL..=SMALL).contains(&n));
    ((SMALL_NUMBERS.contains(&field) || is_marker(field)) && small).then(|| number.clone())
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
        _ => is_marker(field) && is_enum_name(text),
    }
}

/// Whether `field` is one of the [`MARKERS`].
fn is_marker(field: &str) -> bool {
    MARKERS
        .iter()
        .any(|marker| marker.eq_ignore_ascii_case(field))
}

/// `2026.10.1`: a year, a month and a build number.
pub(in crate::recorder) fn is_version(text: &str) -> bool {
    WahaVersion::parse(text).is_ok_and(|version| {
        (2020..2100).contains(&version.year())
            && (1..=12).contains(&version.month())
            && version.build() < 1_000
            && text.len() <= "2026.10.100".len()
    })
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
            && count_digits(name) <= 2
    })
}

/// `poll_creation`, `gp2` or `CIPHERTEXT`: one word in one case with at most
/// two digits, up to 32 characters, or 64 in capitals
/// (`GROUP_PARTICIPANT_LINKED_GROUP_JOIN`). `Buffer` is how Node.js marks bytes in JSON.
fn is_enum_name(text: &str) -> bool {
    let one_case = |is_letter: fn(&u8) -> bool| {
        text.as_bytes().first().is_some_and(is_letter)
            && text
                .bytes()
                .all(|b| is_letter(&b) || b.is_ascii_digit() || b == b'_')
    };
    text == "Buffer"
        || (count_digits(text) <= 2
            && ((text.len() <= 32 && one_case(u8::is_ascii_lowercase))
                || (text.len() <= 64 && one_case(u8::is_ascii_uppercase))))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    /// `just check-fixtures` accepts a Unix time in the fields where the
    /// scrubber keeps one, and in no other.
    #[test]
    fn the_scrub_check_knows_the_same_time_fields() {
        let script =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/checks/check-fixtures.sh");
        let script = std::fs::read_to_string(script).expect("the script");
        let fields: BTreeSet<&str> = script
            .lines()
            .find_map(|line| line.strip_prefix("time_fields='")?.strip_suffix('\''))
            .expect("the line with the time fields")
            .split('|')
            .collect();
        assert_eq!(fields, BTreeSet::from(TIMES));
    }
}
