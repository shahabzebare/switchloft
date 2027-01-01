//! The whole bridge but for Dart: a real `store.db`, `waha-mock` as the server,
//! and keys in memory. Nothing here touches the OS keychain.

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::timeout;
use waha_mock::seed::{ME, SESSION, STOPPED_SESSION};
use waha_mock::{
    DEFAULT_API_KEY, Duplicates, Failure, MockConfig, MockHandle, MockServer, Scenario,
};

use super::*;
use crate::dto::{
    ActionDto, CapabilityDto, CappingDto, ConnectionDto, EngineDto, GroupInfoDto, KeyProblemDto,
    ProbeStateDto, ProbeStepDto, SessionStatusDto, SessionUnreadDto, StatusDataDto, SupportDto,
    TierDto, TimelockDto,
};

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop. Removal
/// errors are ignored: Windows can hold the files for a moment.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-bridge-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }

    fn sub(&self, name: &str) -> String {
        let path = self.0.join(name);
        path.to_str().expect("UTF-8").to_owned()
    }

    /// Runs SQL on the closed database.
    fn sql(&self, sql: &str) {
        let path = self.0.join("data").join("store.db");
        let conn = rusqlite::Connection::open(path).expect("opens");
        conn.busy_timeout(WAIT).expect("sets the timeout");
        conn.execute_batch(sql).expect("runs");
    }

    fn config(&self) -> InitConfig {
        InitConfig {
            app_data_dir: self.sub("data"),
            cache_dir: self.sub("cache"),
            logs_dir: self.sub("logs"),
            locale: "en".to_owned(),
            platform: "test".to_owned(),
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Only one test may start the process's log: the first one wins.
fn no_logs(_: PathBuf) {}

async fn started(dir: &TempDir, keys: Keys) -> Bridge {
    let bridge = Bridge::new();
    within("init", bridge.init(dir.config(), keys, no_logs))
        .await
        .expect("starts");
    bridge
}

/// What Dart's stream gets.
#[derive(Clone)]
struct Dart(mpsc::UnboundedSender<UiEventBatch>);

impl BatchSink for Dart {
    fn send(&self, batch: UiEventBatch) -> bool {
        self.0.send(batch).is_ok()
    }
}

struct Stream(mpsc::UnboundedReceiver<UiEventBatch>);

impl Stream {
    fn of(bridge: &Bridge) -> Self {
        let (sender, received) = mpsc::unbounded_channel();
        bridge.ui_events(Dart(sender));
        Self::over(received)
    }

    fn over(received: mpsc::UnboundedReceiver<UiEventBatch>) -> Self {
        Self(received)
    }

    /// Every event up to the first that `last` picks, and the rest of that
    /// one's batch: whole batches, because a batch isn't in the order things
    /// happened. The bridge puts each thing where it first changed in the
    /// batch (`coalesce.rs`), so an event after the picked one may have come
    /// before it, such as a session that came before its server's
    /// `Connected`. To get the picked event itself, use [`Self::first`].
    async fn until(&mut self, what: &str, last: impl Fn(&UiEvent) -> bool) -> Vec<UiEvent> {
        let mut seen = Vec::new();
        within(what, async {
            loop {
                let batch = self.0.recv().await.expect("the stream is open");
                let is_last = batch.events.iter().any(&last);
                seen.extend(batch.events);
                if is_last {
                    return;
                }
            }
        })
        .await;
        seen
    }

    /// The first event that `pick` picks, in batch order (which isn't the
    /// order things happened: see [`Self::until`]). Its whole batch is read,
    /// so the next read starts at the batch after it.
    async fn first(&mut self, what: &str, pick: impl Fn(&UiEvent) -> bool) -> UiEvent {
        let told = self.until(what, &pick).await;
        told.into_iter()
            .find(|event| pick(event))
            .expect("until stops at a batch that has it")
    }
}

fn removed(name: &str) -> UiEvent {
    UiEvent::SessionRemoved(SessionRef {
        server_id: "a server".to_owned(),
        name: name.to_owned(),
    })
}

/// Spec M3-12b (R1, R2, AC1): `first` gives the event it waited for, also
/// when more came after it in the same batch, and `until` gives whole
/// batches.
#[tokio::test]
async fn first_gives_the_event_it_waited_for_and_until_whole_batches() {
    let (sender, received) = mpsc::unbounded_channel();
    let mut stream = Stream::over(received);
    let batch = |names: &[&str]| UiEventBatch {
        events: names.iter().map(|name| removed(name)).collect(),
    };
    sender.send(batch(&["a", "b", "c"])).expect("sends");
    sender.send(batch(&["d"])).expect("sends");
    sender.send(batch(&["e", "f"])).expect("sends");

    let picked = stream.first("b", |event| *event == removed("b")).await;
    assert_eq!(picked, removed("b"));
    let told = stream.until("e", |event| *event == removed("e")).await;
    assert_eq!(told, [removed("d"), removed("e"), removed("f")]);
}

async fn mock() -> MockHandle {
    MockServer::start(MockConfig::default())
        .await
        .expect("the mock starts")
}

fn add(mock: &MockHandle) -> AddServerInput {
    AddServerInput {
        request_id: "req-1".to_owned(),
        name: None,
        base_url: mock.base_url().to_owned(),
        api_key: DEFAULT_API_KEY.to_owned(),
        session_name: None,
    }
}

fn is_connected(event: &UiEvent) -> bool {
    matches!(event, UiEvent::ServerChanged(server)
        if server.connection == ConnectionDto::Connected)
}

fn rename(name: &str) -> ServerPatchInput {
    ServerPatchInput {
        name: Some(name.to_owned()),
        base_url: None,
        api_key: None,
    }
}

// ---- init (R2) ------------------------------------------------------------------

/// AC1 (R1, R2): two `init` calls give the same answer, and the log is where
/// it should be. This is the one test that starts the process's log.
#[tokio::test]
async fn init_twice_gives_the_same_info_and_starts_the_log() {
    let dir = TempDir::new();
    let bridge = Bridge::new();
    let start = || bridge.init(dir.config(), Keys::in_memory(), crate::logs::start);
    let (first, at_once) = tokio::join!(start(), start());
    let first = first.expect("starts");
    assert_eq!(at_once, Ok(first.clone()));
    assert_eq!(within("init again", start()).await, Ok(first.clone()));
    assert_eq!(
        first,
        AppInfo {
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            core_version: switchloft_core::VERSION.to_owned(),
            schema_version: 15,
        }
    );

    assert!(dir.0.join("data").join("store.db").is_file());
    let logs: Vec<String> = std::fs::read_dir(dir.sub("logs"))
        .expect("the folder is there")
        .map(|entry| entry.expect("reads").file_name())
        .map(|name| name.to_string_lossy().into_owned())
        .collect();
    assert_eq!(logs.len(), 1, "{logs:?}");
    assert!(logs[0].starts_with("switchloft."), "{logs:?}");
}

/// The app has one version, in two files.
#[test]
fn the_app_version_is_the_one_in_the_pubspec() {
    let pubspec = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../app/pubspec.yaml");
    let pubspec = std::fs::read_to_string(pubspec).expect("reads");
    let version = pubspec
        .lines()
        .find_map(|line| line.strip_prefix("version: "))
        .expect("has a version");
    let (version, _build) = version.split_once('+').expect("has a build number");
    assert_eq!(version, env!("CARGO_PKG_VERSION"));
}

/// `init` doesn't wait for the network (R2), and it can be tried again.
#[tokio::test]
async fn a_failed_init_can_be_tried_again() {
    let dir = TempDir::new();
    let bridge = Bridge::new();
    let relative = InitConfig {
        app_data_dir: "data".to_owned(),
        ..dir.config()
    };
    let error = bridge
        .init(relative, Keys::in_memory(), no_logs)
        .await
        .expect_err("it would be wherever the app was started");
    assert_eq!(error.code, ErrorCode::InvalidInput);

    std::fs::write(dir.sub("data"), "in the way").expect("writes");
    let error = bridge
        .init(dir.config(), Keys::in_memory(), no_logs)
        .await
        .expect_err("a file is where the folder should be");
    assert_eq!(error.code, ErrorCode::Store);
    let (what, why) = error.message.split_once(": ").expect("says why, too");
    assert_eq!(what, "store I/O failed");
    assert!(!why.is_empty());

    std::fs::remove_file(dir.sub("data")).expect("removes");
    bridge
        .init(dir.config(), Keys::in_memory(), no_logs)
        .await
        .expect("starts");
}

/// Spec M3-12: the media cache's folder must be absolute too.
#[tokio::test]
async fn a_relative_cache_folder_is_invalid_input() {
    let dir = TempDir::new();
    let relative = InitConfig {
        cache_dir: "cache".to_owned(),
        ..dir.config()
    };
    let error = Bridge::new()
        .init(relative, Keys::in_memory(), no_logs)
        .await
        .expect_err("it would be wherever the app was started");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

/// A database from a newer app can't be opened. The message says so, or the
/// user would never find out that an update is all it takes.
#[tokio::test]
async fn a_database_from_a_newer_app_is_named_as_the_reason() {
    let dir = TempDir::new();
    started(&dir, Keys::in_memory()).await;
    dir.sql("PRAGMA user_version = 99");
    let error = Bridge::new()
        .init(dir.config(), Keys::in_memory(), no_logs)
        .await
        .expect_err("too new");
    assert_eq!(error.code, ErrorCode::Store);
    assert!(error.message.contains("too high"), "{error:?}");
}

/// The servers are read after `init`. When that fails, only the stream can
/// say so.
#[tokio::test]
async fn an_error_in_the_background_is_an_event() {
    let dir = TempDir::new();
    started(&dir, Keys::in_memory()).await;
    dir.sql(
        "INSERT INTO servers (id, name, base_url, engine, tier, insecure_http)
         VALUES ('not an id', 'x', 'x', 'GOWS', 'CORE', 0)",
    );
    let bridge = started(&dir, Keys::in_memory()).await;
    let mut stream = Stream::of(&bridge);
    let told = stream
        .until("the error", |event| matches!(event, UiEvent::Error(_)))
        .await;
    let error = bridge
        .core()
        .expect("runs")
        .list_servers()
        .await
        .expect_err("the same error");
    assert_eq!(error.code, ErrorCode::Store);
    assert_eq!(told, [UiEvent::Error(error)]);
}

/// Before `init` every call says so, and the stream too: the generated Dart
/// function doesn't look at the result of `ui_events`. It is an event like any
/// other, because Dart can't read a `BridgeError` sent as the stream's error.
#[tokio::test]
async fn before_init_everything_says_that_it_is_not_initialized() {
    let bridge = Bridge::new();
    let error = bridge.core().err().expect("nothing runs");
    assert_eq!(error.code, ErrorCode::NotInitialized);
    let mut stream = Stream::of(&bridge);
    let told = UiEventBatch {
        events: vec![UiEvent::Error(error)],
    };
    assert_eq!(stream.0.recv().await, Some(told));
    assert_eq!(stream.0.recv().await, None, "the stream ends after it");
}

/// R2: the stored servers connect on their own after `init`. A failure of one
/// is in its connection, and `init` is long done by then.
#[tokio::test]
async fn the_stored_servers_connect_in_the_background() {
    let mock = mock().await;
    let dir = TempDir::new();
    {
        let bridge = started(&dir, Keys::in_memory()).await;
        within(
            "the add",
            bridge.core().expect("runs").add_server(add(&mock)),
        )
        .await
        .expect("adds");
    }
    for (keys, expected) in [
        (Keys::in_memory(), ConnectionDto::KeyMissing),
        (
            Keys::refused(),
            ConnectionDto::KeyUnavailable {
                problem: KeyProblemDto::AccessDenied,
            },
        ),
    ] {
        let bridge = started(&dir, keys).await;
        let mut stream = Stream::of(&bridge);
        let told = stream
            .until("the server", |event| {
                matches!(event, UiEvent::ServerChanged(_))
            })
            .await;
        let [UiEvent::ServerChanged(server)] = &told[..] else {
            panic!("{told:?}");
        };
        assert_eq!(server.connection, expected);
        let core = bridge.core().expect("runs");
        assert_eq!(core.list_servers().await, Ok(vec![server.clone()]));
        assert_eq!(server.session_count, 2, "they are still there offline");
    }
}

// ---- Servers (R1, R3, R5) ----------------------------------------------------------

/// The whole way: the steps, the server, its sessions and its connection come
/// through the stream, and the lists say the same.
#[tokio::test]
async fn a_server_is_added_changed_and_removed() {
    let mock = mock().await;
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    let mut stream = Stream::of(&bridge);
    assert_eq!(core.list_servers().await, Ok(Vec::new()));

    let added = within("the add", core.add_server(add(&mock)))
        .await
        .expect("adds");
    assert_eq!((added.engine, added.session_count), (EngineDto::Gows, 2));
    let told = stream.until("the connection", is_connected).await;
    let last_step = told.iter().rev().find_map(|event| match event {
        UiEvent::ProbeProgress {
            request_id,
            step,
            state,
        } => Some((request_id.as_str(), *step, *state)),
        _ => None,
    });
    let connect = ("req-1", ProbeStepDto::Connect, ProbeStateDto::Done);
    assert_eq!(last_step, Some(connect));
    let mut names: Vec<&str> = told
        .iter()
        .filter_map(|event| match event {
            UiEvent::SessionUpsert(session) => Some(session.name.as_str()),
            _ => None,
        })
        .collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names, [SESSION, STOPPED_SESSION]);
    assert!(!format!("{told:?}").contains(DEFAULT_API_KEY));

    let sessions = |server_id: Option<&str>| {
        let server_id = server_id.map(str::to_owned);
        core.list_sessions(SessionFilter { server_id })
    };
    let all = sessions(None).await.expect("lists");
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].status, SessionStatusDto::Working);
    assert_eq!(sessions(Some(&added.id)).await, Ok(all));
    let other = "01JD2V6Q9ZKX3Y8B5N7M4P1R0T";
    assert_eq!(sessions(Some(other)).await, Ok(Vec::new()));

    let renamed = core
        .update_server(added.id.clone(), rename("Office"))
        .await
        .expect("renames");
    assert_eq!(renamed.name, "Office");
    assert_eq!(renamed.session_count, 2);
    assert_eq!(core.list_servers().await, Ok(vec![renamed]));

    within("the remove", core.remove_server(added.id.clone()))
        .await
        .expect("removes");
    // What was sent before the result can be anything. After it, only the
    // sessions may still go.
    // By name: a batch may say twice that a session is gone.
    let mut gone = HashSet::new();
    let mut count = |batch: UiEventBatch, is_late: bool| {
        for event in batch.events {
            match event {
                UiEvent::SessionRemoved(session) => {
                    assert_eq!(session.server_id, added.id);
                    gone.insert(session.name);
                }
                other => assert!(!is_late, "the server comes back: {other:?}"),
            }
        }
        gone.len()
    };
    while let Ok(batch) = stream.0.try_recv() {
        count(batch, false);
    }
    within("both sessions go", async {
        let empty = UiEventBatch { events: Vec::new() };
        let mut gone = count(empty, false);
        while gone < 2 {
            let batch = stream.0.recv().await.expect("the stream is open");
            gone = count(batch, true);
        }
    })
    .await;
    assert_eq!(core.list_servers().await, Ok(Vec::new()));
    let again = core.remove_server(added.id.clone()).await;
    assert_eq!(again, Ok(()), "there is nothing to remove");
    let error = core
        .update_server(added.id, rename("Office"))
        .await
        .expect_err("it is gone");
    assert_eq!(error.code, ErrorCode::NotFound);
}

/// A failed add says why, through the stream and as its result.
#[tokio::test]
async fn an_add_that_fails_says_why_and_stores_nothing() {
    let mock = mock().await;
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::refused()).await;
    let core = bridge.core().expect("runs");
    let mut stream = Stream::of(&bridge);
    let wrong_key = AddServerInput {
        api_key: "WRONG-KEY-123".to_owned(),
        ..add(&mock)
    };
    let bad_url = AddServerInput {
        base_url: "http://me:PASSWORD@".to_owned(),
        ..add(&mock)
    };
    for (input, code, step) in [
        (bad_url, ErrorCode::InvalidUrl, ProbeStepDto::Normalize),
        (wrong_key, ErrorCode::WrongKey, ProbeStepDto::Version),
        (add(&mock), ErrorCode::Keychain, ProbeStepDto::SaveKey),
    ] {
        let error = within("the add", core.add_server(input))
            .await
            .expect_err("it fails");
        assert_eq!(error.code, code);
        for hidden in ["WRONG-KEY-123", "PASSWORD", "waha-api-key"] {
            assert!(!error.message.contains(hidden), "{error:?}");
        }
        let told = stream
            .first("the failed step", |event| {
                matches!(
                    event,
                    UiEvent::ProbeProgress {
                        state: ProbeStateDto::Failed,
                        ..
                    }
                )
            })
            .await;
        let failed = UiEvent::ProbeProgress {
            request_id: "req-1".to_owned(),
            step,
            state: ProbeStateDto::Failed,
        };
        assert_eq!(told, failed);
    }
    assert_eq!(core.list_servers().await, Ok(Vec::new()));
}

#[tokio::test]
async fn an_id_that_is_not_one_is_refused() {
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    let id = || "not an id".to_owned();
    let session = SessionRef {
        server_id: id(),
        name: "default".to_owned(),
    };
    let filter = SessionFilter {
        server_id: Some(id()),
    };
    let chat = ChatRef {
        server_id: id(),
        session: "default".to_owned(),
        chat_id: "15550001111@c.us".to_owned(),
    };
    for error in [
        core.update_server(id(), rename("x")).await.err(),
        core.remove_server(id()).await.err(),
        core.list_sessions(filter).await.err(),
        core.capabilities(session).await.err(),
        core.set_window_state(true, Some(chat)).err(),
    ] {
        assert_eq!(error.map(|error| error.code), Some(ErrorCode::InvalidInput));
    }
}

// ---- Capabilities, settings and the window (R1, R4) ---------------------------------

#[tokio::test]
async fn capabilities_are_the_cores_answers_for_one_session() {
    let mock = mock().await;
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    let server = within("the add", core.add_server(add(&mock)))
        .await
        .expect("adds");
    let session = |name: &str| SessionRef {
        server_id: server.id.clone(),
        name: name.to_owned(),
    };
    let caps = core.capabilities(session(SESSION)).await.expect("answers");
    assert_eq!(caps.capabilities.len(), 36);
    let passkey = CapabilityDto {
        action: ActionDto::PasskeyPairing,
        support: SupportDto::Yes,
    };
    assert!(caps.capabilities.contains(&passkey), "GOWS on 2026.10.1");
    let media = CapabilityDto {
        action: ActionDto::DownloadMedia,
        support: SupportDto::Yes,
    };
    assert!(caps.capabilities.contains(&media), "spec M3-12");
    let error = core
        .capabilities(session("gone"))
        .await
        .expect_err("no such session");
    assert_eq!(error.code, ErrorCode::NotFound);
}

/// Spec M2-02, R10 (and AC5): an action runs through the core, and its
/// errors are typed.
#[tokio::test]
async fn a_session_action_runs_and_its_errors_are_typed() {
    let mock = mock().await;
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    let server = within("the add", core.add_server(add(&mock)))
        .await
        .expect("adds");
    let session = |name: &str| SessionRef {
        server_id: server.id.clone(),
        name: name.to_owned(),
    };
    let names = async || {
        let filter = SessionFilter {
            server_id: Some(server.id.clone()),
        };
        let listed = core.list_sessions(filter).await.expect("lists");
        let statuses = listed.into_iter().map(|row| (row.name, row.status));
        statuses.collect::<Vec<_>>()
    };

    let stop = core.session_action(session(SESSION), SessionActionDto::Stop);
    within("the stop", stop).await.expect("stops");
    assert!(
        names()
            .await
            .contains(&(SESSION.to_owned(), SessionStatusDto::Stopped)),
        "{:?}",
        names().await
    );
    let delete = core.session_action(session(STOPPED_SESSION), SessionActionDto::Delete);
    within("the delete", delete).await.expect("deletes");
    let left: Vec<String> = names().await.into_iter().map(|(name, _)| name).collect();
    assert_eq!(left, [SESSION]);

    let error = core
        .session_action(session("gone"), SessionActionDto::Start)
        .await
        .expect_err("no such session");
    assert_eq!(error.code, ErrorCode::NotFound);
    let nobody = SessionRef {
        server_id: "not an id".to_owned(),
        name: SESSION.to_owned(),
    };
    let error = core
        .session_action(nobody, SessionActionDto::Start)
        .await
        .expect_err("not an id");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

#[tokio::test]
async fn settings_are_json_and_never_the_cores_own() {
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    assert_eq!(core.get_settings().await, Ok(Vec::new()));
    let set = |key: &str, json: &str| core.set_setting(key.to_owned(), json.to_owned());
    set("appearance.theme", r#""dark""#).await.expect("stores");
    let mark = "sessions.empty_list.01JD2V6Q9ZKX3Y8B5N7M4P1R0T";
    for (key, value) in [
        ("appearance.theme", "dark"),
        ("search.normalize", "null"),
        (mark, "true"),
    ] {
        let error = set(key, value).await.expect_err("refused");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{key}");
    }
    let dark = SettingDto {
        name: "appearance.theme".to_owned(),
        value_json: r#""dark""#.to_owned(),
    };
    assert_eq!(core.get_settings().await, Ok(vec![dark]));
}

/// R4: what Dart says about the window reaches the core, which the batches go
/// by.
#[tokio::test]
async fn the_window_state_reaches_the_core() {
    let dir = TempDir::new();
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    let chat = ChatRef {
        server_id: "01JD2V6Q9ZKX3Y8B5N7M4P1R0T".to_owned(),
        session: "default".to_owned(),
        chat_id: "15550001111@c.us".to_owned(),
    };
    core.set_window_state(false, Some(chat)).expect("sets");
    let window = core.app.window().borrow().clone();
    assert!(!window.visible);
    let chat = window.focused_chat.expect("a chat");
    assert_eq!(chat.chat_id.to_string(), "15550001111@c.us");
    core.set_window_state(true, None).expect("sets");
    assert!(core.app.window().borrow().focused_chat.is_none());
}

// ---- Unread counts (spec M3-07) ------------------------------------------------------

/// AC4 (R6, R7): three chats in two sessions. `unread_summary` has each
/// session's counts and their sums, and each listed session has its own.
/// Chats kept apart for an earlier account count for nobody.
#[tokio::test]
async fn the_unread_summary_and_the_sessions_have_the_stored_counts() {
    const SERVER: &str = "01JD2V6Q9ZKX3Y8B5N7M4P1R0T";
    let dir = TempDir::new();
    started(&dir, Keys::in_memory()).await;
    dir.sql(&format!(
        "INSERT INTO servers (id, name, base_url, engine, tier, insecure_http)
             VALUES ('{SERVER}', 'Office', 'http://127.0.0.1:9', 'GOWS', 'CORE', 0);
         INSERT INTO sessions (server_id, name, status) VALUES
             ('{SERVER}', 'default', 'WORKING'), ('{SERVER}', 'work', 'STOPPED');
         INSERT INTO chats (server_id, session, chat_id, kind, unread, unread_mentions) VALUES
             ('{SERVER}', 'default', '15550001111@c.us', 'contact', 3, 1),
             ('{SERVER}', 'default', '15550002222@c.us', 'contact', 2, 0),
             ('{SERVER}', 'work', '15550001111@c.us', 'contact', 4, 2),
             ('{SERVER}', char(1) || '9', '15550003333@c.us', 'contact', 7, 7);"
    ));
    let bridge = started(&dir, Keys::in_memory()).await;
    let core = bridge.core().expect("runs");
    let unread = |name: &str, chats, messages, mentions| SessionUnreadDto {
        session: SessionRef {
            server_id: SERVER.to_owned(),
            name: name.to_owned(),
        },
        unread_chats: chats,
        unread_messages: messages,
        unread_mentions: mentions,
    };
    assert_eq!(
        core.unread_summary().await,
        Ok(UnreadSummaryDto {
            per_session: vec![unread("default", 2, 5, 1), unread("work", 1, 4, 2)],
            total_chats: 3,
            total_messages: 9,
            total_mentions: 3,
        })
    );
    let filter = SessionFilter { server_id: None };
    let sessions = core.list_sessions(filter).await.expect("lists");
    let counts: Vec<_> = sessions
        .iter()
        .map(|session| {
            let SessionDto {
                name,
                unread_chats,
                unread_messages,
                unread_mentions,
                ..
            } = session;
            (
                name.as_str(),
                *unread_chats,
                *unread_messages,
                *unread_mentions,
            )
        })
        .collect();
    assert_eq!(counts, [("default", 2, 5, 1), ("work", 1, 4, 2)]);
}

// ---- The session detail (spec M2-03) -------------------------------------------------

/// What `event` says about the status of the session `name`, if it is about
/// it: a status, or a whole session. The time is the event's, by the
/// server's clock.
fn status_of<'a>(
    event: &'a UiEvent,
    name: &str,
) -> Option<(&'a SessionStatusDto, &'a StatusDataDto, Option<i64>)> {
    match event {
        UiEvent::SessionStatus {
            session,
            status,
            status_data,
            status_at,
        } if session.name == name => Some((status, status_data, *status_at)),
        UiEvent::SessionUpsert(session) if session.name == name => {
            Some((&session.status, &session.status_data, session.status_at))
        }
        _ => None,
    }
}

/// Returns once `status`, which the mock sent at `at`, is stored, and with it
/// what the socket's resync brought before: a status waits for that (spec
/// M1-15, R2). A list that is older than the status can be told first.
/// Returns what came with it.
async fn stored_at(
    stream: &mut Stream,
    status: SessionStatusDto,
    at: i64,
    what: &str,
) -> StatusDataDto {
    let of = |event: &UiEvent| {
        let (told, data, told_at) = status_of(event, SESSION)?;
        (*told == status && told_at == Some(at)).then(|| data.clone())
    };
    let told = stream.until(what, |event| of(event).is_some()).await;
    told.iter().rev().find_map(of).expect("the status")
}

/// A bridge with the mock added and connected, and the stream that told it.
async fn with_mock(dir: &TempDir, mock: &MockHandle) -> (Bridge, Stream, SessionRef) {
    let bridge = started(dir, Keys::in_memory()).await;
    let mut stream = Stream::of(&bridge);
    let core = bridge.core().expect("runs");
    let server = within("the add", core.add_server(add(mock)))
        .await
        .expect("adds");
    stream.until("the connection", is_connected).await;
    let session = SessionRef {
        server_id: server.id,
        name: SESSION.to_owned(),
    };
    (bridge, stream, session)
}

/// AC3 (R6, R7): the mock's `restricted` scenario, on a server that sends
/// every status twice as servers before 2026.1.2 do. The detail has the
/// timelock, then the capping too, from the WORKING data: their times in
/// Unix seconds, as WAHA sent them, and the changes in milliseconds by the
/// server's clock, each once.
#[tokio::test]
async fn a_restricted_session_has_its_limits_in_their_units() {
    let mock = MockServer::start(MockConfig {
        duplicate_status: Duplicates::NewId,
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts");
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");

    mock.start_scenario(SESSION, Scenario::Restricted)
        .expect("plays");
    let locked_at = mock.now_ms();
    let working = SessionStatusDto::Working;
    let data = stored_at(&mut stream, working.clone(), locked_at, "the timelock").await;
    assert!(
        matches!(
            &data,
            StatusDataDto::Restricted {
                reachout_timelock: Some(_),
                ..
            }
        ),
        "{data:?}"
    );
    let detail = core
        .session_detail(session.clone())
        .await
        .expect("a detail");
    let timelock = TimelockDto {
        active: true,
        ends_at_s: Some(1_784_477_333),
        enforcement_type: "RESTRICT_ALL_COMPANIONS".to_owned(),
    };
    assert_eq!(detail.timelock, Some(timelock.clone()));
    assert_eq!(detail.capping, None);
    assert_eq!(detail.status_at_ms, Some(locked_at));

    mock.advance_clock(Duration::from_secs(60));
    let capped_at = mock.now_ms();
    assert_eq!(capped_at - locked_at, 60_000, "milliseconds");
    let data = stored_at(&mut stream, working, capped_at, "the capping").await;
    assert!(
        matches!(
            &data,
            StatusDataDto::Restricted {
                message_capping: Some(_),
                ..
            }
        ),
        "{data:?}"
    );
    let detail = core.session_detail(session).await.expect("a detail");
    let capping = CappingDto {
        status: "FIRST_WARNING".to_owned(),
        total: 1000,
        used: 640,
        cycle_start_s: Some(1_782_874_800),
        cycle_end_s: Some(1_785_553_199),
    };
    assert_eq!(detail.capping, Some(capping));
    assert_eq!(detail.timelock, Some(timelock), "me still has it");
    assert_eq!(detail.status, SessionStatusDto::Working);
    assert_eq!(detail.status_at_ms, Some(capped_at));
    let at = |ts_ms: i64| {
        let found = detail.history.iter().filter(|change| change.ts_ms == ts_ms);
        found
            .map(|change| change.status.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(at(locked_at), [SessionStatusDto::Working], "once");
    assert_eq!(at(capped_at), [SessionStatusDto::Working], "once");
}

/// AC3 (R6): the mock's `failed:TemporaryBan` scenario on GOWS. The failure
/// is as GOWS sent it: the code, `Expire` unchanged in nanoseconds, counted
/// from the status's time in milliseconds, and the whole reason. The history
/// names the event. The mock's clock stands still, so the WORKING it lists
/// in `statuses`, the STARTING and the FAILED all have the same millisecond,
/// and keep their order.
#[tokio::test]
async fn a_temporarily_banned_session_has_its_failure_as_it_was_sent() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");

    mock.start_scenario(SESSION, Scenario::Failed(Failure::TemporaryBan))
        .expect("plays");
    let failed_at = mock.now_ms();
    let failed = SessionStatusDto::Failed;
    stored_at(&mut stream, failed, failed_at, "the failure").await;
    let detail = core.session_detail(session).await.expect("a detail");
    assert_eq!(detail.status, SessionStatusDto::Failed);
    assert_eq!(detail.status_at_ms, Some(failed_at));
    assert_eq!(
        (detail.engine, detail.tier),
        (EngineDto::Gows, TierDto::Core)
    );
    assert_eq!(detail.waha_version.as_deref(), Some("2026.10.1"));
    assert_eq!(detail.assigned_worker.as_deref(), Some("waha-mock"));
    let me = detail.me.expect("the account");
    assert_eq!(
        (me.id.as_str(), me.jid.as_deref()),
        (ME, Some("11111111111:1@s.whatsapp.net"))
    );
    let failure = detail.failure.expect("GOWS says why");
    assert_eq!(
        (
            failure.event.as_str(),
            failure.code,
            failure.reason_code,
            failure.expire_ns
        ),
        ("TemporaryBan", Some(101), None, Some(86_400_000_000_000))
    );
    let raw: serde_json::Value = serde_json::from_str(&failure.raw_json).expect("JSON");
    let sent = json!({ "event": "TemporaryBan", "Code": 101, "Expire": 86_400_000_000_000_i64 });
    assert_eq!(raw, sent);
    let at_failure: Vec<_> = detail
        .history
        .iter()
        .filter(|change| change.ts_ms == failed_at)
        .map(|change| (change.status.clone(), change.reason_event.clone()))
        .collect();
    assert_eq!(
        at_failure,
        [
            (SessionStatusDto::Failed, Some("TemporaryBan".to_owned())),
            (SessionStatusDto::Starting, None),
            (SessionStatusDto::Working, None),
        ]
    );
}

/// AC4 (R8): the detail of a session whose config has a proxy password and a
/// webhook's HMAC key holds neither, and no API key, also when it is
/// serialized whole. Since WAHA 2026.11.1 the proxy's server can hold a user
/// name and password too (the owner's note on #46, from #200).
#[tokio::test]
async fn the_detail_holds_no_secret_of_the_config() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    // No list after this writes over the config.
    mock.emit(SESSION, "session.status", json!({ "status": "WORKING" }))
        .expect("emit");
    let working = SessionStatusDto::Working;
    stored_at(&mut stream, working, mock.now_ms(), "the resync").await;
    let config = json!({
        "metadata": { "team": "sales" },
        "proxy": {
            "server": "http://PROXY-USER-9:PROXY-INLINE-9@proxy:3128",
            "username": "me",
            "password": "PROXY-PASSWORD-9"
        },
        "webhooks": [{ "url": "https://example.com/hook", "hmac": { "key": "HMAC-KEY-9" } }]
    });
    dir.sql(&format!(
        "UPDATE sessions SET config_json = '{config}', metadata_json = '{metadata}' \
         WHERE name = '{SESSION}'",
        metadata = config["metadata"]
    ));

    let detail = core.session_detail(session).await.expect("a detail");
    assert_eq!(detail.metadata.as_deref(), Some(r#"{"team":"sales"}"#));
    let serialized = serde_json::to_string(&detail).expect("serializes");
    for secret in [
        "PROXY-PASSWORD-9",
        "PROXY-INLINE-9",
        "PROXY-USER-9",
        "HMAC-KEY-9",
        "proxy:3128",
        "example.com/hook",
        DEFAULT_API_KEY,
    ] {
        assert!(!serialized.contains(secret), "{secret}: {serialized}");
    }
}

/// R5 and R6: after a Delete there is no detail, and the stream says once
/// that the session is gone. An id that isn't one is refused.
#[tokio::test]
async fn a_deleted_session_has_no_detail_and_goes_once() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    core.session_detail(session.clone())
        .await
        .expect("a detail");

    let delete = core.session_action(session.clone(), SessionActionDto::Delete);
    within("the delete", delete).await.expect("deletes");
    let error = core
        .session_detail(session.clone())
        .await
        .expect_err("gone");
    assert_eq!(error.code, ErrorCode::NotFound);
    let is_gone =
        |event: &UiEvent| matches!(event, UiEvent::SessionRemoved(gone) if *gone == session);
    let told = stream.until("the removal", is_gone).await;
    // `told` has the rest of the removal's batch; `later`, the batches that
    // came after it by now.
    let later = std::iter::from_fn(|| stream.0.try_recv().ok()).flat_map(|batch| batch.events);
    let removals = told
        .iter()
        .chain(&later.collect::<Vec<_>>())
        .filter(|e| is_gone(e))
        .count();
    assert_eq!(removals, 1);

    let nobody = SessionRef {
        server_id: "not an id".to_owned(),
        name: SESSION.to_owned(),
    };
    let error = core.session_detail(nobody).await.expect_err("not an id");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

// ---- The inbox and its threads (spec M3-08) -------------------------------------------

/// A DTO as JSON.
fn json_of(dto: &impl serde::Serialize) -> serde_json::Value {
    serde_json::to_value(dto).expect("plain data")
}

/// AC5 (R1, R6, R7, R9): every inbox and thread function against the mock
/// with the 10k chat, whose messages have media on the mock's own URLs. The
/// pages go on by their cursors, and a jump finds its message. Nothing they
/// return, serialized, holds the API key, the server's URL or a media URL.
#[tokio::test]
async fn no_inbox_or_thread_dto_holds_the_key_or_a_server_url() {
    use waha_mock::fixtures::tenk;
    use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT};

    let config = MockConfig {
        seed: waha_mock::Seed::TenK,
        ..MockConfig::default()
    };
    let mock = MockServer::start(config).await.expect("the mock starts");
    let dir = TempDir::new();
    let (bridge, _stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = |id: &str| ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: id.to_owned(),
    };
    let msg = |msg_id: &str| MsgRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        msg_id: msg_id.to_owned(),
    };
    let mut told = Vec::new();

    for id in [tenk::CHAT_ID, GROUP_CHAT, ENGLISH_CHAT, ARABIC_CHAT] {
        let newest = within(
            "the newest page",
            core.messages(chat(id), None, Direction::Older, 20),
        )
        .await
        .expect("a page");
        assert!(!newest.items.is_empty(), "{id}");
        if let Some(older) = newest.older.clone() {
            let page = core.messages(chat(id), Some(older), Direction::Older, 20);
            let page = within("an older page", page).await.expect("a page");
            assert!(page.items.iter().all(|item| item.ts <= newest.items[0].ts));
            if let Some(newer) = page.newer.clone() {
                let back = core.messages(chat(id), Some(newer), Direction::Newer, 20);
                let back = within("a newer page", back).await.expect("a page");
                assert_eq!(
                    back.items.first().map(|item| item.pk),
                    Some(newest.items[0].pk)
                );
                told.push(json_of(&back));
            }
            told.push(json_of(&page));
        }
        let middle = &newest.items[newest.items.len() / 2];
        let around = core.messages_around(chat(id), msg(&middle.msg_id), 3);
        let around = within("around", around).await.expect("a page");
        assert!(around.items.iter().any(|item| item.pk == middle.pk), "{id}");
        let found = core.message_at_or_after(chat(id), middle.ts);
        let found = within("a jump", found).await.expect("a jump");
        let jumped = found.as_ref().map(|found| found.session.clone());
        assert_eq!(jumped, Some(session.name.clone()));
        told.extend([json_of(&newest), json_of(&around), json_of(&found)]);
    }

    let mut cursor = None;
    let mut listed = Vec::new();
    loop {
        let query = InboxQuery {
            sessions: Vec::new(),
            unread_only: false,
            groups_only: false,
            label_id: None,
            archived: false,
            cursor,
            limit: 2,
        };
        let page = within("an inbox page", core.inbox(query))
            .await
            .expect("a page");
        listed.extend(page.items.iter().map(|row| row.chat.chat_id.clone()));
        told.push(json_of(&page));
        match page.next {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    assert!(listed.contains(&tenk::CHAT_ID.to_owned()), "{listed:?}");
    let once: HashSet<&String> = listed.iter().collect();
    assert_eq!(once.len(), listed.len(), "each chat once");

    let missing = core.messages_around(chat(ENGLISH_CHAT), msg("false_22222222222@c.us_NOPE"), 3);
    let error = missing.await.expect_err("not stored");
    assert_eq!(error.code, ErrorCode::NotCached);
    let garbage = Cursor {
        value: "garbage".to_owned(),
    };
    let error = core
        .messages(chat(ENGLISH_CHAT), Some(garbage), Direction::Older, 5)
        .await
        .expect_err("not a cursor");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    within("mark read", core.mark_read(chat(ENGLISH_CHAT)))
        .await
        .expect("marks");
    let receipts = mock
        .requests()
        .into_iter()
        .filter(|request| request.method == "POST" && request.path.ends_with("/messages/read"))
        .count();
    assert_eq!(receipts, 1);

    let text = serde_json::to_string(&told).expect("serializes");
    assert!(
        text.contains(r#""mime":"image/jpeg""#),
        "the media is there"
    );
    let host = mock.addr().to_string();
    for secret in [
        DEFAULT_API_KEY,
        mock.base_url(),
        host.as_str(),
        "/api/files/",
        "x-api-key",
    ] {
        assert!(!text.contains(secret), "{secret} reached Dart");
    }
}

/// Whether `event` is a `ChatChanged`.
fn is_chat_changed(event: &UiEvent) -> bool {
    matches!(event, UiEvent::ChatChanged { .. })
}

/// Spec M3-09, R11 (AC7): the chats the first sync stores reach Dart as
/// `ChatChanged`, with their numbers, and `chat_rows` reads their rows:
/// what the inbox lists, in its order, whatever order they are asked in. The
/// first sync goes on meanwhile, so the rows are compared with an inbox that
/// two reads around them agree on.
#[tokio::test]
async fn synced_chats_are_told_and_chat_rows_reads_them() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let mut told = stream.until("a changed chat", is_chat_changed).await;

    let query = InboxQuery {
        sessions: vec![session.clone()],
        unread_only: false,
        groups_only: false,
        label_id: None,
        archived: false,
        cursor: None,
        limit: 200,
    };
    let (page, rows) = within("an inbox that holds still", async {
        loop {
            let before = core.inbox(query.clone()).await.expect("a page");
            let mut asked: Vec<ChatRef> = before.items.iter().map(|row| row.chat.clone()).collect();
            asked.reverse();
            let rows = core.chat_rows(query.clone(), asked).await.expect("rows");
            let after = core.inbox(query.clone()).await.expect("a page");
            if before == after {
                return (after, rows);
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(!page.items.is_empty());
    assert_eq!(rows, page.items);

    // Each chat told and still listed has the told number. A chat can go
    // after it was told, as the mock's LID chat merges into its phone chat.
    loop {
        let numbers: Vec<(i64, i64)> = told
            .iter()
            .filter_map(|event| match event {
                UiEvent::ChatChanged { chat, pk, .. } => page
                    .items
                    .iter()
                    .find(|row| row.chat == *chat)
                    .map(|row| (row.pk, *pk)),
                _ => None,
            })
            .collect();
        if !numbers.is_empty() {
            assert!(numbers.iter().all(|(row, told)| row == told), "{numbers:?}");
            break;
        }
        told.extend(stream.until("a listed chat", is_chat_changed).await);
    }
}

/// Spec M3-10, AC8 (R10): the messages the first sync stores reach Dart as
/// `MessagesChanged` of their chat, and `message_rows` reads them: the
/// same DTOs as `messages`, in the chat's order, whatever order they are
/// asked in. The sync goes on meanwhile, so the rows are compared with a
/// page that two reads around them agree on.
#[tokio::test]
async fn synced_messages_are_told_and_message_rows_reads_them() {
    use waha_mock::seed::ENGLISH_CHAT;

    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: ENGLISH_CHAT.to_owned(),
    };
    let of_chat = |event: &UiEvent| match event {
        UiEvent::MessagesChanged { chat: told, pks } => *told == chat && !pks.is_empty(),
        _ => false,
    };
    let told = stream.until("the chat's messages", of_chat).await;
    let mut pks: Vec<i64> = told
        .iter()
        .filter_map(|event| match event {
            UiEvent::MessagesChanged { chat: told, pks } if *told == chat => Some(pks.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    pks.reverse();

    let (page, rows) = within("a thread that holds still", async {
        loop {
            let before = core.messages(chat.clone(), None, Direction::Older, 100);
            let before = before.await.expect("a page");
            let rows = core.message_rows(chat.clone(), pks.clone()).await;
            let rows = rows.expect("rows");
            let after = core.messages(chat.clone(), None, Direction::Older, 100);
            if before == after.await.expect("a page") {
                return (before, rows);
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    let expected: Vec<MessageDto> = page
        .items
        .iter()
        .filter(|item| pks.contains(&item.pk))
        .cloned()
        .collect();
    assert!(!expected.is_empty());
    assert_eq!(rows, expected);
}

/// Spec M3-10, R10: `message_rows` refuses more than 200 row ids before it
/// reads anything, even the chat; a chat that isn't one is `InvalidInput`.
/// No row ids, and row ids of no message, give no rows.
#[tokio::test]
async fn message_rows_counts_first() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, _stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = |chat_id: &str| ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: chat_id.to_owned(),
    };
    let many: Vec<i64> = (1..=201).collect();
    let error = core
        .message_rows(chat("not a chat"), many)
        .await
        .expect_err("too many");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains("200"), "{error:?}");
    let error = core
        .message_rows(chat("not a chat"), vec![1])
        .await
        .expect_err("not a chat");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    let at_most: Vec<i64> = (1_000_001..=1_000_200).collect();
    let rows = core.message_rows(chat("15550009999@c.us"), at_most).await;
    assert_eq!(rows.expect("no such messages"), Vec::new());
    let rows = core
        .message_rows(chat("15550009999@c.us"), Vec::new())
        .await;
    assert_eq!(rows.expect("none asked"), Vec::new());
}

/// Spec M3-09, R11: `chat_rows` ignores the query's cursor, even one that
/// isn't one, and refuses more than 200 chats before it reads any of them.
/// A chat that isn't one is `InvalidInput`.
#[tokio::test]
async fn chat_rows_ignores_the_cursor_and_counts_first() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, _stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let query = InboxQuery {
        sessions: Vec::new(),
        unread_only: false,
        groups_only: false,
        label_id: None,
        archived: false,
        cursor: None,
        limit: 200,
    };
    let chat = |chat_id: &str| ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: chat_id.to_owned(),
    };
    let asked = vec![chat("15550009999@c.us")];
    let stale = InboxQuery {
        cursor: Some(Cursor {
            value: "c0:garbage".to_owned(),
        }),
        limit: 1,
        ..query.clone()
    };
    let rows = core.chat_rows(stale, asked.clone()).await;
    assert_eq!(rows.expect("the cursor doesn't count"), Vec::new());

    let many: Vec<ChatRef> = (0..201).map(|_| chat("not a chat")).collect();
    let error = core
        .chat_rows(query.clone(), many)
        .await
        .expect_err("too many");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains("200"), "{error:?}");
    let error = core
        .chat_rows(query, vec![chat("not a chat")])
        .await
        .expect_err("not a chat");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

/// Spec M3-08b, AC2 (R2): a thread's cursors are its chat's. Passed with
/// another chat, either way, one is `InvalidInput`, like a cursor of the
/// wrong kind. With its own chat it pages on as before.
#[tokio::test]
async fn a_cursor_of_another_chat_is_invalid_input() {
    use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT};

    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, _stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = |id: &str| ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: id.to_owned(),
    };
    let newest = core.messages(chat(ENGLISH_CHAT), None, Direction::Older, 1);
    let newest = within("the newest page", newest).await.expect("a page");
    let last = newest.items.last().expect("a message").clone();
    let msg = MsgRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        msg_id: last.msg_id.clone(),
    };
    let around = within("around", core.messages_around(chat(ENGLISH_CHAT), msg, 1))
        .await
        .expect("a page");
    let older = newest.older.clone().expect("an older cursor");
    let up = around.older.clone().expect("an older cursor");

    for (cursor, direction) in [
        (older.clone(), Direction::Older),
        (older.clone(), Direction::Newer),
        (up, Direction::Newer),
    ] {
        let page = core.messages(chat(ARABIC_CHAT), Some(cursor), direction, 5);
        let error = page.await.expect_err("a cursor of another chat");
        assert_eq!(error.code, ErrorCode::InvalidInput, "{direction:?}");
    }

    let page = core.messages(chat(ENGLISH_CHAT), Some(older), Direction::Older, 5);
    let page = within("an older page", page).await.expect("a page");
    assert!(!page.items.is_empty());
    assert!(
        page.items
            .iter()
            .all(|item| (item.ts, item.pk) < (last.ts, last.pk)),
        "older than the newest"
    );
    let back = page.newer.clone().expect("a newer cursor");
    let back = core.messages(chat(ENGLISH_CHAT), Some(back), Direction::Newer, 5);
    let back = within("a newer page", back).await.expect("a page");
    assert_eq!(back.items.last().map(|item| item.pk), Some(last.pk));
}

// ---- Media (spec M3-12) -------------------------------------------------------------

/// Spec M3-17 (R1, R4, R7): `ensure_avatars` fetches the chat's picture in
/// the background; the chat comes as `ChatChanged`, and its row has the
/// picture as a local file, with no key or server address anywhere. A
/// second `refresh_avatar` within 10 minutes is a `Cooldown` that says when;
/// the status chat has no picture, and a chat that isn't one is refused.
#[tokio::test]
async fn avatars_reach_dart_as_local_files_and_a_refresh_cools_down() {
    use waha_mock::seed::ENGLISH_CHAT;

    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = |id: &str| ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: id.to_owned(),
    };
    let english = chat(ENGLISH_CHAT);
    let query = InboxQuery {
        sessions: Vec::new(),
        unread_only: false,
        groups_only: false,
        label_id: None,
        archived: false,
        cursor: None,
        limit: 50,
    };

    // As the inbox does: it asks for the chats it lists.
    stream
        .first(
            "the chat is listed",
            |event| matches!(event, UiEvent::ChatChanged { chat, .. } if *chat == english),
        )
        .await;

    core.ensure_avatars(vec![english.clone()]).expect("queued");
    let row = within("the avatar", async {
        loop {
            stream
                .first(
                    "the chat",
                    |event| matches!(event, UiEvent::ChatChanged { chat, .. } if *chat == english),
                )
                .await;
            let rows = core
                .chat_rows(query.clone(), vec![english.clone()])
                .await
                .expect("rows");
            if let Some(row) = rows.into_iter().find(|row| row.avatar_path.is_some()) {
                return row;
            }
        }
    })
    .await;
    let path = row.avatar_path.clone().expect("a file");
    assert!(path.starts_with(&dir.sub("cache")), "{path}");
    assert!(std::path::Path::new(&path).is_file());
    let text = serde_json::to_string(&json_of(&row)).expect("serializes");
    let host = mock.addr().to_string();
    for secret in [DEFAULT_API_KEY, mock.base_url(), host.as_str()] {
        assert!(!text.contains(secret), "{secret} reached Dart");
    }

    within("the refresh", core.refresh_avatar(english.clone()))
        .await
        .expect("refreshes");
    let again = core
        .refresh_avatar(english.clone())
        .await
        .expect_err("cools down");
    assert_eq!(again.code, ErrorCode::Cooldown);
    let after = again.retry_after_secs.expect("says when");
    assert!((590..=600).contains(&after), "{after}");

    let status = core
        .refresh_avatar(chat("status@broadcast"))
        .await
        .expect_err("no picture");
    assert_eq!(status.code, ErrorCode::InvalidInput);
    let bad = core
        .ensure_avatars(vec![chat("not a chat")])
        .expect_err("not a chat");
    assert_eq!(bad.code, ErrorCode::InvalidInput);
}

/// Two documents of 49 bytes each in the English chat, there before the
/// server is added, and their files downloaded: the bridge, its stream read
/// up to the second file's `MediaReady`, and the chat.
async fn two_documents(dir: &TempDir, mock: &MockHandle) -> (Bridge, Stream, ChatRef) {
    use waha_mock::seed::ENGLISH_CHAT;

    use crate::dto::MediaVariant;

    let bares = ["3EB0STOR01", "3EB0STOR02"];
    let messages = bares
        .iter()
        .map(|bare| {
            let url = format!("{}/api/files/{SESSION}/{bare}.pdf", mock.base_url());
            json!({
                "id": format!("false_{ENGLISH_CHAT}_{bare}"),
                "timestamp": mock.now_ms() / 1000, "from": ENGLISH_CHAT,
                "fromMe": false, "to": ME, "body": null, "hasMedia": true,
                "media": { "url": url, "mimetype": "application/pdf", "error": null },
                "_data": {},
            })
        })
        .collect();
    mock.store_messages(SESSION, messages).expect("stores");
    let (bridge, mut stream, session) = with_mock(dir, mock).await;
    let core = bridge.core().expect("runs");
    let english = ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: ENGLISH_CHAT.to_owned(),
    };
    // The first sync stores the chat; its newest page, its messages.
    within(
        "the newest page",
        core.messages(english.clone(), None, Direction::Older, 50),
    )
    .await
    .expect("a page");
    let empty = core.storage_usage().await.expect("reads");
    assert_eq!(
        (empty.media_files, empty.media_bytes, empty.cap_bytes),
        (0, 0, 2 * 1024 * 1024 * 1024)
    );
    assert!(empty.db_bytes > 0, "store.db is there");
    let mut last = None;
    for bare in bares {
        let msg = MsgRef {
            server_id: session.server_id.clone(),
            session: session.name.clone(),
            msg_id: format!("false_{ENGLISH_CHAT}_{bare}"),
        };
        within(
            "ensure_media",
            core.ensure_media(msg.clone(), MediaVariant::Original),
        )
        .await
        .expect("the file is here");
        last = Some(msg);
    }
    let last = last.expect("two");
    // What the downloads told: an event after it comes from what follows.
    stream
        .until(
            "the second file",
            |event| matches!(event, UiEvent::MediaReady { msg, .. } if *msg == last),
        )
        .await;
    let full = core.storage_usage().await.expect("reads");
    assert_eq!((full.media_files, full.media_bytes), (2, 98));
    (bridge, stream, english)
}

/// Whether `event` tells that `chat`'s messages changed, too many to tell
/// one by one: read them all again.
fn all_changed(event: &UiEvent, chat: &ChatRef) -> bool {
    matches!(event, UiEvent::MessagesChanged { chat: changed, pks } if changed == chat && pks.is_empty())
}

/// Spec M3-13 (R1, R4): the usage counts the media cache against its limit,
/// and the database; a lower limit evicts before `set_setting` returns, and
/// the chat whose message lost its file comes as `MessagesChanged` with an
/// empty list.
#[tokio::test]
async fn a_lower_limit_evicts_before_set_setting_returns() {
    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, english) = two_documents(&dir, &mock).await;
    let core = bridge.core().expect("runs");

    within(
        "the new limit",
        core.set_setting("storage.media_cache_max_bytes".to_owned(), "50".to_owned()),
    )
    .await
    .expect("stores");

    let trimmed = core.storage_usage().await.expect("reads");
    assert_eq!(
        (trimmed.media_files, trimmed.media_bytes, trimmed.cap_bytes),
        (1, 49, 50)
    );
    stream
        .first("the thread changed", |event| all_changed(event, &english))
        .await;
}

/// Spec M3-13 (R6, review M1): clearing frees every file and says how much,
/// and the chat whose messages lost their files comes as `MessagesChanged`
/// with an empty list, after the clear.
#[tokio::test]
async fn clearing_the_cache_tells_dart_each_chat_whose_files_went() {
    use crate::dto::ClearResultDto;

    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, mut stream, english) = two_documents(&dir, &mock).await;
    let core = bridge.core().expect("runs");

    let cleared = within("the clear", core.clear_media_cache())
        .await
        .expect("clears");

    assert_eq!(
        cleared,
        ClearResultDto {
            freed_bytes: 98,
            skipped_files: 0
        }
    );
    let after = core.storage_usage().await.expect("reads");
    assert_eq!((after.media_files, after.media_bytes), (0, 0));
    stream
        .first("the thread changed", |event| all_changed(event, &english))
        .await;
}

/// Spec M3-12 (R8, R10, R11): a message's media reaches Dart as a file in
/// the app's cache folder, with `MediaReady` for it and its thumbnail, and
/// never as a URL. What isn't there, or isn't one, has its error.
#[tokio::test]
async fn media_reaches_dart_as_local_files() {
    use waha_mock::seed::ENGLISH_CHAT;

    use crate::dto::{MediaVariant, MessageKindDto};

    let mock = mock().await;
    let bare = "3EB0BRIDGE01";
    let msg_id = format!("false_{ENGLISH_CHAT}_{bare}");
    // There before the server is added: the first sync stores it, without
    // its media.
    let url = format!("{}/api/files/{SESSION}/{bare}.jpeg", mock.base_url());
    mock.store_messages(
        SESSION,
        vec![json!({
            "id": msg_id, "timestamp": mock.now_ms() / 1000, "from": ENGLISH_CHAT,
            "fromMe": false, "to": ME, "body": null, "hasMedia": true,
            "media": { "url": url, "mimetype": "image/jpeg", "error": null }, "_data": {},
        })],
    )
    .expect("stores");
    let dir = TempDir::new();
    let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: ENGLISH_CHAT.to_owned(),
    };
    let page = within(
        "the newest page",
        core.messages(chat, None, Direction::Older, 50),
    )
    .await
    .expect("a page");
    let shown = page
        .items
        .iter()
        .find(|item| item.msg_id == msg_id)
        .expect("the message is stored");
    assert_eq!(shown.kind, MessageKindDto::Image);
    let msg = MsgRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        msg_id: msg_id.clone(),
    };

    let cache = dir.sub("cache");
    let mut told = Vec::new();
    for variant in [MediaVariant::Original, MediaVariant::Thumb] {
        let file = within("ensure_media", core.ensure_media(msg.clone(), variant))
            .await
            .expect("the file is here");
        assert!(file.path.starts_with(&cache), "{}", file.path);
        assert!(std::path::Path::new(&file.path).is_file());
        assert_eq!((file.width, file.height), (Some(64), Some(64)));
        let ready = stream
            .first("MediaReady", |event| {
                matches!(event, UiEvent::MediaReady { msg: m, variant: v, .. }
                    if *m == msg && *v == variant)
            })
            .await;
        assert_eq!(
            ready,
            UiEvent::MediaReady {
                msg: msg.clone(),
                variant,
                path: file.path.clone(),
                width: Some(64),
                height: Some(64),
            }
        );
        told.push(json_of(&file));
        told.push(json_of(&ready));
    }
    let text = serde_json::to_string(&told).expect("serializes");
    let host = mock.addr().to_string();
    for secret in [
        DEFAULT_API_KEY,
        mock.base_url(),
        host.as_str(),
        "/api/files/",
    ] {
        assert!(!text.contains(secret), "{secret} reached Dart");
    }

    let missing = MsgRef {
        msg_id: format!("false_{ENGLISH_CHAT}_NOPE"),
        ..msg.clone()
    };
    let error = core
        .ensure_media(missing, MediaVariant::Original)
        .await
        .expect_err("not stored");
    assert_eq!(error.code, ErrorCode::NotCached);
    let garbage = MsgRef {
        msg_id: "NOPE".to_owned(),
        ..msg
    };
    let error = core
        .ensure_media(garbage, MediaVariant::Original)
        .await
        .expect_err("not an id");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}

// ---- Groups (spec M3-22) -----------------------------------------------------------

/// The group's details once its refresh has ended: it reads them again each
/// time the group's chat comes, until nothing runs.
async fn refreshed_group(core: &Core, stream: &mut Stream, group: &ChatRef) -> GroupInfoDto {
    within("the refresh", async {
        loop {
            let info = core.group_info(group.clone()).await.expect("details");
            if !info.loading {
                return info;
            }
            stream
                .first(
                    "the group's chat",
                    |event| matches!(event, UiEvent::ChatChanged { chat, .. } if chat == group),
                )
                .await;
        }
    })
    .await
}

/// AC1 (R1, R2, R3): on every engine the mock runs, through the bridge
/// functions: the group opens with nothing and a refresh under way; then
/// its details are what the engine's adapter read (a snapshot each), its
/// members are stored, and the `pn` of a member known by `@lid` is learned
/// as the same person.
#[tokio::test]
async fn group_details_come_through_the_bridge_on_every_engine() {
    use waha_mock::Engine;
    use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, MEMBER, MEMBER_LID};

    for engine in [Engine::Webjs, Engine::Wpp, Engine::Noweb, Engine::Gows] {
        let config = MockConfig {
            engine,
            ..MockConfig::default()
        };
        let mock = MockServer::start(config).await.expect("the mock starts");
        let dir = TempDir::new();
        let (bridge, mut stream, session) = with_mock(&dir, &mock).await;
        let core = bridge.core().expect("runs");
        let group = ChatRef {
            server_id: session.server_id.clone(),
            session: session.name.clone(),
            chat_id: GROUP_CHAT.to_owned(),
        };
        // The drawer opens from the group's thread, so its chat is stored:
        // a message in it stores it on every engine, also on NOWEB, whose
        // chats the core can't list without its store.
        let said = json!({
            "id": format!("false_{GROUP_CHAT}_3EB0GROUPHELLO01_{MEMBER}"),
            "timestamp": mock.now_ms() / 1000,
            "from": GROUP_CHAT, "fromMe": false, "to": ME, "participant": MEMBER,
            "body": "hello", "hasMedia": false, "_data": {},
        });
        mock.emit(SESSION, "message.any", said).expect("emits");
        stream
            .first(
                "the group's chat",
                |event| matches!(event, UiEvent::ChatChanged { chat, .. } if *chat == group),
            )
            .await;

        let first = core.group_info(group.clone()).await.expect("details");
        assert!(first.loading, "{engine}: nothing is cached yet");
        assert_eq!(first.subject, None, "{engine}");
        let info = refreshed_group(core, &mut stream, &group).await;
        // The admin's direct chat is the English one, which the first sync
        // stores: on every engine but NOWEB, whose chats the core can't list
        // without its store.
        if engine != Engine::Noweb {
            let english = ChatRef {
                chat_id: ENGLISH_CHAT.to_owned(),
                ..group.clone()
            };
            let query = InboxQuery {
                sessions: Vec::new(),
                unread_only: false,
                groups_only: false,
                label_id: None,
                archived: false,
                cursor: None,
                limit: 50,
            };
            within("the English chat", async {
                loop {
                    let rows = core.chat_rows(query.clone(), vec![english.clone()]).await;
                    if !rows.expect("rows").is_empty() {
                        return;
                    }
                    stream
                        .first("a chat", |event| {
                            matches!(event, UiEvent::ChatChanged { .. })
                        })
                        .await;
                }
            })
            .await;
        }
        let page = core
            .group_participants(group.clone(), String::new(), None, 50)
            .await
            .expect("members");
        assert_eq!(page.total, 4, "{engine}: the members are stored");
        let shown = json!({ "info": json_of(&info), "members": json_of(&page) });
        let text = serde_json::to_string_pretty(&shown)
            .expect("serializes")
            .replace(&session.server_id, "<server>");
        insta::assert_snapshot!(format!("group_details_{}", engine.as_str()), text);

        let db = rusqlite::Connection::open(dir.0.join("data").join("store.db")).expect("opens");
        let learned: String = db
            .query_row(
                "SELECT chat_id FROM chat_aliases WHERE alias_id = ?1",
                [MEMBER_LID],
                |row| row.get(0),
            )
            .expect("the pair is learned");
        assert_eq!(learned, MEMBER, "{engine}");
    }
}

/// R1: only a group has details, and a members cursor is for its own
/// chat.
#[tokio::test]
async fn group_calls_refuse_what_is_not_theirs() {
    use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT};

    let mock = mock().await;
    let dir = TempDir::new();
    let (bridge, _stream, session) = with_mock(&dir, &mock).await;
    let core = bridge.core().expect("runs");
    let chat = |id: &str| ChatRef {
        server_id: session.server_id.clone(),
        session: session.name.clone(),
        chat_id: id.to_owned(),
    };
    let direct = core
        .group_info(chat(ENGLISH_CHAT))
        .await
        .expect_err("not a group");
    assert_eq!(direct.code, ErrorCode::InvalidInput);
    let stranger = Cursor {
        value: "p1:0:someone else".to_owned(),
    };
    let wrong = core
        .group_participants(chat(GROUP_CHAT), String::new(), Some(stranger), 10)
        .await
        .expect_err("another chat's cursor");
    assert_eq!(wrong.code, ErrorCode::InvalidInput);
}
