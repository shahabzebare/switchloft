//! How a mock server is set up: address, API key, engine and version (spec P0-07, R1 and R7),
//! plus media file lifetime and host (spec M3-02, R2).

use std::collections::BTreeMap;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

/// The API key the mock accepts unless told otherwise.
pub const DEFAULT_API_KEY: &str = "dev-key";

/// The WAHA version the mock reports unless told otherwise.
pub const DEFAULT_VERSION: &str = "2026.10.1";

/// How long a downloaded media file stays at `/api/files/…`, like WAHA's
/// `WHATSAPP_FILES_LIFETIME` default of 180 s.
pub const DEFAULT_FILES_LIFETIME: Duration = Duration::from_secs(180);

/// Receives one line per request. Lines never contain the API key (R9).
pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

/// The WAHA engine the mock pretends to run. It shows in `/api/server/version`
/// and in every event envelope.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Engine {
    /// The Go engine (the mock's default).
    #[default]
    Gows,
    /// The Node.js websocket engine.
    Noweb,
    /// The whatsapp-web.js browser engine.
    Webjs,
    /// The WPPConnect browser engine.
    Wpp,
}

impl Engine {
    /// The name WAHA uses on the wire, for example `GOWS`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gows => "GOWS",
            Self::Noweb => "NOWEB",
            Self::Webjs => "WEBJS",
            Self::Wpp => "WPP",
        }
    }
}

impl fmt::Display for Engine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An engine name that isn't `GOWS`, `NOWEB`, `WEBJS` or `WPP`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown engine {0:?}: use GOWS, NOWEB, WEBJS or WPP")]
pub struct UnknownEngine(pub String);

impl FromStr for Engine {
    type Err = UnknownEngine;

    /// Parses an engine name, ignoring case.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name.to_ascii_uppercase().as_str() {
            "GOWS" => Ok(Self::Gows),
            "NOWEB" => Ok(Self::Noweb),
            "WEBJS" => Ok(Self::Webjs),
            "WPP" => Ok(Self::Wpp),
            _ => Err(UnknownEngine(name.to_owned())),
        }
    }
}

/// What the mock serves besides its sessions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seed {
    /// Three small chats in `default` (R7 of P0-07).
    #[default]
    Builtin,
    /// The built-in chats plus the 10,000-message group chat (P0-08, R10).
    TenK,
}

impl Seed {
    /// The name `--seed` takes: `builtin` or `tenk`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::TenK => "tenk",
        }
    }
}

impl fmt::Display for Seed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A seed name that isn't `builtin` or `tenk`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown seed {0:?}: use builtin or tenk")]
pub struct UnknownSeed(pub String);

impl FromStr for Seed {
    type Err = UnknownSeed;

    /// Parses a seed name, ignoring case.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        [Self::Builtin, Self::TenK]
            .into_iter()
            .find(|seed| seed.as_str().eq_ignore_ascii_case(name))
            .ok_or_else(|| UnknownSeed(name.to_owned()))
    }
}

/// A second API key that reaches one session only (spec M1-14): WAHA's
/// session-scoped key (research sessions §6.2).
///
/// **The answers model an assumption nobody has checked** (research sessions
/// §10, item 14): the docs don't say what such a key gets from server-wide
/// routes. The mock answers 403 to `GET /api/sessions`,
/// `GET /api/server/version`, `GET /api/server/environment` and every request that names another session, in
/// its path, query or body, and lets the key open `/ws` with
/// `session=<its session>` only. It downloads every file under `/api/files/`,
/// because the mock doesn't track whose file it is; WAHA's media key gets the
/// files of its own session only (research engines-config §3.4). Control
/// routes (`/_mock/…`) don't know the key. [`MockConfig::scoped_actions`] says
/// what it may do to its session.
#[derive(Clone, PartialEq, Eq)]
pub struct ScopedKey {
    /// The key clients send.
    pub key: String,
    /// The name of the one session it reaches.
    pub session: String,
}

impl fmt::Debug for ScopedKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ScopedKey")
            .field("key", &"***")
            .field("session", &self.session)
            .finish()
    }
}

/// What the scoped key may do to its session (spec M2-01, R11). The defaults
/// are WAHA's (research sessions §6.3). A call that isn't allowed gets 403, with
/// a body shaped like WAHA's 401.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScopedActions {
    /// Start, stop, restart, log out and pair the session: the
    /// `/api/sessions/{session}/…` actions and `/api/{session}/auth/…`.
    pub control: bool,
    /// Delete the session. The deprecated routes that delete it
    /// (`/api/sessions/logout`, and `/api/sessions/stop` with `logout: true`)
    /// need this as well as `control`.
    pub delete: bool,
}

impl Default for ScopedActions {
    fn default() -> Self {
        Self {
            control: true,
            delete: false,
        }
    }
}

/// Whether every `session.status` envelope is sent twice, as WAHA did before
/// 2026.1.2 (research sessions §10, item 12). Whether the two had the same id
/// isn't documented, so both can be had.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Duplicates {
    /// Once.
    #[default]
    Never,
    /// Twice, with the same `id`.
    SameId,
    /// Twice, the second time with a new `id`.
    NewId,
}

/// Settings for [`crate::MockServer::start`].
#[derive(Clone)]
pub struct MockConfig {
    /// Where to listen. Defaults to `127.0.0.1:0`, a free port, so tests can
    /// run many mocks in parallel.
    pub addr: SocketAddr,
    /// The key `/api/*`, `/ws` and `/_mock/*` accept. It reaches everything.
    pub api_key: String,
    /// A second key that reaches one session only, if set.
    pub scoped_key: Option<ScopedKey>,
    /// What the second key may do to its session. No effect without one.
    pub scoped_actions: ScopedActions,
    /// The engine to report.
    pub engine: Engine,
    /// The WAHA version to report, for example `2026.10.1`.
    pub version: String,
    /// Where the id counter starts (R5). Same seed, same ids.
    pub id_seed: u64,
    /// Which chats to load.
    pub seed: Seed,
    /// Gets one line per request, if set.
    pub log: Option<LogSink>,
    /// How long a file under `/api/files/` lives after a download created it,
    /// on the mock clock. [`Duration::ZERO`] means files never expire.
    pub files_lifetime: Duration,
    /// The `host[:port]` that `media.url` uses instead of the mock's own
    /// address, for example `localhost:3000`, so clients must rewrite it. The
    /// files are still served by the mock itself.
    pub media_url_host: Option<String>,
    /// What `GET /api/server/environment` answers. Empty by default.
    pub server_env: BTreeMap<String, String>,
    /// Whether every `session.status` envelope is sent twice. Not by default.
    pub duplicate_status: Duplicates,
}

impl Default for MockConfig {
    fn default() -> Self {
        Self {
            addr: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            api_key: DEFAULT_API_KEY.to_owned(),
            scoped_key: None,
            scoped_actions: ScopedActions::default(),
            engine: Engine::default(),
            version: DEFAULT_VERSION.to_owned(),
            id_seed: 0,
            seed: Seed::default(),
            log: None,
            files_lifetime: DEFAULT_FILES_LIFETIME,
            media_url_host: None,
            server_env: BTreeMap::new(),
            duplicate_status: Duplicates::default(),
        }
    }
}

impl fmt::Debug for MockConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockConfig")
            .field("addr", &self.addr)
            .field("api_key", &"***")
            .field("scoped_key", &self.scoped_key)
            .field("scoped_actions", &self.scoped_actions)
            .field("engine", &self.engine)
            .field("version", &self.version)
            .field("id_seed", &self.id_seed)
            .field("seed", &self.seed)
            .field("log", &self.log.is_some())
            .field("files_lifetime", &self.files_lifetime)
            .field("media_url_host", &self.media_url_host)
            // Names only: a value can be a password, as on a real server.
            .field("server_env", &self.server_env.keys())
            .field("duplicate_status", &self.duplicate_status)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_parse_ignoring_case_and_round_trip() {
        for engine in [Engine::Gows, Engine::Noweb, Engine::Webjs, Engine::Wpp] {
            assert_eq!(engine.as_str().parse::<Engine>(), Ok(engine));
            assert_eq!(engine.as_str().to_lowercase().parse::<Engine>(), Ok(engine));
        }
        assert_eq!(
            "chrome".parse::<Engine>(),
            Err(UnknownEngine("chrome".to_owned()))
        );
    }

    #[test]
    fn seeds_parse_ignoring_case_and_round_trip() {
        for seed in [Seed::Builtin, Seed::TenK] {
            assert_eq!(seed.as_str().parse::<Seed>(), Ok(seed));
            assert_eq!(seed.as_str().to_uppercase().parse::<Seed>(), Ok(seed));
            assert_eq!(seed.to_string(), seed.as_str());
        }
        assert_eq!("huge".parse::<Seed>(), Err(UnknownSeed("huge".to_owned())));
    }

    #[test]
    fn defaults_match_the_spec() {
        let config = MockConfig::default();
        assert_eq!(config.addr, SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
        assert_eq!(config.api_key, "dev-key");
        assert_eq!(config.scoped_key, None);
        assert_eq!(config.engine, Engine::Gows);
        assert_eq!(config.version, "2026.10.1");
        assert_eq!(config.files_lifetime, Duration::from_secs(180));
        assert_eq!(config.media_url_host, None);
        // Research sessions §6.3: `control` is on and `delete` off.
        let actions = config.scoped_actions;
        assert_eq!((actions.control, actions.delete), (true, false));
        assert!(config.server_env.is_empty());
        assert_eq!(config.duplicate_status, Duplicates::Never);
    }

    #[test]
    fn debug_hides_the_values_of_the_server_environment() {
        let config = MockConfig {
            server_env: [("WAHA_DASHBOARD_PASSWORD".to_owned(), "s3cr3t".to_owned())].into(),
            ..MockConfig::default()
        };
        let printed = format!("{config:?}");
        assert!(!printed.contains("s3cr3t"), "{printed}");
        assert!(printed.contains("WAHA_DASHBOARD_PASSWORD"), "{printed}");
    }

    #[test]
    fn debug_hides_the_api_key() {
        let config = MockConfig {
            api_key: "s3cr3t".to_owned(),
            ..MockConfig::default()
        };
        let printed = format!("{config:?}");
        assert!(!printed.contains("s3cr3t"), "{printed}");
        assert!(printed.contains("***"));
    }

    #[test]
    fn debug_hides_the_scoped_key_and_shows_its_session() {
        let config = MockConfig {
            scoped_key: Some(ScopedKey {
                key: "s3cr3t".to_owned(),
                session: "sales".to_owned(),
            }),
            ..MockConfig::default()
        };
        let printed = format!("{config:?}");
        assert!(!printed.contains("s3cr3t"), "{printed}");
        assert!(printed.contains("sales"), "{printed}");
    }
}
