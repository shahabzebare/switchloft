//! Media files through the real client, `waha-api`'s `get_file` (spec
//! M3-12, AC2): the key goes to the mock's `/api/files/` and to the first
//! hop of its redirect, and never to the foreign origin. The test sits here
//! because waha-api's own tests use wiremock.

use std::num::NonZeroU32;
use std::time::Duration;

use waha_api::{ApiKey, ClientConfig, FileBody, RateLimit, Url, WahaClient};
use waha_mock::MockHandle;
use waha_mock::seed::{ENGLISH_CHAT, SESSION};

use crate::common::{KEY, encoded, get, start};

fn client(mock: &MockHandle) -> WahaClient {
    let mut config = ClientConfig::new(Url::parse(mock.base_url()).expect("a URL"));
    config.api_key = Some(ApiKey::new(KEY));
    let many = NonZeroU32::new(10_000).expect("not zero");
    config.session_rate = RateLimit::new(many, many);
    config.server_rate = RateLimit::new(many, many);
    WahaClient::new(config).expect("a client")
}

async fn read_all(body: &mut FileBody) -> Vec<u8> {
    let mut all = Vec::new();
    while let Some(chunk) = body.chunk().await.expect("the body reads") {
        all.extend_from_slice(&chunk);
    }
    all
}

/// The URL of the English chat's image, created by `downloadMedia=true`.
async fn image_url(mock: &MockHandle) -> Url {
    let path = format!(
        "/api/{SESSION}/chats/{}/messages?limit=100&downloadMedia=true",
        encoded(ENGLISH_CHAT)
    );
    let (_, page) = get(mock, &path).await;
    let url = page
        .as_array()
        .expect("a list")
        .iter()
        .find(|message| message["media"]["mimetype"] == "image/jpeg")
        .and_then(|message| message["media"]["url"].as_str())
        .map(str::to_owned)
        .expect("an image with a URL");
    Url::parse(&url).expect("a URL")
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8])
}

/// The last request the mock logged under `prefix`: whether it had the key,
/// and its status.
fn last_request(mock: &MockHandle, prefix: &str) -> (bool, Option<u16>) {
    mock.requests()
        .into_iter()
        .rev()
        .find(|request| request.path.starts_with(prefix))
        .map(|request| (request.key_present, request.status))
        .expect("a request")
}

/// AC2 (R5): the mock's own file gets the key, so the mock serves it.
#[tokio::test]
async fn a_file_on_the_mock_gets_the_key() {
    let mock = start().await;
    let client = client(&mock);
    let url = image_url(&mock).await;
    let mut body = client.get_file(url).await.expect("the file comes");
    assert_eq!(body.content_type(), Some("image/jpeg"));
    assert!(is_jpeg(&read_all(&mut body).await));
    assert_eq!(last_request(&mock, "/api/files/"), (true, Some(200)));
}

/// AC2 (R5, R11): the foreign origin never gets the key: fetched directly,
/// or through the mock's redirect, whose own hop has it.
#[tokio::test]
async fn the_foreign_origin_never_gets_the_key() {
    let mock = start().await;
    let foreign = mock.start_foreign_origin().await.expect("it starts");
    let client = client(&mock);

    let direct = Url::parse(&format!(
        "{}/bucket/default/photo.jpg?X-Amz-Signature=abc",
        foreign.base_url()
    ))
    .expect("a URL");
    let mut body = client.get_file(direct).await.expect("the file comes");
    assert!(is_jpeg(&read_all(&mut body).await));
    assert_eq!((foreign.request_count(), foreign.saw_api_key()), (1, false));

    let redirected = Url::parse(&format!(
        "{}/_mock/redirect/bucket/default/photo.jpg?X-Amz-Signature=abc",
        mock.base_url()
    ))
    .expect("a URL");
    let mut body = client.get_file(redirected).await.expect("the file comes");
    assert!(is_jpeg(&read_all(&mut body).await));
    assert_eq!((foreign.request_count(), foreign.saw_api_key()), (2, false));
    assert_eq!(last_request(&mock, "/_mock/redirect/"), (true, Some(307)));
}

/// R6: a file past its lifetime is a 404 the client can tell.
#[tokio::test]
async fn an_expired_file_is_a_404() {
    let mock = start().await;
    let client = client(&mock);
    let url = image_url(&mock).await;
    mock.advance_clock(Duration::from_secs(180));
    let error = client.get_file(url).await.expect_err("expired");
    assert_eq!(error.status(), Some(404));
}
