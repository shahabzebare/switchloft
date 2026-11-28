//! `gen-fixtures`: writes the 10k chat to `tools/fixtures/generated/tenk/`
//! (spec P0-08, R4 and R9). `just fixtures` runs it.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use waha_mock::fixtures::tenk;

const USAGE: &str = "Usage: gen-fixtures [--out DIR] [--seed N]

Writes messages.jsonl, chat.json, manifest.json and media/*.jpg to DIR/tenk.
DIR defaults to tools/fixtures/generated (git-ignored). N is decimal or 0x-hex.
Flags take their value as the next argument or after `=`. Images that already
exist are reused.";

fn main() -> ExitCode {
    let (out, seed) = match parse(std::env::args().skip(1)) {
        Ok(Some(parsed)) => parsed,
        Ok(None) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("gen-fixtures: {error}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let dir = out.join("tenk");
    match tenk::write(&dir, seed) {
        Ok(report) => {
            println!(
                "wrote {} messages to {} (sha256 {}); {} images rendered, the rest reused",
                report.manifest["messages"],
                dir.display(),
                report.manifest["sha256"].as_str().unwrap_or("?"),
                report.images_written,
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("gen-fixtures: can't write {}: {error}", dir.display());
            ExitCode::FAILURE
        }
    }
}

/// The output folder and seed, or `None` for `--help`.
fn parse(args: impl Iterator<Item = String>) -> Result<Option<(PathBuf, u64)>, String> {
    // The repository root: this crate sits at core/crates/waha-mock.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .unwrap_or_else(|| Path::new("."));
    let mut out = root.join("tools/fixtures/generated");
    let mut seed = tenk::DEFAULT_SEED;
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == "-h" || arg == "--help" {
            return Ok(None);
        }
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag.to_owned(), Some(value.to_owned())),
            None => (arg, None),
        };
        // A value is required, can't be empty, and can't be the next flag.
        let mut value = || {
            inline
                .clone()
                .or_else(|| args.next())
                .filter(|value| !value.is_empty() && !value.starts_with("--"))
                .ok_or_else(|| format!("{flag} needs a value"))
        };
        match flag.as_str() {
            "--out" => out = PathBuf::from(value()?),
            "--seed" => {
                let text = value()?;
                let parsed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                    Some(hex) => u64::from_str_radix(hex, 16),
                    None => text.parse(),
                };
                seed = parsed.map_err(|_| format!("--seed: {text:?} isn't a number"))?;
            }
            // No secrets here, so the bad token is shown.
            _ => return Err(format!("unknown argument {flag:?}")),
        }
    }
    Ok(Some((out, seed)))
}
