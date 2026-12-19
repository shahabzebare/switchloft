//! The fixture recorder against `waha-mock` over real sockets (spec M3-01,
//! AC2 and AC3). Every file goes to a temporary folder: nothing here may look
//! like a real capture in the repository.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, LID_CHAT, ME, SESSION, STOPPED_SESSION};
use waha_mock::{Fault, MockConfig, MockHandle, MockServer};
use waha_types::Engine;
use waha_ws::recorder::{
    BlockList, Progress, RecorderConfig, RecorderError, Refusal, SAMPLES_PER_KIND, Summary, record,
};
use waha_ws::{ApiKey, DEFAULT_EVENTS};

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

/// A key no other text in the mock contains.
const KEY: &str = "k3y-for-the-recorder-tests";

/// Milliseconds in a day.
const DAY_MS: i64 = 86_400_000;

async fn mock() -> MockHandle {
    MockServer::start(MockConfig {
        api_key: KEY.to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts")
}

/// An empty folder for one test, removed at the end.
struct Out(PathBuf);

impl Out {
    fn new(test: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("recorder-{test}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("the folder");
        Self(path)
    }

    /// Every file under `<out>/gows`, as `(path with '/', text)`.
    fn files(&self) -> Vec<(String, String)> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, String)>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    walk(root, &path, out);
                } else {
                    let name = path
                        .strip_prefix(root)
                        .expect("under the root")
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect::<Vec<_>>()
                        .join("/");
                    out.push((name, std::fs::read_to_string(&path).expect("text")));
                }
            }
        }
        let root = self.0.join("gows");
        let mut out = Vec::new();
        walk(&root, &root, &mut out);
        out.sort();
        out
    }

    fn names(&self) -> Vec<String> {
        self.files().into_iter().map(|(name, _)| name).collect()
    }

    fn json(&self, name: &str) -> Value {
        let path = self.0.join("gows").join(name);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_str(&text).expect("JSON")
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn config(mock: &MockHandle, out: &Out) -> RecorderConfig {
    RecorderConfig {
        server: mock.base_url().to_owned(),
        api_key: ApiKey::new(KEY),
        engine: Engine::Gows,
        session: None,
        out: out.0.clone(),
        rest: false,
        block_list: BlockList::default(),
    }
}

/// A recorder running in its own task.
struct Run {
    progress: mpsc::UnboundedReceiver<Progress>,
    stop: oneshot::Sender<()>,
    task: JoinHandle<Result<Summary, RecorderError>>,
}

impl Run {
    /// Starts it and waits until its socket is open.
    async fn connected(config: RecorderConfig) -> Self {
        let mut run = Self::start(config);
        assert_eq!(run.next().await, Progress::Connected);
        run
    }

    fn start(config: RecorderConfig) -> Self {
        let (sender, progress) = mpsc::unbounded_channel();
        let (stop, stopped) = oneshot::channel();
        let task = tokio::spawn(async move {
            let stop = async {
                let _ = stopped.await;
            };
            record(config, stop, move |step| {
                let _ = sender.send(step);
            })
            .await
        });
        Self {
            progress,
            stop,
            task,
        }
    }

    async fn next(&mut self) -> Progress {
        timeout(WAIT, self.progress.recv())
            .await
            .expect("a step in time")
            .expect("the recorder is still running")
    }

    /// The next step must be a saved file; returns its name.
    async fn saved(&mut self) -> String {
        match self.next().await {
            Progress::Saved { file } => file,
            other => panic!("expected a saved file, got {other:?}"),
        }
    }

    /// Stops it and returns the remaining steps and the result.
    async fn finish(mut self) -> (Vec<Progress>, Result<Summary, RecorderError>) {
        let _ = self.stop.send(());
        let result = timeout(WAIT, self.task)
            .await
            .expect("the recorder ends in time")
            .expect("no panic");
        let mut rest = Vec::new();
        while let Some(step) = self.progress.recv().await {
            rest.push(step);
        }
        (rest, result)
    }
}

fn text_message(n: u32, body: &str) -> Value {
    json!({
        "id": format!("false_{ENGLISH_CHAT}_3EB00000000000AAA{n:03}"), "timestamp": 1_767_225_643,
        "from": ENGLISH_CHAT, "fromMe": false, "to": ME, "participant": null, "body": body,
        "hasMedia": false, "media": null, "ack": 2, "ackName": "DEVICE", "replyTo": null, "_data": {},
    })
}

/// A group message by the English chat's contact under their LID, with fields
/// nobody has documented.
fn group_message() -> Value {
    json!({
        "id": format!("false_{GROUP_CHAT}_3EB00000000000BBB001_{LID_CHAT}"), "timestamp": 1_767_225_650,
        "from": GROUP_CHAT, "fromMe": false, "to": ME, "participant": LID_CHAT,
        "body": "Lunch with Alex, @11111111111?", "hasMedia": false, "media": null, "ack": 2,
        "ackName": "DEVICE", "replyTo": null, "newField": "Alex's number is 22222222222",
        "_data": { "Info": { "SenderAlt": "22222222222:3@s.whatsapp.net", "PushName": "Alex Rivera", "ServerID": 105 } },
    })
}

fn status(status: &str) -> Value {
    json!({ "name": SESSION, "status": status, "statuses": [], "data": null })
}

/// Everything in the mock's seed and in the events above that stands for
/// personal data.
const PERSONAL: [&str; 12] = [
    KEY,
    "11111111111",
    "22222222222",
    "33333333333",
    "120363000000000001",
    "100000000000022",
    "Alex",
    "Rivera",
    "ليلى",
    "Switchloft",
    "Lunch",
    "127.0.0.1",
];

/// AC2 (R1, R2, R4): the folder layout, the manifest, and the calls behind
/// them; and no file holds anything personal.
#[tokio::test]
async fn a_run_writes_events_rest_responses_and_the_manifest() {
    let mock = mock().await;
    let out = Out::new("layout");
    let mut run = Run::connected(RecorderConfig {
        rest: true,
        ..config(&mock, &out)
    })
    .await;
    for (event, payload) in [
        ("message.any", text_message(1, "Hi Alex")),
        ("message.any", group_message()),
        ("session.status", status("WORKING")),
    ] {
        mock.emit(SESSION, event, payload).expect("emit");
    }
    // The manifest comes first, so a run that breaks off leaves a folder that
    // `just check-fixtures` looks at.
    assert_eq!(run.saved().await, "manifest.json");
    for expected in [
        "events/message.any/001.json",
        "events/message.any/002.json",
        "events/session.status/001.json",
    ] {
        assert_eq!(run.saved().await, expected);
    }
    let (_, result) = run.finish().await;
    let summary = result.expect("the run succeeds");
    assert_eq!(
        out.names(),
        [
            "events/message.any/001.json",
            "events/message.any/002.json",
            "events/session.status/001.json",
            "manifest.json",
            "rest/chats-overview.json",
            "rest/contacts-all.json",
            "rest/group-participants-v2.json",
            "rest/group.json",
            "rest/lids.json",
            "rest/messages-direct.json",
            "rest/messages-group.json",
        ]
    );
    assert_eq!((summary.saved, summary.refused), (11, 0));
    let manifest = out.json("manifest.json");
    let captured = manifest["captured"].as_str().expect("a date").to_owned();
    assert_eq!(
        manifest,
        json!({ "engine": "GOWS", "version": "2026.10.1", "tier": "CORE", "captured": captured })
    );
    check_times_moved(&out, mock.now_ms(), &captured);
    for (name, text) in out.files() {
        assert!(text.ends_with("}\n") || text.ends_with("]\n"), "{name}");
        for personal in PERSONAL {
            assert!(
                !text.contains(personal),
                "{name} holds {personal:?}: {text}"
            );
        }
    }
    check_rest_requests(&mock);
    check_one_id_map(&out);
}

/// The run moved every time back by one shift of 400 to 4,000 days, drawn
/// from the operating system when it started, and the capture date with
/// them. Whatever the shift, no real time is left.
fn check_times_moved(out: &Out, now_ms: i64, captured: &str) {
    let event = out.json("events/message.any/001.json");
    let moved_ms = event["timestamp"].as_i64().expect("a time");
    let by = now_ms - moved_ms;
    assert_eq!(by % 1000, 0, "a whole number of seconds: {by}");
    assert!(
        (400 * DAY_MS..4_000 * DAY_MS).contains(&by),
        "moved by {by} ms"
    );
    assert_eq!(
        event["payload"]["timestamp"],
        json!(1_767_225_643 - by / 1000)
    );
    assert_eq!(
        days_since_1970(captured),
        moved_ms.div_euclid(DAY_MS),
        "{captured}"
    );
    for (name, text) in out.files() {
        for real in ["1767225643", "1767225650", &now_ms.to_string()] {
            assert!(!text.contains(real), "{name} holds the real time {real}");
        }
    }
}

/// The days from 1970-01-01 to `date`, a `YYYY-MM-DD` in the Gregorian
/// calendar (H. Hinnant's `days_from_civil`).
fn days_since_1970(date: &str) -> i64 {
    let parts: Vec<i64> = date
        .split('-')
        .map(|part| part.parse().expect("a number"))
        .collect();
    let [year, month, day] = parts[..] else {
        panic!("{date} is no date");
    };
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_from_march = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * month_from_march + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[test]
fn days_since_1970_counts_calendar_days() {
    for (date, days) in [
        ("1970-01-01", 0),
        ("2000-02-29", 11_016),
        ("2026-01-01", 20_454),
    ] {
        assert_eq!(days_since_1970(date), days, "{date}");
    }
}

/// R1 and R2: one socket with `session=*` and the Plan §4.4 events, then
/// exactly the documented calls, with the key in no URL.
fn check_rest_requests(mock: &MockHandle) {
    let requests = mock.requests();
    let sockets: Vec<_> = requests.iter().filter(|r| r.path == "/ws").collect();
    assert_eq!(sockets.len(), 1);
    assert_eq!(sockets[0].query[1], ("session".to_owned(), "*".to_owned()));
    let events: Vec<&str> = sockets[0].query[2..]
        .iter()
        .map(|(_, value)| value.as_str())
        .collect();
    assert_eq!(events, DEFAULT_EVENTS.to_vec());
    let calls: Vec<(String, Vec<String>)> = requests
        .iter()
        .filter(|request| request.path != "/ws")
        .map(|request| {
            assert_eq!(
                (request.method.as_str(), request.status),
                ("GET", Some(200))
            );
            let query = request.query.iter().map(|(k, v)| format!("{k}={v}"));
            (request.path.clone(), query.collect())
        })
        .collect();
    let group = GROUP_CHAT.replace('@', "%40");
    let messages = ["limit=20", "downloadMedia=false", "merge=true"];
    let direct = calls
        .iter()
        .map(|(path, _)| path.as_str())
        .find(|path| path.ends_with("/messages") && !path.contains("g.us"))
        .expect("a direct chat's messages");
    let expected: BTreeSet<(String, Vec<String>)> = [
        (
            "/api/default/chats/overview".to_owned(),
            &["limit=20", "merge=true"][..],
        ),
        (direct.to_owned(), &messages),
        (format!("/api/default/chats/{group}/messages"), &messages),
        (format!("/api/default/groups/{group}"), &[]),
        (format!("/api/default/groups/{group}/participants/v2"), &[]),
        (
            "/api/contacts/all".to_owned(),
            &["session=default", "limit=20"],
        ),
        ("/api/default/lids".to_owned(), &["limit=20"]),
    ]
    .into_iter()
    .map(|(path, query)| (path, query.iter().map(|&q| q.to_owned()).collect()))
    .collect();
    assert_eq!(calls.len(), expected.len(), "{calls:?}");
    assert_eq!(calls.into_iter().collect::<BTreeSet<_>>(), expected);
}

/// R3: one map for the whole run. The sender's LID in the event, in the
/// group's members and in the LID list is one fake number, and so is the
/// phone number behind it.
fn check_one_id_map(out: &Out) {
    let event = out.json("events/message.any/002.json");
    let sender = event["payload"]["participant"]
        .as_str()
        .expect("a LID")
        .to_owned();
    assert!(
        sender.starts_with("000") && sender.ends_with("@lid"),
        "{sender}"
    );
    let pairs = out.json("rest/lids.json");
    let pn = pairs
        .as_array()
        .expect("a list")
        .iter()
        .find(|pair| pair["lid"] == json!(sender))
        .expect("the sender's pair")["pn"]
        .as_str()
        .expect("a phone id")
        .to_owned();
    let members = out.json("rest/group-participants-v2.json");
    assert!(
        members
            .as_array()
            .expect("a list")
            .iter()
            .any(|m| m["id"] == json!(sender) && m["pn"] == json!(pn)),
        "{members}"
    );
    let digits = pn.trim_end_matches("@c.us");
    assert_eq!(
        event["payload"]["_data"]["Info"]["SenderAlt"],
        json!(format!("{digits}:3@s.whatsapp.net"))
    );
    let note = event["payload"]["newField"]
        .as_str()
        .expect("the new field is kept");
    assert!(note.contains(digits), "{note}");
    let me = event["me"]["id"]
        .as_str()
        .expect("me")
        .trim_end_matches("@c.us")
        .to_owned();
    let body = event["payload"]["body"].as_str().expect("a body");
    assert!(body.contains(&format!("@{me}")), "{body}");
}

/// R1: at most five samples per event and message kind.
#[tokio::test]
async fn at_most_five_samples_of_one_kind_are_kept() {
    let mock = mock().await;
    let out = Out::new("cap");
    let mut run = Run::connected(config(&mock, &out)).await;
    for n in 0..8 {
        mock.emit(SESSION, "message.any", text_message(n, "Hi"))
            .expect("emit");
    }
    let mut image = text_message(8, "");
    image["hasMedia"] = json!(true);
    image["media"] =
        json!({ "url": null, "mimetype": "image/jpeg", "filename": null, "error": null });
    mock.emit(SESSION, "message.any", image).expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    for n in 1..=SAMPLES_PER_KIND + 1 {
        assert_eq!(run.saved().await, format!("events/message.any/{n:03}.json"));
    }
    let (rest, result) = run.finish().await;
    assert_eq!(rest, [], "nothing after the image");
    assert_eq!(result.expect("succeeds").saved, SAMPLES_PER_KIND + 2);
    assert_eq!(
        out.json("events/message.any/006.json")["payload"]["media"]["mimetype"],
        json!("image/jpeg")
    );
}

/// R4: the folder of one engine holds only that engine's envelopes.
#[tokio::test]
async fn envelopes_of_another_engine_are_not_saved() {
    let mock = mock().await;
    let out = Out::new("engine");
    let mut run = Run::connected(RecorderConfig {
        engine: Engine::Noweb,
        rest: true,
        ..config(&mock, &out)
    })
    .await;
    mock.emit(SESSION, "session.status", status("WORKING"))
        .expect("emit");
    assert_eq!(
        run.next().await,
        Progress::OtherEngine {
            engine: Engine::Gows
        }
    );
    let (_, result) = run.finish().await;
    assert!(matches!(result, Err(RecorderError::NoEvents)), "{result:?}");
    assert!(!out.0.join("noweb").exists() && !out.0.join("gows").exists());
    assert!(
        mock.requests().iter().all(|request| request.path == "/ws"),
        "no REST call for a server of another engine"
    );
}

/// `--session` keeps other people's sessions on the same server out.
#[tokio::test]
async fn only_the_chosen_sessions_events_are_saved() {
    let mock = mock().await;
    let out = Out::new("session");
    let mut run = Run::connected(RecorderConfig {
        session: Some(SESSION.to_owned()),
        ..config(&mock, &out)
    })
    .await;
    mock.emit(STOPPED_SESSION, "session.status", status("STARTING"))
        .expect("emit");
    mock.emit(SESSION, "session.status", status("WORKING"))
        .expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    assert_eq!(run.saved().await, "events/session.status/001.json");
    let (_, result) = run.finish().await;
    assert_eq!(result.expect("succeeds").saved, 2);
    let saved = out.json("events/session.status/001.json");
    assert_eq!(saved["payload"]["status"], json!("WORKING"));
}

/// Two runs would give one number two fakes and two numbers one fake.
#[tokio::test]
async fn a_folder_with_a_capture_is_never_mixed_with_a_new_one() {
    let mock = mock().await;
    for leftover in ["manifest.json", "events", "rest"] {
        let out = Out::new(&format!("again-{leftover}"));
        std::fs::create_dir_all(out.0.join("gows").join(leftover)).expect("a leftover");
        let (_, result) = Run::start(config(&mock, &out)).finish().await;
        assert!(
            matches!(result, Err(RecorderError::AlreadyRecorded(_))),
            "{leftover}: {result:?}"
        );
    }
    assert!(mock.requests().is_empty(), "refused before any request");
}

/// R5: a file with a listed number is not written, and the run goes on.
#[tokio::test]
async fn a_file_with_a_blocked_number_is_refused() {
    let mock = mock().await;
    // Past 2033 no number is a time, so the times of the envelopes become 0.
    // Moved by the run's random shift, one could hold the listed digits.
    mock.advance_clock(Duration::from_secs(10 * 365 * 86_400));
    let out = Out::new("blocked");
    let mut run = Run::connected(RecorderConfig {
        // A small number, which scrubbing keeps as it is.
        block_list: BlockList::parse("54321").expect("a list"),
        ..config(&mock, &out)
    })
    .await;
    let mut message = text_message(1, "Hi");
    message["_data"] = json!({ "color": 54_321 });
    mock.emit(SESSION, "message.any", message).expect("emit");
    mock.emit(SESSION, "session.status", status("WORKING"))
        .expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    assert_eq!(
        run.next().await,
        Progress::Refused {
            file: "events/message.any/001.json".to_owned(),
            why: Refusal::BlockedNumber
        }
    );
    assert_eq!(run.saved().await, "events/session.status/001.json");
    let (_, result) = run.finish().await;
    assert_eq!(result.expect("the run goes on").refused, 1);
    assert_eq!(
        out.names(),
        ["events/session.status/001.json", "manifest.json"]
    );
}

/// R3: a file that still holds the API key is not written. Here the key is a
/// word that fixtures keep.
#[tokio::test]
async fn a_file_with_the_api_key_is_refused() {
    let mock = MockServer::start(MockConfig {
        api_key: "SCAN_QR_CODE".to_owned(),
        ..MockConfig::default()
    })
    .await
    .expect("the mock starts");
    let out = Out::new("key");
    let mut run = Run::connected(RecorderConfig {
        api_key: ApiKey::new("SCAN_QR_CODE"),
        ..config(&mock, &out)
    })
    .await;
    mock.emit(SESSION, "session.status", status("SCAN_QR_CODE"))
        .expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    assert_eq!(
        run.next().await,
        Progress::Refused {
            file: "events/session.status/001.json".to_owned(),
            why: Refusal::ApiKey
        }
    );
    let (_, result) = run.finish().await;
    assert_eq!(result.expect("the run goes on").refused, 1);
}

#[tokio::test]
async fn a_wrong_key_ends_the_run() {
    let mock = mock().await;
    let out = Out::new("unauthorized");
    let mut run = Run::start(RecorderConfig {
        api_key: ApiKey::new("wrong"),
        ..config(&mock, &out)
    });
    let result = timeout(WAIT, &mut run.task)
        .await
        .expect("ends by itself")
        .expect("no panic");
    assert!(
        matches!(result, Err(RecorderError::Unauthorized)),
        "{result:?}"
    );
}

/// R2: an endpoint this engine doesn't have costs its own file only, and the
/// reason names no chat.
#[tokio::test]
async fn a_failing_rest_call_is_reported_and_the_others_are_recorded() {
    let mock = mock().await;
    let out = Out::new("rest-error");
    mock.fault("/api/{session}/lids", Fault::status(501))
        .expect("fault");
    mock.fault("/api/{session}/groups/{id}", Fault::status(404))
        .expect("fault");
    let mut run = Run::connected(RecorderConfig {
        rest: true,
        ..config(&mock, &out)
    })
    .await;
    mock.emit(SESSION, "session.status", status("WORKING"))
        .expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    let (steps, result) = run.finish().await;
    result.expect("the run succeeds");
    for (file, why) in [
        ("rest/lids.json", "HTTP 501"),
        ("rest/group.json", "HTTP 404"),
    ] {
        let expected = Progress::NotRecorded {
            file: file.to_owned(),
            why: why.to_owned(),
        };
        assert!(steps.contains(&expected), "{expected:?} in {steps:?}");
        assert!(!out.names().contains(&file.to_owned()));
    }
    assert!(out.names().contains(&"rest/messages-group.json".to_owned()));
}

/// The client reconnects by itself, so a long capture survives a drop.
#[tokio::test]
async fn a_capture_goes_on_after_the_socket_drops() {
    let mock = mock().await;
    let out = Out::new("drop");
    let mut run = Run::connected(config(&mock, &out)).await;
    mock.emit(SESSION, "session.status", status("WORKING"))
        .expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    assert_eq!(run.saved().await, "events/session.status/001.json");
    mock.drop_sockets();
    assert!(matches!(run.next().await, Progress::Disconnected { .. }));
    assert_eq!(run.next().await, Progress::Connected);
    mock.emit(SESSION, "session.status", status("STARTING"))
        .expect("emit");
    assert_eq!(run.saved().await, "events/session.status/002.json");
    let (_, result) = run.finish().await;
    assert_eq!(result.expect("succeeds").saved, 3);
}

/// AC3: `just check-fixtures` passes on what the recorder writes and fails
/// once a real-looking number is planted in it. The script is POSIX `sh`;
/// CI runs it on Linux.
#[cfg(unix)]
#[tokio::test]
async fn the_scrub_check_passes_on_recorded_files_and_fails_on_a_planted_number() {
    let mock = mock().await;
    let out = Out::new("check");
    let mut run = Run::connected(RecorderConfig {
        rest: true,
        ..config(&mock, &out)
    })
    .await;
    mock.emit(SESSION, "message.any", group_message())
        .expect("emit");
    assert_eq!(run.saved().await, "manifest.json");
    assert_eq!(run.saved().await, "events/message.any/001.json");
    run.finish().await.1.expect("the run succeeds");

    let script =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/checks/check-fixtures.sh");
    let check = || {
        std::process::Command::new("sh")
            .arg(&script)
            .arg(&out.0)
            .output()
            .expect("sh runs")
    };
    let clean = check();
    let printed = String::from_utf8_lossy(&clean.stdout).into_owned();
    assert!(clean.status.success(), "{printed}");
    assert!(
        printed.contains("1 recorder folder"),
        "it looked at the folder: {printed}"
    );

    let planted = out.0.join("gows/rest/lids.json");
    let text = std::fs::read_to_string(&planted).expect("the file");
    std::fs::write(&planted, text.replacen("\"00000000", "\"12025550", 1)).expect("planted");
    let dirty = check();
    let printed = String::from_utf8_lossy(&dirty.stdout).into_owned();
    assert_eq!(dirty.status.code(), Some(1), "{printed}");
    assert!(printed.contains("rest/lids.json"), "{printed}");
    assert!(
        !printed.contains("12025550"),
        "the number is not printed: {printed}"
    );
}
