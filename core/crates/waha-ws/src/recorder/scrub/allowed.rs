//! The allow-list (spec M3-01, R3): the only values a scrubbed file keeps as
//! they came, and the fields whose times it keeps moved ([`is_time`]). Each
//! entry needs a known field **and** a value of the expected form, because
//! names repeat: a contact's "about" text is a `status` too.
//!
//! The names and values come from `docs/research/` (receiving §2 to §5,
//! sessions §4, contacts §4). The [`MARKERS`] are the exceptions: engines mark
//! stickers, polls and system messages with values nobody has documented yet,
//! which is what the captures are for. They keep any value that looks like an
//! enum name, such as `poll_creation`.

use serde_json::Number;
use waha_types::WahaVersion;

use super::{SUFFIXES, count_digits};
use crate::config::DEFAULT_EVENTS;

/// Fields that hold a Unix time, in seconds or milliseconds. What they hold
/// is kept, moved back by the run's [`super::TimeShift`]. Their case doesn't
/// count, as with [`MARKERS`]: GOWS writes `Timestamp`.
///
/// Not a capping cycle's `cycleStart` and `cycleEnd`: they start and end on
/// calendar boundaries, so the gaps to them would give away the day of the
/// month and the local time of every event, and the shift with them.
const TIMES: [&str; 6] = [
    "timestamp",
    "timestampMs",
    "messageTimestamp",
    "conversationTimestamp",
    "lastSeen",
    "timeEnforcementEnds",
];

/// Fields that hold an enum or a small count.
const SMALL_NUMBERS: [&str; 5] = ["ack", "color", "totalQuota", "usedQuota", "extraGuestCount"];

/// Where engines may put what marks a sticker, a poll or a system message
/// (R6), as an enum name or its number. Their case doesn't count: GOWS is
/// written in Go, which starts field names with a capital.
const MARKERS: [&str; 4] = ["type", "subtype", "messageStubType", "mediaType"];

/// The largest number kept under [`SMALL_NUMBERS`] and [`MARKERS`], in either
/// direction.
const SMALL: i64 = 99_999;

/// Whether `field`, in any case, holds a time.
pub(super) fn is_time(field: &str) -> bool {
    TIMES.iter().any(|time| time.eq_ignore_ascii_case(field))
}

/// `number` if it may stay under `field`, which holds no time.
pub(super) fn number(field: &str, number: &Number) -> Option<Number> {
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
