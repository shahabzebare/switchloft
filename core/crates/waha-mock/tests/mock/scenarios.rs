//! The named scenarios on the mock clock, and the `session.status` envelopes
//! they send (spec M2-01: R8, R9, R13, AC2).

use std::fs;
use std::time::Duration;

use serde_json::{Value, json};
use waha_mock::seed::{ME, SESSION, STOPPED_SESSION};
use waha_mock::{Duplicates, Engine, Failure, MockConfig, MockError, MockHandle, Scenario};
use waha_types::{SessionStatusBody, StatusData};

use crate::common::{
    ENGINES, KEY, StatusFeed, call, get, keys, next_event, post_json, repo_root, start,
    start_engine, start_with, text, ws,
};

const MINUTE: Duration = Duration::from_secs(60);

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

async fn post(mock: &MockHandle, path: &str, body: Value) {
    let (status, answer) = call(mock, "POST", path, Some(&body)).await;
    assert_eq!(status, 201, "{path}: {answer}");
}

/// Plays `scenario` to its end on the seeded session and returns every
/// envelope. The steps a user takes are taken here.
async fn play(mock: &MockHandle, scenario: Scenario) -> Vec<Value> {
    let mut feed = StatusFeed::open(mock).await;
    mock.start_scenario(SESSION, scenario).expect("plays");
    match scenario {
        Scenario::PhoneCode => {
            let body = json!({ "phoneNumber": "12132132130" });
            post(mock, "/api/default/auth/request-code", body).await;
        }
        Scenario::Passkey => {
            mock.advance_clock(secs(5));
            post(
                mock,
                "/api/default/auth/passkey",
                json!({ "id": "AX8bTgH2" }),
            )
            .await;
            mock.advance_clock(secs(5));
            post(mock, "/api/default/auth/passkey/confirm", json!({})).await;
        }
        _ => {}
    }
    mock.advance_clock(secs(3600));
    feed.drain(mock).await
}

/// One envelope per line, with sorted keys, so a snapshot reads as a timeline
/// and doesn't depend on serde_json's `preserve_order` feature.
fn lines(envelopes: &[Value]) -> String {
    envelopes
        .iter()
        .map(|envelope| {
            let mut envelope = envelope.clone();
            envelope.sort_all_objects();
            format!("{envelope}\n")
        })
        .collect()
}

/// `(status, seconds since the first envelope)` of each envelope.
fn timeline(envelopes: &[Value]) -> Vec<(String, i64)> {
    let at = |envelope: &Value| envelope["timestamp"].as_i64().expect("a timestamp");
    let first = envelopes.first().map_or(0, at);
    envelopes
        .iter()
        .map(|envelope| {
            (
                text(&envelope["payload"]["status"]),
                (at(envelope) - first) / 1000,
            )
        })
        .collect()
}

fn expected(timeline: &[(&str, i64)]) -> Vec<(String, i64)> {
    timeline
        .iter()
        .map(|(status, at)| ((*status).to_owned(), *at))
        .collect()
}

// ---- AC2: a snapshot per scenario ---------------------------------------------

#[tokio::test]
async fn every_scenario_sends_the_envelopes_in_its_snapshot() {
    for scenario in Scenario::ALL {
        let envelopes = play(&start().await, scenario).await;
        let name = scenario.to_string().replace(':', "_");
        insta::assert_snapshot!(name, lines(&envelopes));
    }
}

// ---- R8: the envelope -----------------------------------------------------------

#[tokio::test]
async fn a_status_envelope_has_every_field() {
    let mock = start().await;
    let envelopes = play(&mock, Scenario::QrSuccess).await;
    assert_eq!(envelopes.len(), 4);
    let (_, version) = get(&mock, "/api/server/version").await;
    for envelope in &envelopes {
        assert_eq!(
            keys(envelope),
            [
                "engine",
                "environment",
                "event",
                "id",
                "me",
                "metadata",
                "payload",
                "session",
                "timestamp"
            ]
        );
        assert_eq!(
            keys(&envelope["payload"]),
            ["data", "name", "status", "statuses"]
        );
        let id = text(&envelope["id"]);
        assert!(id.starts_with("evt_") && id.len() == 30, "{id}");
        assert_eq!(envelope["event"], "session.status");
        assert_eq!(envelope["session"], SESSION);
        assert_eq!(envelope["payload"]["name"], SESSION);
        assert_eq!(envelope["engine"], "GOWS");
        assert_eq!(envelope["environment"], version);
        assert_eq!(
            envelope["metadata"],
            json!({ "switchloft.seed": "builtin" })
        );
        let working = envelope["payload"]["status"] == "WORKING";
        assert_eq!(envelope["me"].is_object(), working, "{envelope}");
        // The newest of `statuses` is the envelope's own.
        let statuses = envelope["payload"]["statuses"].as_array().expect("a list");
        let newest = statuses.last().expect("at least one");
        assert_eq!(newest["status"], envelope["payload"]["status"]);
        assert_eq!(newest["timestamp"], envelope["timestamp"], "both in ms");
    }
}

#[tokio::test]
async fn statuses_holds_the_last_three() {
    let envelopes = play(&start().await, Scenario::QrExpire).await;
    let history = |envelope: &Value| -> Vec<String> {
        let statuses = envelope["payload"]["statuses"].as_array().expect("a list");
        statuses
            .iter()
            .map(|entry| text(&entry["status"]))
            .collect()
    };
    assert_eq!(history(&envelopes[0]), ["WORKING", "STARTING"]);
    assert_eq!(
        history(&envelopes[1]),
        ["WORKING", "STARTING", "SCAN_QR_CODE"]
    );
    assert_eq!(
        history(&envelopes[7]),
        ["SCAN_QR_CODE", "SCAN_QR_CODE", "FAILED"]
    );
}

#[tokio::test]
async fn an_option_sends_every_status_envelope_twice() {
    for (duplicates, same_id) in [(Duplicates::SameId, true), (Duplicates::NewId, false)] {
        let mock = start_with(MockConfig {
            duplicate_status: duplicates,
            ..MockConfig::default()
        })
        .await;
        let envelopes = play(&mock, Scenario::QrSuccess).await;
        assert_eq!(envelopes.len(), 8, "four changes, each twice");
        for pair in envelopes.chunks(2) {
            assert_eq!(pair[0]["id"] == pair[1]["id"], same_id, "{duplicates:?}");
            let mut second = pair[1].clone();
            second["id"] = pair[0]["id"].clone();
            assert_eq!(pair[0], second, "{duplicates:?}: equal but for the id");
        }
    }
}

/// Older servers repeated `session.status` alone (research sessions §10, item
/// 12). It is repeated too when a test emits it.
#[tokio::test]
async fn only_status_envelopes_are_repeated() {
    let mock = start_with(MockConfig {
        duplicate_status: Duplicates::SameId,
        ..MockConfig::default()
    })
    .await;
    let query = format!("x-api-key={KEY}&session=*&events=*");
    let mut socket = ws(&mock, &query).await;
    for event in ["presence.update", "session.status", "presence.update"] {
        mock.emit(SESSION, event, json!({})).expect("emit");
    }
    for event in [
        "presence.update",
        "session.status",
        "session.status",
        "presence.update",
    ] {
        assert_eq!(next_event(&mut socket).await["event"], event);
    }
}

// ---- R9: the scenarios ------------------------------------------------------------

#[tokio::test]
async fn qr_expire_shows_six_codes_60_then_20_seconds_apart_and_fails() {
    let mock = start().await;
    let qr = async || get(&mock, "/api/default/auth/qr?format=raw").await;
    let mut feed = StatusFeed::open(&mock).await;
    mock.start_scenario(SESSION, Scenario::QrExpire)
        .expect("plays");
    let mut envelopes = feed.drain(&mock).await;
    for (number, lasts) in [(1, 60), (2, 20), (3, 20), (4, 20), (5, 20), (6, 20)] {
        let value = json!({ "value": format!("qr-{number}") });
        assert_eq!(qr().await.1, value);
        mock.advance_clock(secs(lasts) - Duration::from_millis(1));
        assert_eq!(qr().await.1, value, "until its very end");
        mock.advance_clock(Duration::from_millis(1));
    }
    assert_eq!(qr().await.0, 422, "no code once it has failed");
    envelopes.extend(feed.drain(&mock).await);
    assert_eq!(
        timeline(&envelopes),
        expected(&[
            ("STARTING", 0),
            ("SCAN_QR_CODE", 0),
            ("SCAN_QR_CODE", 60),
            ("SCAN_QR_CODE", 80),
            ("SCAN_QR_CODE", 100),
            ("SCAN_QR_CODE", 120),
            ("SCAN_QR_CODE", 140),
            ("FAILED", 160),
        ])
    );
}

/// One long step over several changes gives each its own time.
#[tokio::test]
async fn one_long_advance_plays_every_step_at_its_own_time() {
    let mock = start().await;
    let before = mock.now_ms();
    let at_once = play(&mock, Scenario::QrExpire).await;
    assert_eq!(at_once.len(), 8);
    assert_eq!(mock.now_ms(), before + 3_600_000);

    let stepped = start().await;
    let mut feed = StatusFeed::open(&stepped).await;
    stepped
        .start_scenario(SESSION, Scenario::QrExpire)
        .expect("plays");
    for _ in 0..360 {
        stepped.advance_clock(secs(10));
    }
    assert_eq!(lines(&feed.drain(&stepped).await), lines(&at_once));
}

#[tokio::test]
async fn steps_of_several_sessions_keep_their_order_in_time() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    mock.start_scenario(SESSION, Scenario::QrExpire)
        .expect("plays");
    mock.advance_clock(secs(10));
    mock.start_scenario(STOPPED_SESSION, Scenario::QrExpire)
        .expect("plays");
    mock.advance_clock(secs(150));
    let sent: Vec<(String, i64)> = feed
        .drain(&mock)
        .await
        .iter()
        .map(|e| (text(&e["session"]), e["timestamp"].as_i64().expect("ms")))
        .collect();
    assert!(sent.is_sorted_by_key(|(_, at)| *at), "{sent:?}");
    let count = |name: &str| sent.iter().filter(|(session, _)| session == name).count();
    assert_eq!((count(SESSION), count(STOPPED_SESSION)), (8, 7));
}

#[tokio::test]
async fn qr_success_logs_in_during_the_second_code() {
    let mock = start().await;
    let envelopes = play(&mock, Scenario::QrSuccess).await;
    assert_eq!(
        timeline(&envelopes),
        expected(&[
            ("STARTING", 0),
            ("SCAN_QR_CODE", 0),
            ("SCAN_QR_CODE", 60),
            ("WORKING", 70),
        ])
    );
    assert_eq!(envelopes[3]["me"]["id"], ME);
    let (_, me) = get(&mock, "/api/sessions/default/me").await;
    assert_eq!(me, envelopes[3]["me"]);
}

/// The data of each status is the #9 fixtures' data, for every engine that
/// has the fixture.
#[tokio::test]
async fn status_data_matches_the_fixtures() {
    let fixture = |engine: Engine, case: &str| -> Value {
        let engine = engine.as_str().to_lowercase();
        let path = format!("tools/fixtures/events/{engine}/session.status/{case}.json");
        let text = fs::read_to_string(repo_root().join(path)).expect("the fixture");
        serde_json::from_str(&text).expect("JSON")
    };
    let cases = [
        (Scenario::Passkey, 1, "passkey-required"),
        (Scenario::Passkey, 2, "passkey-confirmation-required"),
        (
            Scenario::Failed(Failure::TemporaryBan),
            1,
            "failed-temporary-ban",
        ),
        (Scenario::Failed(Failure::NoData), 1, "failed"),
        (Scenario::Restricted, 0, "working-timelock"),
        (Scenario::Restricted, 1, "working-capping"),
    ];
    for (scenario, index, case) in cases {
        let envelopes = play(&start().await, scenario).await;
        let expected = fixture(Engine::Gows, case);
        for field in ["status", "data"] {
            assert_eq!(
                envelopes[index]["payload"][field], expected["payload"][field],
                "{case}"
            );
        }
    }
    for engine in [Engine::Webjs, Engine::Noweb] {
        let envelopes = play(&start_engine(engine).await, Scenario::Restricted).await;
        for (index, case) in [(0, "working-timelock"), (1, "working-capping")] {
            let expected = fixture(engine, case);
            assert_eq!(
                envelopes[index]["payload"]["data"],
                expected["payload"]["data"]
            );
        }
    }
}

#[tokio::test]
async fn only_gows_says_why_a_session_failed() {
    let reasons = [
        (
            Failure::LoggedOut,
            json!({ "event": "LoggedOut", "Reason": 401 }),
        ),
        (
            Failure::TemporaryBan,
            json!({ "event": "TemporaryBan", "Code": 101, "Expire": 86_400_000_000_000_i64 }),
        ),
        (
            Failure::ClientOutdated,
            json!({ "event": "ClientOutdated" }),
        ),
        (
            Failure::StreamReplaced,
            json!({ "event": "StreamReplaced" }),
        ),
        (
            Failure::CatRefreshError,
            json!({ "event": "CATRefreshError" }),
        ),
    ];
    for engine in ENGINES {
        for (failure, reason) in &reasons {
            let mock = start_engine(engine).await;
            let envelopes = play(&mock, Scenario::Failed(*failure)).await;
            assert_eq!(
                timeline(&envelopes),
                expected(&[("STARTING", 0), ("FAILED", 0)]),
                "{engine} {failure:?}"
            );
            let data = &envelopes[1]["payload"]["data"];
            if engine == Engine::Gows {
                assert_eq!(data, &json!({ "reason": reason }));
            } else {
                assert_eq!(data, &Value::Null, "{engine} {failure:?}");
            }
        }
    }
    let envelopes = play(&start().await, Scenario::Failed(Failure::ConnectFailure)).await;
    let reason = &envelopes[1]["payload"]["data"]["reason"];
    assert_eq!(keys(reason), ["Message", "Raw", "Reason", "event"]);
    assert!(reason["Reason"].is_i64() && reason["Message"].is_string());
}

/// `LoggedOut` wipes the login (research sessions §4.12), so a restart asks
/// for a QR code. Any other failure keeps it.
#[tokio::test]
async fn after_a_failure_restart_pairs_again_only_when_logged_out() {
    for (failure, then) in [
        (Failure::LoggedOut, "SCAN_QR_CODE"),
        (Failure::StreamReplaced, "WORKING"),
        (Failure::NoData, "WORKING"),
    ] {
        let mock = start().await;
        play(&mock, Scenario::Failed(failure)).await;
        let mut feed = StatusFeed::open(&mock).await;
        call(&mock, "POST", "/api/sessions/default/start", None).await;
        assert!(feed.drain(&mock).await.is_empty(), "it isn't STOPPED");
        call(&mock, "POST", "/api/sessions/default/restart", None).await;
        assert_eq!(
            feed.statuses(&mock).await,
            ["STOPPED", "STARTING", then],
            "{failure:?}"
        );
    }
}

#[tokio::test]
async fn restricted_mirrors_each_restriction_in_me_and_lifts_it() {
    let mock = start().await;
    let rest = async |route: &str| {
        get(&mock, &format!("/api/sessions/default/{route}"))
            .await
            .1
    };
    let mut feed = StatusFeed::open(&mock).await;
    mock.start_scenario(SESSION, Scenario::Restricted)
        .expect("plays");

    let timelock = feed.drain(&mock).await;
    assert_eq!(timelock.len(), 1, "it was WORKING: no STARTING");
    let active = &timelock[0]["payload"]["data"]["reachoutTimelock"];
    assert_eq!(active["isActive"], true);
    assert_eq!(&timelock[0]["me"]["reachoutTimelock"], active);
    assert_eq!(&rest("timelock").await, active);
    assert_eq!(&rest("me").await["reachoutTimelock"], active);

    for (status, used) in [("FIRST_WARNING", 640), ("CAPPED", 1000)] {
        mock.advance_clock(MINUTE);
        let envelopes = feed.drain(&mock).await;
        assert_eq!(envelopes.len(), 1);
        assert_eq!(keys(&envelopes[0]["payload"]["data"]), ["messageCapping"]);
        let capping = &envelopes[0]["payload"]["data"]["messageCapping"];
        assert_eq!(capping["cappingStatus"], status);
        assert_eq!(
            (&capping["totalQuota"], &capping["usedQuota"]),
            (&json!(1000), &json!(used))
        );
        assert_eq!(&envelopes[0]["me"]["messageCapping"], capping);
        assert_eq!(&envelopes[0]["me"]["reachoutTimelock"], active, "still on");
        assert_eq!(&rest("capping").await, capping);
    }

    mock.advance_clock(MINUTE);
    let cleared = feed.drain(&mock).await;
    let data: Vec<&Value> = cleared.iter().map(|e| &e["payload"]["data"]).collect();
    assert_eq!(data.len(), 2, "each restriction is lifted on its own");
    assert_eq!(data[0]["reachoutTimelock"]["isActive"], false);
    assert_eq!(data[1]["messageCapping"]["cappingStatus"], "NONE");
    let me = rest("me").await;
    assert_eq!(me["reachoutTimelock"]["isActive"], false);
    assert_eq!(me["messageCapping"]["cappingStatus"], "NONE");
}

/// A restart never lifts a restriction (research receiving §4.1).
#[tokio::test]
async fn a_restart_does_not_lift_a_restriction() {
    let mock = start().await;
    mock.start_scenario(SESSION, Scenario::Restricted)
        .expect("plays");
    call(&mock, "POST", "/api/sessions/default/restart", None).await;
    let (_, session) = get(&mock, "/api/sessions/default").await;
    assert_eq!(session["status"], "WORKING");
    assert_eq!(session["me"]["reachoutTimelock"]["isActive"], true);
    call(&mock, "POST", "/api/sessions/default/logout", None).await;
    let (_, timelock) = get(&mock, "/api/sessions/default/timelock").await;
    assert_eq!(timelock["isActive"], false, "the login is gone");
}

#[tokio::test]
async fn a_restricted_session_that_is_not_working_connects_first() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    mock.start_scenario(STOPPED_SESSION, Scenario::Restricted)
        .expect("plays");
    let envelopes = feed.drain(&mock).await;
    assert_eq!(
        timeline(&envelopes),
        expected(&[("STARTING", 0), ("WORKING", 0)])
    );
    assert_eq!(envelopes[1]["me"]["id"], ME);
}

#[tokio::test]
async fn stopping_a_session_ends_its_scenario() {
    let mock = start().await;
    mock.start_scenario(SESSION, Scenario::QrSuccess)
        .expect("plays");
    let (status, dto) = call(&mock, "POST", "/api/sessions/default/stop", None).await;
    assert_eq!((status.as_u16(), &dto["status"]), (201, &json!("STOPPED")));
    let mut feed = StatusFeed::open(&mock).await;
    mock.advance_clock(secs(3600));
    assert!(feed.drain(&mock).await.is_empty());
}

/// Without a scenario, a session that isn't logged in waits for a scan as a
/// real one does: the codes run out.
#[tokio::test]
async fn a_started_session_without_a_scenario_runs_out_of_codes() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    call(&mock, "POST", "/api/sessions/sales/start", None).await;
    mock.advance_clock(secs(160));
    let statuses = feed.statuses(&mock).await;
    assert_eq!(statuses.len(), 8);
    assert_eq!(statuses.last().map(String::as_str), Some("FAILED"));
}

/// Plan §6.3 creates a session stopped, then starts it: the scenario is set
/// before the session exists and plays once, on its first start.
#[tokio::test]
async fn a_scenario_can_wait_for_the_next_start() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    mock.scenario_on_start("new", Scenario::QrSuccess)
        .expect("waits");
    let body = json!({ "name": "new", "start": false });
    post(&mock, "/api/sessions", body).await;
    assert!(feed.drain(&mock).await.is_empty());
    post(&mock, "/api/sessions/new/start", json!({})).await;
    mock.advance_clock(secs(70));
    assert_eq!(
        feed.statuses(&mock).await,
        ["STARTING", "SCAN_QR_CODE", "SCAN_QR_CODE", "WORKING"]
    );
    post(&mock, "/api/sessions/new/logout", json!({})).await;
    mock.advance_clock(secs(70));
    let statuses = feed.statuses(&mock).await;
    assert_eq!(
        statuses.last().map(String::as_str),
        Some("SCAN_QR_CODE"),
        "played once"
    );
}

#[tokio::test]
async fn a_scenario_needs_a_known_session_and_an_engine_that_has_it() {
    let mock = start().await;
    assert_eq!(
        mock.start_scenario("nobody", Scenario::QrExpire),
        Err(MockError::UnknownSession("nobody".to_owned()))
    );
    // Only GOWS pairs with a passkey (research sessions §7.2).
    for engine in [Engine::Webjs, Engine::Wpp, Engine::Noweb] {
        let mock = start_engine(engine).await;
        for result in [
            mock.start_scenario(SESSION, Scenario::Passkey),
            mock.scenario_on_start("new", Scenario::Passkey),
        ] {
            assert!(
                matches!(result, Err(MockError::InvalidScenario(_))),
                "{engine}: {result:?}"
            );
        }
    }
}

/// Every payload types as `waha-types` reads it: nothing falls back to `Raw`.
#[tokio::test]
async fn every_status_payload_decodes_to_typed_data() {
    for scenario in Scenario::ALL {
        for envelope in play(&start().await, scenario).await {
            let body: SessionStatusBody =
                serde_json::from_value(envelope["payload"].clone()).expect("decodes");
            assert!(
                !matches!(body.data, StatusData::Raw(_)),
                "{scenario}: {envelope}"
            );
            let sent = envelope["payload"]["statuses"].as_array().map(Vec::len);
            assert_eq!(Some(body.statuses.len()), sent);
            assert!(body.statuses.iter().all(|entry| entry.timestamp.is_some()));
        }
    }
}

// ---- R13: over HTTP ----------------------------------------------------------------

async fn control(mock: &MockHandle, route: &str, body: &Value) -> (u16, Value) {
    let (status, answer) = post_json(mock, &format!("/__mock/{route}"), Some(KEY), body).await;
    (status.as_u16(), answer)
}

#[tokio::test]
async fn scenarios_and_the_clock_are_controlled_over_http() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    let (status, _) = control(&mock, "scenario", &json!({ "scenario": "qr_success" })).await;
    assert_eq!(status, 204, "on the seeded session when none is named");
    let now = mock.now_ms();
    let (status, answer) = control(&mock, "advance", &json!({ "ms": 70_000 })).await;
    assert_eq!((status, answer), (200, json!({ "nowMs": now + 70_000 })));
    assert_eq!(mock.now_ms(), now + 70_000);
    assert_eq!(
        feed.statuses(&mock).await,
        ["STARTING", "SCAN_QR_CODE", "SCAN_QR_CODE", "WORKING"]
    );

    let body = json!({ "scenario": "failed:TemporaryBan", "session": "sales" });
    assert_eq!(control(&mock, "scenario", &body).await.0, 204);
    let failed = feed.drain(&mock).await;
    assert_eq!(failed[1]["session"], "sales");
    assert_eq!(failed[1]["payload"]["data"]["reason"]["Code"], 101);

    let body = json!({ "scenario": "qr_success", "session": "new", "onStart": true });
    assert_eq!(control(&mock, "scenario", &body).await.0, 204);
    assert!(feed.drain(&mock).await.is_empty(), "it waits");
    post(&mock, "/api/sessions", json!({ "name": "new" })).await;
    mock.advance_clock(secs(70));
    assert_eq!(feed.statuses(&mock).await.last().expect("sent"), "WORKING");
}

#[tokio::test]
async fn control_routes_need_the_api_key_and_a_body_that_fits() {
    let mock = start().await;
    for (route, good) in [
        ("scenario", json!({ "scenario": "qr_expire" })),
        ("advance", json!({ "ms": 1 })),
        ("errors", json!({ "path": "/api/sessions", "status": 422 })),
    ] {
        let path = format!("/__mock/{route}");
        for key in [None, Some("wrong")] {
            let (status, _) = post_json(&mock, &path, key, &good).await;
            assert_eq!(status, 401, "{path}");
        }
        for bad in [json!({}), json!([]), json!({ "typo": 1 })] {
            let (status, answer) = control(&mock, route, &bad).await;
            assert_eq!(
                (status, &answer["statusCode"]),
                (422, &json!(422)),
                "{path} {bad}"
            );
        }
    }
    let unknown = control(&mock, "scenario", &json!({ "scenario": "qr_expired" })).await;
    assert_eq!(unknown.0, 422);
    assert!(
        text(&unknown.1["message"]).contains("qr_success"),
        "lists the names"
    );
    let body = json!({ "scenario": "qr_expire", "session": "nobody" });
    assert_eq!(control(&mock, "scenario", &body).await.0, 404);
    let (_, session) = get(&mock, "/api/sessions/default").await;
    assert_eq!(session["status"], "WORKING", "nothing was started");
}
