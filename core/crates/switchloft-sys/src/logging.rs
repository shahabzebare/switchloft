//! Structured logs to rotating files, with API keys scrubbed (spec M1-02).
//!
//! [`init`] installs one global `tracing` subscriber for the whole process:
//! - a rolling file appender writes `switchloft.<YYYY-MM-DD>.log` into
//!   [`LogConfig::logs_dir`] and starts a new file every UTC day;
//! - only the newest [`LogConfig::max_files`] log files are kept (7 by
//!   default). Older ones are deleted at startup and at each rotation, by the
//!   date in their names. The current file is never deleted, and files dated
//!   after it (from a clock that ran fast) go first;
//! - lines are plain text, one event per line: a UTC timestamp, the level,
//!   the span scope with its fields, the target, the message and the fields;
//! - the default filter is `info` for `switchloft_*` and `waha_*` targets and
//!   `warn` for everything else. [`LOG_ENV_VAR`] (`SWITCHLOFT_LOG`, in
//!   `EnvFilter` syntax) replaces it. An invalid value falls back to the
//!   default with a warning. A bare word that isn't a level (a typo such as
//!   `dbug`) is a valid target filter in that syntax, so it gives no warning;
//! - [`init`]'s own setup warnings always get through: they are logged at
//!   `warn` under the target `switchloft_sys::logging::setup`, which nothing
//!   else uses, and every filter (the default, any [`LOG_ENV_VAR`] value and
//!   the fallback, at any [`LogConfig::level`]) lets that one target through
//!   at `warn`. The rest of the filter is left as it was;
//! - only `tracing` events are captured. Crates that log through the `log`
//!   facade instead (for example tungstenite, reqwest or rustls) are not
//!   bridged, so their records never reach these sinks at any level, even
//!   with `SWITCHLOFT_LOG=debug`;
//! - writes go through a non-blocking writer on its own thread, so logging
//!   never blocks a Tokio worker on disk I/O. [`LogGuard`] flushes on drop.
//!
//! Every formatted event passes through [`waha_types::redact::scrub`] before
//! it reaches any sink (the file and, when [`LogConfig::stderr`] is set,
//! stderr). Line breaks inside an event are then escaped (LF and CR as `\n`
//! and `\r`; VT, FF, NEL, U+2028 and the other line breaks as `\u{..}`), so
//! one event is always one line and a message can't forge another line.
//!
//! The scrubber is defence in depth. Code must still never log an API key, a
//! passphrase, message bodies or whole session configs (proxy passwords, HMAC
//! keys). Logs are local only: there is no telemetry (Plan §8).
//!
//! If the logs folder can't be created or written, [`init`] logs to stderr
//! only and reports [`LogWarning::FileLoggingUnavailable`]; it never fails app
//! start for that. A second call returns [`LogInitError::AlreadyInitialized`]
//! and keeps the first subscriber.
//!
//! [`init`] does a little blocking file I/O (it creates the folder, opens the
//! file and prunes old ones), so call it before the async runtime starts work,
//! or from `spawn_blocking`.

use std::borrow::Cow;
use std::env::VarError;
use std::fs;
use std::io::{self, Write};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::{Level, Metadata, Subscriber};
use tracing_appender::non_blocking::{NonBlocking, NonBlockingBuilder, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::fmt::{self, MakeWriter};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{EnvFilter, Registry};
use waha_types::redact::scrub;

/// The environment variable that replaces the default filter. It uses
/// `EnvFilter` syntax, for example `debug` or `switchloft_core=trace,warn`.
pub const LOG_ENV_VAR: &str = "SWITCHLOFT_LOG";

/// How many log files are kept by default (spec R5).
pub const DEFAULT_MAX_FILES: NonZeroUsize = match NonZeroUsize::new(7) {
    Some(n) => n,
    // Evaluated at compile time: a zero literal fails the build.
    None => panic!("DEFAULT_MAX_FILES must be non-zero"),
};

/// Log file names are `switchloft.<stamp>.log`.
const FILE_PREFIX: &str = "switchloft";
const FILE_SUFFIX: &str = "log";
/// The name of the threads that write log lines.
const WRITER_THREAD: &str = "switchloft-log";
const SECS_PER_HOUR: u64 = 3_600;
const SECS_PER_DAY: u64 = 86_400;

/// Set by an [`init`] call before it does anything else, and kept once that
/// call installs logging. Cleared again when another global subscriber is
/// already installed, because Switchloft logging was then never installed.
static INITIALIZED: AtomicBool = AtomicBool::new(false);

/// How often a new log file starts. Periods are UTC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum LogRotation {
    /// One file per UTC day: `switchloft.YYYY-MM-DD.log` (the default).
    #[default]
    Daily,
    /// One file per UTC hour: `switchloft.YYYY-MM-DD-HH.log`.
    Hourly,
}

/// Settings for [`init`]. Start from [`LogConfig::new`] and chain the
/// `with_*` methods for the settings you need (or set the fields). The struct
/// is `#[non_exhaustive]`, so other crates can't write it as a struct
/// literal, and adding a setting later doesn't break callers.
///
/// # Examples
///
/// ```
/// use switchloft_sys::logging::LogConfig;
/// use tracing::Level;
///
/// let config = LogConfig::new("/path/to/logs")
///     .with_level(Level::DEBUG)
///     .with_stderr(true);
/// assert_eq!(config.level, Level::DEBUG);
/// assert!(config.stderr);
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct LogConfig {
    /// The folder for the log files. It is created if it doesn't exist.
    pub logs_dir: PathBuf,
    /// The most verbose level logged for Switchloft's own crates
    /// (`switchloft_*` and `waha_*`). Other crates log `warn` and above.
    /// [`LOG_ENV_VAR`] replaces the whole filter.
    pub level: Level,
    /// Also write every line to stderr.
    pub stderr: bool,
    /// How often a new file starts.
    pub rotation: LogRotation,
    /// How many log files to keep, counting the current one.
    pub max_files: NonZeroUsize,
}

impl LogConfig {
    /// Default settings for `logs_dir`: `info`, no stderr, daily files, 7 kept.
    pub fn new(logs_dir: impl Into<PathBuf>) -> Self {
        Self {
            logs_dir: logs_dir.into(),
            level: Level::INFO,
            stderr: false,
            rotation: LogRotation::Daily,
            max_files: DEFAULT_MAX_FILES,
        }
    }

    /// Returns these settings with [`LogConfig::level`] set to `level`.
    #[must_use]
    pub fn with_level(mut self, level: Level) -> Self {
        self.level = level;
        self
    }

    /// Returns these settings with [`LogConfig::stderr`] set to `stderr`.
    #[must_use]
    pub fn with_stderr(mut self, stderr: bool) -> Self {
        self.stderr = stderr;
        self
    }

    /// Returns these settings with [`LogConfig::rotation`] set to `rotation`.
    #[must_use]
    pub fn with_rotation(mut self, rotation: LogRotation) -> Self {
        self.rotation = rotation;
        self
    }

    /// Returns these settings with [`LogConfig::max_files`] set to `max_files`.
    #[must_use]
    pub fn with_max_files(mut self, max_files: NonZeroUsize) -> Self {
        self.max_files = max_files;
        self
    }
}

/// Keeps logging alive. Dropping it flushes the lines still queued and stops
/// the writer threads, so hold it until the app exits.
#[must_use = "dropping the guard stops file logging; keep it until the app exits"]
#[derive(Debug)]
pub struct LogGuard {
    /// On drop, each waits (up to 1 s) for its writer thread to write every
    /// line queued so far; the thread is not joined.
    _workers: Vec<WorkerGuard>,
    warnings: Vec<LogWarning>,
}

impl LogGuard {
    /// Problems [`init`] worked around. Each one was also logged at `warn`
    /// under the target `switchloft_sys::logging::setup`, which every filter
    /// lets through.
    pub fn warnings(&self) -> &[LogWarning] {
        &self.warnings
    }
}

/// A problem that [`init`] worked around without failing app start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LogWarning {
    /// The logs folder can't be created or written, so logs go to stderr only.
    #[error("cannot write log files in {}: {reason}; logging to stderr only", logs_dir.display())]
    FileLoggingUnavailable {
        /// The folder from [`LogConfig::logs_dir`].
        logs_dir: PathBuf,
        /// Why it failed.
        reason: String,
    },
    /// [`LOG_ENV_VAR`] isn't a valid filter, so the default filter is used.
    #[error("{LOG_ENV_VAR} is not a valid filter ({reason}); using the default filter")]
    InvalidFilter {
        /// Why it was rejected.
        reason: String,
    },
    /// Old log files could not all be deleted at startup. The next rotation
    /// tries again.
    #[error("cannot delete old log files in {}: {reason}", logs_dir.display())]
    PruneFailed {
        /// The folder from [`LogConfig::logs_dir`].
        logs_dir: PathBuf,
        /// Why it failed.
        reason: String,
    },
}

/// Why [`init`] did not install logging.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum LogInitError {
    /// [`init`] already ran in this process; the first setup stays.
    #[error("logging is already initialized")]
    AlreadyInitialized,
    /// Something else installed a global `tracing` subscriber first.
    #[error("another global tracing subscriber is already installed")]
    GlobalSubscriberAlreadySet,
}

/// Installs the global subscriber described in the module docs and returns
/// the guard that keeps it writing.
///
/// Problems with the logs folder or [`LOG_ENV_VAR`] never fail: they are
/// returned in [`LogGuard::warnings`] and logged at `warn` under the target
/// `switchloft_sys::logging::setup`, with the message `logging setup
/// degraded` and the warning text in the `warning` field. Every filter lets
/// that target through at `warn`, whatever [`LogConfig::level`] or
/// [`LOG_ENV_VAR`] says, so these lines are never hidden.
///
/// # Errors
///
/// - [`LogInitError::AlreadyInitialized`] if `init` already installed logging
///   in this process, or another call is running. It touches nothing.
/// - [`LogInitError::GlobalSubscriberAlreadySet`] if other code installed a
///   global subscriber first. It touches nothing, and a later call returns
///   the same error. A scoped subscriber (`tracing::subscriber::with_default`
///   or `set_default`) is not a global one and doesn't stop `init`.
///
/// Neither error replaces the subscriber already in place.
///
/// # Panics
///
/// If the OS refuses to start a log writer thread (tracing-appender's
/// `NonBlockingBuilder::finish` panics then). The subscriber is already
/// installed at that point, so logging stays on but writes nowhere, and a
/// later call returns [`LogInitError::AlreadyInitialized`]. A caller across
/// an FFI boundary (the bridge) must not let the panic unwind through it.
///
/// The subscriber is installed before the sinks open, so that a failure to
/// install it leaves the logs folder alone. Lines that other threads log in
/// the moment between the two are dropped.
pub fn init(config: LogConfig) -> Result<LogGuard, LogInitError> {
    // First, so a second call has no side effects at all.
    if INITIALIZED.swap(true, Ordering::SeqCst) {
        return Err(LogInitError::AlreadyInitialized);
    }

    let (filter, filter_warning) = filter_from_env(config.level);
    let sinks = Arc::new(OnceLock::new());
    let subscriber = Registry::default()
        .with(filter)
        .with(fmt_layer(ScrubMakeWriter::new(LateSinks(Arc::clone(
            &sinks,
        )))));
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        INITIALIZED.store(false, Ordering::SeqCst);
        return Err(LogInitError::GlobalSubscriberAlreadySet);
    }

    let mut warnings: Vec<LogWarning> = filter_warning.into_iter().collect();
    let mut workers = Vec::new();
    let file = match open_file_sink(&config, SystemClock) {
        Ok((writer, prune_warning)) => {
            warnings.extend(prune_warning);
            let (writer, worker) = non_blocking(writer);
            workers.push(worker);
            Some(writer)
        }
        Err(warning) => {
            warnings.push(warning);
            None
        }
    };
    // Without a file, stderr is the only sink, whatever `stderr` says.
    let stderr = (config.stderr || file.is_none()).then(|| {
        let (writer, worker) = non_blocking(io::stderr());
        workers.push(worker);
        writer
    });

    // Only this call fills the slot (`INITIALIZED` admits one), so `set`
    // can't find it full.
    let _ = sinks.set(Sinks { file, stderr });

    for warning in &warnings {
        tracing::warn!(target: SETUP_TARGET, warning = %warning, "logging setup degraded");
    }
    Ok(LogGuard {
        _workers: workers,
        warnings,
    })
}

/// Reads [`LOG_ENV_VAR`] and builds the filter.
fn filter_from_env(level: Level) -> (EnvFilter, Option<LogWarning>) {
    match std::env::var(LOG_ENV_VAR) {
        Ok(value) => build_filter(Some(&value), level),
        Err(VarError::NotPresent) => build_filter(None, level),
        Err(VarError::NotUnicode(_)) => {
            let (filter, _) = build_filter(None, level);
            let warning = LogWarning::InvalidFilter {
                reason: String::from("the value is not valid UTF-8"),
            };
            (filter, Some(warning))
        }
    }
}

/// The target of [`init`]'s setup warnings. Nothing else logs under it, so
/// [`SETUP_WARNINGS`] changes no other line.
const SETUP_TARGET: &str = concat!(module_path!(), "::setup");

/// The directive that lets [`init`]'s setup warnings through any filter: they
/// say why file logging is missing. It names [`SETUP_TARGET`] exactly, so it
/// is more specific than any directive for this module or its crate, and it
/// can't cap or widen what a filter says about them.
const SETUP_WARNINGS: &str = concat!(module_path!(), "::setup=warn");

/// Builds the filter from the value of [`LOG_ENV_VAR`] (if any) and the
/// configured level. An empty value counts as unset; an invalid one falls back
/// to the default with a warning. Every filter returned has [`SETUP_WARNINGS`].
fn build_filter(env: Option<&str>, level: Level) -> (EnvFilter, Option<LogWarning>) {
    let default = || EnvFilter::builder().parse_lossy(default_directives(level));
    let (filter, warning) = match env.map(str::trim).filter(|value| !value.is_empty()) {
        None => (default(), None),
        Some(value) => match EnvFilter::builder().parse(value) {
            Ok(filter) => (filter, None),
            Err(error) => {
                let warning = LogWarning::InvalidFilter {
                    reason: error.to_string(),
                };
                (default(), Some(warning))
            }
        },
    };
    (with_setup_warnings(filter), warning)
}

/// Adds [`SETUP_WARNINGS`] to `filter`.
fn with_setup_warnings(filter: EnvFilter) -> EnvFilter {
    match SETUP_WARNINGS.parse() {
        Ok(directive) => filter.add_directive(directive),
        // A constant, so unreachable; the setup-warning tests cover it.
        Err(_) => filter,
    }
}

/// `warn` for every target, `level` for targets starting with `switchloft_`
/// or `waha_` (EnvFilter matches targets by prefix).
fn default_directives(level: Level) -> String {
    let level = level.as_str().to_ascii_lowercase();
    format!("warn,switchloft_={level},waha_={level}")
}

/// The formatting layer: the default full format with UTC timestamps and
/// targets, never ANSI colours (set explicitly, in case another crate turns on
/// tracing-subscriber's `ansi` feature). Each event is formatted and scrubbed
/// once, then written to every sink.
fn fmt_layer<S, W>(writer: W) -> fmt::Layer<S, fmt::format::DefaultFields, fmt::format::Format, W>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + 'static,
{
    fmt::layer()
        .with_ansi(false)
        .with_target(true)
        .with_writer(writer)
}

/// A lossy non-blocking writer on its own thread: if the queue is full, lines
/// are dropped rather than blocking the caller.
fn non_blocking<W: Write + Send + 'static>(writer: W) -> (NonBlocking, WorkerGuard) {
    NonBlockingBuilder::default()
        .lossy(true)
        .thread_name(WRITER_THREAD)
        .finish(writer)
}

/// Opens the rolling file appender (creating the folder), prunes old files,
/// and wraps the appender so later rotations prune too. Returns the warning
/// to report if pruning failed, or the fallback warning if the folder can't
/// be used.
///
/// The clock is read just before and just after the appender opens its file.
/// The appender reads its own clock in between, so its file is the one named
/// for one of the two readings, and the startup prune deletes neither: it
/// takes the later reading as the current period and protects the file for
/// the earlier one. So a UTC midnight (or hour) that passes while the appender
/// opens can't delete the file being written. The first rotation boundary is
/// the one after the earlier reading: if the appender opened the old period's
/// file, it moves to the new one on the first write after that boundary, and
/// that write prunes again.
fn open_file_sink<C: Clock>(
    config: &LogConfig,
    clock: C,
) -> Result<(RetentionWriter<RollingFileAppender, C>, Option<LogWarning>), LogWarning> {
    let before = clock.now_secs();
    let appender = RollingFileAppender::builder()
        .rotation(config.rotation.appender_rotation())
        .filename_prefix(FILE_PREFIX)
        .filename_suffix(FILE_SUFFIX)
        .build(&config.logs_dir)
        .map_err(|error| LogWarning::FileLoggingUnavailable {
            logs_dir: config.logs_dir.clone(),
            reason: error.to_string(),
        })?;
    let after = clock.now_secs();
    let warning = prune(
        &config.logs_dir,
        config.max_files,
        &config.rotation.file_name(after),
        &[&config.rotation.file_name(before)],
    )
    .err()
    .map(|error| LogWarning::PruneFailed {
        logs_dir: config.logs_dir.clone(),
        reason: error.to_string(),
    });
    let writer = RetentionWriter::new(
        appender,
        clock,
        before,
        config.logs_dir.clone(),
        config.rotation,
        config.max_files,
    );
    Ok((writer, warning))
}

/// Where formatted lines go. [`init`] fills it once, right after it installs
/// the subscriber.
struct Sinks {
    file: Option<NonBlocking>,
    stderr: Option<NonBlocking>,
}

/// A `MakeWriter` for sinks that open after the subscriber is installed.
/// Until they do, lines go nowhere.
struct LateSinks(Arc<OnceLock<Sinks>>);

impl<'a> MakeWriter<'a> for LateSinks {
    type Writer = SinkWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        SinkWriter(self.0.get())
    }
}

/// Writes each line to every open sink.
struct SinkWriter<'a>(Option<&'a Sinks>);

impl SinkWriter<'_> {
    fn sinks(&self) -> impl Iterator<Item = &NonBlocking> {
        self.0
            .into_iter()
            .flat_map(|sinks| [&sinks.file, &sinks.stderr])
            .flatten()
    }
}

impl Write for SinkWriter<'_> {
    /// Every sink gets the whole line, even if another one failed; the first
    /// error is returned.
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut first_error = None;
        for sink in self.sinks() {
            if let Err(error) = sink.make_writer().write_all(data) {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(data.len()), Err)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut first_error = None;
        for sink in self.sinks() {
            if let Err(error) = sink.make_writer().flush() {
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

/// A `MakeWriter` whose writers scrub each event before passing it on.
struct ScrubMakeWriter<M> {
    inner: M,
}

impl<M> ScrubMakeWriter<M> {
    fn new(inner: M) -> Self {
        Self { inner }
    }
}

impl<'a, M: MakeWriter<'a>> MakeWriter<'a> for ScrubMakeWriter<M> {
    type Writer = ScrubWriter<M::Writer>;

    fn make_writer(&'a self) -> Self::Writer {
        ScrubWriter::new(self.inner.make_writer())
    }

    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        ScrubWriter::new(self.inner.make_writer_for(meta))
    }
}

/// Collects the bytes of one event and, on flush or drop, writes them to the
/// inner writer in one call: scrubbed first, then with interior line breaks
/// escaped. Buffering the whole event catches a key split across `write`
/// calls. Scrubbing happens on the thread that logs, so a secret never sits in
/// the non-blocking queue.
struct ScrubWriter<W: Write> {
    inner: W,
    buf: Vec<u8>,
}

impl<W: Write> ScrubWriter<W> {
    fn new(inner: W) -> Self {
        Self {
            inner,
            buf: Vec::new(),
        }
    }

    /// Writes out the buffered event, if any.
    fn emit(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let result = {
            let text = String::from_utf8_lossy(&self.buf);
            let scrubbed = scrub(&text);
            let line = one_line(&scrubbed);
            self.inner.write_all(line.as_bytes())
        };
        self.buf.clear();
        result
    }
}

impl<W: Write> Write for ScrubWriter<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.buf.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.emit()?;
        self.inner.flush()
    }
}

impl<W: Write> Drop for ScrubWriter<W> {
    fn drop(&mut self) {
        // Nowhere to report a failed log write.
        let _ = self.emit();
    }
}

/// Escapes every line break inside `text`, keeping one trailing newline, so
/// an event is always exactly one line. LF and CR become `\n` and `\r`; the
/// other line breaks become `\u{..}` (see [`is_line_break`]).
fn one_line(text: &str) -> Cow<'_, str> {
    let (body, newline) = match text.strip_suffix('\n') {
        Some(body) => (body, "\n"),
        None => (text, ""),
    };
    if !body.contains(is_line_break) {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 8);
    for c in body.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if is_line_break(c) => out.extend(c.escape_unicode()),
            c => out.push(c),
        }
    }
    out.push_str(newline);
    Cow::Owned(out)
}

/// A character that terminals, pagers such as `less`, or Python's
/// `str.splitlines` treat as a line break: LF, VT, FF, CR, the file, group
/// and record separators, NEL, and the Unicode line and paragraph separators.
fn is_line_break(c: char) -> bool {
    matches!(
        c,
        '\n' | '\u{b}' | '\u{c}' | '\r' | '\u{1c}'..='\u{1e}' | '\u{85}' | '\u{2028}' | '\u{2029}'
    )
}

/// Seconds since the Unix epoch, injectable for tests.
trait Clock: Send + 'static {
    fn now_secs(&self) -> u64;
}

/// The real wall clock. A clock before 1970 reads as 0.
struct SystemClock;

impl Clock for SystemClock {
    fn now_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }
}

/// Wraps the appender and prunes old files once a rotation boundary has
/// passed. It runs on the non-blocking writer thread, never on the caller's.
///
/// The clock is read before the inner write: the appender reads its own clock
/// during that write, so when this one says the boundary passed, the appender
/// has already opened the new file by the time pruning runs.
struct RetentionWriter<W, C> {
    inner: W,
    clock: C,
    dir: PathBuf,
    rotation: LogRotation,
    keep: NonZeroUsize,
    next_boundary: u64,
}

impl<W, C: Clock> RetentionWriter<W, C> {
    /// `now` is the clock reading the startup prune used, so the first
    /// boundary is the one right after it.
    fn new(
        inner: W,
        clock: C,
        now: u64,
        dir: PathBuf,
        rotation: LogRotation,
        keep: NonZeroUsize,
    ) -> Self {
        let next_boundary = rotation.next_boundary(now);
        Self {
            inner,
            clock,
            dir,
            rotation,
            keep,
            next_boundary,
        }
    }
}

impl<W: Write, C: Clock> Write for RetentionWriter<W, C> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let now = self.clock.now_secs();
        let written = self.inner.write(buf)?;
        if now >= self.next_boundary {
            self.next_boundary = self.rotation.next_boundary(now);
            // Never log from inside the log writer. A failed delete is tried
            // again at the next boundary.
            let _ = prune(&self.dir, self.keep, &self.rotation.file_name(now), &[]);
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl LogRotation {
    /// tracing-appender's rotation for this period.
    fn appender_rotation(self) -> Rotation {
        match self {
            Self::Daily => Rotation::DAILY,
            Self::Hourly => Rotation::HOURLY,
        }
    }

    fn period_secs(self) -> u64 {
        match self {
            Self::Daily => SECS_PER_DAY,
            Self::Hourly => SECS_PER_HOUR,
        }
    }

    /// The start of the next period after `now`: the next UTC midnight or
    /// hour, the same instants tracing-appender rotates at.
    fn next_boundary(self, now: u64) -> u64 {
        let period = self.period_secs();
        (now / period).saturating_add(1).saturating_mul(period)
    }

    /// The name tracing-appender gives the file for the period containing
    /// `now`.
    fn file_name(self, now: u64) -> String {
        let (year, month, day) = civil_from_days(now / SECS_PER_DAY);
        match self {
            Self::Daily => format!("{FILE_PREFIX}.{year:04}-{month:02}-{day:02}.{FILE_SUFFIX}"),
            Self::Hourly => {
                let hour = now % SECS_PER_DAY / SECS_PER_HOUR;
                format!("{FILE_PREFIX}.{year:04}-{month:02}-{day:02}-{hour:02}.{FILE_SUFFIX}")
            }
        }
    }
}

/// The UTC calendar date `days` days after 1970-01-01, as (year, month, day).
/// Howard Hinnant's `civil_from_days`, for non-negative day numbers.
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// The date stamp of a log file name (`switchloft.<stamp>.log`, with a daily
/// `YYYY-MM-DD` or hourly `YYYY-MM-DD-HH` stamp), or `None` for any other
/// name.
fn log_stamp(name: &str) -> Option<&str> {
    let stamp = name
        .strip_prefix(FILE_PREFIX)?
        .strip_prefix('.')?
        .strip_suffix(FILE_SUFFIX)?
        .strip_suffix('.')?;
    let fits = |shape: &str| {
        stamp.len() == shape.len()
            && stamp.bytes().zip(shape.bytes()).all(|(c, s)| match s {
                b'd' => c.is_ascii_digit(),
                _ => c == s,
            })
    };
    (fits("dddd-dd-dd") || fits("dddd-dd-dd-dd")).then_some(stamp)
}

/// Whether the period of log stamp `stamp` starts after the period of `now`.
/// Only the parts both stamps have are compared, so the hourly files of the
/// current day are not after its daily file, and the other way round.
fn is_after(stamp: &str, now: &str) -> bool {
    let n = stamp.len().min(now.len());
    stamp.as_bytes()[..n] > now.as_bytes()[..n]
}

/// Deletes the oldest log files in `dir` so that at most `keep` remain.
/// `current` is the current period's file and `protected` names other files
/// the appender may be writing; none of them is ever deleted. `current`
/// always counts toward `keep` (the appender is writing it, or is about to),
/// and so does each protected file that exists. Files are ordered by the date
/// stamp in their names, which sorts as text; a daily file sorts before the
/// hourly files of the same day. Files dated after the current period,
/// written while the clock ran fast, count as older than every other file,
/// so they can't crowd out real history. Only regular files named like a log
/// file are touched (symlinks and folders are skipped). Every delete is
/// attempted; the first error is returned.
fn prune(dir: &Path, keep: NonZeroUsize, current: &str, protected: &[&str]) -> io::Result<()> {
    let current_stamp = log_stamp(current);
    // `current`, then each protected file found.
    let mut kept = 1;
    let mut logs: Vec<(bool, String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name == current {
            continue;
        }
        let Some(stamp) = log_stamp(&name) else {
            continue;
        };
        // `DirEntry::file_type` does not follow symlinks.
        if !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        if protected.contains(&name.as_str()) {
            kept += 1;
            continue;
        }
        let future = current_stamp.is_some_and(|now| is_after(stamp, now));
        logs.push((future, stamp.to_owned(), entry.path()));
    }
    // Past files newest first, then future-dated files newest first.
    logs.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(&a.1)));
    let mut first_error = None;
    for (_, _, path) in logs.iter().skip(keep.get().saturating_sub(kept)) {
        if let Err(error) = fs::remove_file(path) {
            first_error.get_or_insert(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, mpsc};
    use tracing_subscriber::Registry;
    use tracing_subscriber::layer::SubscriberExt;

    // ---- helpers -----------------------------------------------------------

    /// Records every `write` call it receives, separately.
    #[derive(Clone, Default)]
    struct Capture(Arc<Mutex<Vec<Vec<u8>>>>);

    impl Capture {
        fn writes(&self) -> Vec<Vec<u8>> {
            self.0.lock().unwrap().clone()
        }

        fn text(&self) -> String {
            String::from_utf8(self.writes().concat()).unwrap()
        }
    }

    impl Write for Capture {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().push(data.to_vec());
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Capture {
        type Writer = Capture;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    /// Runs `body` under a local subscriber built like the global one, with
    /// `filter`, and returns what reached the sink.
    fn capture(filter: EnvFilter, body: impl FnOnce()) -> String {
        let sink = Capture::default();
        let subscriber = Registry::default()
            .with(filter)
            .with(fmt_layer(ScrubMakeWriter::new(sink.clone())));
        tracing::subscriber::with_default(subscriber, body);
        sink.text()
    }

    /// The default filter for `level`, asserting it produced no warning.
    fn default_filter(level: Level) -> EnvFilter {
        let (filter, warning) = build_filter(None, level);
        assert_eq!(warning, None);
        filter
    }

    /// A fresh, empty folder under the system temp folder. It is removed on
    /// drop, so a failing test cleans up too.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            static FOLDERS: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "switchloft-sys-logging-{name}-{}-{}",
                std::process::id(),
                FOLDERS.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Creates an empty file in `dir`.
    fn touch(dir: &Path, name: &str) {
        fs::write(dir.join(name), b"").unwrap();
    }

    /// Sorted names of the entries in `dir`.
    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// `switchloft.2001-01-DD.log`.
    fn day(d: u32) -> String {
        format!("switchloft.2001-01-{d:02}.log")
    }

    /// A clock the test moves by hand.
    #[derive(Clone)]
    struct FakeClock(Arc<AtomicU64>);

    impl FakeClock {
        fn at(secs: u64) -> Self {
            Self(Arc::new(AtomicU64::new(secs)))
        }

        fn set(&self, secs: u64) {
            self.0.store(secs, Ordering::SeqCst);
        }
    }

    impl Clock for FakeClock {
        fn now_secs(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    /// 2026-11-29T13:45:10Z.
    const NOV_29_13_45_10: u64 = 1_795_959_910;
    /// 2026-11-29T00:00:00Z.
    const NOV_29: u64 = 1_795_910_400;
    /// 2026-11-30T00:00:00Z.
    const NOV_30: u64 = 1_795_996_800;

    // ---- config ------------------------------------------------------------

    #[test]
    fn default_config_is_daily_seven_files_info_without_stderr() {
        let config = LogConfig::new("/logs");
        assert_eq!(config.logs_dir, PathBuf::from("/logs"));
        assert_eq!(config.level, Level::INFO);
        assert!(!config.stderr);
        assert_eq!(config.rotation, LogRotation::Daily);
        assert_eq!(config.max_files.get(), 7);
        assert_eq!(DEFAULT_MAX_FILES.get(), 7);
    }

    #[test]
    fn with_level_sets_only_the_level() {
        let mut expected = LogConfig::new("/logs");
        expected.level = Level::DEBUG;
        assert_eq!(LogConfig::new("/logs").with_level(Level::DEBUG), expected);
    }

    #[test]
    fn with_stderr_sets_only_stderr() {
        let mut expected = LogConfig::new("/logs");
        expected.stderr = true;
        assert_eq!(LogConfig::new("/logs").with_stderr(true), expected);
    }

    #[test]
    fn with_rotation_sets_only_the_rotation() {
        let mut expected = LogConfig::new("/logs");
        expected.rotation = LogRotation::Hourly;
        assert_eq!(
            LogConfig::new("/logs").with_rotation(LogRotation::Hourly),
            expected
        );
    }

    #[test]
    fn with_max_files_sets_only_the_file_count() {
        let three = NonZeroUsize::new(3).unwrap();
        let mut expected = LogConfig::new("/logs");
        expected.max_files = three;
        assert_eq!(LogConfig::new("/logs").with_max_files(three), expected);
    }

    // ---- R3: scrubbing at the writer ---------------------------------------

    #[test]
    fn formatted_events_are_scrubbed_before_the_sink() {
        let out = capture(default_filter(Level::INFO), || {
            let headers: BTreeMap<&str, &str> =
                [("accept", "application/json"), ("x-api-key", "SECRET")].into();
            tracing::info!(
                target: "switchloft_core",
                header = "X-Api-Key: SECRET",
                body = r#"{"x-api-key":"SECRET","session":"default"}"#,
                ?headers,
                "GET https://h/ws?x-api-key=SECRET&session=*"
            );
        });
        assert!(!out.contains("SECRET"), "{out}");
        assert!(
            out.contains("GET https://h/ws?x-api-key=***&session=*"),
            "{out}"
        );
        assert!(out.contains(r#"header="X-Api-Key: ***""#), "{out}");
        assert!(
            out.contains(r#"body="{\"x-api-key\":\"***\",\"session\":\"default\"}""#),
            "{out}"
        );
        assert!(out.contains(r#""x-api-key": "***""#), "{out}");
    }

    #[test]
    fn key_split_across_writes_is_still_scrubbed() {
        let sink = Capture::default();
        {
            let mut writer = ScrubWriter::new(sink.clone());
            for part in [
                "GET /ws?x-api",
                "-key=SEC",
                "RET&session=*",
                " X-Api-",
                "Key: AB",
                "CD\n",
            ] {
                writer.write_all(part.as_bytes()).unwrap();
            }
        }
        assert_eq!(
            sink.text(),
            "GET /ws?x-api-key=***&session=* X-Api-Key: ***\n"
        );
        // One event reaches the sink as one write.
        assert_eq!(sink.writes().len(), 1);
    }

    /// A writer whose first write tells the test it has started, then waits
    /// until the test opens the gate.
    struct Gated {
        inner: Capture,
        entered: Option<mpsc::Sender<()>>,
        gate: Option<mpsc::Receiver<()>>,
    }

    impl Write for Gated {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            if let Some(entered) = self.entered.take() {
                let _ = entered.send(());
            }
            if let Some(gate) = self.gate.take() {
                let _ = gate.recv();
            }
            self.inner.write(data)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn dropping_a_writer_guard_writes_every_queued_line_first() {
        const LINES: usize = 1_000;
        let sink = Capture::default();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (gate_tx, gate_rx) = mpsc::channel();
        let (mut writer, guard) = non_blocking(Gated {
            inner: sink.clone(),
            entered: Some(entered_tx),
            gate: Some(gate_rx),
        });
        writer.write_all(b"line 0\n").unwrap();
        // The writer thread is now held inside that first write, so every
        // later line waits in the queue.
        entered_rx.recv().unwrap();
        for n in 1..LINES {
            writer.write_all(format!("line {n}\n").as_bytes()).unwrap();
        }
        assert!(sink.writes().is_empty());
        gate_tx.send(()).unwrap();
        // Draining memory takes far less than the guard's 1 s wait.
        drop(guard);
        let expected: Vec<Vec<u8>> = (0..LINES)
            .map(|n| format!("line {n}\n").into_bytes())
            .collect();
        assert_eq!(sink.writes(), expected);
    }

    // ---- R6: line format -----------------------------------------------------

    /// Asserts `ts` is `YYYY-MM-DDTHH:MM:SS.ffffffZ`.
    fn assert_utc_timestamp(ts: &str) {
        let shape = "dddd-dd-ddTdd:dd:dd.ddddddZ";
        assert_eq!(ts.len(), shape.len(), "{ts}");
        for (c, s) in ts.chars().zip(shape.chars()) {
            match s {
                'd' => assert!(c.is_ascii_digit(), "{ts}"),
                _ => assert_eq!(c, s, "{ts}"),
            }
        }
    }

    #[test]
    fn line_has_utc_timestamp_level_span_fields_target_message_and_fields() {
        let out = capture(default_filter(Level::INFO), || {
            let span =
                tracing::info_span!(target: "switchloft_core", "server", server_id = "srv-1");
            let _entered = span.enter();
            tracing::info!(target: "switchloft_core::sync", chats = 3, "synced");
        });
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 1, "{out}");
        let (ts, rest) = lines[0].split_at(27);
        assert_utc_timestamp(ts);
        assert_eq!(
            rest,
            r#"  INFO server{server_id="srv-1"}: switchloft_core::sync: synced chats=3"#
        );
    }

    #[test]
    fn event_with_line_breaks_stays_on_one_line() {
        let out = capture(default_filter(Level::INFO), || {
            tracing::info!(
                target: "switchloft_core",
                "first\nsecond\r\n2026-01-01T00:00:00.000000Z  INFO forged: line"
            );
        });
        assert_eq!(out.matches('\n').count(), 1, "{out:?}");
        assert!(out.ends_with('\n'));
        assert!(
            out.contains(r"first\nsecond\r\n2026-01-01T00:00:00.000000Z  INFO forged: line"),
            "{out:?}"
        );
        assert!(!out.contains('\r'), "{out:?}");
    }

    /// Characters other than LF and CR that terminals, `less` or Python's
    /// `str.splitlines` treat as a line break: VT, FF, the file, group and
    /// record separators, NEL, and the Unicode line and paragraph separators.
    const OTHER_LINE_BREAKS: [char; 8] = [
        '\u{b}', '\u{c}', '\u{1c}', '\u{1d}', '\u{1e}', '\u{85}', '\u{2028}', '\u{2029}',
    ];

    #[test]
    fn other_line_break_characters_are_escaped_too() {
        // Straight through `one_line`, as text from any formatter reaches it.
        for c in OTHER_LINE_BREAKS {
            let text = format!("a{c}b\n");
            assert_eq!(
                one_line(&text),
                format!("a{}b\n", c.escape_unicode()),
                "{c:?}"
            );
        }
        // End to end, in the message and in a field: none reaches the sink.
        let message: String = OTHER_LINE_BREAKS.iter().map(|c| format!("{c}x")).collect();
        let out = capture(default_filter(Level::INFO), || {
            tracing::info!(target: "switchloft_core", field = %message, "{message}");
        });
        for c in OTHER_LINE_BREAKS {
            assert!(!out.contains(c), "{c:?} in {out:?}");
        }
        assert_eq!(out.matches('\n').count(), 1, "{out:?}");
        assert!(out.ends_with('\n'), "{out:?}");
    }

    #[test]
    fn header_value_ends_at_the_real_line_break_before_escaping() {
        let out = capture(default_filter(Level::INFO), || {
            tracing::info!(target: "switchloft_core", "headers:\nX-Api-Key: SECRET\nHost: h");
        });
        assert!(
            out.contains(r"headers:\nX-Api-Key: ***\nHost: h"),
            "{out:?}"
        );
    }

    #[test]
    fn output_has_no_ansi_escape_codes() {
        let out = capture(default_filter(Level::INFO), || {
            let span =
                tracing::info_span!(target: "switchloft_core", "server", server_id = "srv-1");
            let _entered = span.enter();
            tracing::warn!(target: "switchloft_core", attempt = 2, "reconnecting");
            tracing::error!(target: "switchloft_core", "failed \u{1b}[31mred\u{1b}[0m");
        });
        assert!(!out.is_empty());
        assert!(!out.contains('\u{1b}'), "{out:?}");
    }

    // ---- R4: filter --------------------------------------------------------

    /// Emits one event per (level, target) pair the filter tests look at.
    fn emit_probe_events() {
        tracing::debug!(target: "switchloft_core", "core-debug");
        tracing::info!(target: "switchloft_core", "core-info");
        tracing::debug!(target: "waha_ws", "ws-debug");
        tracing::info!(target: "waha_api", "api-info");
        tracing::info!(target: "hyper", "hyper-info");
        tracing::warn!(target: "hyper", "hyper-warn");
        tracing::debug!(target: "hyper", "hyper-debug");
    }

    /// Which probe events got through `filter`.
    fn probe(filter: EnvFilter) -> Vec<&'static str> {
        let out = capture(filter, emit_probe_events);
        [
            "core-debug",
            "core-info",
            "ws-debug",
            "api-info",
            "hyper-info",
            "hyper-warn",
            "hyper-debug",
        ]
        .into_iter()
        .filter(|m| out.contains(m))
        .collect()
    }

    #[test]
    fn default_filter_is_info_for_our_crates_and_warn_for_others() {
        assert_eq!(
            probe(default_filter(Level::INFO)),
            ["core-info", "api-info", "hyper-warn"]
        );
    }

    #[test]
    fn switchloft_log_value_replaces_the_default_filter() {
        let (filter, warning) = build_filter(Some("debug"), Level::INFO);
        assert_eq!(warning, None);
        assert_eq!(
            probe(filter),
            [
                "core-debug",
                "core-info",
                "ws-debug",
                "api-info",
                "hyper-info",
                "hyper-warn",
                "hyper-debug"
            ]
        );
        // The value replaces the default entirely.
        let (filter, warning) = build_filter(Some("hyper=info"), Level::INFO);
        assert_eq!(warning, None);
        assert_eq!(probe(filter), ["hyper-info", "hyper-warn"]);
    }

    #[test]
    fn empty_switchloft_log_uses_the_default_filter() {
        for value in ["", "  "] {
            let (filter, warning) = build_filter(Some(value), Level::INFO);
            assert_eq!(warning, None);
            assert_eq!(probe(filter), ["core-info", "api-info", "hyper-warn"]);
        }
    }

    #[test]
    fn invalid_switchloft_log_falls_back_to_the_default_with_a_warning() {
        for value in ["switchloft_core=bogus", "="] {
            let (filter, warning) = build_filter(Some(value), Level::INFO);
            assert!(
                matches!(warning, Some(LogWarning::InvalidFilter { .. })),
                "{value}: {warning:?}"
            );
            assert_eq!(probe(filter), ["core-info", "api-info", "hyper-warn"]);
        }
    }

    /// The target `init` logs its setup warnings under, and nothing else does.
    const SETUP: &str = "switchloft_sys::logging::setup";

    /// What got through `filter` of a `warn!` and an `info!` on [`SETUP`].
    fn setup_events_through(filter: EnvFilter) -> String {
        capture(filter, || {
            tracing::warn!(target: SETUP, "setup-warning");
            tracing::info!(target: SETUP, "setup-info");
        })
    }

    #[test]
    fn setup_warnings_pass_any_switchloft_log_filter() {
        // A filter that leaves the setup target out must not hide why file
        // logging is missing. Only warnings are let through, whatever the
        // value says about that target's parents.
        for value in [
            "hyper=info",
            "off",
            "switchloft_sys=error",
            "switchloft_sys::logging=error",
            "debug",
            "trace",
        ] {
            let (filter, warning) = build_filter(Some(value), Level::INFO);
            assert_eq!(warning, None, "{value}");
            let out = setup_events_through(filter);
            assert!(out.contains("setup-warning"), "{value}: {out:?}");
            assert!(!out.contains("setup-info"), "{value}: {out:?}");
        }
    }

    #[test]
    fn setup_warnings_pass_the_default_filter_at_every_level() {
        for level in [
            Level::TRACE,
            Level::DEBUG,
            Level::INFO,
            Level::WARN,
            Level::ERROR,
        ] {
            let out = setup_events_through(default_filter(level));
            assert!(out.contains("setup-warning"), "{level}: {out:?}");
        }
    }

    #[test]
    fn setup_warnings_pass_the_fallback_for_an_invalid_switchloft_log() {
        for level in [Level::INFO, Level::ERROR] {
            let (filter, warning) = build_filter(Some("switchloft_core=bogus"), level);
            assert!(
                matches!(warning, Some(LogWarning::InvalidFilter { .. })),
                "{level}: {warning:?}"
            );
            let out = setup_events_through(filter);
            assert!(out.contains("setup-warning"), "{level}: {out:?}");
        }
    }

    #[test]
    fn switchloft_log_can_turn_on_debug_for_the_logging_module() {
        // The setup directive must not cap the module it sits in.
        for value in ["switchloft_sys::logging=debug", "debug", "trace"] {
            let (filter, warning) = build_filter(Some(value), Level::INFO);
            assert_eq!(warning, None, "{value}");
            let out = capture(filter, || {
                tracing::debug!(target: "switchloft_sys::logging", "module-debug");
                tracing::debug!(target: "switchloft_sys::logging::rotation", "child-debug");
            });
            assert!(out.contains("module-debug"), "{value}: {out:?}");
            assert!(out.contains("child-debug"), "{value}: {out:?}");
        }
    }

    #[test]
    fn config_level_sets_the_level_for_our_crates_only() {
        assert_eq!(
            probe(default_filter(Level::DEBUG)),
            [
                "core-debug",
                "core-info",
                "ws-debug",
                "api-info",
                "hyper-warn"
            ]
        );
        assert_eq!(probe(default_filter(Level::WARN)), ["hyper-warn"]);
    }

    // ---- R2, R5: files, names, rotation and retention -----------------------

    #[test]
    fn rotation_boundary_is_the_next_utc_midnight_or_hour() {
        assert_eq!(LogRotation::Daily.next_boundary(NOV_29_13_45_10), NOV_30);
        assert_eq!(LogRotation::Daily.next_boundary(NOV_29), NOV_30);
        assert_eq!(LogRotation::Daily.next_boundary(NOV_30 - 1), NOV_30);
        assert_eq!(
            LogRotation::Hourly.next_boundary(NOV_29_13_45_10),
            NOV_29 + 14 * 3_600
        );
        assert_eq!(
            LogRotation::Hourly.next_boundary(NOV_29 + 14 * 3_600),
            NOV_29 + 15 * 3_600
        );
    }

    #[test]
    fn file_name_is_the_utc_date_of_the_period() {
        assert_eq!(LogRotation::Daily.file_name(0), "switchloft.1970-01-01.log");
        // 2000-02-29T12:00:00Z, a leap day.
        assert_eq!(
            LogRotation::Daily.file_name(951_825_600),
            "switchloft.2000-02-29.log"
        );
        assert_eq!(
            LogRotation::Daily.file_name(NOV_29_13_45_10),
            "switchloft.2026-11-29.log"
        );
        assert_eq!(
            LogRotation::Daily.file_name(NOV_30 - 1),
            "switchloft.2026-11-29.log"
        );
        assert_eq!(
            LogRotation::Daily.file_name(NOV_30),
            "switchloft.2026-11-30.log"
        );
        assert_eq!(
            LogRotation::Hourly.file_name(NOV_29_13_45_10),
            "switchloft.2026-11-29-13.log"
        );
        // 2100-03-01T00:00:00Z: 2100 is not a leap year.
        assert_eq!(
            LogRotation::Daily.file_name(4_107_542_400),
            "switchloft.2100-03-01.log"
        );
    }

    #[test]
    fn file_sink_writes_switchloft_dot_date_dot_log() {
        let tmp = TempDir::new("sink");
        let dir = &tmp.0;
        let before = SystemClock.now_secs();
        let (mut writer, warning) =
            open_file_sink(&LogConfig::new(dir), SystemClock).expect("file sink opens");
        assert_eq!(warning, None);
        writer.write_all(b"one line\n").unwrap();
        writer.flush().unwrap();
        let after = SystemClock.now_secs();
        let files = names(dir);
        assert_eq!(files.len(), 1, "{files:?}");
        // The appender names the file from the UTC date (allowing for midnight).
        let expected = [
            LogRotation::Daily.file_name(before),
            LogRotation::Daily.file_name(after),
        ];
        assert!(expected.contains(&files[0]), "{files:?} vs {expected:?}");
        assert_eq!(
            fs::read_to_string(dir.join(&files[0])).unwrap(),
            "one line\n"
        );
        drop(writer);
    }

    #[test]
    fn prune_keeps_the_newest_files_by_date_in_the_name() {
        let tmp = TempDir::new("prune-newest");
        let dir = &tmp.0;
        // Created newest first, so file times disagree with the names.
        for d in (1..=11).rev() {
            touch(dir, &day(d));
        }
        prune(dir, DEFAULT_MAX_FILES, &day(11), &[]).unwrap();
        let expected: Vec<String> = (5..=11).map(day).collect();
        assert_eq!(names(dir), expected);
    }

    #[test]
    fn prune_never_deletes_the_current_file() {
        let tmp = TempDir::new("prune-current");
        let dir = &tmp.0;
        // Seven files dated in the future, for example after a clock jump.
        for d in 1..=7 {
            touch(dir, &format!("switchloft.2099-01-{d:02}.log"));
        }
        let current = "switchloft.2026-11-29.log";
        touch(dir, current);
        prune(dir, DEFAULT_MAX_FILES, current, &[]).unwrap();
        let mut expected: Vec<String> = (2..=7)
            .map(|d| format!("switchloft.2099-01-{d:02}.log"))
            .collect();
        expected.insert(0, current.to_owned());
        assert_eq!(names(dir), expected);
    }

    #[test]
    fn prune_keeps_a_protected_file_dated_after_the_current_one() {
        let tmp = TempDir::new("prune-protected-future");
        let dir = &tmp.0;
        // Six past days, the current day 7, and day 8: the file the appender
        // opened when UTC midnight passed during startup.
        for d in 1..=8 {
            touch(dir, &day(d));
        }
        prune(dir, DEFAULT_MAX_FILES, &day(7), &[&day(8)]).unwrap();
        // Day 8 counts as one of the 7 and is never deleted, so day 1 goes.
        assert_eq!(names(dir), (2..=8).map(day).collect::<Vec<_>>());
    }

    #[test]
    fn prune_keeps_a_protected_file_when_only_one_is_kept() {
        let tmp = TempDir::new("prune-protected-one");
        let dir = &tmp.0;
        // The current period is day 8, but the appender opened day 7, just
        // before UTC midnight. Day 8 doesn't exist yet.
        for d in 1..=7 {
            touch(dir, &day(d));
        }
        prune(dir, NonZeroUsize::MIN, &day(8), &[&day(7)]).unwrap();
        assert_eq!(names(dir), [day(7)]);
    }

    #[test]
    fn prune_keeps_real_history_before_future_dated_files() {
        let tmp = TempDir::new("prune-future");
        let dir = &tmp.0;
        // Seven files dated in the future, from a clock that ran fast for a
        // while, and six real past days.
        for d in 1..=7 {
            touch(dir, &format!("switchloft.2099-01-{d:02}.log"));
        }
        for d in 1..=6 {
            touch(dir, &day(d));
        }
        let current = "switchloft.2026-11-29.log";
        touch(dir, current);
        prune(dir, DEFAULT_MAX_FILES, current, &[]).unwrap();
        // The future-dated files count as the oldest, so the real days stay.
        let mut expected: Vec<String> = (1..=6).map(day).collect();
        expected.push(current.to_owned());
        assert_eq!(names(dir), expected);
    }

    #[test]
    fn prune_treats_hourly_files_of_the_current_day_as_past() {
        let tmp = TempDir::new("prune-same-day");
        let dir = &tmp.0;
        // The rotation changed from hourly to daily today.
        for name in [
            "switchloft.2001-01-01.log",
            "switchloft.2026-11-29-05.log",
            "switchloft.2026-11-30.log",
        ] {
            touch(dir, name);
        }
        let current = "switchloft.2026-11-29.log";
        touch(dir, current);
        prune(dir, NonZeroUsize::new(2).unwrap(), current, &[]).unwrap();
        assert_eq!(names(dir), ["switchloft.2026-11-29-05.log", current]);
    }

    #[test]
    fn prune_ignores_files_that_are_not_dated_logs() {
        let tmp = TempDir::new("prune-ignore");
        let dir = &tmp.0;
        let others = [
            "notes.txt",
            "switchloft.log",
            "switchloft.crash.log",
            "other.2001-01-01.log",
            "switchloft.2001-01-01.log.bak",
            "switchloft.2001-1-01.log",
            "switchloft.2001-01-01-1.log",
        ];
        for name in others {
            touch(dir, name);
        }
        fs::create_dir(dir.join("switchloft.2001-01-02.log")).unwrap();
        for d in 3..=6 {
            touch(dir, &day(d));
        }
        prune(dir, NonZeroUsize::MIN, &day(7), &[]).unwrap();
        let mut expected: Vec<String> = others.iter().map(|s| (*s).to_owned()).collect();
        expected.push(day(2));
        expected.sort();
        assert_eq!(names(dir), expected);
    }

    #[test]
    fn prune_does_nothing_below_the_limit() {
        let tmp = TempDir::new("prune-below");
        let dir = &tmp.0;
        for d in 1..=7 {
            touch(dir, &day(d));
        }
        prune(dir, DEFAULT_MAX_FILES, &day(7), &[]).unwrap();
        assert_eq!(names(dir), (1..=7).map(day).collect::<Vec<_>>());
    }

    #[test]
    fn prune_counts_daily_and_hourly_files_together() {
        let tmp = TempDir::new("prune-mixed");
        let dir = &tmp.0;
        for name in [
            "switchloft.2001-01-01.log",
            "switchloft.2001-01-02.log",
            "switchloft.2001-01-02-05.log",
            "switchloft.2001-01-03-00.log",
            "switchloft.2001-01-03-01.log",
        ] {
            touch(dir, name);
        }
        prune(
            dir,
            NonZeroUsize::new(3).unwrap(),
            "switchloft.2001-01-03-01.log",
            &[],
        )
        .unwrap();
        assert_eq!(
            names(dir),
            [
                "switchloft.2001-01-02-05.log",
                "switchloft.2001-01-03-00.log",
                "switchloft.2001-01-03-01.log"
            ]
        );
    }

    #[test]
    fn crossing_the_rotation_boundary_prunes_old_files() {
        let tmp = TempDir::new("boundary");
        let dir = &tmp.0;
        for d in 1..=9 {
            touch(dir, &day(d));
        }
        let clock = FakeClock::at(NOV_29_13_45_10);
        let mut writer = RetentionWriter::new(
            io::sink(),
            clock.clone(),
            NOV_29_13_45_10,
            dir.clone(),
            LogRotation::Daily,
            DEFAULT_MAX_FILES,
        );
        // Before the boundary nothing is deleted.
        clock.set(NOV_30 - 1);
        writer.write_all(b"line\n").unwrap();
        assert_eq!(names(dir).len(), 9);
        // At the boundary the appender opens the new day's file, then the
        // writer prunes down to the newest 7, counting that file.
        touch(dir, &LogRotation::Daily.file_name(NOV_30));
        clock.set(NOV_30);
        writer.write_all(b"line\n").unwrap();
        let mut expected: Vec<String> = (4..=9).map(day).collect();
        expected.push("switchloft.2026-11-30.log".to_owned());
        assert_eq!(names(dir), expected);
        // No second prune until the next boundary.
        touch(dir, &day(1));
        writer.write_all(b"line\n").unwrap();
        assert_eq!(names(dir).len(), 8);
    }

    /// A clock whose first reading is `first` and every later one `later`.
    struct TwoStepClock {
        first: u64,
        later: u64,
        read: AtomicBool,
    }

    impl TwoStepClock {
        fn new(first: u64, later: u64) -> Self {
            Self {
                first,
                later,
                read: AtomicBool::new(false),
            }
        }
    }

    impl Clock for TwoStepClock {
        fn now_secs(&self) -> u64 {
            if self.read.swap(true, Ordering::SeqCst) {
                self.later
            } else {
                self.first
            }
        }
    }

    /// 2100-01-02T00:00:00Z, far from the real date, so the file the real
    /// appender opens is never the "current" one in this test.
    const JAN_2_2100: u64 = 4_102_531_200;

    #[test]
    fn first_rotation_boundary_follows_the_reading_before_the_appender_opens() {
        let tmp = TempDir::new("first-boundary");
        let dir = &tmp.0;
        let config = LogConfig::new(dir).with_max_files(NonZeroUsize::new(2).unwrap());
        // Startup reads 23:59:59 UTC before the appender opens its file, and
        // midnight after it.
        let clock = TwoStepClock::new(JAN_2_2100 - 1, JAN_2_2100);
        let (mut writer, warning) = open_file_sink(&config, clock).expect("file sink opens");
        assert_eq!(warning, None);
        for d in 1..=3 {
            touch(dir, &day(d));
        }
        // The first write is at the first boundary after the earlier reading
        // (the appender may still be on the old day's file), so it prunes to
        // 2 files: the new period's (not created here) and the newest other
        // one (the real appender's file, or 2001-01-03).
        writer.write_all(b"line\n").unwrap();
        let files = names(dir);
        assert!(
            !files.contains(&day(1)) && !files.contains(&day(2)),
            "{files:?}"
        );
    }

    #[test]
    fn startup_prune_keeps_the_file_for_the_reading_after_the_appender_opens() {
        let tmp = TempDir::new("after-reading");
        let dir = &tmp.0;
        // UTC midnight passes while the appender opens its file, so it may be
        // the new day's. The 2100-01-02 file stands in for it (the real
        // appender names its file from the real date), with five past days.
        let opened = LogRotation::Daily.file_name(JAN_2_2100);
        touch(dir, &opened);
        for d in 1..=5 {
            touch(dir, &day(d));
        }
        let clock = TwoStepClock::new(JAN_2_2100 - 1, JAN_2_2100);
        let (_writer, warning) =
            open_file_sink(&LogConfig::new(dir), clock).expect("file sink opens");
        assert_eq!(warning, None);
        // 7 files at most: the new day's, the real appender's and five days.
        let files = names(dir);
        assert!(files.contains(&opened), "{files:?}");
        for d in 1..=5 {
            assert!(files.contains(&day(d)), "{files:?}");
        }
    }

    // ---- R7: fallback --------------------------------------------------------

    #[test]
    fn logs_dir_under_a_regular_file_falls_back_with_a_warning() {
        let tmp = TempDir::new("under-file");
        let dir = &tmp.0;
        touch(dir, "file");
        let logs_dir = dir.join("file").join("logs");
        match open_file_sink(&LogConfig::new(&logs_dir), SystemClock) {
            Err(LogWarning::FileLoggingUnavailable {
                logs_dir: d,
                reason,
            }) => {
                assert_eq!(d, logs_dir);
                assert!(!reason.is_empty());
            }
            other => panic!(
                "expected FileLoggingUnavailable, got {:?}",
                other.map(|(_, w)| w)
            ),
        }
    }

    /// Makes a folder writable again on drop, so `TempDir` can remove it
    /// even when a test fails while it is read-only.
    #[cfg(unix)]
    struct Writable<'a>(&'a Path);

    #[cfg(unix)]
    impl Drop for Writable<'_> {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(self.0, fs::Permissions::from_mode(0o755));
        }
    }

    #[cfg(unix)]
    #[test]
    fn failed_startup_prune_keeps_file_logging_with_a_warning() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("prune-failed");
        let dir = &tmp.0;
        // The file the appender opens (today's, or tomorrow's if UTC midnight
        // passes), so it needs no new file, and an old file to delete.
        let now = SystemClock.now_secs();
        for at in [now, now + SECS_PER_DAY] {
            touch(dir, &LogRotation::Daily.file_name(at));
        }
        touch(dir, &day(1));
        let _writable = Writable(dir);
        // Files in it can still be written, but none can be deleted.
        fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
        // Root ignores permissions; skip rather than pass vacuously.
        if fs::write(dir.join("probe"), b"").is_ok() {
            eprintln!("skipped: this user can write to a read-only folder (root?)");
            return;
        }
        let mut config = LogConfig::new(dir);
        config.max_files = NonZeroUsize::MIN;
        match open_file_sink(&config, SystemClock) {
            Ok((mut writer, Some(LogWarning::PruneFailed { logs_dir, reason }))) => {
                assert_eq!(&logs_dir, dir);
                assert!(!reason.is_empty());
                writer.write_all(b"still logging\n").unwrap();
            }
            other => panic!("expected PruneFailed, got {:?}", other.map(|(_, w)| w)),
        }
        assert!(dir.join(day(1)).exists());
    }

    #[cfg(unix)]
    #[test]
    fn read_only_logs_dir_falls_back_with_a_warning() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("read-only");
        let dir = &tmp.0;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o555)).unwrap();
        // Root ignores permissions; skip rather than pass vacuously.
        if fs::write(dir.join("probe"), b"").is_ok() {
            eprintln!("skipped: this user can write to a read-only folder (root?)");
        } else {
            let result = open_file_sink(&LogConfig::new(dir), SystemClock);
            assert!(
                matches!(result, Err(LogWarning::FileLoggingUnavailable { .. })),
                "{:?}",
                result.map(|(_, w)| w)
            );
        }
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
