//! Media files: `downloadMedia=true` creates them, they expire on the mock
//! clock, need the key, and `media.url` can name another host (M3-02: R2, AC2).

use std::time::Duration;

use serde_json::{Value, json};
use waha_mock::seed::{ENGLISH_CHAT, GROUP_CHAT, SESSION};
use waha_mock::{MockConfig, MockHandle};

use crate::common::{KEY, encoded, get, get_bytes, start, start_with};

fn messages_path(chat: &str, query: &str) -> String {
    format!("/api/{SESSION}/chats/{}/messages?{query}", encoded(chat))
}

/// The seed's media messages in `chat` with the given `mimetype`.
async fn media_message(mock: &MockHandle, chat: &str, query: &str, mimetype: &str) -> Value {
    let (_, page) = get(mock, &messages_path(chat, query)).await;
    page.as_array()
        .expect("a list")
        .iter()
        .find(|message| message["media"]["mimetype"] == mimetype)
        .cloned()
        .unwrap_or_else(|| panic!("a {mimetype} message in {chat}"))
}

/// Lists the English chat with `downloadMedia=true` and returns the image's URL.
async fn download_image(mock: &MockHandle) -> String {
    let image = media_message(mock, ENGLISH_CHAT, "limit=100", "image/jpeg").await;
    image["media"]["url"]
        .as_str()
        .expect("a media url")
        .to_owned()
}

fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8]) && bytes.ends_with(&[0xFF, 0xD9])
}

#[tokio::test]
async fn a_downloaded_file_is_served_until_the_lifetime_passes() {
    let mock = start().await;
    let url = download_image(&mock).await;
    assert!(
        url.starts_with(&format!("{}/api/files/", mock.base_url())),
        "{url}"
    );

    let fresh = get_bytes(&url, Some(KEY)).await;
    assert_eq!(fresh.status, 200);
    assert_eq!(fresh.content_type.as_deref(), Some("image/jpeg"));
    assert!(is_jpeg(&fresh.body), "a real JPEG");

    mock.advance_clock(Duration::from_millis(179_999));
    assert_eq!(
        get_bytes(&url, Some(KEY)).await.status,
        200,
        "just before 180 s"
    );
    mock.advance_clock(Duration::from_millis(1));
    let expired = get_bytes(&url, Some(KEY)).await;
    assert_eq!(expired.status, 404, "gone at 180 s");
    let body: Value = serde_json::from_slice(&expired.body).expect("WAHA's error body");
    assert_eq!(body["statusCode"], 404);
}

#[tokio::test]
async fn files_lifetime_zero_never_expires() {
    let mock = start_with(MockConfig {
        files_lifetime: Duration::ZERO,
        ..MockConfig::default()
    })
    .await;
    let url = download_image(&mock).await;
    mock.advance_clock(Duration::from_secs(365 * 24 * 3600));
    assert_eq!(get_bytes(&url, Some(KEY)).await.status, 200);
}

#[tokio::test]
async fn a_custom_files_lifetime_is_honoured() {
    let mock = start_with(MockConfig {
        files_lifetime: Duration::from_secs(10),
        ..MockConfig::default()
    })
    .await;
    let url = download_image(&mock).await;
    mock.advance_clock(Duration::from_millis(9_999));
    assert_eq!(get_bytes(&url, Some(KEY)).await.status, 200);
    mock.advance_clock(Duration::from_millis(1));
    assert_eq!(get_bytes(&url, Some(KEY)).await.status, 404);
}

#[tokio::test]
async fn downloading_again_recreates_an_expired_file() {
    let mock = start().await;
    let image = media_message(&mock, ENGLISH_CHAT, "limit=100", "image/jpeg").await;
    let url = image["media"]["url"].as_str().expect("a url").to_owned();
    mock.advance_clock(Duration::from_secs(180));
    assert_eq!(get_bytes(&url, Some(KEY)).await.status, 404);

    // The client's fallback: fetch the one message with downloadMedia=true.
    let id = image["id"].as_str().expect("an id");
    let path = format!(
        "/api/{SESSION}/chats/{}/messages/{}?downloadMedia=true",
        encoded(ENGLISH_CHAT),
        encoded(id)
    );
    let (status, again) = get(&mock, &path).await;
    assert_eq!(status, 200);
    assert_eq!(again["media"]["url"], url.as_str(), "the same name again");
    assert_eq!(get_bytes(&url, Some(KEY)).await.status, 200);
}

#[tokio::test]
async fn a_file_that_was_never_downloaded_is_404() {
    // The same seed gives the same file names, so one mock tells the name.
    let other = start().await;
    let url = download_image(&other).await;
    let path = url.trim_start_matches(other.base_url()).to_owned();

    let mock = start().await;
    let hidden = media_message(
        &mock,
        ENGLISH_CHAT,
        "limit=100&downloadMedia=false",
        "image/jpeg",
    )
    .await;
    assert_eq!(hidden["media"]["url"], Value::Null);
    let fetched = get_bytes(&format!("{}{path}", mock.base_url()), Some(KEY)).await;
    assert_eq!(fetched.status, 404, "downloadMedia=false creates no file");
    let unknown = format!("{}/api/files/{SESSION}/NOPE.jpg", mock.base_url());
    assert_eq!(get_bytes(&unknown, Some(KEY)).await.status, 404);
}

#[tokio::test]
async fn files_need_the_key_in_the_header_or_query() {
    let mock = start().await;
    let url = download_image(&mock).await;
    assert_eq!(get_bytes(&url, None).await.status, 401);
    assert_eq!(get_bytes(&url, Some("wrong")).await.status, 401);
    assert_eq!(get_bytes(&url, Some(KEY)).await.status, 200);
    let with_query = get_bytes(&format!("{url}?x-api-key={KEY}"), None).await;
    assert_eq!(with_query.status, 200);
}

#[tokio::test]
async fn other_media_types_get_their_mimetype() {
    let mock = start().await;
    let pdf = media_message(&mock, GROUP_CHAT, "limit=100", "application/pdf").await;
    let url = pdf["media"]["url"].as_str().expect("a url");
    let fetched = get_bytes(url, Some(KEY)).await;
    assert_eq!(fetched.status, 200);
    assert_eq!(fetched.content_type.as_deref(), Some("application/pdf"));
    assert!(!fetched.body.is_empty());
}

#[tokio::test]
async fn media_url_host_replaces_the_host_in_media_urls() {
    let mock = start_with(MockConfig {
        media_url_host: Some("localhost:3000".to_owned()),
        ..MockConfig::default()
    })
    .await;
    let url = download_image(&mock).await;
    let path = url
        .strip_prefix("http://localhost:3000")
        .unwrap_or_else(|| panic!("{url} uses the configured host"));
    assert!(path.starts_with("/api/files/"), "{path}");
    // A client that rewrites the origin to its server finds the file.
    let fetched = get_bytes(&format!("{}{path}", mock.base_url()), Some(KEY)).await;
    assert_eq!(fetched.status, 200);
}

#[tokio::test]
async fn a_failed_download_has_a_null_url_and_an_error() {
    let mock = start().await;
    let failed = media_message(&mock, GROUP_CHAT, "limit=100", "video/mp4").await;
    assert_eq!(failed["hasMedia"], true);
    assert_eq!(failed["media"]["url"], Value::Null);
    assert!(failed["media"]["error"].is_object(), "{failed}");

    let not_tried = media_message(
        &mock,
        GROUP_CHAT,
        "limit=100&downloadMedia=false",
        "video/mp4",
    )
    .await;
    assert_eq!(not_tried["media"]["url"], Value::Null);
    assert_eq!(
        not_tried["media"]["error"],
        Value::Null,
        "no download, no error"
    );
}

#[tokio::test]
async fn an_emitted_media_message_creates_its_file() {
    let mock = start().await;
    let at = waha_mock::CLOCK_START_MS / 1000;
    for (wa_id, url, mimetype) in [
        (
            "EMITTED1",
            format!("{}/api/files/{SESSION}/EMITTED1.jpg", mock.base_url()),
            "image/jpeg",
        ),
        (
            "EMITTED2",
            format!("/api/files/{SESSION}/EMITTED2.pdf"),
            "application/pdf",
        ),
    ] {
        let mut message = crate::common::incoming_text(ENGLISH_CHAT, wa_id, at, "");
        message["hasMedia"] = json!(true);
        message["media"] =
            json!({ "url": url, "mimetype": mimetype, "filename": null, "error": null });
        mock.emit(SESSION, "message.any", message).expect("emit");
        let name = url.rsplit('/').next().expect("a name");
        let file = format!("{}/api/files/{SESSION}/{name}", mock.base_url());
        let fetched = get_bytes(&file, Some(KEY)).await;
        assert_eq!(fetched.status, 200, "{url}");
        assert_eq!(fetched.content_type.as_deref(), Some(mimetype));
    }
}

#[tokio::test]
async fn a_file_name_a_client_must_encode_is_served() {
    let mock = start().await;
    let at = waha_mock::CLOCK_START_MS / 1000;
    // (wa id, the name in media.url, the name as a client sends it, mimetype)
    for (wa_id, stored, sent, mimetype) in [
        ("SPACE1", "voice note.ogg", "voice%20note.ogg", "audio/ogg"),
        (
            "ARABIC1",
            "صورة.jpg",
            "%D8%B5%D9%88%D8%B1%D8%A9.jpg",
            "image/jpeg",
        ),
        ("ENCODED1", "a%20b.pdf", "a%20b.pdf", "application/pdf"),
    ] {
        let mut message = crate::common::incoming_text(ENGLISH_CHAT, wa_id, at, "");
        message["hasMedia"] = json!(true);
        message["media"] = json!({
            "url": format!("/api/files/{SESSION}/{stored}"),
            "mimetype": mimetype,
            "filename": null,
            "error": null,
        });
        mock.emit(SESSION, "message.any", message).expect("emit");
        let file = format!("{}/api/files/{SESSION}/{sent}", mock.base_url());
        let fetched = get_bytes(&file, Some(KEY)).await;
        assert_eq!(fetched.status, 200, "{stored:?} sent as {sent:?}");
        assert_eq!(fetched.content_type.as_deref(), Some(mimetype));
    }
}
