//! The bridge's process-wide state: the one Tokio runtime (Plan §2,
//! Threading), the [`AppInfo`] from the first `init`, and the running ticker.
//! A `BridgeState` per test keeps tests independent of the global one.

use std::sync::{Mutex, OnceLock};

use tokio::runtime::Runtime;

use crate::api::{AppInfo, BridgeError, InitConfig, UiEventBatch};

/// Where the bridge sends batches. `send` returns `false` once the receiver
/// is gone (Dart cancelled the stream), which stops the ticker.
pub(crate) trait BatchSink: Send + 'static {
    fn send(&self, batch: UiEventBatch) -> bool;
}

impl BatchSink for crate::frb_generated::StreamSink<UiEventBatch> {
    fn send(&self, batch: UiEventBatch) -> bool {
        self.add(batch).is_ok()
    }
}

pub(crate) struct BridgeState {
    runtime: OnceLock<Runtime>,
    info: OnceLock<AppInfo>,
    ticker: Mutex<Option<tokio::task::AbortHandle>>,
}

pub(crate) static STATE: BridgeState = BridgeState::new();

impl BridgeState {
    pub(crate) const fn new() -> Self {
        Self { runtime: OnceLock::new(), info: OnceLock::new(), ticker: Mutex::new(None) }
    }

    pub(crate) fn init(&self, _cfg: InitConfig) -> Result<AppInfo, BridgeError> {
        // Stub for the red step.
        Err(BridgeError::RuntimeFailed)
    }

    pub(crate) fn init_with<F>(&self, _cfg: InitConfig, _build: F) -> Result<AppInfo, BridgeError>
    where
        F: FnOnce() -> std::io::Result<Runtime>,
    {
        // Stub for the red step.
        Err(BridgeError::RuntimeFailed)
    }

    pub(crate) fn start_ticker<S: BatchSink>(&self, _sink: S) -> Result<(), BridgeError> {
        // Stub for the red step.
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
    use std::time::Duration;

    use super::*;

    fn cfg(locale: &str) -> InitConfig {
        InitConfig { data_dir: String::new(), locale: locale.to_owned() }
    }

    /// Counts batches and can be closed, like a Dart stream being cancelled.
    #[derive(Clone, Default)]
    struct TestSink {
        received: Arc<AtomicI64>,
        last_tick: Arc<AtomicI64>,
        closed: Arc<AtomicBool>,
    }

    impl BatchSink for TestSink {
        fn send(&self, batch: UiEventBatch) -> bool {
            if self.closed.load(Ordering::SeqCst) {
                return false;
            }
            self.received.fetch_add(1, Ordering::SeqCst);
            if let Some(tick) = batch.ticks.last() {
                self.last_tick.store(*tick, Ordering::SeqCst);
            }
            true
        }
    }

    /// Advances the paused clock of a current-thread test runtime.
    fn advance(state: &BridgeState, by: Duration) {
        let runtime = state.runtime.get().expect("initialized");
        runtime.block_on(tokio::time::sleep(by));
    }

    fn init_paused(state: &BridgeState) -> AppInfo {
        state
            .init_with(cfg("en"), || {
                tokio::runtime::Builder::new_current_thread()
                    .enable_time()
                    .start_paused(true)
                    .build()
            })
            .expect("init succeeds")
    }

    #[test]
    fn init_returns_the_core_version_and_platform() {
        let state = BridgeState::new();
        let info = state.init(cfg("en")).expect("init succeeds");
        assert_eq!(info.core_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.platform, std::env::consts::OS);
    }

    #[test]
    fn a_second_init_returns_the_same_info_without_a_new_runtime() {
        let state = BridgeState::new();
        let first = state.init(cfg("en")).expect("first init");
        let runtime: *const Runtime = state.runtime.get().expect("runtime");
        let second = state.init(cfg("ar")).expect("second init");
        assert_eq!(first, second);
        assert!(std::ptr::eq(runtime, state.runtime.get().expect("runtime")));
    }

    #[test]
    fn ui_events_before_init_is_an_error() {
        let state = BridgeState::new();
        assert_eq!(state.start_ticker(TestSink::default()), Err(BridgeError::NotInitialized));
    }

    #[test]
    fn ticks_reach_the_sink_about_every_16_ms() {
        let state = BridgeState::new();
        init_paused(&state);
        let sink = TestSink::default();
        state.start_ticker(sink.clone()).expect("ticker starts");
        advance(&state, Duration::from_secs(1));
        let received = sink.received.load(Ordering::SeqCst);
        assert!((62..=64).contains(&received), "got {received} batches in one second");
    }

    #[test]
    fn the_ticker_stops_when_the_stream_is_cancelled() {
        let state = BridgeState::new();
        init_paused(&state);
        let sink = TestSink::default();
        state.start_ticker(sink.clone()).expect("ticker starts");
        advance(&state, Duration::from_millis(100));
        sink.closed.store(true, Ordering::SeqCst);
        advance(&state, Duration::from_millis(32));
        let handle = state.ticker.lock().expect("lock").clone().expect("a ticker ran");
        assert!(handle.is_finished(), "the forwarding task stopped");
    }

    #[test]
    fn a_new_ui_events_call_replaces_the_previous_stream() {
        let state = BridgeState::new();
        init_paused(&state);
        let first = TestSink::default();
        let second = TestSink::default();
        state.start_ticker(first.clone()).expect("first stream");
        advance(&state, Duration::from_millis(100));
        state.start_ticker(second.clone()).expect("second stream");
        let first_count = first.received.load(Ordering::SeqCst);
        advance(&state, Duration::from_millis(100));
        assert_eq!(first.received.load(Ordering::SeqCst), first_count, "the old stream got nothing more");
        assert!(second.received.load(Ordering::SeqCst) > 0, "the new stream gets ticks");
    }
}
