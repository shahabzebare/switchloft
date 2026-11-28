//! `gen-fixtures`: writes the 10k chat to `tools/fixtures/generated/tenk/`
//! (spec P0-08, R4 and R9). `just fixtures` runs it.

use std::path::PathBuf;
use std::process::ExitCode;

use waha_mock::fixtures::tenk;

const USAGE: &str = "Usage: gen-fixtures [--out DIR] [--seed N]

Writes messages.jsonl, chat.json, manifest.json and media/*.jpg to DIR/tenk.
DIR defaults to tools/fixtures/generated (git-ignored). Images that already
exist are reused.";

fn main() -> ExitCode {
    let mut out =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/generated");
    let mut seed = tenk::DEFAULT_SEED;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "--out" => match args.next() {
                Some(dir) => out = PathBuf::from(dir),
                None => return usage_error("--out needs a folder"),
            },
            "--seed" => match args.next().map(|n| n.parse::<u64>()) {
                Some(Ok(n)) => seed = n,
                _ => return usage_error("--seed needs a number"),
            },
            _ => return usage_error("unknown argument"),
        }
    }
    let dir = out.join("tenk");
    match tenk::write(&dir, seed) {
        Ok(report) => {
            let shown = dir.canonicalize().unwrap_or(dir);
            println!(
                "wrote {} messages to {} (sha256 {}); {} images rendered, the rest reused",
                report.manifest["messages"],
                shown.display(),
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

fn usage_error(message: &str) -> ExitCode {
    eprintln!("gen-fixtures: {message}\n\n{USAGE}");
    ExitCode::from(2)
}
