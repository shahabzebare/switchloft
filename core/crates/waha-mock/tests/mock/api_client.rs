//! Every answer read by the real client: `waha-api`'s `WahaClient` (M1-04,
//! #24) against the mock over loopback (spec M2-01: AC5).

use std::num::NonZeroU32;
use std::time::Duration;

use serde_json::{Value, json};
use waha_api::{
    ApiError, ApiKey, App, ClientConfig, RateLimit, SessionConfig, SessionCreateRequest,
    SessionInfo, SessionUpdateRequest, Url, WahaClient,
};
use waha_mock::seed::{ME, SESSION, STOPPED_SESSION};
use waha_mock::{Fault, MockConfig, MockHandle, Scenario};
use waha_types::{CappingStatus, Engine, MeInfo, SessionStatus, WahaEnvironment};

use crate::common::{KEY, StatusFeed, get, start, start_with};

fn client(mock: &MockHandle) -> WahaClient {
    let mut config = ClientConfig::new(Url::parse(mock.base_url()).expect("a URL"));
    config.api_key = Some(ApiKey::new(KEY));
    // High enough never to wait in a test.
    let many = NonZeroU32::new(10_000).expect("not zero");
    config.session_rate = RateLimit::new(many, many);
    config.server_rate = RateLimit::new(many, many);
    WahaClient::new(config).expect("a client")
}

/// Every section of the config (research sessions §4.2).
fn full_config() -> Value {
    json!({
        "metadata": { "user.id": "123" },
        "proxy": { "server": "localhost:3128", "username": "u", "password": "p" },
        "debug": false,
        "ignore": { "status": true, "groups": false, "channels": false, "broadcast": false },
        "client": { "deviceName": "MacOS", "browserName": "Firefox" },
        "noweb": { "markOnline": true, "store": { "enabled": true, "fullSync": false } },
        "gows": { "storage": { "messages": true, "contacts": null } },
        "webjs": { "tagsEventsOn": false },
        "webhooks": [{ "url": "https://example.com/hook", "events": ["session.status"],
                       "hmac": { "key": "secret" } }],
        "something.new": { "kept": [1, null] }
    })
}

fn typed<T: serde::de::DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).expect("decodes")
}

/// What the client decoded, encoded again, is what the mock holds.
fn assert_same_config(config: &Option<SessionConfig>, expected: &Value) {
    let encoded = serde_json::to_value(config).expect("serializes");
    assert_eq!(&encoded, expected);
}

async fn status(client: &WahaClient, name: &str) -> SessionStatus {
    client
        .get_session(name, false)
        .await
        .expect("decodes")
        .status
}

#[tokio::test]
async fn the_server_routes_decode() {
    let mock = start_with(MockConfig {
        server_env: [("TZ".to_owned(), "UTC".to_owned())].into(),
        ..MockConfig::default()
    })
    .await;
    let client = client(&mock);
    client.ping().await.expect("pong");
    let version = client.server_version().await.expect("decodes");
    assert_eq!(version.engine, Engine::Gows);
    let env = client.server_environment(true).await.expect("decodes");
    assert_eq!(env.0.get("TZ").map(String::as_str), Some("UTC"));
}

#[tokio::test]
async fn created_sessions_come_back_as_they_were_sent() {
    let mock = start().await;
    let client = client(&mock);
    let app = json!({ "id": "app_1", "session": "new", "app": "calls",
                      "config": { "dm": { "reject": true } }, "enabled": true });
    let request = SessionCreateRequest {
        name: Some("new".to_owned()),
        start: Some(false),
        config: Some(typed(&full_config())),
        apps: Some(vec![typed(&app)]),
    };
    let dto = client.create_session(&request).await.expect("decodes");
    assert_eq!(
        (dto.name.as_str(), dto.status),
        ("new", SessionStatus::Stopped)
    );
    assert_same_config(&dto.config, &full_config());

    let apps: Vec<App> = vec![typed(&app)];
    let one = client.get_session("new", true).await.expect("decodes");
    assert_same_config(&one.config, &full_config());
    assert_eq!(one.apps.as_ref(), Some(&apps));
    let list: Vec<SessionInfo> = client.list_sessions(true).await.expect("decodes");
    assert_eq!(list.len(), 3);
    assert_eq!(list[2], one);

    // Read, change one setting, send all of it back, and the apps stay.
    let mut config = one.config.expect("a config");
    config.debug = true.into();
    let update = SessionUpdateRequest {
        config: Some(config),
        apps: None,
    };
    let dto = client
        .update_session("new", &update)
        .await
        .expect("decodes");
    let mut expected = full_config();
    expected["debug"] = json!(true);
    assert_same_config(&dto.config, &expected);
    let one = client.get_session("new", true).await.expect("decodes");
    assert_eq!(one.apps, Some(apps));

    let unnamed = SessionCreateRequest::default();
    let dto = client.create_session(&unnamed).await.expect("decodes");
    assert!(!dto.name.is_empty());
}

#[tokio::test]
async fn session_actions_decode() {
    let mock = start().await;
    let client = client(&mock);
    let status_after = [
        client.stop(SESSION).await,
        client.start(SESSION).await,
        client.restart(SESSION).await,
        client.logout(SESSION, true).await,
    ]
    .map(|dto| dto.expect("decodes").status);
    assert_eq!(
        status_after,
        [
            SessionStatus::Stopped,
            SessionStatus::Working,
            SessionStatus::Working,
            SessionStatus::ScanQrCode,
        ]
    );
    assert_eq!(mock.purged_apps(), [SESSION]);
    client.delete_session(SESSION).await.expect("deleted");
    client.delete_session(SESSION).await.expect("idempotent");
    let gone = client.get_session(SESSION, false).await;
    assert!(matches!(gone, Err(ApiError::NotFound { .. })), "{gone:?}");

    client.compat_start(STOPPED_SESSION).await.expect("started");
    assert_eq!(
        status(&client, STOPPED_SESSION).await,
        SessionStatus::ScanQrCode
    );
    client.compat_stop(STOPPED_SESSION).await.expect("stopped");
    assert_eq!(
        status(&client, STOPPED_SESSION).await,
        SessionStatus::Stopped
    );
}

#[tokio::test]
async fn me_timelock_and_capping_decode_with_and_without_a_restriction() {
    let mock = start().await;
    let client = client(&mock);
    let me = client.me(SESSION).await.expect("decodes").expect("me");
    assert_eq!(me.id, ME);
    assert_eq!(client.me(STOPPED_SESSION).await.expect("decodes"), None);
    let timelock = client.timelock(SESSION).await.expect("decodes");
    assert!(!timelock.is_active);
    let capping = client.capping(SESSION).await.expect("decodes");
    assert_eq!(
        (capping.capping_status, capping.total_quota),
        (CappingStatus::None, -1)
    );

    mock.start_scenario(SESSION, Scenario::Restricted)
        .expect("plays");
    mock.advance_clock(Duration::from_secs(60));
    let timelock = client.timelock(SESSION).await.expect("decodes");
    assert!(timelock.is_active);
    let capping = client.capping(SESSION).await.expect("decodes");
    assert_eq!(capping.capping_status, CappingStatus::FirstWarning);
    let me = client.me(SESSION).await.expect("decodes").expect("me");
    assert_eq!(me.reachout_timelock, Some(timelock));
    assert_eq!(me.message_capping, Some(capping));
}

#[tokio::test]
async fn the_pairing_routes_decode() {
    let mock = start().await;
    let client = client(&mock);
    mock.start_scenario(SESSION, Scenario::PhoneCode)
        .expect("plays");
    assert_eq!(client.qr_raw(SESSION).await.expect("decodes").value, "qr-1");
    let code = client.request_code(SESSION, "12132132130", None).await;
    assert_eq!(code.expect("decodes").code.as_deref(), Some("ABCD-ABCD"));
    assert_eq!(client.passkey_challenge(SESSION).await.expect("422"), None);
    assert_eq!(client.passkey_confirmation(SESSION).await.ok(), Some(None));

    mock.start_scenario(SESSION, Scenario::Passkey)
        .expect("plays");
    let challenge = client.passkey_challenge(SESSION).await.expect("decodes");
    let challenge = challenge.expect("pending");
    assert_eq!(challenge.rp_id.as_deref(), Some("web.whatsapp.com"));
    let assertion = json!({ "id": "AX8bTgH2", "type": "public-key" });
    client
        .submit_passkey(SESSION, assertion)
        .await
        .expect("accepted");
    let code = client.passkey_confirmation(SESSION).await.expect("decodes");
    assert_eq!(code.expect("pending").code, "1234");
    client.confirm_passkey(SESSION).await.expect("confirmed");
    assert_eq!(status(&client, SESSION).await, SessionStatus::Working);
}

/// The client maps each injected status to its own error (#23).
#[tokio::test]
async fn injected_errors_map_to_the_clients_errors() {
    let mock = start().await;
    let client = client(&mock);
    let mut errors = Vec::new();
    for status in [403, 422, 463, 475, 501] {
        mock.fault("/api/sessions/{session}/restart", Fault::status(status))
            .expect("valid");
        let error = client.restart(SESSION).await.expect_err("injected");
        assert_eq!(error.status(), Some(status));
        errors.push(error);
    }
    assert!(matches!(
        errors[..],
        [
            ApiError::Forbidden { .. },
            ApiError::Rejected { .. },
            ApiError::ReachoutTimelock { .. },
            ApiError::MessageCapped { .. },
            ApiError::Unsupported { .. },
        ]
    ));
}

/// The parts of the envelope that `waha-types` models.
#[tokio::test]
async fn envelopes_decode_to_the_shared_types() {
    let mock = start().await;
    let mut feed = StatusFeed::open(&mock).await;
    mock.start_scenario(SESSION, Scenario::QrSuccess)
        .expect("plays");
    mock.advance_clock(Duration::from_secs(70));
    let envelopes = feed.drain(&mock).await;
    let working = envelopes.last().expect("sent");
    let me: MeInfo = typed(&working["me"]);
    assert_eq!(me.id, ME);
    let environment: WahaEnvironment = typed(&working["environment"]);
    assert_eq!(environment.version.as_deref(), Some("2026.10.1"));
    // The REST answer holds the same account.
    let (_, session) = get(&mock, "/api/sessions/default").await;
    assert_eq!(typed::<SessionInfo>(&session).me, Some(me));
}
