//! The foreign origin: a second server for S3-like and CDN-like URLs that
//! notices any API key, and the main origin's redirect to it (M3-02: R3, AC2).

use reqwest::StatusCode;
use reqwest::header::LOCATION;

use crate::common::{KEY, client, get_bytes, no_redirect_client, start};

#[tokio::test]
async fn the_foreign_origin_reports_no_key_for_a_direct_request() {
    let mock = start().await;
    let foreign = mock.start_foreign_origin().await.expect("it starts");
    assert_ne!(foreign.base_url(), mock.base_url());
    assert_eq!(foreign.request_count(), 0);

    let url = format!(
        "{}/bucket/default/photo.jpg?X-Amz-Signature=abc",
        foreign.base_url()
    );
    let fetched = get_bytes(&url, None).await;
    assert_eq!(fetched.status, 200);
    assert_eq!(fetched.content_type.as_deref(), Some("image/jpeg"));
    assert!(fetched.body.starts_with(&[0xFF, 0xD8]));
    assert_eq!(foreign.request_count(), 1);
    assert!(!foreign.saw_api_key());

    let other = get_bytes(
        &format!("{}/bucket/default/a.pdf", foreign.base_url()),
        None,
    )
    .await;
    assert_eq!(other.status, 200);
    assert_eq!(
        other.content_type.as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(foreign.request_count(), 2);
}

/// `GET /_mock/redirect/{path}` without following it; returns the `Location`.
async fn redirect_location(base: &str, path_and_query: &str) -> String {
    let response = no_redirect_client()
        .get(format!("{base}/_mock/redirect/{path_and_query}"))
        .header("X-Api-Key", KEY)
        .send()
        .await
        .expect("the request completes");
    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
    response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("a Location header")
        .to_owned()
}

#[tokio::test]
async fn the_foreign_origin_reports_no_key_for_a_redirect_followed_without_it() {
    let mock = start().await;
    let location = redirect_location(mock.base_url(), "bucket/default/photo.jpg?sig=abc").await;
    let foreign = mock.start_foreign_origin().await.expect("already running");
    assert_eq!(
        location,
        format!("{}/bucket/default/photo.jpg?sig=abc", foreign.base_url())
    );
    assert_eq!(
        foreign.request_count(),
        0,
        "the redirect itself sends nothing"
    );

    // A careful client follows the redirect by hand, without the key.
    let fetched = get_bytes(&location, None).await;
    assert_eq!(fetched.status, 200);
    assert_eq!(foreign.request_count(), 1);
    assert!(!foreign.saw_api_key());
}

#[tokio::test]
async fn the_redirect_drops_a_query_key() {
    let mock = start().await;
    let response = no_redirect_client()
        .get(format!(
            "{}/_mock/redirect/a.jpg?x-api-key={KEY}&X-API-KEY=x&sig=1",
            mock.base_url()
        ))
        .send()
        .await
        .expect("the request completes");
    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
    let location = response
        .headers()
        .get(LOCATION)
        .and_then(|value| value.to_str().ok())
        .expect("a Location header")
        .to_owned();
    assert!(location.ends_with("/a.jpg?sig=1"), "{location}");
    assert!(
        !location.to_ascii_lowercase().contains("api-key"),
        "{location}"
    );
}

#[tokio::test]
async fn the_redirect_needs_the_key() {
    let mock = start().await;
    let response = no_redirect_client()
        .get(format!("{}/_mock/redirect/a.jpg", mock.base_url()))
        .send()
        .await
        .expect("the request completes");
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_foreign_origin_notices_a_key_in_the_header() {
    let mock = start().await;
    let foreign = mock.start_foreign_origin().await.expect("it starts");
    let fetched = get_bytes(&format!("{}/a.jpg", foreign.base_url()), Some("anything")).await;
    assert_eq!(fetched.status, 200);
    assert!(foreign.saw_api_key());
}

#[tokio::test]
async fn the_foreign_origin_notices_a_key_in_the_query_in_any_case() {
    for name in ["x-api-key", "X-Api-Key"] {
        let mock = start().await;
        let foreign = mock.start_foreign_origin().await.expect("it starts");
        let url = format!("{}/a.jpg?{name}=anything", foreign.base_url());
        assert_eq!(get_bytes(&url, None).await.status, 200);
        assert!(foreign.saw_api_key(), "{name}");
    }
}

#[tokio::test]
async fn a_client_that_forwards_the_key_through_the_redirect_is_caught() {
    let mock = start().await;
    // reqwest's default policy keeps custom headers across origins.
    let response = client()
        .get(format!("{}/_mock/redirect/bucket/a.jpg", mock.base_url()))
        .header("X-Api-Key", KEY)
        .send()
        .await
        .expect("the request completes");
    assert_eq!(response.status(), StatusCode::OK);
    let foreign = mock.start_foreign_origin().await.expect("already running");
    assert_eq!(foreign.request_count(), 1);
    assert!(foreign.saw_api_key(), "the key leaked through the redirect");
}

#[tokio::test]
async fn start_foreign_origin_is_idempotent() {
    let mock = start().await;
    let first = mock.start_foreign_origin().await.expect("it starts");
    let second = mock.start_foreign_origin().await.expect("still running");
    assert_eq!(first.base_url(), second.base_url());
    get_bytes(&format!("{}/x.jpg", first.base_url()), None).await;
    assert_eq!(second.request_count(), 1, "one server, shared counters");
}

#[tokio::test]
async fn the_foreign_origin_stops_with_the_mock() {
    let mock = start().await;
    let foreign = mock.start_foreign_origin().await.expect("it starts");
    let url = format!("{}/x.jpg", foreign.base_url());
    assert_eq!(get_bytes(&url, None).await.status, 200);
    mock.shutdown().await;
    let refused = client().get(&url).send().await;
    assert!(refused.is_err(), "still serving: {refused:?}");
    assert_eq!(foreign.request_count(), 1, "the handle outlives the server");
}
