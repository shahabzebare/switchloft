//! Test helpers for the secrets module: temp folders, a log capture and a
//! cheap KDF setting. Test-only (`#[cfg(test)]`).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use tracing::field::{Field, Visit};
use tracing::{Event, Metadata, Subscriber, span};

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder in the system temp folder, unique to this process and
/// call, removed on drop. Anything already there (a leftover from an earlier
/// process with the same pid) is deleted first.
pub(crate) struct TestDir(PathBuf);

impl TestDir {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-sys-{name}-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the test folder");
        Self(dir)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `dir`, recursively, as (path, bytes).
pub(crate) fn read_all_files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in std::fs::read_dir(&next).expect("read the test folder") {
            let path = entry.expect("a folder entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                let bytes = std::fs::read(&path).expect("read a test file");
                out.push((path, bytes));
            }
        }
    }
    out
}

/// True if `needle` occurs anywhere in `haystack`.
pub(crate) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// A minimal `tracing` subscriber that writes every event and span field into
/// a string, so a test can search what would have been logged. Install it with
/// [`LogCapture::run`]; it records all levels.
#[derive(Clone, Default)]
pub(crate) struct LogCapture(Arc<Mutex<String>>);

impl LogCapture {
    /// Runs `f` with this capture as the thread's subscriber.
    pub(crate) fn run<T>(&self, f: impl FnOnce() -> T) -> T {
        tracing::subscriber::with_default(self.clone(), f)
    }

    /// Everything captured so far.
    pub(crate) fn text(&self) -> String {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn append(&self, f: impl FnOnce(&mut String)) {
        let mut text = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut text);
    }
}

struct Fields<'a>(&'a mut String);

impl Visit for Fields<'_> {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        let _ = write!(self.0, " {}={:?}", field.name(), value);
    }
}

impl Subscriber for LogCapture {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, attrs: &span::Attributes<'_>) -> span::Id {
        self.append(|text| {
            text.push_str("\nspan");
            attrs.record(&mut Fields(text));
        });
        span::Id::from_u64(1)
    }

    fn record(&self, _: &span::Id, values: &span::Record<'_>) {
        self.append(|text| values.record(&mut Fields(text)));
    }

    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

    fn event(&self, event: &Event<'_>) {
        self.append(|text| {
            let _ = write!(text, "\n{}", event.metadata().level());
            event.record(&mut Fields(text));
        });
    }

    fn enter(&self, _: &span::Id) {}

    fn exit(&self, _: &span::Id) {}
}

#[cfg(test)]
mod tests {
    use super::LogCapture;

    /// A callsite that only the test below hits, so its first hit is the
    /// one the test controls.
    fn first_hit_elsewhere_callsite() {
        tracing::warn!(marker = "first-hit-elsewhere", "an event");
    }

    /// `tracing` caches each callsite's interest the first time it fires.
    /// Here another thread, logging into no capture, fires the callsite
    /// first while this thread's capture runs. The capture must still see
    /// this thread's event: secrets tests run in parallel, and their log
    /// assertions must not depend on which thread logged first.
    #[test]
    fn capture_sees_events_from_a_callsite_another_thread_hit_first() {
        let logs = LogCapture::default();
        logs.run(|| {
            std::thread::spawn(first_hit_elsewhere_callsite)
                .join()
                .expect("the other thread does not panic");
            first_hit_elsewhere_callsite();
        });
        assert!(
            logs.text().contains("first-hit-elsewhere"),
            "captured: {:?}",
            logs.text()
        );
    }
}
