//! The one task behind each socket (spec M1-14 and M1-15). It empties the
//! socket's channel, and stores what each item says about the server and its
//! sessions before it passes the item on.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use switchloft_store::StoreError;
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinSet;
use waha_api::{ApiError, WahaClient};
use waha_types::{Engine, ServerId, Tier, WahaEnvironment};
use waha_ws::{DisconnectReason, Envelope, WsOutput, WsSignal};

use super::{Inner, KeyScope, ServerOutput, ServerState, load_caps};
use crate::caps::Caps;
use crate::diagnostics::SocketErrors;
use crate::events::{Changes, ServerView, UiEvent};
use crate::sessions::{CallRequest, Called, Listed, LiveSessions};

/// How many lifecycle requests may wait for the task. With more, a caller
/// waits too.
const CALLS: usize = 16;

/// Every server's [`ServerState`], and the one way to tell the UI about a
/// server.
#[derive(Default)]
pub(super) struct States {
    states: Mutex<HashMap<ServerId, ServerState>>,
    /// Held by one [`States::tell`] at a time.
    telling: tokio::sync::Mutex<()>,
}

impl States {
    /// A poisoned lock is recovered: every change is one map operation.
    pub(super) fn map(&self) -> MutexGuard<'_, HashMap<ServerId, ServerState>> {
        self.states.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn get(&self, server: ServerId) -> Option<ServerState> {
        self.map().get(&server).cloned()
    }

    /// Returns whether that is a change.
    pub(super) fn set(&self, server: ServerId, state: ServerState) -> bool {
        self.map().insert(server, state.clone()) != Some(state)
    }

    /// Tells the UI how a server is now. Call it after each change to its row
    /// or its state.
    ///
    /// Two changes can happen at once, and what the UI hears last must be the
    /// newest. So nobody passes in what to tell: each call reads it when its
    /// turn comes.
    pub(super) async fn tell(&self, changes: &Changes, id: ServerId) {
        let _turn = self.telling.lock().await;
        let stored = changes.store.read(move |conn| {
            let server = servers::get(conn, id)?;
            Ok(server.zip(Some(sessions::count_by_server(conn, id)?)))
        });
        match stored.await {
            Ok(Some((server, session_count))) => {
                let server = ServerView {
                    server,
                    state: self.get(id),
                    session_count,
                };
                changes.tell(UiEvent::ServerChanged { server }).await;
            }
            // It was removed.
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(server = %id, %error, "the UI was not told about a server");
            }
        }
    }
}

/// What the task works with.
pub(super) struct Pump {
    server: ServerId,
    /// The URL the socket was opened with. While the server moves to another
    /// one, this socket still runs, and what it says is about the old place.
    base_url: String,
    /// The REST client for the same URL and key.
    client: WahaClient,
    changes: Changes,
    caps: Arc<Caps>,
    states: Arc<States>,
    sessions: LiveSessions,
    /// The lifecycle requests for the server's sessions (spec M2-02).
    calls: mpsc::Receiver<CallRequest>,
    /// Where they are sent: see [`Pump::calls`]. The pump holds one too, so
    /// that the channel never closes while it runs.
    to_calls: mpsc::Sender<CallRequest>,
    /// The requests that are out, each in a task of its own.
    out: JoinSet<Called>,
    /// Where every item goes in the end.
    outputs: mpsc::Sender<ServerOutput>,
    /// Hears that the server's sessions were resynced.
    resyncs: broadcast::Sender<ServerId>,
    /// How often in a row the socket dropped or didn't open.
    failures: u32,
    /// Where the socket's errors go (spec M5-05, R3).
    errors: SocketErrors,
    /// What the last event said the server runs.
    runs: Option<Runs>,
}

impl Pump {
    /// The task for a socket of the server `row`, and for a key that reaches
    /// `scope`. It also sends the lifecycle requests of [`Pump::calls`], with
    /// the same client.
    pub(super) fn new(inner: &Inner, row: &Server, scope: KeyScope, client: WahaClient) -> Self {
        let (to_calls, calls) = mpsc::channel(CALLS);
        // What the client may ask depends on it.
        client.set_server_version(row.version.clone());
        let sessions = LiveSessions::new(
            row.id,
            scope,
            client.clone(),
            inner.changes.clone(),
            inner.normalizer.clone(),
            inner.wakes.clock(),
        );
        Self {
            server: row.id,
            base_url: row.base_url.clone(),
            client,
            changes: inner.changes.clone(),
            caps: Arc::clone(&inner.caps),
            states: Arc::clone(&inner.states),
            sessions,
            calls,
            to_calls,
            out: JoinSet::new(),
            outputs: inner.outputs.clone(),
            resyncs: inner.resyncs.clone(),
            failures: 0,
            errors: SocketErrors::new(Arc::clone(&inner.errors), row.id, inner.wakes.clock()),
            runs: None,
        }
    }

    /// Where the lifecycle requests for the server's sessions go. Each is
    /// sent at once, in a task of its own, while the socket is read.
    pub(super) fn calls(&self) -> mpsc::Sender<CallRequest> {
        self.to_calls.clone()
    }

    /// Tells the UI about the server, then `news`, and then works until the
    /// socket's channel closes.
    pub(super) async fn run(mut self, mut socket: mpsc::Receiver<WsOutput>, news: Vec<UiEvent>) {
        self.tell().await;
        for event in news {
            self.changes.tell(event).await;
        }
        loop {
            tokio::select! {
                biased;
                listed = self.sessions.listed() => self.finish_resync(listed).await,
                Some(called) = self.out.join_next() => match called {
                    Ok(called) => self.finish_call(called).await,
                    // Its reply is gone with it, which tells the caller.
                    Err(_) => tracing::error!(server = %self.server, "a session action panicked"),
                },
                Some(request) = self.calls.recv() => {
                    self.out.spawn(self.sessions.call(request));
                }
                output = socket.recv(), if self.sessions.has_room() => {
                    let Some(output) = output else { return };
                    self.handle(output).await;
                }
            }
        }
    }

    /// Stores what one item says, then passes it on. So the consumer hears
    /// about a connect once it is stored, and about a message once the
    /// account it belongs to is known. Only a status that waits for a resync
    /// is stored later.
    pub(super) async fn handle(&mut self, output: WsOutput) {
        match &output {
            WsOutput::Signal(WsSignal::Connected { .. } | WsSignal::Reconnected { .. }) => {
                self.on_open().await;
            }
            WsOutput::Signal(WsSignal::Disconnected { reason, .. }) => self.on_drop(reason).await,
            WsOutput::Event(envelope) => {
                self.learn_runs(envelope).await;
                self.sessions.on_event(envelope).await;
                self.tell_new_count().await;
            }
        }
        let server = self.server;
        // An error means nobody reads the outputs. What is stored still
        // counts.
        let _ = self.outputs.send(ServerOutput { server, output }).await;
    }

    /// Waits for the list and stores it, as [`Pump::run`] does, for a test
    /// without a socket.
    #[cfg(test)]
    pub(super) async fn await_resync(&mut self) {
        let listed = self.sessions.listed().await;
        self.finish_resync(listed).await;
    }

    /// Stores the list, then says that the server's sessions were resynced
    /// ([`Servers::resynced`](super::Servers::resynced)).
    async fn finish_resync(&mut self, listed: Listed) {
        self.sessions.finish_resync(listed).await;
        self.tell_new_count().await;
        // Nobody may listen.
        let _ = self.resyncs.send(self.server);
    }

    /// Stores what a lifecycle request brought back, then says how it went
    /// (spec M2-02, R7 and R8). A 403 first teaches `caps` that the server's
    /// key may not do it (R6), so that a try right after is refused.
    async fn finish_call(&mut self, called: Called) {
        let (call, reply, outcome) = self.sessions.finish_call(called).await;
        if let Err(ApiError::Forbidden { .. }) = &outcome {
            self.caps.forbid(self.server, call.action());
        }
        self.tell_new_count().await;
        // The caller may have stopped waiting.
        let _ = reply.send(outcome);
    }

    /// Tells the UI about the server when it has more or fewer sessions than
    /// before. The UI has heard about the sessions themselves by then.
    async fn tell_new_count(&mut self) {
        if self.sessions.take_new_count() {
            self.tell().await;
        }
    }

    async fn on_open(&mut self) {
        self.failures = 0;
        self.states.set(self.server, ServerState::Connected);
        if let Err(error) = self.set_last_seen().await {
            tracing::warn!(server = %self.server, %error, "last_seen_at was not updated");
        }
        self.tell().await;
        self.sessions.start_resync().await;
    }

    async fn on_drop(&mut self, reason: &DisconnectReason) {
        self.errors.dropped(reason);
        self.failures = self.failures.saturating_add(1);
        let state = match reason {
            DisconnectReason::Unauthorized | DisconnectReason::Forbidden => ServerState::AuthFailed,
            reason => ServerState::Reconnecting {
                attempt: self.failures,
                reason: reason.clone(),
            },
        };
        // The socket reports a refused key again with every try.
        if self.states.set(self.server, state) {
            self.tell().await;
        }
    }

    async fn tell(&self) {
        self.states.tell(&self.changes, self.server).await;
    }

    /// Stores that the server was reached now.
    async fn set_last_seen(&self) -> Result<(), StoreError> {
        // `None` only when the clock is before 1970: the old time then stays.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|since| i64::try_from(since.as_secs()).ok());
        let id = self.server;
        self.changes
            .store
            .write(move |conn| {
                let Some(mut server) = servers::get(conn, id)? else {
                    return Ok(());
                };
                server.last_seen_at = now.or(server.last_seen_at);
                servers::update(conn, &server)
            })
            .await
    }

    /// Stores the engine, version, tier and worker an event names when they
    /// are new, and passes them on to whoever decides by them (spec M1-15,
    /// R6).
    async fn learn_runs(&mut self, envelope: &Envelope) {
        if self.runs.as_ref().is_some_and(|runs| runs.are_in(envelope)) {
            return;
        }
        let runs = Runs::of(envelope);
        let id = self.server;
        let (base_url, now) = (self.base_url.clone(), runs.clone());
        let stored = self
            .changes
            .store
            .write(move |conn| {
                let Some(row) = servers::get(conn, id)?.filter(|row| row.base_url == base_url)
                else {
                    return Ok(None);
                };
                let server = now.apply_to(row.clone());
                if server == row {
                    return Ok(None);
                }
                servers::update(conn, &server)?;
                Ok(Some(server))
            })
            .await;
        match stored {
            Ok(Some(server)) => {
                self.client.set_server_version(server.version.clone());
                load_caps(&self.caps, &self.changes.store, &server).await;
                self.tell().await;
            }
            Ok(None) => {}
            Err(error) => {
                // The next event tries again.
                tracing::warn!(server = %id, %error, "what the server runs was not updated");
                return;
            }
        }
        self.runs = Some(runs);
    }
}

/// What an event says the server runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Runs {
    engine: Option<Engine>,
    environment: Option<WahaEnvironment>,
}

impl Runs {
    fn of(envelope: &Envelope) -> Self {
        Self {
            engine: envelope.engine,
            environment: envelope.environment.clone(),
        }
    }

    /// Whether this is what `envelope` says: compared without a copy, for
    /// every event.
    fn are_in(&self, envelope: &Envelope) -> bool {
        self.engine == envelope.engine && self.environment == envelope.environment
    }

    /// `row` with everything the event names. What it leaves out stays. A
    /// version that isn't `YYYY.M.BUILD` makes the version unknown, as a probe
    /// does.
    fn apply_to(&self, mut row: Server) -> Server {
        let environment = self.environment.as_ref();
        // The engine is the server's (research sessions §1). Only the
        // event's own field tells an engine this build doesn't know from a
        // missing one.
        row.engine = environment
            .map(|environment| environment.engine)
            .filter(|engine| *engine != Engine::Unknown)
            .or(self.engine)
            .unwrap_or(row.engine);
        if let Some(environment) = environment {
            if environment.version.is_some() {
                row.version = environment.waha_version().ok();
            }
            if environment.tier != Tier::Unknown {
                row.tier = environment.tier;
            }
            let worker = environment.worker.as_ref();
            row.worker_id = worker
                .and_then(|worker| worker.id.clone())
                .or(row.worker_id);
        }
        row
    }
}
