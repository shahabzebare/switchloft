//! Chats overview and message history: shape, paging, filters and media (R2, R7, R8, AC1, AC3).

use serde_json::Value;
use waha_mock::CLOCK_START_MS;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, SESSION};

use crate::common::{get, incoming_text, keys, start, timestamps};

fn messages_path(chat: &str, query: &str) -> String {
    format!(
        "/api/{SESSION}/chats/{}/messages?{query}",
        chat.replace('@', "%40")
    )
}

fn ids(chats: &Value) -> Vec<&str> {
    chats
        .as_array()
        .expect("a list")
        .iter()
        .map(|chat| chat["id"].as_str().expect("an id"))
        .collect()
}

#[tokio::test]
async fn the_seed_has_three_chats_and_about_30_messages() {
    let mock = start().await;
    let (status, chats) = get(&mock, &format!("/api/{SESSION}/chats/overview")).await;
    assert_eq!(status, 200);
    let mut chat_ids = ids(&chats);
    chat_ids.sort_unstable();
    assert_eq!(chat_ids, [GROUP_CHAT, ENGLISH_CHAT, ARABIC_CHAT]);

    let mut total = 0;
    for chat in [ENGLISH_CHAT, ARABIC_CHAT, GROUP_CHAT] {
        let (_, messages) = get(&mock, &messages_path(chat, "limit=100")).await;
        total += messages.as_array().expect("a list").len();
    }
    assert!((25..=35).contains(&total), "{total} messages");

    let (_, arabic) = get(&mock, &messages_path(ARABIC_CHAT, "limit=100")).await;
    let has_arabic_text = arabic.as_array().expect("a list").iter().any(|message| {
        message["body"]
            .as_str()
            .is_some_and(|body| body.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)))
    });
    assert!(has_arabic_text, "the Arabic chat has Arabic text");
}

#[tokio::test]
async fn overview_items_have_the_chat_summary_shape() {
    let mock = start().await;
    let (_, chats) = get(&mock, &format!("/api/{SESSION}/chats/overview")).await;
    for chat in chats.as_array().expect("a list") {
        assert_eq!(
            keys(chat),
            ["_chat", "id", "lastMessage", "name", "picture"]
        );
        assert!(chat["lastMessage"]["timestamp"].is_i64());
        assert_eq!(
            chat["lastMessage"]["media"],
            Value::Null,
            "lastMessage never has media"
        );
    }
}

#[tokio::test]
async fn overview_is_newest_last_message_first() {
    let mock = start().await;
    let (_, chats) = get(&mock, &format!("/api/{SESSION}/chats/overview")).await;
    let latest: Vec<i64> = chats
        .as_array()
        .expect("a list")
        .iter()
        .map(|chat| {
            chat["lastMessage"]["timestamp"]
                .as_i64()
                .expect("a timestamp")
        })
        .collect();
    let mut sorted = latest.clone();
    sorted.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(latest, sorted);
}

#[tokio::test]
async fn overview_pages_with_limit_and_offset() {
    let mock = start().await;
    let overview = |query: &str| format!("/api/{SESSION}/chats/overview?{query}");
    let (_, all) = get(&mock, &overview("")).await;
    let all = ids(&all);
    let (_, first_two) = get(&mock, &overview("limit=2")).await;
    assert_eq!(ids(&first_two), all[..2]);
    let (_, rest) = get(&mock, &overview("offset=2")).await;
    assert_eq!(ids(&rest), all[2..]);
    let (_, middle) = get(&mock, &overview("limit=1&offset=1")).await;
    assert_eq!(ids(&middle), all[1..2]);
}

#[tokio::test]
async fn overview_returns_20_chats_by_default() {
    let mock = start().await;
    let start_s = CLOCK_START_MS / 1000;
    for n in 0..22_i64 {
        let chat = format!("5555555{n:04}@c.us");
        let payload = incoming_text(&chat, &format!("NEWCHAT{n:04}"), start_s + n, "hi");
        mock.emit(SESSION, "message.any", payload).expect("emit");
    }
    let (_, chats) = get(&mock, &format!("/api/{SESSION}/chats/overview")).await;
    assert_eq!(chats.as_array().expect("a list").len(), 20);
}

#[tokio::test]
async fn messages_default_to_the_10_newest() {
    let mock = start().await;
    let (_, all) = get(&mock, &messages_path(ENGLISH_CHAT, "limit=100")).await;
    assert!(
        timestamps(&all).len() > 10,
        "the English chat has more than 10"
    );
    let (status, page) = get(&mock, &messages_path(ENGLISH_CHAT, "")).await;
    assert_eq!(status, 200);
    let page = timestamps(&page);
    assert_eq!(page.len(), 10);
    let mut newest_first = page.clone();
    newest_first.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(page, newest_first, "desc is the default order");
}

#[tokio::test]
async fn messages_sort_ascending_on_request() {
    let mock = start().await;
    let (_, page) = get(
        &mock,
        &messages_path(ENGLISH_CHAT, "sortOrder=asc&limit=100"),
    )
    .await;
    let page = timestamps(&page);
    let mut oldest_first = page.clone();
    oldest_first.sort_unstable();
    assert_eq!(page, oldest_first);
}

#[tokio::test]
async fn timestamp_filters_are_inclusive() {
    let mock = start().await;
    let (_, all) = get(
        &mock,
        &messages_path(ENGLISH_CHAT, "sortOrder=asc&limit=100"),
    )
    .await;
    let all = timestamps(&all);
    let (low, high) = (all[2], all[5]);
    let query =
        format!("sortOrder=asc&limit=100&filter.timestamp.gte={low}&filter.timestamp.lte={high}");
    let (_, page) = get(&mock, &messages_path(ENGLISH_CHAT, &query)).await;
    assert_eq!(timestamps(&page), all[2..=5]);
}

#[tokio::test]
async fn offset_applies_after_filtering() {
    let mock = start().await;
    let (_, all) = get(
        &mock,
        &messages_path(ENGLISH_CHAT, "sortOrder=asc&limit=100"),
    )
    .await;
    let all = timestamps(&all);
    let query = format!(
        "sortOrder=asc&filter.timestamp.gte={}&offset=1&limit=2",
        all[2]
    );
    let (_, page) = get(&mock, &messages_path(ENGLISH_CHAT, &query)).await;
    assert_eq!(timestamps(&page), all[3..5]);

    // Newest first with `lte`: skipping before the filter would drop a
    // message the filter keeps, so this tells the two orders apart.
    let query = format!("filter.timestamp.lte={}&offset=1&limit=2", all[5]);
    let (_, page) = get(&mock, &messages_path(ENGLISH_CHAT, &query)).await;
    assert_eq!(timestamps(&page), [all[4], all[3]]);
}

#[tokio::test]
async fn messages_have_the_wa_message_shape() {
    let mock = start().await;
    let (_, page) = get(&mock, &messages_path(GROUP_CHAT, "limit=100")).await;
    for message in page.as_array().expect("a list") {
        for field in [
            "id",
            "timestamp",
            "from",
            "fromMe",
            "to",
            "body",
            "hasMedia",
            "media",
            "ack",
            "ackName",
        ] {
            assert!(message.get(field).is_some(), "{field} in {message}");
        }
        let id = message["id"].as_str().expect("an id");
        assert!(id.contains(GROUP_CHAT), "{id} has the chat id");
    }
    let from_others = page
        .as_array()
        .expect("a list")
        .iter()
        .filter(|message| message["fromMe"] == false);
    for message in from_others {
        assert!(
            message["participant"].is_string(),
            "group messages name the sender"
        );
    }
}

/// Every seed chat with media, and the media messages in it.
async fn media_messages(mock: &waha_mock::MockHandle, query: &str) -> Vec<Value> {
    let mut found = Vec::new();
    for chat in [ENGLISH_CHAT, ARABIC_CHAT, GROUP_CHAT] {
        let (_, page) = get(mock, &messages_path(chat, query)).await;
        found.extend(
            page.as_array()
                .expect("a list")
                .iter()
                .filter(|message| message["hasMedia"] == true)
                .cloned(),
        );
    }
    found
}

#[tokio::test]
async fn media_urls_point_at_the_mock_by_default() {
    let mock = start().await;
    let media = media_messages(&mock, "limit=100").await;
    assert!(!media.is_empty(), "the seed has media messages");
    for message in &media {
        let url = message["media"]["url"].as_str().expect("a media url");
        assert!(url.starts_with(mock.base_url()), "{url}");
        assert!(message["media"]["mimetype"].is_string());
    }
}

#[tokio::test]
async fn download_media_false_leaves_the_url_null() {
    let mock = start().await;
    let media = media_messages(&mock, "limit=100&downloadMedia=false").await;
    assert!(!media.is_empty());
    for message in &media {
        assert_eq!(message["hasMedia"], true);
        assert_eq!(message["media"]["url"], Value::Null);
    }
}

#[tokio::test]
async fn an_unknown_chat_has_no_messages() {
    let mock = start().await;
    let (status, page) = get(&mock, &messages_path("99999999999@c.us", "")).await;
    assert_eq!(status, 200);
    assert_eq!(page, Value::Array(Vec::new()));
}
