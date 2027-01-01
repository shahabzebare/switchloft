//! From the core's events to batches for Dart (Plan §2, Threading; spec
//! M1-16, R4).
//!
//! One task reads the core's events all the time, whether Dart listens or
//! not: a full channel would hold the sockets up. It keeps the newest event of
//! each server, session and `add_server` call, and sends what it has once the
//! oldest of them has waited for 16 ms, or 250 ms while the window is hidden.
//! Chats are kept the same way, each by itself (spec M3-09, R11), and so are
//! each chat's messages (spec M3-10, R10). With nothing to send it has no
//! timer.
//!
//! **Newest, but nothing lost.** The newest event of a thing is enough: it
//! says everything about it, or, for a `ChatChanged`, where the chat goes now
//! (Dart reads the row). But for these cases:
//! - A status says nothing about the rest of its session. So a status that
//!   comes after a whole session goes into it.
//! - A removal stays. The core sends a session's events in the order it
//!   stores them, and a status only for a session it has stored, so what comes
//!   after a removal is a whole session. A status that comes after a removal
//!   anyway is old, and is dropped. A whole session means that the session is
//!   back: it goes after the removal, so that Dart drops the old one first. If
//!   it goes again in the same batch, Dart may hear the removal twice.
//! - A chat follows the same rules as a whole session: the newest change
//!   replaces the one that waits, and a removal replaces a change. A change
//!   after a removal is the chat coming back: it goes after the removal, so
//!   that Dart drops the old row first.
//! - A chat's messages are not one thing but many: a `MessagesChanged` says
//!   which of them changed. So two of the same chat become one, with the
//!   row ids of both, each once, in the order they first changed: a patch
//!   and an upsert of the same message tell it once. Past
//!   [`MAX_TOLD_MESSAGES`](convert::MAX_TOLD_MESSAGES) row ids, the list becomes empty, which means
//!   "read again what you show", and it stays empty for the rest of the
//!   batch. It keeps the place where the chat's messages first changed. A
//!   chat's messages are another thing than the chat's row: a `ChatChanged`
//!   and a `ChatRemoved` don't touch them.
//! - The people of a session whose avatars changed (spec M3-22) are one
//!   thing: two of their events become one, with the ids of both, each
//!   once, in the order they first came.
//! - Two errors are two things, unless they say the same.
//!
//! **A removed server.** What the core had already said about it can still be
//! on its way. `remove_server` calls [`Events::server_removed`] before it
//! returns, and from then on only `SessionRemoved` gets through for it: its
//! chats' and their messages' events are dropped too.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use switchloft_core::app::WindowState;
use switchloft_core::events::UiEvent as CoreEvent;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until};

use crate::convert::{self, told_messages};
use crate::dto::{ChatRef, MediaVariant, MsgRef, SessionRef, UiEvent, UiEventBatch};

/// How long an event waits for others while the window is visible.
pub(crate) const VISIBLE_INTERVAL: Duration = Duration::from_millis(16);

/// The same while it is hidden.
pub(crate) const HIDDEN_INTERVAL: Duration = Duration::from_millis(250);

/// Where the batches go: Dart's stream.
///
/// It has no way to send an error but as a [`UiEvent::Error`]. The generated
/// Dart code reads a stream's own errors as text, whatever type they have here,
/// so a [`BridgeError`](crate::dto::BridgeError) would arrive garbled.
pub(crate) trait BatchSink: Send + 'static {
    /// Returns `false` once nobody listens any more.
    fn send(&self, batch: UiEventBatch) -> bool;
}

impl BatchSink for crate::frb_generated::StreamSink<UiEventBatch> {
    fn send(&self, batch: UiEventBatch) -> bool {
        self.add(batch).is_ok()
    }
}

/// What the bridge tells the task.
enum Command {
    /// Dart listens.
    Subscribe(Box<dyn BatchSink>),
    /// An event that doesn't come from the core.
    Push(Box<UiEvent>),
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
        self.tell(Command::Push(Box::new(event)));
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
    mut window: watch::Receiver<WindowState>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let mut sink: Option<Box<dyn BatchSink>> = None;
    let mut pending = Pending::default();
    loop {
        let interval = if window.borrow_and_update().visible {
            VISIBLE_INTERVAL
        } else {
            HIDDEN_INTERVAL
        };
        // Without a listener the events wait, and nothing else does.
        let due = pending.since.filter(|_| sink.is_some());
        let timer = async {
            match due {
                Some(since) => sleep_until(since + interval).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            event = core.recv() => match event {
                Some(event) => {
                    for event in convert::event(event) {
                        pending.push(event);
                    }
                }
                // The core has stopped: the app is shutting down.
                None => return,
            },
            command = commands.recv() => match command {
                Some(Command::Subscribe(new)) => sink = Some(new),
                Some(Command::Push(event)) => pending.push(*event),
                Some(Command::ServerRemoved(id, known)) => {
                    pending.forget_server(id);
                    let _ = known.send(());
                }
                None => return,
            },
            // Another interval counts for what waits already.
            changed = window.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            () = timer => {
                let batch = pending.take();
                // Whoever listens next asks for the lists first, so it misses
                // nothing of this batch.
                if sink.as_ref().is_some_and(|sink| !sink.send(batch)) {
                    sink = None;
                }
            }
        }
    }
}

/// What an event is about. An error is about nothing.
#[derive(PartialEq, Eq, Hash)]
enum Key {
    Server(String),
    Session(SessionRef),
    /// An `add_server` call.
    Call(String),
    /// One file of a message's media.
    Media(MsgRef, MediaVariant),
    /// One chat.
    Chat(ChatRef),
    /// The messages of one chat.
    Messages(ChatRef),
    /// The avatars of people without a chat, of one session.
    ContactAvatars(SessionRef),
}

impl Key {
    fn of(event: &UiEvent) -> Option<Self> {
        Some(match event {
            UiEvent::ServerChanged(server) => Self::Server(server.id.clone()),
            UiEvent::SessionUpsert(session) => Self::Session(SessionRef {
                server_id: session.server_id.clone(),
                name: session.name.clone(),
            }),
            UiEvent::SessionStatus { session, .. } | UiEvent::SessionRemoved(session) => {
                Self::Session(session.clone())
            }
            UiEvent::ProbeProgress { request_id, .. } => Self::Call(request_id.clone()),
            UiEvent::MediaReady { msg, variant, .. } => Self::Media(msg.clone(), *variant),
            UiEvent::ChatChanged { chat, .. } | UiEvent::ChatRemoved { chat, .. } => {
                Self::Chat(chat.clone())
            }
            UiEvent::MessagesChanged { chat, .. } => Self::Messages(chat.clone()),
            UiEvent::ContactAvatars { session, .. } => Self::ContactAvatars(session.clone()),
            UiEvent::Error(_) => return None,
        })
    }

    /// The server it belongs to.
    fn server(&self) -> Option<&str> {
        match self {
            Self::Server(id) => Some(id),
            Self::Session(session) | Self::ContactAvatars(session) => Some(&session.server_id),
            Self::Media(msg, _) => Some(&msg.server_id),
            Self::Chat(chat) | Self::Messages(chat) => Some(&chat.server_id),
            Self::Call(_) => None,
        }
    }
}

/// The events that wait for the next batch.
#[derive(Default)]
struct Pending {
    /// In the order their things first changed. A session or a chat that
    /// came back is where it came back, after its removal.
    events: Vec<UiEvent>,
    /// Where the newest event of each thing is in `events`.
    places: HashMap<Key, usize>,
    /// When the first of them came. `None` while there are none.
    since: Option<Instant>,
    /// The servers that were removed in this run. Ids are never used again.
    removed: HashSet<String>,
}

impl Pending {
    fn push(&mut self, event: UiEvent) {
        let Some(key) = Key::of(&event) else {
            if !self.events.contains(&event) {
                self.add(event);
            }
            return;
        };
        // Of a removed server, Dart only hears that its sessions are gone.
        let is_removed = key.server().is_some_and(|id| self.removed.contains(id));
        if is_removed && !matches!(event, UiEvent::SessionRemoved(_)) {
            return;
        }
        match self.places.get(&key) {
            Some(&place) => {
                if let Some(after) = merge(&mut self.events[place], event) {
                    self.places.insert(key, self.events.len());
                    self.add(after);
                }
            }
            None => {
                self.places.insert(key, self.events.len());
                self.add(event);
            }
        }
    }

    fn add(&mut self, event: UiEvent) {
        self.events.push(event);
        self.since.get_or_insert_with(Instant::now);
    }

    /// Drops what waits about a server that is gone, and what still comes.
    fn forget_server(&mut self, id: String) {
        self.removed.insert(id);
        let since = self.since;
        let events = self.take().events;
        for event in events {
            self.push(event);
        }
        // What is left has waited since then.
        self.since = since.filter(|_| !self.events.is_empty());
    }

    fn take(&mut self) -> UiEventBatch {
        self.places.clear();
        self.since = None;
        UiEventBatch {
            events: std::mem::take(&mut self.events),
        }
    }
}

/// Puts a newer event about the same thing over the one that waits, or into
/// it: a status into its whole session, and a chat's changed messages into
/// those that wait. Drops a status of a session that is gone. Returns the
/// event instead when it has to come after the one that waits: a session or
/// a chat that is back after its removal.
#[must_use = "an event it returns goes after the one that waits"]
fn merge(before: &mut UiEvent, event: UiEvent) -> Option<UiEvent> {
    match (before, event) {
        (
            UiEvent::SessionUpsert(session),
            UiEvent::SessionStatus {
                session: _,
                status,
                status_data,
                status_at,
            },
        ) => {
            session.status = status;
            session.status_data = status_data;
            session.status_at = status_at;
            None
        }
        // Of a session that is gone: what it was before it went.
        (UiEvent::SessionRemoved(_), UiEvent::SessionStatus { .. }) => None,
        // The session is back.
        (UiEvent::SessionRemoved(_), event @ UiEvent::SessionUpsert(_)) => Some(event),
        // The chat is back.
        (UiEvent::ChatRemoved { .. }, event @ UiEvent::ChatChanged { .. }) => Some(event),
        // Every message that changed, each once. An empty list is every
        // message, and stays so.
        (UiEvent::MessagesChanged { pks, .. }, UiEvent::MessagesChanged { pks: more, .. }) => {
            if !pks.is_empty() {
                *pks = if more.is_empty() {
                    Vec::new()
                } else {
                    told_messages([std::mem::take(pks), more].concat())
                };
            }
            None
        }
        // Everyone whose avatar changed, each once (spec M3-22).
        (UiEvent::ContactAvatars { ids, .. }, UiEvent::ContactAvatars { ids: more, .. }) => {
            for id in more {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            None
        }
        (before, event) => {
            *before = event;
            None
        }
    }
}

#[cfg(test)]
mod tests;
