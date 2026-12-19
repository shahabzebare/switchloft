//! Records real payloads as scrubbed test fixtures (spec M3-01). A developer
//! tool behind the `recorder` feature; the app is never built with it.
//!
//! [`record`] opens one socket to a WAHA server (`session=*`, the Plan §4.4
//! events) and writes, under `<out>/<engine>/`:
//! - `manifest.json`: engine, WAHA version, tier and capture date, which is
//!   moved back like every time in the files. It is written first, because
//!   `just check-fixtures` checks the folders that have one;
//! - `events/<event>/<NNN>.json`: whole envelopes, at most
//!   [`SAMPLES_PER_KIND`] per event and message kind;
//! - `rest/*.json`, if asked: one response of each endpoint in spec R2, taken
//!   after the events so that it holds the messages just sent.
//!
//! Every value goes through one [`Scrubber`], which also moves every time it
//! keeps back by one random shift per run. Then each file's text is searched
//! for the API key and for the numbers of the local [`BlockList`], and a file
//! with a hit is not written. Media is never downloaded.

pub mod cli;

mod block_list;
mod kind;
mod rest;
mod scrub;

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use waha_types::{Engine, ServerId, Tier, WahaEnvironment};

use crate::client::WsClient;
use crate::config::{ApiKey, DEFAULT_EVENTS, Scope, WsConfig, redacted_base_url};
use crate::envelope::Envelope;
use crate::error::WsError;
use crate::output::{DisconnectReason, WsOutput, WsSignal};
use crate::tap::FrameTap;

use rest::{Rest, RestError};

pub use block_list::{BlockList, BlockListError};
pub use scrub::{NoRandomness, Scrubber};

/// How many samples of one event and message kind are kept (R1).
pub const SAMPLES_PER_KIND: usize = 5;

/// What [`record`] needs. `Debug` prints no key and no number, and the server
/// as [`WsConfig`] does.
#[derive(Clone)]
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

impl fmt::Debug for RecorderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecorderConfig")
            .field("server", &redacted_base_url(&self.server))
            .field("api_key", &self.api_key)
            .field("engine", &self.engine)
            .field("session", &self.session)
            .field("out", &self.out)
            .field("rest", &self.rest)
            .field("block_list", &self.block_list)
            .finish()
    }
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
    /// The key can't be sent in an HTTP header, or TLS can't be set up.
    #[error("can't set up the REST calls: check the API key for odd characters")]
    Rest,
    /// The manifest itself would hold the key or a blocked number, so nothing
    /// can be recorded.
    #[error("can't write manifest.json: {0}")]
    Manifest(Refusal),
    /// No envelope of the engine arrived, so there is nothing to say which
    /// server this is.
    #[error("no event of this engine arrived, so nothing was recorded")]
    NoEvents,
    /// There is no randomness for the time shift, so nothing was recorded.
    #[error(transparent)]
    NoRandomness(#[from] NoRandomness),
    /// A file or folder can't be written.
    #[error("can't write {path}: {source}")]
    Write {
        /// The file or folder.
        path: PathBuf,
        /// Why.
        source: std::io::Error,
    },
}

/// Records one server until `stop` resolves, then the REST responses if
/// `config` asks for them. `report` hears about each step.
///
/// The client reconnects by itself while it records. `/ws` has no replay, so
/// what was sent during a drop is not in the capture.
///
/// # Errors
///
/// [`RecorderError`]. Files written before the error stay, already scrubbed.
pub async fn record(
    config: RecorderConfig,
    stop: impl Future<Output = ()>,
    mut report: impl FnMut(Progress),
) -> Result<Summary, RecorderError> {
    let folder = config.out.join(engine_folder(config.engine)?);
    let rest = if config.rest {
        Some(Rest::new(&config.server, &config.api_key)?.ok_or(RecorderError::Rest)?)
    } else {
        None
    };
    check_unused(&folder).await?;
    let scrubber = Scrubber::new()?;
    let (tap, mut frames) = FrameTap::new();
    let socket = WsConfig::new(
        ServerId::new(),
        config.server.clone(),
        config.api_key.clone(),
        Scope::AllSessions,
    );
    let (handle, mut outputs) = WsClient::spawn_with_tap(socket, tap)?;
    let mut capture = Capture::new(config, folder, scrubber);

    tokio::pin!(stop);
    let mut was_connected = false;
    loop {
        let output = tokio::select! {
            biased;
            () = &mut stop => break,
            output = outputs.recv() => output,
        };
        match output {
            Some(WsOutput::Event(envelope)) => {
                // The tap sent this event's frame first.
                if let Ok(frame) = frames.try_recv() {
                    capture.event(&envelope, &frame, &mut report).await?;
                }
            }
            Some(WsOutput::Signal(WsSignal::Disconnected { reason, .. })) => {
                let refused = matches!(
                    reason,
                    DisconnectReason::Unauthorized | DisconnectReason::Forbidden
                );
                if refused && !was_connected {
                    return Err(RecorderError::Unauthorized);
                }
                let reason = reason.to_string();
                report(Progress::Disconnected { reason });
            }
            Some(WsOutput::Signal(WsSignal::Connected { .. } | WsSignal::Reconnected { .. })) => {
                was_connected = true;
                report(Progress::Connected);
            }
            // The client only ends with its handle, which is still here.
            None => break,
        }
    }
    handle.shutdown().await;
    // What had arrived when `stop` resolved.
    while let Some(output) = outputs.recv().await {
        if let WsOutput::Event(envelope) = output
            && let Ok(frame) = frames.try_recv()
        {
            capture.event(&envelope, &frame, &mut report).await?;
        }
    }

    // Only a saved envelope says which session and server this is.
    let Some(session) = capture.session.clone() else {
        return Err(RecorderError::NoEvents);
    };
    if let Some(rest) = rest {
        capture.rest(&rest, &session, &mut report).await?;
    }
    Ok(capture.summary)
}

/// One run: what was saved so far, and the scrubber all of it went through.
struct Capture {
    config: RecorderConfig,
    /// `<out>/<engine>`.
    folder: PathBuf,
    scrubber: Scrubber,
    /// Saved samples per event and kind.
    samples: HashMap<(String, String), usize>,
    /// Saved files per event, for their numbers.
    files: HashMap<String, usize>,
    /// The session of the first saved envelope. `None` until the manifest is
    /// written.
    session: Option<String>,
    summary: Summary,
}

impl Capture {
    fn new(config: RecorderConfig, folder: PathBuf, scrubber: Scrubber) -> Self {
        Self {
            config,
            folder,
            scrubber,
            samples: HashMap::new(),
            files: HashMap::new(),
            session: None,
            summary: Summary::default(),
        }
    }

    /// Saves one envelope, if it is of the right engine and session and its
    /// kind has room. `frame` is the envelope as the server sent it.
    async fn event(
        &mut self,
        envelope: &Envelope,
        frame: &str,
        report: &mut impl FnMut(Progress),
    ) -> Result<(), RecorderError> {
        let engine = envelope.engine.unwrap_or_default();
        if engine != self.config.engine {
            if self.summary.other_engine == 0 {
                report(Progress::OtherEngine { engine });
            }
            self.summary.other_engine += 1;
            return Ok(());
        }
        let chosen = self.config.session.as_ref();
        if chosen.is_some_and(|session| *session != envelope.session)
            // Event names become folders, so only the subscribed ones do.
            || !DEFAULT_EVENTS.contains(&envelope.event.as_str())
        {
            return Ok(());
        }
        let Ok(value) = serde_json::from_str::<Value>(frame) else {
            return Ok(());
        };
        if self.session.is_none() {
            let Some(environment) = &envelope.environment else {
                return Ok(());
            };
            self.manifest(environment, envelope.timestamp, report)
                .await?;
            self.session = Some(envelope.session.clone());
        }
        let kind = kind::sample_kind(
            &envelope.event,
            value.get("payload").unwrap_or(&Value::Null),
        );
        let key = (envelope.event.clone(), kind);
        if self.samples.get(&key).copied().unwrap_or(0) >= SAMPLES_PER_KIND {
            return Ok(());
        }
        let number = self.files.get(&envelope.event).copied().unwrap_or(0) + 1;
        let file = format!("events/{}/{number:03}.json", envelope.event);
        let scrubbed = self.scrubber.scrub(value);
        if self.save(file, &scrubbed, report).await?.is_ok() {
            *self.samples.entry(key).or_default() += 1;
            self.files.insert(envelope.event.clone(), number);
        }
        Ok(())
    }

    /// Writes `manifest.json` (R4). The date is the first envelope's, moved
    /// back like every time in the files; `unknown` if it isn't one.
    async fn manifest(
        &mut self,
        environment: &WahaEnvironment,
        timestamp: i64,
        report: &mut impl FnMut(Progress),
    ) -> Result<(), RecorderError> {
        // Only a CalVer version: any other text could be anything.
        let version = environment.version.as_deref();
        let captured = self.scrubber.millis(timestamp);
        let manifest = json!({
            "engine": engine_name(self.config.engine),
            "version": version.filter(|text| scrub::is_version(text)).unwrap_or("unknown"),
            "tier": match environment.tier {
                Tier::Core => "CORE",
                Tier::Plus => "PLUS",
                Tier::Unknown => "unknown",
            },
            "captured": captured.map_or_else(|| "unknown".to_owned(), utc_date),
        });
        self.save("manifest.json".to_owned(), &manifest, report)
            .await?
            .map_err(RecorderError::Manifest)
    }

    /// The REST responses (R2), of the newest direct chat and group in the
    /// overview. A failed call costs its own file only.
    async fn rest(
        &mut self,
        rest: &Rest,
        session: &str,
        report: &mut impl FnMut(Progress),
    ) -> Result<(), RecorderError> {
        const LIMIT: (&str, &str) = ("limit", "20");
        const MERGE: (&str, &str) = ("merge", "true");
        let messages = [LIMIT, ("downloadMedia", "false"), MERGE];

        let chats = ["api", session, "chats", "overview"];
        let overview = rest.get(&chats, &[LIMIT, MERGE]).await;
        let direct = newest_chat(&overview, &["@c.us", "@lid"]);
        let group = newest_chat(&overview, &["@g.us"]);
        self.response("chats-overview", overview, report).await?;

        match &direct {
            Some(chat) => {
                let path = ["api", session, "chats", chat, "messages"];
                let found = rest.get(&path, &messages).await;
                self.response("messages-direct", found, report).await?;
            }
            None => not_recorded("messages-direct", "no direct chat in the overview", report),
        }
        match &group {
            Some(group) => {
                let path = ["api", session, "chats", group, "messages"];
                let found = rest.get(&path, &messages).await;
                self.response("messages-group", found, report).await?;
                let path = ["api", session, "groups", group];
                let found = rest.get(&path, &[]).await;
                self.response("group", found, report).await?;
                let path = ["api", session, "groups", group, "participants", "v2"];
                let found = rest.get(&path, &[]).await;
                self.response("group-participants-v2", found, report)
                    .await?;
            }
            None => {
                for name in ["messages-group", "group", "group-participants-v2"] {
                    not_recorded(name, "no group in the overview", report);
                }
            }
        }
        let contacts = rest
            .get(&["api", "contacts", "all"], &[("session", session), LIMIT])
            .await;
        self.response("contacts-all", contacts, report).await?;
        let lids = rest.get(&["api", session, "lids"], &[LIMIT]).await;
        self.response("lids", lids, report).await
    }

    async fn response(
        &mut self,
        name: &str,
        response: Result<Value, RestError>,
        report: &mut impl FnMut(Progress),
    ) -> Result<(), RecorderError> {
        match response {
            Ok(value) => {
                let scrubbed = self.scrubber.scrub(value);
                // A refusal is reported and counted; the others go on.
                let _ = self.save(rest_file(name), &scrubbed, report).await?;
            }
            Err(error) => not_recorded(name, &error.to_string(), report),
        }
        Ok(())
    }

    /// Writes a scrubbed value, unless its text holds the key or a blocked
    /// number: then it says why.
    async fn save(
        &mut self,
        file: String,
        scrubbed: &Value,
        report: &mut impl FnMut(Progress),
    ) -> Result<Result<(), Refusal>, RecorderError> {
        let text = format!("{scrubbed:#}\n");
        let refusal = if holds_key(&text, &self.config.api_key) {
            Some(Refusal::ApiKey)
        } else if self.config.block_list.matches(&text) {
            Some(Refusal::BlockedNumber)
        } else {
            None
        };
        if let Some(why) = refusal {
            self.summary.refused += 1;
            report(Progress::Refused { file, why });
            return Ok(Err(why));
        }
        write(self.folder.join(&file), text).await?;
        self.summary.saved += 1;
        report(Progress::Saved { file });
        Ok(Ok(()))
    }
}

fn rest_file(name: &str) -> String {
    format!("rest/{name}.json")
}

fn not_recorded(name: &str, why: &str, report: &mut impl FnMut(Progress)) {
    report(Progress::NotRecorded {
        file: rest_file(name),
        why: why.to_owned(),
    });
}

/// The first chat of an overview whose id ends like one of `suffixes`. The
/// overview lists the newest chat first (research receiving §5.1).
fn newest_chat(overview: &Result<Value, RestError>, suffixes: &[&str]) -> Option<String> {
    overview
        .as_ref()
        .ok()?
        .as_array()?
        .iter()
        .filter_map(|chat| chat.get("id")?.as_str())
        .find(|id| suffixes.iter().any(|suffix| id.ends_with(suffix)))
        .map(str::to_owned)
}

/// Whether `text` holds the key as it is, as JSON writes it or as a URL does.
fn holds_key(text: &str, key: &ApiKey) -> bool {
    let key = key.expose();
    if key.is_empty() {
        return false;
    }
    let json = Value::from(key).to_string();
    text.contains(key)
        || text.contains(json.trim_matches('"'))
        || text
            .to_ascii_lowercase()
            .contains(&crate::url::encode(key).to_ascii_lowercase())
}

/// Refuses a folder that already has a capture.
async fn check_unused(folder: &Path) -> Result<(), RecorderError> {
    let path = folder.to_owned();
    let used = blocking(folder, move || {
        Ok(["manifest.json", "events", "rest"]
            .iter()
            .any(|name| path.join(name).exists()))
    })
    .await?;
    if used {
        return Err(RecorderError::AlreadyRecorded(folder.to_owned()));
    }
    Ok(())
}

async fn write(path: PathBuf, text: String) -> Result<(), RecorderError> {
    let target = path.clone();
    blocking(&path, move || {
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder)?;
        }
        std::fs::write(&target, text)
    })
    .await
}

/// Runs file work off the async runtime.
async fn blocking<T: Send + 'static>(
    path: &Path,
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, RecorderError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(std::io::Error::other(error)))
        .map_err(|source| RecorderError::Write {
            path: path.to_owned(),
            source,
        })
}

/// The engine's folder under `tools/fixtures/`.
fn engine_folder(engine: Engine) -> Result<String, RecorderError> {
    match engine {
        Engine::Unknown => Err(RecorderError::UnknownEngine),
        known => Ok(engine_name(known).to_ascii_lowercase()),
    }
}

/// The name WAHA uses.
fn engine_name(engine: Engine) -> &'static str {
    match engine {
        Engine::Webjs => "WEBJS",
        Engine::Wpp => "WPP",
        Engine::Noweb => "NOWEB",
        Engine::Gows => "GOWS",
        Engine::Unknown => "unknown",
    }
}

/// The UTC date of a Unix time in milliseconds, as `YYYY-MM-DD` (the
/// Gregorian calendar: 146,097 days in 400 years, counted from a March).
fn utc_date(ms: i64) -> String {
    const DAY_MS: i64 = 86_400_000;
    const ERA_DAYS: i64 = 146_097;
    // Days from 0000-03-01 to 1970-01-01.
    const EPOCH: i64 = 719_468;
    let days = ms.div_euclid(DAY_MS) + EPOCH;
    let era = days.div_euclid(ERA_DAYS);
    let day_of_era = days.rem_euclid(ERA_DAYS);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let march_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * march_month + 2) / 5 + 1;
    let month = if march_month < 10 {
        march_month + 3
    } else {
        march_month - 9
    };
    let year = era * 400 + year_of_era + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Logs;
    use scrub::TimeShift;

    /// A shift that is easy to look for: 123,456,789 seconds, which is 1,428
    /// days and 77,589 seconds.
    fn shift() -> TimeShift {
        let shift = TimeShift::from_draw(88_896_789);
        assert_eq!(shift.seconds(), 123_456_789);
        shift
    }

    /// A folder for one test, removed at the end.
    struct Folder(PathBuf);

    impl Folder {
        fn new(test: &str) -> Self {
            let name = format!("switchloft-capture-{}-{test}", std::process::id());
            let path = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&path);
            Self(path)
        }

        fn json(&self, file: &str) -> Value {
            let text = std::fs::read_to_string(self.0.join("gows").join(file)).expect("the file");
            serde_json::from_str(&text).expect("JSON")
        }

        /// Every file under it, as `(path under it, text)`.
        fn files(&self) -> Vec<(String, String)> {
            fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
                for entry in std::fs::read_dir(dir).expect("the folder") {
                    let path = entry.expect("an entry").path();
                    if path.is_dir() {
                        walk(root, &path, out);
                    } else {
                        let text = std::fs::read_to_string(&path).expect("text");
                        let name = path.strip_prefix(root).expect("under the root");
                        out.push((name.display().to_string(), text));
                    }
                }
            }
            let mut out = Vec::new();
            walk(&self.0, &self.0, &mut out);
            out
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn config(out: &Path) -> RecorderConfig {
        RecorderConfig {
            server: "https://h".to_owned(),
            api_key: ApiKey::new("s3cr3t"),
            engine: Engine::Gows,
            session: None,
            out: out.to_owned(),
            rest: false,
            block_list: BlockList::default(),
        }
    }

    /// A GOWS envelope of `event` sent at `ms`, with its environment.
    fn envelope(event: &str, ms: i64, payload: Value) -> Value {
        json!({
            "id": format!("evt_{ms:0>26}"), "timestamp": ms,
            "event": event, "session": "default", "engine": "GOWS", "payload": payload,
            "environment": { "version": "2026.10.1", "engine": "GOWS", "tier": "CORE" },
        })
    }

    /// Lets `capture` see `envelope`, as `record` does.
    async fn feed(capture: &mut Capture, envelope: &Value, report: &mut impl FnMut(Progress)) {
        let frame = envelope.to_string();
        let decoded = crate::envelope::decode(&frame).unwrap_or_else(|e| panic!("{}", e.as_str()));
        capture
            .event(&decoded, &frame, report)
            .await
            .expect("the files are written");
    }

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

    /// Only the manifest needs `environment`. An envelope without one is
    /// kept once the manifest is there, and never starts a capture.
    #[tokio::test]
    async fn an_envelope_without_an_environment_is_kept_after_the_manifest() {
        let folder = Folder::new("environment");
        let out = folder.0.clone();
        let scrubber = Scrubber::with_shift(shift());
        let mut capture = Capture::new(config(&out), out.join("gows"), scrubber);
        let mut steps = Vec::new();
        let bare = json!({
            "id": "evt_1", "timestamp": 1_767_225_600_000_i64, "event": "chat.archive",
            "session": "default", "engine": "GOWS", "payload": { "id": "1@c.us", "archived": true },
        });
        let mut whole = bare.clone();
        whole["environment"] = json!({ "version": "2026.10.1", "engine": "GOWS", "tier": "CORE" });
        for envelope in [&bare, &whole, &bare] {
            let frame = envelope.to_string();
            let decoded =
                crate::envelope::decode(&frame).unwrap_or_else(|e| panic!("{}", e.as_str()));
            capture
                .event(&decoded, &frame, &mut |step| steps.push(step))
                .await
                .expect("the files are written");
        }
        let files: Vec<Progress> = [
            "manifest.json",
            "events/chat.archive/001.json",
            "events/chat.archive/002.json",
        ]
        .map(|file| Progress::Saved {
            file: file.to_owned(),
        })
        .to_vec();
        assert_eq!(steps, files);
    }

    /// R4: the capture date is the first saved event's, moved back by the
    /// run's shift like every time in the files.
    #[tokio::test]
    async fn the_manifest_date_moves_back_with_the_times() {
        let folder = Folder::new("manifest-date");
        let scrubber = Scrubber::with_shift(shift());
        let mut capture = Capture::new(config(&folder.0), folder.0.join("gows"), scrubber);
        // 2026-12-16, 09:17:05 UTC.
        let real = 1_797_463_025_000_i64;
        let status = json!({ "name": "default", "status": "WORKING" });
        feed(
            &mut capture,
            &envelope("session.status", real, status),
            &mut |_| {},
        )
        .await;
        let moved = real - shift().seconds() * 1000;
        assert_eq!(utc_date(moved), "2023-01-18");
        let manifest = folder.json("manifest.json");
        assert_eq!(manifest["captured"], json!("2023-01-18"), "{manifest}");
        let event = folder.json("events/session.status/001.json");
        assert_eq!(event["timestamp"], json!(moved), "{event}");
    }

    /// A first event whose time the shift moves before 2009 gives no date.
    /// `1970-01-01`, the date of 0, would look like a number to the check.
    #[tokio::test]
    async fn a_manifest_without_a_time_has_no_date() {
        let folder = Folder::new("manifest-unknown");
        let scrubber = Scrubber::with_shift(shift());
        let mut capture = Capture::new(config(&folder.0), folder.0.join("gows"), scrubber);
        // 2009-02-01.
        let early = 1_233_446_400_000_i64;
        let status = json!({ "name": "default", "status": "WORKING" });
        feed(
            &mut capture,
            &envelope("session.status", early, status),
            &mut |_| {},
        )
        .await;
        let manifest = folder.json("manifest.json");
        assert_eq!(manifest["captured"], json!("unknown"), "{manifest}");
    }

    /// The shift is never shown: not in a file, a file name, a step the
    /// command line prints, an error, a log line or a `Debug`. The test's
    /// shift is fixed, so this runs the same every time.
    #[tokio::test(flavor = "current_thread")]
    async fn the_shift_is_never_printed_or_written() {
        let (logs, _guard) = Logs::capture();
        let folder = Folder::new("shift");
        let real = 1_767_225_643_i64;
        let mut config = config(&folder.0);
        // The second message's moved time is blocked: a refusal is printed too.
        let blocked = real + 7 - shift().seconds();
        config.block_list = BlockList::parse(&blocked.to_string()).expect("a list");
        let mut capture =
            Capture::new(config, folder.0.join("gows"), Scrubber::with_shift(shift()));
        let mut steps = Vec::new();
        let mut report = |step: Progress| steps.push(step);
        for (n, time) in [real, real + 7].into_iter().enumerate() {
            let message = json!({
                "id": format!("false_11111111111@c.us_3EB00000000000AAA00{n}"), "timestamp": time,
                "from": "11111111111@c.us", "fromMe": false, "body": "Hi", "ack": 2,
                "_data": { "Info": { "Timestamp": time, "lastSeen": time - 60 } },
            });
            feed(
                &mut capture,
                &envelope("message.any", time * 1000, message),
                &mut report,
            )
            .await;
        }
        let overview = json!([{
            "id": "11111111111@c.us", "conversationTimestamp": real,
            "lastMessage": { "timestamp": real, "timestampMs": real * 1000 },
        }]);
        for (name, response) in [
            ("chats-overview", Ok(overview)),
            ("lids", Err(RestError::Status(500))),
        ] {
            capture
                .response(name, response, &mut report)
                .await
                .expect("written");
        }
        assert!(
            steps
                .iter()
                .any(|step| matches!(step, Progress::Refused { .. })),
            "{steps:?}"
        );
        let mut shown: Vec<String> = steps.iter().map(|step| format!("{step:?}")).collect();
        for step in &steps {
            if let Progress::Refused { why, .. } = step {
                shown.push(why.to_string());
            }
        }
        for (path, text) in folder.files() {
            shown.extend([path, text]);
        }
        shown.push(format!("{:?}", capture.scrubber));
        shown.push(format!("{:?}", shift()));
        let error = RecorderError::from(NoRandomness);
        shown.extend([error.to_string(), format!("{error:?}")]);
        // A log line's own time could hold the digits by chance: none may be
        // written at all.
        assert_eq!(logs.text(), "");
        let shown = shown.join("\n");
        let moved = folder.json("events/message.any/001.json")["timestamp"].clone();
        assert_eq!(
            moved,
            json!((real - shift().seconds()) * 1000),
            "the shift was applied"
        );
        // The shift in seconds (and so in milliseconds), and its days and seconds.
        for part in ["123456789", "1428", "77589"] {
            assert!(!shown.contains(part), "{part} is shown: {shown}");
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
