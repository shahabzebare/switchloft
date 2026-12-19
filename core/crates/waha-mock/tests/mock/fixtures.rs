//! The per-engine event fixtures in `tools/fixtures/events/` (P0-08: R1–R3, AC1, AC2).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common::repo_root;

const ENGINES: [&str; 3] = ["webjs", "noweb", "gows"];

/// Cases every engine has (R2).
const COMMON_CASES: &[(&str, &[&str])] = &[
    (
        "message.any",
        &[
            "text",
            "reply",
            "image",
            "voice",
            "document",
            "own-api",
            "group-text",
            // Spec M3-04, AC1: the ingest snapshots.
            "formatted-text",
            "video",
            "location",
            "vcard",
            "reply-no-id",
        ],
    ),
    ("message.reaction", &["add", "remove"]),
    ("message.ack", &["read"]),
    ("message.ack.group", &["read"]),
    (
        "session.status",
        &[
            "stopped",
            "starting",
            "scan-qr-code",
            "working-me",
            "working-timelock",
            "working-capping",
            "failed",
        ],
    ),
];

/// Cases only GOWS has (R2).
const GOWS_CASES: &[(&str, &[&str])] = &[(
    "session.status",
    &[
        "passkey-required",
        "passkey-confirmation-required",
        "failed-temporary-ban",
    ],
)];

/// The `status` each session.status case must carry.
const COMMON_STATUSES: &[(&str, &str)] = &[
    ("stopped", "STOPPED"),
    ("starting", "STARTING"),
    ("scan-qr-code", "SCAN_QR_CODE"),
    ("working-me", "WORKING"),
    ("working-timelock", "WORKING"),
    ("working-capping", "WORKING"),
    ("failed", "FAILED"),
];
const GOWS_STATUSES: &[(&str, &str)] = &[
    ("passkey-required", "PASSKEY_REQUIRED"),
    (
        "passkey-confirmation-required",
        "PASSKEY_CONFIRMATION_REQUIRED",
    ),
    ("failed-temporary-ban", "FAILED"),
];

const ENVELOPE_FIELDS: [&str; 9] = [
    "engine",
    "environment",
    "event",
    "id",
    "me",
    "metadata",
    "payload",
    "session",
    "timestamp",
];

fn events_dir() -> PathBuf {
    repo_root().join("tools/fixtures/events")
}

struct Fixture {
    engine: String,
    event: String,
    case: String,
    path: PathBuf,
    json: Value,
}

fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap_or_else(|error| panic!("{} can't be read: {error}", dir.display()))
        .map(|entry| {
            entry
                .expect("a folder entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        // Skip dotfiles such as Finder's .DS_Store.
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    names
}

/// Every `<engine>/<event>/<case>.json` under `tools/fixtures/events/`.
fn fixtures() -> Vec<Fixture> {
    let root = events_dir();
    let mut found = Vec::new();
    for engine in names_in(&root) {
        let engine_dir = root.join(&engine);
        if !engine_dir.is_dir() {
            continue; // MANIFEST.md
        }
        for event in names_in(&engine_dir) {
            for file in names_in(&engine_dir.join(&event)) {
                let path = engine_dir.join(&event).join(&file);
                let case = file
                    .strip_suffix(".json")
                    .unwrap_or_else(|| panic!("{} isn't a .json file", path.display()))
                    .to_owned();
                let text = fs::read_to_string(&path).expect("the fixture can be read");
                let json = serde_json::from_str(&text)
                    .unwrap_or_else(|error| panic!("{} isn't JSON: {error}", path.display()));
                found.push(Fixture {
                    engine: engine.clone(),
                    event: event.clone(),
                    case,
                    path,
                    json,
                });
            }
        }
    }
    found
}

fn find<'a>(all: &'a [Fixture], engine: &str, event: &str, case: &str) -> &'a Value {
    &all.iter()
        .find(|f| f.engine == engine && f.event == event && f.case == case)
        .unwrap_or_else(|| panic!("missing {engine}/{event}/{case}.json"))
        .json
}

fn is_event_id(id: &str) -> bool {
    id.strip_prefix("evt_").is_some_and(|ulid| {
        ulid.len() == 26
            && ulid
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
    })
}

#[test]
fn every_fixture_is_a_full_envelope_matching_its_folders() {
    let all = fixtures();
    assert!(
        !all.is_empty(),
        "no fixtures under {}",
        events_dir().display()
    );
    for fixture in &all {
        let where_ = fixture.path.display();
        assert!(
            ENGINES.contains(&fixture.engine.as_str()),
            "{where_}: unknown engine folder"
        );
        let mut keys: Vec<&str> = fixture
            .json
            .as_object()
            .unwrap_or_else(|| panic!("{where_}: not an object"))
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ENVELOPE_FIELDS, "{where_}");
        let engine = fixture.engine.to_uppercase();
        assert_eq!(fixture.json["event"], fixture.event.as_str(), "{where_}");
        assert_eq!(fixture.json["engine"], engine.as_str(), "{where_}");
        assert_eq!(
            fixture.json["environment"]["engine"],
            engine.as_str(),
            "{where_}"
        );
        assert!(
            fixture.json["id"].as_str().is_some_and(is_event_id),
            "{where_}: id is evt_ + a lowercase ULID"
        );
        assert!(fixture.json["session"].is_string(), "{where_}");
    }
}

#[test]
fn every_required_case_exists_and_nothing_else() {
    let found: BTreeSet<(String, String, String)> = fixtures()
        .into_iter()
        .map(|f| (f.engine, f.event, f.case))
        .collect();
    let mut wanted = BTreeSet::new();
    for engine in ENGINES {
        let extra: &[(&str, &[&str])] = if engine == "gows" { GOWS_CASES } else { &[] };
        for (event, cases) in COMMON_CASES.iter().chain(extra) {
            for case in *cases {
                wanted.insert((engine.to_owned(), (*event).to_owned(), (*case).to_owned()));
            }
        }
    }
    let missing: Vec<_> = wanted.difference(&found).collect();
    let unexpected: Vec<_> = found.difference(&wanted).collect();
    assert!(missing.is_empty(), "missing fixtures: {missing:?}");
    assert!(
        unexpected.is_empty(),
        "fixtures the spec doesn't list: {unexpected:?}"
    );
}

/// Milliseconds since the epoch in 2001–2286 (13 digits).
fn is_ms(value: &Value) -> bool {
    value
        .as_i64()
        .is_some_and(|ms| (1_000_000_000_000..10_000_000_000_000).contains(&ms))
}

/// Seconds since the epoch in 2001–2286 (10 digits), integer or float.
fn is_seconds(value: &Value) -> bool {
    value
        .as_f64()
        .is_some_and(|s| (1_000_000_000.0..10_000_000_000.0).contains(&s))
}

#[test]
fn timestamps_use_the_documented_units() {
    for fixture in fixtures() {
        let where_ = fixture.path.display();
        let json = &fixture.json;
        assert!(
            is_ms(&json["timestamp"]),
            "{where_}: envelope timestamp in ms"
        );
        let payload = &json["payload"];
        match fixture.event.as_str() {
            "message.any" => {
                assert!(
                    payload["timestamp"].is_i64(),
                    "{where_}: message timestamp is an integer"
                );
                assert!(
                    is_seconds(&payload["timestamp"]),
                    "{where_}: message timestamp in s"
                );
            }
            "message.reaction" => {
                assert!(
                    is_seconds(&payload["timestamp"]),
                    "{where_}: reaction timestamp in s"
                );
            }
            "session.status" => {
                for status in payload["statuses"].as_array().expect("statuses") {
                    assert!(
                        is_ms(&status["timestamp"]),
                        "{where_}: statuses[].timestamp in ms"
                    );
                }
                let data = &payload["data"];
                if let Some(lock) = data.get("reachoutTimelock") {
                    assert!(
                        is_seconds(&lock["timeEnforcementEnds"]),
                        "{where_}: lock end in s"
                    );
                }
                if let Some(cap) = data.get("messageCapping") {
                    assert!(is_seconds(&cap["cycleStart"]), "{where_}: cycleStart in s");
                    assert!(is_seconds(&cap["cycleEnd"]), "{where_}: cycleEnd in s");
                }
                if let Some(expire) = data.pointer("/reason/Expire") {
                    // A duration in nanoseconds (#181): whole seconds, and at
                    // most a year, so a point in time (Unix ns) fails here.
                    // 0 is allowed: research documents it as "unknown".
                    const YEAR_NS: i64 = 366 * 24 * 60 * 60 * 1_000_000_000;
                    let ns = expire.as_i64().expect("Expire is an integer");
                    assert!(
                        (0..=YEAR_NS).contains(&ns) && ns % 1_000_000_000 == 0,
                        "{where_}: Expire is a duration in ns, got {ns}"
                    );
                }
            }
            _ => {}
        }
    }
}

#[test]
fn each_case_shows_what_its_name_says() {
    let all = fixtures();
    for engine in ENGINES {
        let any = |case| &find(&all, engine, "message.any", case)["payload"];
        let reply_to = &any("reply")["replyTo"]["id"];
        assert!(
            reply_to
                .as_str()
                .is_some_and(|id| !id.contains('_') && !id.contains('@')),
            "{engine}: replyTo.id is the bare id"
        );
        assert_eq!(any("image")["media"]["mimetype"], "image/jpeg", "{engine}");
        assert_eq!(
            any("voice")["media"]["mimetype"],
            "audio/ogg; codecs=opus",
            "{engine}"
        );
        assert!(any("document")["media"]["filename"].is_string(), "{engine}");
        assert_eq!(any("own-api")["fromMe"], true, "{engine}");
        assert_eq!(any("own-api")["source"], "api", "{engine}");
        assert!(
            any("group-text")["participant"]
                .as_str()
                .is_some_and(|p| p.ends_with("@lid")),
            "{engine}: group sender is an @lid"
        );
        for media_case in ["image", "voice", "document", "video"] {
            assert_eq!(any(media_case)["hasMedia"], true, "{engine}/{media_case}");
        }
        assert_eq!(any("video")["media"]["mimetype"], "video/mp4", "{engine}");
        assert!(
            any("formatted-text")["body"]
                .as_str()
                .is_some_and(|body| body.contains("*bold*")),
            "{engine}: WhatsApp formatting in the body"
        );
        let location = &any("location")["location"];
        assert!(
            location["latitude"].is_string() && location["longitude"].is_string(),
            "{engine}: received coordinates are strings"
        );
        assert!(
            any("vcard")["vCards"][0]
                .as_str()
                .is_some_and(|card| card.starts_with("BEGIN:VCARD")),
            "{engine}: vCards holds vCard text"
        );
        let no_id = &any("reply-no-id")["replyTo"];
        assert!(
            no_id.get("id").is_none() && no_id["body"].is_string(),
            "{engine}: a reply whose replyTo has no id"
        );

        let reaction = |case| &find(&all, engine, "message.reaction", case)["payload"]["reaction"];
        assert!(
            reaction("add")["text"]
                .as_str()
                .is_some_and(|t| !t.is_empty()),
            "{engine}"
        );
        assert_eq!(
            reaction("remove")["text"],
            "",
            "{engine}: removal is an empty text"
        );

        let read = &find(&all, engine, "message.ack", "read")["payload"];
        assert_eq!(
            (read["ack"].as_i64(), read["ackName"].as_str()),
            (Some(3), Some("READ"))
        );
        let group_read = &find(&all, engine, "message.ack.group", "read")["payload"];
        assert!(
            group_read["participant"].is_string(),
            "{engine}: the reader"
        );

        let text = &any("text");
        assert!(
            text["body"].as_str().is_some_and(|b| !b.is_empty()),
            "{engine}: text has a body"
        );
        assert!(
            any("group-text")["from"]
                .as_str()
                .is_some_and(|from| from.ends_with("@g.us")),
            "{engine}: a group message comes from the group"
        );
        assert_eq!(
            (group_read["ack"].as_i64(), group_read["ackName"].as_str()),
            (Some(3), Some("READ")),
            "{engine}"
        );

        let status = |case| find(&all, engine, "session.status", case);
        assert!(
            status("working-me")["me"]["id"].is_string(),
            "{engine}: me while WORKING"
        );
        assert!(status("working-timelock")["payload"]["data"]["reachoutTimelock"].is_object());
        assert!(status("working-capping")["payload"]["data"]["messageCapping"].is_object());
        let extra: &[(&str, &str)] = if engine == "gows" { GOWS_STATUSES } else { &[] };
        for (case, label) in COMMON_STATUSES.iter().chain(extra) {
            let payload = &status(case)["payload"];
            assert_eq!(payload["status"], *label, "{engine}/{case}");
            let statuses = payload["statuses"].as_array().expect("statuses");
            assert_eq!(
                statuses.last().map(|s| &s["status"]),
                Some(&Value::from(*label)),
                "{engine}/{case}: the newest entry is the current status"
            );
        }
    }
    let ban = &find(&all, "gows", "session.status", "failed-temporary-ban")["payload"]["data"];
    assert_eq!(ban["reason"]["event"], "TemporaryBan");
    let passkey = &find(&all, "gows", "session.status", "passkey-required")["payload"]["data"];
    assert!(passkey["challenge"].is_string());
    let confirm = &find(
        &all,
        "gows",
        "session.status",
        "passkey-confirmation-required",
    )["payload"]["data"];
    assert!(confirm["code"].is_string());
}

#[test]
fn the_manifest_lists_every_fixture_with_its_source() {
    let manifest = fs::read_to_string(events_dir().join("MANIFEST.md")).expect("MANIFEST.md");
    for fixture in fixtures() {
        let relative = format!("{}/{}/{}.json", fixture.engine, fixture.event, fixture.case);
        let row = manifest
            .lines()
            .find(|line| line.contains(&relative))
            .unwrap_or_else(|| panic!("MANIFEST.md has no row for {relative}"));
        assert!(row.contains("2026.10.1"), "{relative}: the WAHA version");
    }
    for row in manifest.lines().filter(|line| line.starts_with("| `")) {
        let cells: Vec<&str> = row.split('|').map(str::trim).collect();
        let file = cells[1].trim_matches('`');
        assert!(
            events_dir().join(file).is_file(),
            "MANIFEST.md lists a missing file: {file}"
        );
        assert!(cells[2].len() > "synthetic".len(), "{file}: a source");
    }
    assert!(
        manifest.contains("`_data`"),
        "MANIFEST.md says engine _data isn't recorded yet"
    );
}

/// Everything committed under `tools/fixtures/` stays under 1 MB (R9). The
/// generated folder is git-ignored and doesn't count.
#[test]
fn committed_fixtures_stay_under_one_megabyte() {
    fn total(dir: &Path) -> u64 {
        let mut sum = 0;
        for entry in fs::read_dir(dir).expect("a readable folder") {
            let entry = entry.expect("a folder entry");
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') || name == "generated" {
                continue;
            }
            let path = entry.path();
            sum += if path.is_dir() {
                total(&path)
            } else {
                entry.metadata().expect("metadata").len()
            };
        }
        sum
    }
    let bytes = total(&repo_root().join("tools/fixtures"));
    assert!(bytes < 1_048_576, "committed fixtures are {bytes} bytes");
}

/// Every file git tracks, as paths from the repo root with `/` between
/// folders.
fn tracked_files() -> Vec<String> {
    let listed = std::process::Command::new("git")
        .args(["ls-files", "-z"])
        .current_dir(repo_root())
        .output()
        .expect("git runs (CI checkouts and dev machines have it)");
    assert!(listed.status.success(), "git ls-files failed");
    String::from_utf8_lossy(&listed.stdout)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Generated 10k output belongs only in the git-ignored
/// `tools/fixtures/generated/` (R9). A stray `gen-fixtures` run with a
/// relative `--out` once wrote `./tenk` into the crate and it got committed.
#[test]
fn no_generated_output_is_tracked_by_git() {
    let generated: Vec<String> = tracked_files()
        .into_iter()
        .filter(|path| {
            path.starts_with("tools/fixtures/generated/")
                || path.ends_with("/messages.jsonl")
                || path == "messages.jsonl"
                || path.contains("/tenk/")
                || path.starts_with("tenk/")
        })
        .collect();
    assert!(
        generated.is_empty(),
        "generated output is tracked: {generated:?}"
    );
}

/// True for a file name whose stem ends in a number after a space: ` (1)`
/// or ` 2`, as copies get named when a sync conflicts or a file is saved
/// twice.
/// - ` (1)` counts before any dot, so `.env (1)` and `archive (1).tar.gz`
///   are copies.
/// - ` 2` counts only at the end of the name or before its last dot, so
///   `.env 2` and `tenk 2.rs` are copies but a macOS screenshot,
///   `Screenshot 2026-11-28 at 10.15.32.png`, is not.
fn is_numbered_copy(name: &str) -> bool {
    let digits = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    let in_parens = |stem: &str| {
        stem.strip_suffix(')')
            .and_then(|rest| rest.rsplit_once(" ("))
            .is_some_and(|(_, n)| digits(n))
    };
    let after_space = |stem: &str| stem.rsplit_once(' ').is_some_and(|(_, n)| digits(n));
    let last_stem = name.rsplit_once('.').map(|(stem, _)| stem);
    in_parens(name)
        || name.match_indices('.').any(|(i, _)| in_parens(&name[..i]))
        || after_space(name)
        || last_stem.is_some_and(after_space)
}

#[test]
fn numbered_copies_are_recognised_by_name() {
    let copies = [
        "tenk (1).rs",
        "tenk 2.rs",
        "Makefile (2)",
        "x 3",
        ".env (1)",
        ".env 2",
        "archive (1).tar.gz",
        "v1.2 (1)",
        "notes (12).md",
        "مرحبا (1).txt",
    ];
    for name in copies {
        assert!(is_numbered_copy(name), "{name} is a numbered copy");
    }
    let originals = [
        "tenk.rs",
        ".env",
        ".env.local",
        "f().rs",
        "a ().rs",
        "notes (draft).md",
        "v1.2.rs",
        "P0-11-jump.md",
        "Cargo.lock",
        "Screenshot 2026-11-28 at 10.15.32.png",
        "Screen Recording 2026-11-28 at 10.15.32.mov",
        "",
    ];
    for name in originals {
        assert!(!is_numbered_copy(name), "{name} is not a numbered copy");
    }
}

/// No numbered copy of a file is tracked. Two stale copies of this crate's
/// test files, `fixtures (1).rs` and `tenk (1).rs`, were once committed by
/// mistake; nothing compiled them, so nothing else would notice.
#[test]
fn no_numbered_copies_are_tracked_by_git() {
    let copies: Vec<String> = tracked_files()
        .into_iter()
        .filter(|path| is_numbered_copy(path.rsplit_once('/').map_or(path, |(_, name)| name)))
        .collect();
    assert!(copies.is_empty(), "numbered copies are tracked: {copies:?}");
}
