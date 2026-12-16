//! `just contract-diff <old.json> <new.json> [--full <file>]` (spec M1-07, R8).
//!
//! Prints what changed between two WAHA OpenAPI documents for the endpoints
//! and events this app uses, as Markdown. With `--full` it also writes every
//! change to a file. An example, so that nothing of it is in the app.

#[path = "../tests/contract/diff.rs"]
mod diff;

use std::fs;
use std::process::ExitCode;

use serde_json::Value;

use diff::{Report, used_by_the_app};

const USAGE: &str = "usage: contract-diff <old.json> <new.json> [--full <file>]";

/// An endpoint or event that the app uses changed.
const CHANGED: u8 = 1;
/// The documents could not be compared.
const FAILED: u8 = 2;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(changed) if changed => ExitCode::from(CHANGED),
        Ok(_) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(FAILED)
        }
    }
}

/// Whether an endpoint or event that the app uses changed.
fn run(args: &[&str]) -> Result<bool, String> {
    let (old, new, full) = match *args {
        [old, new] => (old, new, None),
        [old, new, "--full", full] => (old, new, Some(full)),
        _ => return Err(USAGE.to_owned()),
    };
    let report = Report::new(&document(old)?, &document(new)?, &used_by_the_app());
    if let Some(path) = full {
        fs::write(path, report.full()).map_err(|err| format!("{path}: {err}"))?;
    }
    println!("{}", report.summary());
    Ok(!report.changed().is_empty())
}

fn document(path: &str) -> Result<Value, String> {
    let text = fs::read_to_string(path).map_err(|err| format!("{path}: {err}"))?;
    let document: Value =
        serde_json::from_str(&text).map_err(|err| format!("{path} isn't JSON: {err}"))?;
    if document.get("openapi").is_none() {
        return Err(format!("{path} isn't an OpenAPI document"));
    }
    Ok(document)
}
