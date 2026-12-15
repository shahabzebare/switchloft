//! The server endpoints against wiremock (spec M1-04: R1, R10).

mod session_support;

use serde_json::{Value, json};
use session_support::{
    Expected, KEY, LogCapture, assert_only_request, client, header, received, reply, server_with,
};
use waha_api::ApiError;
use waha_types::{Engine, Tier, WahaVersion};
use wiremock::ResponseTemplate;

fn get<'a>(path: &'a str, query: Option<&'a str>) -> Expected<'a> {
    Expected {
        method: "GET",
        path,
        query,
        body: None,
    }
}

/// Research engines §6.1: one indicator is down.
fn unhealthy() -> Value {
    let space = json!({ "status": "up", "path": "/tmp/whatsapp-files", "diskPath": "/",
                        "free": 132_979_355_648_u64, "threshold": 104_857_600 });
    let mongo = json!({ "status": "down", "message": "Timeout" });
    json!({
        "status": "error",
        "info": { "mediaFiles.space": space },
        "error": { "mongodb": mongo },
        "details": { "mediaFiles.space": space, "mongodb": mongo }
    })
}

#[tokio::test]
async fn ping_gets_pong_without_sending_the_key() {
    let server = server_with(reply(200, &json!({ "message": "pong" }))).await;
    client(&server).ping().await.expect("pong");
    let requests = received(&server).await;
    assert_eq!(requests.len(), 1);
    let request = &requests[0];
    assert_eq!(request.method.as_str(), "GET");
    assert_eq!((request.url.path(), request.url.query()), ("/ping", None));
    assert_eq!(header(request, "x-api-key"), None);
    assert!(request.body.is_empty());
}

/// Something else that answers 200 on `/ping` isn't a WAHA server.
#[tokio::test]
async fn ping_refuses_an_answer_that_is_not_pong() {
    for body in [
        json!({ "message": "hello" }),
        json!({ "ok": true }),
        json!("pong"),
        Value::Null,
    ] {
        let server = server_with(reply(200, &body)).await;
        let err = client(&server).ping().await.expect_err("not pong");
        assert!(
            matches!(err, ApiError::Decode { status: 200, .. }),
            "{body}: {err:?}"
        );
    }
}

#[tokio::test]
async fn server_version_returns_the_environment() {
    // Research sessions §4.10.
    let body = json!({
        "version": "2026.10.1", "engine": "WEBJS", "tier": "CORE",
        "browser": "/usr/bin/google-chrome-stable", "platform": "linux/x86",
        "worker": { "id": "waha" }
    });
    let server = server_with(reply(200, &body)).await;
    let environment = client(&server).server_version().await.expect("version");
    assert_eq!(environment.waha_version(), Ok(WahaVersion::V2026_10_1));
    assert_eq!(
        (environment.engine, environment.tier),
        (Engine::Webjs, Tier::Core)
    );
    assert_eq!(
        environment.browser.as_deref(),
        Some("/usr/bin/google-chrome-stable")
    );
    assert_only_request(&server, get("/api/server/version", None)).await;
}

#[tokio::test]
async fn server_status_returns_start_time_and_uptime_in_ms() {
    let body = json!({
        "startTimestamp": 1_723_788_847_247_i64, "uptime": 3_600_000, "worker": { "id": "waha" }
    });
    let server = server_with(reply(200, &body)).await;
    let status = client(&server).server_status().await.expect("status");
    assert_eq!(status.start_timestamp, 1_723_788_847_247);
    assert_eq!(status.uptime, 3_600_000);
    assert_eq!(
        status.worker.and_then(|worker| worker.id).as_deref(),
        Some("waha")
    );
    assert_only_request(&server, get("/api/server/status", None)).await;
}

#[tokio::test]
async fn health_returns_a_healthy_report() {
    // `null` `info` and `error` decode too.
    for nothing in [json!({}), Value::Null] {
        let body = json!({
            "status": "ok",
            "info": nothing,
            "error": nothing,
            "details": { "sessionsFiles.space": { "status": "up" } }
        });
        let server = server_with(reply(200, &body)).await;
        let report = client(&server).health().await.expect("health");
        assert_eq!(report.status, "ok");
        assert_eq!(report.error.unwrap_or_default().len(), 0);
        assert_eq!(report.details["sessionsFiles.space"]["status"], "up");
        assert_only_request(&server, get("/health", None)).await;
    }
}

/// AC2. The report is the answer, so it isn't retried like other 503s.
#[tokio::test]
async fn health_returns_ok_for_a_503_health_body() {
    let server = server_with(reply(503, &unhealthy())).await;
    let report = client(&server).health().await.expect("a health report");
    assert_eq!(report.status, "error");
    assert_eq!(
        report.info.expect("info")["mediaFiles.space"]["free"],
        132_979_355_648_u64
    );
    assert_eq!(
        report.error.expect("error")["mongodb"]["message"],
        "Timeout"
    );
    assert_eq!(report.details.len(), 2);
    assert_only_request(&server, get("/health", None)).await;
}

/// A proxy's own 503 is not a health report: it stays an error and is
/// retried.
#[tokio::test]
async fn health_503_without_a_health_body_is_a_server_error() {
    let refused = json!({ "statusCode": 503, "message": "Service Unavailable" });
    let status_only = json!({ "status": "error", "message": "no upstream" });
    for response in [
        ResponseTemplate::new(503),
        ResponseTemplate::new(503).set_body_string("<html>Service Unavailable</html>"),
        reply(503, &refused),
        reply(503, &status_only),
    ] {
        let server = server_with(response).await;
        let err = client(&server).health().await.expect_err("not a report");
        assert!(
            matches!(err, ApiError::Server { status: 503, .. }),
            "{err:?}"
        );
        assert_eq!(received(&server).await.len(), 4, "one call, three retries");
    }
}

#[tokio::test]
async fn health_report_with_another_error_status_is_an_error() {
    let server = server_with(reply(500, &unhealthy())).await;
    let err = client(&server).health().await.expect_err("500");
    assert!(
        matches!(err, ApiError::Server { status: 500, .. }),
        "{err:?}"
    );
}

#[tokio::test]
async fn server_environment_returns_a_flat_map_and_sends_all() {
    let body = json!({ "WAHA_WORKER_ID": "waha", "WHATSAPP_DEFAULT_ENGINE": "GOWS" });
    for (all, query) in [(false, "all=false"), (true, "all=true")] {
        let server = server_with(reply(200, &body)).await;
        let environment = client(&server)
            .server_environment(all)
            .await
            .expect("environment");
        assert_eq!(environment.0.len(), 2);
        assert_eq!(environment.0["WHATSAPP_DEFAULT_ENGINE"], "GOWS");
        assert_only_request(&server, get("/api/server/environment", Some(query))).await;
    }
}

/// AC6 (R10): not when the call succeeds, not when the body doesn't fit the
/// model, and not when an error response holds the values.
#[tokio::test]
async fn server_environment_never_logs_a_value() {
    const SECRETS: [&str; 3] = ["plain-k3y", "db-p4ssw0rd", "pr0xy-p4ss"];
    let variables = json!({
        "WAHA_API_KEY_PLAIN": SECRETS[0],
        "WHATSAPP_SESSIONS_POSTGRESQL_URL": format!("postgres://waha:{}@db/waha", SECRETS[1]),
        "WHATSAPP_PROXY_SERVER_PASSWORD": SECRETS[2],
    });
    let logs = LogCapture::start();
    let server = server_with(reply(200, &variables)).await;
    let environment = client(&server)
        .server_environment(true)
        .await
        .expect("environment");
    assert_eq!(environment.0["WAHA_API_KEY_PLAIN"], SECRETS[0]);

    let nested = server_with(reply(200, &json!({ "env": variables }))).await;
    let decode = client(&nested)
        .server_environment(true)
        .await
        .expect_err("not flat");
    assert!(matches!(decode, ApiError::Decode { .. }), "{decode:?}");

    let message = format!("cannot read {variables}");
    for body in [variables, json!({ "message": message })] {
        let failing = server_with(reply(500, &body)).await;
        let err = client(&failing)
            .server_environment(true)
            .await
            .expect_err("500");
        assert!(
            err.message().is_some_and(|text| text.contains(SECRETS[0])),
            "the caller still gets the message"
        );
    }

    let output = format!("{} {environment:?}", logs.text());
    for secret in SECRETS.into_iter().chain([KEY]) {
        assert!(!output.contains(secret), "{secret} in {output}");
    }
    // Every call was logged, so the check above means something.
    assert!(output.contains("WAHA request done"), "{output}");
    assert_eq!(
        output.matches("WAHA request failed").count(),
        1 + 2 * 4,
        "{output}"
    );
}
