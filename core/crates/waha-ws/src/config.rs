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

    /// The key itself. Only the URL builder uses it.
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
/// doesn't count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Heartbeat {
    /// 10 s by default, as WAHA's docs suggest.
    pub ping_every: Duration,
    /// 20 s by default. Must be longer than `ping_every`.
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
/// `Debug` prints the key as `***`.
#[derive(Debug, Clone, PartialEq, Eq)]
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
}
