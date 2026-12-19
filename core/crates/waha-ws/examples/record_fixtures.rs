//! Records scrubbed test fixtures from a real WAHA server into
//! `tools/fixtures/<engine>/` (spec M3-01). `just record-fixtures` runs it;
//! `docs/fixtures.md` has the checklist.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use tokio::sync::mpsc;
use waha_ws::ApiKey;
use waha_ws::recorder::cli::{self, Args, KEY_VARIABLE};
use waha_ws::recorder::{BlockList, Progress, RecorderConfig, Summary, record};

/// The exit code for a command line that can't be used.
const USAGE_ERROR: u8 = 2;
/// The exit code after a second Ctrl-C.
const INTERRUPTED: u8 = 130;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(Some(args)) => args,
        Ok(None) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(USAGE_ERROR);
        }
    };
    let check = cli::check_command(args.out.as_deref());
    let config = match config(args) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("error: {error}");
            return ExitCode::from(USAGE_ERROR);
        }
    };
    if let Some(warning) = cli::plain_http_warning(&config.server) {
        eprintln!("warning: {warning}");
    }
    let folder = config.out.clone();
    let (stop, mut stopped) = mpsc::channel::<()>(1);
    stop_on_enter(stop.clone());
    let run = record(
        config,
        async move {
            // `stop` is never dropped before `run` ends.
            stopped.recv().await;
        },
        print_step,
    );
    tokio::pin!(run);
    let mut interrupted = false;
    let result = loop {
        tokio::select! {
            result = &mut run => break result,
            _ = tokio::signal::ctrl_c() => {
                if interrupted {
                    return ExitCode::from(INTERRUPTED);
                }
                interrupted = true;
                println!("stopping (Ctrl-C again to quit at once)");
                let _ = stop.try_send(());
            }
        }
    };
    match result {
        Ok(summary) => finished(&summary, &folder, &check),
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Sends on `stop` when the user presses Enter. A closed standard input, as
/// in a script, is not an Enter. The thread ends with the program.
fn stop_on_enter(stop: mpsc::Sender<()>) {
    std::thread::spawn(move || {
        let mut line = String::new();
        if std::io::stdin().read_line(&mut line).is_ok_and(|n| n > 0) {
            println!("stopping");
            let _ = stop.blocking_send(());
        }
    });
}

/// The settings from the command line, the key from the environment and the
/// block list from its file.
fn config(args: Args) -> Result<RecorderConfig, String> {
    let key = std::env::var(KEY_VARIABLE)
        .ok()
        .filter(|key| !key.trim().is_empty())
        .ok_or_else(|| format!("put the API key in the environment variable {KEY_VARIABLE}"))?;
    let out = args.out.unwrap_or_else(repository_fixtures);
    let block_list = match args.block_list {
        Some(path) => BlockList::read(&path).map_err(|error| error.to_string())?,
        None => BlockList::default(),
    };
    Ok(RecorderConfig {
        server: args.server,
        api_key: ApiKey::new(key.trim()),
        engine: args.engine,
        session: args.session,
        out,
        rest: args.rest,
        block_list,
    })
}

/// `tools/fixtures` in the repository this was built from.
fn repository_fixtures() -> PathBuf {
    let crate_folder = Path::new(env!("CARGO_MANIFEST_DIR"));
    crate_folder
        .ancestors()
        .nth(3)
        .unwrap_or(crate_folder)
        .join("tools")
        .join("fixtures")
}

fn print_step(step: Progress) {
    match step {
        Progress::Connected => {
            println!("connected: send the messages of docs/fixtures.md now, then press Enter");
        }
        Progress::Disconnected { reason } => println!("disconnected ({reason}), reconnecting"),
        Progress::OtherEngine { engine } => println!(
            "events of another engine ({}) arrive and are not saved: check --engine",
            format!("{engine:?}").to_uppercase()
        ),
        Progress::Saved { file } => println!("saved {file}"),
        Progress::Refused { file, why } => eprintln!("NOT SAVED {file}: {why}"),
        Progress::NotRecorded { file, why } => eprintln!("not recorded {file}: {why}"),
    }
}

fn finished(summary: &Summary, folder: &Path, check: &str) -> ExitCode {
    println!("{} files written under {}", summary.saved, folder.display());
    println!("next: run `{check}`, then read every file before you commit it");
    if summary.refused > 0 {
        eprintln!(
            "{} files were NOT saved, because they still held the API key or a blocked number",
            summary.refused
        );
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
