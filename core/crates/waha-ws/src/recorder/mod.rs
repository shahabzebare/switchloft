//! Records real payloads as scrubbed test fixtures (spec M3-01). A developer
//! tool behind the `recorder` feature; the app is never built with it.

pub mod cli;

mod block_list;
mod kind;
mod scrub;

use std::future::Future;
use std::path::PathBuf;

use waha_types::Engine;

use crate::config::ApiKey;
use crate::error::WsError;

pub use block_list::{BlockList, BlockListError};
pub use scrub::Scrubber;

/// How many samples of one event and message kind are kept (R1).
pub const SAMPLES_PER_KIND: usize = 5;

/// What [`record`] needs. `Debug` prints the key as `***`.
#[derive(Debug, Clone)]
pub struct RecorderConfig {
    /// The server's base URL, as in [`crate::WsConfig::base_url`].
    pub server: String,
    /// The API key.
    pub api_key: ApiKey,
    /// The engine to record. Envelopes of another engine are not saved.
    pub engine: Engine,
    /// Save only this session's envelopes, and use it for the REST calls.
    /// `None` saves every session's and uses the first one seen.
    pub session: Option<String>,
    /// The fixtures folder; files go to `<out>/<engine>/`.
    pub out: PathBuf,
    /// Also record the REST responses (R2).
    pub rest: bool,
    /// Numbers no file may contain (R5).
    pub block_list: BlockList,
}

/// What happened, for the command line to print. Nothing here holds a
/// message, a name, a number or the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Progress {
    /// The socket is open: the capture can start.
    Connected,
    /// The socket dropped; the client reconnects by itself.
    Disconnected {
        /// Why.
        reason: String,
    },
    /// Envelopes of another engine arrive and are not saved. Reported once.
    OtherEngine {
        /// That engine.
        engine: Engine,
    },
    /// A file was written.
    Saved {
        /// Its path under `<out>/<engine>/`, with `/`.
        file: String,
    },
    /// A file was not written, because it would have leaked something.
    Refused {
        /// Its path under `<out>/<engine>/`, with `/`.
        file: String,
        /// Why.
        why: Refusal,
    },
    /// A REST response could not be recorded.
    NotRecorded {
        /// The file it would have been.
        file: String,
        /// Why.
        why: String,
    },
}

/// Why a scrubbed file was still not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// It holds the API key.
    #[error("it contains the API key")]
    ApiKey,
    /// It holds a number from the block list.
    #[error("it contains a number from the block list")]
    BlockedNumber,
}

/// What a finished run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// Files written, the manifest included.
    pub saved: usize,
    /// Files not written because of a [`Refusal`].
    pub refused: usize,
    /// Envelopes of another engine, which were not saved.
    pub other_engine: usize,
}

/// Why a run failed.
#[derive(Debug, thiserror::Error)]
pub enum RecorderError {
    /// The server URL or another setting can't be used.
    #[error(transparent)]
    Config(#[from] WsError),
    /// The engine is [`Engine::Unknown`].
    #[error("unknown engine: use WEBJS, NOWEB, GOWS or WPP")]
    UnknownEngine,
    /// The folder already has a capture. One run maps every number the same
    /// way, so two runs must not mix.
    #[error("{0} already has a capture: delete it to record again")]
    AlreadyRecorded(PathBuf),
    /// The server refused the key.
    #[error("the server refused the API key")]
    Unauthorized,
    /// No envelope of the engine arrived, so there is nothing to say which
    /// server this is.
    #[error("no event of this engine arrived, so nothing was recorded")]
    NoEvents,
    /// A file or folder can't be written.
    #[error("can't write {path}: {source}")]
    Write {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
}

/// Records one server until `stop` resolves.
///
/// # Errors
///
/// [`RecorderError`].
pub async fn record(
    _config: RecorderConfig,
    _stop: impl Future<Output = ()>,
    _report: impl FnMut(Progress),
) -> Result<Summary, RecorderError> {
    Ok(Summary::default())
}

/// The UTC date of a Unix time in milliseconds, as `YYYY-MM-DD`.
fn utc_date(_ms: i64) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_utc_calendar_dates() {
        for (ms, date) in [
            (0, "1970-01-01"),
            (951_782_400_000, "2000-02-29"),
            (1_767_225_599_999, "2025-12-31"),
            (1_767_225_600_000, "2026-01-01"),
            (1_797_463_025_000, "2026-12-16"),
            (-1, "1969-12-31"),
        ] {
            assert_eq!(utc_date(ms), date, "{ms}");
        }
    }

    #[test]
    fn debug_output_hides_the_key_and_the_blocked_numbers() {
        let config = RecorderConfig {
            server: "https://h".to_owned(),
            api_key: ApiKey::new("s3cr3t"),
            engine: Engine::Gows,
            session: None,
            out: PathBuf::from("out"),
            rest: true,
            block_list: BlockList::parse("12025550143").expect("a list"),
        };
        let printed = format!("{config:?}");
        assert!(
            !printed.contains("s3cr3t") && !printed.contains("555"),
            "{printed}"
        );
        assert!(
            printed.contains("***") && printed.contains("1 numbers"),
            "{printed}"
        );
    }
}
