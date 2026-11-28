//! The bridge's process-wide state: the one Tokio runtime (Plan §2,
//! Threading), the [`AppInfo`] from the first `init`, and the running ticker.
//! A `BridgeState` per test keeps tests independent of the global one.

use std::sync::{Mutex, OnceLock, PoisonError};

use switchloft_core::demo;
use tokio::runtime::Runtime;
use tokio::sync::mpsc;

use crate::api::{AppInfo, BridgeError, InitConfig, UiEventBatch};

/// Ticks buffered between the core ticker and the forwarder: about one
/// second's worth. The forwarder drains it continuously, so it stays near empty.
const TICK_CHANNEL_CAPACITY: usize = 64;

/// Where the bridge sends batches. `send` returns `false` once the receiver
/// is gone (Dart cancelled the stream), which stops the ticker.
pub(crate) trait BatchSink: Send + 'static {
    fn send(&self, batch: UiEventBatch) -> bool;
    /// Delivers an error to the Dart stream's listener.
    fn send_error(&self, error: BridgeError) -> bool;
}

impl BatchSink for crate::frb_generated::StreamSink<UiEventBatch> {
    fn send(&self, batch: UiEventBatch) -> bool {
        self.add(batch).is_ok()
    }

    fn send_error(&self, error: BridgeError) -> bool {
        self.add_error(error).is_ok()
    }
}

pub(crate) struct BridgeState {
    runtime: OnceLock<Runtime>,
    info: OnceLock<AppInfo>,
    /// Serializes `init` so concurrent calls build one runtime.
    init_lock: Mutex<()>,
    /// The task forwarding ticks to the current Dart stream.
    stream_task: Mutex<Option<tokio::task::AbortHandle>>,
}

pub(crate) static STATE: BridgeState = BridgeState::new();

impl BridgeState {
    pub(crate) const fn new() -> Self {
        Self {
            runtime: OnceLock::new(),
            info: OnceLock::new(),
            init_lock: Mutex::new(()),
            stream_task: Mutex::new(None),
        }
    }

    /// Creates the multi-thread runtime on the first call; later calls (a
    /// Flutter hot restart re-runs `main`) return the same [`AppInfo`].
    pub(crate) fn init(&self, cfg: InitConfig) -> Result<AppInfo, BridgeError> {
        self.init_with(cfg, || {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("switchloft-core")
                .build()
        })
    }

    /// [`Self::init`] with a custom runtime builder (tests use a paused clock).
    pub(crate) fn init_with<F>(&self, _cfg: InitConfig, build: F) -> Result<AppInfo, BridgeError>
    where
        F: FnOnce() -> std::io::Result<Runtime>,
    {
        {
            // Build under a lock, so concurrent calls can't build two runtimes
            // (and no losing runtime is ever dropped inside an async context).
            let _guard = self
                .init_lock
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if self.runtime.get().is_none() {
                let runtime = build().map_err(|_| BridgeError::RuntimeFailed)?;
                let _ = self.runtime.set(runtime);
            }
        }
        // `_cfg` (data dir, locale) is used from M1 on.
        let info = self.info.get_or_init(|| AppInfo {
            core_version: env!("CARGO_PKG_VERSION").to_owned(),
            platform: std::env::consts::OS.to_owned(),
        });
        Ok(info.clone())
    }

    /// The core runtime, once [`Self::init`] has built it.
    pub(crate) fn runtime(&self) -> Option<&Runtime> {
        self.runtime.get()
    }

    /// Starts sending tick batches to `sink`, replacing any previous stream.
    /// Before `init`, it tells the sink's listener and returns the error.
    pub(crate) fn start_ticker<S: BatchSink>(&self, sink: S) -> Result<(), BridgeError> {
        let Some(runtime) = self.runtime.get() else {
            sink.send_error(BridgeError::NotInitialized);
            return Err(BridgeError::NotInitialized);
        };
        let (tx, mut rx) = mpsc::channel::<i64>(TICK_CHANNEL_CAPACITY);
        let forward = runtime.spawn(async move {
            let ticker = tokio::spawn(demo::run_ticker(tx, demo::TICK_PERIOD));
            let mut seq: i64 = 0;
            while let Some(tick) = rx.recv().await {
                seq += 1;
                if !sink.send(UiEventBatch {
                    seq,
                    ticks: vec![tick],
                }) {
                    break; // Dart cancelled the stream.
                }
            }
            // Closing the channel stops the ticker at once: it waits on `tx.closed()`.
            drop(rx);
            let _ = ticker.await;
        });
        let previous = self
            .stream_task
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(forward.abort_handle());
        if let Some(previous) = previous {
            // Aborting drops the old receiver, which also stops the old ticker.
            previous.abort();
        }
        Ok(())
    }
}

/// What `api::ui_events` does, testable without an FRB `StreamSink`.
/// Before `init` the error has already gone to the stream's listener, so it
/// returns `Ok`: an `Err` would surface in Dart as an uncaught async error,
/// because the generated `uiEvents()` doesn't await the call.
pub(crate) fn ui_events_with<S: BatchSink>(
    state: &BridgeState,
    sink: S,
) -> Result<(), BridgeError> {
    match state.start_ticker(sink) {
        Err(BridgeError::NotInitialized) => Ok(()),
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::runtime::Builder;

    use super::*;

    fn cfg(locale: &str) -> InitConfig {
        InitConfig {
            data_dir: String::new(),
            locale: locale.to_owned(),
        }
    }

    /// Records what reaches it and can be closed, like a cancelled Dart stream.
    #[derive(Clone)]
    struct TestSink {
        received: Arc<AtomicI64>,
        last_tick: Arc<AtomicI64>,
        last_seq: Arc<AtomicI64>,
        seq_in_order: Arc<AtomicBool>,
        errors: Arc<Mutex<Vec<BridgeError>>>,
        closed: Arc<AtomicBool>,
    }

    impl Default for TestSink {
        fn default() -> Self {
            Self {
                received: Arc::default(),
                last_tick: Arc::default(),
                last_seq: Arc::default(),
                seq_in_order: Arc::new(AtomicBool::new(true)),
                errors: Arc::default(),
                closed: Arc::default(),
            }
        }
    }

    impl BatchSink for TestSink {
        fn send(&self, batch: UiEventBatch) -> bool {
            if self.closed.load(Ordering::SeqCst) {
                return false;
            }
            self.received.fetch_add(1, Ordering::SeqCst);
            if self.last_seq.swap(batch.seq, Ordering::SeqCst) + 1 != batch.seq {
                self.seq_in_order.store(false, Ordering::SeqCst);
            }
            if let Some(tick) = batch.ticks.last() {
                self.last_tick.store(*tick, Ordering::SeqCst);
            }
            true
        }

        fn send_error(&self, error: BridgeError) -> bool {
            self.errors.lock().expect("lock").push(error);
            true
        }
    }

    /// Advances the paused clock of a current-thread test runtime.
    fn advance(state: &BridgeState, by: Duration) {
        let runtime = state.runtime.get().expect("initialized");
        // Create the sleep inside the runtime: it needs the runtime's timer.
        runtime.block_on(async move { tokio::time::sleep(by).await });
    }

    fn init_paused(state: &BridgeState) -> AppInfo {
        state
            .init_with(cfg("en"), || {
                Builder::new_current_thread()
                    .enable_time()
                    .start_paused(true)
                    .build()
            })
            .expect("init succeeds")
    }

    fn current_stream_task(state: &BridgeState) -> tokio::task::AbortHandle {
        state
            .stream_task
            .lock()
            .expect("lock")
            .clone()
            .expect("a stream task ran")
    }

    #[test]
    fn init_returns_the_core_version_and_platform() {
        let state = BridgeState::new();
        let info = state.init(cfg("en")).expect("init succeeds");
        assert_eq!(info.core_version, env!("CARGO_PKG_VERSION"));
        assert_eq!(info.platform, std::env::consts::OS);
    }

    #[test]
    fn a_second_init_builds_no_second_runtime() {
        let state = BridgeState::new();
        let builds = AtomicUsize::new(0);
        let build = || {
            builds.fetch_add(1, Ordering::SeqCst);
            Builder::new_current_thread().build()
        };
        let first = state.init_with(cfg("en"), build).expect("first init");
        let second = state.init_with(cfg("ar"), build).expect("second init");
        assert_eq!(first, second);
        assert_eq!(builds.load(Ordering::SeqCst), 1, "one runtime built");
    }

    #[test]
    fn init_builds_the_runtime_under_its_lock() {
        let state = BridgeState::new();
        state
            .init_with(cfg("en"), || {
                assert!(
                    state.init_lock.try_lock().is_err(),
                    "init holds its lock while building, so a concurrent init can't build a second runtime"
                );
                Builder::new_current_thread().build()
            })
            .expect("init succeeds");
    }

    #[test]
    fn ui_events_before_init_errors_and_tells_the_stream() {
        let state = BridgeState::new();
        let sink = TestSink::default();
        assert_eq!(
            state.start_ticker(sink.clone()),
            Err(BridgeError::NotInitialized)
        );
        assert_eq!(
            *sink.errors.lock().expect("lock"),
            vec![BridgeError::NotInitialized],
            "the Dart listener sees the error"
        );
    }

    #[test]
    fn ticks_reach_the_sink_about_every_16_ms_in_order() {
        let state = BridgeState::new();
        init_paused(&state);
        let sink = TestSink::default();
        state.start_ticker(sink.clone()).expect("ticker starts");
        advance(&state, Duration::from_secs(1));
        let received = sink.received.load(Ordering::SeqCst);
        assert!(
            (62..=64).contains(&received),
            "got {received} batches in one second"
        );
        assert_eq!(
            sink.last_tick.load(Ordering::SeqCst),
            received,
            "ticks count up from 1"
        );
        assert!(
            sink.seq_in_order.load(Ordering::SeqCst),
            "seq increases by one"
        );
    }

    #[test]
    fn the_stream_task_stops_within_one_tick_of_cancelling() {
        let state = BridgeState::new();
        init_paused(&state);
        let sink = TestSink::default();
        state.start_ticker(sink.clone()).expect("ticker starts");
        advance(&state, Duration::from_millis(100));
        sink.closed.store(true, Ordering::SeqCst);
        advance(&state, demo::TICK_PERIOD);
        assert!(
            current_stream_task(&state).is_finished(),
            "stopped within one tick"
        );
    }

    #[test]
    fn a_new_ui_events_call_replaces_and_stops_the_previous_stream() {
        let state = BridgeState::new();
        init_paused(&state);
        let first = TestSink::default();
        let second = TestSink::default();
        state.start_ticker(first.clone()).expect("first stream");
        advance(&state, Duration::from_millis(100));
        let first_task = current_stream_task(&state);
        state.start_ticker(second.clone()).expect("second stream");
        let first_count = first.received.load(Ordering::SeqCst);
        advance(&state, Duration::from_millis(100));
        assert!(first_task.is_finished(), "the old stream task stopped");
        assert_eq!(
            first.received.load(Ordering::SeqCst),
            first_count,
            "the old stream got nothing more"
        );
        assert!(
            second.received.load(Ordering::SeqCst) > 0,
            "the new stream gets ticks"
        );
    }

    #[test]
    fn ui_events_before_init_reports_through_the_stream_only() {
        let state = BridgeState::new();
        let sink = TestSink::default();
        assert_eq!(
            ui_events_with(&state, sink.clone()),
            Ok(()),
            "no Err for Dart to leave uncaught"
        );
        assert_eq!(
            *sink.errors.lock().expect("lock"),
            vec![BridgeError::NotInitialized]
        );
    }

    #[test]
    fn ui_events_after_init_starts_the_stream() {
        let state = BridgeState::new();
        init_paused(&state);
        let sink = TestSink::default();
        assert_eq!(ui_events_with(&state, sink.clone()), Ok(()));
        advance(&state, Duration::from_millis(100));
        assert!(sink.received.load(Ordering::SeqCst) > 0);
        assert!(sink.errors.lock().expect("lock").is_empty());
    }
}
