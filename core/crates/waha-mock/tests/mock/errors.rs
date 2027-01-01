//! Error injection by method, path, status, body and count (spec M2-01: R10,
//! AC3).

use serde_json::{Value, json};
use waha_mock::seed::{ENGLISH_CHAT, SESSION};
use waha_mock::{Fault, MockError};

use crate::common::{KEY, call, get, post_json, start};

/// Each status R10 names, on a route the mock has and on one it hasn't.
#[tokio::test]
async fn every_status_can_be_injected_on_any_route() {
    let mock = start().await;
    let session = format!("/api/sessions/{SESSION}/restart");
    for (status, message) in [
        (403, "Forbidden"),
        (422, "Unprocessable Entity"),
        (463, "server returned error 463"),
        (475, "server returned error 475"),
        (501, "Not Implemented"),
    ] {
        for path in [session.as_str(), "/api/sendText"] {
            mock.fault(path, Fault::status(status)).expect("valid");
            let (got, body) = call(&mock, "POST", path, Some(&json!({}))).await;
            assert_eq!(got, status, "{path}");
            assert_eq!(
                body,
                json!({ "message": message, "statusCode": status }),
                "{path}"
            );
        }
    }
    assert_eq!(call(&mock, "POST", &session, None).await.0, 201, "used up");
}

#[tokio::test]
async fn an_injected_error_can_carry_its_own_body() {
    let mock = start().await;
    let body = json!({ "statusCode": 500, "message": "send failed: server returned error 463" });
    mock.fault(
        "/api/sendText",
        Fault::status(500).body(body.clone()).times(2),
    )
    .expect("valid");
    let send = json!({ "session": SESSION, "chatId": ENGLISH_CHAT, "text": "hi" });
    for _ in 0..2 {
        let (status, answer) = call(&mock, "POST", "/api/sendText", Some(&send)).await;
        assert_eq!((status.as_u16(), &answer), (500, &body));
    }
    // The count is used up: the route answers (spec M4-01 added it).
    let (status, _) = call(&mock, "POST", "/api/sendText", Some(&send)).await;
    assert_eq!(status, 201, "the count is used up");
}

#[tokio::test]
async fn an_error_for_one_method_leaves_the_others_alone() {
    let mock = start().await;
    let path = format!("/api/sessions/{SESSION}");
    mock.fault("/api/sessions/{session}", Fault::status(422).method("put"))
        .expect("valid");
    assert_eq!(get(&mock, &path).await.0, 200);
    let body = json!({ "config": {} });
    assert_eq!(call(&mock, "PUT", &path, Some(&body)).await.0, 422);
    assert_eq!(call(&mock, "PUT", &path, Some(&body)).await.0, 200);
}

#[tokio::test]
async fn errors_are_injected_over_http() {
    let mock = start().await;
    let path = format!("/api/sessions/{SESSION}/restart");
    let rule = json!({
        "method": "POST", "path": "/api/sessions/{session}/restart",
        "status": 463, "body": { "message": "timelocked" }, "count": 2
    });
    let (status, _) = post_json(&mock, "/__mock/errors", Some(KEY), &rule).await;
    assert_eq!(status, 204);
    for expected in [463, 463, 201] {
        let (status, body) = call(&mock, "POST", &path, None).await;
        assert_eq!(status, expected);
        if expected == 463 {
            assert_eq!(body, json!({ "message": "timelocked" }));
        }
    }
    let rule = json!({ "path": "/api/sessions", "status": 403 });
    post_json(&mock, "/__mock/errors", Some(KEY), &rule).await;
    assert_eq!(get(&mock, "/api/sessions").await.0, 403, "any method, once");
    assert_eq!(get(&mock, "/api/sessions").await.0, 200);
}

#[tokio::test]
async fn an_invalid_error_rule_is_rejected() {
    let mock = start().await;
    for fault in [
        Fault::status(500).method(""),
        Fault::status(500).method("PO ST"),
        Fault::barrier(2).body(Value::Null),
    ] {
        let result = mock.fault("/api/sessions", fault.clone());
        assert!(
            matches!(result, Err(MockError::InvalidFault(_))),
            "{fault:?}: {result:?}"
        );
    }
    for rule in [
        json!({ "path": "no-slash", "status": 500 }),
        json!({ "path": "/api/sessions", "status": 200 }),
        json!({ "path": "/api/sessions", "status": 500, "count": 0 }),
        json!({ "path": "/api/sessions", "status": 500, "times": 2 }),
    ] {
        let (status, _) = post_json(&mock, "/__mock/errors", Some(KEY), &rule).await;
        assert_eq!(status, 422, "{rule}");
    }
    assert_eq!(get(&mock, "/api/sessions").await.0, 200, "nothing injected");
}
