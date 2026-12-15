//! The binary's flags: `--port`, `--api-key`, `--engine`, `--version` (P0-07, R7),
//! `--seed` (P0-08, R10), `--files-lifetime` and `--media-url-host` (M3-02, R2),
//! and `--scenario` (M2-01, R13).

use std::time::Duration;

use waha_mock::{DEFAULT_API_KEY, DEFAULT_FILES_LIFETIME, DEFAULT_VERSION, Engine, Scenario, Seed};

pub(crate) const DEFAULT_PORT: u16 = 3000;

pub(crate) const USAGE: &str = r#"Usage: waha-mock [--port N] [--api-key KEY] [--engine ENGINE] [--version V]
                 [--seed SEED] [--files-lifetime SECONDS] [--media-url-host HOST]
                 [--scenario NAME]

A mock WAHA server with a small built-in seed, for tests and UI work.

  --port N                 port on 127.0.0.1 (default 3000; 0 picks a free one)
  --api-key KEY            the key clients must send (default dev-key)
  --engine ENGINE          GOWS (default), NOWEB, WEBJS or WPP
  --version V              the WAHA version to report (default 2026.10.1)
  --seed SEED              builtin (default): the small seed chats; tenk: also
                           the 10,000-message Arabic/English group chat
  --files-lifetime SECONDS how long a downloaded /api/files file lives on the
                           mock clock (default 180; 0 = forever). The clock
                           moves only through /__mock/advance.
  --media-url-host HOST    host[:port] for media.url instead of the mock's own,
                           such as localhost:3000, to test URL rewriting
  --scenario NAME          start a scenario on the session "default": qr_expire,
                           qr_success, phone_code, passkey (GOWS), restricted,
                           or failed:REASON with LoggedOut, TemporaryBan,
                           ClientOutdated, StreamReplaced, ConnectFailure,
                           CATRefreshError or none
  -h, --help               show this help

Send an event to open /ws sockets (the key is required):
  curl -X POST localhost:3000/_mock/emit -H 'X-Api-Key: dev-key' \
    -H 'Content-Type: application/json' \
    -d '{"session":"default","event":"session.status","payload":{"status":"WORKING"}}'

Fail the next 2 calls to a route (or {"route":…,"delayMs":500} to slow one):
  curl -X POST localhost:3000/_mock/fault -H 'X-Api-Key: dev-key' \
    -H 'Content-Type: application/json' \
    -d '{"route":"/api/{session}/chats/overview","status":501,"times":2}'

Move the clock, which a scenario waits for; nothing else moves it:
  curl -X POST localhost:3000/__mock/advance -H 'X-Api-Key: dev-key' \
    -d '{"ms":60000}'

Start another scenario ("session" is optional; "onStart":true makes it wait
until that session is started):
  curl -X POST localhost:3000/__mock/scenario -H 'X-Api-Key: dev-key' \
    -d '{"scenario":"qr_success","session":"default"}'

Fail the next calls by method and route, with any body:
  curl -X POST localhost:3000/__mock/errors -H 'X-Api-Key: dev-key' \
    -d '{"method":"POST","path":"/api/sendText","status":463,"count":2}'

See every request so far (keys masked): GET /_mock/requests
Redirect to a second, "foreign" origin: GET /_mock/redirect/any/path.jpg

Watch events: websocat 'ws://localhost:3000/ws?x-api-key=dev-key&session=*&events=*'

Only the startup line goes to stdout; request logs go to stderr."#;

#[derive(PartialEq, Eq)]
pub(crate) struct Options {
    pub(crate) port: u16,
    pub(crate) api_key: String,
    pub(crate) engine: Engine,
    pub(crate) version: String,
    pub(crate) seed: Seed,
    pub(crate) files_lifetime: Duration,
    pub(crate) media_url_host: Option<String>,
    pub(crate) scenario: Option<Scenario>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            api_key: DEFAULT_API_KEY.to_owned(),
            engine: Engine::default(),
            version: DEFAULT_VERSION.to_owned(),
            seed: Seed::Builtin,
            files_lifetime: DEFAULT_FILES_LIFETIME,
            media_url_host: None,
            scenario: None,
        }
    }
}

/// Prints `***` for the key, like `MockConfig`.
impl std::fmt::Debug for Options {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Options")
            .field("port", &self.port)
            .field("api_key", &"***")
            .field("engine", &self.engine)
            .field("version", &self.version)
            .field("seed", &self.seed)
            .field("files_lifetime", &self.files_lifetime)
            .field("media_url_host", &self.media_url_host)
            .field("scenario", &self.scenario)
            .finish()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Run(Options),
    Help,
}

/// Parses the arguments after the program name. Flags take their value as
/// the next argument or after `=`. The error never repeats the key.
pub(crate) fn parse<I: IntoIterator<Item = String>>(args: I) -> Result<Command, String> {
    let mut options = Options::default();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            return Ok(Command::Help);
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag.to_owned(), Some(value.to_owned())),
            None => (arg, None),
        };
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--port" => {
                let text = value()?;
                options.port = text
                    .parse()
                    .map_err(|_| format!("--port: {text:?} is not a port number"))?;
            }
            "--api-key" => {
                options.api_key = value()?;
                if options.api_key.is_empty() {
                    return Err("--api-key can't be empty".to_owned());
                }
            }
            "--engine" => {
                options.engine = value()?.parse().map_err(|e| format!("--engine: {e}"))?
            }
            "--version" => options.version = value()?,
            "--seed" => {
                options.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?;
            }
            "--scenario" => {
                let scenario = value()?.parse().map_err(|e| format!("--scenario: {e}"))?;
                options.scenario = Some(scenario);
            }
            // Neither error repeats the value: it could be a mistyped key.
            "--files-lifetime" => {
                let seconds: u64 = value()?
                    .parse()
                    .map_err(|_| "--files-lifetime needs a whole number of seconds".to_owned())?;
                options.files_lifetime = Duration::from_secs(seconds);
            }
            "--media-url-host" => {
                let host = value()?;
                if host.is_empty() || host.contains('/') {
                    return Err(
                        "--media-url-host needs host or host:port, without a scheme or path"
                            .to_owned(),
                    );
                }
                options.media_url_host = Some(host);
            }
            // Echo only flag-like tokens: a bare word could be a mistyped key.
            unknown if unknown.starts_with('-') => {
                return Err(format!("unknown argument {unknown:?}"));
            }
            _ => return Err("unexpected value; flags start with --".to_owned()),
        }
    }
    Ok(Command::Run(options))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_args(args: &[&str]) -> Result<Command, String> {
        parse(args.iter().map(|arg| (*arg).to_owned()))
    }

    #[test]
    fn no_flags_give_the_spec_defaults() {
        assert_eq!(
            parse_args(&[]),
            Ok(Command::Run(Options {
                port: 3000,
                api_key: "dev-key".to_owned(),
                engine: Engine::Gows,
                version: "2026.10.1".to_owned(),
                seed: Seed::Builtin,
                files_lifetime: Duration::from_secs(180),
                media_url_host: None,
                scenario: None,
            }))
        );
    }

    #[test]
    fn every_flag_takes_a_separate_or_inline_value() {
        let expected = Command::Run(Options {
            port: 8080,
            api_key: "k".to_owned(),
            engine: Engine::Wpp,
            version: "2026.3.1".to_owned(),
            seed: Seed::Builtin,
            files_lifetime: Duration::from_secs(180),
            media_url_host: None,
            scenario: None,
        });
        let separate = [
            "--port",
            "8080",
            "--api-key",
            "k",
            "--engine",
            "WPP",
            "--version",
            "2026.3.1",
        ];
        assert_eq!(parse_args(&separate), Ok(expected));
        let inline = [
            "--port=8080",
            "--api-key=k",
            "--engine=wpp",
            "--version=2026.3.1",
        ];
        assert!(
            matches!(parse_args(&inline), Ok(Command::Run(o)) if o.engine == Engine::Wpp && o.port == 8080)
        );
    }

    #[test]
    fn bad_input_is_an_error() {
        assert!(parse_args(&["--port", "99999"]).is_err());
        assert!(parse_args(&["--engine", "chrome"]).is_err());
        assert!(parse_args(&["--port"]).is_err());
        assert!(parse_args(&["--api-key="]).is_err());
        assert!(parse_args(&["--verbose"]).is_err());
    }

    #[test]
    fn errors_never_repeat_the_key() {
        let error = parse_args(&["--api-key", "s3cr3t", "--bogus"]).expect_err("bogus flag");
        assert!(!error.contains("s3cr3t"), "{error}");
    }

    #[test]
    fn options_debug_hides_the_key() {
        let options = Options {
            api_key: "s3cr3t".to_owned(),
            ..Options::default()
        };
        let printed = format!("{options:?}");
        assert!(!printed.contains("s3cr3t"), "{printed}");
        assert!(printed.contains("***"), "{printed}");
    }

    #[test]
    fn a_stray_value_is_not_echoed() {
        // A key typed without `--api-key` in front of it.
        let error = parse_args(&["s3cr3t"]).expect_err("not a flag");
        assert!(!error.contains("s3cr3t"), "{error}");
    }

    #[test]
    fn seed_picks_the_data_set() {
        let seed = |value: &str| match parse_args(&["--seed", value]) {
            Ok(Command::Run(options)) => Ok(options.seed),
            Ok(Command::Help) => Err("help".to_owned()),
            Err(error) => Err(error),
        };
        assert_eq!(seed("tenk"), Ok(Seed::TenK));
        assert_eq!(seed("builtin"), Ok(Seed::Builtin));
        assert_eq!(
            seed("TenK"),
            Ok(Seed::TenK),
            "case doesn't matter, like --engine"
        );
        assert!(seed("huge").is_err());
        assert!(matches!(parse_args(&[]), Ok(Command::Run(o)) if o.seed == Seed::Builtin));
    }

    fn run(args: &[&str]) -> Options {
        match parse_args(args) {
            Ok(Command::Run(options)) => options,
            other => panic!("{args:?} should run, got {other:?}"),
        }
    }

    #[test]
    fn files_lifetime_and_media_url_host_flags_parse() {
        let options = run(&[
            "--files-lifetime",
            "30",
            "--media-url-host",
            "localhost:3000",
        ]);
        assert_eq!(options.files_lifetime, Duration::from_secs(30));
        assert_eq!(options.media_url_host.as_deref(), Some("localhost:3000"));
        let inline = run(&["--files-lifetime=0", "--media-url-host=waha"]);
        assert_eq!(inline.files_lifetime, Duration::ZERO, "0 means never");
        assert_eq!(inline.media_url_host.as_deref(), Some("waha"));
    }

    #[test]
    fn bad_files_lifetime_and_media_url_host_are_errors() {
        for bad in [
            &["--files-lifetime", "-1"][..],
            &["--files-lifetime", "soon"],
            &["--files-lifetime"],
            &["--media-url-host", ""],
            &["--media-url-host", "http://localhost:3000"],
            &["--media-url-host", "localhost:3000/api"],
        ] {
            assert!(parse_args(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn new_flag_errors_never_repeat_the_key() {
        let error = parse_args(&["--api-key", "s3cr3t", "--files-lifetime", "s3cr3t"])
            .expect_err("not a number");
        assert!(!error.contains("s3cr3t"), "{error}");
        let error = parse_args(&["--api-key", "s3cr3t", "--media-url-host", "http://s3cr3t"])
            .expect_err("has a scheme");
        assert!(!error.contains("s3cr3t"), "{error}");
    }

    #[test]
    fn usage_lists_the_new_flags_and_control_routes() {
        for text in [
            "--files-lifetime",
            "--media-url-host",
            "/_mock/fault",
            "/_mock/requests",
            "/_mock/redirect",
        ] {
            assert!(USAGE.contains(text), "{text} is missing from USAGE");
        }
    }

    #[test]
    fn the_scenario_flag_takes_any_scenario_name() {
        for scenario in Scenario::ALL {
            let name = scenario.to_string();
            assert_eq!(run(&["--scenario", &name]).scenario, Some(scenario));
            // Spaces and line breaks apart, the usage text spells it out.
            let spelled = name.trim_start_matches("failed:");
            assert!(USAGE.contains(spelled), "{spelled} is missing from USAGE");
        }
        assert!(parse_args(&["--scenario", "qr"]).is_err());
        for route in ["/__mock/scenario", "/__mock/advance", "/__mock/errors"] {
            assert!(USAGE.contains(route), "{route} is missing from USAGE");
        }
    }

    #[test]
    fn help_wins() {
        assert_eq!(parse_args(&["--port", "1", "--help"]), Ok(Command::Help));
    }
}
