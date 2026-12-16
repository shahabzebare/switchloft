//! From the core's events to batches for Dart (Plan §2, Threading; spec
//! M1-16, R4).
//!
//! One task reads the core's events all the time, whether Dart listens or
//! not: a full channel would hold the sockets up. It keeps the newest event of
//! each server, session and `add_server` call, and sends what it has once the
//! oldest of them has waited for 16 ms, or 250 ms while the window is hidden.
//! With nothing to send it has no timer.
//!
//! **Newest, but nothing lost.** An event says everything about its thing, so
//! the newest one is enough, but for one case: a status says nothing about the
//! rest of its session. So a status that comes after a whole session goes into
//! it. Two errors are two things, unless they say the same.
//!
//! **A removed server.** What the core had already said about it can still be
//! on its way. `remove_server` calls [`Events::server_removed`] before it
//! returns, and from then on only `SessionRemoved` gets through for it.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use switchloft_core::app::WindowState;
use switchloft_core::events::UiEvent as CoreEvent;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until};

use crate::convert;
use crate::dto::{BridgeError, SessionDto, SessionRef, UiEvent, UiEventBatch};

/// How long an event waits for others while the window is visible.
pub(crate) const VISIBLE_INTERVAL: Duration = Duration::from_millis(16);

/// The same while it is hidden.
pub(crate) const HIDDEN_INTERVAL: Duration = Duration::from_millis(250);

/// Where the batches go: Dart's stream.
pub(crate) trait BatchSink: Send + 'static {
    /// Returns `false` once nobody listens any more.
    fn send(&self, batch: UiEventBatch) -> bool;
    /// Tells the listener that something is wrong with the stream.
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

/// What the bridge tells the task.
enum Command {
    /// Dart listens.
    Subscribe(Box<dyn BatchSink>),
    /// An event that doesn't come from the core.
    Push(UiEvent),
    /// This server is gone. The answer says that this is known.
    ServerRemoved(String, oneshot::Sender<()>),
}

/// The task's other end. The channel has no limit: only what the user does goes
/// through it, a dozen small messages for each call. Two of the senders can't
/// wait, the callback of `add_server` and the sync `ui_events`.
#[derive(Clone)]
pub(crate) struct Events {
    commands: mpsc::UnboundedSender<Command>,
}

impl Events {
    /// Starts the task. It ends with the core.
    pub(crate) fn start(
        core: mpsc::Receiver<CoreEvent>,
        window: watch::Receiver<WindowState>,
    ) -> Self {
        let (events, task) = Self::new(core, window);
        tokio::spawn(task);
        events
    }

    fn new(
        core: mpsc::Receiver<CoreEvent>,
        window: watch::Receiver<WindowState>,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let (commands, received) = mpsc::unbounded_channel();
        (Self { commands }, run(core, window, received))
    }

    /// Sends the batches to `sink` from now on, and nowhere else.
    pub(crate) fn subscribe(&self, sink: impl BatchSink) {
        self.tell(Command::Subscribe(Box::new(sink)));
    }

    /// Adds an event that doesn't come from the core.
    pub(crate) fn push(&self, event: UiEvent) {
        self.tell(Command::Push(event));
    }

    /// Call it once a server is gone. No batch after this has a
    /// `ServerChanged` for it.
    pub(crate) async fn server_removed(&self, id: String) {
        let (known, heard) = oneshot::channel();
        self.tell(Command::ServerRemoved(id, known));
        // An error means that the task has ended, and the batches with it.
        let _ = heard.await;
    }

    fn tell(&self, command: Command) {
        // The task ends with the core: the app is shutting down.
        let _ = self.commands.send(command);
    }
}

async fn run(
    mut core: mpsc::Receiver<CoreEvent>,
    _window: watch::Receiver<WindowState>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let mut sink: Option<Box<dyn BatchSink>> = None;
    let mut timer = tokio::time::interval(VISIBLE_INTERVAL);
    loop {
        let event = tokio::select! {
            _ = timer.tick() => continue,
            event = core.recv() => event.and_then(convert::event),
            command = commands.recv() => match command {
                None => return,
                Some(Command::Subscribe(new)) => {
                    sink = Some(new);
                    None
                }
                Some(Command::Push(event)) => Some(event),
                Some(Command::ServerRemoved(_, known)) => {
                    let _ = known.send(());
                    None
                }
            },
        };
        if let (Some(sink), Some(event)) = (&sink, event) {
            sink.send(UiEventBatch {
                events: vec![event],
            });
        }
    }
}

#[cfg(test)]
mod tests;
