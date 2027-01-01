//! The batches on paused time (spec M1-16, AC2): the clock moves only when
//! everything waits for it, so every time here is exact.

use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll};

use switchloft_core::events::{Server, ServerView, SessionView};
use switchloft_core::unread::UnreadTotals;
use tokio::time::sleep;
use waha_types::{Engine, ServerId, SessionKey, SessionStatus, StatusData, Tier};

use super::*;
use crate::dto::{
    BridgeError, ConnectionDto, EngineDto, ErrorCode, KeyScopeDto, ProbeStateDto, ProbeStepDto,
    ServerDto, SessionDto, SessionStatusDto, StatusDataDto, TierDto,
};

const MS: Duration = Duration::from_millis(1);
const HOUR: Duration = Duration::from_secs(3600);

/// Records each batch with the time it came.
#[derive(Clone)]
struct Recorder {
    start: Instant,
    batches: mpsc::UnboundedSender<(Duration, UiEventBatch)>,
    is_open: Arc<AtomicBool>,
}

impl BatchSink for Recorder {
    fn send(&self, batch: UiEventBatch) -> bool {
        let _ = self.batches.send((self.start.elapsed(), batch));
        self.is_open.load(Ordering::SeqCst)
    }
}

/// Counts how often a future is polled.
struct Counted<F> {
    future: Pin<Box<F>>,
    polls: Arc<AtomicUsize>,
}

impl<F: Future> Future for Counted<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<F::Output> {
        self.polls.fetch_add(1, Ordering::SeqCst);
        self.future.as_mut().poll(cx)
    }
}

/// The task with both its ends in the test's hands.
struct Harness {
    core: mpsc::Sender<CoreEvent>,
    window: watch::Sender<WindowState>,
    events: Events,
    polls: Arc<AtomicUsize>,
    start: Instant,
}

impl Harness {
    fn new() -> Self {
        // As small as it can be: nothing may wait for room in it.
        let (core, received) = mpsc::channel(1);
        let window = watch::Sender::default();
        let (events, task) = Events::new(received, window.subscribe());
        let polls = Arc::new(AtomicUsize::new(0));
        tokio::spawn(Counted {
            future: Box::pin(task),
            polls: Arc::clone(&polls),
        });
        Self {
            core,
            window,
            events,
            polls,
            start: Instant::now(),
        }
    }

    /// A listener, as Dart is one.
    fn listen(&self) -> (Recorder, mpsc::UnboundedReceiver<(Duration, UiEventBatch)>) {
        let (batches, received) = mpsc::unbounded_channel();
        let recorder = Recorder {
            start: self.start,
            batches,
            is_open: Arc::new(AtomicBool::new(true)),
        };
        self.events.subscribe(recorder.clone());
        (recorder, received)
    }

    fn show(&self, visible: bool) {
        self.window.send_modify(|state| state.visible = visible);
    }

    async fn core(&self, event: CoreEvent) {
        self.core.send(event).await.expect("the task runs");
    }
}

/// Everything that came so far: how many milliseconds after the start, and
/// what.
fn so_far(
    batches: &mut mpsc::UnboundedReceiver<(Duration, UiEventBatch)>,
) -> Vec<(u128, Vec<UiEvent>)> {
    std::iter::from_fn(|| batches.try_recv().ok())
        .map(|(at, batch)| (at.as_millis(), batch.events))
        .collect()
}

fn server_id(n: u64) -> ServerId {
    format!("{n:026}").parse().expect("a ULID")
}

fn session_key(server: u64, name: &str) -> SessionKey {
    SessionKey {
        server: server_id(server),
        name: name.to_owned(),
    }
}

fn session_ref(server: u64, name: &str) -> SessionRef {
    SessionRef {
        server_id: server_id(server).to_string(),
        name: name.to_owned(),
    }
}

fn status(server: u64, name: &str, at: i64) -> CoreEvent {
    CoreEvent::SessionStatus {
        session: session_key(server, name),
        status: SessionStatus::Working,
        data: StatusData::None,
        status_at: Some(at),
    }
}

fn status_dto(server: u64, name: &str, at: i64) -> UiEvent {
    UiEvent::SessionStatus {
        session: session_ref(server, name),
        status: SessionStatusDto::Working,
        status_data: StatusDataDto::None,
        status_at: Some(at),
    }
}

fn server(n: u64, name: &str) -> CoreEvent {
    CoreEvent::ServerChanged {
        server: ServerView {
            server: Server {
                id: server_id(n),
                name: name.to_owned(),
                base_url: "https://waha.example.com".to_owned(),
                engine: Engine::Gows,
                version: None,
                tier: Tier::Core,
                worker_id: None,
                key_ref: None,
                key_scope: Some("admin".to_owned()),
                tls_mode: None,
                insecure_http: false,
                ssh_profile_id: None,
                last_seen_at: None,
            },
            state: None,
            session_count: 1,
        },
    }
}

fn server_dto(n: u64, name: &str) -> UiEvent {
    UiEvent::ServerChanged(ServerDto {
        id: server_id(n).to_string(),
        name: name.to_owned(),
        base_url: "https://waha.example.com".to_owned(),
        engine: EngineDto::Gows,
        version: None,
        tier: TierDto::Core,
        worker_id: None,
        key_scope: Some(KeyScopeDto::Admin),
        connection: ConnectionDto::NotStarted,
        insecure_http: false,
        session_count: 1,
        last_seen_at: None,
    })
}

fn session_dto(server: u64, name: &str, color: u8) -> SessionDto {
    SessionDto {
        server_id: server_id(server).to_string(),
        name: name.to_owned(),
        status: SessionStatusDto::Starting,
        status_data: StatusDataDto::PasskeyConfirmation {
            code: "1234".to_owned(),
        },
        status_at: Some(1),
        me_id: Some("15550001111@c.us".to_owned()),
        me_pushname: None,
        metadata: None,
        color: Some(color),
        last_activity_at: None,
        unread_chats: 0,
        unread_messages: 0,
        unread_mentions: 0,
    }
}

fn probe(call: &str, step: ProbeStepDto, state: ProbeStateDto) -> UiEvent {
    UiEvent::ProbeProgress {
        request_id: call.to_owned(),
        step,
        state,
    }
}

fn error(message: &str) -> UiEvent {
    UiEvent::Error(BridgeError {
        code: ErrorCode::Store,
        message: message.to_owned(),
        trace_id: None,
        retry_after_secs: None,
    })
}

/// AC2 (R4): a burst is one event, the newest, 16 ms after the first.
#[tokio::test(start_paused = true)]
async fn two_hundred_statuses_in_16_ms_are_one_batch_with_one_event() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    sleep(100 * MS).await;
    for at in 1..=200 {
        harness.core(status(1, "default", at)).await;
        if at % 20 == 0 {
            sleep(MS).await;
        }
    }
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(116, vec![status_dto(1, "default", 200)])]
    );
}

/// R4: the next batch is another 16 ms later, not a moment after the last.
#[tokio::test(start_paused = true)]
async fn a_visible_window_gets_a_batch_every_16_ms_while_things_change() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    for at in 0..64 {
        harness.core(status(1, "default", at)).await;
        sleep(MS).await;
    }
    sleep(HOUR).await;
    let times: Vec<_> = so_far(&mut batches).into_iter().map(|(at, _)| at).collect();
    assert_eq!(times.len(), 4, "{times:?}");
    assert_eq!(times[0], 16);
    assert!(
        times
            .windows(2)
            .all(|pair| (16..=17).contains(&(pair[1] - pair[0]))),
        "{times:?}"
    );
}

/// AC2 (R4): hidden, the same takes 250 ms. A window that comes back doesn't
/// wait for what is old already.
#[tokio::test(start_paused = true)]
async fn a_hidden_window_gets_a_batch_after_250_ms() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    harness.show(false);
    for at in 1..=200 {
        harness.core(status(1, "default", at)).await;
        sleep(MS).await;
    }
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(250, vec![status_dto(1, "default", 200)])]
    );

    let start = harness.start.elapsed().as_millis();
    harness.core(status(1, "default", 201)).await;
    sleep(100 * MS).await;
    harness.show(true);
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(start + 100, vec![status_dto(1, "default", 201)])]
    );
}

/// AC2 (R4): with nothing to send there is no batch, and nothing wakes the
/// task up. That holds after a batch, and for a hidden window.
#[tokio::test(start_paused = true)]
async fn an_idle_stream_has_no_batches_and_no_timer() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    for visible in [true, false] {
        harness.show(visible);
        harness.core(status(1, "default", 1)).await;
        sleep(HOUR).await;
        assert_eq!(so_far(&mut batches).len(), 1, "visible: {visible}");
        let before = harness.polls.load(Ordering::SeqCst);
        sleep(24 * HOUR).await;
        assert_eq!(so_far(&mut batches), []);
        assert_eq!(
            harness.polls.load(Ordering::SeqCst),
            before,
            "visible: {visible}"
        );
    }
}

/// AC2 (R3, R4): every kind of event in one batch, the newest of each thing,
/// in the order the things first changed.
#[tokio::test(start_paused = true)]
async fn a_batch_has_the_newest_event_of_each_thing() {
    use ProbeStateDto::{Done, Running};
    use ProbeStepDto::{Normalize, Ping};

    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    harness.core(server(1, "old")).await;
    harness.core(status(1, "default", 1)).await;
    harness.core(server(2, "other")).await;
    harness.core(server(1, "new")).await;
    harness.core(status(1, "work", 1)).await;
    harness.core(status(2, "default", 1)).await;
    harness.core(status(1, "default", 2)).await;
    harness
        .core(CoreEvent::SessionRemoved {
            session: session_key(1, "work"),
        })
        .await;
    let upsert = UiEvent::SessionUpsert(session_dto(1, "sales", 3));
    for event in [
        upsert.clone(),
        probe("req-1", Normalize, Running),
        probe("req-2", Normalize, Running),
        probe("req-1", Normalize, Done),
        probe("req-1", Ping, Running),
        error("one"),
        error("two"),
        error("one"),
    ] {
        harness.events.push(event);
    }
    sleep(HOUR).await;

    let [(at, mut batch)] = <[_; 1]>::try_from(so_far(&mut batches)).expect("one batch");
    assert_eq!(at, 16);
    // What comes from the core and what doesn't have no order between them.
    let is_pushed = |event: &UiEvent| {
        matches!(
            event,
            UiEvent::SessionUpsert(_) | UiEvent::ProbeProgress { .. } | UiEvent::Error(_)
        )
    };
    let pushed: Vec<_> = batch.extract_if(.., |event| is_pushed(event)).collect();
    assert_eq!(
        batch,
        [
            server_dto(1, "new"),
            status_dto(1, "default", 2),
            server_dto(2, "other"),
            UiEvent::SessionRemoved(session_ref(1, "work")),
            status_dto(2, "default", 1),
        ]
    );
    assert_eq!(
        pushed,
        [
            upsert,
            probe("req-1", Ping, Running),
            probe("req-2", Normalize, Running),
            error("one"),
            error("two"),
        ]
    );
}

/// The core sends a new session and its next status right after each other.
/// With only the last one, the UI would never hear about the session.
#[tokio::test(start_paused = true)]
async fn a_status_goes_into_the_session_that_waits_before_it() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let session = session_dto(1, "default", 3);
    harness.events.push(UiEvent::SessionUpsert(session.clone()));
    harness.events.push(status_dto(1, "default", 7));
    sleep(HOUR).await;
    let whole = UiEvent::SessionUpsert(SessionDto {
        status: SessionStatusDto::Working,
        status_data: StatusDataDto::None,
        status_at: Some(7),
        ..session.clone()
    });
    assert_eq!(so_far(&mut batches), [(16, vec![whole])]);

    // A whole session has the newest status, and a removed one has none.
    let session = UiEvent::SessionUpsert(session);
    let gone = UiEvent::SessionRemoved(session_ref(1, "default"));
    for (events, newest) in [
        ([status_dto(1, "default", 8), session.clone()], &session),
        ([session.clone(), gone.clone()], &gone),
    ] {
        for event in events {
            harness.events.push(event);
        }
        sleep(HOUR).await;
        let told: Vec<_> = so_far(&mut batches).into_iter().map(|(_, b)| b).collect();
        assert_eq!(told, [vec![newest.clone()]]);
    }
}

/// A session logged in as another account comes as a whole session (spec
/// M1-15b, R2): its chats are other ones from then on. A batch has only the
/// new account, with nothing of the old one: not its id, and not its name when
/// the new one has none. Also when a status comes before or after it.
#[tokio::test(start_paused = true)]
async fn a_session_of_another_account_keeps_nothing_of_the_old_one() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let logged_in = |me: &str, pushname: Option<&str>| CoreEvent::SessionUpsert {
        session: SessionView {
            key: session_key(1, "default"),
            status: SessionStatus::Working,
            data: StatusData::None,
            status_at: Some(1),
            me_id: Some(me.parse().expect("an id")),
            me_lid: None,
            me_pushname: pushname.map(str::to_owned),
            metadata_json: None,
            color: Some(2),
            last_activity_at: None,
            unread: UnreadTotals::default(),
        },
    };
    harness
        .core(logged_in("15550001111@c.us", Some("Old")))
        .await;
    harness.core(status(1, "default", 2)).await;
    harness.core(logged_in("15550002222@c.us", None)).await;
    harness.core(status(1, "default", 3)).await;
    sleep(HOUR).await;

    let new = SessionDto {
        server_id: server_id(1).to_string(),
        name: "default".to_owned(),
        status: SessionStatusDto::Working,
        status_data: StatusDataDto::None,
        status_at: Some(3),
        me_id: Some("15550002222@c.us".to_owned()),
        me_pushname: None,
        metadata: None,
        color: Some(2),
        last_activity_at: None,
        unread_chats: 0,
        unread_messages: 0,
        unread_mentions: 0,
    };
    assert_eq!(
        so_far(&mut batches),
        [(16, vec![UiEvent::SessionUpsert(new)])]
    );
}

/// Dart must hear that a session went (review of #206). A status after the
/// removal can't undo it: the core sends a status only for a session it has
/// stored, and a whole session for one it stores again. A session that does
/// come back follows its removal, so Dart drops the old one first.
#[tokio::test(start_paused = true)]
async fn a_removal_is_never_lost_to_what_comes_after_it() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let gone = UiEvent::SessionRemoved(session_ref(1, "default"));
    let removed = || CoreEvent::SessionRemoved {
        session: session_key(1, "default"),
    };

    // From the core, in this order. The core itself never sends the last
    // one: this is the rule that guards against it.
    harness.core(status(1, "default", 1)).await;
    harness.core(removed()).await;
    harness.core(status(1, "default", 2)).await;
    sleep(HOUR).await;
    assert_eq!(so_far(&mut batches), [(16, vec![gone.clone()])]);

    // It comes back, and its status goes into it. In the app only the core
    // sends session events; pushed here, their order is exact. The status
    // right after the removal is the guarded case again.
    let session = session_dto(1, "default", 3);
    for event in [
        gone.clone(),
        status_dto(1, "default", 3),
        UiEvent::SessionUpsert(session.clone()),
        status_dto(1, "default", 7),
    ] {
        harness.events.push(event);
    }
    sleep(HOUR).await;
    let back = UiEvent::SessionUpsert(SessionDto {
        status: SessionStatusDto::Working,
        status_data: StatusDataDto::None,
        status_at: Some(7),
        ..session
    });
    let told: Vec<_> = so_far(&mut batches).into_iter().map(|(_, b)| b).collect();
    assert_eq!(told, [vec![gone.clone(), back.clone()]]);

    // Back and gone again: Dart hears only that it is gone, once or twice.
    for event in [gone.clone(), back, gone.clone()] {
        harness.events.push(event);
    }
    sleep(HOUR).await;
    let told: Vec<_> = so_far(&mut batches).into_iter().map(|(_, b)| b).collect();
    let [batch] = <[_; 1]>::try_from(told).expect("one batch");
    assert_eq!(batch.last(), Some(&gone));
    assert!(batch.iter().all(|event| *event == gone), "{batch:?}");
}

/// `remove_server` puts what waits through the rules again. A session that
/// came back stays after its removal, unless its own server is the one that
/// went.
#[tokio::test(start_paused = true)]
async fn a_session_that_came_back_stays_when_another_server_goes() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let gone = UiEvent::SessionRemoved(session_ref(1, "default"));
    let session = session_dto(1, "default", 3);
    let back = UiEvent::SessionUpsert(SessionDto {
        status: SessionStatusDto::Working,
        status_data: StatusDataDto::None,
        status_at: Some(7),
        ..session.clone()
    });
    for (server, told) in [(2, vec![gone.clone(), back]), (1, vec![gone.clone()])] {
        harness.events.push(gone.clone());
        harness.events.push(UiEvent::SessionUpsert(session.clone()));
        harness
            .events
            .server_removed(server_id(server).to_string())
            .await;
        harness.events.push(status_dto(1, "default", 7));
        sleep(HOUR).await;
        let batches: Vec<_> = so_far(&mut batches).into_iter().map(|(_, b)| b).collect();
        assert_eq!(batches, [told], "server {server} removed");
    }
}

/// R2, R4: the sockets run before Dart listens. Nothing may hold them up, and
/// what Dart missed comes with its first batch.
#[tokio::test(start_paused = true)]
async fn events_are_read_before_anybody_listens_and_come_first() {
    let harness = Harness::new();
    harness.events.push(error("the servers can't be read"));
    sleep(MS).await;
    for at in 1..=1000 {
        harness.core(status(1, "default", at)).await;
    }
    sleep(HOUR).await;
    let idle = harness.polls.load(Ordering::SeqCst);
    sleep(HOUR).await;
    assert_eq!(harness.polls.load(Ordering::SeqCst), idle, "no timer");

    let start = harness.start.elapsed().as_millis();
    let (_dart, mut batches) = harness.listen();
    sleep(HOUR).await;
    let told = so_far(&mut batches);
    assert_eq!(
        told,
        [(
            start,
            vec![
                error("the servers can't be read"),
                status_dto(1, "default", 1000)
            ]
        )],
        "at once: they are old"
    );
}

/// A hot restart listens again. The old stream gets nothing any more.
#[tokio::test(start_paused = true)]
async fn only_the_newest_listener_gets_batches() {
    let harness = Harness::new();
    let (_old, mut old_batches) = harness.listen();
    let (new, mut new_batches) = harness.listen();
    harness.core(status(1, "default", 1)).await;
    sleep(HOUR).await;
    assert_eq!(so_far(&mut old_batches), []);
    assert_eq!(so_far(&mut new_batches).len(), 1);

    // Dart cancels: the first batch after that finds it out.
    new.is_open.store(false, Ordering::SeqCst);
    for at in 2..=3 {
        harness.core(status(1, "default", at)).await;
        sleep(HOUR).await;
    }
    assert_eq!(so_far(&mut new_batches).len(), 1, "nobody listens");
    let (_again, mut batches) = harness.listen();
    sleep(HOUR).await;
    assert_eq!(so_far(&mut batches).len(), 1, "the one after");
}

/// `remove_server` has returned: a `ServerChanged` that was on its way must
/// not bring the server back. The sessions still go one by one.
#[tokio::test(start_paused = true)]
async fn a_removed_server_never_comes_back() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    harness.core(server(1, "doomed")).await;
    harness.core(status(1, "default", 1)).await;
    harness.core(server(2, "kept")).await;
    harness
        .events
        .server_removed(server_id(1).to_string())
        .await;
    harness.core(server(1, "doomed")).await;
    harness.core(status(1, "default", 2)).await;
    for name in ["default", "work"] {
        harness
            .core(CoreEvent::SessionRemoved {
                session: session_key(1, name),
            })
            .await;
    }
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                server_dto(2, "kept"),
                UiEvent::SessionRemoved(session_ref(1, "default")),
                UiEvent::SessionRemoved(session_ref(1, "work")),
            ]
        )]
    );

    harness.core(server(1, "doomed")).await;
    sleep(HOUR).await;
    assert_eq!(so_far(&mut batches), [], "and no empty batch");
}

/// Spec M3-12, R10: a batch has the newest `MediaReady` of each file of each
/// message: a message's thumb doesn't hide its original.
#[tokio::test(start_paused = true)]
async fn a_batch_has_the_newest_media_ready_of_each_file() {
    use switchloft_core::inbox::MessageRef;
    use switchloft_core::media::MediaVariant as Variant;
    use waha_types::MessageId;

    use crate::dto::{MediaVariant, MsgRef};

    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let ready = |bare: &str, variant, path: &str| CoreEvent::MediaReady {
        msg: MessageRef {
            session: session_key(1, "default"),
            id: MessageId::parse(&format!("false_15550001111@c.us_{bare}")).expect("an id"),
        },
        variant,
        path: path.to_owned(),
        width: None,
        height: None,
    };
    harness.core(ready("A", Variant::Original, "/a")).await;
    harness.core(ready("A", Variant::Thumb, "/a-thumb")).await;
    harness.core(ready("B", Variant::Original, "/b")).await;
    harness
        .core(ready("A", Variant::Original, "/a-again"))
        .await;
    sleep(HOUR).await;

    let [(_, batch)] = <[_; 1]>::try_from(so_far(&mut batches)).expect("one batch");
    let dto = |bare: &str, variant, path: &str| UiEvent::MediaReady {
        msg: MsgRef {
            server_id: server_id(1).to_string(),
            session: "default".to_owned(),
            msg_id: format!("false_15550001111@c.us_{bare}"),
        },
        variant,
        path: path.to_owned(),
        width: None,
        height: None,
    };
    assert_eq!(
        batch,
        [
            dto("A", MediaVariant::Original, "/a-again"),
            dto("A", MediaVariant::Thumb, "/a-thumb"),
            dto("B", MediaVariant::Original, "/b"),
        ]
    );
}

// ---- Chats (spec M3-09, R11) -------------------------------------------------

/// A chat of `server`'s `default` session.
fn chat_key(server: u64, id: &str) -> switchloft_core::events::ChatRef {
    chat_key_in(server, "default", id)
}

/// A chat of `server`'s session `session`.
fn chat_key_in(server: u64, session: &str, id: &str) -> switchloft_core::events::ChatRef {
    switchloft_core::events::ChatRef {
        session: session_key(server, session),
        chat_id: id.parse().expect("a chat id"),
    }
}

/// Its DTO.
fn chat_ref(server: u64, id: &str) -> crate::dto::ChatRef {
    chat_ref_in(server, "default", id)
}

/// Its DTO, of `server`'s session `session`.
fn chat_ref_in(server: u64, session: &str, id: &str) -> crate::dto::ChatRef {
    crate::dto::ChatRef {
        server_id: server_id(server).to_string(),
        session: session.to_owned(),
        chat_id: id.to_owned(),
    }
}

/// The core's upsert of one chat, at `last_ts`, with the row id `pk`.
fn chat_upsert(server: u64, id: &str, pk: i64, last_ts: i64) -> CoreEvent {
    chat_upsert_in(server, "default", id, pk, last_ts)
}

/// The core's upsert of one chat of `server`'s session `session`.
fn chat_upsert_in(server: u64, session: &str, id: &str, pk: i64, last_ts: i64) -> CoreEvent {
    use switchloft_core::events::{Chat, StoredChat};
    use switchloft_core::inbox::ChatPk;

    let chat = chat_key_in(server, session, id);
    CoreEvent::ChatsUpsert {
        chats: vec![StoredChat {
            pk: ChatPk::new(pk),
            chat: Chat {
                session: chat.session,
                chat_id: chat.chat_id,
                name: None,
                avatar_media: None,
                last_msg_pk: None,
                last_ts,
                unread: 0,
                unread_mentions: 0,
                archived: false,
                pinned: false,
                muted_until: None,
                draft: None,
                raw_json: None,
            },
        }],
    }
}

fn chat_removed(server: u64, id: &str, merged_into: Option<&str>) -> CoreEvent {
    CoreEvent::ChatRemoved {
        chat: chat_key(server, id),
        merged_into: merged_into.map(|into| chat_key(server, into)),
    }
}

fn changed_dto(server: u64, id: &str, pk: i64, last_ts: i64) -> UiEvent {
    changed_dto_in(server, "default", id, pk, last_ts)
}

/// The DTO of a change of a chat of `server`'s session `session`.
fn changed_dto_in(server: u64, session: &str, id: &str, pk: i64, last_ts: i64) -> UiEvent {
    UiEvent::ChatChanged {
        chat: chat_ref_in(server, session, id),
        last_ts,
        pk,
    }
}

fn removed_dto(server: u64, id: &str, merged_into: Option<&str>) -> UiEvent {
    UiEvent::ChatRemoved {
        chat: chat_ref(server, id),
        merged_into: merged_into.map(|into| chat_ref(server, into)),
    }
}

/// AC7 (R11): three changes of one chat in a batch are one `ChatChanged`,
/// the newest, where the chat first changed. Another chat keeps its own.
#[tokio::test(start_paused = true)]
async fn a_batch_has_the_newest_change_of_each_chat() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let (a, b) = ("15550001111@c.us", "120363000000000001@g.us");
    harness.core(chat_upsert(1, a, 4, 100)).await;
    harness.core(chat_upsert(1, b, 5, 101)).await;
    harness.core(chat_upsert(1, a, 4, 102)).await;
    harness.core(chat_upsert(1, a, 4, 103)).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![changed_dto(1, a, 4, 103), changed_dto(1, b, 5, 101)]
        )]
    );
}

/// AC7 (R11): a chat removed and then back is both, in that order, so Dart
/// drops the old row before it reads the new one. Back and gone again, it is
/// gone.
#[tokio::test(start_paused = true)]
async fn a_chat_removed_and_back_keeps_its_order() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "100000000000001@lid";
    harness.core(chat_removed(1, a, None)).await;
    harness.core(chat_upsert(1, a, 9, 200)).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(16, vec![removed_dto(1, a, None), changed_dto(1, a, 9, 200)])]
    );

    harness.core(chat_removed(1, a, None)).await;
    harness.core(chat_upsert(1, a, 9, 201)).await;
    harness
        .core(chat_removed(1, a, Some("15550001111@c.us")))
        .await;
    sleep(HOUR).await;
    let told: Vec<_> = so_far(&mut batches).into_iter().map(|(_, b)| b).collect();
    let [batch] = <[_; 1]>::try_from(told).expect("one batch");
    // The survivor's messages are told apart (spec M3-10, review M1).
    let (rows, messages): (Vec<_>, Vec<_>) = batch
        .iter()
        .partition(|event| !matches!(event, UiEvent::MessagesChanged { .. }));
    assert_eq!(messages, [&messages_dto(1, "15550001111@c.us", &[])]);
    assert_eq!(
        rows.last(),
        Some(&&removed_dto(1, a, Some("15550001111@c.us")))
    );
    let all_gone = rows
        .iter()
        .all(|event| matches!(event, UiEvent::ChatRemoved { .. }));
    assert!(all_gone, "{batch:?}");
}

/// AC7 (R11): a chat that changed and then went is one removal.
#[tokio::test(start_paused = true)]
async fn a_change_then_a_removal_is_one_removal() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let (lid, phone) = ("100000000000001@lid", "15550001111@c.us");
    harness.core(chat_upsert(1, lid, 3, 300)).await;
    harness.core(chat_removed(1, lid, Some(phone))).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                removed_dto(1, lid, Some(phone)),
                messages_dto(1, phone, &[])
            ]
        )]
    );
}

/// Spec M3-03b, AC1 (R1, R2): a merge without the row of the `@lid` tells
/// the survivor's row and its thread. Dart gets one `ChatChanged` and one
/// `MessagesChanged` with an empty list: every message.
#[tokio::test(start_paused = true)]
async fn a_thread_a_merge_changed_is_one_change_of_all_its_messages() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let phone = "15550001111@c.us";
    harness.core(chat_upsert(1, phone, 4, 200)).await;
    harness
        .core(CoreEvent::ThreadChanged {
            chat: chat_key(1, phone),
        })
        .await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![changed_dto(1, phone, 4, 200), messages_dto(1, phone, &[])]
        )]
    );
}

/// AC7 (R11): a removed server's chat events are dropped, those that wait
/// and those still on their way. Another server's stay.
#[tokio::test(start_paused = true)]
async fn a_removed_servers_chats_are_dropped() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "15550001111@c.us";
    harness.core(chat_upsert(1, a, 1, 400)).await;
    harness.core(chat_upsert(2, a, 2, 401)).await;
    harness
        .events
        .server_removed(server_id(1).to_string())
        .await;
    harness.core(chat_upsert(1, a, 1, 402)).await;
    harness.core(chat_removed(1, a, None)).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(16, vec![changed_dto(2, a, 2, 401)])]
    );
}

/// Spec M3-09, R11: removing another server puts what waits through the
/// rules again, and a chat that came back stays after its removal.
#[tokio::test(start_paused = true)]
async fn a_chat_that_came_back_stays_when_another_server_goes() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "100000000000001@lid";
    harness.core(chat_removed(1, a, None)).await;
    harness.core(chat_upsert(1, a, 9, 500)).await;
    harness
        .events
        .server_removed(server_id(2).to_string())
        .await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(16, vec![removed_dto(1, a, None), changed_dto(1, a, 9, 500)])]
    );
}

/// Review L2: a chat is its server's, its session's and its id's. The same
/// id in two sessions, or on two servers, is two chats: one `ChatChanged`
/// each, the newest.
#[tokio::test(start_paused = true)]
async fn the_same_chat_id_in_two_sessions_or_on_two_servers_is_two_chats() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "15550001111@c.us";
    harness.core(chat_upsert_in(1, "default", a, 1, 100)).await;
    harness.core(chat_upsert_in(1, "work", a, 2, 101)).await;
    harness.core(chat_upsert_in(2, "default", a, 3, 102)).await;
    harness.core(chat_upsert_in(1, "default", a, 1, 103)).await;
    harness.core(chat_upsert_in(1, "work", a, 2, 104)).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                changed_dto_in(1, "default", a, 1, 103),
                changed_dto_in(1, "work", a, 2, 104),
                changed_dto_in(2, "default", a, 3, 102),
            ]
        )]
    );
}

// ---- Messages (spec M3-10, R10) ----------------------------------------------

/// The events of each batch so far, without their times.
fn events_so_far(
    batches: &mut mpsc::UnboundedReceiver<(Duration, UiEventBatch)>,
) -> Vec<Vec<UiEvent>> {
    so_far(batches).into_iter().map(|(_, b)| b).collect()
}

/// The core's upsert of messages of a chat of `server`'s `default` session,
/// one per row id, as the store has them.
fn messages_upsert(server: u64, id: &str, pks: &[i64]) -> CoreEvent {
    CoreEvent::MessagesUpsert {
        messages: pks
            .iter()
            .map(|&pk| stored_message(server, id, pk))
            .collect(),
    }
}

/// The core's patch of one message.
fn message_patch(server: u64, id: &str, pk: i64) -> CoreEvent {
    CoreEvent::MessagePatch {
        message: stored_message(server, id, pk),
        reactions: Vec::new(),
    }
}

fn stored_message(server: u64, id: &str, pk: i64) -> switchloft_core::events::StoredMessage {
    use switchloft_core::events::{Message, StoredMessage};
    use switchloft_core::inbox::MessagePk;

    let chat = chat_key(server, id);
    StoredMessage {
        pk: MessagePk::new(pk),
        ord: 0,
        message: Message {
            session: chat.session,
            chat_id: chat.chat_id,
            id: format!("false_{id}_M{pk}").parse().expect("an id"),
            temp_id: None,
            sender_id: None,
            ts: 1_767_139_200,
            kind: "text".to_owned(),
            body: None,
            has_media: false,
            media_hash: None,
            quoted_msg_id: None,
            quoted_body: None,
            ack: None,
            edited_at: None,
            revoked: false,
            source: None,
            extra_json: None,
            raw_json: None,
        },
    }
}

fn messages_dto(server: u64, id: &str, pks: &[i64]) -> UiEvent {
    UiEvent::MessagesChanged {
        chat: chat_ref(server, id),
        pks: pks.to_vec(),
    }
}

/// AC8 (R10): a batch has one `MessagesChanged` per chat, with the union of
/// the row ids that changed in it, each once, in the order they first
/// changed: a patch and an upsert of the same message give its row id once.
/// It sits where the chat's messages first changed.
#[tokio::test(start_paused = true)]
async fn a_batch_has_each_changed_message_of_a_chat_once() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let (a, b) = ("15550001111@c.us", "120363000000000001@g.us");
    harness.core(messages_upsert(1, a, &[7, 8])).await;
    harness.core(messages_upsert(1, b, &[20])).await;
    harness.core(message_patch(1, a, 8)).await;
    harness.core(messages_upsert(1, a, &[9, 7])).await;
    harness.core(message_patch(1, a, 5)).await;
    harness.core(chat_upsert(1, a, 4, 100)).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                messages_dto(1, a, &[7, 8, 9, 5]),
                messages_dto(1, b, &[20]),
                changed_dto(1, a, 4, 100),
            ]
        )]
    );
}

/// AC8 (R10): past 500 row ids in a batch, the list is empty, "read again
/// what you show", and stays empty for the rest of the batch. The next
/// batch starts again.
#[tokio::test(start_paused = true)]
async fn more_than_500_changed_messages_of_a_chat_are_an_empty_list() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "15550001111@c.us";
    let first: Vec<i64> = (1..=300).collect();
    let second: Vec<i64> = (201..=500).collect();
    harness.core(messages_upsert(1, a, &first)).await;
    harness.core(messages_upsert(1, a, &second)).await;
    sleep(HOUR).await;
    let all: Vec<i64> = (1..=500).collect();
    assert_eq!(so_far(&mut batches), [(16, vec![messages_dto(1, a, &all)])]);

    harness.core(messages_upsert(1, a, &first)).await;
    harness.core(messages_upsert(1, a, &[301, 302])).await;
    let third: Vec<i64> = (303..=501).collect();
    harness.core(messages_upsert(1, a, &third)).await;
    harness.core(message_patch(1, a, 1)).await;
    harness.core(message_patch(1, a, 900)).await;
    sleep(HOUR).await;
    assert_eq!(events_so_far(&mut batches), [vec![messages_dto(1, a, &[])]]);

    harness.core(message_patch(1, a, 3)).await;
    sleep(HOUR).await;
    assert_eq!(
        events_so_far(&mut batches),
        [vec![messages_dto(1, a, &[3])]]
    );
}

/// AC8 (R10): a removed server's message events are dropped, those that
/// wait and those still on their way. Another server's stay.
#[tokio::test(start_paused = true)]
async fn a_removed_servers_messages_are_dropped() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "15550001111@c.us";
    harness.core(messages_upsert(1, a, &[1])).await;
    harness.core(messages_upsert(2, a, &[2])).await;
    harness
        .events
        .server_removed(server_id(1).to_string())
        .await;
    harness.core(messages_upsert(1, a, &[3])).await;
    harness.core(message_patch(1, a, 1)).await;
    sleep(HOUR).await;
    assert_eq!(so_far(&mut batches), [(16, vec![messages_dto(2, a, &[2])])]);
}

/// Review M1: a merge's "read again what you show" for its survivor stays
/// empty for the rest of the batch, whatever row ids come after it, and it
/// sits where the survivor's messages first changed.
#[tokio::test(start_paused = true)]
async fn a_merges_empty_list_survives_the_batch() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let (lid, phone) = ("100000000000001@lid", "15550001111@c.us");
    harness.core(messages_upsert(1, phone, &[4])).await;
    harness.core(chat_removed(1, lid, Some(phone))).await;
    harness.core(messages_upsert(1, phone, &[5, 6])).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                messages_dto(1, phone, &[]),
                removed_dto(1, lid, Some(phone)),
            ]
        )]
    );
}

/// Review L3: a chat is its server's, its session's and its id's: the same
/// id in two sessions, or on two servers, is two `MessagesChanged`.
#[tokio::test(start_paused = true)]
async fn the_same_chat_id_in_two_sessions_or_on_two_servers_has_two_lists() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "15550001111@c.us";
    let upsert_in = |server: u64, session: &str, pk: i64| {
        let chat = chat_key_in(server, session, a);
        let mut message = stored_message(server, a, pk);
        message.message.session = chat.session;
        CoreEvent::MessagesUpsert {
            messages: vec![message],
        }
    };
    harness.core(upsert_in(1, "default", 1)).await;
    harness.core(upsert_in(1, "work", 2)).await;
    harness.core(upsert_in(2, "default", 3)).await;
    harness.core(upsert_in(1, "default", 4)).await;
    sleep(HOUR).await;
    let dto = |server: u64, session: &str, pks: &[i64]| UiEvent::MessagesChanged {
        chat: chat_ref_in(server, session, a),
        pks: pks.to_vec(),
    };
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                dto(1, "default", &[1, 4]),
                dto(1, "work", &[2]),
                dto(2, "default", &[3]),
            ]
        )]
    );
}

/// Review L3: a chat's row changing, going or coming back in the same batch
/// neither drops nor moves its messages' `MessagesChanged`, which keeps the
/// place where they first changed, as the module's docs say.
#[tokio::test(start_paused = true)]
async fn a_chats_change_or_removal_leaves_its_messages_list_in_place() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let a = "15550001111@c.us";
    harness.core(messages_upsert(1, a, &[7])).await;
    harness.core(chat_upsert(1, a, 4, 100)).await;
    harness.core(chat_removed(1, a, None)).await;
    harness.core(messages_upsert(1, a, &[8])).await;
    harness.core(chat_upsert(1, a, 4, 101)).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                messages_dto(1, a, &[7, 8]),
                removed_dto(1, a, None),
                changed_dto(1, a, 4, 101),
            ]
        )]
    );
}

/// Spec M3-22, D7: each session's people with new avatars are one event in
/// a batch, with each id once, in the order they first came; another
/// session's are another event. A removed server's are dropped.
#[tokio::test(start_paused = true)]
async fn contact_avatars_of_a_session_are_one_event() {
    let harness = Harness::new();
    let (_dart, mut batches) = harness.listen();
    let avatars = |server: u64, name: &str, ids: &[&str]| CoreEvent::ContactAvatars {
        session: session_key(server, name),
        ids: ids.iter().map(|id| id.parse().expect("an id")).collect(),
    };
    let dto = |server: u64, name: &str, ids: &[&str]| UiEvent::ContactAvatars {
        session: session_ref(server, name),
        ids: ids.iter().map(|id| (*id).to_owned()).collect(),
    };
    let (one, two, three) = ("1@lid", "15550002222@c.us", "3@lid");
    harness.core(avatars(1, "default", &[one])).await;
    harness.core(avatars(1, "other", &[three])).await;
    harness.core(avatars(1, "default", &[two, one])).await;
    harness.core(avatars(2, "default", &[one])).await;
    sleep(HOUR).await;
    assert_eq!(
        so_far(&mut batches),
        [(
            16,
            vec![
                dto(1, "default", &[one, two]),
                dto(1, "other", &[three]),
                dto(2, "default", &[one]),
            ]
        )]
    );

    harness.core(avatars(2, "default", &[three])).await;
    harness
        .events
        .server_removed(server_id(2).to_string())
        .await;
    harness.core(avatars(2, "default", &[one])).await;
    sleep(HOUR).await;
    assert_eq!(so_far(&mut batches), []);
}
