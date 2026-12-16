//! The `record_fixtures` command line (spec M3-01). The API key is never an
//! argument: shells keep those in their history and other users can list them.

use std::path::PathBuf;

use waha_types::Engine;

/// The environment variable that holds the API key.
pub const KEY_VARIABLE: &str = "WAHA_API_KEY";

/// What `--help` prints.
pub const USAGE: &str = "";

/// The parsed command line.
#[derive(Debug, Clone, PartialEq, Eq)]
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
pub fn parse(_args: impl IntoIterator<Item = String>) -> Result<Option<Args>, ArgsError> {
    Ok(None)
}

/// A warning when `server` is `http://` on another machine: the key and the
/// messages would cross the network unencrypted.
pub fn plain_http_warning(_server: &str) -> Option<&'static str> {
    None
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
