//! The diagnostics report (spec M5-05, R4, R5): plain text, in English, safe
//! to paste into a public bug report.

use std::collections::HashMap;

use waha_api::Url;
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportServer {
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportSession {
    /// The server and the session's name. The name is printed only with
    /// names on, like a server's.
    pub key: SessionKey,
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
pub struct ReportInput {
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

/// The report. Servers and sessions are `server-1`, `session-1` and so on,
/// in the order of `input`; with `include_names`, each one's name follows
/// where it is listed, and that is the only difference.
pub fn render(input: &ReportInput, include_names: bool) -> String {
    let labels = Labels::of(input);
    let known = Known::of(input);
    let mut out = String::new();
    out.push_str("Switchloft diagnostics report\n");
    push_line(&mut out, "Generated", &utc(input.at_ms));

    let env = &input.env;
    section(&mut out, "Versions");
    push_line(&mut out, "App", &one_line(&env.app_version));
    push_line(&mut out, "Git commit", &one_line(&env.git_commit));
    // #60 and #58 bring these; until then there is nothing to say.
    push_line(
        &mut out,
        "Update channel",
        "none (this build has no updater)",
    );
    push_line(&mut out, "Package", "development build (not packaged)");
    push_line(&mut out, "Flutter", &one_line(&env.flutter_version));
    push_line(&mut out, "Dart", &one_line(&env.dart_version));
    push_line(&mut out, "Rust core", crate::VERSION);
    push_line(&mut out, "flutter_rust_bridge", &one_line(&env.frb_version));
    let schema = switchloft_store::SCHEMA_VERSION.to_string();
    push_line(&mut out, "Database schema", &schema);

    section(&mut out, "Environment");
    let os = format!("{} {}", one_line(&env.os), one_line(&env.os_version));
    push_line(&mut out, "OS", &os);
    push_line(&mut out, "CPU architecture", &one_line(&env.cpu_arch));
    push_line(&mut out, "UI language", &one_line(&env.ui_language));
    push_line(&mut out, "UI direction", &one_line(&env.ui_direction));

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
            push_name(&mut out, &known.shown(&session.key.name));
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
/// URL and host, and each account's ids. Names lose them, and then
/// whatever looks like a URL, host, id or phone number (R5).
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
                if let Some(port) = parsed.port() {
                    values.push((format!("{host}:{port}"), HOST));
                }
                values.push((host.to_owned(), HOST));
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

    /// `name` as the report shows it with names on.
    fn shown(&self, name: &str) -> String {
        let mut shown = one_line(name);
        for (value, stand_in) in &self.values {
            shown = replace_ignoring_ascii_case(&shown, value, stand_in);
        }
        let shown = shown.split(' ').map(token).collect::<Vec<_>>().join(" ");
        numbers(&shown)
    }
}

/// What stands in for what a name loses.
const URL: &str = "<url>";
const HOST: &str = "<host>";
const ID: &str = "<id>";
const NUMBER: &str = "<number>";

/// How many digits make a number that a name loses.
const MIN_DIGITS: usize = 6;

/// How long a line of free text from the UI's side may be.
const MAX_TEXT_CHARS: usize = 120;

/// One word of a name: a URL, an id or a host goes, with the punctuation
/// around it kept.
fn token(word: &str) -> String {
    let core = word.trim_matches(|c: char| "\"'()[]{},;!?".contains(c));
    if core.is_empty() || matches!(core, URL | HOST | ID | NUMBER) {
        return word.to_owned();
    }
    let stand_in = if core.contains("://") {
        URL
    } else if core.contains('@') {
        ID
    } else if is_host(core) {
        HOST
    } else {
        return word.to_owned();
    };
    word.replacen(core, stand_in, 1)
}

/// Whether `word` looks like a host: DNS labels with a top-level domain of
/// letters, an IPv4 address or an IPv6 one, with or without a port.
fn is_host(word: &str) -> bool {
    let colons = word.matches(':').count();
    if colons >= 2 {
        return word
            .chars()
            .all(|c| c.is_ascii_hexdigit() || ":.[]".contains(c));
    }
    let host = match word.split_once(':') {
        Some((host, port)) if !port.is_empty() && port.chars().all(|c| c.is_ascii_digit()) => host,
        Some(_) => return false,
        None => word,
    };
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() < 2
        || labels.iter().any(|label| {
            label.is_empty() || !label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        })
    {
        return false;
    }
    let is_ipv4 = labels.len() == 4
        && labels
            .iter()
            .all(|label| label.chars().all(|c| c.is_ascii_digit()));
    let tld = labels.last().copied().unwrap_or_default();
    is_ipv4 || (tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
}

/// `text` with each run of six or more digits, which may have spaces,
/// dashes, dots, slashes, brackets or a leading `+` between them, as
/// [`NUMBER`]: a phone number, however it is written.
fn numbers(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let starts = chars[at].is_ascii_digit()
            || (chars[at] == '+' && chars.get(at + 1).is_some_and(char::is_ascii_digit));
        if !starts {
            out.push(chars[at]);
            at += 1;
            continue;
        }
        let (mut end, mut last_digit, mut digits) = (at, at, 0);
        while end < chars.len() && (chars[end].is_ascii_digit() || " -./()+".contains(chars[end])) {
            if chars[end].is_ascii_digit() {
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

/// `text` with every copy of `value`, in any ASCII case, as `with`.
fn replace_ignoring_ascii_case(text: &str, value: &str, with: &str) -> String {
    // ASCII lowercasing keeps every byte where it is.
    let lower = text.to_ascii_lowercase();
    let value = value.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut from = 0;
    while let Some(found) = lower[from..].find(&value) {
        let start = from + found;
        out.push_str(&text[from..start]);
        out.push_str(with);
        from = start + value.len();
    }
    out.push_str(&text[from..]);
    out
}

/// Free text on one line: line breaks and other control characters are
/// spaces, runs of spaces one, and it is cut at [`MAX_TEXT_CHARS`].
/// `unknown` when nothing is left.
fn one_line(text: &str) -> String {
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
    let words: Vec<&str> = spaced.split_whitespace().collect();
    let line: String = words.join(" ").chars().take(MAX_TEXT_CHARS).collect();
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
/// [trace id]`.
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
