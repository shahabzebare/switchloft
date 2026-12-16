//! The mock's in-memory WAHA data and its event fan-out.
//!
//! Data is stored as `serde_json::Value` shaped like WAHA's output; typed
//! models arrive with `waha-types` (#21). Locks are `std` locks and are never
//! held across an `.await`.
//!
//! Lock order, when more than one is needed: sessions, then the clock, then
//! the files registry. In practice handlers read the clock first and let it
//! go, collect what they need under the sessions lock, release it, and only
//! then create files.

use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use axum::extract::ws::Utf8Bytes;
use serde_json::{Value, json};
use tokio::sync::{OnceCell, broadcast, mpsc, watch};

use crate::MockError;
use crate::clock::Clock;
use crate::config::{Engine, LogSink, MockConfig, ScopedKey};
use crate::fault::FaultTable;
use crate::foreign::ForeignOrigin;
use crate::request_log::RequestLog;
use crate::routes::media::{FileRegistry, Placeholder};

/// The first WAHA version that merges `@lid` and `@c.us` chats (Plan §7).
const MERGE_SINCE: (u32, u32, u32) = (2026, 3, 1);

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

/// Held by each open socket task, and by the foreign origin's server task.
/// Shutdown waits until every guard is gone.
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
    /// [`interleave`] pages one chat in this stored order (and checks it in
    /// debug builds), so add messages through [`Chat::insert`].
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

impl Session {
    pub(crate) fn chat(&self, id: &str) -> Option<&Chat> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    /// The known `(lid, pn)` pair that `id` is one half of.
    pub(crate) fn pair_of(&self, id: &str) -> Option<&(String, String)> {
        self.lid_pairs
            .iter()
            .find(|(lid, pn)| lid == id || pn == id)
    }

    /// The chats a request for `chat_id` covers: with `merge`, both chats of
    /// a known pair, `@c.us` first; otherwise just that chat.
    pub(crate) fn thread(&self, chat_id: &str, merge: bool) -> Vec<&Chat> {
        match self.pair_of(chat_id) {
            Some((lid, pn)) if merge => [pn, lid]
                .into_iter()
                .filter_map(|id| self.chat(id))
                .collect(),
            _ => self.chat(chat_id).into_iter().collect(),
        }
    }
}

/// The messages of `chats`, oldest first. Equal timestamps keep the order of
/// `chats`, then arrival order, so merged threads are deterministic.
pub(crate) fn interleave<'a>(chats: &[&'a Chat]) -> Vec<&'a Value> {
    // One chat is already in this order, so paging the 10k chat sorts nothing.
    if let [chat] = chats {
        debug_assert!(
            chat.messages.is_sorted_by_key(message_timestamp),
            "Chat::messages is kept oldest first"
        );
        return chat.messages.iter().collect();
    }
    let mut all: Vec<(i64, usize, usize, &Value)> = chats
        .iter()
        .enumerate()
        .flat_map(|(rank, chat)| {
            chat.messages
                .iter()
                .enumerate()
                .map(move |(arrival, message)| (message_timestamp(message), rank, arrival, message))
        })
        .collect();
    all.sort_by_key(|(at, rank, arrival, _)| (*at, *rank, *arrival));
    all.into_iter().map(|(.., message)| message).collect()
}

/// Adds the 10,000-message group chat (P0-08, R10) to the WORKING seed session.
fn add_tenk_chat(sessions: &mut [Session], messages: Vec<Value>) {
    use crate::fixtures::tenk;
    if let Some(session) = sessions
        .iter_mut()
        .find(|session| session.name == crate::seed::SESSION)
    {
        // Generated oldest first with unique ids, so no sorting or dedupe is needed.
        debug_assert!(
            messages.is_sorted_by_key(message_timestamp),
            "the 10k chat comes oldest first"
        );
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
    let mut parts = id.splitn(4, '_');
    let from_me = parts.next()?;
    let chat = parts.next()?;
    let wa_id = parts.next()?;
    (matches!(from_me, "true" | "false") && !chat.is_empty() && !wa_id.is_empty()).then_some(wa_id)
}

/// Whether a WAHA CalVer version (`2026.10.1`) is at least `min`. A version
/// that doesn't parse counts as old.
pub(crate) fn version_at_least(version: &str, min: (u32, u32, u32)) -> bool {
    let mut parts = version.splitn(3, '.');
    let mut number = |digits_only: bool| -> Option<u32> {
        let part = parts.next()?;
        // The patch may carry a suffix (`1-plus`); the others are digits only.
        let digits: String = if digits_only {
            part.to_owned()
        } else {
            part.chars().take_while(char::is_ascii_digit).collect()
        };
        digits.parse().ok()
    };
    match (number(true), number(true), number(false)) {
        (Some(year), Some(month), Some(patch)) => (year, month, patch) >= min,
        _ => false,
    }
}

/// A message's `timestamp` in seconds; 0 if missing.
pub(crate) fn message_timestamp(message: &Value) -> i64 {
    message
        .get("timestamp")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

/// What a key reaches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access<'s> {
    /// Everything: [`MockConfig::api_key`].
    Full,
    /// The named session only: [`MockConfig::scoped_key`].
    Session(&'s str),
}

pub(crate) struct State {
    api_key: String,
    scoped_key: Option<ScopedKey>,
    /// Every key, longest first: what the logs mask. A key that holds
    /// another one must be masked first, or its tail would stay readable.
    pub(crate) keys: Vec<String>,
    pub(crate) engine: Engine,
    pub(crate) version: String,
    pub(crate) base_url: String,
    pub(crate) log: Option<LogSink>,
    pub(crate) clock: Mutex<Clock>,
    pub(crate) sessions: RwLock<Vec<Session>>,
    pub(crate) events: broadcast::Sender<Arc<Frame>>,
    /// Files under `/api/files/`, created by `downloadMedia=true` (R2).
    pub(crate) files: FileRegistry,
    /// The bytes those files and the foreign origin serve.
    pub(crate) placeholder: Arc<Placeholder>,
    /// Where `media.url` points: `http://{media_url_host}`, or `base_url`.
    pub(crate) media_origin: String,
    /// Whether this version merges `@lid` and `@c.us` chats at all.
    merge_supported: bool,
    /// Every request, answered or abandoned (R7).
    pub(crate) requests: RequestLog,
    /// Injected faults (R8).
    pub(crate) faults: FaultTable,
    /// The foreign origin, started on first use (R3).
    foreign: OnceCell<ForeignOrigin>,
    /// Becomes `true` when the server stops; open sockets then close.
    stopping: watch::Sender<bool>,
    /// Cloned into each socket task. Dropped at shutdown, so the receiver
    /// ends once the last socket task has finished.
    sockets: Mutex<Option<SocketGuard>>,
    /// Bumped by [`State::drop_sockets`]: open sockets end at once, with no
    /// close frame (spec M1-09, AC4).
    drop_sockets: watch::Sender<u64>,
    /// While `true`, sockets don't read client frames, so pings get no pong
    /// (spec M1-09, AC5).
    ignore_pings: watch::Sender<bool>,
}

/// What a socket task watches besides the stop signal: the drop counter and
/// the ignore-pings flag. Taken before the upgrade, so a drop that came
/// earlier never cuts the new socket.
pub(crate) struct SocketHooks {
    pub(crate) drops: watch::Receiver<u64>,
    pub(crate) ignore_pings: watch::Receiver<bool>,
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
        let media_origin = match &config.media_url_host {
            Some(host) => format!("http://{host}"),
            None => base_url.clone(),
        };
        let mut keys = vec![config.api_key.clone()];
        keys.extend(config.scoped_key.iter().map(|scoped| scoped.key.clone()));
        keys.sort_by_key(|key| std::cmp::Reverse(key.len()));
        let lifetime_ms = i64::try_from(config.files_lifetime.as_millis()).unwrap_or(i64::MAX);
        let state = Self {
            api_key: config.api_key.clone(),
            scoped_key: config.scoped_key.clone(),
            keys,
            engine: config.engine,
            version: config.version.clone(),
            base_url,
            log: config.log.clone(),
            clock: Mutex::new(clock),
            sessions: RwLock::new(sessions),
            events,
            files: FileRegistry::new(lifetime_ms),
            placeholder: Arc::new(Placeholder::new()),
            media_origin,
            merge_supported: version_at_least(&config.version, MERGE_SINCE),
            requests: RequestLog::new(),
            faults: FaultTable::new(),
            foreign: OnceCell::new(),
            stopping: watch::Sender::new(false),
            sockets: Mutex::new(Some(sockets)),
            drop_sockets: watch::Sender::new(0),
            ignore_pings: watch::Sender::new(false),
        };
        (state, sockets_done)
    }

    /// What `key` reaches, or `None` for a key the mock doesn't know.
    pub(crate) fn access(&self, key: &str) -> Option<Access<'_>> {
        if key == self.api_key {
            return Some(Access::Full);
        }
        self.scoped_key
            .as_ref()
            .filter(|scoped| scoped.key == key)
            .map(|scoped| Access::Session(&scoped.session))
    }

    /// What a new socket task (or the foreign origin) needs: a guard that
    /// shutdown waits for, and the stop signal. `None` once the server is
    /// stopping.
    pub(crate) fn open_socket(&self) -> Option<(SocketGuard, watch::Receiver<bool>)> {
        let sockets = self.sockets.lock().unwrap_or_else(PoisonError::into_inner);
        let guard = sockets.as_ref()?.clone();
        Some((guard, self.stopping.subscribe()))
    }

    /// The drop counter and ignore-pings flag for a new socket. Subscribing
    /// marks the current values as seen.
    pub(crate) fn socket_hooks(&self) -> SocketHooks {
        SocketHooks {
            drops: self.drop_sockets.subscribe(),
            ignore_pings: self.ignore_pings.subscribe(),
        }
    }

    /// Cuts every open socket, with no close frame.
    pub(crate) fn drop_sockets(&self) {
        self.drop_sockets
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    /// Makes sockets stop (or resume) reading client frames.
    pub(crate) fn set_ignore_pings(&self, ignore: bool) {
        self.ignore_pings.send_replace(ignore);
    }

    /// A receiver that turns `true` when the mock stops.
    pub(crate) fn stop_signal(&self) -> watch::Receiver<bool> {
        self.stopping.subscribe()
    }

    /// Whether to merge `@lid` and `@c.us` chats: `merge` defaults to true,
    /// and versions before 2026.3.1 never merge.
    pub(crate) fn merge(&self, requested: Option<bool>) -> bool {
        requested.unwrap_or(true) && self.merge_supported
    }

    /// Whether the engine takes `chats/all` and plain message ids (NOWEB and
    /// GOWS; research chats §8).
    pub(crate) fn plain_ids(&self) -> bool {
        matches!(self.engine, Engine::Noweb | Engine::Gows)
    }

    /// The foreign origin, started on first use.
    pub(crate) async fn foreign(&self) -> std::io::Result<ForeignOrigin> {
        self.foreign
            .get_or_try_init(|| crate::foreign::start(self))
            .await
            .cloned()
    }

    /// The `/api/files/` name that `url` points at: a path, or a full URL on
    /// this mock or on the media host. The name is percent-decoded, as
    /// `/api/files/{name}` looks names up, so `a b.ogg` and `a%20b.ogg` are
    /// the same file.
    pub(crate) fn file_name(&self, url: &str) -> Option<String> {
        const FILES: &str = "/api/files/";
        let path = [self.base_url.as_str(), self.media_origin.as_str(), ""]
            .into_iter()
            .find_map(|origin| url.strip_prefix(origin)?.strip_prefix(FILES))?;
        let name = path.split(['?', '#']).next().unwrap_or_default();
        (!name.is_empty()).then(|| crate::percent::decode(name))
    }

    /// Adds contacts to a session (a test hook).
    pub(crate) fn add_contacts(
        &self,
        session: &str,
        contacts: Vec<Value>,
    ) -> Result<(), MockError> {
        let mut sessions = self.write_sessions();
        let found = sessions
            .iter_mut()
            .find(|candidate| candidate.name == session)
            .ok_or_else(|| MockError::UnknownSession(session.to_owned()))?;
        found.contacts.extend(contacts);
        Ok(())
    }

    /// Adds `(lid, pn)` pairs to a session (a test hook).
    pub(crate) fn add_lid_pairs(
        &self,
        session: &str,
        pairs: Vec<(String, String)>,
    ) -> Result<(), MockError> {
        let mut sessions = self.write_sessions();
        let found = sessions
            .iter_mut()
            .find(|candidate| candidate.name == session)
            .ok_or_else(|| MockError::UnknownSession(session.to_owned()))?;
        found.lid_pairs.extend(pairs);
        Ok(())
    }

    /// Removes a session (a test hook).
    pub(crate) fn remove_session(&self, session: &str) -> Result<(), MockError> {
        let mut sessions = self.write_sessions();
        let index = sessions
            .iter()
            .position(|candidate| candidate.name == session)
            .ok_or_else(|| MockError::UnknownSession(session.to_owned()))?;
        sessions.remove(index);
        Ok(())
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
            // Like WAHA_EVENTS_DOWNLOAD_MEDIA=true: the event's file exists
            // now. No other lock is held here.
            self.create_event_file(&payload);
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

    /// Creates the `/api/files/` file an event's `media.url` points at.
    fn create_event_file(&self, message: &Value) {
        let Some(media) = message.get("media").filter(|media| media.is_object()) else {
            return;
        };
        if !media.get("error").is_none_or(Value::is_null) {
            return;
        }
        let Some(name) = media
            .get("url")
            .and_then(Value::as_str)
            .and_then(|url| self.file_name(url))
        else {
            return;
        };
        let mimetype = media
            .get("mimetype")
            .and_then(Value::as_str)
            .unwrap_or(crate::routes::media::OCTET_STREAM);
        self.files.create(&name, mimetype, self.now_ms());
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

    fn chat_with(id: &str, messages: &[(&str, i64)]) -> Chat {
        let mut chat = Chat::new(id, None);
        for (message_id, at) in messages {
            chat.insert(message(message_id, *at));
        }
        chat
    }

    #[test]
    fn interleave_orders_by_time_then_chat_then_arrival() {
        let pn = chat_with("1@c.us", &[("p1", 10), ("p2", 30)]);
        let lid = chat_with("1@lid", &[("l1", 10), ("l2", 20)]);
        let merged = interleave(&[&pn, &lid]);
        let ids: Vec<&str> = merged
            .iter()
            .map(|m| m["id"].as_str().expect("id"))
            .collect();
        assert_eq!(ids, ["p1", "l1", "l2", "p2"], "ties: the @c.us chat first");
    }

    #[test]
    fn interleave_of_one_chat_is_its_timestamp_order() {
        let arrivals = [("e", 50), ("a", 10), ("c", 30), ("b", 30), ("d", 20)];
        let chat = chat_with("1@c.us", &arrivals);
        // By timestamp, then arrival order for ties: what the sort path gives.
        let mut expected: Vec<(i64, usize, &str)> = arrivals
            .iter()
            .enumerate()
            .map(|(arrival, (id, at))| (*at, arrival, *id))
            .collect();
        expected.sort_unstable();
        let expected: Vec<&str> = expected.into_iter().map(|(.., id)| id).collect();
        let ids: Vec<&str> = interleave(&[&chat])
            .iter()
            .map(|m| m["id"].as_str().expect("id"))
            .collect();
        assert_eq!(ids, expected, "the fast path matches the sorted order");
        assert_eq!(ids, ["a", "d", "c", "b", "e"]);
    }

    /// The single-chat fast path relies on `Chat::messages` being oldest
    /// first, so a chat filled any other way must not page silently out of
    /// order.
    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "oldest first")]
    fn interleave_refuses_a_chat_that_is_not_oldest_first() {
        let mut chat = Chat::new("1@c.us", None);
        chat.messages.push(message("late", 20));
        chat.messages.push(message("early", 10));
        let _ = interleave(&[&chat]);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "oldest first")]
    fn the_tenk_chat_must_come_oldest_first() {
        let mut sessions = crate::seed::sessions(&mut Clock::new(0));
        add_tenk_chat(
            &mut sessions,
            vec![message("late", 20), message("early", 10)],
        );
    }

    #[test]
    fn a_thread_covers_both_halves_of_a_pair_only_with_merge() {
        let (state, _) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        let sessions = state.read_sessions();
        let default = &sessions[0];
        let ids = |chats: Vec<&Chat>| chats.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
        let both = [crate::seed::ENGLISH_CHAT, crate::seed::LID_CHAT].map(str::to_owned);
        assert_eq!(ids(default.thread(crate::seed::LID_CHAT, true)), both);
        assert_eq!(ids(default.thread(crate::seed::ENGLISH_CHAT, true)), both);
        assert_eq!(
            ids(default.thread(crate::seed::LID_CHAT, false)),
            [crate::seed::LID_CHAT]
        );
    }

    #[test]
    fn file_names_come_from_paths_and_urls_on_this_mock_only() {
        let config = MockConfig {
            media_url_host: Some("localhost:3000".to_owned()),
            ..MockConfig::default()
        };
        let (state, _) = State::new(&config, "http://127.0.0.1:9".to_owned(), None);
        for url in [
            "/api/files/default/A.jpg",
            "http://127.0.0.1:9/api/files/default/A.jpg",
            "http://localhost:3000/api/files/default/A.jpg?x=1",
        ] {
            assert_eq!(
                state.file_name(url).as_deref(),
                Some("default/A.jpg"),
                "{url}"
            );
        }
        assert_eq!(
            state
                .file_name("/api/files/default/a%20b%2Bc.jpg")
                .as_deref(),
            Some("default/a b+c.jpg"),
            "decoded"
        );
        assert_eq!(state.file_name("https://cdn.example/api/files/A.jpg"), None);
        assert_eq!(state.file_name("/api/files/"), None);
        assert_eq!(state.file_name("/elsewhere/A.jpg"), None);
    }

    #[test]
    fn an_emitted_media_message_creates_its_file_after_storing_it() {
        let (state, _) = State::new(&MockConfig::default(), "http://mock".to_owned(), None);
        // A reader holds the sessions lock, as a list request would. The emit
        // runs on another thread and only needs the write lock briefly.
        let reader = state.read_sessions();
        let emitted = std::thread::scope(|scope| {
            let handle = scope.spawn(|| {
                let mut payload = message("false_2@c.us_EV1", 1);
                payload["fromMe"] = json!(false);
                payload["from"] = json!("2@c.us");
                payload["media"] =
                    json!({ "url": "/api/files/default/EV1.jpg", "mimetype": "image/jpeg", "error": null });
                state.emit(crate::seed::SESSION, "message.any", payload)
            });
            drop(reader);
            handle.join().expect("the emit thread")
        });
        assert!(emitted.is_ok());
        assert_eq!(
            state
                .files
                .get("default/EV1.jpg", state.now_ms())
                .as_deref(),
            Some("image/jpeg")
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
