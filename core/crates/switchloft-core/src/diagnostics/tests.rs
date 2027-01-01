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
        name: name.to_owned(),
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
        name: name.to_owned(),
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

/// R5: a name keeps no URL, host, number or id, even with names on.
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
        "server-1 \"Office <url> (main)\"",
        "server-2 \"<host>\"",
        "server-3 \"lab <host> box\"",
        "server-4 \"<host>\"",
        "session-1 \"<number>\" on server-1",
        "session-2 \"<id>\" on server-1",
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
    input.servers[0].name = "the hub".to_owned();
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

/// How the report shows a server named `name` with names on, next to the
/// servers and sessions of [`input`].
fn shown(name: &str) -> String {
    let mut input = input();
    input.servers[0].name = name.to_owned();
    shown_in(&input, "server-1 ")
}

/// The name shown on the line of `input`'s report with names on that
/// starts with `label`.
fn shown_in(input: &ReportInput, label: &str) -> String {
    let with = render(input, true);
    let line = with
        .lines()
        .find(|line| line.starts_with(label))
        .unwrap_or_else(|| panic!("{label}\n{with}"));
    let name = line.strip_prefix(label).unwrap_or_default();
    let name = name.split(" on server-").next().unwrap_or_default();
    name.strip_prefix('"')
        .and_then(|name| name.strip_suffix('"'))
        .unwrap_or_else(|| panic!("{line}"))
        .to_owned()
}

/// HIGH-1 (R5): a phone number goes in any script of digits, and with any
/// separator between its groups: dashes, underscores, commas, minus signs
/// and the invisible marks of bidirectional text.
#[test]
fn numbers_go_in_any_script_and_with_any_separator() {
    for (name, expected) in [
        ("مكتب ٠٧٧٠١٢٣٤٥٦٧", "مكتب <number>"),
        ("۰۷۵۰ ۱۲۳ ۴۵۶۷", "<number>"),
        ("＋９６４ ７７０ １２３ ４５６７", "<number>"),
        ("Office 0770–123–4567", "Office <number>"),
        ("964_770_123_4567", "<number>"),
        ("0770\u{200E} 123\u{200E} 4567", "<number>"),
        ("0770\u{2066}123\u{2069}4567", "<number>"),
        ("0770 \u{2212}123,4567", "<number>"),
        ("call 0770\u{FEFF}1234567", "call <number>"),
    ] {
        assert_eq!(shown(name), expected, "{name:?}");
    }
}

/// HIGH-1 (R5): a number at the end of a long name goes before the name
/// is cut, so no part of it is left.
#[test]
fn a_number_at_the_cut_goes_whole() {
    let name = format!("{} 07701234567", "a".repeat(115));
    let shown = shown(&name);
    assert!(!shown.chars().any(char::is_numeric), "{shown}");
    assert_eq!(shown.chars().count(), 120, "{shown}");
}

/// What may stand between the digits of a phone number.
const SEPARATORS: &[&str] = &[
    "", " ", "-", ".", "/", "(", ")", "_", ",", "\u{a0}", "\u{2009}", "\u{2010}", "\u{2011}",
    "\u{2012}", "\u{2013}", "\u{2014}", "\u{2015}", "\u{2212}", "\u{200b}", "\u{200c}", "\u{200d}",
    "\u{200e}", "\u{200f}", "\u{202a}", "\u{202b}", "\u{202c}", "\u{202d}", "\u{202e}", "\u{2066}",
    "\u{2067}", "\u{2068}", "\u{2069}", "\u{feff}",
];

/// The zero of each script of digits: ASCII, Arabic-Indic, Extended
/// Arabic-Indic and full-width.
const ZEROS: [char; 4] = ['0', '\u{660}', '\u{6f0}', '\u{ff10}'];

proptest::proptest! {
    /// HIGH-1 (R5): a name with a phone number of 6 to 15 digits, in any
    /// of four scripts, with any separators, inside any text, keeps none
    /// of its digits.
    #[test]
    fn a_name_keeps_no_digit_of_a_phone_number(
        prefix in "[a-zA-Z ]{0,20}",
        plus in proptest::option::of(proptest::sample::select(vec!["+", "\u{ff0b}"])),
        digits in proptest::collection::vec(0u32..10, 6..=15),
        script in 0usize..ZEROS.len(),
        separators in proptest::collection::vec(proptest::sample::select(SEPARATORS), 15),
        suffix in "[a-zA-Z ]{0,20}",
    ) {
        let zero = u32::from(ZEROS[script]);
        let mut number = plus.unwrap_or_default().to_owned();
        for (at, digit) in digits.iter().enumerate() {
            if at > 0 {
                number.push_str(separators[at]);
            }
            number.extend(char::from_u32(zero + digit));
        }
        let name = format!("{prefix}{number}{suffix}");
        let shown = shown(&name);
        let kept = shown.chars().filter(|c| c.is_numeric()).count();
        proptest::prop_assert_eq!(kept, 0, "{:?} shows as {:?}", name, shown);
    }
}

/// MEDIUM-1 (R5): a host goes however it is written: with a dot or colon
/// after it, a path, brackets or a bar around it, an IPv6 zone or prefix
/// length, or in letters other than ASCII.
#[test]
fn hosts_go_however_they_are_written() {
    for (name, expected) in [
        ("Backup of waha.acme.io.", "Backup of <host>."),
        ("host waha.acme.io:", "host <host>:"),
        ("Prod (waha.acme.io/dashboard)", "Prod (<host>/dashboard)"),
        ("lab 10.0.0.5/waha", "lab <host>/waha"),
        ("fe80::1%en0", "<host>"),
        ("2001:db8::1/64", "<host>"),
        ("[::1]:8080", "<host>"),
        ("<waha.acme.io>", "<<host>>"),
        ("prod|waha.acme.io", "prod|<host>"),
        ("münchen-waha.de", "<host>"),
        ("واحة.مثال.شبكة", "<host>"),
    ] {
        assert_eq!(shown(name), expected, "{name:?}");
    }
}

/// MEDIUM-1 (R5): the server's own host goes in its Unicode form too, also
/// one no rule would take for a host.
#[test]
fn the_servers_own_host_goes_in_unicode_too() {
    let mut input = input();
    input.servers[0].base_url = "http://xn--bro-hoa:3000".to_owned();
    input.servers[0].name = "the büro box".to_owned();
    assert_eq!(shown_in(&input, "server-1 "), "the <host> box");
}

/// LOW-8 (R5): a known value goes only as a whole word: the host `nas`
/// takes nothing out of `jonas`.
#[test]
fn a_known_value_goes_only_as_a_whole_word() {
    let mut input = input();
    input.servers[0].base_url = "http://nas:5000".to_owned();
    input.servers[0].name = "nas backup".to_owned();
    input.sessions[0].name = "jonas".to_owned();
    input.sessions[0].key.name = "jonas".to_owned();
    assert_eq!(shown_in(&input, "server-1 "), "<host> backup");
    assert_eq!(shown_in(&input, "session-1 "), "jonas");
}

/// LOW-5 (R5): an `x-api-key=` value in a name goes.
#[test]
fn a_key_in_a_name_goes() {
    assert_eq!(shown("prod x-api-key=abc123"), "prod x-api-key=***");
}

/// LOW-5 (R5): the report shows a session by the name it was given to
/// show, which the core has already taken the keys out of, not by its key.
#[test]
fn a_session_shows_its_name_to_show() {
    let mut input = input();
    input.sessions[0].name = "sales ***".to_owned();
    assert_eq!(shown_in(&input, "session-1 "), "sales ***");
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
