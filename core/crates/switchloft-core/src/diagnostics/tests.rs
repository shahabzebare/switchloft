//! The report, from inputs made by hand (spec M5-05, R4, R5). The whole
//! core's report, from a real store, is in `app/tests/diagnostics.rs`.

use waha_types::{Engine, ServerId, SessionKey, SessionStatus, Tier};
use waha_ws::DisconnectReason;

use super::*;
use crate::caps::{Action, Capability, Reason};
use crate::servers::ServerState;

/// 2027-01-02 10:00:00 UTC.
const NOW_MS: i64 = 1_798_884_000_000;

fn env() -> ReportEnv {
    ReportEnv {
        app_version: "0.3.0".to_owned(),
        git_commit: "abc1234".to_owned(),
        frb_version: "2.13.0".to_owned(),
        flutter_version: "3.50.1".to_owned(),
        dart_version: "3.14.0".to_owned(),
        os: "macos".to_owned(),
        os_version: "Version 15.2 (Build 24C101)".to_owned(),
        cpu_arch: "arm64".to_owned(),
        ui_language: "ar".to_owned(),
        ui_direction: "rtl".to_owned(),
    }
}

fn id(n: u64) -> ServerId {
    format!("{n:026}").parse().expect("a ULID")
}

fn server(n: u64, name: &str) -> ReportServer {
    ReportServer {
        id: id(n),
        name: Some(name.to_owned()),
        base_url: format!("https://waha{n}.example.net:3000/api"),
        engine: Engine::Gows,
        version: Some("2026.10.1".parse().expect("a version")),
        tier: Tier::Plus,
        state: Some(ServerState::Connected),
        last_seen_at: Some(NOW_MS / 1000 - 60),
    }
}

fn session(server: u64, name: &str, capabilities: Vec<(Action, Capability)>) -> ReportSession {
    ReportSession {
        key: SessionKey {
            server: id(server),
            name: name.to_owned(),
        },
        name: Some(name.to_owned()),
        status: SessionStatus::Working,
        me_ids: vec![
            "491701234567@c.us".to_owned(),
            "123456789012345@lid".to_owned(),
        ],
        capabilities,
    }
}

fn error(server: u64, session: Option<&str>, at_ms: i64) -> ErrorEntry {
    ErrorEntry {
        at_ms,
        server: id(server),
        session: session.map(str::to_owned),
        source: ErrorSource::Rest,
        method: "POST",
        route: "/api/{session}/chats/{chatId}/messages/read",
        status: Some(500),
        kind: "Server",
        close_code: None,
        trace_id: Some("0af7651916cd43dd8448eb211c80319c".to_owned()),
        count: 1,
    }
}

fn input() -> ReportInput {
    ReportInput {
        env: env(),
        at_ms: NOW_MS,
        servers: vec![server(1, "Office"), server(2, "Home")],
        sessions: vec![
            session(1, "sales", Vec::new()),
            session(1, "support", Vec::new()),
            session(2, "default", Vec::new()),
        ],
        errors: vec![
            error(2, Some("default"), NOW_MS - 2_000),
            error(1, Some("support"), NOW_MS - 1_000),
        ],
    }
}

/// R1: versions and environment, as given, and what this build doesn't
/// have yet said as such.
#[test]
fn the_report_has_the_versions_and_the_environment() {
    let report = render(&input(), false);
    for line in [
        "Switchloft diagnostics report",
        "Generated: 2027-01-02 10:00:00 UTC",
        "App: 0.3.0",
        "Git commit: abc1234",
        "Update channel: none (this build has no updater)",
        "Package: development build (not packaged)",
        "Flutter: 3.50.1",
        "Dart: 3.14.0",
        &format!("Rust core: {}", crate::VERSION),
        "flutter_rust_bridge: 2.13.0",
        &format!("Database schema: {}", switchloft_store::SCHEMA_VERSION),
        "OS: macos Version 15.2 (Build 24C101)",
        "CPU architecture: arm64",
        "UI language: ar",
        "UI direction: rtl",
    ] {
        assert!(report.lines().any(|l| l.trim() == line), "{line}\n{report}");
    }
}

/// R2, R5: servers and sessions by number, in order, with no name.
#[test]
fn servers_and_sessions_are_numbered_in_order_without_names() {
    let report = render(&input(), false);
    let listed: Vec<&str> = report
        .lines()
        .filter(|line| line.starts_with("server-") || line.starts_with("session-"))
        .collect();
    assert_eq!(
        listed,
        [
            "server-1",
            "server-2",
            "session-1 on server-1",
            "session-2 on server-1",
            "session-3 on server-2",
        ]
    );
    for name in ["Office", "Home", "sales", "support", "default"] {
        assert!(!report.contains(name), "{name}\n{report}");
    }
    for line in [
        "Engine: GOWS",
        "WAHA version: 2026.10.1",
        "Tier: PLUS",
        "Connection: connected",
        "Last seen: 2027-01-02 09:59:00 UTC",
        "Status: WORKING",
    ] {
        assert!(report.lines().any(|l| l.trim() == line), "{line}\n{report}");
    }
}

/// R5: with names on, each name follows its server or session where it is
/// listed, and nothing else changes.
#[test]
fn names_on_adds_the_names_and_nothing_else() {
    let input = input();
    let without = render(&input, false);
    let with = render(&input, true);
    assert_ne!(with, without);
    for line in [
        "server-1 \"Office\"",
        "server-2 \"Home\"",
        "session-1 \"sales\" on server-1",
        "session-2 \"support\" on server-1",
        "session-3 \"default\" on server-2",
    ] {
        assert!(with.lines().any(|l| l == line), "{line}\n{with}");
    }
    let mut stripped = with.clone();
    for name in ["Office", "Home", "sales", "support", "default"] {
        stripped = stripped.replace(&format!(" \"{name}\""), "");
    }
    assert_eq!(stripped, without);
}

/// R5: a name keeps no URL, host, number or id, even with names on: a
/// known value goes, and a name with anything else than letters, spaces,
/// `-`, `_` and two digits is hidden whole.
#[test]
fn a_name_loses_urls_hosts_numbers_and_ids() {
    let mut input = input();
    input.servers = vec![
        server(1, "Office https://waha1.example.net:3000/api (main)"),
        server(2, "waha2.example.net:3000"),
        server(3, "lab 192.168.1.20 box"),
        server(4, "intranet"),
    ];
    input.servers[3].base_url = "http://intranet:3000".to_owned();
    input.sessions = vec![
        session(1, "+49 170 1234567", Vec::new()),
        session(1, "alice@example.com", Vec::new()),
        session(2, "491701234567", Vec::new()),
        session(3, "team 7", Vec::new()),
    ];
    let with = render(&input, true);
    for secret in [
        "https://",
        "example.net",
        "waha1",
        "waha2",
        "3000",
        "192.168",
        "intranet",
        "1234567",
        "491701234567",
        "alice",
        "example.com",
    ] {
        assert!(!with.contains(secret), "{secret}\n{with}");
    }
    for line in [
        "server-1 \"(name hidden)\"",
        "server-2 \"<host>\"",
        "server-3 \"(name hidden)\"",
        "server-4 \"<host>\"",
        "session-1 \"(name hidden)\" on server-1",
        "session-2 \"(name hidden)\" on server-1",
        "session-3 \"<number>\" on server-2",
        "session-4 \"team 7\" on server-3",
    ] {
        assert!(with.lines().any(|l| l == line), "{line}\n{with}");
    }
}

/// R2: every action with its answer: yes, no with the reason, or unknown.
#[test]
fn every_action_has_its_answer() {
    let mut input = input();
    input.sessions = vec![session(
        1,
        "sales",
        vec![
            (Action::ChatsApi, Capability::Yes),
            (
                Action::Merge,
                Capability::No(Reason::VersionTooOld {
                    min: "2026.3.1".parse().expect("a version"),
                }),
            ),
            (
                Action::PinMessage,
                Capability::No(Reason::EngineUnsupported),
            ),
            (Action::ArchiveChat, Capability::No(Reason::TierLimit)),
            (Action::DeleteChat, Capability::No(Reason::SessionConfig)),
            (Action::Forward, Capability::No(Reason::LearnedUnsupported)),
            (Action::DeleteSession, Capability::No(Reason::KeyScope)),
            (Action::StarMessage, Capability::Unknown),
        ],
    )];
    let report = render(&input, false);
    for line in [
        "chats_api: yes",
        "merge: no (needs WAHA 2026.3.1)",
        "pin_message: no (the engine doesn't have it)",
        "archive_chat: no (the tier doesn't have it)",
        "delete_chat: no (the session's config turns it off)",
        "forward: no (the server said it doesn't have it)",
        "delete_session: no (the API key may not do it)",
        "star_message: unknown",
    ] {
        assert!(report.lines().any(|l| l.trim() == line), "{line}\n{report}");
    }
}

/// R3: the errors, newest first, with the time, server, session, method,
/// template, status, kind and trace id.
#[test]
fn errors_are_listed_newest_first() {
    let mut input = input();
    input.errors.push(ErrorEntry {
        at_ms: NOW_MS,
        server: id(1),
        session: None,
        source: ErrorSource::WebSocket,
        method: "GET",
        route: "/ws",
        status: None,
        kind: "Closed",
        close_code: Some(1011),
        trace_id: None,
        count: 1,
    });
    let report = render(&input, false);
    let errors: Vec<&str> = report
        .lines()
        .skip_while(|line| !line.starts_with("== Recent errors"))
        .skip(1)
        .take_while(|line| !line.is_empty())
        .collect();
    assert_eq!(
        errors,
        [
            "2027-01-02 10:00:00 UTC server-1 WebSocket GET /ws Closed close 1011",
            "2027-01-02 09:59:59 UTC server-1 session-2 REST POST \
             /api/{session}/chats/{chatId}/messages/read 500 Server \
             trace 0af7651916cd43dd8448eb211c80319c",
            "2027-01-02 09:59:58 UTC server-2 session-3 REST POST \
             /api/{session}/chats/{chatId}/messages/read 500 Server \
             trace 0af7651916cd43dd8448eb211c80319c",
        ]
    );
    assert!(
        report.contains("== Recent errors (3, newest first) =="),
        "{report}"
    );
}

/// R3, R5: an error of a server or session that is gone gets the next
/// number, and never its name.
#[test]
fn an_error_of_a_server_or_session_that_is_gone_gets_the_next_number() {
    let mut input = input();
    input.errors = vec![
        error(9, Some("old-one"), NOW_MS),
        error(1, Some("gone"), NOW_MS),
    ];
    for include_names in [false, true] {
        let report = render(&input, include_names);
        assert!(report.contains(" server-3 session-4 REST "), "{report}");
        assert!(report.contains(" server-1 session-5 REST "), "{report}");
        assert!(
            !report.contains("old-one") && !report.contains("gone"),
            "{report}"
        );
    }
}

/// R2: each connection state, with no text from the server or the OS.
#[test]
fn connection_states_say_no_more_than_their_kind() {
    let states = [
        (None, "not started"),
        (Some(ServerState::Connecting), "connecting"),
        (
            Some(ServerState::Reconnecting {
                attempt: 3,
                reason: DisconnectReason::Network {
                    message: "dns error: failed to lookup waha1.example.net".to_owned(),
                },
            }),
            "reconnecting (attempt 3, Network)",
        ),
        (
            Some(ServerState::Reconnecting {
                attempt: 1,
                reason: DisconnectReason::Closed {
                    code: 1011,
                    reason: "session 491701234567 failed".to_owned(),
                },
            }),
            "reconnecting (attempt 1, Closed 1011)",
        ),
        (
            Some(ServerState::Reconnecting {
                attempt: 2,
                reason: DisconnectReason::HandshakeRejected { status: 502 },
            }),
            "reconnecting (attempt 2, Rejected 502)",
        ),
        (Some(ServerState::AuthFailed), "the key was refused"),
        (Some(ServerState::KeyMissing), "no key in the keychain"),
        (Some(ServerState::Unusable), "unusable"),
    ];
    for (state, shown) in states {
        let mut input = input();
        input.servers.truncate(1);
        input.servers[0].state = state;
        let report = render(&input, false);
        let line = format!("Connection: {shown}");
        assert!(report.lines().any(|l| l.trim() == line), "{line}\n{report}");
        assert!(!report.contains("example.net") && !report.contains("491701234567"));
    }
}

/// R5: text from the UI's side can't add lines, and an unknown status
/// from WAHA shows only when it looks like one.
#[test]
fn free_text_stays_on_its_line() {
    let mut input = input();
    input.env.os_version = "15.2\nserver-9 \"fake\"".to_owned();
    input.sessions[0].status = SessionStatus::Unknown("NEW_STATUS".to_owned());
    input.sessions[1].status = SessionStatus::Unknown("call 491701234567 now".to_owned());
    let report = render(&input, false);
    assert!(
        !report.lines().any(|l| l.starts_with("server-9")),
        "{report}"
    );
    assert!(
        report.lines().any(|l| l.trim() == "Status: NEW_STATUS"),
        "{report}"
    );
    assert!(
        report.lines().any(|l| l.trim() == "Status: unknown"),
        "{report}"
    );
    assert!(!report.contains("491701234567"), "{report}");
}

/// R5: a known value too short to be a host or a phone number doesn't take
/// letters or digits out of every name.
#[test]
fn a_short_known_value_leaves_names_alone() {
    let mut input = input();
    input.servers.truncate(1);
    input.servers[0].base_url = "http://h:3000".to_owned();
    input.servers[0].name = Some("the hub".to_owned());
    input.sessions = vec![session(1, "team 1", Vec::new())];
    input.sessions[0].me_ids = vec!["1@c.us".to_owned()];
    let with = render(&input, true);
    assert!(with.lines().any(|l| l == "server-1 \"the hub\""), "{with}");
    assert!(
        with.lines()
            .any(|l| l == "session-1 \"team 1\" on server-1"),
        "{with}"
    );
}

// ---- Review: the name cleaner (names on) -----------------------------------

/// The name shown on the line of `input`'s report with names on that
/// starts with `label`: `server-N ` or `session-N `.
fn shown_in(input: &ReportInput, label: &str) -> String {
    let with = render(input, true);
    let line = with
        .lines()
        .find(|line| line.starts_with(label))
        .unwrap_or_else(|| panic!("{label}\n{with}"));
    let quoted = line.strip_prefix(label).unwrap_or_default();
    let quoted = if label.starts_with("session-") {
        quoted
            .rsplit_once(" on server-")
            .map_or(quoted, |(name, _)| name)
    } else {
        quoted
    };
    quoted
        .strip_prefix('"')
        .and_then(|name| name.strip_suffix('"'))
        .unwrap_or_else(|| panic!("{line}"))
        .to_owned()
}

/// What a name shows as when it can't show.
const HIDDEN: &str = "(name hidden)";

/// Round 3 (R5; HIGH-A, MEDIUM-B, MEDIUM-C, LOW-D): a name with a number,
/// an address or another symbol is hidden whole, however it is written:
/// digits of other scripts or keycaps, separators no list knows, invisible
/// marks, hosts glued to a word, other full stops or full-width letters, a
/// URL with a path. The configured host goes in any of its forms.
#[test]
fn names_with_numbers_addresses_or_symbols_are_hidden() {
    let mut input = input();
    input.servers[1].base_url = "https://waha.acme.io".to_owned();
    for (name, expected) in [
        // Digits, in any script and with any separator.
        ("0770\u{61c}123\u{61c}4567", HIDDEN),
        // The combining Devanagari digits (U+A8E0-A8E9) are marks, not
        // numbers, and Saurashtra letters share their block: three on a
        // letter would spell any number.
        (
            "\u{a882}\u{a8e1}\u{a8e2}\u{a8e3}\u{a882}\u{a8e4}\u{a8e5}\u{a8e6}\
             \u{a882}\u{a8e7}\u{a8e8}\u{a8e9}\u{a882}\u{a8e0}",
            HIDDEN,
        ),
        ("\u{a8fe}\u{a8e1}\u{a8e2}\u{a8e3}", HIDDEN),
        // The combining Grantha digits (U+11366-1136C) on Grantha letters.
        ("\u{11305}\u{11366}\u{11367}\u{11368}", HIDDEN),
        (
            "\u{11305}\u{11366}7\u{11305}\u{1136b}\u{11366}\u{11367}\u{11305}\u{11368}\
             \u{11369}\u{1136a}\u{11305}\u{1136b}\u{1136c}\u{11367}",
            HIDDEN,
        ),
        // Plain and combining digits count together.
        ("Server 1 \u{a882}\u{a8e1}\u{a8e2}", HIDDEN),
        ("0770\u{2060}1234567", HIDDEN),
        ("0770\u{ad}123\u{ad}4567", HIDDEN),
        ("0770•123•4567", HIDDEN),
        ("0770|123|4567", HIDDEN),
        ("0770·123·4567", HIDDEN),
        ("0770~123~4567", HIDDEN),
        (
            "0\u{fe0f}\u{20e3}7\u{fe0f}\u{20e3}7\u{fe0f}\u{20e3}0\u{fe0f}\u{20e3}1\u{fe0f}\u{20e3}",
            HIDDEN,
        ),
        ("مكتب ٠٧٧٠١٢٣٤٥٦٧", HIDDEN),
        ("۰۷۵۰ ۱۲۳ ۴۵۶۷", HIDDEN),
        ("＋９６４ ７７０ １２３ ４５６７", HIDDEN),
        ("Office 0770–123–4567", HIDDEN),
        ("964_770_123_4567", HIDDEN),
        ("sales-2026", HIDDEN),
        // Hosts, with invisible marks, glued to a word, or in other forms.
        ("backup waha\u{200b}.acme.io", "backup <host>"),
        ("acme\u{200e}.io", HIDDEN),
        ("Prod:waha.acme.io", HIDDEN),
        ("IP:10.0.0.5", HIDDEN),
        ("Prod%20waha.acme.io", HIDDEN),
        ("[EU]waha.acme.io", HIDDEN),
        ("eu::waha.acme.io", HIDDEN),
        ("waha。acme。io", "<host>"),
        ("ｗａｈａ．ａｃｍｅ．ｉｏ", "<host>"),
        ("WAHA.ACME.IO", "<host>"),
        ("Backup of waha.acme.io.", HIDDEN),
        ("lab 10.0.0.5/waha", HIDDEN),
        ("fe80::1%en0", HIDDEN),
        ("münchen-waha.de", HIDDEN),
        // URLs with a path or a query, and keys.
        ("Office https://waha.acme.io/dashboard?key=1", HIDDEN),
        ("waha.acme.io/x", HIDDEN),
        ("prod x-api-key=abc123", HIDDEN),
        ("Sales 🚀", HIDDEN),
        // Round 5, L-A: combining marks that no script writes with the
        // letter before them, on a digit, or too many on one letter.
        (
            "Office a\u{a8e4}\u{a8e9}\u{a8e1}\u{a8e7}\u{a8e0}\u{a8e1}\u{a8e2}\u{a8e3}\u{a8e4}\u{a8e5}\u{a8e6}\u{a8e7}",
            HIDDEN,
        ),
        ("a\u{20e3}", HIDDEN),
        ("1\u{20e3}", HIDDEN),
        ("o\u{338}k", HIDDEN),
        (
            "x\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}\u{301}",
            HIDDEN,
        ),
        ("\u{915}\u{94d}\u{94d}\u{94d}\u{94d}", HIDDEN),
    ] {
        input.servers[0].name = Some(name.to_owned());
        assert_eq!(shown_in(&input, "server-1 "), expected, "{name:?}");
    }
}

/// Round 3 (R5; LOW-G): plain names show as they are: letters of any
/// script, spaces, `-`, `_` and up to two digits. A known host in one goes
/// as a whole word, which only letters and digits bound.
#[test]
fn plain_names_show() {
    let mut input = input();
    input.servers[1].base_url = "http://nas:5000".to_owned();
    for (name, expected) in [
        ("Office", "Office"),
        ("sales", "sales"),
        ("فريق العمل", "فريق العمل"),
        // Vocalized Arabic script and Hebrew (harakat and points are
        // letters to Unicode), as Arabic is a launch language.
        // مُحَمَّد: the marks in NFKC order (fatha, ccc 30, before shadda, 33).
        (
            "\u{645}\u{64f}\u{62d}\u{64e}\u{645}\u{64e}\u{651}\u{62f}",
            "\u{645}\u{64f}\u{62d}\u{64e}\u{645}\u{64e}\u{651}\u{62f}",
        ),
        // The same as typed, shadda before fatha: it shows in NFKC order.
        (
            "\u{645}\u{64f}\u{62d}\u{64e}\u{645}\u{651}\u{64e}\u{62f}",
            "\u{645}\u{64f}\u{62d}\u{64e}\u{645}\u{64e}\u{651}\u{62f}",
        ),
        // گُل, and שָׁלוֹם (qamats, ccc 18, before the shin dot, 24).
        ("\u{6af}\u{64f}\u{644}", "\u{6af}\u{64f}\u{644}"),
        (
            "\u{5e9}\u{5b8}\u{5c1}\u{5dc}\u{5d5}\u{5b9}\u{5dd}",
            "\u{5e9}\u{5b8}\u{5c1}\u{5dc}\u{5d5}\u{5b9}\u{5dd}",
        ),
        // Two combining digits are two digits, as in "Server 10".
        ("\u{a882}\u{a8e1}\u{a8e2}", "\u{a882}\u{a8e1}\u{a8e2}"),
        ("default", "default"),
        ("Server 10", "Server 10"),
        ("Équipe Nord", "Équipe Nord"),
        ("team_a-b", "team_a-b"),
        // Round 4, L-3: combining marks that aren't letters themselves,
        // on a letter: Thai tone marks, the Devanagari virama and nukta.
        ("ฝ่ายขาย", "ฝ่ายขาย"),
        (
            "\u{926}\u{915}\u{94d}\u{937}\u{93f}\u{923} \u{91f}\u{940}\u{92e}",
            "\u{926}\u{915}\u{94d}\u{937}\u{93f}\u{923} \u{91f}\u{940}\u{92e}",
        ),
        (
            "\u{91c}\u{93c}\u{948}\u{926}",
            "\u{91c}\u{93c}\u{948}\u{926}",
        ),
        // Round 5, L-A: up to three marks of the letter's own block.
        (
            "\u{915}\u{94d}\u{94d}\u{94d}",
            "\u{915}\u{94d}\u{94d}\u{94d}",
        ),
        ("ที่", "ที่"),
        ("nas_backup", "<host>_backup"),
        ("NAS-box-2", "<host>-box-2"),
        ("jonas", "jonas"),
    ] {
        input.servers[0].name = Some(name.to_owned());
        assert_eq!(shown_in(&input, "server-1 "), expected, "{name:?}");
    }
    input.servers[0].name = Some("a".repeat(130));
    assert_eq!(shown_in(&input, "server-1 "), "a".repeat(120));
}

/// The zero of each script of digits: ASCII, Arabic-Indic, Extended
/// Arabic-Indic, full-width, Devanagari, Bengali and mathematical bold.
const ZEROS: [char; 7] = [
    '0',
    '\u{660}',
    '\u{6f0}',
    '\u{ff10}',
    '\u{966}',
    '\u{9e6}',
    '\u{1d7ce}',
];

/// Any character that isn't a letter or a digit: any character, with a
/// letter or digit as `·` (a filter would reject too many).
fn not_alphanumeric() -> impl proptest::strategy::Strategy<Value = char> {
    use proptest::strategy::Strategy;
    proptest::prelude::any::<char>().prop_map(|c| if c.is_alphanumeric() { '\u{b7}' } else { c })
}

proptest::proptest! {
    /// Round 3 (R5), an oracle that knows nothing of the cleaner: a name
    /// with 6 to 15 digits in a row, in any of seven scripts, with up to
    /// three of any characters that aren't letters or digits between them,
    /// inside any text, never shows 3 digits or more.
    #[test]
    fn a_name_with_a_long_number_shows_fewer_than_three_digits(
        prefix in "(?s).{0,20}",
        digits in proptest::collection::vec(0u32..10, 6..=15),
        script in 0usize..ZEROS.len(),
        between in proptest::collection::vec(
            proptest::collection::vec(not_alphanumeric(), 0..=3),
            15,
        ),
        suffix in "(?s).{0,20}",
    ) {
        let zero = u32::from(ZEROS[script]);
        let mut name = prefix.clone();
        for (at, digit) in digits.iter().enumerate() {
            if at > 0 {
                name.extend(&between[at]);
            }
            name.extend(char::from_u32(zero + digit));
        }
        name.push_str(&suffix);
        let mut input = input();
        input.servers[0].name = Some(name.clone());
        let shown = shown_in(&input, "server-1 ");
        let digits = shown.chars().filter(|c| c.is_numeric()).count();
        proptest::prop_assert!(digits < 3, "{:?} shows as {:?}", name, shown);
    }

    /// Round 3 (R5): a configured host, with or without dots, in any mix of
    /// letter cases, in full width or not, with ZWSP or LRM anywhere in it,
    /// inside any text, never shows.
    #[test]
    fn a_configured_host_never_shows(
        which in 0usize..2,
        upper in proptest::collection::vec(proptest::prelude::any::<bool>(), 12),
        wide in proptest::prelude::any::<bool>(),
        marks in proptest::collection::vec(
            proptest::option::of(proptest::sample::select(vec!['\u{200b}', '\u{200e}'])),
            12,
        ),
        prefix in "(?s).{0,12}",
        suffix in "(?s).{0,12}",
    ) {
        use unicode_normalization::UnicodeNormalization;

        let host = ["waha.acme.io", "intranet"][which];
        let mut written = String::new();
        for (at, c) in host.chars().enumerate() {
            let c = if upper[at] { c.to_ascii_uppercase() } else { c };
            // U+FF01 to U+FF5E are ASCII's full-width forms.
            let c = if wide { char::from_u32(u32::from(c) + 0xfee0).unwrap_or(c) } else { c };
            written.push(c);
            written.extend(marks[at]);
        }
        let name = format!("{prefix} {written} {suffix}");
        let mut input = input();
        input.servers[0].base_url = "https://waha.acme.io".to_owned();
        input.servers[1].base_url = "http://intranet:3000".to_owned();
        input.servers[0].name = Some(name.clone());
        let shown = shown_in(&input, "server-1 ");
        let seen = shown.nfkc().collect::<String>().to_lowercase();
        proptest::prop_assert!(!seen.contains(host), "{:?} shows as {:?}", name, shown);
    }
}

/// MEDIUM-1 (R5): the server's own host goes in its Unicode form too, also
/// one no rule would take for a host.
#[test]
fn the_servers_own_host_goes_in_unicode_too() {
    let mut input = input();
    input.servers[0].base_url = "http://xn--bro-hoa:3000".to_owned();
    input.servers[0].name = Some("the büro box".to_owned());
    assert_eq!(shown_in(&input, "server-1 "), "the <host> box");
}

/// LOW-8 (R5): a known value goes only as a whole word: the host `nas`
/// takes nothing out of `jonas`.
#[test]
fn a_known_value_goes_only_as_a_whole_word() {
    let mut input = input();
    input.servers[0].base_url = "http://nas:5000".to_owned();
    input.servers[0].name = Some("nas backup".to_owned());
    input.sessions[0].name = Some("jonas".to_owned());
    input.sessions[0].key.name = "jonas".to_owned();
    assert_eq!(shown_in(&input, "server-1 "), "<host> backup");
    assert_eq!(shown_in(&input, "session-1 "), "jonas");
}

/// LOW-5 (R5): the report shows a session by the name it was given to
/// show, which the core has already taken the keys out of, not by its key.
#[test]
fn a_session_shows_its_name_to_show() {
    let mut input = input();
    input.sessions[0].name = Some("sales team".to_owned());
    assert_eq!(shown_in(&input, "session-1 "), "sales team");
}

/// LOW-4 (R5): what the UI's side says keeps only plain characters, and
/// loses an `x-api-key=` value.
#[test]
fn the_uis_facts_keep_only_plain_characters() {
    let mut input = input();
    input.env.os_version = "15.2 x-api-key=SECRET ٠٧٧٠ café\u{202e} PREEMPT_DYNAMIC".to_owned();
    let report = render(&input, false);
    assert!(
        report
            .lines()
            .any(|line| line == "OS: macos 15.2 x-api-key???? ???? caf?? PREEMPT_DYNAMIC"),
        "{report}"
    );
}

/// LOW-4 (R5): an unknown status that starts with a digit isn't a status
/// name: a phone number would show.
#[test]
fn an_unknown_status_must_start_with_a_letter() {
    let mut input = input();
    input.sessions[0].status = SessionStatus::Unknown("9647701234567".to_owned());
    let report = render(&input, false);
    assert!(!report.contains("9647701234567"), "{report}");
    assert!(
        report.lines().any(|l| l.trim() == "Status: unknown"),
        "{report}"
    );
}

/// LOW-3 (R3): an error that came many times in a row says how many.
#[test]
fn an_error_that_came_many_times_says_how_many() {
    let mut input = input();
    input.errors = vec![ErrorEntry {
        at_ms: NOW_MS,
        server: id(1),
        session: None,
        source: ErrorSource::WebSocket,
        method: "GET",
        route: "/ws",
        status: None,
        kind: "Network",
        close_code: None,
        trace_id: None,
        count: 37,
    }];
    let report = render(&input, false);
    let line =
        "2027-01-02 10:00:00 UTC server-1 WebSocket GET /ws Network (37 times, the last shown)";
    assert!(report.lines().any(|l| l == line), "{report}");
}

/// LOW-6 (R5): `Debug` of what the report is made of never prints a
/// server's URL or an account's ids, in case it reaches a log.
#[test]
fn debug_hides_urls_and_account_ids() {
    let input = input();
    let printed = format!("{input:?}");
    for hidden in ["example.net", "491701234567", "123456789012345"] {
        assert!(!printed.contains(hidden), "{hidden} in {printed}");
    }
    assert!(printed.contains("base_url: ***"), "{printed}");
    assert!(printed.contains("me_ids: 2"), "{printed}");
}
