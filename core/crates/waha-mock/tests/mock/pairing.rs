//! The pairing routes (spec M2-01: R6).

use std::time::Duration;

use serde_json::{Value, json};
use waha_mock::seed::{SESSION, STOPPED_SESSION};
use waha_mock::{MockHandle, Scenario};

use crate::common::{call, get, start};

const QR: &str = "/api/default/auth/qr?format=raw";
const CODE: &str = "/api/default/auth/request-code";
const CHALLENGE: &str = "/api/default/auth/passkey/challenge";
const CONFIRMATION: &str = "/api/default/auth/passkey/confirmation";

/// Research sessions §4.8.
fn assertion() -> Value {
    json!({
        "id": "AX8bTgH2", "rawId": "AX8bTgH2", "type": "public-key",
        "response": { "clientDataJSON": "eyJ0eXBl", "authenticatorData": "SZYN5YgO",
                      "signature": "MEUCIQD", "userHandle": "MTIzNDU2" }
    })
}

async fn post(mock: &MockHandle, path: &str, body: Option<&Value>) -> (u16, Value) {
    let (status, body) = call(mock, "POST", path, body).await;
    (status.as_u16(), body)
}

async fn status_of(mock: &MockHandle, path: &str) -> u16 {
    get(mock, path).await.0.as_u16()
}

async fn session_status(mock: &MockHandle) -> Value {
    get(mock, "/api/sessions/default").await.1["status"].clone()
}

#[tokio::test]
async fn the_qr_code_is_there_only_while_the_session_waits_for_a_scan() {
    let mock = start().await;
    assert_eq!(status_of(&mock, QR).await, 422, "WORKING");
    assert_eq!(
        status_of(&mock, "/api/sales/auth/qr?format=raw").await,
        422,
        "STOPPED"
    );
    mock.start_scenario(SESSION, Scenario::QrExpire)
        .expect("plays");
    let (status, body) = get(&mock, QR).await;
    assert_eq!((status.as_u16(), body), (200, json!({ "value": "qr-1" })));
    assert_eq!(
        status_of(&mock, "/api/nobody/auth/qr?format=raw").await,
        404
    );
}

/// WAHA answers an image by default (research sessions §3.2). The mock has
/// none, and says so instead of sending something else.
#[tokio::test]
async fn other_qr_formats_are_not_implemented() {
    let mock = start().await;
    mock.start_scenario(SESSION, Scenario::QrExpire)
        .expect("plays");
    for path in ["/api/default/auth/qr", "/api/default/auth/qr?format=image"] {
        assert_eq!(status_of(&mock, path).await, 501, "{path}");
    }
}

#[tokio::test]
async fn request_code_answers_a_code_while_the_session_waits_for_a_scan() {
    let mock = start().await;
    let body = json!({ "phoneNumber": "12132132130" });
    assert_eq!(post(&mock, CODE, Some(&body)).await.0, 422, "WORKING");
    mock.start_scenario(SESSION, Scenario::QrExpire)
        .expect("plays");
    assert_eq!(
        post(&mock, CODE, Some(&body)).await,
        (201, json!({ "code": "ABCD-ABCD" }))
    );
    for bad in [
        json!({}),
        json!({ "phoneNumber": "" }),
        json!({ "phoneNumber": 1 }),
    ] {
        assert_eq!(post(&mock, CODE, Some(&bad)).await.0, 400, "{bad}");
    }
    let path = "/api/nobody/auth/request-code";
    assert_eq!(post(&mock, path, Some(&body)).await.0, 404);
}

/// The code belongs on the screen before the phone accepts it, so WORKING
/// comes on the clock, after the answer.
#[tokio::test]
async fn a_requested_code_works_ten_seconds_later() {
    let mock = start().await;
    mock.start_scenario(SESSION, Scenario::PhoneCode)
        .expect("plays");
    mock.advance_clock(Duration::from_secs(3600));
    assert_eq!(session_status(&mock).await, "SCAN_QR_CODE", "still waiting");
    let body = json!({ "phoneNumber": "12132132130" });
    assert_eq!(post(&mock, CODE, Some(&body)).await.0, 201);
    assert_eq!(session_status(&mock).await, "SCAN_QR_CODE");
    mock.advance_clock(Duration::from_secs(10));
    assert_eq!(session_status(&mock).await, "WORKING");
}

#[tokio::test]
async fn passkey_routes_answer_422_unless_their_step_is_pending() {
    let mock = start().await;
    let (submit, confirm) = (
        "/api/default/auth/passkey",
        "/api/default/auth/passkey/confirm",
    );
    let nothing_pending = async |step: &str| {
        assert_eq!(status_of(&mock, CHALLENGE).await, 422, "{step}");
        assert_eq!(status_of(&mock, CONFIRMATION).await, 422, "{step}");
        assert_eq!(
            post(&mock, submit, Some(&assertion())).await.0,
            422,
            "{step}"
        );
        assert_eq!(post(&mock, confirm, None).await.0, 422, "{step}");
    };
    nothing_pending("WORKING from the start").await;

    mock.start_scenario(SESSION, Scenario::Passkey)
        .expect("plays");
    let (status, challenge) = get(&mock, CHALLENGE).await;
    assert_eq!(status, 200);
    assert_eq!(challenge["rpId"], "web.whatsapp.com");
    assert_eq!(status_of(&mock, CONFIRMATION).await, 422);
    assert_eq!(post(&mock, confirm, None).await.0, 422, "too early");
    assert_eq!(post(&mock, submit, Some(&json!([]))).await.0, 400);

    assert_eq!(post(&mock, submit, Some(&assertion())).await.0, 201);
    assert_eq!(session_status(&mock).await, "PASSKEY_CONFIRMATION_REQUIRED");
    assert_eq!(status_of(&mock, CHALLENGE).await, 422, "answered");
    let (status, code) = get(&mock, CONFIRMATION).await;
    assert_eq!((status.as_u16(), code), (200, json!({ "code": "1234" })));

    assert_eq!(post(&mock, confirm, None).await.0, 201);
    assert_eq!(session_status(&mock).await, "WORKING");
    nothing_pending("authorized").await;

    mock.start_scenario(SESSION, Scenario::Passkey)
        .expect("plays");
    call(&mock, "POST", "/api/sessions/default/stop", None).await;
    nothing_pending("stopped").await;
}

#[tokio::test]
async fn passkey_routes_answer_404_for_an_unknown_session() {
    let mock = start().await;
    for (method, route) in [
        ("GET", "passkey/challenge"),
        ("GET", "passkey/confirmation"),
        ("POST", "passkey"),
        ("POST", "passkey/confirm"),
    ] {
        let path = format!("/api/nobody/auth/{route}");
        let (status, _) = call(&mock, method, &path, Some(&json!({}))).await;
        assert_eq!(status, 404, "{method} {path}");
    }
    assert_eq!(
        status_of(
            &mock,
            &format!("/api/{STOPPED_SESSION}/auth/passkey/challenge")
        )
        .await,
        422
    );
}
