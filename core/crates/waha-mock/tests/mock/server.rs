//! `GET /ping` and `GET /api/server/version` (R2, AC1).

use serde_json::json;
use waha_mock::{Engine, MockConfig};

use crate::common::{get, get_with_key, keys, start, start_with};

#[tokio::test]
async fn ping_answers_pong_without_a_key() {
    let mock = start().await;
    let (status, body) = get_with_key(&mock, "/ping", None).await;
    assert_eq!(status, 200);
    assert_eq!(body, json!({ "message": "pong" }));
}

#[tokio::test]
async fn version_has_the_waha_environment_shape() {
    let mock = start().await;
    let (status, body) = get(&mock, "/api/server/version").await;
    assert_eq!(status, 200);
    assert_eq!(
        keys(&body),
        ["browser", "engine", "platform", "tier", "version", "worker"]
    );
    assert_eq!(body["version"], "2026.10.1");
    assert_eq!(body["engine"], "GOWS");
    assert!(body["tier"].is_string());
    assert!(body["platform"].is_string());
    assert!(body["worker"]["id"].is_string());
}

#[tokio::test]
async fn version_follows_the_configured_engine_and_version() {
    let mock = start_with(MockConfig {
        engine: Engine::Noweb,
        version: "2026.3.1".to_owned(),
        ..MockConfig::default()
    })
    .await;
    let (_, body) = get(&mock, "/api/server/version").await;
    assert_eq!(body["engine"], "NOWEB");
    assert_eq!(body["version"], "2026.3.1");
}

/// Spec M2-01, R7: exactly the configured variables, with or without `all`.
#[tokio::test]
async fn environment_returns_the_configured_variables() {
    let env = [("WHATSAPP_DEFAULT_ENGINE", "GOWS"), ("TZ", "UTC")];
    let mock = start_with(MockConfig {
        server_env: env
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .into(),
        ..MockConfig::default()
    })
    .await;
    for path in [
        "/api/server/environment",
        "/api/server/environment?all=true",
    ] {
        let (status, body) = get(&mock, path).await;
        assert_eq!(status, 200, "{path}");
        assert_eq!(
            body,
            json!({ "WHATSAPP_DEFAULT_ENGINE": "GOWS", "TZ": "UTC" }),
            "{path}"
        );
    }
    let (_, body) = get(&start().await, "/api/server/environment").await;
    assert_eq!(body, json!({}), "none by default");
    let (status, _) = get_with_key(&mock, "/api/server/environment", None).await;
    assert_eq!(status, 401);
}
