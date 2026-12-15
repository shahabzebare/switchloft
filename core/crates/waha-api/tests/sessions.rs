//! The session, restriction and compat endpoints against wiremock (spec
//! M1-04: R2, R4, R7–R10).

mod session_support;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use session_support::{
    Expected, KEY, LogCapture, ODD_NAME, ODD_NAME_ENCODED, assert_only_request,
    assert_session_scope, client, received, reply, server_with,
};
use waha_api::{
    ApiError, App, ConfigField, SessionConfig, SessionCreateRequest, SessionDto,
    SessionUpdateRequest,
};
use waha_types::{CappingStatus, SessionStatus, WahaVersion};
use wiremock::ResponseTemplate;

fn request<'a>(method: &'a str, path: &'a str) -> Expected<'a> {
    Expected {
        method,
        path,
        query: None,
        body: None,
    }
}

/// `/api/sessions/{ODD_NAME}` with `suffix`, as the server must get it.
fn odd_path(suffix: &str) -> String {
    format!("/api/sessions/{ODD_NAME_ENCODED}{suffix}")
}

/// Research sessions §4.2, with made-up secrets.
fn config() -> Value {
    json!({
        "metadata": { "user.id": "123", "user.email": "email@example.com" },
        "proxy": { "server": "localhost:3128", "username": "u", "password": "pr0xy-p4ss" },
        "debug": false,
        "ignore": { "status": false, "groups": false, "channels": false, "broadcast": false },
        "client": { "deviceName": "MacOS", "browserName": "Firefox" },
        "noweb": { "markOnline": true, "store": { "enabled": true, "fullSync": false } },
        "gows": { "storage": { "messages": true, "groups": true, "chats": true,
                               "labels": true, "contacts": true, "messageSecrets": true } },
        "webjs": { "tagsEventsOn": false },
        "webhooks": [{
            "url": "https://example.com/hook",
            "events": ["message", "session.status"],
            "hmac": { "key": "hm4c-k3y" },
            "retries": { "policy": "constant", "delaySeconds": 2, "attempts": 15 },
            "customHeaders": [{ "name": "X-My-Custom-Header", "value": "h3ader-v4lue" }]
        }]
    })
}

/// The secrets in [`config`].
const CONFIG_SECRETS: [&str; 3] = ["pr0xy-p4ss", "hm4c-k3y", "h3ader-v4lue"];

/// Error bodies that repeat every secret in [`config`]: in the JSON
/// `message`, and in the excerpt that the client keeps of any other body.
fn errors_quoting_the_config() -> [Value; 2] {
    let config = config();
    let webhook = &config["webhooks"][0];
    [
        json!({ "message": format!("cannot map {config}") }),
        json!([config["proxy"], webhook["hmac"], webhook["customHeaders"]]),
    ]
}

/// The caller still gets the whole message: only the logs leave it out.
fn assert_quotes_the_config(err: &ApiError) {
    let message = err.message().expect("a message");
    for secret in CONFIG_SECRETS {
        assert!(message.contains(secret), "{secret} in {message}");
    }
}

/// Research sessions §4.1.
fn session_info() -> Value {
    json!({
        "name": "default",
        "status": "WORKING",
        "me": {
            "id": "11111111111@c.us", "lid": "123123@lid", "jid": "123123:123@s.whatsapp.net",
            "pushName": "WAHA", "reachoutTimelock": null, "messageCapping": null
        },
        "engine": { "engine": "NOWEB" },
        "assignedWorker": "waha",
        "presence": {},
        "timestamps": { "activity": 1_700_000_000_000_i64 },
        "config": config()
    })
}

fn session_dto(status: &str) -> Value {
    json!({ "name": ODD_NAME, "status": status, "config": config() })
}

fn assert_dto(dto: &SessionDto, status: SessionStatus) {
    assert_eq!((dto.name.as_str(), &dto.status), (ODD_NAME, &status));
    let sent_back = serde_json::to_value(&dto.config).expect("serializes");
    assert_eq!(sent_back, config());
}

// ---- R2: sessions -----------------------------------------------------------

#[tokio::test]
async fn list_sessions_always_asks_for_all_and_can_expand_apps() {
    let app = json!({ "id": "app_1", "session": "default", "app": "calls",
                      "config": { "reject": true }, "enabled": true });
    let mut with_apps = session_info();
    with_apps["apps"] = json!([app]);
    let body = json!([with_apps, { "name": "new", "status": "STOPPED", "me": null,
                                   "presence": {}, "timestamps": { "activity": null } }]);
    for (expand_apps, query) in [(false, "all=true"), (true, "all=true&expand=apps")] {
        let server = server_with(reply(200, &body)).await;
        let sessions = client(&server)
            .list_sessions(expand_apps)
            .await
            .expect("sessions");
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].name, "default");
        let apps = sessions[0].apps.as_ref().expect("apps");
        assert_eq!(
            (apps[0].app.as_str(), &apps[0].config),
            ("calls", &json!({ "reject": true }))
        );
        assert_eq!(sessions[1].status, SessionStatus::Stopped);
        assert!(sessions[1].me.is_none());
        assert_only_request(
            &server,
            Expected {
                query: Some(query),
                ..request("GET", "/api/sessions")
            },
        )
        .await;
    }
}

/// M1-06b, R3: one odd session must not lose the others.
#[tokio::test]
async fn list_sessions_keeps_every_session_when_one_has_null_timestamps() {
    let body = json!([
        session_info(),
        { "name": "odd", "status": "WORKING", "timestamps": null },
        { "name": "last", "status": "STOPPED", "timestamps": { "activity": 5 } }
    ]);
    let server = server_with(reply(200, &body)).await;
    let sessions = client(&server)
        .list_sessions(false)
        .await
        .expect("every session decodes");
    let activity: Vec<_> = sessions
        .iter()
        .map(|session| (session.name.as_str(), session.timestamps.activity))
        .collect();
    assert_eq!(
        activity,
        [
            ("default", Some(1_700_000_000_000)),
            ("odd", None),
            ("last", Some(5))
        ]
    );
}

#[tokio::test]
async fn get_session_returns_one_session_and_can_expand_apps() {
    for (expand_apps, query) in [(false, None), (true, Some("expand=apps"))] {
        let server = server_with(reply(200, &session_info())).await;
        let session = client(&server)
            .get_session(ODD_NAME, expand_apps)
            .await
            .expect("session");
        assert_eq!(session.status, SessionStatus::Working);
        let me = session.me.expect("me");
        assert_eq!(me.push_name.as_deref(), Some("WAHA"));
        assert_only_request(
            &server,
            Expected {
                query,
                ..request("GET", &odd_path(""))
            },
        )
        .await;
    }
}

#[tokio::test]
async fn create_session_posts_only_what_is_given() {
    let app = App {
        id: "app_1".to_owned(),
        session: ODD_NAME.to_owned(),
        app: "calls".to_owned(),
        config: json!({ "reject": true }),
        enabled: ConfigField::Missing,
        extra: serde_json::Map::new(),
    };
    let full = SessionCreateRequest {
        name: Some(ODD_NAME.to_owned()),
        start: Some(false),
        config: Some(serde_json::from_value(config()).expect("config decodes")),
        apps: Some(vec![app]),
    };
    let sent = json!({
        "name": ODD_NAME, "start": false, "config": config(),
        "apps": [{ "id": "app_1", "session": ODD_NAME, "app": "calls",
                   "config": { "reject": true } }]
    });
    for (create, body) in [(full, sent), (SessionCreateRequest::default(), json!({}))] {
        let server = server_with(reply(201, &session_dto("STARTING"))).await;
        let session = client(&server)
            .create_session(&create)
            .await
            .expect("created");
        assert_dto(&session, SessionStatus::Starting);
        assert_only_request(
            &server,
            Expected {
                body: Some(body),
                ..request("POST", "/api/sessions")
            },
        )
        .await;
    }
}

/// The PUT replaces the whole config, so the body is the config as given,
/// and a missing part stays missing.
#[tokio::test]
async fn update_session_puts_exactly_what_is_given() {
    let config_only = SessionUpdateRequest {
        config: Some(serde_json::from_value(config()).expect("config decodes")),
        apps: None,
    };
    let apps_only = SessionUpdateRequest {
        config: None,
        apps: Some(Vec::new()),
    };
    for (update, body) in [
        (config_only, json!({ "config": config() })),
        (apps_only, json!({ "apps": [] })),
    ] {
        let server = server_with(reply(200, &session_dto("STARTING"))).await;
        let session = client(&server)
            .update_session(ODD_NAME, &update)
            .await
            .expect("updated");
        assert_dto(&session, SessionStatus::Starting);
        assert_only_request(
            &server,
            Expected {
                body: Some(body),
                ..request("PUT", &odd_path(""))
            },
        )
        .await;
    }
}

#[tokio::test]
async fn delete_session_accepts_any_body() {
    for response in [
        ResponseTemplate::new(200),
        reply(200, &json!({ "success": true })),
        ResponseTemplate::new(200).set_body_string("OK"),
    ] {
        let server = server_with(response).await;
        client(&server)
            .delete_session(ODD_NAME)
            .await
            .expect("deleted");
        assert_only_request(&server, request("DELETE", &odd_path(""))).await;
    }
}

#[tokio::test]
async fn start_posts_to_the_session_route() {
    let server = server_with(reply(201, &session_dto("STARTING"))).await;
    let session = client(&server).start(ODD_NAME).await.expect("started");
    assert_dto(&session, SessionStatus::Starting);
    assert_only_request(&server, request("POST", &odd_path("/start"))).await;
}

#[tokio::test]
async fn stop_posts_to_the_session_route() {
    let server = server_with(reply(201, &session_dto("STOPPED"))).await;
    let session = client(&server).stop(ODD_NAME).await.expect("stopped");
    assert_dto(&session, SessionStatus::Stopped);
    assert_only_request(&server, request("POST", &odd_path("/stop"))).await;
}

#[tokio::test]
async fn restart_posts_to_the_session_route() {
    let server = server_with(reply(201, &session_dto("STARTING"))).await;
    let session = client(&server).restart(ODD_NAME).await.expect("restarted");
    assert_dto(&session, SessionStatus::Starting);
    assert_only_request(&server, request("POST", &odd_path("/restart"))).await;
}

#[tokio::test]
async fn logout_sends_a_body_only_to_purge_apps() {
    for (purge_apps, body) in [
        (false, None),
        (true, Some(json!({ "apps": { "purge": true } }))),
    ] {
        let server = server_with(reply(201, &session_dto("STARTING"))).await;
        let session = client(&server)
            .logout(ODD_NAME, purge_apps)
            .await
            .expect("logged out");
        assert_dto(&session, SessionStatus::Starting);
        assert_only_request(
            &server,
            Expected {
                body,
                ..request("POST", &odd_path("/logout"))
            },
        )
        .await;
    }
}

#[tokio::test]
async fn me_returns_the_account_or_none_for_null() {
    let account = json!({ "id": "11111111111@c.us", "pushName": "WAHA" });
    for (body, id) in [(account, Some("11111111111@c.us")), (Value::Null, None)] {
        let server = server_with(reply(200, &body)).await;
        let me = client(&server).me(ODD_NAME).await.expect("me");
        assert_eq!(me.as_ref().map(|me| me.id.as_str()), id);
        assert_only_request(&server, request("GET", &odd_path("/me"))).await;
    }
}

// ---- R4 (AC3): restrictions -------------------------------------------------

/// The versions that get a request: 2026.8.1, newer ones, and unknown.
fn allowed_versions() -> [Option<WahaVersion>; 3] {
    [
        Some(WahaVersion::V2026_8_1),
        Some(WahaVersion::V2026_10_1),
        None,
    ]
}

#[tokio::test]
async fn timelock_returns_the_current_restriction() {
    // Research sessions §4.4.
    let body = json!({ "enforcementType": "RESTRICT_ALL_COMPANIONS", "isActive": true,
                       "timeEnforcementEnds": 1_784_477_333 });
    for version in allowed_versions() {
        let server = server_with(reply(200, &body)).await;
        let client = client(&server);
        client.set_server_version(version);
        let timelock = client.timelock(ODD_NAME).await.expect("timelock");
        assert_eq!(timelock.enforcement_type, "RESTRICT_ALL_COMPANIONS");
        assert!(timelock.is_active);
        assert_eq!(timelock.time_enforcement_ends, Some(1_784_477_333));
        assert_only_request(&server, request("GET", &odd_path("/timelock"))).await;
    }
}

#[tokio::test]
async fn capping_returns_the_current_quota() {
    // Research sessions §4.5.
    let body = json!({
        "cappingStatus": "FIRST_WARNING", "totalQuota": 1000, "usedQuota": 640,
        "cycleStart": 1_782_874_800, "cycleEnd": 1_785_553_199,
        "mvStatus": "NOT_ELIGIBLE", "oteStatus": "NOT_ELIGIBLE"
    });
    for version in allowed_versions() {
        let server = server_with(reply(200, &body)).await;
        let client = client(&server);
        client.set_server_version(version);
        let capping = client.capping(ODD_NAME).await.expect("capping");
        assert_eq!(capping.capping_status, CappingStatus::FirstWarning);
        assert_eq!((capping.total_quota, capping.used_quota), (1000, 640));
        assert_eq!(capping.cycle_end, Some(1_785_553_199));
        assert_only_request(&server, request("GET", &odd_path("/capping"))).await;
    }
}

#[tokio::test]
async fn timelock_and_capping_send_nothing_to_a_server_before_2026_8_1() {
    let server = server_with(reply(200, &json!({}))).await;
    let client = client(&server);
    for version in ["2026.8.0", "2026.7.9", "2025.12.1"] {
        client.set_server_version(Some(WahaVersion::parse(version).expect("a version")));
        let timelock = client.timelock(ODD_NAME).await.expect_err("too old");
        let capping = client.capping(ODD_NAME).await.expect_err("too old");
        for err in [timelock, capping] {
            assert!(
                matches!(
                    err,
                    ApiError::Unsupported {
                        message: None,
                        trace_id: None
                    }
                ),
                "{version}: {err:?}"
            );
        }
    }
    assert!(received(&server).await.is_empty(), "nothing was sent");
}

/// Statuses for which every other `GET` is retried. The two restriction
/// requests aren't: each one asks WhatsApp (M1-06b, R2).
const RETRIED_STATUSES: [u16; 2] = [503, 429];

#[tokio::test]
async fn timelock_is_sent_once_when_it_fails() {
    for status in RETRIED_STATUSES {
        for version in allowed_versions() {
            let server = server_with(reply(status, &json!({ "message": "busy" }))).await;
            let client = client(&server);
            client.set_server_version(version);
            let err = client.timelock(ODD_NAME).await.expect_err("refused");
            assert_eq!(err.status(), Some(status), "{err:?}");
            assert_only_request(&server, request("GET", &odd_path("/timelock"))).await;
        }
    }
}

#[tokio::test]
async fn capping_is_sent_once_when_it_fails() {
    for status in RETRIED_STATUSES {
        for version in allowed_versions() {
            let server = server_with(reply(status, &json!({ "message": "busy" }))).await;
            let client = client(&server);
            client.set_server_version(version);
            let err = client.capping(ODD_NAME).await.expect_err("refused");
            assert_eq!(err.status(), Some(status), "{err:?}");
            assert_only_request(&server, request("GET", &odd_path("/capping"))).await;
        }
    }
}

// ---- R9: the session's rate-limit scope -------------------------------------

/// The paths are checked in each function's own test above.
#[tokio::test]
async fn every_session_function_draws_from_the_sessions_rate_limit() {
    let dto = server_with(reply(200, &session_dto("WORKING"))).await;
    let sessions = client(&dto);
    let named = SessionCreateRequest {
        name: Some(ODD_NAME.to_owned()),
        ..SessionCreateRequest::default()
    };
    let logs = LogCapture::start();
    sessions.get_session(ODD_NAME, false).await.expect("get");
    sessions.create_session(&named).await.expect("create");
    sessions
        .update_session(ODD_NAME, &SessionUpdateRequest::default())
        .await
        .expect("update");
    sessions.delete_session(ODD_NAME).await.expect("delete");
    sessions.start(ODD_NAME).await.expect("start");
    sessions.stop(ODD_NAME).await.expect("stop");
    sessions.restart(ODD_NAME).await.expect("restart");
    sessions.logout(ODD_NAME, false).await.expect("logout");
    sessions.compat_start(ODD_NAME).await.expect("compat start");
    sessions.compat_stop(ODD_NAME).await.expect("compat stop");

    let me = server_with(reply(200, &Value::Null)).await;
    client(&me).me(ODD_NAME).await.expect("me");
    let timelock = json!({ "enforcementType": "DEFAULT", "isActive": false });
    let timelock = server_with(reply(200, &timelock)).await;
    client(&timelock)
        .timelock(ODD_NAME)
        .await
        .expect("timelock");
    let capping = json!({ "cappingStatus": "NONE", "totalQuota": -1, "usedQuota": 0 });
    let capping = server_with(reply(200, &capping)).await;
    client(&capping).capping(ODD_NAME).await.expect("capping");

    assert_session_scope(&logs, ODD_NAME, 13);
}

/// Without a name there is no session yet, so the server's limit applies.
#[tokio::test]
async fn creating_an_unnamed_session_draws_from_the_server_rate_limit() {
    let server = server_with(reply(201, &session_dto("STARTING"))).await;
    let logs = LogCapture::start();
    client(&server)
        .create_session(&SessionCreateRequest::default())
        .await
        .expect("created");
    assert!(logs.text().contains("scope=Server"), "{}", logs.text());
}

// ---- R10 (AC6): secrets stay out of the logs --------------------------------

/// Not when the call succeeds, not when the body doesn't fit the model, and
/// not when an error response holds the session.
#[tokio::test]
async fn session_reads_never_log_a_secret_from_the_body() {
    let logs = LogCapture::start();
    let list = server_with(reply(200, &json!([session_info()]))).await;
    let sessions = client(&list).list_sessions(true).await.expect("sessions");
    let one = server_with(reply(200, &session_info())).await;
    let session = client(&one).get_session("a", true).await.expect("session");

    let mut unfit = session_info();
    unfit["status"] = json!(5);
    let unfit_list = server_with(reply(200, &json!([unfit]))).await;
    let unfit_one = server_with(reply(200, &unfit)).await;
    let mut failures = vec![
        client(&unfit_list)
            .list_sessions(true)
            .await
            .expect_err("unfit"),
        client(&unfit_one)
            .get_session("a", true)
            .await
            .expect_err("unfit"),
    ];
    for body in errors_quoting_the_config() {
        let server = server_with(reply(500, &body)).await;
        let client = client(&server);
        for err in [
            client.list_sessions(true).await.expect_err("500"),
            client.get_session("a", true).await.expect_err("500"),
        ] {
            assert_quotes_the_config(&err);
            failures.push(err);
        }
    }

    let output = format!("{} {sessions:?} {session:?} {failures:?}", logs.text());
    for secret in CONFIG_SECRETS.into_iter().chain([KEY]) {
        assert!(!output.contains(secret), "{secret} in {output}");
    }
    // Every call was logged, so the check above means something.
    assert_eq!(output.matches("WAHA request done").count(), 2, "{output}");
    assert_eq!(
        output.matches("WAHA request failed").count(),
        2 + 2 * 2 * 4,
        "{output}"
    );
}

/// The other calls send a config or act on the stored one, so an error can
/// quote it too.
#[tokio::test]
async fn session_writes_never_log_a_secret_from_an_error() {
    let config: SessionConfig = serde_json::from_value(config()).expect("config decodes");
    let create = SessionCreateRequest {
        name: Some("a".to_owned()),
        config: Some(config.clone()),
        ..SessionCreateRequest::default()
    };
    let update = SessionUpdateRequest {
        config: Some(config),
        apps: None,
    };
    let logs = LogCapture::start();
    let mut failures = Vec::new();
    for status in [400, 500] {
        for body in errors_quoting_the_config() {
            let server = server_with(reply(status, &body)).await;
            let client = client(&server);
            failures.extend([
                client.create_session(&create).await.expect_err("create"),
                client.update_session("a", &update).await.expect_err("PUT"),
                client.delete_session("a").await.expect_err("delete"),
                client.start("a").await.expect_err("start"),
                client.stop("a").await.expect_err("stop"),
                client.restart("a").await.expect_err("restart"),
                client.logout("a", true).await.expect_err("logout"),
                client.compat_start("a").await.expect_err("old start"),
                client.compat_stop("a").await.expect_err("old stop"),
            ]);
        }
    }
    failures.iter().for_each(assert_quotes_the_config);

    let output = format!("{} {failures:?}", logs.text());
    for secret in CONFIG_SECRETS.into_iter().chain([KEY]) {
        let leaks: Vec<&str> = output
            .lines()
            .filter(|line| line.contains(secret))
            .collect();
        assert!(leaks.is_empty(), "{secret} in {leaks:#?}");
    }
    // Every call was logged, so the check above means something.
    assert_eq!(
        output.matches("WAHA request failed").count(),
        failures.len(),
        "{output}"
    );
}

// ---- R7 and R8 (AC5): compat and deprecated routes --------------------------

/// Research doesn't say what the old routes answer.
fn undocumented_answers() -> [ResponseTemplate; 3] {
    [
        ResponseTemplate::new(201),
        reply(201, &session_dto("STARTING")),
        ResponseTemplate::new(201).set_body_string("OK"),
    ]
}

#[tokio::test]
async fn compat_start_posts_the_name_to_the_old_route() {
    for response in undocumented_answers() {
        let server = server_with(response).await;
        client(&server)
            .compat_start(ODD_NAME)
            .await
            .expect("started");
        assert_only_request(
            &server,
            Expected {
                body: Some(json!({ "name": ODD_NAME })),
                ..request("POST", "/api/sessions/start")
            },
        )
        .await;
    }
}

/// `logout` is always sent as `false`: `true` would delete the session.
#[tokio::test]
async fn compat_stop_posts_the_name_without_logging_out() {
    for response in undocumented_answers() {
        let server = server_with(response).await;
        client(&server)
            .compat_stop(ODD_NAME)
            .await
            .expect("stopped");
        assert_only_request(
            &server,
            Expected {
                body: Some(json!({ "name": ODD_NAME, "logout": false })),
                ..request("POST", "/api/sessions/stop")
            },
        )
        .await;
    }
}

#[tokio::test]
async fn calls_that_ignore_the_body_still_return_errors() {
    let server = server_with(reply(404, &json!({ "message": "no such route" }))).await;
    let client = client(&server);
    for result in [
        client.delete_session("a").await,
        client.compat_start("a").await,
        client.compat_stop("a").await,
    ] {
        assert!(
            matches!(result, Err(ApiError::NotFound { .. })),
            "{result:?}"
        );
    }
}

/// Every `.rs` file under `dir`, with its text.
fn sources(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).expect("the source folder") {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files.extend(sources(&path));
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let text = fs::read_to_string(&path).expect("UTF-8 source");
            files.push((path, text));
        }
    }
    files
}

#[test]
fn deprecated_session_routes_are_only_in_compat() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = sources(&src);
    let holding = |route: &str| -> Vec<&Path> {
        files
            .iter()
            .filter(|(_, text)| text.contains(route))
            .map(|(path, _)| path.strip_prefix(&src).expect("under src"))
            .collect()
    };
    for route in ["/api/sessions/start", "/api/sessions/stop"] {
        assert_eq!(holding(route), [Path::new("compat.rs")], "{route}");
    }
    for route in ["/api/sessions/logout", "/api/version"] {
        assert!(holding(route).is_empty(), "{route}: {:?}", holding(route));
    }
    // The scan reads the real sources.
    assert!(!holding("/api/server/version").is_empty());
}

// ---- R6: what a config editor does ------------------------------------------

/// Read a session, change one field, write the rest back as it came: the
/// edit that #51 makes.
#[tokio::test]
async fn one_changed_field_leaves_the_rest_of_the_config_as_it_was() {
    let mut from_server = session_info();
    from_server["config"]["proxy"] = Value::Null;
    from_server["config"]["futureKey"] = json!({ "a": [1, 2.5, null] });
    from_server["apps"] = json!([{ "id": "app_1", "session": "default", "app": "chatwoot",
                                   "config": { "url": "https://example.com" }, "newKey": 1 }]);
    let server = server_with(reply(200, &from_server)).await;
    let session = client(&server)
        .get_session("default", true)
        .await
        .expect("session");

    let mut config: SessionConfig = session.config.expect("config");
    config.debug = true.into();
    let update = SessionUpdateRequest {
        config: Some(config),
        apps: session.apps,
    };

    let mut expected = json!({ "config": from_server["config"], "apps": from_server["apps"] });
    expected["config"]["debug"] = json!(true);
    assert_eq!(serde_json::to_value(&update).expect("serializes"), expected);
}
