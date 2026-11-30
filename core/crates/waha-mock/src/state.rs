//! The mock's in-memory WAHA data and its event fan-out.
//!
//! Data is stored as `serde_json::Value` shaped like WAHA's output; typed
//! models arrive with `waha-types` (#21). Locks are `std` locks and are never
//! held across an `.await`.

use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use axum::extract::ws::Utf8Bytes;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc, watch};

use crate::MockError;
use crate::clock::Clock;
use crate::config::{Engine, LogSink, MockConfig};

/// Events kept for slow sockets before they start missing some.
const EVENT_BUFFER: usize = 1024;

/// The worker id the mock reports in `/api/server/version` and `assignedWorker`.
pub(crate) const WORKER_ID: &str = "waha-mock";

/// One serialized envelope, with what sockets filter on. `json` is cheap to
/// clone, so each socket shares the same bytes.
#[derive(Debug)]
pub(crate) struct Frame {
    pub(crate) session: String,
    pub(crate) event: String,
    pub(crate) json: Utf8Bytes,
}

/// Held by each open socket task. Shutdown waits until every guard is gone.
pub(crate) type SocketGuard = mpsc::Sender<()>;

pub(crate) struct Session {
    pub(crate) name: String,
    pub(crate) status: &'static str,
    /// `MeInfo` while logged in, otherwise `None`.
    pub(crate) me: Option<Value>,
    /// `SessionConfig`; its `metadata` is echoed in every envelope.
    pub(crate) config: Value,
    /// `timestamps.activity`, in ms.
    pub(crate) activity_ms: Option<i64>,
    pub(crate) chats: Vec<Chat>,
    /// `GET /api/contacts/all` entries (research contacts §4.1 shape).
    pub(crate) contacts: Vec<Value>,
    /// Known `(lid, pn)` pairs, for `/lids` and `merge`.
    pub(crate) lid_pairs: Vec<(String, String)>,
    /// `GroupInfo` values, for `/groups/{id}` and `participants/v2`.
    pub(crate) groups: Vec<Value>,
    /// Chat ids that have a profile picture.
    pub(crate) pictures: Vec<String>,
}

pub(crate) struct Chat {
    pub(crate) id: String,
    pub(crate) name: Option<String>,
    /// Oldest first. Messages with equal timestamps keep their arrival order.
    pub(crate) messages: Vec<Value>,
}

impl Chat {
    pub(crate) fn new(id: &str, name: Option<&str>) -> Self {
        Self {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            messages: Vec::new(),
        }
    }

    /// Adds a message in timestamp order, replacing one with the same id.
    pub(crate) fn insert(&mut self, message: Value) {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            self.messages
                .retain(|existing| existing.get("id").and_then(Value::as_str) != Some(id));
        }
        let at = message_timestamp(&message);
        let index = self
            .messages
            .partition_point(|existing| message_timestamp(existing) <= at);
        self.messages.insert(index, message);
    }

    pub(crate) fn last_timestamp(&self) -> Option<i64> {
        self.messages.last().map(message_timestamp)
    }
}

/// Adds the 10,000-message group chat (P0-08, R10) to the WORKING seed session.
fn add_tenk_chat(sessions: &mut [Session], messages: Vec<Value>) {
    use crate::fixtures::tenk;
    if let Some(session) = sessions
        .iter_mut()
        .find(|session| session.name == crate::seed::SESSION)
    {
        // Generated oldest first with unique ids, so no sorting or dedupe is needed.
        session.chats.push(Chat {
            id: tenk::CHAT_ID.to_owned(),
            name: Some(tenk::CHAT_NAME.to_owned()),
            messages,
        });
    }
}

/// The bare `waId` of a serialized message id
/// (`{fromMe}_{chatId}_{waId}[_{participant}]`), or `None` if `id` isn't one.
pub(crate) fn bare_id(id: &str) -> Option<&str> {
    let _ = id;
    None
}

/// Whether a WAHA CalVer version (`2026.10.1`) is at least `min`. A version
/// that doesn't parse counts as old.
pub(crate) fn version_at_least(version: &str, min: (u32, u32, u32)) -> bool {
    let _ = (version, min);
    false
}

/// A message's `timestamp` in seconds; 0 if missing.
pub(crate) fn message_timestamp(message: &Value) -> i64 {
    message
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

pub(crate) struct State {
    pub(crate) api_key: String,
    pub(crate) engine: Engine,
    pub(crate) version: String,
    pub(crate) base_url: String,
    pub(crate) log: Option<LogSink>,
    pub(crate) clock: Mutex<Clock>,
    pub(crate) sessions: RwLock<Vec<Session>>,
    pub(crate) events: broadcast::Sender<Arc<Frame>>,
    /// Becomes `true` when the server stops; open sockets then close.
    stopping: watch::Sender<bool>,
    /// Cloned into each socket task. Dropped at shutdown, so the receiver
    /// ends once the last socket task has finished.
    sockets: Mutex<Option<SocketGuard>>,
}

impl State {
    /// A state with the built-in seed (P0-07, R7), plus the 10k chat when
    /// `tenk` holds its messages (P0-08, R10). Also returns the receiver that
    /// ends once every socket task has finished after [`State::stop`].
    pub(crate) fn new(
        config: &MockConfig,
        base_url: String,
        tenk: Option<Vec<Value>>,
    ) -> (Self, mpsc::Receiver<()>) {
        debug_assert_eq!(
            tenk.is_some(),
            config.seed == crate::config::Seed::TenK,
            "the 10k messages come with Seed::TenK and only then"
        );
        let mut clock = Clock::new(config.id_seed);
        let mut sessions = crate::seed::sessions(&mut clock);
        if let Some(messages) = tenk {
            add_tenk_chat(&mut sessions, messages);
        }
        let (events, _) = broadcast::channel(EVENT_BUFFER);
        let (sockets, sockets_done) = mpsc::channel(1);
        let state = Self {
            api_key: config.api_key.clone(),
            engine: config.engine,
            version: config.version.clone(),
            base_url,
            log: config.log.clone(),
            clock: Mutex::new(clock),
            sessions: RwLock::new(sessions),
            events,
            stopping: watch::Sender::new(false),
            sockets: Mutex::new(Some(sockets)),
        };
        (state, sockets_done)
    }

    /// What a new socket task needs: a guard that shutdown waits for, and the
    /// stop signal. `None` once the server is stopping.
    pub(crate) fn open_socket(&self) -> Option<(SocketGuard, watch::Receiver<bool>)> {
        let sockets = self.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        let guard = sockets.as_ref()?.clone();
        Some((guard, self.stopping.subscribe()))
    }

    /// Tells open sockets to close and refuses new ones. Safe to call twice.
    pub(crate) fn stop(&self) {
        self.stopping.send_replace(true);
        self.sockets
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }

    pub(crate) fn clock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn read_sessions(&self) -> std::sync::RwLockReadGuard<'_, Vec<Session>> {
        self.sessions.read().unwrap_or_else(PoisonError::into_inner)
    }

    fn write_sessions(&self) -> std::sync::RwLockWriteGuard<'_, Vec<Session>> {
        self.sessions
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.clock().now_ms()
    }

    pub(crate) fn advance_clock(&self, by: Duration) {
        self.clock().advance(by);
    }

    /// `WAHAEnvironment`, as `/api/server/version` and envelopes report it.
    pub(crate) fn environment(&self) -> Value {
        // Browser engines report the browser they drive; GOWS and NOWEB have none.
        let browser = match self.engine {
            Engine::Webjs | Engine::Wpp => json!("/usr/bin/chromium"),
            Engine::Gows | Engine::Noweb => Value::Null,
        };
        json!({
            "version": self.version,
            "engine": self.engine.as_str(),
            "tier": "CORE",
            "browser": browser,
            "platform": "linux/x86",
            "worker": { "id": WORKER_ID },
        })
    }

    /// Sends an envelope to subscribed sockets and returns its id. A
    /// `message.any` payload is stored first, so a client that reacts to the
    /// event with a REST call finds the message (R6).
    pub(crate) fn emit(
        &self,
        session: &str,
        event: &str,
        payload: Value,
    ) -> Result<String, MockError> {
        let (metadata, me) = {
            let sessions = self.read_sessions();
            let found = sessions
                .iter()
                .find(|candidate| candidate.name == session)
                .ok_or_else(|| MockError::UnknownSession(session.to_owned()))?;
            (
                found.config.get("metadata").cloned().unwrap_or(Value::Null),
                found.me.clone().unwrap_or(Value::Null),
            )
        };
        if event == "message.any" {
            self.store_message(session, payload.clone())?;
        }
        // Hold the clock until the frame is sent, so concurrent emits reach
        // sockets in id order.
        let mut clock = self.clock();
        let (id, timestamp) = (clock.next_event_id(), clock.now_ms());
        let envelope = json!({
            "id": id,
            "timestamp": timestamp,
            "event": event,
            "session": session,
            "metadata": metadata,
            "me": me,
            "payload": payload,
            "engine": self.engine.as_str(),
            "environment": self.environment(),
        });
        let frame = Frame {
            session: session.to_owned(),
            event: event.to_owned(),
            json: envelope.to_string().into(),
        };
        // No subscribers is fine: WAHA's /ws has no replay either.
        let _ = self.events.send(Arc::new(frame));
        drop(clock);
        Ok(id)
    }

    /// Files a `WAMessage` under its chat: `to` for own messages, `from` otherwise.
    /// A chat that doesn't exist yet is created.
    fn store_message(&self, session: &str, message: Value) -> Result<(), MockError> {
        let from_me = message
            .get("fromMe")
            .and_then(Value::as_bool)
            .ok_or(MockError::InvalidMessage("fromMe"))?;
        let chat_field = if from_me { "to" } else { "from" };
        let chat_id = message
            .get(chat_field)
            .and_then(Value::as_str)
            .ok_or(MockError::InvalidMessage(if from_me {
                "to"
            } else {
                "from"
            }))?
            .to_owned();
        message
            .get("id")
            .and_then(Value::as_str)
            .ok_or(MockError::InvalidMessage("id"))?;
        // Without it the message would sort as the oldest in its chat.
        message
            .get("timestamp")
            .and_then(Value::as_i64)
            .ok_or(MockError::InvalidMessage("timestamp"))?;

        let mut sessions = self.write_sessions();
        let found = sessions
            .iter_mut()
            .find(|candidate| candidate.name == session)
            .ok_or_else(|| MockError::UnknownSession(session.to_owned()))?;
        let index = match found.chats.iter().position(|chat| chat.id == chat_id) {
            Some(index) => index,
            None => {
                found.chats.push(Chat::new(&chat_id, None));
                found.chats.len() - 1
            }
        };
        found.chats[index].insert(message);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: &str, timestamp: i64) -> Value {
        json!({ "id": id, "timestamp": timestamp })
    }

    fn ids(chat: &Chat) -> Vec<&str> {
        chat.messages
            .iter()
            .map(|m| m["id"].as_str().expect("id"))
            .collect()
    }

    #[test]
    fn insert_keeps_timestamp_order_and_arrival_order_for_ties() {
        let mut chat = Chat::new("1@c.us", None);
        chat.insert(message("b", 20));
        chat.insert(message("a", 10));
        chat.insert(message("c", 20));
        chat.insert(message("d", 15));
        assert_eq!(ids(&chat), ["a", "d", "b", "c"]);
        assert_eq!(chat.last_timestamp(), Some(20));
    }

    #[test]
    fn insert_replaces_a_message_with_the_same_id() {
        let mut chat = Chat::new("1@c.us", None);
        chat.insert(message("a", 10));
        chat.insert(json!({ "id": "a", "timestamp": 30, "body": "edited" }));
        assert_eq!(chat.messages.len(), 1);
        assert_eq!(chat.messages[0]["body"], "edited");
    }

    #[test]
    fn a_message_without_from_me_is_rejected() {
        let (state, _) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        let result = state.emit(crate::seed::SESSION, "message.any", json!({ "id": "x" }));
        assert_eq!(result, Err(MockError::InvalidMessage("fromMe")));
    }

    #[test]
    fn an_own_message_without_to_is_rejected() {
        let (state, _) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        let payload = json!({ "id": "x", "fromMe": true, "from": crate::seed::ME });
        let result = state.emit(crate::seed::SESSION, "message.any", payload);
        assert_eq!(result, Err(MockError::InvalidMessage("to")));
    }

    #[test]
    fn a_message_without_a_timestamp_is_rejected() {
        let (state, _) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        let payload = json!({ "id": "x", "fromMe": false, "from": crate::seed::ENGLISH_CHAT });
        let result = state.emit(crate::seed::SESSION, "message.any", payload);
        assert_eq!(result, Err(MockError::InvalidMessage("timestamp")));
    }

    #[test]
    fn stop_refuses_new_sockets_and_the_drain_ends_with_the_last_guard() {
        let (state, mut done) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        let (guard, stop) = state.open_socket().expect("open before stop");
        assert!(!*stop.borrow());
        state.stop();
        assert!(state.open_socket().is_none(), "no new sockets after stop");
        assert!(*stop.borrow(), "open sockets see the stop");
        assert_eq!(
            done.try_recv(),
            Err(mpsc::error::TryRecvError::Empty),
            "a socket is still open"
        );
        drop(guard);
        assert_eq!(
            done.try_recv(),
            Err(mpsc::error::TryRecvError::Disconnected),
            "the last socket is gone"
        );
    }

    #[test]
    fn bare_id_is_the_third_part_of_a_serialized_id() {
        assert_eq!(bare_id("false_2@c.us_3EB0AA"), Some("3EB0AA"));
        assert_eq!(bare_id("true_1@g.us_3EB0BB_9@lid"), Some("3EB0BB"));
        assert_eq!(bare_id("3EB0CC"), None, "already bare");
        assert_eq!(bare_id("maybe_2@c.us_3EB0"), None);
        assert_eq!(bare_id("true_2@c.us_"), None);
        assert_eq!(bare_id("true__3EB0"), None);
    }

    #[test]
    fn versions_compare_as_calver_and_garbage_counts_as_old() {
        let min = (2026, 3, 1);
        assert!(version_at_least("2026.3.1", min));
        assert!(version_at_least("2026.10.1", min), "10 > 3, not as text");
        assert!(version_at_least("2027.1.0", min));
        assert!(version_at_least("2026.3.1-plus", min));
        assert!(!version_at_least("2026.2.9", min));
        assert!(!version_at_least("2025.12.2", min));
        assert!(!version_at_least("latest", min));
        assert!(!version_at_least("", min));
        assert!(!version_at_least("2026.3", min));
    }

    #[test]
    fn a_rejected_message_sends_no_event() {
        let (state, _) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        let mut events = state.events.subscribe();
        let _ = state.emit(crate::seed::SESSION, "message.any", json!({}));
        assert!(events.try_recv().is_err());
    }
}
