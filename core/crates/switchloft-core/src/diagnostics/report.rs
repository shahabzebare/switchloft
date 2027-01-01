//! The diagnostics report (spec M5-05, R4, R5): plain text, in English, safe
//! to paste into a public bug report.

use std::collections::HashMap;
use std::fmt;

use waha_api::Url;
use waha_types::redact::{REDACTED, scrub};
use waha_types::{Engine, ServerId, SessionKey, SessionStatus, Tier, WahaVersion};
use waha_ws::DisconnectReason;

use super::{ErrorEntry, ErrorSource};
use crate::caps::{Action, Capability, Reason};
use crate::servers::{KeyProblem, ServerState};

/// What the report says about the build and this computer that the core
/// doesn't know itself: the bridge and the UI fill it in (R1).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportEnv {
    /// The app's version.
    pub app_version: String,
    /// The git commit the app was built from, or `unknown`.
    pub git_commit: String,
    /// flutter_rust_bridge's version.
    pub frb_version: String,
    /// Flutter's version.
    pub flutter_version: String,
    /// Dart's version.
    pub dart_version: String,
    /// The OS's name, such as `macos`.
    pub os: String,
    /// The OS's version, as the OS gives it.
    pub os_version: String,
    /// The CPU architecture, such as `arm64`.
    pub cpu_arch: String,
    /// The UI's language, such as `en` or `ar`.
    pub ui_language: String,
    /// The UI's direction: `ltr` or `rtl`.
    pub ui_direction: String,
}

/// One server, as the report needs it.
///
/// `Debug` prints its URL as `***`.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReportServer {
    /// The local id. Never printed.
    pub id: ServerId,
    /// The name the user gave it, printed only with names on, and then
    /// without anything that looks like a URL, host, number or id.
    pub name: String,
    /// Its URL. Never printed: only taken out of the names.
    pub base_url: String,
    /// The engine.
    pub engine: Engine,
    /// The WAHA version, once known.
    pub version: Option<WahaVersion>,
    /// The tier.
    pub tier: Tier,
    /// Its connection. `None` when nothing tried to connect it in this run.
    pub state: Option<ServerState>,
    /// When it was last reached, in Unix seconds.
    pub last_seen_at: Option<i64>,
}

/// One session, as the report needs it.
///
/// `Debug` prints how many account ids it has, not the ids.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ReportSession {
    /// The server and the session's name, which errors name it by. Never
    /// printed: see [`ReportSession::name`].
    pub key: SessionKey,
    /// The session's name as the report may show it with names on, like a
    /// server's: without any key the app holds.
    pub name: String,
    /// The last status WAHA reported.
    pub status: SessionStatus,
    /// The account's ids (`@c.us`, `@lid`, the JID). Never printed: only
    /// taken out of the names.
    pub me_ids: Vec<String>,
    /// What `can()` answers for every action, in [`Action::ALL`] order.
    pub capabilities: Vec<(Action, Capability)>,
}

/// Everything one report is made of, read at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReportInput {
    /// The build and this computer.
    pub env: ReportEnv,
    /// When it was read, in Unix milliseconds.
    pub at_ms: i64,
    /// Every server, oldest first.
    pub servers: Vec<ReportServer>,
    /// Every stored session, by server, then by name.
    pub sessions: Vec<ReportSession>,
    /// The recent errors, oldest first.
    pub errors: Vec<ErrorEntry>,
}

impl fmt::Debug for ReportServer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReportServer")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("base_url", &format_args!("{REDACTED}"))
            .field("engine", &self.engine)
            .field("version", &self.version)
            .field("tier", &self.tier)
            .field("state", &self.state)
            .field("last_seen_at", &self.last_seen_at)
            .finish()
    }
}

impl fmt::Debug for ReportSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ReportSession")
            .field("key", &self.key)
            .field("name", &self.name)
            .field("status", &self.status)
            .field("me_ids", &self.me_ids.len())
            .field("capabilities", &self.capabilities)
            .finish()
    }
}

/// The report. Servers and sessions are `server-1`, `session-1` and so on,
/// in the order of `input`; with `include_names`, each one's name follows
/// where it is listed, and that is the only difference.
pub(crate) fn render(input: &ReportInput, include_names: bool) -> String {
    let labels = Labels::of(input);
    let known = Known::of(input);
    let mut out = String::new();
    out.push_str("Switchloft diagnostics report\n");
    push_line(&mut out, "Generated", &utc(input.at_ms));

    let env = &input.env;
    section(&mut out, "Versions");
    push_line(&mut out, "App", &plain(&env.app_version));
    push_line(&mut out, "Git commit", &plain(&env.git_commit));
    // #60 and #58 bring these; until then there is nothing to say.
    push_line(
        &mut out,
        "Update channel",
        "none (this build has no updater)",
    );
    push_line(&mut out, "Package", "development build (not packaged)");
    push_line(&mut out, "Flutter", &plain(&env.flutter_version));
    push_line(&mut out, "Dart", &plain(&env.dart_version));
    push_line(&mut out, "Rust core", crate::VERSION);
    push_line(&mut out, "flutter_rust_bridge", &plain(&env.frb_version));
    let schema = switchloft_store::SCHEMA_VERSION.to_string();
    push_line(&mut out, "Database schema", &schema);

    section(&mut out, "Environment");
    let os = format!("{} {}", plain(&env.os), plain(&env.os_version));
    push_line(&mut out, "OS", &os);
    push_line(&mut out, "CPU architecture", &plain(&env.cpu_arch));
    push_line(&mut out, "UI language", &plain(&env.ui_language));
    push_line(&mut out, "UI direction", &plain(&env.ui_direction));

    section(&mut out, &format!("Servers ({})", input.servers.len()));
    if input.servers.is_empty() {
        out.push_str("(none)\n");
    }
    for server in &input.servers {
        out.push_str(&labels.server(server.id));
        if include_names {
            push_name(&mut out, &known.shown(&server.name));
        }
        out.push('\n');
        push_field(&mut out, "Engine", engine(server.engine));
        let version = server.version.as_ref().map_or_else(
            || "unknown".to_owned(),
            |version| version.as_str().to_owned(),
        );
        push_field(&mut out, "WAHA version", &version);
        push_field(&mut out, "Tier", tier(server.tier));
        push_field(&mut out, "Connection", &connection(server.state.as_ref()));
        let seen = server
            .last_seen_at
            .map_or_else(|| "never".to_owned(), |secs| utc(secs.saturating_mul(1000)));
        push_field(&mut out, "Last seen", &seen);
    }

    section(&mut out, &format!("Sessions ({})", input.sessions.len()));
    if input.sessions.is_empty() {
        out.push_str("(none)\n");
    }
    for session in &input.sessions {
        out.push_str(&labels.session(&session.key.server, &session.key.name));
        if include_names {
            push_name(&mut out, &known.shown(&session.name));
        }
        out.push_str(" on ");
        out.push_str(&labels.server(session.key.server));
        out.push('\n');
        push_field(&mut out, "Status", &status(&session.status));
        out.push_str("  Capabilities:");
        if session.capabilities.is_empty() {
            out.push_str(" (unknown)");
        }
        out.push('\n');
        for (action, answer) in &session.capabilities {
            out.push_str("    ");
            out.push_str(action.as_str());
            out.push_str(": ");
            out.push_str(&capability(answer));
            out.push('\n');
        }
    }

    section(
        &mut out,
        &format!("Recent errors ({}, newest first)", input.errors.len()),
    );
    if input.errors.is_empty() {
        out.push_str("(none)\n");
    }
    for error in input.errors.iter().rev() {
        out.push_str(&error_line(error, &labels));
        out.push('\n');
    }
    out
}

/// `server-N` and `session-N` for every server and session in one report:
/// the listed ones in their order, then the ones only errors name, in the
/// order of the errors.
struct Labels {
    servers: HashMap<ServerId, usize>,
    sessions: HashMap<(ServerId, String), usize>,
}

impl Labels {
    fn of(input: &ReportInput) -> Self {
        let mut labels = Self {
            servers: HashMap::new(),
            sessions: HashMap::new(),
        };
        for server in &input.servers {
            labels.add_server(server.id);
        }
        for session in &input.sessions {
            labels.add_server(session.key.server);
            labels.add_session(session.key.server, &session.key.name);
        }
        for error in &input.errors {
            labels.add_server(error.server);
            if let Some(name) = &error.session {
                labels.add_session(error.server, name);
            }
        }
        labels
    }

    fn add_server(&mut self, id: ServerId) {
        let next = self.servers.len() + 1;
        self.servers.entry(id).or_insert(next);
    }

    fn add_session(&mut self, server: ServerId, name: &str) {
        let next = self.sessions.len() + 1;
        self.sessions
            .entry((server, name.to_owned()))
            .or_insert(next);
    }

    fn server(&self, id: ServerId) -> String {
        // Every server of the input was added.
        let n = self.servers.get(&id).copied().unwrap_or_default();
        format!("server-{n}")
    }

    fn session(&self, server: &ServerId, name: &str) -> String {
        // Every session of the input was added.
        let n = self
            .sessions
            .get(&(*server, name.to_owned()))
            .copied()
            .unwrap_or_default();
        format!("session-{n}")
    }
}

/// What the report must never show, as the input knows it: each server's
/// URL and host, the host in Unicode too, and each account's ids. Names
/// lose them, and then whatever looks like a URL, host, id or phone number
/// (R5).
struct Known {
    /// Each value with what stands in for it, longest first.
    values: Vec<(String, &'static str)>,
}

impl Known {
    fn of(input: &ReportInput) -> Self {
        let mut values = Vec::new();
        for server in &input.servers {
            let url = server.base_url.trim();
            if !url.is_empty() {
                values.push((url.to_owned(), URL));
                values.push((url.trim_end_matches('/').to_owned(), URL));
            }
            if let Ok(parsed) = Url::parse(url)
                && let Some(host) = parsed.host_str()
            {
                // A host stored as punycode (`xn--…`) may be typed in its
                // own letters.
                let (unicode, valid) = idna::domain_to_unicode(host);
                let unicode = (valid.is_ok() && unicode != host).then_some(unicode);
                for host in std::iter::once(host.to_owned()).chain(unicode) {
                    if let Some(port) = parsed.port() {
                        values.push((format!("{host}:{port}"), HOST));
                    }
                    values.push((host, HOST));
                }
            }
        }
        for session in &input.sessions {
            for id in &session.me_ids {
                values.push((id.clone(), ID));
                let user = id.split(['@', ':']).next().unwrap_or_default();
                values.push((user.to_owned(), NUMBER));
            }
        }
        // A value of one letter would take that letter out of every name,
        // and a short number isn't a phone number: `numbers` takes longer
        // ones anyway.
        values.retain(|(value, stand_in)| {
            let min = if *stand_in == NUMBER { MIN_DIGITS } else { 2 };
            value.chars().count() >= min
        });
        values.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        values.dedup_by(|a, b| a.0 == b.0);
        Self { values }
    }

    /// `name` as the report shows it with names on: scrubbed of
    /// `x-api-key=` values, on one line, without the known values (as
    /// whole words), URLs, ids, hosts, phone numbers and invisible marks,
    /// and then cut at [`MAX_TEXT_CHARS`].
    fn shown(&self, name: &str) -> String {
        let mut shown = spaced(&scrub(name));
        for (value, stand_in) in &self.values {
            shown = replace_whole_words(&shown, value, stand_in);
        }
        let shown = shown.split(' ').map(word).collect::<Vec<_>>().join(" ");
        let shown: String = numbers(&hosts(&shown))
            .chars()
            .filter(|c| !is_invisible_mark(*c))
            .collect();
        cut(&shown)
    }
}

/// What stands in for what a name loses.
const URL: &str = "<url>";
const HOST: &str = "<host>";
const ID: &str = "<id>";
const NUMBER: &str = "<number>";

/// How many digits make a number that a name loses.
const MIN_DIGITS: usize = 6;

/// How long a line of free text may be.
const MAX_TEXT_CHARS: usize = 120;

/// One word of a name: a URL or an id goes, with the punctuation around it
/// kept. Hosts go in [`hosts`].
fn word(word: &str) -> String {
    let core = word.trim_matches(|c: char| "\"'()[]{},;!?<>|".contains(c));
    let stand_in = if core.contains("://") {
        URL
    } else if core.contains('@') {
        ID
    } else {
        return word.to_owned();
    };
    word.replacen(core, stand_in, 1)
}

/// `text` with every host in it as [`HOST`]: each run of the characters a
/// host is written with (letters, digits, `-`, `.`, `:`, `%` and IPv6's
/// brackets) that [`host_kind`] takes for one, less a dot or colon after
/// it. An IP's prefix length (`/64`) goes with it.
fn hosts(text: &str) -> String {
    let is_host_char = |c: char| c.is_alphanumeric() || "-.:%[]".contains(c);
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if !is_host_char(chars[at]) {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let mut end = at;
        while end < chars.len() && is_host_char(chars[end]) {
            end += 1;
        }
        // A dot or colon after a host ends a sentence or a label.
        let mut last = end;
        while last > at && matches!(chars[last - 1], '.' | ':') {
            last -= 1;
        }
        let run: String = chars[at..last].iter().collect();
        match host_kind(&run) {
            Some(kind) => {
                out.push_str(HOST);
                // The dot or colon after it.
                out.extend(&chars[last..end]);
                at = end;
                if kind == HostKind::Ip
                    && last == end
                    && let Some(after) = prefix_length_end(&chars, end)
                {
                    at = after;
                }
            }
            None => {
                out.extend(&chars[at..end]);
                at = end;
            }
        }
    }
    out
}

/// Where the prefix length after an IP at `at` ends: `/` and one to three
/// ASCII digits, then no more letters or digits.
fn prefix_length_end(chars: &[char], at: usize) -> Option<usize> {
    if chars.get(at) != Some(&'/') {
        return None;
    }
    let digits = chars[at + 1..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    let end = at + 1 + digits;
    let ends_there = chars.get(end).is_none_or(|c| !c.is_alphanumeric());
    ((1..=3).contains(&digits) && ends_there).then_some(end)
}

/// What kind of host a run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostKind {
    /// A name: DNS labels with a top-level domain.
    Name,
    /// An IPv4 or IPv6 address.
    Ip,
}

/// Whether `run` looks like a host, and which kind: DNS labels of letters
/// and digits in any script with a top-level domain of letters (or
/// punycode), an IPv4 address, or an IPv6 one with or without its zone and
/// brackets; each with or without a port.
fn host_kind(run: &str) -> Option<HostKind> {
    let is_port = |port: &str| !port.is_empty() && port.chars().all(|c| c.is_ascii_digit());
    // `[v6]`, `[v6]:port`.
    let run = match run.strip_prefix('[') {
        Some(rest) => {
            let (inner, after) = rest.split_once(']')?;
            let port_ok = after.is_empty() || after.strip_prefix(':').is_some_and(is_port);
            if !port_ok {
                return None;
            }
            inner
        }
        None => run,
    };
    if run.contains(['[', ']']) {
        return None;
    }
    if run.matches(':').count() >= 2 {
        return is_ipv6(run).then_some(HostKind::Ip);
    }
    let host = match run.split_once(':') {
        Some((host, port)) if is_port(port) => host,
        Some(_) => return None,
        None => run,
    };
    let host = without_zone(host)?;
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2
        || labels.iter().any(|label| {
            label.is_empty() || !label.chars().all(|c| c.is_alphanumeric() || c == '-')
        })
    {
        return None;
    }
    let is_ipv4 = labels.len() == 4
        && labels
            .iter()
            .all(|label| label.len() <= 3 && label.chars().all(|c| c.is_ascii_digit()));
    if is_ipv4 {
        return Some(HostKind::Ip);
    }
    let tld = labels.last().copied().unwrap_or_default();
    let letters = tld.chars().count() >= 2 && tld.chars().all(char::is_alphabetic);
    let punycode = tld.len() > 4 && tld.starts_with("xn--");
    (letters || punycode).then_some(HostKind::Name)
}

/// `host` without its `%zone`, or `None` when the zone is empty or isn't
/// one.
fn without_zone(host: &str) -> Option<&str> {
    match host.split_once('%') {
        None => Some(host),
        Some((host, zone))
            if !zone.is_empty() && zone.chars().all(|c| c.is_alphanumeric() || c == '.') =>
        {
            Some(host)
        }
        Some(_) => None,
    }
}

/// Whether `run` is an IPv6 address, with or without its zone: hex digits,
/// colons and the dots of an IPv4 tail.
fn is_ipv6(run: &str) -> bool {
    without_zone(run).is_some_and(|address| {
        address.chars().any(|c| c.is_ascii_hexdigit())
            && address
                .chars()
                .all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.')
    })
}

/// `text` with each run of six or more digits, of any script, as
/// [`NUMBER`]: a phone number, however it is written. A `+` may start it,
/// and [`is_number_separator`] characters may stand between its digits.
fn numbers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let starts = chars[at].is_numeric()
            || (is_plus(chars[at]) && chars.get(at + 1).is_some_and(|c| c.is_numeric()));
        if !starts {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let (mut end, mut last_digit, mut digits) = (at, at, 0);
        while end < chars.len() && (chars[end].is_numeric() || is_number_separator(chars[end])) {
            if chars[end].is_numeric() {
                digits += 1;
                last_digit = end;
            }
            end += 1;
        }
        if digits >= MIN_DIGITS {
            out.push_str(NUMBER);
        } else {
            out.extend(&chars[at..=last_digit]);
        }
        at = last_digit + 1;
    }
    out
}

/// A plus sign, ASCII or full-width.
fn is_plus(c: char) -> bool {
    matches!(c, '+' | '\u{ff0b}')
}

/// What may stand between the digits of a phone number: spaces, the usual
/// punctuation (in ASCII and full-width), dashes, the minus sign and the
/// invisible marks of bidirectional text.
fn is_number_separator(c: char) -> bool {
    c.is_whitespace()
        || is_plus(c)
        || " -./()_,".contains(c)
        || matches!(c, '\u{ff08}' | '\u{ff09}' | '\u{ff0c}'..='\u{ff0f}')
        || matches!(c, '\u{2010}'..='\u{2015}' | '\u{2212}')
        || is_invisible_mark(c)
}

/// The invisible marks of bidirectional text, and the zero-width ones.
fn is_invisible_mark(c: char) -> bool {
    matches!(
        c,
        '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
    )
}

/// Whether `c` is part of a word, for [`replace_whole_words`].
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// `text` with every copy of `value` that is a whole word, in any case, as
/// `with`: where `value` starts or ends with a word character, the
/// character next to it must not be one.
fn replace_whole_words(text: &str, value: &str, with: &str) -> String {
    let same = |a: char, b: char| a == b || a.to_lowercase().eq(b.to_lowercase());
    let text: Vec<char> = text.chars().collect();
    let value: Vec<char> = value.chars().collect();
    let (Some(&first), Some(&last)) = (value.first(), value.last()) else {
        return text.into_iter().collect();
    };
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let end = at + value.len();
        let fits = end <= text.len()
            && text[at..end].iter().zip(&value).all(|(a, b)| same(*a, *b))
            && !(is_word_char(first) && at > 0 && is_word_char(text[at - 1]))
            && !(is_word_char(last) && text.get(end).is_some_and(|c| is_word_char(*c)));
        if fits {
            out.push_str(with);
            at = end;
        } else {
            out.push(text[at]);
            at += 1;
        }
    }
    out
}

/// Free text on one line: line breaks and other control characters are
/// spaces, and runs of spaces one.
fn spaced(text: &str) -> String {
    let spaced: String = text
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{85}') {
                ' '
            } else {
                c
            }
        })
        .collect();
    spaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `text` cut at [`MAX_TEXT_CHARS`].
fn cut(text: &str) -> String {
    text.chars().take(MAX_TEXT_CHARS).collect()
}

/// What the UI's side or the build says, on one line: scrubbed of
/// `x-api-key=` values, with only letters and digits of ASCII, spaces and
/// `._()+#:,"-` kept (anything else is `?`), cut at [`MAX_TEXT_CHARS`].
/// `unknown` when nothing is left.
fn plain(text: &str) -> String {
    let kept: String = spaced(&scrub(text))
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || " ._()+#:,\"-".contains(c) {
                c
            } else {
                '?'
            }
        })
        .collect();
    let line = cut(&kept);
    if line.is_empty() {
        "unknown".to_owned()
    } else {
        line
    }
}

/// `== title ==`, after an empty line.
fn section(out: &mut String, title: &str) {
    out.push_str("\n== ");
    out.push_str(title);
    out.push_str(" ==\n");
}

fn push_line(out: &mut String, label: &str, value: &str) {
    out.push_str(label);
    out.push_str(": ");
    out.push_str(value);
    out.push('\n');
}

/// A line of the server or session above it.
fn push_field(out: &mut String, label: &str, value: &str) {
    out.push_str("  ");
    push_line(out, label, value);
}

/// ` "name"`, after a label.
fn push_name(out: &mut String, name: &str) {
    out.push_str(" \"");
    out.push_str(name);
    out.push('"');
}

fn engine(engine: Engine) -> &'static str {
    match engine {
        Engine::Webjs => "WEBJS",
        Engine::Wpp => "WPP",
        Engine::Noweb => "NOWEB",
        Engine::Gows => "GOWS",
        Engine::Unknown => "unknown",
    }
}

fn tier(tier: Tier) -> &'static str {
    match tier {
        Tier::Core => "CORE",
        Tier::Plus => "PLUS",
        Tier::Unknown => "unknown",
    }
}

/// The connection, with no text from the server or the OS.
fn connection(state: Option<&ServerState>) -> String {
    match state {
        None => "not started".to_owned(),
        Some(ServerState::Connecting) => "connecting".to_owned(),
        Some(ServerState::Connected) => "connected".to_owned(),
        Some(ServerState::Reconnecting { attempt, reason }) => {
            format!("reconnecting (attempt {attempt}, {})", drop_reason(reason))
        }
        Some(ServerState::AuthFailed) => "the key was refused".to_owned(),
        Some(ServerState::KeyMissing) => "no key in the keychain".to_owned(),
        Some(ServerState::KeyUnavailable(error)) => {
            format!("the key can't be read ({:?})", KeyProblem::from(error))
        }
        Some(ServerState::Unusable) => "unusable".to_owned(),
    }
}

/// Why a socket dropped, without the close reason or the error's text.
fn drop_reason(reason: &DisconnectReason) -> String {
    match reason {
        DisconnectReason::Unauthorized => "Unauthorized".to_owned(),
        DisconnectReason::Forbidden => "Forbidden".to_owned(),
        DisconnectReason::HandshakeRejected { status } => format!("Rejected {status}"),
        DisconnectReason::Closed { code, .. } => format!("Closed {code}"),
        DisconnectReason::PingTimeout => "PingTimeout".to_owned(),
        DisconnectReason::Network { .. } => "Network".to_owned(),
        DisconnectReason::ReconnectRequested => "ReconnectRequested".to_owned(),
    }
}

/// The status, or `unknown` for one from a newer WAHA that doesn't look
/// like a status name.
fn status(status: &SessionStatus) -> String {
    let name = status.as_str();
    let looks_like_one = (1..=40).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_uppercase())
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if looks_like_one {
        name.to_owned()
    } else {
        "unknown".to_owned()
    }
}

fn capability(answer: &Capability) -> String {
    let reason = match answer {
        Capability::Yes => return "yes".to_owned(),
        Capability::Unknown => return "unknown".to_owned(),
        Capability::No(reason) => reason,
    };
    let why = match reason {
        Reason::EngineUnsupported => "the engine doesn't have it".to_owned(),
        Reason::VersionTooOld { min } => format!("needs WAHA {}", min.as_str()),
        Reason::TierLimit => "the tier doesn't have it".to_owned(),
        Reason::SessionConfig => "the session's config turns it off".to_owned(),
        Reason::LearnedUnsupported => "the server said it doesn't have it".to_owned(),
        Reason::KeyScope => "the API key may not do it".to_owned(),
    };
    format!("no ({why})")
}

/// `time server [session] source method route [status] kind [close code]
/// [(N times, the last shown)] [trace id]`.
fn error_line(error: &ErrorEntry, labels: &Labels) -> String {
    let mut parts = vec![utc(error.at_ms), labels.server(error.server)];
    if let Some(name) = &error.session {
        parts.push(labels.session(&error.server, name));
    }
    parts.push(
        match error.source {
            ErrorSource::Rest => "REST",
            ErrorSource::WebSocket => "WebSocket",
        }
        .to_owned(),
    );
    parts.push(error.method.to_owned());
    parts.push(error.route.to_owned());
    if let Some(status) = error.status {
        parts.push(status.to_string());
    }
    parts.push(error.kind.to_owned());
    if let Some(code) = error.close_code {
        parts.push(format!("close {code}"));
    }
    if error.count > 1 {
        parts.push(format!("({} times, the last shown)", error.count));
    }
    if let Some(trace_id) = &error.trace_id {
        // Always 32 hex digits from waha-api; anything else isn't shown.
        if trace_id.chars().all(|c| c.is_ascii_hexdigit()) {
            parts.push(format!("trace {trace_id}"));
        }
    }
    parts.join(" ")
}

/// `YYYY-MM-DD HH:MM:SS UTC` of Unix milliseconds. A time before 1970 is
/// 1970's first second.
fn utc(ms: i64) -> String {
    const SECS_PER_DAY: u64 = 86_400;
    let secs = u64::try_from(ms.max(0) / 1000).unwrap_or_default();
    let (year, month, day) = civil_from_days(secs / SECS_PER_DAY);
    let of_day = secs % SECS_PER_DAY;
    let (hour, minute, second) = (of_day / 3600, of_day % 3600 / 60, of_day % 60);
    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} UTC")
}

/// The UTC calendar date `days` days after 1970-01-01, as (year, month,
/// day): Howard Hinnant's `civil_from_days`, as in `switchloft-sys`'s log
/// file names.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}
