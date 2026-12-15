//! The request log: what it records, `max_in_flight`, and that key values
//! never reach it (M3-02: R7, AC5).

use std::time::Duration;

use serde_json::{Value, json};
use tokio::task::JoinSet;
use waha_mock::seed::SESSION;
use waha_mock::{Fault, MockConfig};

use crate::common::{
    KEY, call, client, eventually, get, get_with_key, keys, post_json, post_raw, start, start_with,
    ws, ws_connect,
};

fn pairs(query: &[(&str, &str)]) -> Vec<(String, String)> {
    query
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect()
}

#[tokio::test]
async fn the_request_log_records_method_path_query_key_status_and_times() {
    let mock = start().await;
    let path = format!("/api/{SESSION}/chats/22222222222%40c.us/messages");
    get(&mock, &format!("{path}?limit=5&sortOrder=asc")).await;
    get_with_key(&mock, "/api/sessions", None).await;
    let presence = json!({ "presence": "offline" });
    post_json(
        &mock,
        &format!("/api/{SESSION}/presence"),
        Some(KEY),
        &presence,
    )
    .await;

    let records = mock.requests();
    assert_eq!(records.len(), 3, "{records:#?}");
    let first = &records[0];
    assert_eq!(first.method, "GET");
    assert_eq!(first.path, path, "the raw path, %40 and all");
    assert_eq!(first.query, pairs(&[("limit", "5"), ("sortOrder", "asc")]));
    assert!(first.key_present);
    assert_eq!(first.status, Some(200));
    assert!(first.started <= first.ended);
    let second = &records[1];
    assert_eq!((second.status, second.key_present), (Some(401), false));
    let third = &records[2];
    assert_eq!((third.method.as_str(), third.status), ("POST", Some(201)));
    assert!(records.windows(2).all(|w| w[0].started <= w[1].started));

    // The HTTP view shows the same records.
    let (status, listed) = get(&mock, "/_mock/requests").await;
    assert_eq!(status, 200);
    let listed = listed.as_array().expect("a list");
    assert_eq!(listed.len(), 3);
    assert_eq!(
        keys(&listed[0]),
        [
            "endedUs",
            "keyPresent",
            "method",
            "path",
            "query",
            "startedUs",
            "status"
        ]
    );
    assert_eq!(listed[0]["path"], path.as_str());
    assert_eq!(
        listed[0]["query"],
        json!([["limit", "5"], ["sortOrder", "asc"]])
    );
    assert_eq!(listed[1]["keyPresent"], false);
    assert_eq!(listed[2]["status"], 201);
}

#[tokio::test]
async fn ten_parallel_calls_show_max_in_flight_ten() {
    let mock = start().await;
    let overview = format!("/api/{SESSION}/chats/overview");
    // Each call waits until all ten have arrived, so they overlap for sure; a
    // client that sent them one by one would never get an answer.
    mock.fault("/api/{session}/chats/overview", Fault::barrier(10))
        .expect("a valid fault");
    let mut calls = JoinSet::new();
    for _ in 0..10 {
        let request = client()
            .get(format!("{}{overview}", mock.base_url()))
            .header("X-Api-Key", KEY);
        calls.spawn(async move { request.send().await.map(|response| response.status()) });
    }
    let mut statuses = Vec::new();
    while let Some(joined) = calls.join_next().await {
        statuses.push(
            joined
                .expect("the task ran")
                .expect("the call completes")
                .as_u16(),
        );
    }
    assert_eq!(statuses, [200; 10]);
    assert_eq!(mock.max_in_flight(&overview), 10);
    assert_eq!(mock.max_in_flight("/api/"), 10);
    assert_eq!(mock.max_in_flight("/api/sessions"), 0);
}

#[tokio::test]
async fn a_call_the_client_gives_up_on_is_still_logged() {
    let mock = start().await;
    // Held far longer than the client waits, so only the client going away
    // ends the first call.
    mock.fault("/api/sessions", Fault::delay(Duration::from_secs(600)))
        .expect("a valid fault");
    let impatient = reqwest::Client::builder()
        .timeout(Duration::from_millis(250))
        .no_proxy()
        .build()
        .expect("the client builds");
    let gave_up = impatient
        .get(format!("{}/api/sessions", mock.base_url()))
        .header("X-Api-Key", KEY)
        .send()
        .await;
    assert!(
        gave_up.is_err_and(|error| error.is_timeout()),
        "the client gives up"
    );
    // The retry: the fault is used up, so the mock answers it.
    assert_eq!(get(&mock, "/api/sessions").await.0, 200);

    eventually("both calls are logged", || mock.requests().len() == 2).await;
    let records = mock.requests();
    let statuses: Vec<Option<u16>> = records.iter().map(|record| record.status).collect();
    assert_eq!(statuses, [None, Some(200)], "{records:#?}");
    assert!(records[0].started <= records[0].ended);
    let (_, listed) = get(&mock, "/_mock/requests").await;
    assert_eq!(listed[0]["path"], "/api/sessions", "{listed}");
    assert_eq!(listed[0]["status"], Value::Null, "no answer was sent");
    assert_eq!(listed[1]["status"], 200, "{listed}");
}

#[tokio::test]
async fn sequential_calls_show_max_in_flight_one() {
    let mock = start().await;
    for _ in 0..3 {
        get(&mock, "/api/sessions").await;
    }
    assert_eq!(mock.max_in_flight("/api/sessions"), 1);
    assert_eq!(mock.requests().len(), 3);
}

#[tokio::test]
async fn max_in_flight_matches_a_decoded_prefix() {
    let mock = start().await;
    get(
        &mock,
        &format!("/api/{SESSION}/chats/22222222222%40c.us/messages"),
    )
    .await;
    assert_eq!(
        mock.max_in_flight(&format!("/api/{SESSION}/chats/22222222222@c.us")),
        1
    );
    assert_eq!(
        mock.max_in_flight(&format!("/api/{SESSION}/chats/22222222222%40c.us")),
        1
    );
}

const SECRET: &str = "s3cr3t-key-0042";

#[tokio::test]
async fn key_values_never_appear_in_the_request_log() {
    let mock = start_with(MockConfig {
        api_key: SECRET.to_owned(),
        ..MockConfig::default()
    })
    .await;
    get_with_key(&mock, "/api/sessions", Some(SECRET)).await;
    for path in [
        format!("/api/sessions?x-api-key={SECRET}"),
        format!("/api/sessions?X-API-KEY={SECRET}"),
        "/api/sessions?x-api-key=s3cr3t-wrong-guess".to_owned(),
        format!("/api/sessions?apiKey={SECRET}"),
        format!("/api/sessions?next=%2Fws%3Fx-api-key%3D{SECRET}"),
        // Percent-encoded copies, in a value and in the path.
        "/api/sessions?next=s3cr3t%2Dkey%2D0042".to_owned(),
        format!("/api/{SECRET}/chats/overview"),
        "/api/s3cr3t%2Dkey%2D0042/chats/overview".to_owned(),
        "/api/%73%33%63%72%33%74%2D%6B%65%79%2D%30%30%34%32/chats".to_owned(),
    ] {
        get_with_key(&mock, &path, None).await;
    }
    let _socket = ws(&mock, &format!("x-api-key={SECRET}&session=*&events=*")).await;
    let _ = ws_connect(&mock, "x-api-key=s3cr3t-wrong-guess&session=*").await;

    let records = mock.requests();
    assert!(records.len() >= 12, "{records:#?}");
    let response = client()
        .get(format!("{}/_mock/requests", mock.base_url()))
        .header("X-Api-Key", SECRET)
        .send()
        .await
        .expect("the request completes");
    let listed = response.text().await.expect("a body");
    let printed = format!("{records:?}");
    for text in [&listed, &printed] {
        for leak in ["s3cr3t", "key%2D0042", "%30%30%34%32"] {
            assert!(!text.contains(leak), "{leak} leaked into {text}");
        }
    }
    let listed: Value = serde_json::from_str(&listed).expect("JSON");
    assert!(
        listed
            .as_array()
            .expect("a list")
            .iter()
            .any(|record| record["query"]
                .as_array()
                .is_some_and(|query| query.contains(&json!(["x-api-key", "***"])))),
        "the key is masked, not dropped"
    );
    assert!(
        records.iter().any(|record| record.path == "/api/***/chats"),
        "an encoded copy in the path is masked: {records:#?}"
    );
}

#[tokio::test]
async fn control_routes_are_not_logged() {
    let mock = start().await;
    let emit = json!({ "session": SESSION, "event": "session.status", "payload": {} });
    post_json(&mock, "/_mock/emit", Some(KEY), &emit).await;
    let fault = json!({ "route": "/api/nothing", "status": 500 });
    post_json(&mock, "/_mock/fault", Some(KEY), &fault).await;
    get(&mock, "/_mock/requests").await;
    assert_eq!(mock.requests(), Vec::new());

    // The redirect is a request a client under test makes, so it is logged.
    get(&mock, "/_mock/redirect/a.jpg").await;
    let records = mock.requests();
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].path, "/_mock/redirect/a.jpg");
}

#[tokio::test]
async fn the_request_log_needs_the_key() {
    let mock = start().await;
    let (status, _) = get_with_key(&mock, "/_mock/requests", None).await;
    assert_eq!(status, 401);
}

/// Spec M2-01, R12: the JSON body too, with the key masked in it.
#[tokio::test]
async fn the_request_log_keeps_json_bodies() {
    let mock = start().await;
    let body = json!({ "config": { "metadata": { "a": 1 }, "note": format!("key {KEY}") } });
    let masked = json!({ "config": { "metadata": { "a": 1 }, "note": "key ***" } });
    let path = "/api/sessions/sales";
    let (status, dto) = call(&mock, "PUT", path, Some(&body)).await;
    assert_eq!(status, 200);
    assert_eq!(dto["config"], body["config"], "the route still reads it");
    get(&mock, path).await;
    post_raw(&mock, "/api/sendSeen", Some("text/plain"), "not JSON").await;

    let records = mock.requests();
    let logged: Vec<_> = records
        .iter()
        .map(|r| (r.method.as_str(), r.path.as_str(), r.body.as_ref()))
        .collect();
    assert_eq!(
        logged,
        [
            ("PUT", path, Some(&masked)),
            ("GET", path, None),
            ("POST", "/api/sendSeen", None),
        ]
    );
    let (_, listed) = get(&mock, "/__mock/requests").await;
    assert_eq!(listed[0]["body"], masked);
    assert!(listed[1].get("body").is_none(), "only when there is one");
}

/// Talking to the mock itself isn't logged.
#[tokio::test]
async fn the_control_routes_are_not_logged() {
    let mock = start().await;
    for (route, body) in [
        ("scenario", json!({ "scenario": "qr_expire" })),
        ("advance", json!({ "ms": 1 })),
        ("errors", json!({ "path": "/api/x", "status": 422 })),
    ] {
        let path = format!("/__mock/{route}");
        let (status, _) = post_json(&mock, &path, Some(KEY), &body).await;
        assert!(status.is_success(), "{path}: {status}");
    }
    assert!(mock.requests().is_empty(), "{:?}", mock.requests());
}
