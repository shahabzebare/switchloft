//! `WsClient` against `waha-mock` over real sockets (spec M1-09: AC1, AC3,
//! AC4, AC5). Timing here uses lower bounds and generous upper bounds only;
//! exact times are checked on a paused clock in the crate's unit tests.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Map, Value, json};
use tokio::sync::mpsc::Receiver;
use tokio::time::{Instant, timeout};
use waha_mock::builders::{
    self, Ack, Edit, GroupInfo, Participant, ParticipantsChange, PollVote, Reaction, Revoke, Role,
};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, ME, MEMBER, SESSION, STOPPED_SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer};
use waha_types::ServerId;
use waha_ws::{
    ApiKey, Backoff, DEFAULT_EVENTS, DisconnectReason, Event, Heartbeat, Scope, WsClient, WsConfig,
    WsHandle, WsOutput, WsSignal,
};

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

async fn mock_with(config: MockConfig) -> MockHandle {
    MockServer::start(config).await.expect("the mock starts")
}

async fn mock() -> MockHandle {
    mock_with(MockConfig::default()).await
}

/// A config for `base_url` with a short backoff, so reconnects are quick.
fn config_for(base_url: &str, key: &str, scope: Scope) -> WsConfig {
    let mut config = WsConfig::new(ServerId::new(), base_url, ApiKey::new(key), scope);
    config.backoff = Backoff {
        initial: Duration::from_millis(50),
        max: Duration::from_millis(200),
        reset_after: Duration::from_secs(30),
    };
    config
}

fn config(mock: &MockHandle) -> WsConfig {
    config_for(mock.base_url(), DEFAULT_API_KEY, Scope::AllSessions)
}

async fn next(outputs: &mut Receiver<WsOutput>) -> WsOutput {
    timeout(WAIT, outputs.recv())
        .await
        .expect("an output in time")
        .expect("the channel is open")
}

async fn next_signal(outputs: &mut Receiver<WsOutput>) -> WsSignal {
    match next(outputs).await {
        WsOutput::Signal(signal) => signal,
        WsOutput::Event(envelope) => panic!("expected a signal, got event {}", envelope.event),
    }
}

async fn next_event(outputs: &mut Receiver<WsOutput>) -> Event {
    match next(outputs).await {
        WsOutput::Event(envelope) => envelope.payload,
        WsOutput::Signal(signal) => panic!("expected an event, got {signal:?}"),
    }
}

/// Spawns a client and waits for `Connected` with its server id.
async fn connected(config: WsConfig) -> (WsHandle, Receiver<WsOutput>) {
    let server = config.server;
    let (handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    assert_eq!(
        next_signal(&mut outputs).await,
        WsSignal::Connected { server }
    );
    (handle, outputs)
}

fn status_payload(session: &str) -> Value {
    json!({ "name": session, "status": "WORKING", "statuses": [], "data": null })
}

/// The `/ws` requests the mock logged.
fn ws_requests(mock: &MockHandle) -> Vec<waha_mock::RequestRecord> {
    mock.requests()
        .into_iter()
        .filter(|record| record.path == "/ws")
        .collect()
}

/// AC1: one socket with the key, `session=*` and exactly the 22 events.
#[tokio::test]
async fn the_client_sends_exactly_the_22_events_and_session_star() {
    let mock = mock().await;
    let (_handle, _outputs) = connected(config(&mock)).await;
    let requests = ws_requests(&mock);
    assert_eq!(requests.len(), 1, "{requests:?}");
    let query = &requests[0].query;
    assert_eq!(query[0], ("x-api-key".to_owned(), "***".to_owned()));
    assert_eq!(query[1], ("session".to_owned(), "*".to_owned()));
    let events: Vec<&str> = query[2..]
        .iter()
        .map(|(name, value)| {
            assert_eq!(name, "events");
            value.as_str()
        })
        .collect();
    assert_eq!(events, DEFAULT_EVENTS.to_vec());
    assert_eq!(requests[0].status, Some(101));
}

/// AC1: a scoped key asks for its session only, and gets only its events.
#[tokio::test]
async fn a_session_scoped_client_gets_only_sales_events() {
    let mock = mock().await;
    let scoped = config_for(
        mock.base_url(),
        DEFAULT_API_KEY,
        Scope::Session(STOPPED_SESSION.to_owned()),
    );
    let (_handle, mut outputs) = connected(scoped).await;
    assert_eq!(
        ws_requests(&mock)[0].query[1],
        ("session".to_owned(), "sales".to_owned())
    );
    mock.emit(SESSION, "session.status", status_payload(SESSION))
        .expect("emit");
    let sales_id = mock
        .emit(
            STOPPED_SESSION,
            "session.status",
            status_payload(STOPPED_SESSION),
        )
        .expect("emit");
    match next(&mut outputs).await {
        WsOutput::Event(envelope) => {
            assert_eq!(
                (envelope.id, envelope.session),
                (sales_id, STOPPED_SESSION.to_owned())
            );
        }
        other => panic!("expected the sales event, got {other:?}"),
    }
}

/// R7, R8 over a real socket: the mock's payload builders arrive typed.
#[tokio::test]
async fn typed_events_from_the_mock_builders_arrive_decoded() {
    let mock = mock().await;
    let (_handle, mut outputs) = connected(config(&mock)).await;
    let engine = mock.engine();
    let message_id = format!("true_{ENGLISH_CHAT}_AAAAAAAAAAAAAAAAAA10");
    let group_message = format!("true_{GROUP_CHAT}_AAAAAAAAAAAAAAAAAA11");
    let member = Participant {
        id: MEMBER.to_owned(),
        pn: None,
        role: Role::Participant,
    };
    let group = GroupInfo {
        id: GROUP_CHAT.to_owned(),
        subject: "Team".to_owned(),
        description: "Our group".to_owned(),
        invite: None,
        members_can_add_new_member: true,
        members_can_send_messages: true,
        new_members_approval_required: false,
        participants: vec![member.clone()],
    };
    let vote = PollVote {
        chat: ENGLISH_CHAT.to_owned(),
        me: ME.to_owned(),
        poll_id: format!("true_{ENGLISH_CHAT}_POLL0001"),
        vote_id: format!("false_{ENGLISH_CHAT}_VOTE0001"),
        from_me: false,
        participant: None,
        selected_options: vec!["Yes".to_owned()],
        timestamp: 1_767_225_700,
    };
    let mut changes = Map::new();
    changes.insert("subject".to_owned(), json!("New name"));
    let sent = [
        (
            "message.ack",
            builders::message_ack(engine, &message_id, ENGLISH_CHAT, ME, Ack::Read),
        ),
        (
            "message.ack.group",
            builders::message_ack_group(engine, &group_message, GROUP_CHAT, ME, MEMBER, Ack::Read),
        ),
        (
            "message.reaction",
            builders::message_reaction(
                engine,
                &Reaction {
                    id: format!("false_{ENGLISH_CHAT}_REACT0001"),
                    from: ENGLISH_CHAT.to_owned(),
                    from_me: false,
                    participant: None,
                    to: ME.to_owned(),
                    timestamp: 1_767_225_645.853,
                    text: "👍".to_owned(),
                    message_id: message_id.clone(),
                },
            ),
        ),
        (
            "message.edited",
            builders::message_edited(
                engine,
                &Edit {
                    chat: ENGLISH_CHAT.to_owned(),
                    me: ME.to_owned(),
                    from_me: false,
                    participant: None,
                    edited_message_id: "ORIGINAL0001".to_owned(),
                    action_id: "EDITACTION01".to_owned(),
                    body: "fixed".to_owned(),
                    timestamp: 1_767_225_650,
                },
            ),
        ),
        (
            "message.revoked",
            builders::message_revoked(
                engine,
                &Revoke {
                    chat: ENGLISH_CHAT.to_owned(),
                    me: ME.to_owned(),
                    from_me: false,
                    participant: None,
                    revoked_message_id: "ORIGINAL0002".to_owned(),
                    action_id: "REVOKEACTION".to_owned(),
                    timestamp: 1_767_225_660,
                },
            ),
        ),
        (
            "group.v2.join",
            builders::group_v2_join(engine, &group, 1_767_225_670),
        ),
        (
            "group.v2.leave",
            builders::group_v2_leave(engine, GROUP_CHAT, 1_767_225_671),
        ),
        (
            "group.v2.update",
            builders::group_v2_update(engine, GROUP_CHAT, &changes, 1_767_225_672),
        ),
        (
            "group.v2.participants",
            builders::group_v2_participants(
                engine,
                GROUP_CHAT,
                ParticipantsChange::Promote,
                &[member],
                1_767_225_673,
            ),
        ),
        ("poll.vote", builders::poll_vote(engine, &vote)),
        (
            "poll.vote.failed",
            builders::poll_vote_failed(engine, &vote).expect("GOWS emits poll.vote.failed"),
        ),
        ("session.status", status_payload(SESSION)),
    ];
    for (event, payload) in &sent {
        mock.emit(SESSION, event, payload.clone()).expect("emit");
    }
    for (name, _) in &sent {
        let event = next_event(&mut outputs).await;
        assert!(!matches!(event, Event::Unknown { .. }), "{name}: {event:?}");
        assert_eq!(event.name(), *name);
        match event {
            Event::MessageEdited(edited) => {
                assert_eq!(edited.edited_message_id.as_deref(), Some("ORIGINAL0001"));
            }
            Event::MessageRevoked(revoked) => {
                assert_eq!(revoked.revoked_message_id.as_deref(), Some("ORIGINAL0002"));
            }
            Event::MessageReaction(reaction) => {
                assert_eq!(reaction.timestamp_ms, Some(1_767_225_645_853));
            }
            _ => {}
        }
    }
}

/// AC4: the mock drops the socket; the client reports it, reconnects with
/// `gap_since` at the last event, and later events arrive.
#[tokio::test]
async fn mock_drop_emits_disconnected_then_reconnected_with_gap_since_and_later_events_arrive() {
    let mock = mock().await;
    let config = config(&mock);
    let server = config.server;
    let (_handle, mut outputs) = connected(config).await;
    let before = now_ms();
    let first = mock
        .emit(SESSION, "session.status", status_payload(SESSION))
        .expect("emit");
    match next(&mut outputs).await {
        WsOutput::Event(envelope) => assert_eq!(envelope.id, first),
        other => panic!("expected the first event, got {other:?}"),
    }
    let after = now_ms();
    mock.drop_sockets();
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected { server: s, .. } if s == server
    ));
    match next_signal(&mut outputs).await {
        WsSignal::Reconnected {
            server: s,
            gap_since,
        } => {
            assert_eq!(s, server);
            assert!(
                before <= gap_since && gap_since <= after,
                "{before} <= {gap_since} <= {after}"
            );
        }
        other => panic!("expected Reconnected, got {other:?}"),
    }
    let later = mock
        .emit(SESSION, "session.status", status_payload(SESSION))
        .expect("emit");
    match next(&mut outputs).await {
        WsOutput::Event(envelope) => assert_eq!(envelope.id, later),
        other => panic!("expected the later event, got {other:?}"),
    }
    assert_eq!(ws_requests(&mock).len(), 2);
}

fn now_ms() -> i64 {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after 1970");
    i64::try_from(since.as_millis()).expect("in range")
}

/// AC3: `reconnect_now()` gives a `Disconnected` and `Reconnected` pair.
#[tokio::test]
async fn reconnect_now_emits_a_disconnected_and_reconnected_pair() {
    let mock = mock().await;
    let config = config(&mock);
    let server = config.server;
    let (handle, mut outputs) = connected(config).await;
    handle.reconnect_now();
    assert_eq!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected {
            server,
            reason: DisconnectReason::ReconnectRequested
        }
    );
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Reconnected { server: s, .. } if s == server
    ));
    assert_eq!(ws_requests(&mock).len(), 2);
}

/// AC3: `shutdown()` ends the task, and the channel ends with it.
#[tokio::test]
async fn shutdown_ends_the_task_and_closes_the_channel() {
    let mock = mock().await;
    let (handle, mut outputs) = connected(config(&mock)).await;
    timeout(WAIT, handle.shutdown())
        .await
        .expect("shutdown finishes in time");
    assert_eq!(timeout(WAIT, outputs.recv()).await.expect("in time"), None);
}

#[tokio::test]
async fn dropping_the_handle_stops_the_task() {
    let mock = mock().await;
    let (handle, mut outputs) = connected(config(&mock)).await;
    drop(handle);
    assert_eq!(timeout(WAIT, outputs.recv()).await.expect("in time"), None);
}

#[tokio::test]
async fn handshake_401_is_reported_as_unauthorized() {
    let mock = mock().await;
    let config = config_for(mock.base_url(), "wrong-key", Scope::AllSessions);
    let server = config.server;
    let (_handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    assert_eq!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected {
            server,
            reason: DisconnectReason::Unauthorized
        }
    );
}

#[tokio::test]
async fn handshake_403_is_reported_as_forbidden_then_connected() {
    let mock = mock().await;
    mock.fault("/ws", Fault::status(403)).expect("fault");
    let config = config(&mock);
    let server = config.server;
    let (_handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    assert_eq!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected {
            server,
            reason: DisconnectReason::Forbidden
        }
    );
    assert_eq!(
        next_signal(&mut outputs).await,
        WsSignal::Connected { server }
    );
}

#[tokio::test]
async fn a_refused_connection_is_reported_as_network() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("an address");
    drop(listener);
    let config = config_for(
        &format!("http://{addr}"),
        DEFAULT_API_KEY,
        Scope::AllSessions,
    );
    let (_handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    let signal = next_signal(&mut outputs).await;
    assert!(
        matches!(
            signal,
            WsSignal::Disconnected {
                reason: DisconnectReason::Network { .. },
                ..
            }
        ),
        "{signal:?}"
    );
}

/// AC5 with a short config: a mock that never answers pings is dropped after
/// the idle timeout, and the client reconnects.
#[tokio::test]
async fn a_mock_that_ignores_pings_is_dropped_and_reconnected() {
    let mock = mock().await;
    mock.set_ignore_pings(true);
    let mut config = config(&mock);
    let idle = Duration::from_secs(1);
    config.heartbeat = Heartbeat {
        ping_every: Duration::from_millis(300),
        idle_timeout: idle,
    };
    let server = config.server;
    let started = Instant::now();
    let (_handle, mut outputs) = connected(config).await;
    assert_eq!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected {
            server,
            reason: DisconnectReason::PingTimeout
        }
    );
    assert!(started.elapsed() >= idle, "{:?}", started.elapsed());
    mock.set_ignore_pings(false);
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Reconnected { server: s, .. } if s == server
    ));
}

/// R11: a handshake that never finishes doesn't hold up shutdown.
#[tokio::test]
async fn shutdown_returns_quickly_while_a_dial_is_stalled() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("an address");
    let config = config_for(
        &format!("http://{addr}"),
        DEFAULT_API_KEY,
        Scope::AllSessions,
    );
    let (handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    // The client is connected over TCP and waits for an HTTP answer that never comes.
    let (_held, _) = timeout(WAIT, listener.accept())
        .await
        .expect("the client connects in time")
        .expect("accept");
    let started = Instant::now();
    timeout(WAIT, handle.shutdown())
        .await
        .expect("shutdown finishes in time");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(timeout(WAIT, outputs.recv()).await.expect("in time"), None);
}

#[tokio::test]
async fn a_handshake_that_never_finishes_times_out_as_network() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("an address");
    let mut config = config_for(
        &format!("http://{addr}"),
        DEFAULT_API_KEY,
        Scope::AllSessions,
    );
    config.connect_timeout = Duration::from_millis(300);
    let (_handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    let (_held, _) = timeout(WAIT, listener.accept())
        .await
        .expect("the client connects in time")
        .expect("accept");
    match next_signal(&mut outputs).await {
        WsSignal::Disconnected {
            reason: DisconnectReason::Network { message },
            ..
        } => assert!(message.contains("timed out"), "{message}"),
        other => panic!("expected a network timeout, got {other:?}"),
    }
}

/// R1: `wss` uses the client's own rustls config with an explicit provider.
/// Against a plain-HTTP port the TLS handshake fails as a network error,
/// and no process-default provider was ever installed (tungstenite's own
/// fallback would install one).
#[tokio::test]
async fn wss_to_a_plain_http_port_fails_as_network_and_installs_no_default_provider() {
    let mock = mock().await;
    let base = mock.base_url().replacen("http://", "https://", 1);
    let (_handle, mut outputs) =
        WsClient::spawn(config_for(&base, DEFAULT_API_KEY, Scope::AllSessions)).expect("spawns");
    let signal = next_signal(&mut outputs).await;
    assert!(
        matches!(
            signal,
            WsSignal::Disconnected {
                reason: DisconnectReason::Network { .. },
                ..
            }
        ),
        "{signal:?}"
    );
    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
}

/// Every `log` record, from any crate (tungstenite logs through `log`).
static LOG_RECORDS: Mutex<String> = Mutex::new(String::new());

struct CaptureLog;

impl log::Log for CaptureLog {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        let line = format!(
            "{} {}: {}\n",
            record.level(),
            record.target(),
            record.args()
        );
        LOG_RECORDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push_str(&line);
    }

    fn flush(&self) {}
}

static CAPTURE_LOG: CaptureLog = CaptureLog;

/// A writer for the tracing capture.
#[derive(Clone, Default)]
struct TracingLines(std::sync::Arc<Mutex<Vec<u8>>>);

impl std::io::Write for TracingLines {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// AC1, R3: across a 401, a connect, a drop and a reconnect, neither the
/// tracing output nor any `log` record holds the key, raw or encoded; the
/// URL shows as `x-api-key=***`.
#[tokio::test]
async fn captured_logs_never_contain_the_key() {
    const KEY: &str = "s3cr3t/K+y&=%ZZ";
    const ENCODED: &str = "s3cr3t%2FK%2By%26%3D%25ZZ";
    let _ = log::set_logger(&CAPTURE_LOG);
    log::set_max_level(log::LevelFilter::Trace);
    let lines = TracingLines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let mock = mock_with(MockConfig {
        api_key: KEY.to_owned(),
        ..MockConfig::default()
    })
    .await;
    mock.fault("/ws", Fault::status(401)).expect("fault");
    let config = config_for(mock.base_url(), KEY, Scope::AllSessions);
    let (_handle, mut outputs) = WsClient::spawn(config).expect("spawns");
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected {
            reason: DisconnectReason::Unauthorized,
            ..
        }
    ));
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Connected { .. }
    ));
    mock.drop_sockets();
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Disconnected { .. }
    ));
    assert!(matches!(
        next_signal(&mut outputs).await,
        WsSignal::Reconnected { .. }
    ));

    let traced = String::from_utf8_lossy(&lines.0.lock().unwrap_or_else(PoisonError::into_inner))
        .into_owned();
    let logged = LOG_RECORDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    assert!(
        traced.contains("x-api-key=***"),
        "the scrubbed URL is logged: {traced}"
    );
    for (what, text) in [("tracing", &traced), ("log", &logged)] {
        for secret in [KEY, ENCODED, "s3cr3t"] {
            assert!(
                !text.contains(secret),
                "{what} output holds {secret:?}:\n{text}"
            );
        }
    }
}
