//! The whole task on a paused clock, over in-memory pipes from a scripted
//! dialer: exact backoff, heartbeat and gap times, dedupe across
//! reconnects, backpressure, and the handle's controls.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::json;
use tokio::io::DuplexStream;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, timeout};
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use waha_types::ServerId;

use super::{Settings, start};
use crate::client::WsHandle;
use crate::config::{Backoff, Heartbeat};
use crate::event::Event;
use crate::output::{DisconnectReason, WsOutput, WsSignal};
use crate::tap::FrameTap;
use crate::testing::{FakeDial, FixedJitter, Logs, Peer, Script, TokioWallClock};

const fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

/// The wall clock reads this at the start of each test.
const BASE_MS: i64 = 1_767_225_600_000;

/// The longest any test waits, in paused (virtual) time.
const VIRTUAL_WAIT: Duration = Duration::from_secs(3_600);

struct Harness {
    server: ServerId,
    handle: Option<WsHandle>,
    outputs: mpsc::Receiver<WsOutput>,
    server_ends: mpsc::UnboundedReceiver<WebSocketStream<DuplexStream>>,
    dials: Arc<Mutex<Vec<Instant>>>,
    start: Instant,
}

impl Harness {
    fn new(script: Vec<Script>) -> Self {
        Self::with(script, Backoff::default(), Heartbeat::default(), 16)
    }

    fn with(script: Vec<Script>, backoff: Backoff, heartbeat: Heartbeat, capacity: usize) -> Self {
        let server = ServerId::new();
        let (dial, server_ends, dials) = FakeDial::new(script);
        let settings = Settings {
            server,
            backoff,
            heartbeat,
            connect_timeout: secs(20),
            capacity,
        };
        let (handle, outputs) = start(
            &tokio::runtime::Handle::current(),
            settings,
            dial,
            TokioWallClock::new(BASE_MS),
            FixedJitter(0.0),
            FrameTap::default(),
        );
        Self {
            server,
            handle: Some(handle),
            outputs,
            server_ends,
            dials,
            start: Instant::now(),
        }
    }

    fn handle(&self) -> &WsHandle {
        self.handle.as_ref().expect("the handle")
    }

    /// Seconds since the test started, on the paused clock.
    fn at(&self) -> Duration {
        self.start.elapsed()
    }

    /// The next output, and when it arrived.
    async fn next(&mut self) -> (Duration, WsOutput) {
        let output = timeout(VIRTUAL_WAIT, self.outputs.recv())
            .await
            .expect("an output in time")
            .expect("the channel is open");
        (self.at(), output)
    }

    async fn next_signal(&mut self) -> (Duration, WsSignal) {
        match self.next().await {
            (at, WsOutput::Signal(signal)) => (at, signal),
            (_, WsOutput::Event(envelope)) => {
                panic!("expected a signal, got event {}", envelope.id)
            }
        }
    }

    /// The next output must be an event; returns its envelope id.
    async fn next_event_id(&mut self) -> String {
        match self.next().await {
            (_, WsOutput::Event(envelope)) => envelope.id,
            (_, WsOutput::Signal(signal)) => panic!("expected an event, got {signal:?}"),
        }
    }

    /// The server end of the next accepted dial.
    async fn peer(&mut self, read: bool) -> Peer {
        let ws = timeout(VIRTUAL_WAIT, self.server_ends.recv())
            .await
            .expect("a dial in time")
            .expect("the dialer is alive");
        Peer::spawn(ws, read)
    }

    fn dial_times(&self) -> Vec<Duration> {
        self.dials
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|at| at.duration_since(self.start))
            .collect()
    }

    fn connected(&self) -> WsSignal {
        WsSignal::Connected {
            server: self.server,
        }
    }

    fn disconnected(&self, reason: DisconnectReason) -> WsSignal {
        WsSignal::Disconnected {
            server: self.server,
            reason,
        }
    }

    fn reconnected(&self, gap_since: i64) -> WsSignal {
        WsSignal::Reconnected {
            server: self.server,
            gap_since,
        }
    }
}

/// A `chat.archive` envelope with this id.
fn event(id: &str) -> String {
    json!({
        "id": id,
        "timestamp": 1_767_225_647_000_i64,
        "event": "chat.archive",
        "session": "default",
        "payload": { "id": "123@c.us", "timestamp": 1_767_225_647, "archived": true }
    })
    .to_string()
}

fn network() -> DisconnectReason {
    DisconnectReason::Network {
        message: "refused".to_owned(),
    }
}

/// Whether the reason is a network error, whatever its text.
fn is_network(signal: &WsSignal) -> bool {
    matches!(
        signal,
        WsSignal::Disconnected {
            reason: DisconnectReason::Network { .. },
            ..
        }
    )
}

#[tokio::test(start_paused = true)]
async fn first_open_emits_connected_with_the_server_and_events_follow() {
    let mut h = Harness::new(vec![Script::Accept]);
    let peer = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(0), h.connected()));
    peer.send_text(event("evt_a"));
    let (_, output) = h.next().await;
    let WsOutput::Event(envelope) = output else {
        panic!("expected the event");
    };
    assert_eq!(envelope.id, "evt_a");
    assert!(matches!(envelope.payload, Event::ChatArchive(_)));
}

#[tokio::test(start_paused = true)]
async fn a_401_is_reported_and_retried_after_the_first_delay() {
    let mut h = Harness::new(vec![
        Script::Fail(DisconnectReason::Unauthorized),
        Script::Fail(DisconnectReason::Forbidden),
        Script::Accept,
    ]);
    assert_eq!(
        h.next_signal().await,
        (secs(0), h.disconnected(DisconnectReason::Unauthorized))
    );
    assert_eq!(
        h.next_signal().await,
        (secs(1), h.disconnected(DisconnectReason::Forbidden))
    );
    let _peer = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(3), h.connected()));
}

/// R5 through the real task: 1, 2, 4, 8, 16, 30, 30 s between attempts,
/// and back to 1 s once a connection stayed open for 30 s.
#[tokio::test(start_paused = true)]
async fn backoff_delays_double_to_30_s_and_start_over_after_30_s_open() {
    let mut script: Vec<Script> = (0..7).map(|_| Script::Fail(network())).collect();
    script.push(Script::Accept);
    script.extend([
        Script::Fail(network()),
        Script::Fail(network()),
        Script::Accept,
    ]);
    let mut h = Harness::new(script);
    for _ in 0..7 {
        assert!(is_network(&h.next_signal().await.1));
    }
    let peer = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(91), h.connected()));
    sleep(secs(30)).await;
    drop(peer);
    let (at, dropped) = h.next_signal().await;
    assert_eq!(at, secs(121));
    assert!(is_network(&dropped), "{dropped:?}");
    assert!(is_network(&h.next_signal().await.1));
    assert!(is_network(&h.next_signal().await.1));
    let _peer = h.peer(true).await;
    let (at, reconnected) = h.next_signal().await;
    assert_eq!(at, secs(128));
    assert!(matches!(reconnected, WsSignal::Reconnected { .. }));
    let times: Vec<u64> = h.dial_times().iter().map(Duration::as_secs).collect();
    assert_eq!(times, [0, 1, 3, 7, 15, 31, 61, 91, 122, 124, 128]);
}

/// R10 per server: the same envelope id from two connections is
/// delivered once.
#[tokio::test(start_paused = true)]
async fn dedupe_spans_reconnects() {
    let mut h = Harness::new(vec![Script::Accept, Script::Accept]);
    let first = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    first.send_text(event("evt_a"));
    assert_eq!(h.next_event_id().await, "evt_a");
    drop(first);
    assert!(is_network(&h.next_signal().await.1));
    let second = h.peer(true).await;
    assert!(matches!(
        h.next_signal().await.1,
        WsSignal::Reconnected { .. }
    ));
    second.send_text(event("evt_a"));
    second.send_text(event("evt_b"));
    assert_eq!(h.next_event_id().await, "evt_b");
}

/// AC3: the same id twice on one socket yields one event; the marker
/// proves the second copy was read.
#[tokio::test(start_paused = true)]
async fn the_same_envelope_id_twice_yields_one_event() {
    let mut h = Harness::new(vec![Script::Accept]);
    let peer = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    for id in ["evt_a", "evt_a", "evt_marker"] {
        peer.send_text(event(id));
    }
    assert_eq!(h.next_event_id().await, "evt_a");
    assert_eq!(h.next_event_id().await, "evt_marker");
}

#[tokio::test(start_paused = true)]
async fn reconnect_now_during_a_30_s_wait_redials_at_once() {
    let backoff = Backoff {
        initial: secs(30),
        max: secs(30),
        reset_after: secs(30),
    };
    let mut h = Harness::with(
        vec![Script::Fail(network()), Script::Accept],
        backoff,
        Heartbeat::default(),
        16,
    );
    assert!(is_network(&h.next_signal().await.1));
    sleep(secs(5)).await;
    h.handle().reconnect_now();
    let _peer = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(5), h.connected()));
    let times: Vec<u64> = h.dial_times().iter().map(Duration::as_secs).collect();
    assert_eq!(times, [0, 5]);
}

/// AC3: an open socket closes with `ReconnectRequested`, and the next one
/// opens at the same instant, with no backoff wait.
#[tokio::test(start_paused = true)]
async fn reconnect_now_while_connected_emits_disconnected_and_reconnected_at_once() {
    let mut h = Harness::new(vec![Script::Accept, Script::Accept]);
    let mut first = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    sleep(secs(5)).await;
    h.handle().reconnect_now();
    assert_eq!(
        h.next_signal().await,
        (
            secs(5),
            h.disconnected(DisconnectReason::ReconnectRequested)
        )
    );
    let _second = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(5), h.reconnected(BASE_MS)));
    let close = timeout(VIRTUAL_WAIT, async {
        loop {
            match first.received.recv().await {
                Some((_, Message::Close(frame))) => return frame,
                Some(_) => {}
                None => panic!("the socket ended without a close frame"),
            }
        }
    })
    .await
    .expect("a close frame in time");
    assert_eq!(close.map(|frame| frame.code), Some(CloseCode::Normal));
}

/// R11: with the channel full, an event already read waits for room and is
/// delivered before the reconnect it was racing.
#[tokio::test(start_paused = true)]
async fn reconnect_now_while_the_channel_is_full_delivers_the_waiting_event_first() {
    let mut h = Harness::with(
        vec![Script::Accept, Script::Accept],
        Backoff::default(),
        Heartbeat::default(),
        1,
    );
    let peer = h.peer(true).await;
    peer.send_text(event("evt_waiting"));
    // Connected fills the only slot; the event is read and waits for room.
    sleep(secs(1)).await;
    h.handle().reconnect_now();
    assert_eq!(h.next_signal().await.1, h.connected());
    assert_eq!(h.next_event_id().await, "evt_waiting");
    assert_eq!(
        h.next_signal().await.1,
        h.disconnected(DisconnectReason::ReconnectRequested)
    );
    let _second = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.reconnected(BASE_MS));
}

/// R11: more events than the channel holds all arrive, in order.
#[tokio::test(start_paused = true)]
async fn a_full_channel_makes_the_reader_wait_without_dropping() {
    let capacity = 4;
    let mut h = Harness::with(
        vec![Script::Accept],
        Backoff::default(),
        Heartbeat::default(),
        capacity,
    );
    let peer = h.peer(true).await;
    let ids: Vec<String> = (0..capacity + 50).map(|n| format!("evt_{n:03}")).collect();
    for id in &ids {
        peer.send_text(event(id));
    }
    sleep(secs(5)).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    for id in &ids {
        assert_eq!(&h.next_event_id().await, id);
    }
}

/// R4 / AC5 on a paused clock: no pong for 20 s drops the socket at exactly
/// 20 s, and the next one opens after the 1 s backoff.
#[tokio::test(start_paused = true)]
async fn no_frame_or_pong_for_20_s_ends_with_ping_timeout_and_reconnects_at_21_s() {
    let mut h = Harness::new(vec![Script::Accept, Script::Accept]);
    let _silent = h.peer(false).await;
    assert_eq!(h.next_signal().await, (secs(0), h.connected()));
    assert_eq!(
        h.next_signal().await,
        (secs(20), h.disconnected(DisconnectReason::PingTimeout))
    );
    let _second = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(21), h.reconnected(BASE_MS)));
}

#[tokio::test(start_paused = true)]
async fn pings_every_ten_seconds() {
    let mut h = Harness::new(vec![Script::Accept]);
    let mut peer = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    sleep(secs(35)).await;
    let mut pings = Vec::new();
    while let Ok((at, message)) = peer.received.try_recv() {
        if matches!(message, Message::Ping(_)) {
            pings.push(at.duration_since(h.start));
        }
    }
    assert_eq!(pings, [secs(10), secs(20), secs(30)]);
    assert!(
        h.outputs.try_recv().is_err(),
        "no drop while pongs come back"
    );
}

/// Any frame resets the idle deadline: an event at 15 s and a server ping
/// at 30 s move the timeout to 50 s.
#[tokio::test(start_paused = true)]
async fn any_frame_resets_the_idle_deadline() {
    let mut h = Harness::new(vec![Script::Accept]);
    let peer = h.peer(false).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    sleep(secs(15)).await;
    peer.send_text(event("evt_a"));
    assert_eq!(h.next_event_id().await, "evt_a");
    sleep(secs(15)).await;
    peer.send(Message::Ping(Vec::new().into()));
    assert_eq!(
        h.next_signal().await,
        (secs(50), h.disconnected(DisconnectReason::PingTimeout))
    );
}

/// R4 with R11: time spent waiting for a slow consumer never counts toward
/// the idle timeout.
#[tokio::test(start_paused = true)]
async fn a_slow_consumer_does_not_trip_the_idle_timeout() {
    let mut h = Harness::with(
        vec![Script::Accept],
        Backoff::default(),
        Heartbeat::default(),
        1,
    );
    let peer = h.peer(false).await;
    for id in ["evt_1", "evt_2", "evt_3"] {
        peer.send_text(event(id));
    }
    sleep(secs(60)).await;
    assert_eq!(h.next_signal().await, (secs(60), h.connected()));
    for id in ["evt_1", "evt_2", "evt_3"] {
        assert_eq!(h.next_event_id().await, id);
    }
    assert_eq!(
        h.next_signal().await,
        (secs(80), h.disconnected(DisconnectReason::PingTimeout))
    );
}

/// R6: `gap_since` is the time of the last frame before the drop. A pong
/// is a frame: the event at 5 s is followed by the pong to the client's
/// ping at 10 s, so the gap starts at 10 s.
#[tokio::test(start_paused = true)]
async fn gap_since_is_the_time_of_the_last_frame_before_the_drop() {
    let mut h = Harness::new(vec![Script::Accept, Script::Accept]);
    let mut first = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    sleep(secs(5)).await;
    first.send_text(event("evt_a"));
    assert_eq!(h.next_event_id().await, "evt_a");
    sleep(secs(10)).await;
    // The client pinged at 10 s and the peer answered: a pong came after the event.
    let got_ping = std::iter::from_fn(|| first.received.try_recv().ok())
        .any(|(_, message)| matches!(message, Message::Ping(_)));
    assert!(got_ping);
    drop(first);
    assert!(is_network(&h.next_signal().await.1));
    let _second = h.peer(true).await;
    assert_eq!(
        h.next_signal().await,
        (secs(16), h.reconnected(BASE_MS + 10_000))
    );
}

/// R6: every frame from the server moves `gap_since`, not only a delivered
/// event. A server ping, a binary frame, a duplicate and a frame that isn't
/// an envelope all arrive after the event at 3 s, at 7 s.
#[tokio::test(start_paused = true)]
async fn gap_since_is_the_time_of_the_last_frame_of_any_kind() {
    let kinds = [
        ("a server ping", Message::Ping(Vec::new().into())),
        ("a binary frame", Message::Binary(b"bytes".to_vec().into())),
        ("a duplicate", Message::text(event("evt_a"))),
        ("not an envelope", Message::text("not json")),
    ];
    for (kind, frame) in kinds {
        let mut h = Harness::new(vec![Script::Accept, Script::Accept]);
        let first = h.peer(true).await;
        assert_eq!(h.next_signal().await.1, h.connected(), "{kind}");
        sleep(secs(3)).await;
        first.send_text(event("evt_a"));
        assert_eq!(h.next_event_id().await, "evt_a", "{kind}");
        sleep(secs(4)).await;
        first.send(frame);
        // Drop before the client's first ping at 10 s, so no pong follows.
        sleep(secs(2)).await;
        drop(first);
        assert!(is_network(&h.next_signal().await.1), "{kind}");
        let _second = h.peer(true).await;
        assert_eq!(
            h.next_signal().await.1,
            h.reconnected(BASE_MS + 7_000),
            "{kind}"
        );
    }
}

/// R6: each open starts the gap over. A connection that got no frame at all
/// reports its own open, not an older time the previous `Reconnected`
/// already covered: a quiet server never keeps a stale gap.
#[tokio::test(start_paused = true)]
async fn a_quiet_connection_reports_its_own_open_as_gap_since() {
    let mut h = Harness::new(vec![Script::Accept, Script::Accept, Script::Accept]);
    let first = h.peer(false).await;
    assert_eq!(h.next_signal().await, (secs(0), h.connected()));
    sleep(secs(5)).await;
    drop(first);
    assert!(is_network(&h.next_signal().await.1));
    let second = h.peer(false).await;
    assert_eq!(h.next_signal().await, (secs(6), h.reconnected(BASE_MS)));
    // Quiet again, and dropped before the first ping at 16 s.
    sleep(secs(3)).await;
    drop(second);
    assert!(is_network(&h.next_signal().await.1));
    let _third = h.peer(false).await;
    assert_eq!(h.next_signal().await.1, h.reconnected(BASE_MS + 6_000));
}

/// With no frame since the first open, `gap_since` is that open.
#[tokio::test(start_paused = true)]
async fn gap_since_with_no_frame_is_the_open() {
    let mut h = Harness::new(vec![
        Script::Fail(network()),
        Script::Accept,
        Script::Accept,
    ]);
    assert!(is_network(&h.next_signal().await.1));
    let first = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(1), h.connected()));
    sleep(secs(4)).await;
    drop(first);
    assert!(is_network(&h.next_signal().await.1));
    let _second = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.reconnected(BASE_MS + 1_000));
}

#[tokio::test(start_paused = true)]
async fn a_close_frame_is_reported_as_closed_with_its_code_and_a_scrubbed_reason() {
    let mut h = Harness::new(vec![Script::Accept]);
    let peer = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    peer.send(Message::Close(Some(CloseFrame {
        code: CloseCode::Library(4000),
        reason: "bye x-api-key=SECRET".into(),
    })));
    assert_eq!(
        h.next_signal().await.1,
        h.disconnected(DisconnectReason::Closed {
            code: 4000,
            reason: "bye x-api-key=***".to_owned(),
        })
    );
}

/// R7, R9: frames that aren't envelopes are dropped, logged without their
/// content, and the socket stays up.
#[tokio::test(start_paused = true)]
async fn frames_that_are_not_envelopes_are_dropped_and_logged_without_content() {
    let (logs, _guard) = Logs::capture();
    let mut h = Harness::new(vec![Script::Accept]);
    let peer = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    peer.send_text("SECRET not json");
    peer.send(Message::Binary(b"SECRET binary".to_vec().into()));
    peer.send_text(json!({ "id": 7, "body": "SECRET body" }).to_string());
    peer.send_text(event("evt_ok"));
    assert_eq!(h.next_event_id().await, "evt_ok");
    let logs = logs.text();
    assert!(logs.contains("not JSON"), "{logs}");
    assert!(logs.contains("not an event envelope"), "{logs}");
    assert!(logs.contains("binary"), "{logs}");
    assert!(!logs.contains("SECRET"), "{logs}");
}

#[tokio::test(start_paused = true)]
async fn shutdown_while_connected_sends_a_normal_close_and_ends_the_channel() {
    let mut h = Harness::new(vec![Script::Accept]);
    let mut peer = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    let handle = h.handle.take().expect("the handle");
    handle.shutdown().await;
    assert_eq!(h.outputs.recv().await, None, "the channel ends");
    let close = timeout(VIRTUAL_WAIT, async {
        loop {
            match peer.received.recv().await {
                Some((_, Message::Close(frame))) => return frame,
                Some(_) => {}
                None => panic!("no close frame"),
            }
        }
    })
    .await
    .expect("a close frame in time");
    assert_eq!(close.map(|frame| frame.code), Some(CloseCode::Normal));
}

/// R11: a stalled handshake doesn't hold up shutdown.
#[tokio::test(start_paused = true)]
async fn shutdown_during_a_stalled_dial_returns_at_once() {
    let mut h = Harness::new(vec![Script::Hang]);
    sleep(secs(3)).await;
    let handle = h.handle.take().expect("the handle");
    let before = Instant::now();
    handle.shutdown().await;
    assert_eq!(before.elapsed(), Duration::ZERO);
    assert_eq!(h.outputs.recv().await, None);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_dial_times_out_as_a_network_error() {
    let mut h = Harness::new(vec![Script::Hang, Script::Accept]);
    let (at, signal) = h.next_signal().await;
    assert_eq!(at, secs(20));
    assert!(is_network(&signal), "{signal:?}");
    let _peer = h.peer(true).await;
    assert_eq!(h.next_signal().await, (secs(21), h.connected()));
}

#[tokio::test(start_paused = true)]
async fn dropping_the_handle_or_the_receiver_stops_the_task() {
    let mut h = Harness::new(vec![Script::Accept]);
    let _peer = h.peer(true).await;
    assert_eq!(h.next_signal().await.1, h.connected());
    drop(h.handle.take());
    assert_eq!(
        timeout(VIRTUAL_WAIT, h.outputs.recv())
            .await
            .expect("in time"),
        None
    );

    let mut h = Harness::new(vec![Script::Accept]);
    let _peer = h.peer(true).await;
    let Harness {
        handle, outputs, ..
    } = h;
    drop(outputs);
    let handle = handle.expect("the handle");
    timeout(VIRTUAL_WAIT, async {
        while !handle.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the task ends");
}
