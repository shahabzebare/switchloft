//! Fault injection through `MockHandle::fault` and `POST /_mock/fault`
//! (M3-02: R8, AC5).

use std::time::Duration;

use serde_json::json;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, SESSION};
use waha_mock::{Fault, MockError, MockHandle};

use crate::common::{KEY, encoded, get, get_with_key, post_json, start, ws_connect};

fn overview() -> String {
    format!("/api/{SESSION}/chats/overview")
}

async fn statuses(mock: &MockHandle, path: &str, calls: usize) -> Vec<u16> {
    let mut seen = Vec::new();
    for _ in 0..calls {
        seen.push(get(mock, path).await.0.as_u16());
    }
    seen
}

#[tokio::test]
async fn an_injected_501_hits_exactly_the_next_call() {
    let mock = start().await;
    mock.fault("/api/{session}/chats/overview", Fault::status(501))
        .expect("a valid fault");
    let (status, body) = get(&mock, &overview()).await;
    assert_eq!(status, 501);
    assert_eq!(
        body,
        json!({ "message": "Not Implemented", "statusCode": 501 })
    );
    assert_eq!(statuses(&mock, &overview(), 2).await, [200, 200]);
    let logged: Vec<Option<u16>> = mock.requests().iter().map(|r| r.status).collect();
    assert_eq!(logged, [Some(501), Some(200), Some(200)]);
}

#[tokio::test]
async fn a_fault_lasts_for_n_calls() {
    let mock = start().await;
    mock.fault("/api/sessions", Fault::status(410).times(3))
        .expect("a valid fault");
    assert_eq!(
        statuses(&mock, "/api/sessions", 4).await,
        [410, 410, 410, 200]
    );
}

#[tokio::test]
async fn faults_apply_oldest_first() {
    let mock = start().await;
    mock.fault("/api/sessions", Fault::status(500))
        .expect("a valid fault");
    mock.fault("/api/{*rest}", Fault::status(404))
        .expect("a valid fault");
    assert_eq!(statuses(&mock, "/api/sessions", 3).await, [500, 404, 200]);
}

#[tokio::test]
async fn a_delay_fault_holds_the_call() {
    let mock = start().await;
    let delay = Duration::from_millis(50);
    mock.fault("/api/sessions", Fault::delay(delay))
        .expect("a valid fault");
    assert_eq!(statuses(&mock, "/api/sessions", 1).await, [200]);
    let record = &mock.requests()[0];
    assert!(
        record.ended - record.started >= delay,
        "held for {:?}",
        record.ended - record.started
    );
}

#[tokio::test]
async fn faults_can_be_injected_over_http() {
    let mock = start().await;
    let (status, _) = post_json(
        &mock,
        "/_mock/fault",
        Some(KEY),
        &json!({ "route": "/api/sessions", "status": 500, "times": 2 }),
    )
    .await;
    assert_eq!(status, 204);
    assert_eq!(statuses(&mock, "/api/sessions", 3).await, [500, 500, 200]);

    let (status, _) = post_json(
        &mock,
        "/_mock/fault",
        Some(KEY),
        &json!({ "route": "/api/sessions", "delayMs": 20 }),
    )
    .await;
    assert_eq!(status, 204);
    assert_eq!(statuses(&mock, "/api/sessions", 1).await, [200]);
    let held = mock.requests().last().map(|r| r.ended - r.started);
    assert!(held >= Some(Duration::from_millis(20)), "{held:?}");

    let (status, _) = post_json(
        &mock,
        "/_mock/fault",
        None,
        &json!({ "route": "/api/sessions", "status": 500 }),
    )
    .await;
    assert_eq!(status, 401, "the control route needs the key");
}

#[tokio::test]
async fn a_fault_matches_route_params_and_catch_alls() {
    let mock = start().await;
    let messages = |chat: &str| format!("/api/{SESSION}/chats/{}/messages", encoded(chat));
    mock.fault(
        "/api/{session}/chats/{chat_id}/messages",
        Fault::status(404),
    )
    .expect("a valid fault");
    assert_eq!(
        statuses(&mock, &messages(ENGLISH_CHAT), 2).await,
        [404, 200]
    );

    // A literal `@` in the pattern matches the `%40` the client sends.
    mock.fault(
        &format!("/api/{SESSION}/chats/{ARABIC_CHAT}/messages"),
        Fault::status(500),
    )
    .expect("a valid fault");
    assert_eq!(statuses(&mock, &messages(ENGLISH_CHAT), 1).await, [200]);
    assert_eq!(statuses(&mock, &messages(ARABIC_CHAT), 2).await, [500, 200]);

    mock.fault("/api/files/{*path}", Fault::status(410))
        .expect("a valid fault");
    let file = format!("/api/files/{SESSION}/deep/path/a.jpg");
    assert_eq!(statuses(&mock, &file, 1).await, [410]);
}

#[tokio::test]
async fn an_invalid_fault_is_rejected() {
    let mock = start().await;
    for (pattern, fault) in [
        ("api/sessions", Fault::status(500)),
        ("/api/{*rest}/x", Fault::status(500)),
        ("/api/{unclosed", Fault::status(500)),
        ("/api/sessions", Fault::status(200)),
        ("/api/sessions", Fault::status(302)),
        ("/api/sessions", Fault::status(600)),
        ("/api/sessions", Fault::status(500).times(0)),
        ("/api/sessions", Fault::barrier(0)),
    ] {
        let result = mock.fault(pattern, fault.clone());
        assert!(
            matches!(result, Err(MockError::InvalidFault(_))),
            "{pattern} {fault:?}: {result:?}"
        );
    }
    for body in [
        json!({ "route": "/api/sessions", "status": 99 }),
        json!({ "route": "/api/sessions" }),
        json!({ "route": "/api/sessions", "status": 500, "delayMs": 5 }),
        json!({ "route": "no-slash", "status": 500 }),
        json!({ "route": "/api/sessions", "status": 500, "times": 0 }),
    ] {
        let (status, answer) = post_json(&mock, "/_mock/fault", Some(KEY), &body).await;
        assert_eq!(status, 422, "{body}");
        assert_eq!(answer["statusCode"], 422, "{body}");
    }
    assert_eq!(
        statuses(&mock, "/api/sessions", 1).await,
        [200],
        "nothing was injected"
    );
}

#[tokio::test]
async fn a_barrier_must_fill_every_group_it_holds() {
    let mock = start().await;
    // 5 calls at a barrier of 10, or a 4th call at a barrier of 3, would wait
    // for calls that never come.
    for fault in [Fault::barrier(10).times(5), Fault::barrier(3).times(4)] {
        let result = mock.fault("/api/sessions", fault.clone());
        assert!(
            matches!(result, Err(MockError::InvalidFault(_))),
            "{fault:?}: {result:?}"
        );
    }
    let (status, _) = post_json(
        &mock,
        "/_mock/fault",
        Some(KEY),
        &json!({ "route": "/api/sessions", "barrier": 10, "times": 5 }),
    )
    .await;
    assert_eq!(status, 422);
    // Whole groups are fine: two groups of 2.
    mock.fault("/api/sessions", Fault::barrier(2).times(4))
        .expect("a valid fault");
}

#[tokio::test]
async fn a_route_with_a_query_or_fragment_is_rejected() {
    let mock = start().await;
    // A path never holds `?` or `#`, so such a fault could never fire.
    for pattern in ["/api/sessions?all=true", "/api/sessions#top"] {
        let result = mock.fault(pattern, Fault::status(500));
        assert!(
            matches!(result, Err(MockError::InvalidFault(_))),
            "{pattern}: {result:?}"
        );
    }
    let (status, _) = post_json(
        &mock,
        "/_mock/fault",
        Some(KEY),
        &json!({ "route": "/api/sessions?all=true", "status": 500 }),
    )
    .await;
    assert_eq!(status, 422);
}

#[tokio::test]
async fn an_unknown_fault_field_is_rejected() {
    let mock = start().await;
    // A typo must not quietly inject a single fault.
    let (status, answer) = post_json(
        &mock,
        "/_mock/fault",
        Some(KEY),
        &json!({ "route": "/api/sessions", "status": 500, "time": 3 }),
    )
    .await;
    assert_eq!(status, 422, "{answer}");
    assert_eq!(
        statuses(&mock, "/api/sessions", 1).await,
        [200],
        "nothing was injected"
    );
}

#[tokio::test]
async fn a_request_without_the_key_does_not_use_up_a_fault() {
    let mock = start().await;
    mock.fault("/api/{session}/chats/overview", Fault::status(501))
        .expect("a valid fault");
    let (status, _) = get_with_key(&mock, &overview(), None).await;
    assert_eq!(status, 401, "the key check comes first");
    let (status, _) = get_with_key(&mock, &overview(), Some("wrong")).await;
    assert_eq!(status, 401);
    assert_eq!(statuses(&mock, &overview(), 2).await, [501, 200]);
}

#[tokio::test]
async fn a_socket_without_the_key_does_not_use_up_a_fault() {
    let mock = start().await;
    mock.fault("/ws", Fault::status(503))
        .expect("a valid fault");
    for query in ["session=*", "x-api-key=wrong&session=*"] {
        assert_eq!(
            ws_connect(&mock, query).await.err(),
            Some(401),
            "{query}: the key check comes first"
        );
    }
    let keyed = format!("x-api-key={KEY}&session=*");
    assert_eq!(ws_connect(&mock, &keyed).await.err(), Some(503));
    assert!(
        ws_connect(&mock, &keyed).await.is_ok(),
        "the fault is used up"
    );
}

#[tokio::test]
async fn control_routes_are_never_faulted() {
    let mock = start().await;
    mock.fault("/_mock/{*rest}", Fault::status(500))
        .expect("a valid fault");
    let (status, _) = get(&mock, "/_mock/requests").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn an_unimplemented_route_can_answer_501() {
    let mock = start().await;
    let labels = format!("/api/{SESSION}/labels");
    mock.fault("/api/{session}/labels", Fault::status(501))
        .expect("a valid fault");
    assert_eq!(statuses(&mock, &labels, 2).await, [501, 404]);
}
