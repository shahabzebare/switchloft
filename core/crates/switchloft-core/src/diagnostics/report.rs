//! The diagnostics report (spec M5-05, R4, R5): plain text, in English, safe
//! to paste into a public bug report.

use std::collections::HashMap;
use std::fmt;

use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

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
    /// The name the user gave it, normalized and with the servers' keys
    /// masked. Printed only with names on, and only when it is plain (see
    /// [`is_plain`]). `None` when it may not show at all: names are off, or
    /// the keys couldn't be masked now; with names on it is then hidden.
    pub name: Option<String>,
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
    /// server's: without any key the app holds. `None` as a server's.
    pub name: Option<String>,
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
            push_name(&mut out, &known.shown(server.name.as_deref()));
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
            push_name(&mut out, &known.shown(session.name.as_deref()));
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
/// URL and host, the host in Unicode too, and each account's ids. A name
/// loses them as whole words, and is then shown only when what is left is
/// plain (see [`is_plain`]) (R5).
struct Known {
    /// Each value, normalized like a name, with what stands in for it,
    /// longest first.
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
        let mut values: Vec<(String, &'static str)> = values
            .into_iter()
            .map(|(value, stand_in)| (normalized(&value), stand_in))
            .collect();
        // A value of one letter would take that letter out of every name,
        // and a short number isn't a phone number: the gate hides a name
        // with more than two digits anyway.
        values.retain(|(value, stand_in)| {
            let min = if *stand_in == NUMBER {
                MIN_KNOWN_DIGITS
            } else {
                2
            };
            value.chars().count() >= min
        });
        values.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.0.cmp(&b.0)));
        values.dedup_by(|a, b| a.0 == b.0);
        Self { values }
    }

    /// `name` as the report shows it with names on. It is normalized (see
    /// [`normalized_name`]), loses the known values as whole words, and is
    /// then shown, cut at [`MAX_TEXT_CHARS`], only when it is plain: else,
    /// and for no name, it is [`HIDDEN`] whole.
    fn shown(&self, name: Option<&str>) -> String {
        let Some(name) = name else {
            return HIDDEN.to_owned();
        };
        let mut shown = normalized_name(name);
        for (value, stand_in) in &self.values {
            shown = replace_whole_words(&shown, value, stand_in);
        }
        if shown.is_empty() {
            "unknown".to_owned()
        } else if is_plain(&shown) {
            cut(&shown)
        } else {
            HIDDEN.to_owned()
        }
    }
}

/// What stands in for what a name loses.
const URL: &str = "<url>";
const HOST: &str = "<host>";
const ID: &str = "<id>";
const NUMBER: &str = "<number>";

/// What a name that isn't plain, or may not show, shows as, whole.
const HIDDEN: &str = "(name hidden)";

/// How many digits a plain name may have: "Server 10" shows, a phone
/// number (6 digits or more) and a host (a dot or a colon) never do.
const MAX_NAME_DIGITS: usize = 2;

/// How long an account's number must be to be a known value.
const MIN_KNOWN_DIGITS: usize = 6;

/// How long a line of free text may be.
const MAX_TEXT_CHARS: usize = 120;

/// Whether a name, with its known values already taken out, may show: each
/// character is a letter of any script, a space, `-` or `_`, with at most
/// [`MAX_NAME_DIGITS`] digits of any script among them (the combining
/// digits too, which Unicode counts as marks: see [`is_digit`]); a letter
/// may carry up to [`MAX_MARKS`] combining marks of its own 128-character
/// block that aren't alphabetic themselves (Thai tone marks, the Devanagari
/// virama and nukta; harakat and Hebrew points are alphabetic to Unicode,
/// `char::is_alphabetic`, so the limit doesn't count them);
/// the stand-ins of known values may be there too. This is a safe list: a
/// phone number or host written with digits, dots or colons, a URL, an id,
/// a key's mask or any other symbol doesn't pass.
fn is_plain(name: &str) -> bool {
    let rest = [URL, HOST, ID, NUMBER]
        .iter()
        .fold(name.to_owned(), |rest, stand_in| {
            rest.replace(stand_in, " ")
        });
    let digits = rest.chars().filter(|&c| is_digit(c)).count();
    if digits > MAX_NAME_DIGITS {
        return false;
    }
    // The letter the next combining mark would sit on, and how many it has.
    let mut base: Option<char> = None;
    let mut marks = 0;
    rest.chars().all(|c| {
        if c.is_alphabetic() {
            (base, marks) = (Some(c), 0);
            return true;
        }
        if let Some(letter) = base
            && is_combining_mark(c)
            && marks < MAX_MARKS
            && same_block(letter, c)
        {
            marks += 1;
            return true;
        }
        base = None;
        c.is_numeric() || matches!(c, ' ' | '-' | '_')
    })
}

/// Whether `c` stands for a digit: a number of any script, or a combining
/// digit, which Unicode files as a mark with no numeric value. Those are
/// the Devanagari Extended digits U+A8E0 to U+A8E9 and the Grantha digits
/// U+11366 to U+1136C: every combining mark named as a digit in Unicode
/// 15.0, as checked against its character table.
fn is_digit(c: char) -> bool {
    c.is_numeric() || matches!(c, '\u{a8e0}'..='\u{a8e9}' | '\u{11366}'..='\u{1136c}')
}

/// How many combining marks one letter may carry.
const MAX_MARKS: usize = 3;

/// Whether `a` and `b` are in the same 128-character block, as a letter and
/// the marks of its script are: Thai, Lao and the Brahmic blocks from
/// U+0900 to U+0DFF are aligned that way.
fn same_block(a: char, b: char) -> bool {
    u32::from(a) >> 7 == u32::from(b) >> 7
}

/// A name as the report works with it (R5): without the characters that
/// don't show, in NFKC (so full-width letters and other digits take their
/// plain form), with the ideographic and full-width full stops as `.`, on
/// one line, and scrubbed of `x-api-key=` values. The core masks the
/// servers' keys in this form, before the report is written.
pub(crate) fn normalized_name(name: &str) -> String {
    scrub(&spaced(&normalized(name))).into_owned()
}

/// `text` without its invisible characters, in NFKC, with every full stop
/// as `.`.
fn normalized(text: &str) -> String {
    let visible: String = text.chars().filter(|c| !is_ignorable(*c)).collect();
    visible
        .nfkc()
        .map(|c| match c {
            '\u{3002}' | '\u{ff0e}' | '\u{ff61}' => '.',
            c => c,
        })
        .filter(|c| !is_ignorable(*c))
        .collect()
}

/// Whether `c` doesn't show: a default-ignorable code point, a format
/// character (Unicode category Cf) or a variation selector. A name loses
/// them before anything is checked, so none can split a number, a host or
/// a key.
fn is_ignorable(c: char) -> bool {
    matches!(
        c,
        // Default-ignorable code points, variation selectors included.
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff0}'..='\u{fffb}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0000}'..='\u{e0fff}'
            // The other format characters.
            | '\u{600}'..='\u{605}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{890}'
            | '\u{891}'
            | '\u{8e2}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{1343f}'
    )
}

/// `text` with every copy of `value` that is a whole word, in any case, as
/// `with`: where `value` starts or ends with a letter or digit, the
/// character next to it must not be one. So `-` and `_` bound a word:
/// `nas_backup` loses the host `nas`, `jonas` doesn't.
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
            && !(first.is_alphanumeric() && at > 0 && text[at - 1].is_alphanumeric())
            && !(last.is_alphanumeric() && text.get(end).is_some_and(|c| c.is_alphanumeric()));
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
