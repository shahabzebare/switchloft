//! The `record_fixtures` command line (spec M3-01). The API key is never an
//! argument: shells keep those in their history and other users can list them.

use std::fmt;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use tokio_tungstenite::tungstenite::http::Uri;
use waha_types::Engine;

use crate::config::redacted_base_url;

/// The environment variable that holds the API key.
pub const KEY_VARIABLE: &str = "WAHA_API_KEY";

/// What `--help` prints.
pub const USAGE: &str = "\
Usage: record_fixtures --server URL --engine ENGINE [--rest] [--session NAME]
                       [--block-list FILE] [--out DIR]

Records scrubbed test fixtures from a real WAHA server into
tools/fixtures/<engine>/. It connects, saves at most five samples of each
event and message kind, and stops when you press Enter. See docs/fixtures.md.

  --server URL       the server's base URL, with its subpath if it has one
  --engine ENGINE    WEBJS, NOWEB, GOWS or WPP: what the server runs
  --rest             at the end, also record the REST responses
  --session NAME     save only this session's events (default: every session)
  --block-list FILE  your own list of phone numbers, one per line, each with
                     its country code (+964 750 ...), kept outside every Git
                     repository. A file that contains one is not written, also
                     if the country code is missing there. Without its area
                     code, a number may not be found
  --out DIR          write to DIR/<engine>/ instead
  -h, --help         show this help

The API key is read from the environment variable WAHA_API_KEY, never from an
argument.";

/// The parsed command line. `Debug` shows the server as
/// [`crate::WsConfig`] does: someone may have put a key in its URL.
#[derive(Clone, PartialEq, Eq)]
pub struct Args {
    /// `--server`: the server's base URL.
    pub server: String,
    /// `--engine`: the engine whose folder is recorded.
    pub engine: Engine,
    /// `--rest`: also record the REST responses.
    pub rest: bool,
    /// `--session`: keep only this session's events.
    pub session: Option<String>,
    /// `--block-list`: the local block list.
    pub block_list: Option<PathBuf>,
    /// `--out`: the fixtures folder, instead of the repository's.
    pub out: Option<PathBuf>,
}

impl fmt::Debug for Args {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Args")
            .field("server", &redacted_base_url(&self.server))
            .field("engine", &self.engine)
            .field("rest", &self.rest)
            .field("session", &self.session)
            .field("block_list", &self.block_list)
            .field("out", &self.out)
            .finish()
    }
}

/// A command line that can't be used. The text never repeats a value, which
/// could be the key put in the wrong place.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ArgsError(String);

/// Parses the arguments after the program's name. `None` means `--help`.
///
/// # Errors
///
/// [`ArgsError`] for a missing, unknown or repeated flag, or a bad value.
pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Args>, ArgsError> {
    let mut server = None;
    let mut engine = None;
    let mut rest = None;
    let mut session = None;
    let mut block_list = None;
    let mut out = None;
    let mut args = (1..).zip(args);
    while let Some((position, flag)) = args.next() {
        let mut value = |flag: &str| {
            args.next()
                .map(|(_, value)| value)
                .filter(|value| !value.is_empty())
                .ok_or_else(|| ArgsError(format!("{flag} needs a value")))
        };
        match flag.as_str() {
            "-h" | "--help" => return Ok(None),
            "--server" => set(&mut server, "--server", value("--server")?)?,
            "--engine" => set(&mut engine, "--engine", parse_engine(&value("--engine")?)?)?,
            "--rest" => set(&mut rest, "--rest", true)?,
            "--session" => set(&mut session, "--session", value("--session")?)?,
            "--block-list" => {
                let path = PathBuf::from(value("--block-list")?);
                set(&mut block_list, "--block-list", path)?;
            }
            "--out" => set(&mut out, "--out", PathBuf::from(value("--out")?))?,
            _ => {
                return Err(ArgsError(format!(
                    "argument {position} is not a known flag (see --help). \
                     The API key goes in the environment variable {KEY_VARIABLE}, never here"
                )));
            }
        }
    }
    let missing = |flag: &str| ArgsError(format!("{flag} is required (see --help)"));
    Ok(Some(Args {
        server: server.ok_or_else(|| missing("--server"))?,
        engine: engine.ok_or_else(|| missing("--engine"))?,
        rest: rest.unwrap_or(false),
        session,
        block_list,
        out,
    }))
}

/// Stores a flag's value, once.
fn set<T>(slot: &mut Option<T>, flag: &str, value: T) -> Result<(), ArgsError> {
    match slot.replace(value) {
        None => Ok(()),
        Some(_) => Err(ArgsError(format!("{flag} is given twice"))),
    }
}

fn parse_engine(name: &str) -> Result<Engine, ArgsError> {
    match name.to_ascii_uppercase().as_str() {
        "WEBJS" => Ok(Engine::Webjs),
        "NOWEB" => Ok(Engine::Noweb),
        "GOWS" => Ok(Engine::Gows),
        "WPP" => Ok(Engine::Wpp),
        _ => Err(ArgsError(
            "--engine must be WEBJS, NOWEB, GOWS or WPP".to_owned(),
        )),
    }
}

/// The command that checks what a run wrote to `out` (`--out`, or `None`
/// for the repository's fixtures), to be typed at the repository's root.
pub fn check_command(out: Option<&Path>) -> String {
    match out {
        None => "just check-fixtures".to_owned(),
        Some(out) => {
            let quoted = out.display().to_string().replace('\'', r"'\''");
            format!("sh tools/checks/check-fixtures.sh '{quoted}'")
        }
    }
}

/// A warning when `server` is `http://` on another machine: the key and the
/// messages would cross the network unencrypted.
pub fn plain_http_warning(server: &str) -> Option<&'static str> {
    let uri: Uri = server.parse().ok()?;
    let is_http = uri
        .scheme_str()
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("http"));
    let host = uri.host()?.trim_matches(['[', ']']);
    let is_local = host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|address| address.is_loopback());
    (is_http && !is_local).then_some(
        "this server has no TLS: the API key and every message cross the network unencrypted",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Option<Args>, ArgsError> {
        parse(args.iter().map(|&arg| arg.to_owned()))
    }

    fn error(args: &[&str]) -> String {
        match run(args) {
            Err(error) => error.to_string(),
            Ok(args) => panic!("should be refused, got {args:?}"),
        }
    }

    #[test]
    fn the_documented_call_parses() {
        assert_eq!(
            run(&["--server", "https://waha.example", "--engine", "gows"]),
            Ok(Some(Args {
                server: "https://waha.example".to_owned(),
                engine: Engine::Gows,
                rest: false,
                session: None,
                block_list: None,
                out: None,
            }))
        );
        let full = run(&[
            "--rest",
            "--engine",
            "WEBJS",
            "--session",
            "test",
            "--block-list",
            "/home/me/numbers.txt",
            "--out",
            "/tmp/x",
            "--server",
            "http://localhost:3000",
        ]);
        assert_eq!(
            full,
            Ok(Some(Args {
                server: "http://localhost:3000".to_owned(),
                engine: Engine::Webjs,
                rest: true,
                session: Some("test".to_owned()),
                block_list: Some(PathBuf::from("/home/me/numbers.txt")),
                out: Some(PathBuf::from("/tmp/x")),
            }))
        );
    }

    #[test]
    fn help_is_not_an_error_and_names_the_key_variable() {
        assert_eq!(run(&["--help"]), Ok(None));
        assert_eq!(run(&["--server", "x", "-h"]), Ok(None));
        for part in [
            "--server",
            "--engine",
            "--rest",
            "--session",
            "--block-list",
            "--out",
            KEY_VARIABLE,
            // Without them a listed number is not found in an id.
            "country code",
        ] {
            assert!(USAGE.contains(part), "{part}");
        }
    }

    /// A key given as an argument is refused, and never printed back.
    #[test]
    fn the_key_is_refused_as_an_argument_and_never_echoed() {
        let base = ["--server", "https://h", "--engine", "GOWS"];
        for extra in [
            &["--api-key", "s3cr3t"][..],
            &["--api-key=s3cr3t"],
            &["--key", "s3cr3t"],
            &["--x-api-key", "s3cr3t"],
            &["s3cr3t"],
        ] {
            let args: Vec<&str> = base.iter().chain(extra).copied().collect();
            let message = error(&args);
            assert!(!message.contains("s3cr3t"), "{message}");
            assert!(message.contains(KEY_VARIABLE), "{extra:?}: {message}");
        }
        assert!(!error(&["--engine", "s3cr3t", "--server", "x"]).contains("s3cr3t"));
    }

    /// A key put in the URL is refused later, by the client. Until then no
    /// `{:?}` may show it.
    #[test]
    fn debug_output_hides_a_key_in_the_server_url() {
        for server in [
            "https://h/?x-api-key=s3cr3t",
            "https://h/waha?token=s3cr3t",
            "https://s3cr3t@h",
            "https://me:s3cr3t@h/waha",
            "https://h/#s3cr3t",
        ] {
            let args = run(&["--server", server, "--engine", "GOWS", "--rest"]);
            let printed = format!("{:?}", args.expect("parses").expect("not --help"));
            assert!(!printed.contains("s3cr3t"), "{printed}");
            assert!(
                printed.contains("https://") && printed.contains("Gows"),
                "the rest still shows: {printed}"
            );
        }
    }

    #[test]
    fn missing_repeated_and_bad_values_are_refused() {
        for (args, part) in [
            (&["--engine", "GOWS"][..], "--server"),
            (&["--server", "https://h"], "--engine"),
            (&["--server", "https://h", "--engine", "VENOM"], "--engine"),
            (&["--server", "https://h", "--engine"], "--engine"),
            (
                &[
                    "--server",
                    "https://h",
                    "--engine",
                    "GOWS",
                    "--engine",
                    "WEBJS",
                ],
                "--engine",
            ),
            (
                &["--server", "https://h", "--engine", "GOWS", "--session", ""],
                "--session",
            ),
        ] {
            let message = error(args);
            assert!(message.contains(part), "{args:?}: {message}");
        }
    }

    /// `just check-fixtures` checks the repository's folder only.
    #[test]
    fn the_check_to_run_next_looks_at_the_folder_written() {
        assert_eq!(check_command(None), "just check-fixtures");
        let elsewhere = check_command(Some(Path::new("/tmp/my fixtures")));
        assert_eq!(
            elsewhere,
            "sh tools/checks/check-fixtures.sh '/tmp/my fixtures'"
        );
    }

    #[test]
    fn http_to_another_machine_gets_a_warning() {
        for server in [
            "http://waha.example",
            "http://192.168.1.5:3000",
            "HTTP://h/waha",
            "http://localhost.evil.example",
        ] {
            assert!(plain_http_warning(server).is_some(), "{server}");
        }
        for server in [
            "https://waha.example",
            "http://localhost:3000",
            "http://127.0.0.1:3000/waha",
            "http://[::1]:3000",
        ] {
            assert!(plain_http_warning(server).is_none(), "{server}");
        }
    }
}
