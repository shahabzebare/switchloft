//! Integration tests for `switchloft_sys::logging::init` (spec M1-02).
//!
//! `init` installs a process-wide subscriber and may run only once, so each
//! test re-runs this test binary as a child process that runs just that test
//! with `CHILD_DIR` set. The child calls `init`, logs and drops the guard.
//! The parent prepares the folder, then checks the log files and the child's
//! stderr. Environment variables reach the child through `Command::env`.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

use switchloft_sys::logging::{self, LOG_ENV_VAR, LogConfig, LogInitError, LogWarning};
use tracing::Level;

/// Set in the child: the folder the parent prepared.
const CHILD_DIR: &str = "SWITCHLOFT_LOGGING_TEST_DIR";

/// The start of the line `init` logs when the logs folder can't be used. Setup
/// warnings have a target of their own that every filter lets through.
const FOLDER_WARNING: &str =
    "WARN switchloft_sys::logging::setup: logging setup degraded warning=cannot write log files in";

/// In the child process, the folder to log into; `None` in the parent.
fn child_dir() -> Option<PathBuf> {
    std::env::var_os(CHILD_DIR).map(PathBuf::from)
}

/// Runs `test` alone in a child process, with `SWITCHLOFT_LOG` set to
/// `log_env` or removed, and checks that it passed.
fn run_child(test: &str, dir: &Path, log_env: Option<&OsStr>) -> Output {
    let exe = std::env::current_exe().expect("test binary path");
    let mut command = Command::new(exe);
    command
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD_DIR, dir);
    match log_env {
        Some(value) => command.env(LOG_ENV_VAR, value),
        None => command.env_remove(LOG_ENV_VAR),
    };
    let output = command.output().expect("child process runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    // "1 passed" guards against a test name that matches nothing.
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "child {test} failed\n--- stdout\n{stdout}\n--- stderr\n{stderr}"
    );
    output
}

/// A fresh, empty folder under the system temp folder. It is removed on drop,
/// so a failing test cleans up too.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        static FOLDERS: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "switchloft-logging-it-{name}-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("temp folder");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Whether `name` is `switchloft.YYYY-MM-DD.log`.
fn is_daily_log_name(name: &str) -> bool {
    let Some(stamp) = name
        .strip_prefix("switchloft.")
        .and_then(|rest| rest.strip_suffix(".log"))
    else {
        return false;
    };
    let shape = "dddd-dd-dd";
    stamp.len() == shape.len()
        && stamp.chars().zip(shape.chars()).all(|(c, s)| match s {
            'd' => c.is_ascii_digit(),
            _ => c == s,
        })
}

/// Sorted names of every entry in `dir`.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .expect("read folder")
        .map(|e| e.expect("entry").file_name().into_string().expect("UTF-8"))
        .collect();
    names.sort();
    names
}

/// The text of every `switchloft.YYYY-MM-DD.log` in `dir`, joined. A test that
/// runs across UTC midnight may see two files.
fn log_text(dir: &Path) -> String {
    let files: Vec<String> = names(dir)
        .into_iter()
        .filter(|n| is_daily_log_name(n))
        .collect();
    assert!(!files.is_empty(), "no dated log file in {}", dir.display());
    files
        .iter()
        .map(|n| fs::read_to_string(dir.join(n)).expect("read log"))
        .collect()
}

/// Asserts `line` is `<UTC timestamp> <LEVEL> ...`.
fn assert_line_format(line: &str) {
    let shape = "dddd-dd-ddTdd:dd:dd.ddddddZ";
    assert!(line.len() > shape.len() + 7, "short line: {line:?}");
    let (ts, rest) = line.split_at(shape.len());
    for (c, s) in ts.chars().zip(shape.chars()) {
        match s {
            'd' => assert!(c.is_ascii_digit(), "timestamp: {line:?}"),
            _ => assert_eq!(c, s, "timestamp: {line:?}"),
        }
    }
    let level = rest[1..6].trim_start();
    assert!(
        rest.starts_with(' ')
            && rest[6..].starts_with(' ')
            && ["TRACE", "DEBUG", "INFO", "WARN", "ERROR"].contains(&level),
        "level: {line:?}"
    );
}

#[test]
fn init_writes_scrubbed_lines_to_a_dated_file() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        assert!(guard.warnings().is_empty(), "{:?}", guard.warnings());
        {
            let span =
                tracing::info_span!(target: "switchloft_core", "server", server_id = "srv-1");
            let _entered = span.enter();
            let headers: BTreeMap<&str, &str> = [("x-api-key", "SECRET")].into();
            tracing::info!(
                target: "switchloft_core",
                header = "X-Api-Key: SECRET",
                body = r#"{"x-api-key":"SECRET","session":"default"}"#,
                ?headers,
                "GET https://h/ws?x-api-key=SECRET&session=*"
            );
        }
        drop(guard);
        return;
    }
    let tmp = TempDir::new("ac3");
    let dir = &tmp.0;
    run_child("init_writes_scrubbed_lines_to_a_dated_file", dir, None);
    let files = names(dir);
    assert!(
        !files.is_empty() && files.iter().all(|n| is_daily_log_name(n)),
        "{files:?}"
    );
    let text = log_text(dir);
    assert!(!text.contains("SECRET"), "{text}");
    for line in text.lines() {
        assert_line_format(line);
    }
    assert!(
        text.contains(
            r#"INFO server{server_id="srv-1"}: switchloft_core: GET https://h/ws?x-api-key=***&session=* "#
        ),
        "{text}"
    );
    assert!(text.contains(r#"header="X-Api-Key: ***""#), "{text}");
    assert!(
        text.contains(r#"body="{\"x-api-key\":\"***\",\"session\":\"default\"}""#),
        "{text}"
    );
    assert!(text.contains(r#"headers={"x-api-key": "***"}"#), "{text}");
}

#[test]
fn stderr_flag_mirrors_scrubbed_lines_to_stderr() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir).with_stderr(true)).expect("init");
        tracing::info!(target: "switchloft_core", "mirrored x-api-key=SECRET");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("stderr");
    let dir = &tmp.0;
    let output = run_child("stderr_flag_mirrors_scrubbed_lines_to_stderr", dir, None);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("mirrored x-api-key=***").count(),
        1,
        "{stderr}"
    );
    assert!(!stderr.contains("SECRET"), "{stderr}");
    let text = log_text(dir);
    assert!(text.contains("mirrored x-api-key=***"), "{text}");
    assert!(!text.contains("SECRET"), "{text}");
}

#[test]
fn switchloft_log_debug_enables_debug_lines() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        tracing::debug!(target: "switchloft_core", "core-debug-marker");
        tracing::debug!(target: "hyper", "hyper-debug-marker");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("ac4-debug");
    let dir = &tmp.0;
    run_child(
        "switchloft_log_debug_enables_debug_lines",
        dir,
        Some(OsStr::new("debug")),
    );
    let text = log_text(dir);
    assert!(
        text.contains("DEBUG switchloft_core: core-debug-marker"),
        "{text}"
    );
    assert!(text.contains("DEBUG hyper: hyper-debug-marker"), "{text}");
}

#[test]
fn without_switchloft_log_debug_and_third_party_info_are_filtered() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        tracing::debug!(target: "switchloft_core", "core-debug-marker");
        tracing::info!(target: "hyper", "hyper-info-marker");
        tracing::info!(target: "switchloft_core", "core-info-marker");
        tracing::warn!(target: "hyper", "hyper-warn-marker");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("ac4-default");
    let dir = &tmp.0;
    run_child(
        "without_switchloft_log_debug_and_third_party_info_are_filtered",
        dir,
        None,
    );
    let text = log_text(dir);
    assert!(!text.contains("core-debug-marker"), "{text}");
    assert!(!text.contains("hyper-info-marker"), "{text}");
    assert!(text.contains("core-info-marker"), "{text}");
    assert!(text.contains("hyper-warn-marker"), "{text}");
}

#[test]
fn invalid_switchloft_log_starts_with_the_default_filter_and_a_warning() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        assert!(
            matches!(guard.warnings(), [LogWarning::InvalidFilter { .. }]),
            "{:?}",
            guard.warnings()
        );
        tracing::debug!(target: "switchloft_core", "core-debug-marker");
        tracing::info!(target: "switchloft_core", "core-info-marker");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("invalid-filter");
    let dir = &tmp.0;
    run_child(
        "invalid_switchloft_log_starts_with_the_default_filter_and_a_warning",
        dir,
        Some(OsStr::new("switchloft_core=bogus")),
    );
    let text = log_text(dir);
    // A constant message with the warning as a field, so the Diagnostics
    // page (#104) can find these lines.
    assert!(
        text.contains(
            "WARN switchloft_sys::logging::setup: logging setup degraded warning=SWITCHLOFT_LOG is not a valid filter"
        ),
        "{text}"
    );
    assert!(text.contains("core-info-marker"), "{text}");
    assert!(!text.contains("core-debug-marker"), "{text}");
}

#[test]
fn startup_leaves_the_newest_seven_of_ten_dated_files() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        assert!(guard.warnings().is_empty(), "{:?}", guard.warnings());
        tracing::info!(target: "switchloft_core", "after-prune-marker");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("ac5");
    let dir = &tmp.0;
    // Created newest first, so file times disagree with the dates in the names.
    for d in (1..=10).rev() {
        fs::write(dir.join(format!("switchloft.2001-01-{d:02}.log")), b"old\n").expect("seed");
    }
    fs::write(dir.join("notes.txt"), b"keep me\n").expect("seed");
    run_child(
        "startup_leaves_the_newest_seven_of_ten_dated_files",
        dir,
        None,
    );
    let files = names(dir);
    let dated: Vec<&String> = files.iter().filter(|n| is_daily_log_name(n)).collect();
    // The newest 7 log files: today's new file plus 2001-01-05 .. 2001-01-10.
    assert_eq!(dated.len(), 7, "{files:?}");
    for d in 5..=10 {
        let name = format!("switchloft.2001-01-{d:02}.log");
        assert!(files.contains(&name), "{name} missing: {files:?}");
    }
    for d in 1..=4 {
        let name = format!("switchloft.2001-01-{d:02}.log");
        assert!(!files.contains(&name), "{name} kept: {files:?}");
    }
    assert!(files.contains(&"notes.txt".to_owned()), "{files:?}");
    let today = dated
        .iter()
        .find(|n| !n.starts_with("switchloft.2001-"))
        .expect("today's file");
    let text = fs::read_to_string(dir.join(today)).expect("read today's file");
    assert!(text.contains("after-prune-marker"), "{text}");
}

/// The child body for the unwritable-folder tests.
fn log_with_unwritable_dir(logs_dir: &Path, stderr: bool) {
    let guard = logging::init(LogConfig::new(logs_dir).with_stderr(stderr))
        .expect("init never fails on a bad folder");
    assert!(
        matches!(
            guard.warnings(),
            [LogWarning::FileLoggingUnavailable { logs_dir: d, .. }] if *d == logs_dir
        ),
        "{:?}",
        guard.warnings()
    );
    tracing::info!(target: "switchloft_core", "fallback-marker x-api-key=SECRET");
    drop(guard);
}

/// Parent side of the two tests with a folder that can't be created.
fn check_unwritable_dir(test: &str) {
    let tmp = TempDir::new(test);
    let dir = &tmp.0;
    // `logs_dir` is under a regular file, so it can't be created anywhere.
    fs::write(dir.join("file"), b"not a folder\n").expect("seed");
    let output = run_child(test, dir, None);
    check_fallback_stderr(&output);
    assert!(dir.join("file").is_file());
}

/// Asserts the child logged the scrubbed marker to stderr exactly once,
/// after the fallback warning.
fn check_fallback_stderr(output: &Output) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.matches("fallback-marker x-api-key=***").count(),
        1,
        "{stderr}"
    );
    assert!(stderr.contains(FOLDER_WARNING), "{stderr}");
    assert!(!stderr.contains("SECRET"), "{stderr}");
}

#[test]
fn unwritable_logs_dir_still_logs_to_stderr_with_a_warning() {
    if let Some(dir) = child_dir() {
        log_with_unwritable_dir(&dir.join("file").join("logs"), false);
        return;
    }
    check_unwritable_dir("unwritable_logs_dir_still_logs_to_stderr_with_a_warning");
}

#[test]
fn unwritable_logs_dir_with_stderr_set_logs_each_line_once() {
    if let Some(dir) = child_dir() {
        log_with_unwritable_dir(&dir.join("file").join("logs"), true);
        return;
    }
    check_unwritable_dir("unwritable_logs_dir_with_stderr_set_logs_each_line_once");
}

#[test]
fn setup_warning_reaches_stderr_when_switchloft_log_leaves_it_out() {
    if let Some(dir) = child_dir() {
        let logs_dir = dir.join("file").join("logs");
        let guard = logging::init(LogConfig::new(&logs_dir)).expect("init");
        assert!(
            matches!(
                guard.warnings(),
                [LogWarning::FileLoggingUnavailable { .. }]
            ),
            "{:?}",
            guard.warnings()
        );
        drop(guard);
        return;
    }
    let tmp = TempDir::new("setup-warning");
    let dir = &tmp.0;
    fs::write(dir.join("file"), b"not a folder\n").expect("seed");
    // A valid filter that says nothing about `switchloft_sys`.
    let output = run_child(
        "setup_warning_reaches_stderr_when_switchloft_log_leaves_it_out",
        dir,
        Some(OsStr::new("hyper=info")),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(FOLDER_WARNING), "{stderr}");
}

#[test]
fn setup_warning_reaches_stderr_when_the_level_is_error() {
    if let Some(dir) = child_dir() {
        let config = LogConfig::new(dir.join("file").join("logs")).with_level(Level::ERROR);
        let guard = logging::init(config).expect("init");
        assert!(
            matches!(
                guard.warnings(),
                [LogWarning::FileLoggingUnavailable { .. }]
            ),
            "{:?}",
            guard.warnings()
        );
        drop(guard);
        return;
    }
    let tmp = TempDir::new("setup-warning-error");
    let dir = &tmp.0;
    fs::write(dir.join("file"), b"not a folder\n").expect("seed");
    let output = run_child(
        "setup_warning_reaches_stderr_when_the_level_is_error",
        dir,
        None,
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(FOLDER_WARNING), "{stderr}");
}

#[test]
fn second_init_returns_an_error_and_keeps_the_first_subscriber() {
    if let Some(dir) = child_dir() {
        let first = logging::init(LogConfig::new(dir.join("a"))).expect("first init");
        let second = logging::init(LogConfig::new(dir.join("b")));
        assert_eq!(second.err(), Some(LogInitError::AlreadyInitialized));
        tracing::info!(target: "switchloft_core", "after-second-init-marker");
        drop(first);
        return;
    }
    let tmp = TempDir::new("r8");
    let dir = &tmp.0;
    run_child(
        "second_init_returns_an_error_and_keeps_the_first_subscriber",
        dir,
        None,
    );
    let text = log_text(&dir.join("a"));
    assert!(text.contains("after-second-init-marker"), "{text}");
    assert!(
        !dir.join("b").exists(),
        "the second init touched its folder"
    );
}

#[test]
fn init_after_another_global_subscriber_fails_every_time_and_leaves_the_folder_alone() {
    if let Some(dir) = child_dir() {
        tracing::subscriber::set_global_default(tracing::subscriber::NoSubscriber::default())
            .expect("the other subscriber installs");
        let logs_dir = dir.join("logs");
        // A retry gets the same answer: Switchloft logging was never installed.
        for attempt in 1..=2 {
            let result = logging::init(LogConfig::new(&logs_dir));
            assert_eq!(
                result.err(),
                Some(LogInitError::GlobalSubscriberAlreadySet),
                "attempt {attempt}"
            );
        }
        return;
    }
    let tmp = TempDir::new("other-subscriber");
    let dir = &tmp.0;
    run_child(
        "init_after_another_global_subscriber_fails_every_time_and_leaves_the_folder_alone",
        dir,
        None,
    );
    assert!(
        !dir.join("logs").exists(),
        "init created the logs folder: {:?}",
        names(dir)
    );
}

#[test]
fn init_after_a_scoped_subscriber_was_used_still_installs_logging() {
    if let Some(dir) = child_dir() {
        // A scoped subscriber (a test helper, a capture) is not a global one,
        // but `tracing` remembers that one was ever set.
        tracing::subscriber::with_default(tracing::subscriber::NoSubscriber::default(), || {
            tracing::info!(target: "switchloft_core", "inside-scope-marker");
        });
        let guard = logging::init(LogConfig::new(&dir)).expect("init installs logging");
        assert!(guard.warnings().is_empty(), "{:?}", guard.warnings());
        tracing::info!(target: "switchloft_core", "after-scoped-marker");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("after-scoped");
    let dir = &tmp.0;
    run_child(
        "init_after_a_scoped_subscriber_was_used_still_installs_logging",
        dir,
        None,
    );
    let text = log_text(dir);
    assert!(text.contains("after-scoped-marker"), "{text}");
    // That line went to the scoped subscriber, not to the file.
    assert!(!text.contains("inside-scope-marker"), "{text}");
}

#[cfg(unix)]
#[test]
fn read_only_logs_dir_still_logs_to_stderr_with_a_warning() {
    use std::os::unix::fs::PermissionsExt;
    if let Some(dir) = child_dir() {
        log_with_unwritable_dir(&dir.join("logs"), false);
        return;
    }
    let tmp = TempDir::new("read-only");
    // The folder exists, but no file can be created in it. It stays empty,
    // so TempDir can still remove it.
    let logs_dir = tmp.0.join("logs");
    fs::create_dir(&logs_dir).expect("seed");
    fs::set_permissions(&logs_dir, fs::Permissions::from_mode(0o555)).expect("read-only");
    // Root ignores permissions; skip rather than pass vacuously.
    if fs::write(logs_dir.join("probe"), b"").is_ok() {
        eprintln!("skipped: this user can write to a read-only folder (root?)");
        return;
    }
    let output = run_child(
        "read_only_logs_dir_still_logs_to_stderr_with_a_warning",
        &tmp.0,
        None,
    );
    check_fallback_stderr(&output);
    assert!(names(&logs_dir).is_empty(), "{:?}", names(&logs_dir));
}

#[cfg(unix)]
#[test]
fn non_utf8_switchloft_log_starts_with_the_default_filter_and_a_warning() {
    use std::os::unix::ffi::OsStrExt;
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        assert!(
            matches!(
                guard.warnings(),
                [LogWarning::InvalidFilter { reason }] if reason.contains("UTF-8")
            ),
            "{:?}",
            guard.warnings()
        );
        tracing::debug!(target: "switchloft_core", "core-debug-marker");
        tracing::info!(target: "switchloft_core", "core-info-marker");
        drop(guard);
        return;
    }
    let tmp = TempDir::new("non-utf8-filter");
    let dir = &tmp.0;
    run_child(
        "non_utf8_switchloft_log_starts_with_the_default_filter_and_a_warning",
        dir,
        Some(OsStr::from_bytes(b"debug\xff")),
    );
    let text = log_text(dir);
    assert!(
        text.contains(
            "WARN switchloft_sys::logging::setup: logging setup degraded warning=SWITCHLOFT_LOG is not a valid filter (the value is not valid UTF-8)"
        ),
        "{text}"
    );
    assert!(text.contains("core-info-marker"), "{text}");
    assert!(!text.contains("core-debug-marker"), "{text}");
}

/// The flush test logs from this many threads at once.
const LOGGING_THREADS: usize = 4;
/// How many lines each of those threads logs.
const LINES_PER_THREAD: usize = 25;
/// How many lines the flush test logs before it drops the guard. Few enough
/// that even a slow disk writes them well within the guard's 1 s wait; the
/// unit test `dropping_a_writer_guard_writes_every_queued_line_first` proves
/// queued lines are written, with the writer held until they are queued.
const QUEUED_LINES: usize = LOGGING_THREADS * LINES_PER_THREAD;

#[test]
fn dropping_the_guard_writes_every_queued_line_before_it_returns() {
    if let Some(dir) = child_dir() {
        let guard = logging::init(LogConfig::new(&dir)).expect("init");
        std::thread::scope(|scope| {
            for thread in 0..LOGGING_THREADS {
                scope.spawn(move || {
                    for n in 0..LINES_PER_THREAD {
                        tracing::info!(target: "switchloft_core", thread, n, "queued-line");
                    }
                });
            }
        });
        drop(guard);
        // Read in the child, before it exits: dropping the guard has already
        // waited for the writer thread to write every queued line (R2).
        let text = log_text(&dir);
        assert_eq!(text.matches("queued-line").count(), QUEUED_LINES);
        return;
    }
    let tmp = TempDir::new("flush");
    let dir = &tmp.0;
    run_child(
        "dropping_the_guard_writes_every_queued_line_before_it_returns",
        dir,
        None,
    );
    let text = log_text(dir);
    assert_eq!(text.matches("queued-line").count(), QUEUED_LINES);
}
