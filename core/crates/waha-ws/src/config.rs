//! What [`crate::WsClient::spawn`] takes: the server, its key and scope, the
//! events to subscribe to, and the backoff and heartbeat timings.

use std::fmt;
use std::time::Duration;

use waha_types::ServerId;

use crate::error::WsError;

/// The events the client subscribes to by default: exactly the list in Plan
/// §4.4, in its order. `message.any` covers incoming and own messages, so
/// `message` is left out. Never `*` (it also leaves out `engine.event`, and
/// the volume isn't ours to control) and never `engine.event`, which gets
/// its own socket in #135.
pub const DEFAULT_EVENTS: [&str; 22] = [
    "session.status",
    "message.any",
    "message.ack",
    "message.ack.group",
    "message.reaction",
    "message.edited",
    "message.revoked",
    "presence.update",
    "group.v2.join",
    "group.v2.leave",
    "group.v2.update",
    "group.v2.participants",
    "chat.archive",
    "label.upsert",
    "label.deleted",
    "label.chat.added",
    "label.chat.deleted",
    "call.received",
    "call.accepted",
    "call.rejected",
    "poll.vote",
    "poll.vote.failed",
];

/// Event names the socket never asks for (Plan §4.4): `*` (which also
/// leaves out `engine.event`), `engine.event` (its own socket, #135) and an
/// empty name.
const FORBIDDEN_EVENTS: [&str; 3] = ["*", "engine.event", ""];

/// The longest ping interval or idle timeout [`WsConfig`] takes. A keepalive
/// slower than this finds a dead socket too late to matter, and a value near
/// `Duration::MAX` would overflow the clock when the task sets a deadline.
pub(crate) const MAX_HEARTBEAT: Duration = Duration::from_secs(3_600);

/// How long the client waits for the TCP, TLS and WebSocket handshakes of one
/// attempt by default.
pub(crate) const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

/// A WAHA API key. `Debug` and `Display` print `***`; only this crate reads
/// the value, to put it in the socket URL.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// Wraps a key.
    pub fn new(key: impl Into<String>) -> Self {
        Self(key.into())
    }

    /// The key itself, for the URL builder, and for the fixture recorder's
    /// REST header and its search for the key in what it writes.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(waha_types::redact::REDACTED)
    }
}

impl fmt::Display for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(waha_types::redact::REDACTED)
    }
}

/// Which sessions the socket covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// `session=*`: every session on the server. Needs an admin key.
    AllSessions,
    /// `session=<name>`: one session, for a key scoped to it. Whether a
    /// scoped key works with `session=*` is undocumented, so the client
    /// never widens this.
    Session(String),
}

/// Reconnect timing (spec R5): the delay starts at `initial`, doubles after
/// each failed attempt up to `max`, with ±20 % jitter kept inside
/// `[initial, max]`. It goes back to `initial` once a connection has stayed
/// open for `reset_after`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff {
    /// The first delay. 1 s by default.
    pub initial: Duration,
    /// The longest delay. 30 s by default.
    pub max: Duration,
    /// How long a connection must stay open for the delay to start over at
    /// `initial`. 30 s by default.
    pub reset_after: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            initial: Duration::from_secs(1),
            max: Duration::from_secs(30),
            reset_after: Duration::from_secs(30),
        }
    }
}

/// Keepalive timing (spec R4): a ping every `ping_every`, and a reconnect
/// when no frame (an event, a pong or anything else) arrives for
/// `idle_timeout`. Time spent waiting for room in a full output channel
/// doesn't count. Neither may be longer than an hour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heartbeat {
    /// 10 s by default, as WAHA's docs suggest.
    pub ping_every: Duration,
    /// 20 s by default. Must be longer than `ping_every`, and at most an
    /// hour.
    pub idle_timeout: Duration,
}

impl Default for Heartbeat {
    fn default() -> Self {
        Self {
            ping_every: Duration::from_secs(10),
            idle_timeout: Duration::from_secs(20),
        }
    }
}

/// Everything one server's socket needs. [`WsConfig::new`] fills in the
/// defaults: [`DEFAULT_EVENTS`], [`Backoff::default`],
/// [`Heartbeat::default`] and a 20 s connect timeout.
///
/// `Debug` prints the key as `***`, and the base URL with any user info,
/// query and fragment masked.
#[derive(Clone, PartialEq, Eq)]
pub struct WsConfig {
    /// The server, echoed in every [`crate::WsSignal`].
    pub server: ServerId,
    /// The server's base URL as the user entered it: `http` or `https`, with
    /// an optional port and subpath, and no query, fragment or user info.
    pub base_url: String,
    /// The key, sent as the `x-api-key` query param.
    pub api_key: ApiKey,
    /// `session=*` or one session.
    pub scope: Scope,
    /// The events to subscribe to, one `events=` param each. Never empty,
    /// `*` or `engine.event`.
    pub events: Vec<String>,
    /// Reconnect timing.
    pub backoff: Backoff,
    /// Keepalive timing.
    pub heartbeat: Heartbeat,
    /// How long one attempt's TCP, TLS and WebSocket handshakes may take
    /// together. 20 s by default.
    pub connect_timeout: Duration,
}

impl fmt::Debug for WsConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WsConfig")
            .field("server", &self.server)
            .field("base_url", &redacted_base_url(&self.base_url))
            .field("api_key", &self.api_key)
            .field("scope", &self.scope)
            .field("events", &self.events)
            .field("backoff", &self.backoff)
            .field("heartbeat", &self.heartbeat)
            .field("connect_timeout", &self.connect_timeout)
            .finish()
    }
}

/// The base URL for `Debug`, with host, port and path readable:
/// - everything from the scheme to the last `@` (user info, which could
///   hold a password) is masked;
/// - everything after the first `?` or `#` is masked, keeping that
///   character. A valid base URL has neither, and `scrub` only knows
///   `x-api-key=`, so a query or fragment may hold a key under any name;
/// - when a `?` or `#` comes before the last `@`, it can't be told whether
///   the `@` is in the query or the `?` in the password, so everything after
///   the scheme is masked.
///
/// It errs towards hiding: an `@` later in the URL masks the host too, never
/// a secret. A `://` counts as the end of the scheme only when a valid
/// scheme name comes before it.
pub(crate) fn redacted_base_url(base_url: &str) -> String {
    use waha_types::redact::REDACTED;

    let scrubbed = waha_types::redact::scrub(base_url);
    let (scheme, rest) = scrubbed.split_at(scheme_len(&scrubbed));
    let user_info_end = rest.rfind('@');
    let tail_start = rest.find(['?', '#']);
    if let (Some(at), Some(cut)) = (user_info_end, tail_start)
        && cut < at
    {
        return format!("{scheme}{REDACTED}");
    }
    let mut shown = String::from(scheme);
    let host_start = match user_info_end {
        Some(at) => {
            shown.push_str(REDACTED);
            at
        }
        None => 0,
    };
    match tail_start {
        // `?` and `#` are one byte, so `..=cut` keeps exactly that char.
        Some(cut) => {
            shown.push_str(&rest[host_start..=cut]);
            shown.push_str(REDACTED);
        }
        None => shown.push_str(&rest[host_start..]),
    }
    shown
}

/// The length of `scheme://` at the start of `url`, or 0 when it doesn't
/// start with one (RFC 3986 §3.1: a letter, then letters, digits, `+`, `-`
/// or `.`).
fn scheme_len(url: &str) -> usize {
    let Some(at) = url.find("://") else {
        return 0;
    };
    let name = &url.as_bytes()[..at];
    let valid = name.first().is_some_and(u8::is_ascii_alphabetic)
        && name
            .iter()
            .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'));
    if valid { at + "://".len() } else { 0 }
}

impl WsConfig {
    /// A config with the default events and timings.
    pub fn new(
        server: ServerId,
        base_url: impl Into<String>,
        api_key: ApiKey,
        scope: Scope,
    ) -> Self {
        Self {
            server,
            base_url: base_url.into(),
            api_key,
            scope,
            events: DEFAULT_EVENTS
                .iter()
                .map(|&event| event.to_owned())
                .collect(),
            backoff: Backoff::default(),
            heartbeat: Heartbeat::default(),
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
        }
    }

    /// Checks everything but the base URL, which [`crate::url`] parses.
    pub(crate) fn validate(&self) -> Result<(), WsError> {
        if self.events.is_empty() {
            return Err(WsError::NoEvents);
        }
        if let Some(bad) = self
            .events
            .iter()
            .find(|event| FORBIDDEN_EVENTS.contains(&event.as_str()))
        {
            return Err(WsError::ForbiddenEvent(bad.clone()));
        }
        if let Scope::Session(name) = &self.scope
            && name.is_empty()
        {
            return Err(WsError::EmptySessionName);
        }
        let Heartbeat {
            ping_every,
            idle_timeout,
        } = self.heartbeat;
        if ping_every.is_zero() {
            return Err(WsError::InvalidHeartbeat("the ping interval is zero"));
        }
        if idle_timeout <= ping_every {
            return Err(WsError::InvalidHeartbeat(
                "the idle timeout must be longer than the ping interval",
            ));
        }
        // The idle timeout is the longer one, so this bounds both.
        if idle_timeout > MAX_HEARTBEAT {
            return Err(WsError::InvalidHeartbeat(
                "the idle timeout is longer than an hour",
            ));
        }
        let Backoff {
            initial,
            max,
            reset_after,
        } = self.backoff;
        if initial.is_zero() {
            return Err(WsError::InvalidBackoff("the initial delay is zero"));
        }
        if initial > max {
            return Err(WsError::InvalidBackoff(
                "the initial delay is longer than the maximum",
            ));
        }
        if reset_after.is_zero() {
            return Err(WsError::InvalidBackoff("reset_after is zero"));
        }
        if self.connect_timeout.is_zero() {
            return Err(WsError::InvalidConnectTimeout);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// The list as Plan §4.4 writes it.
    const PLAN_4_4: &str = "session.status, message.any, message.ack, message.ack.group, \
        message.reaction, message.edited, message.revoked, presence.update, group.v2.join, \
        group.v2.leave, group.v2.update, group.v2.participants, chat.archive, label.upsert, \
        label.deleted, label.chat.added, label.chat.deleted, call.received, call.accepted, \
        call.rejected, poll.vote, poll.vote.failed";

    fn config() -> WsConfig {
        WsConfig::new(
            ServerId::new(),
            "http://h",
            ApiKey::new("k3y-value"),
            Scope::AllSessions,
        )
    }

    #[test]
    fn default_events_are_exactly_plan_4_4() {
        let plan: Vec<&str> = PLAN_4_4.split(", ").collect();
        assert_eq!(DEFAULT_EVENTS.to_vec(), plan);
        assert!(!DEFAULT_EVENTS.contains(&"*"));
        assert!(!DEFAULT_EVENTS.contains(&"engine.event"));
        assert!(!DEFAULT_EVENTS.contains(&"message"));
        assert_eq!(config().events, plan);
    }

    #[test]
    fn defaults_match_the_spec() {
        let config = config();
        assert_eq!(config.backoff.initial, Duration::from_secs(1));
        assert_eq!(config.backoff.max, Duration::from_secs(30));
        assert_eq!(config.backoff.reset_after, Duration::from_secs(30));
        assert_eq!(config.heartbeat.ping_every, Duration::from_secs(10));
        assert_eq!(config.heartbeat.idle_timeout, Duration::from_secs(20));
        assert_eq!(config.connect_timeout, Duration::from_secs(20));
    }

    #[test]
    fn api_key_and_ws_config_debug_print_stars() {
        let key = ApiKey::new("k3y-value");
        assert_eq!(format!("{key:?}"), "***");
        assert_eq!(key.to_string(), "***");
        let printed = format!("{:?}", config());
        assert!(!printed.contains("k3y-value"), "{printed}");
        assert!(printed.contains("api_key: ***"), "{printed}");
    }

    /// `spawn` refuses a base URL with user info, a query or a fragment, but
    /// a caller may log the config before that: `Debug` must not print any
    /// of them. `scrub` only knows `x-api-key=`, so a key under another name
    /// (`apikey=`, a percent-encoded `x-api-key%3D`, a `#token=`) must be
    /// hidden by masking the whole query and fragment. Host, port and path
    /// stay readable.
    #[test]
    fn ws_config_debug_hides_user_info_and_a_key_in_the_base_url() {
        let cases = [
            ("https://admin:hunter2@h/waha", "\"https://***@h/waha\""),
            ("https://h/?x-api-key=pasted-key", "\"https://h/?***\""),
            (
                "https://admin:p@ss:hunter2@h:8443/?x-api-key=pasted-key",
                "\"https://***@h:8443/?***\"",
            ),
            ("admin:hunter2@h", "\"***@h\""),
            ("http://h:3000/waha", "\"http://h:3000/waha\""),
            ("https://h/?apikey=SECRET", "\"https://h/?***\""),
            ("https://h/#token=SECRET", "\"https://h/#***\""),
            ("https://h/?x-api-key%3DSECRET", "\"https://h/?***\""),
            (
                "https://h:8443/waha#SECRET?x=1",
                "\"https://h:8443/waha#***\"",
            ),
            // An `@` in the query: it can't be told from user info, so
            // everything after the scheme is hidden.
            (
                "https://admin:hunter2@h/?mail=a@b&apikey=SECRET",
                "\"https://***\"",
            ),
            // A raw `?` in the password: the same.
            ("https://admin:hunter2?SECRET@h/", "\"https://***\""),
            // A `://` that only appears inside the query is not a scheme.
            ("h/?apikey=SECRET&next=https://x", "\"h/?***\""),
            ("admin:hunter2@h/?next=https://x", "\"***@h/?***\""),
        ];
        let mut wrong = Vec::new();
        for (base_url, shown) in cases {
            let mut config = config();
            config.base_url = base_url.to_owned();
            let printed = format!("{config:?}");
            let leaked: Vec<&str> = ["admin", "hunter2", "p@ss", "pasted-key", "SECRET"]
                .into_iter()
                .filter(|secret| printed.contains(secret))
                .collect();
            if !leaked.is_empty() || !printed.contains(&format!("base_url: {shown}")) {
                let start = printed.find("base_url: ").unwrap_or(0);
                let end = printed.find(", api_key").unwrap_or(printed.len());
                wrong.push(format!(
                    "{base_url} -> {} (want {shown}, leaks {leaked:?})",
                    &printed[start..end]
                ));
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn events_star_engine_event_and_an_empty_list_are_rejected() {
        for bad in ["*", "engine.event", ""] {
            let mut config = config();
            config.events.push(bad.to_owned());
            assert_eq!(
                config.validate(),
                Err(WsError::ForbiddenEvent(bad.to_owned())),
                "{bad:?}"
            );
        }
        let mut empty = config();
        empty.events.clear();
        assert_eq!(empty.validate(), Err(WsError::NoEvents));
        assert_eq!(config().validate(), Ok(()));
    }

    #[test]
    fn an_empty_session_name_is_rejected() {
        let mut scoped = config();
        scoped.scope = Scope::Session(String::new());
        assert_eq!(scoped.validate(), Err(WsError::EmptySessionName));
        scoped.scope = Scope::Session("sales".to_owned());
        assert_eq!(scoped.validate(), Ok(()));
    }

    #[test]
    fn bad_heartbeat_and_backoff_values_are_rejected() {
        let zero = Duration::ZERO;
        let second = Duration::from_secs(1);
        let heartbeats = [
            (zero, second),
            (second, zero),
            (second, second),
            (Duration::from_secs(2), second),
        ];
        for (ping_every, idle_timeout) in heartbeats {
            let mut config = config();
            config.heartbeat = Heartbeat {
                ping_every,
                idle_timeout,
            };
            assert!(
                matches!(config.validate(), Err(WsError::InvalidHeartbeat(_))),
                "{ping_every:?} / {idle_timeout:?}"
            );
        }
        let backoffs = [
            (zero, second, second),
            (Duration::from_secs(2), second, second),
            (second, second, zero),
        ];
        for (initial, max, reset_after) in backoffs {
            let mut config = config();
            config.backoff = Backoff {
                initial,
                max,
                reset_after,
            };
            assert!(
                matches!(config.validate(), Err(WsError::InvalidBackoff(_))),
                "{initial:?} / {max:?} / {reset_after:?}"
            );
        }
        let mut no_connect_time = config();
        no_connect_time.connect_timeout = zero;
        assert_eq!(
            no_connect_time.validate(),
            Err(WsError::InvalidConnectTimeout)
        );
    }

    /// `Duration::MAX` as "never time out" would overflow the clock when the
    /// task computes its first deadline, and panic there. A ping interval or
    /// idle timeout over an hour is refused up front.
    #[test]
    fn a_heartbeat_longer_than_an_hour_is_rejected() {
        let hour = Duration::from_secs(3_600);
        let ten = Duration::from_secs(10);
        let nano = Duration::from_nanos(1);
        let too_long = [
            (ten, Duration::MAX),
            (ten, hour + nano),
            (hour + nano, hour * 2),
            (Duration::MAX - nano, Duration::MAX),
        ];
        for (ping_every, idle_timeout) in too_long {
            let mut config = config();
            config.heartbeat = Heartbeat {
                ping_every,
                idle_timeout,
            };
            assert!(
                matches!(config.validate(), Err(WsError::InvalidHeartbeat(_))),
                "{ping_every:?} / {idle_timeout:?}"
            );
        }
        let mut longest = config();
        longest.heartbeat = Heartbeat {
            ping_every: hour - ten,
            idle_timeout: hour,
        };
        assert_eq!(longest.validate(), Ok(()));
    }

    /// Mostly durations up to two hours, so both sides of the bound are
    /// tried, and some anywhere up to `Duration::MAX`.
    fn arb_duration() -> impl Strategy<Value = Duration> {
        prop_oneof![
            3 => (0_u64..=7_200_000_000_000).prop_map(Duration::from_nanos),
            1 => (any::<u64>(), 0_u32..1_000_000_000)
                .prop_map(|(secs, nanos)| Duration::new(secs, nanos)),
        ]
    }

    proptest! {
        /// `Debug` can run on any string a caller put in `base_url`; it
        /// must never panic on one.
        #[test]
        fn redacting_any_base_url_never_panics(base_url in any::<String>()) {
            let _ = redacted_base_url(&base_url);
        }

        /// With no `@` anywhere, the base URL shows up to its first `?` or
        /// `#` and nothing after it. (An `@` after the `?` or `#` masks
        /// everything after the scheme, as the example test shows.)
        #[test]
        fn a_query_or_fragment_is_always_masked(
            base_url in "[a-z][a-z0-9+.-]{0,7}://[a-z0-9.:/]{1,16}",
            separator in "[?#]",
            tail in "[ -?A-~]{0,24}",
        ) {
            let shown = redacted_base_url(&format!("{base_url}{separator}{tail}"));
            prop_assert_eq!(shown, format!("{base_url}{separator}***"));
        }

        /// Whatever the heartbeat, `validate` refuses it or every deadline
        /// the task computes from it fits the clock: the idle deadline, the
        /// first ping and the one after it.
        #[test]
        fn any_heartbeat_is_rejected_or_fits_the_clock(
            ping_every in arb_duration(),
            idle_timeout in arb_duration(),
        ) {
            let mut config = config();
            config.heartbeat = Heartbeat { ping_every, idle_timeout };
            if config.validate().is_ok() {
                let now = std::time::Instant::now();
                prop_assert!(now.checked_add(idle_timeout).is_some());
                prop_assert!(
                    now.checked_add(ping_every)
                        .and_then(|first| first.checked_add(ping_every))
                        .is_some()
                );
            }
        }
    }
}
