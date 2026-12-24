//! Patches through ingest, on a real `store.db` (spec M3-05, test plan). The
//! server is faked by [`Fetches`], which writes down what it is asked for;
//! `app/tests.rs` runs R9 against `waha-mock`. Nothing sleeps: the batch
//! window runs on Tokio's paused clock, and the pending buffer's wait on a
//! fake wall clock.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use switchloft_store::repo::messages::{self, MessagePk};
use switchloft_store::repo::reactions::{self, Reaction};
use switchloft_store::repo::receipts::{self, Receipt};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::search::{self, SearchQuery};
use switchloft_store::{ReadConn, STORE_FILE_NAME, Store, StoreError, WriteConn};
use tokio::sync::{Semaphore, broadcast, mpsc, watch};
use tokio::time::timeout;
use waha_types::{
    Ack, ChatId, Engine, MeInfo, MessageId, ServerId, SessionKey, Tier, WaMessage, WahaEnvironment,
};
use waha_ws::{Envelope, Event};

use super::{Fetch, Fetched, Route};
use crate::events::{Changes, StoredMessage, UiEvent};
use crate::normalize::Normalizer;
use crate::sleep::Clock;
use crate::sync::ingest::{FETCHES_PER_SERVER, Ingest, Ingested, Origin, TxHook, WINDOW};
use crate::sync::pending::EXPIRY;
use crate::sync::pending::tests::StillClock;

/// The account of the session in these tests.
const ME: &str = "11111111111@c.us";
/// The other person of the direct chat.
const CONTACT: &str = "22222222222@c.us";
/// A group.
const GROUP: &str = "120363000000000001@g.us";

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

// ---- The harness -----------------------------------------------------------

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop. Removal errors
/// are ignored: on Windows the store can hold the files for a moment after it
/// is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-patches-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A server that writes down every message it is asked for, and has only
/// the ones a test gives it.
struct Fetches {
    asked: Mutex<Vec<(String, Route)>>,
    has: Mutex<Vec<(Route, WaMessage)>>,
    /// How many times it was asked. Ingest asks in tasks of its own, so a
    /// test that expects a call waits for it.
    count: watch::Sender<usize>,
}

impl Default for Fetches {
    fn default() -> Self {
        Self {
            asked: Mutex::default(),
            has: Mutex::default(),
            count: watch::Sender::new(0),
        }
    }
}

impl Fetches {
    fn asked(&self) -> Vec<(String, Route)> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// What it was asked for, once it was asked `n` times at least.
    async fn asked_after(&self, n: usize) -> Vec<(String, Route)> {
        let mut count = self.count.subscribe();
        within("the fetches", async {
            count
                .wait_for(|count| *count >= n)
                .await
                .map(|_| ())
                .expect("the server lives");
        })
        .await;
        self.asked()
    }

    fn give(&self, route: Route, message: WaMessage) {
        let mut has = self.has.lock().unwrap_or_else(PoisonError::into_inner);
        has.push((route, message));
    }
}

impl Fetch for Fetches {
    fn message(&self, session: SessionKey, route: Route) -> Fetched {
        let has = self.has.lock().unwrap_or_else(PoisonError::into_inner);
        let found = has
            .iter()
            .find(|(known, _)| *known == route)
            .map(|(_, message)| message.clone());
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.push((session.name, route));
        self.count.send_modify(|count| *count += 1);
        Box::pin(async move { found })
    }
}

/// How the fetches of [`Gated`] went so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Flights {
    /// Fetches that started: their future was polled.
    started: usize,
    /// Fetches that got their answer.
    ended: usize,
    /// Fetches whose future is gone, answered or aborted.
    dropped: usize,
    /// The most that ran at once.
    most: usize,
}

/// A server whose answers wait for the test: each fetch waits for a permit
/// of `gate`, then finds nothing. It writes down what it is asked for, and
/// how its fetches went.
struct Gated {
    gate: Arc<Semaphore>,
    asked: Mutex<Vec<Route>>,
    flights: Arc<watch::Sender<Flights>>,
}

impl Gated {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            gate: Arc::new(Semaphore::new(0)),
            asked: Mutex::default(),
            flights: Arc::new(watch::Sender::new(Flights::default())),
        })
    }

    fn asked(&self) -> Vec<Route> {
        self.asked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Waits until the fetches went as `done` says.
    async fn until(&self, what: &str, done: impl FnMut(&Flights) -> bool) -> Flights {
        let mut flights = self.flights.subscribe();
        within(what, async {
            let flights = flights.wait_for(done).await.expect("the sender lives");
            *flights
        })
        .await
    }
}

/// One fetch of [`Gated`], from its first poll until its future is gone.
struct Flight(Arc<watch::Sender<Flights>>);

impl Flight {
    fn start(flights: Arc<watch::Sender<Flights>>) -> Self {
        flights.send_modify(|flights| {
            flights.started += 1;
            flights.most = flights.most.max(flights.started - flights.dropped);
        });
        Self(flights)
    }

    fn end(self) {
        self.0.send_modify(|flights| flights.ended += 1);
    }
}

impl Drop for Flight {
    fn drop(&mut self) {
        self.0.send_modify(|flights| flights.dropped += 1);
    }
}

impl Fetch for Gated {
    fn message(&self, _session: SessionKey, route: Route) -> Fetched {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        asked.push(route);
        let (gate, flights) = (Arc::clone(&self.gate), Arc::clone(&self.flights));
        Box::pin(async move {
            let flight = Flight::start(flights);
            if let Ok(permit) = gate.acquire().await {
                permit.forget();
            }
            flight.end();
            None
        })
    }
}

/// A store with one server, and ingest over it.
struct Harness {
    store: Store,
    server: ServerId,
    ingest: Ingest,
    events: mpsc::Receiver<UiEvent>,
    signals: broadcast::Receiver<Ingested>,
    clock: Arc<StillClock>,
    fetches: Arc<Fetches>,
    dir: TempDir,
}

impl Harness {
    async fn new() -> Self {
        Self::with_hooks(Vec::new()).await
    }

    async fn with_hooks(hooks: Vec<Arc<dyn TxHook>>) -> Self {
        Self::build(hooks, None).await
    }

    /// With `fetch` as the server, instead of [`Fetches`].
    async fn with_fetch(fetch: Arc<dyn Fetch>) -> Self {
        Self::build(Vec::new(), Some(fetch)).await
    }

    async fn build(hooks: Vec<Arc<dyn TxHook>>, fetch: Option<Arc<dyn Fetch>>) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let server = ServerId::new();
        let row = Server {
            id: server,
            name: "Test".to_owned(),
            base_url: "http://localhost:3000".to_owned(),
            engine: Engine::Gows,
            version: None,
            tier: Tier::Core,
            worker_id: None,
            key_ref: None,
            key_scope: None,
            tls_mode: None,
            insecure_http: false,
            ssh_profile_id: None,
            last_seen_at: None,
        };
        store
            .write(move |conn| servers::insert(conn, &row))
            .await
            .expect("stores the server");
        let (sender, events) = mpsc::channel(8192);
        let normalizer = Normalizer::new(store.clone(), sender.clone());
        let clock = StillClock::new();
        let fetches = Arc::new(Fetches::default());
        let fetch = fetch.unwrap_or_else(|| Arc::clone(&fetches) as Arc<dyn Fetch>);
        let ingest = Ingest::start_with(
            Changes::new(store.clone(), sender),
            normalizer,
            hooks,
            Some(fetch),
            Arc::clone(&clock) as Arc<dyn Clock>,
        );
        let signals = ingest.subscribe();
        Self {
            store,
            server,
            ingest,
            events,
            signals,
            clock,
            fetches,
            dir,
        }
    }

    fn session(&self) -> SessionKey {
        SessionKey {
            server: self.server,
            name: "default".to_owned(),
        }
    }

    /// Queues an event of the session, as GOWS sends it.
    async fn live(&self, payload: Event) {
        self.live_as(Engine::Gows, payload).await;
    }

    async fn live_as(&self, engine: Engine, payload: Event) {
        let envelope = envelope(engine, payload);
        self.ingest.event(self.server, envelope).await;
    }

    /// Waits until everything queued so far is committed: an empty page goes
    /// after it.
    async fn settle(&self) {
        within("the queue", self.settle_unguarded()).await;
    }

    /// [`Harness::settle`] without the guard, for a test on the paused clock.
    async fn settle_unguarded(&self) {
        let page = self
            .ingest
            .page(self.session(), Engine::Gows, Origin::History, Vec::new());
        page.await.expect("ingest runs");
    }

    async fn page(&self, messages: Vec<WaMessage>) {
        let page = self
            .ingest
            .page(self.session(), Engine::Gows, Origin::Initial, messages);
        within("the page", page).await.expect("stores the page");
    }

    /// Every event so far.
    fn events(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }

    /// Waits for a row that a page of [`Origin::History`] stored.
    async fn fetched(&mut self) -> Ingested {
        within("a fetched message", async {
            loop {
                let signal = self.signals.recv().await.expect("ingest runs");
                if signal.origin == Origin::History {
                    return signal;
                }
            }
        })
        .await
    }

    async fn read<T: Send + 'static>(
        &self,
        op: impl FnOnce(&ReadConn<'_>) -> Result<T, StoreError> + Send + 'static,
    ) -> T {
        self.store.read(op).await.expect("reads")
    }

    async fn message(&self, id: &str) -> Option<StoredMessage> {
        let (session, id) = (self.session(), message_id(id));
        self.read(move |conn| messages::get(conn, &session, &id))
            .await
    }

    async fn stored(&self, id: &str) -> StoredMessage {
        self.message(id).await.expect("the message is stored")
    }

    async fn reactions(&self, pk: MessagePk) -> Vec<Reaction> {
        self.read(move |conn| reactions::list(conn, pk)).await
    }

    async fn receipts(&self, pk: MessagePk) -> Vec<Receipt> {
        self.read(move |conn| receipts::list(conn, pk)).await
    }

    /// The messages whose text has every word of `text`.
    async fn found(&self, text: &str) -> Vec<MessagePk> {
        let query = SearchQuery::new(text, 50);
        self.read(move |conn| Ok(search::search(conn, &query)?.items))
            .await
            .into_iter()
            .map(|hit| hit.pk)
            .collect()
    }

    /// Whether the message has a row in the search index, by a connection
    /// of its own.
    fn indexed(&self, pk: MessagePk) -> bool {
        let conn = rusqlite::Connection::open(self.dir.0.join(STORE_FILE_NAME)).expect("opens");
        conn.query_row(
            "SELECT count(*) FROM message_search WHERE pk = ?1",
            [pk.get()],
            |row| row.get::<_, i64>(0),
        )
        .expect("counts")
            > 0
    }
}

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

fn chat_id(text: &str) -> ChatId {
    ChatId::parse(text).expect("a chat id")
}

fn message_id(text: &str) -> MessageId {
    MessageId::parse(text).expect("a message id")
}

fn envelope(engine: Engine, payload: Event) -> Envelope {
    Envelope {
        id: "evt_01kdvdpqwrhfh8nqntnn13rf99".to_owned(),
        timestamp: 1_767_225_600_000,
        event: payload.name().to_owned(),
        session: "default".to_owned(),
        metadata: None,
        me: None,
        engine: Some(engine),
        environment: None,
        payload,
    }
}

fn wa_message(fields: Value) -> WaMessage {
    let mut message = json!({
        "from": CONTACT, "fromMe": false, "to": ME, "body": "Hi", "hasMedia": false,
        "_data": {},
    });
    let object = message.as_object_mut().expect("an object");
    for (name, value) in fields.as_object().expect("an object") {
        object.insert(name.clone(), value.clone());
    }
    serde_json::from_value(message).expect("a message")
}

/// This account's message `true_{CONTACT}_{bare}`, without an ack.
fn own(bare: &str, ts: i64) -> WaMessage {
    wa_message(json!({
        "id": own_id(bare), "timestamp": ts, "from": ME, "fromMe": true, "to": CONTACT,
        "body": format!("own {bare}"), "ack": null,
    }))
}

fn own_id(bare: &str) -> String {
    format!("true_{CONTACT}_{bare}")
}

/// An incoming text `false_{CONTACT}_{bare}`.
fn incoming(bare: &str, ts: i64, body: &str) -> WaMessage {
    wa_message(json!({ "id": incoming_id(bare), "timestamp": ts, "body": body }))
}

fn incoming_id(bare: &str) -> String {
    format!("false_{CONTACT}_{bare}")
}

fn any(message: WaMessage) -> Event {
    Event::MessageAny(Box::new(message))
}

fn decode<T: serde::de::DeserializeOwned>(payload: Value) -> T {
    serde_json::from_value(payload).expect("the payload decodes")
}

/// A `message.ack` of `id` in the direct chat.
fn ack(id: &str, ack: Value) -> Event {
    Event::MessageAck(decode(json!({
        "id": id, "from": CONTACT, "to": ME, "participant": null, "fromMe": true,
        "ack": ack, "ackName": "SOME", "_data": {},
    })))
}

/// A `message.edited` sent as the action `action`, for the message `edited`.
fn edit(action: &str, edited: Option<&str>, body: &str, ts: i64) -> Event {
    Event::MessageEdited(Box::new(decode(json!({
        "id": incoming_id(action), "timestamp": ts, "from": CONTACT, "fromMe": false,
        "to": ME, "body": body, "hasMedia": false, "editedMessageId": edited, "_data": {},
    }))))
}

/// A `message.revoked` whose `after.id` is `after`.
fn revoke(after: &str, revoked: Option<&str>) -> Event {
    Event::MessageRevoked(Box::new(decode(json!({
        "after": {
            "id": after, "timestamp": 500, "from": CONTACT, "fromMe": false, "to": ME,
            "body": null, "hasMedia": false, "_data": {},
        },
        "before": null, "revokedMessageId": revoked, "_data": {},
    }))))
}

/// A `message.reaction` on `target` by `participant`, else `from`.
fn reaction(target: &str, participant: Option<&str>, from: &str, text: &str, ts: f64) -> Event {
    Event::MessageReaction(decode(json!({
        "id": incoming_id("REACTION"), "from": from, "fromMe": from == ME,
        "participant": participant, "to": ME, "timestamp": ts,
        "reaction": { "text": text, "messageId": target },
    })))
}

/// The message and reactions of every `MessagePatch`, in order.
fn patches(events: Vec<UiEvent>) -> Vec<(StoredMessage, Vec<Reaction>)> {
    events
        .into_iter()
        .filter_map(|event| match event {
            UiEvent::MessagePatch { message, reactions } => Some((message, reactions)),
            _ => None,
        })
        .collect()
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/events")
}

/// A fixture's envelope with its payload read by `event`.
fn fixture(engine: &str, event: &str, case: &str, read: impl FnOnce(Value) -> Event) -> Envelope {
    let path = fixtures_dir()
        .join(engine)
        .join(event)
        .join(format!("{case}.json"));
    let text = std::fs::read_to_string(&path).expect("reads a fixture");
    let json: Value = serde_json::from_str(&text).expect("JSON");
    let field = |name: &str| json[name].clone();
    let payload = read(field("payload"));
    Envelope {
        id: field("id").as_str().expect("an id").to_owned(),
        timestamp: field("timestamp").as_i64().expect("a time"),
        event: payload.name().to_owned(),
        session: field("session").as_str().expect("a session").to_owned(),
        metadata: None,
        me: serde_json::from_value::<MeInfo>(field("me")).ok(),
        engine: serde_json::from_value(field("engine")).ok(),
        environment: serde_json::from_value::<WahaEnvironment>(field("environment")).ok(),
        payload,
    }
}

// ---- AC1 (R1, R2, R3): acks --------------------------------------------------

/// Every order of a list, by Heap's algorithm.
fn permutations<T: Clone>(items: &[T]) -> Vec<Vec<T>> {
    fn heap<T: Clone>(k: usize, items: &mut Vec<T>, out: &mut Vec<Vec<T>>) {
        if k <= 1 {
            out.push(items.clone());
            return;
        }
        for i in 0..k {
            heap(k - 1, items, out);
            let j = if k.is_multiple_of(2) { i } else { 0 };
            items.swap(j, k - 1);
        }
    }
    let mut out = Vec::new();
    heap(items.len(), &mut items.to_vec(), &mut out);
    out
}

/// AC1 (R1, R2, R3): the six acks in each of their 720 orders, each order
/// on a message of its own, end at the highest. Acks never go back.
#[tokio::test]
async fn acks_in_every_order_end_at_the_highest() {
    let h = Harness::new().await;
    let orders = permutations(&[-1, 0, 1, 2, 3, 4]);
    assert_eq!(orders.len(), 720);
    let messages = (0..orders.len())
        .map(|n| own(&format!("P{n:03}"), 1_000))
        .collect();
    h.page(messages).await;
    for (n, order) in orders.iter().enumerate() {
        for code in order {
            h.live(ack(&own_id(&format!("P{n:03}")), json!(code))).await;
        }
    }
    h.settle().await;
    let session = h.session();
    let acks = h
        .read(move |conn| {
            (0..720)
                .map(|n| {
                    let id = message_id(&own_id(&format!("P{n:03}")));
                    Ok(messages::get(conn, &session, &id)?.and_then(|row| row.message.ack))
                })
                .collect::<Result<Vec<_>, StoreError>>()
        })
        .await;
    assert_eq!(acks, vec![Some(Ack::Played); 720]);
}

/// AC1 (R3): `-1` marks a message failed, also when a late `PENDING` comes,
/// and never hides a delivery that came before.
#[tokio::test]
async fn an_error_ack_marks_the_message_failed() {
    let h = Harness::new().await;
    h.page(vec![own("FAILS", 10), own("SENT", 11)]).await;
    h.live(ack(&own_id("FAILS"), json!(0))).await;
    h.live(ack(&own_id("FAILS"), json!(-1))).await;
    h.live(ack(&own_id("FAILS"), json!(0))).await;
    h.live(ack(&own_id("SENT"), json!(1))).await;
    h.live(ack(&own_id("SENT"), json!(-1))).await;
    h.settle().await;
    assert_eq!(
        h.stored(&own_id("FAILS")).await.message.ack,
        Some(Ack::Error)
    );
    assert_eq!(
        h.stored(&own_id("SENT")).await.message.ack,
        Some(Ack::Server)
    );
}

/// AC1 (R3): `ack: null` (`ackName: "UNKNOWN"`) changes nothing, and the UI
/// hears nothing of it.
#[tokio::test]
async fn a_null_ack_changes_nothing() {
    let mut h = Harness::new().await;
    h.page(vec![own("NULL", 10)]).await;
    h.live(ack(&own_id("NULL"), json!(2))).await;
    h.settle().await;
    let _ = h.events();
    h.live(ack(&own_id("NULL"), Value::Null)).await;
    h.settle().await;
    assert_eq!(
        h.stored(&own_id("NULL")).await.message.ack,
        Some(Ack::Device)
    );
    assert_eq!(patches(h.events()), []);
    assert_eq!(h.fetches.asked(), [], "acks never ask");
}

/// R1, R2: the message of a chat is found by its canonical chat: an ack that
/// names the chat by the person's `@lid` finds the message filed under their
/// phone id. Another chat's message with the same bare id is left alone.
#[tokio::test]
async fn a_patch_finds_its_message_by_the_canonical_chat_and_the_bare_id() {
    let h = Harness::new().await;
    let lid = "100000000000022@lid";
    let session = h.session();
    h.store
        .write(move |conn| {
            switchloft_store::repo::aliases::upsert(
                conn,
                &session,
                &chat_id(lid),
                &chat_id(CONTACT),
            )
        })
        .await
        .expect("learns the pair");
    let elsewhere = "33333333333@c.us";
    h.page(vec![
        own("SAME", 10),
        wa_message(json!({
            "id": format!("true_{elsewhere}_SAME"), "timestamp": 10, "from": ME,
            "fromMe": true, "to": elsewhere, "ack": null,
        })),
    ])
    .await;
    h.live(ack(&format!("true_{lid}_SAME"), json!(3))).await;
    h.settle().await;
    assert_eq!(h.stored(&own_id("SAME")).await.message.ack, Some(Ack::Read));
    let other = h.stored(&format!("true_{elsewhere}_SAME")).await;
    assert_eq!(other.message.ack, None, "another chat's message");
}

// ---- AC2 (R4): group receipts ------------------------------------------------

/// AC2 (R4): the group ack fixtures of every engine, as `message.ack.group`
/// and again as `message.ack` for another member, write each member's
/// receipt and leave the message's own ack as it was.
#[tokio::test]
async fn group_acks_write_receipts_under_both_names_and_leave_the_ack() {
    for engine in ["gows", "noweb", "webjs"] {
        let h = Harness::new().await;
        let id = format!("true_{GROUP}_AAAAAAAAAAAAAAAAAA11");
        h.page(vec![wa_message(json!({
            "id": id, "timestamp": 1_767_225_640, "from": ME, "fromMe": true, "to": GROUP,
            "ack": 1, "ackName": "SERVER",
        }))])
        .await;
        let group = fixture(engine, "message.ack.group", "read", |payload| {
            Event::MessageAckGroup(decode(payload))
        });
        let sent_at = group.timestamp / 1000;
        h.ingest.event(h.server, group).await;
        let other = "100000000000044@lid";
        let named_ack = fixture(engine, "message.ack.group", "read", |mut payload| {
            payload["id"] = json!(format!("{id}_{other}"));
            payload["participant"] = json!(other);
            Event::MessageAck(decode(payload))
        });
        h.ingest.event(h.server, named_ack).await;
        h.settle().await;

        let row = h.stored(&id).await;
        assert_eq!(
            row.message.ack,
            Some(Ack::Server),
            "{engine}: the ack stays"
        );
        let receipt = |member: &str| Receipt {
            participant: chat_id(member),
            ack: Ack::Read,
            ts: Some(sent_at),
        };
        assert_eq!(
            h.receipts(row.pk).await,
            [receipt(other), receipt("100000000000099@lid")],
            "{engine}"
        );
    }
}

// ---- AC3 (R5, R6, R7): edits, revokes and reactions ---------------------------

/// AC3 (R5): an edit sets the text and `edited_at`, and the search finds the
/// new text, not the old. The edit's own id names the edit action: a
/// message with that bare id is left alone.
#[tokio::test]
async fn an_edit_changes_the_text_of_its_message_and_the_search_follows() {
    let mut h = Harness::new().await;
    h.page(vec![
        incoming("TARGET", 100, "first draft words"),
        incoming("ACTION", 101, "not the target"),
    ])
    .await;
    let _ = h.events();
    h.live(edit("ACTION", Some("TARGET"), "final words", 150))
        .await;
    h.settle().await;
    let target = h.stored(&incoming_id("TARGET")).await;
    assert_eq!(
        (target.message.body.as_deref(), target.message.edited_at),
        (Some("final words"), Some(150))
    );
    let action = h.stored(&incoming_id("ACTION")).await;
    assert_eq!(action.message.body.as_deref(), Some("not the target"));
    assert_eq!(action.message.edited_at, None);
    assert_eq!(h.found("final").await, [target.pk]);
    assert_eq!(h.found("draft").await, []);
    let patched: Vec<MessagePk> = patches(h.events()).iter().map(|(m, _)| m.pk).collect();
    assert_eq!(patched, [target.pk]);
}

/// AC3 (R5): an edit older than the stored one changes nothing.
#[tokio::test]
async fn an_older_edit_is_ignored() {
    let h = Harness::new().await;
    h.page(vec![incoming("EDITED", 100, "first")]).await;
    h.live(edit("E2", Some("EDITED"), "newest", 200)).await;
    h.live(edit("E1", Some("EDITED"), "older", 150)).await;
    h.settle().await;
    let row = h.stored(&incoming_id("EDITED")).await.message;
    assert_eq!(
        (row.body.as_deref(), row.edited_at),
        (Some("newest"), Some(200))
    );
    assert_eq!(h.found("older").await, []);
}

/// AC3 (R6): a revoke sets `revoked`, clears the text and the payload that
/// holds it, and takes the message out of the search index. A later edit
/// doesn't bring text back.
#[tokio::test]
async fn a_revoke_clears_the_text_and_a_later_edit_does_not_undo_it() {
    let h = Harness::new().await;
    h.page(vec![incoming("GONE", 100, "secret words")]).await;
    let pk = h.stored(&incoming_id("GONE")).await.pk;
    assert!(h.indexed(pk), "indexed before");
    h.live(revoke(&incoming_id("REVOKEACTION"), Some("GONE")))
        .await;
    h.live(edit("LATE", Some("GONE"), "back again", 900)).await;
    h.settle().await;
    let row = h.stored(&incoming_id("GONE")).await.message;
    assert!(row.revoked);
    assert_eq!(row.body, None);
    assert_eq!(row.raw_json, None, "the payload held the text");
    assert_eq!(row.edited_at, None);
    assert!(!h.indexed(pk), "no search row");
    assert_eq!(h.found("secret").await, []);
    assert_eq!(h.found("back").await, []);
}

/// AC3 (R6): without `revokedMessageId`, the message is the one `after.id`
/// names (research receiving §4.6).
#[tokio::test]
async fn a_revoke_without_revoked_message_id_falls_back_to_after_id() {
    let h = Harness::new().await;
    h.page(vec![incoming("OLDFORM", 100, "old form")]).await;
    h.live(revoke(&incoming_id("OLDFORM"), None)).await;
    h.settle().await;
    assert!(h.stored(&incoming_id("OLDFORM")).await.message.revoked);
}

/// AC3 (R6): a revoke also clears the location and vCard data and the
/// quoted text, which hold names and phone numbers too: the columns ingest
/// never gives a revoked message back. The kind, the media flag and the
/// quote's id stay.
#[tokio::test]
async fn a_revoke_clears_the_location_vcard_and_quoted_text_too() {
    let h = Harness::new().await;
    h.page(vec![wa_message(json!({
        "id": incoming_id("CARD"), "timestamp": 100, "body": "Jane's card",
        "location": { "latitude": "1.5", "longitude": "2.5", "name": "Jane's home" },
        "vCards": ["BEGIN:VCARD\nFN:Jane Doe\nTEL;waid=33333333333:+33 333\nEND:VCARD"],
        "replyTo": { "id": "QUOTED", "body": "the quoted words" },
    }))])
    .await;
    let before = h.stored(&incoming_id("CARD")).await;
    assert!(before.message.extra_json.is_some(), "stored with the card");
    assert!(before.message.quoted_body.is_some(), "and the quote");
    assert_eq!(h.found("Jane").await, [before.pk]);
    h.live(revoke(&incoming_id("REVOKECARD"), Some("CARD")))
        .await;
    h.settle().await;
    let row = h.stored(&incoming_id("CARD")).await.message;
    assert!(row.revoked);
    assert_eq!(row.body, None);
    assert_eq!(row.raw_json, None);
    assert_eq!(row.extra_json, None, "the location and the vCard");
    assert_eq!(row.quoted_body, None, "the quoted text");
    assert_eq!(row.kind, before.message.kind);
    assert_eq!(row.quoted_msg_id.as_deref(), Some("QUOTED"));
    assert_eq!(h.found("Jane").await, []);
}

/// AC3 (R7): the reaction fixtures add and remove the contact's reaction.
/// Each reactor (`participant`, else `from`) has one; a new emoji replaces
/// theirs, and removing one leaves the others. The time is in seconds.
#[tokio::test]
async fn reactions_are_added_replaced_and_removed_per_reactor() {
    let mut h = Harness::new().await;
    let target = "true_22222222222@c.us_AAAAAAAAAAAAAAAAAA10";
    h.page(vec![wa_message(json!({
        "id": target, "timestamp": 1_767_225_600, "from": ME, "fromMe": true,
        "to": CONTACT, "body": "thanks",
    }))])
    .await;
    let pk = h.stored(target).await.pk;
    let _ = h.events();
    let add = fixture("gows", "message.reaction", "add", |payload| {
        Event::MessageReaction(decode(payload))
    });
    h.ingest.event(h.server, add).await;
    h.live(reaction(target, None, ME, "👍", 1_767_225_645.5))
        .await;
    h.settle().await;
    let contact = Reaction {
        sender_id: chat_id(CONTACT),
        emoji: "🙏".to_owned(),
        ts: Some(1_767_225_644),
    };
    let mine = Reaction {
        sender_id: chat_id(ME),
        emoji: "👍".to_owned(),
        ts: Some(1_767_225_645),
    };
    assert_eq!(h.reactions(pk).await, [contact.clone(), mine.clone()]);
    let told = patches(h.events());
    assert_eq!(told.len(), 1, "one patch for the batch");
    assert_eq!(told[0].1, [contact.clone(), mine.clone()]);

    h.live(reaction(target, None, ME, "❤️", 1_767_225_650.0))
        .await;
    let remove = fixture("gows", "message.reaction", "remove", |payload| {
        Event::MessageReaction(decode(payload))
    });
    h.ingest.event(h.server, remove).await;
    h.settle().await;
    let replaced = Reaction {
        emoji: "❤️".to_owned(),
        ts: Some(1_767_225_650),
        ..mine
    };
    assert_eq!(h.reactions(pk).await, [replaced]);
}

// ---- AC4 (R8): patches that wait for their message ------------------------------

/// AC4 (R8): an ack and a reaction that come before their message apply when
/// it is stored, in the same write, and the UI hears of them.
#[tokio::test]
async fn an_ack_and_a_reaction_before_their_message_apply_when_it_comes() {
    let mut h = Harness::new().await;
    let id = own_id("EARLY");
    h.live(ack(&id, json!(3))).await;
    h.live(reaction(&id, Some(CONTACT), CONTACT, "🎉", 1_000.25))
        .await;
    h.settle().await;
    assert_eq!(h.message(&id).await, None, "nothing yet");
    let _ = h.events();
    h.live(any(own("EARLY", 1_000))).await;
    h.settle().await;
    let row = h.stored(&id).await;
    assert_eq!(row.message.ack, Some(Ack::Read));
    let reaction = Reaction {
        sender_id: chat_id(CONTACT),
        emoji: "🎉".to_owned(),
        ts: Some(1_000),
    };
    assert_eq!(h.reactions(row.pk).await, std::slice::from_ref(&reaction));
    let told = patches(h.events());
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].0.message.ack, Some(Ack::Read));
    assert_eq!(told[0].1, [reaction]);
}

/// AC4 (R8): a patch waits 10 minutes by the clock. One older than that is
/// gone when its message comes; a younger one still applies.
#[tokio::test]
async fn a_waiting_patch_older_than_ten_minutes_is_dropped() {
    let h = Harness::new().await;
    h.live(ack(&own_id("STALE"), json!(3))).await;
    h.settle().await;
    h.clock.advance(EXPIRY + Duration::from_secs(1));
    h.live(ack(&own_id("FRESH"), json!(3))).await;
    h.settle().await;
    h.page(vec![own("STALE", 10), own("FRESH", 11)]).await;
    assert_eq!(h.stored(&own_id("STALE")).await.message.ack, None);
    assert_eq!(
        h.stored(&own_id("FRESH")).await.message.ack,
        Some(Ack::Read)
    );
}

/// R1: events apply in the order they came. An ack right after its
/// `message.any`, in the same batch, finds the message.
#[tokio::test]
async fn an_ack_right_after_its_message_applies_to_it() {
    let h = Harness::new().await;
    h.live(any(own("ORDER", 10))).await;
    h.live(ack(&own_id("ORDER"), json!(2))).await;
    h.settle().await;
    assert_eq!(
        h.stored(&own_id("ORDER")).await.message.ack,
        Some(Ack::Device)
    );
}

/// Refuses one message.
struct Refuses(&'static str);

impl TxHook for Refuses {
    fn after_upsert(
        &self,
        _conn: &WriteConn<'_>,
        row: &StoredMessage,
        _inserted: bool,
        _origin: Origin,
    ) -> Result<bool, StoreError> {
        if row.message.id.bare() == self.0 {
            return Err(StoreError::NotFound);
        }
        Ok(false)
    }
}

/// Writes down each row it is called with.
#[derive(Default)]
struct Sees(Mutex<Vec<StoredMessage>>);

impl Sees {
    fn row(&self, bare: &str) -> StoredMessage {
        let rows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        rows.iter()
            .find(|row| row.message.id.bare() == bare)
            .cloned()
            .expect("the hook saw the message")
    }
}

impl TxHook for Sees {
    fn after_upsert(
        &self,
        _conn: &WriteConn<'_>,
        row: &StoredMessage,
        _inserted: bool,
        _origin: Origin,
    ) -> Result<bool, StoreError> {
        let mut rows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        rows.push(row.clone());
        Ok(false)
    }
}

/// R8: a hook after the pending patches' sees the message as they left it,
/// as the transaction holds it: a waiting edit's text, a waiting revoke's
/// lack of one. Unread counts (#70) must never count a deleted message.
#[tokio::test]
async fn hooks_after_the_pending_patches_see_the_patched_row() {
    let sees = Arc::new(Sees::default());
    let h = Harness::with_hooks(vec![Arc::clone(&sees) as Arc<dyn TxHook>]).await;
    h.live(edit("A1", Some("EDITED"), "edited words", 200))
        .await;
    h.live(revoke(&incoming_id("A2"), Some("REVOKED"))).await;
    h.settle().await;
    h.page(vec![
        incoming("EDITED", 100, "first words"),
        incoming("REVOKED", 101, "gone words"),
    ])
    .await;
    let edited = sees.row("EDITED");
    assert_eq!(
        (edited.message.body.as_deref(), edited.message.edited_at),
        (Some("edited words"), Some(200))
    );
    assert_eq!(edited, h.stored(&incoming_id("EDITED")).await);
    let revoked = sees.row("REVOKED");
    assert!(revoked.message.revoked, "the hook sees the revoke");
    assert_eq!(revoked.message.body, None);
    assert_eq!(revoked, h.stored(&incoming_id("REVOKED")).await);
}

/// R8: when the write that stored a message is rolled back, the patches that
/// waited for it wait again, and apply when it comes for good.
#[tokio::test]
async fn patches_taken_by_a_rolled_back_write_wait_again() {
    let h = Harness::with_hooks(vec![Arc::new(Refuses("BAD"))]).await;
    h.live(ack(&own_id("WAITS"), json!(3))).await;
    h.settle().await;
    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![own("WAITS", 10), own("BAD", 11)],
        )
        .await;
    assert!(failed.is_err(), "the page fails");
    assert_eq!(h.message(&own_id("WAITS")).await, None);
    h.page(vec![own("WAITS", 10)]).await;
    assert_eq!(
        h.stored(&own_id("WAITS")).await.message.ack,
        Some(Ack::Read)
    );
}

/// Breaks the whole write of the batch that stores one message. It panics,
/// and the store's writer fails the whole operation then, as it does when
/// the batch's COMMIT fails: ingest's own savepoints never see it.
struct Breaks(&'static str);

impl TxHook for Breaks {
    fn after_upsert(
        &self,
        _conn: &WriteConn<'_>,
        row: &StoredMessage,
        _inserted: bool,
        _origin: Origin,
    ) -> Result<bool, StoreError> {
        if row.message.id.bare() == self.0 {
            panic!("the batch's write breaks here (a test hook)");
        }
        Ok(false)
    }
}

/// R8: when a whole batch fails after waiting patches applied in it, they
/// wait again, and apply when their message comes in a later batch.
#[tokio::test]
async fn patches_taken_by_a_batch_that_fails_wait_again() {
    let h = Harness::with_hooks(vec![Arc::new(Breaks("BREAKS"))]).await;
    h.live(ack(&own_id("WAITS"), json!(3))).await;
    h.settle().await;
    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![own("WAITS", 10), own("BREAKS", 11)],
        )
        .await;
    assert!(failed.is_err(), "the batch fails");
    assert_eq!(h.message(&own_id("WAITS")).await, None);
    h.page(vec![own("WAITS", 10)]).await;
    assert_eq!(
        h.stored(&own_id("WAITS")).await.message.ack,
        Some(Ack::Read)
    );
}

/// R8: a batch that fails puts back what an earlier event or page of it
/// took, though that one's own savepoint was released: the batch's undo log
/// spans all of it.
// One thread: ingest's task takes everything queued here as one batch once
// this test first waits.
#[tokio::test(flavor = "current_thread")]
async fn patches_taken_by_an_earlier_event_of_a_failed_batch_wait_again() {
    let h = Harness::with_hooks(vec![Arc::new(Breaks("BREAKS"))]).await;
    h.live(ack(&own_id("WAITS"), json!(3))).await;
    h.settle().await;
    // One batch: the message takes its ack in an event of its own, then the
    // page breaks the write.
    h.live(any(own("WAITS", 10))).await;
    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![own("BREAKS", 11)],
        )
        .await;
    assert!(failed.is_err(), "the batch fails");
    assert_eq!(h.message(&own_id("WAITS")).await, None);
    h.page(vec![own("WAITS", 10)]).await;
    assert_eq!(
        h.stored(&own_id("WAITS")).await.message.ack,
        Some(Ack::Read)
    );
}

/// R8: when one event or page of a batch is rolled back alone, only what it
/// took waits again. A reaction that an earlier event of the batch took,
/// applied and saw removed stays gone when its message comes again.
// One thread: ingest's task takes everything queued here as one batch once
// this test first waits.
#[tokio::test(flavor = "current_thread")]
async fn a_failed_part_of_a_batch_puts_back_only_what_it_took() {
    let h = Harness::with_hooks(vec![Arc::new(Refuses("BAD"))]).await;
    let target = incoming_id("UNDONE");
    h.live(reaction(&target, None, CONTACT, "👍", 10.0)).await;
    h.settle().await;
    // One batch: the message takes the reaction and applies it, a removal
    // applies to it at once, then only the page's savepoint fails.
    h.live(any(incoming("UNDONE", 5, "the target"))).await;
    h.live(reaction(&target, None, CONTACT, "", 11.0)).await;
    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![own("BAD", 12)],
        )
        .await;
    assert!(failed.is_err(), "the page fails alone");
    let pk = h.stored(&target).await.pk;
    assert_eq!(h.reactions(pk).await, [], "removed in the batch");
    h.page(vec![incoming("UNDONE", 5, "the target")]).await;
    assert_eq!(h.reactions(pk).await, [], "nothing came back");
}

/// R9: a batch that fails still sends the fetches it asked for: its
/// patches wait on, so their messages are still wanted. One edit alone in
/// the batch is enough, and its message is asked for once.
// One thread: ingest's task takes everything queued here as one batch once
// this test first waits.
#[tokio::test(flavor = "current_thread")]
async fn a_batch_that_fails_still_sends_its_fetches() {
    let mut h = Harness::with_hooks(vec![Arc::new(Breaks("BREAKS"))]).await;
    h.fetches.give(
        Route::BareId("MISSING".to_owned()),
        incoming("MISSING", 5, "before the edit"),
    );
    // One batch: the edit asks, then the page breaks the write.
    h.live(edit("A1", Some("MISSING"), "after the edit", 10))
        .await;
    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![own("BREAKS", 11)],
        )
        .await;
    assert!(failed.is_err(), "the batch fails");
    let signal = h.fetched().await;
    let row = h.stored(&incoming_id("MISSING")).await;
    assert_eq!(signal.pk, row.pk);
    assert_eq!(row.message.body.as_deref(), Some("after the edit"));
    assert_eq!(
        h.fetches.asked(),
        [("default".to_owned(), Route::BareId("MISSING".to_owned()))]
    );
}

/// R8: a batch that fails puts back what it took in its place in line,
/// next to what came in it: a reaction that waited before the batch, and a
/// second one from the same person in it, apply in the order they came
/// when their message comes.
// One thread: ingest's task takes everything queued here as one batch once
// this test first waits.
#[tokio::test(flavor = "current_thread")]
async fn a_batch_that_fails_keeps_its_waiting_patches_in_order() {
    let h = Harness::with_hooks(vec![Arc::new(Breaks("BREAKS"))]).await;
    let target = incoming_id("ORDERED");
    h.live(reaction(&target, None, CONTACT, "👍", 10.0)).await;
    h.settle().await;
    // One batch: the same bare id in another chat takes the reaction, which
    // waits on, a second reaction waits too, then the page breaks the write.
    let elsewhere = "33333333333@c.us";
    h.live(any(wa_message(json!({
        "id": format!("false_{elsewhere}_ORDERED"), "timestamp": 5, "from": elsewhere,
    }))))
    .await;
    h.live(reaction(&target, None, CONTACT, "❤️", 11.0)).await;
    let failed = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::History,
            vec![own("BREAKS", 12)],
        )
        .await;
    assert!(failed.is_err(), "the batch fails");
    h.page(vec![incoming("ORDERED", 5, "the target")]).await;
    let pk = h.stored(&target).await.pk;
    let reactions: Vec<String> = h
        .reactions(pk)
        .await
        .into_iter()
        .map(|reaction| reaction.emoji)
        .collect();
    assert_eq!(reactions, ["❤️"], "the second one last");
}

// ---- R9: asking for what patches wait for ------------------------------------------

/// R9: an edit, a revoke and a reaction on GOWS ask for their message by
/// its bare id, once per bare id. Acks never ask.
#[tokio::test]
async fn gows_asks_once_per_bare_id_and_never_for_an_ack() {
    let h = Harness::new().await;
    h.live(ack(&own_id("ACKED"), json!(3))).await;
    h.live(edit("A1", Some("MISSING"), "new", 10)).await;
    h.live(reaction(&incoming_id("MISSING"), None, CONTACT, "👍", 11.0))
        .await;
    h.live(revoke(&incoming_id("A2"), Some("OTHER"))).await;
    h.settle().await;
    let mut asked = h.fetches.asked_after(2).await;
    asked.sort_by(|a, b| a.1.bare().cmp(b.1.bare()));
    assert_eq!(
        asked,
        [
            ("default".to_owned(), Route::BareId("MISSING".to_owned())),
            ("default".to_owned(), Route::BareId("OTHER".to_owned())),
        ]
    );
}

/// R9: on WEBJS and WPP an edit or a revoke doesn't ask: their full id isn't
/// known. A reaction asks by the full id it has.
#[tokio::test]
async fn webjs_and_wpp_ask_only_for_a_reactions_message_by_its_full_id() {
    let h = Harness::new().await;
    for engine in [Engine::Webjs, Engine::Wpp] {
        h.live_as(engine, edit("A1", Some("EDITED"), "new", 10))
            .await;
        h.live_as(engine, revoke(&incoming_id("A2"), Some("REVOKED")))
            .await;
    }
    h.live_as(
        Engine::Webjs,
        reaction(&own_id("REACTED"), None, CONTACT, "👍", 11.0),
    )
    .await;
    h.settle().await;
    assert_eq!(
        h.fetches.asked_after(1).await,
        [(
            "default".to_owned(),
            Route::FullId(message_id(&own_id("REACTED")))
        )]
    );
}

/// R9: a message that comes in the same batch as the edit that waited for it
/// takes the edit there, and nobody asks the server for it.
#[tokio::test(start_paused = true)]
async fn a_message_in_the_same_batch_as_its_edit_is_not_asked_for() {
    let h = Harness::new().await;
    h.live(edit("A1", Some("SAMEBATCH"), "edited", 20)).await;
    h.live(any(incoming("SAMEBATCH", 10, "first"))).await;
    h.settle_unguarded().await;
    let row = h.stored(&incoming_id("SAMEBATCH")).await.message;
    assert_eq!(row.body.as_deref(), Some("edited"));
    assert_eq!(h.fetches.asked(), []);
}

/// R9: the fetched message goes in as a page of `History`, and the patches
/// that waited for it apply in that write.
#[tokio::test]
async fn a_fetched_message_goes_in_as_history_and_takes_its_patches() {
    let mut h = Harness::new().await;
    h.fetches.give(
        Route::BareId("FETCHED".to_owned()),
        incoming("FETCHED", 100, "before the edit"),
    );
    h.live(edit("A1", Some("FETCHED"), "after the edit", 120))
        .await;
    let signal = h.fetched().await;
    let row = h.stored(&incoming_id("FETCHED")).await;
    assert_eq!(signal.pk, row.pk);
    assert!(signal.inserted);
    assert_eq!(row.message.body.as_deref(), Some("after the edit"));
    assert_eq!(row.message.edited_at, Some(120));
}

/// R9: a server is asked for at most four messages at once. The others
/// wait for their turn, and each bare id is still asked for once.
#[tokio::test(start_paused = true)]
async fn a_server_is_asked_for_four_messages_at_most_at_once() {
    const LIMIT: usize = FETCHES_PER_SERVER;
    assert_eq!(LIMIT, 4);
    let gated = Gated::new();
    let h = Harness::with_fetch(Arc::clone(&gated) as Arc<dyn Fetch>).await;
    let total = LIMIT * 3;
    let bare = |n: usize| format!("WAITS{n:02}");
    for n in 0..total {
        h.live(edit(&format!("A{n}"), Some(&bare(n)), "new", 10))
            .await;
    }
    h.settle_unguarded().await;
    gated
        .until("the first fetches", |flights| flights.started >= LIMIT)
        .await;
    gated.gate.add_permits(total);
    let flights = gated
        .until("every fetch", |flights| flights.ended == total)
        .await;
    assert_eq!(flights.started, total);
    assert_eq!(flights.most, LIMIT, "at most four at once");
    let mut asked = gated.asked();
    asked.sort_by(|a, b| a.bare().cmp(b.bare()));
    let expected: Vec<Route> = (0..total).map(|n| Route::BareId(bare(n))).collect();
    assert_eq!(asked, expected, "each once");
}

/// R9: once ingest stops, no fetch of its own goes on: the ones in flight
/// are aborted with it.
#[tokio::test(start_paused = true)]
async fn stopping_ingest_aborts_its_fetches() {
    let gated = Gated::new();
    let h = Harness::with_fetch(Arc::clone(&gated) as Arc<dyn Fetch>).await;
    h.live(edit("A1", Some("STOPS1"), "new", 10)).await;
    h.live(edit("A2", Some("STOPS2"), "new", 10)).await;
    h.settle_unguarded().await;
    gated
        .until("both fetches", |flights| flights.started == 2)
        .await;
    // The harness holds the only handle: ingest stops.
    drop(h.ingest);
    let flights = gated
        .until("the fetches are gone", |flights| flights.dropped == 2)
        .await;
    assert_eq!(flights.ended, 0, "aborted, not answered");
}

// ---- Deleted sessions (spec M2-03b) ---------------------------------------------

/// A patch for a session that was deleted stores nothing, waits for nothing
/// and asks for nothing.
#[tokio::test]
async fn a_patch_for_a_deleted_session_stores_and_asks_for_nothing() {
    let h = Harness::new().await;
    let server = h.server;
    let listed = serde_json::from_value(json!([
        { "name": "default", "status": "WORKING", "me": null },
    ]))
    .expect("a list");
    h.store
        .write(move |conn| crate::sessions::reconcile(conn, server, listed, false, 1))
        .await
        .expect("stores the list");
    let key = h.session();
    h.store
        .write(move |conn| crate::sessions::forget_session(conn, key, 1))
        .await
        .expect("deletes the session");
    h.live(edit("A1", Some("DELETED"), "late", 10)).await;
    h.live(reaction(&incoming_id("DELETED"), None, CONTACT, "👍", 11.0))
        .await;
    h.live(ack(&own_id("DELETED"), json!(3))).await;
    h.settle().await;
    assert_eq!(h.fetches.asked(), []);
    let page = h
        .ingest
        .page(
            h.session(),
            Engine::Gows,
            Origin::GapFill,
            vec![own("DELETED", 10)],
        )
        .await
        .expect("ingest runs");
    assert_eq!(page, [], "the session stays deleted");
}

// ---- AC6 (R10): one patch per message per batch --------------------------------

/// AC6 (R10): 200 acks for one message within 16 ms are one `MessagePatch`,
/// with the message as it ends up.
#[tokio::test(start_paused = true)]
async fn two_hundred_acks_for_one_message_within_the_window_are_one_patch() {
    let mut h = Harness::new().await;
    h.live(any(own("BURST", 10))).await;
    h.settle_unguarded().await;
    let _ = h.events();
    tokio::time::advance(WINDOW).await;
    for n in 0..200 {
        let code = [0, 1, 2, 3, 4][n % 5];
        h.live(ack(&own_id("BURST"), json!(code))).await;
        // 200 acks in 10 ms: the window is 16 ms from the first.
        tokio::time::advance(Duration::from_micros(50)).await;
    }
    h.settle_unguarded().await;
    let told = patches(h.events());
    assert_eq!(told.len(), 1, "one MessagePatch");
    assert_eq!(told[0].0.message.ack, Some(Ack::Played));
}
