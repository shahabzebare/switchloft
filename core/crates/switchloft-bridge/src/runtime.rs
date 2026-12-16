//! The process's one Tokio runtime (Plan §2, Threading), and the
//! flutter_rust_bridge handler that runs the async calls from Dart on it.
//!
//! flutter_rust_bridge would start a runtime of its own for them. With this
//! handler the first call starts ours, and that call is `init`.

use std::future::Future;
use std::io;
use std::sync::{Mutex, OnceLock, PoisonError};

use flutter_rust_bridge::for_generated::{
    BaseAsyncRuntime, NoOpErrorListener, SimpleExecutor, SimpleHandler, SimpleThreadPool,
};
use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

use crate::dto::{BridgeError, ErrorCode};

/// The name of the runtime's threads.
const THREAD_NAME: &str = "switchloft-core";

/// The one runtime of this process.
pub(crate) static RUNTIME: CoreRuntime = CoreRuntime::new(|| {
    Builder::new_multi_thread()
        .enable_all()
        .thread_name(THREAD_NAME)
        .build()
});

/// A runtime that starts when it is needed for the first time.
pub struct CoreRuntime {
    runtime: OnceLock<Runtime>,
    /// Held while the runtime is built, so that two calls can't build two.
    building: Mutex<()>,
    build: fn() -> io::Result<Runtime>,
}

impl CoreRuntime {
    const fn new(build: fn() -> io::Result<Runtime>) -> Self {
        Self {
            runtime: OnceLock::new(),
            building: Mutex::new(()),
            build,
        }
    }

    /// The runtime. It is started if it isn't running.
    pub(crate) fn get(&self) -> Result<&Runtime, BridgeError> {
        if let Some(runtime) = self.runtime.get() {
            return Ok(runtime);
        }
        let _building = self.building.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(runtime) = self.runtime.get() {
            return Ok(runtime);
        }
        let runtime = (self.build)().map_err(|error| BridgeError {
            code: ErrorCode::Internal,
            message: format!("the core's threads can't be started: {error}"),
            trace_id: None,
        })?;
        Ok(self.runtime.get_or_init(|| runtime))
    }
}

/// Runs the futures of flutter_rust_bridge on a [`CoreRuntime`].
pub struct OnCoreRuntime(&'static CoreRuntime);

impl BaseAsyncRuntime for OnCoreRuntime {
    fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self.0.get() {
            Ok(runtime) => runtime.spawn(future),
            Err(_) => answer_without_threads(future),
        }
    }
}

/// Runs a call from Dart to its end right here.
///
/// The OS gave the core no threads, but the call still needs an answer: `init`
/// finds the same error and returns it, and without an `init` every other
/// function returns at once too.
fn answer_without_threads<F>(future: F) -> JoinHandle<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let runtime = Builder::new_current_thread()
        .build()
        .expect("a runtime without threads, timers and I/O asks the OS for nothing");
    runtime.block_on(async {
        let call = tokio::spawn(future);
        while !call.is_finished() {
            tokio::task::yield_now().await;
        }
        call
    })
}

/// flutter_rust_bridge's own handler, but for the runtime.
pub type BridgeHandler = SimpleHandler<
    SimpleExecutor<NoOpErrorListener, SimpleThreadPool, OnCoreRuntime>,
    NoOpErrorListener,
>;

/// The handler for every call from Dart.
pub(crate) fn handler() -> BridgeHandler {
    SimpleHandler::new(
        SimpleExecutor::new(
            NoOpErrorListener,
            SimpleThreadPool::default(),
            OnCoreRuntime(&RUNTIME),
        ),
        NoOpErrorListener,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc;
    use std::time::Duration;

    use flutter_rust_bridge::Handler;
    use flutter_rust_bridge::for_generated::{
        FLUTTER_RUST_BRIDGE_RUNTIME_VERSION, FfiCallMode, SseCodec, TaskInfo,
    };

    use super::*;
    use crate::frb_generated::FLUTTER_RUST_BRIDGE_CODEGEN_VERSION;
    // The one the generated code uses.
    use crate::frb_generated::FLUTTER_RUST_BRIDGE_HANDLER;

    const WAIT: Duration = Duration::from_secs(10);

    /// Plan §2 (added to the spec from P0-05): one Tokio runtime. An async
    /// call from Dart runs on the core's threads, and flutter_rust_bridge has
    /// started none of its own.
    #[test]
    fn an_async_call_from_dart_runs_on_the_cores_threads() {
        let (name, named) = mpsc::channel();
        let call = TaskInfo {
            port: Some(0),
            debug_name: "a call",
            mode: FfiCallMode::Normal,
        };
        FLUTTER_RUST_BRIDGE_HANDLER.wrap_async::<SseCodec, _, _, _>(call, move || {
            move |_| async move {
                let thread = std::thread::current();
                let _ = name.send(thread.name().map(str::to_owned));
                // No answer: there is no Dart to send it to.
                std::future::pending().await
            }
        });
        let thread = named.recv_timeout(WAIT).expect("the call runs");
        assert_eq!(thread.as_deref(), Some(THREAD_NAME));

        #[cfg(target_os = "linux")]
        {
            let tasks = std::fs::read_dir("/proc/self/task").expect("lists the threads");
            let names: Vec<String> = tasks
                .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
                .map(|name| name.trim().to_owned())
                .collect();
            assert!(names.iter().any(|name| name == THREAD_NAME), "{names:?}");
            // Linux cuts a name off after 15 letters.
            let others = names.iter().filter(|name| name.starts_with("tokio-"));
            assert_eq!(others.count(), 0, "{names:?}");
        }
    }

    /// Two first calls at once, as Dart can make them.
    #[test]
    fn two_threads_start_one_runtime() {
        static BUILT: AtomicUsize = AtomicUsize::new(0);
        static ONE: CoreRuntime = CoreRuntime::new(|| {
            BUILT.fetch_add(1, Ordering::SeqCst);
            Builder::new_current_thread().build()
        });
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| ONE.get().map(|_| ()).expect("starts"));
            }
        });
        assert_eq!(BUILT.load(Ordering::SeqCst), 1);
    }

    /// A call is answered even when the OS has no threads left, with an error
    /// that Dart can show.
    #[test]
    fn a_call_is_answered_when_the_runtime_cannot_start() {
        static NONE: CoreRuntime = CoreRuntime::new(|| Err(io::Error::other("no threads left")));
        let call = OnCoreRuntime(&NONE).spawn(async { NONE.get().map(|_| ()) });
        assert!(call.is_finished(), "nothing is left that could run it");
        let runtime = Builder::new_current_thread().build().expect("a runtime");
        let error = runtime
            .block_on(call)
            .expect("no panic")
            .expect_err("the same error");
        assert_eq!(error.code, ErrorCode::Internal);
        assert!(error.message.contains("no threads left"), "{error:?}");
    }

    /// The default handler checks this at its start. Ours is made without it.
    #[test]
    fn the_generated_code_matches_the_bridge_crate() {
        assert_eq!(
            FLUTTER_RUST_BRIDGE_CODEGEN_VERSION,
            FLUTTER_RUST_BRIDGE_RUNTIME_VERSION
        );
    }
}
