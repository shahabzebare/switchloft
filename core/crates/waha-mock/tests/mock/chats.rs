//! Chats overview and message history: shape, paging, filters and media
//! (P0-07: R2, R7, R8, AC1, AC3), plus the M3 read path: `ids`, `merge`,
//! `chats/all`, single messages, `messages/read` and `sendSeen` (M3-02: R1, AC1).

use std::time::Duration;

use serde_json::{Value, json};
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, LID_CHAT, SESSION};
use waha_mock::{CLOCK_START_MS, Engine, MockConfig, MockHandle};

use crate::common::{
    ENGINES, KEY, encoded, get, incoming_text, keys, next_event, post_json, post_raw, start,
    start_engine, start_with, timestamps, ws,
};

/// AC1 runs every chats endpoint in both of these modes.
const GOWS_AND_WEBJS: [Engine; 2] = [Engine::Gows, Engine::Webjs];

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

/// Spec M3-06, AC2: messages that came while no socket was open. REST has
/// them, and no socket ever hears of them.
#[tokio::test]
async fn stored_messages_reach_rest_but_no_socket() {
    let mock = start().await;
    let query = format!("x-api-key={KEY}&session=*&events=message.any&events=engine.event");
    let mut socket = ws(&mock, &query).await;
    let start_s = CLOCK_START_MS / 1000;
    let chat = "55555550001@c.us";
    let messages = (0..3_i64)
        .map(|n| incoming_text(chat, &format!("MISSED{n}"), start_s + n, "missed"))
        .collect();
    mock.store_messages(SESSION, messages).expect("stores");

    let (_, stored) = get(&mock, &messages_path(chat, "limit=10&sortOrder=asc")).await;
    assert_eq!(timestamps(&stored), [start_s, start_s + 1, start_s + 2]);
    let (_, overview) = get(&mock, &format!("/api/{SESSION}/chats/overview?limit=1")).await;
    assert_eq!(ids(&overview), [chat], "the newest chat");

    mock.emit(SESSION, "engine.event", Value::Null)
        .expect("emit");
    assert_eq!(
        next_event(&mut socket).await["event"],
        "engine.event",
        "nothing was sent before it"
    );
    let unknown = mock.store_messages("nobody", Vec::new());
    assert!(unknown.is_err(), "{unknown:?}");
    let invalid = mock.store_messages(SESSION, vec![json!({ "id": "x" })]);
    assert!(invalid.is_err(), "{invalid:?}");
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
    // A failed download has no URL (M3-02, R2); every other one is on the mock.
    let downloadable: Vec<&Value> = media
        .iter()
        .filter(|message| message["media"]["error"].is_null())
        .collect();
    assert!(
        downloadable.len() < media.len(),
        "the seed has a failed download"
    );
    for message in downloadable {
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

// ---- M3-02, R1: the inbox read path ----------------------------------------

fn overview_path(query: &str) -> String {
    format!("/api/{SESSION}/chats/overview?{query}")
}

fn rows(chats: &Value) -> &Vec<Value> {
    chats.as_array().expect("a list")
}

fn row<'a>(chats: &'a Value, id: &str) -> &'a Value {
    rows(chats)
        .iter()
        .find(|chat| chat["id"] == id)
        .unwrap_or_else(|| panic!("{id} is in {chats}"))
}

fn sorted_ids(chats: &Value) -> Vec<&str> {
    let mut found = ids(chats);
    found.sort_unstable();
    found
}

#[tokio::test]
async fn overview_ids_filter_returns_only_the_named_chats() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let query = format!("ids={}&ids={}", encoded(ARABIC_CHAT), encoded(GROUP_CHAT));
        let (status, chats) = get(&mock, &overview_path(&query)).await;
        assert_eq!(status, 200, "{engine}");
        assert_eq!(sorted_ids(&chats), [GROUP_CHAT, ARABIC_CHAT], "{engine}");

        let (_, none) = get(&mock, &overview_path("ids=99999999999%40c.us")).await;
        assert_eq!(none, json!([]), "{engine}: an unknown id matches nothing");
    }
}

#[tokio::test]
async fn overview_ids_accepts_bare_phone_numbers() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let query = format!("ids=33333333333&ids={}", encoded(GROUP_CHAT));
        let (status, chats) = get(&mock, &overview_path(&query)).await;
        assert_eq!(status, 200, "{engine}");
        assert_eq!(sorted_ids(&chats), [GROUP_CHAT, ARABIC_CHAT], "{engine}");
    }
}

#[tokio::test]
async fn overview_merges_the_lid_and_cus_pair_into_one_row() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (status, merged) = get(&mock, &overview_path("merge=true")).await;
        assert_eq!(status, 200, "{engine}");
        let merged_ids = ids(&merged);
        assert!(
            merged_ids.contains(&ENGLISH_CHAT),
            "{engine}: {merged_ids:?}"
        );
        assert!(!merged_ids.contains(&LID_CHAT), "{engine}: {merged_ids:?}");
        assert_eq!(merged_ids.len(), 3, "{engine}");

        let (_, default) = get(&mock, &overview_path("")).await;
        assert_eq!(
            ids(&default),
            merged_ids,
            "{engine}: merge defaults to true"
        );

        let (_, split) = get(&mock, &overview_path("merge=false")).await;
        let split_ids = sorted_ids(&split);
        assert_eq!(
            split_ids,
            [LID_CHAT, GROUP_CHAT, ENGLISH_CHAT, ARABIC_CHAT],
            "{engine}"
        );
    }
}

#[tokio::test]
async fn overview_does_not_merge_below_2026_3_1() {
    for version in ["2026.2.1", "not-a-version"] {
        let mock = start_with(MockConfig {
            version: version.to_owned(),
            ..MockConfig::default()
        })
        .await;
        for query in ["", "merge=true"] {
            let (_, chats) = get(&mock, &overview_path(query)).await;
            let found = ids(&chats);
            assert!(
                found.contains(&LID_CHAT) && found.contains(&ENGLISH_CHAT),
                "{version} {query:?}: {found:?}"
            );
        }
    }
}

#[tokio::test]
async fn merged_row_carries_the_newest_last_message_of_the_pair() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (_, split) = get(&mock, &overview_path("merge=false")).await;
        let cus_last = row(&split, ENGLISH_CHAT)["lastMessage"].clone();
        let lid_last = row(&split, LID_CHAT)["lastMessage"].clone();
        assert!(
            lid_last["timestamp"].as_i64() > cus_last["timestamp"].as_i64(),
            "the seed's @lid chat has the newer message"
        );
        assert_eq!(row(&split, LID_CHAT)["name"], Value::Null);

        let (_, merged) = get(&mock, &overview_path("")).await;
        let pair = row(&merged, ENGLISH_CHAT);
        assert_eq!(pair["name"], "Alex Rivera", "{engine}: the @c.us name");
        assert_eq!(
            pair["lastMessage"], lid_last,
            "{engine}: the newest message"
        );
        assert_eq!(
            keys(pair),
            ["_chat", "id", "lastMessage", "name", "picture"],
            "{engine}"
        );
    }
}

#[tokio::test]
async fn overview_ids_matches_either_id_of_a_merged_pair() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        for wanted in [
            encoded(LID_CHAT),
            encoded(ENGLISH_CHAT),
            "22222222222".to_owned(),
        ] {
            let (_, chats) = get(&mock, &overview_path(&format!("ids={wanted}"))).await;
            assert_eq!(ids(&chats), [ENGLISH_CHAT], "{engine}: ids={wanted}");
        }
        let query = format!("ids={}&merge=false", encoded(LID_CHAT));
        let (_, chats) = get(&mock, &overview_path(&query)).await;
        assert_eq!(ids(&chats), [LID_CHAT], "{engine}");
    }
}

fn message_ids(messages: &Value) -> Vec<&str> {
    rows(messages)
        .iter()
        .map(|message| message["id"].as_str().expect("an id"))
        .collect()
}

#[tokio::test]
async fn messages_merge_includes_both_ids_of_the_pair() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (_, cus_only) = get(&mock, &messages_path(ENGLISH_CHAT, "limit=100&merge=false")).await;
        let (_, lid_only) = get(&mock, &messages_path(LID_CHAT, "limit=100&merge=false")).await;
        assert_eq!(rows(&lid_only).len(), 2, "{engine}");
        assert!(
            message_ids(&cus_only)
                .iter()
                .all(|id| id.contains(ENGLISH_CHAT)),
            "{engine}"
        );

        let (status, merged) = get(&mock, &messages_path(ENGLISH_CHAT, "limit=100")).await;
        assert_eq!(status, 200, "{engine}");
        assert_eq!(
            rows(&merged).len(),
            rows(&cus_only).len() + rows(&lid_only).len(),
            "{engine}"
        );
        let mut newest_first = timestamps(&merged);
        newest_first.sort_unstable_by(|a, b| b.cmp(a));
        assert_eq!(timestamps(&merged), newest_first, "{engine}");
        assert_eq!(
            message_ids(&merged)
                .iter()
                .filter(|id| id.contains(LID_CHAT))
                .count(),
            2,
            "{engine}"
        );

        let (_, from_lid) = get(&mock, &messages_path(LID_CHAT, "limit=100")).await;
        assert_eq!(
            from_lid, merged,
            "{engine}: either id gives the same thread"
        );
    }
}

#[tokio::test]
async fn chats_all_messages_takes_the_per_chat_filters_on_gows_and_noweb() {
    for engine in [Engine::Gows, Engine::Noweb] {
        let mock = start_engine(engine).await;
        let all = |query: &str| format!("/api/{SESSION}/chats/all/messages?{query}");
        let (status, every) = get(&mock, &all("limit=100&sortOrder=asc")).await;
        assert_eq!(status, 200, "{engine}");
        let every_ts = timestamps(&every);
        assert_eq!(every_ts.len(), 33, "{engine}: every seed message");
        let mut sorted = every_ts.clone();
        sorted.sort_unstable();
        assert_eq!(every_ts, sorted, "{engine}");
        for chat in [ENGLISH_CHAT, LID_CHAT, ARABIC_CHAT, GROUP_CHAT] {
            assert!(
                message_ids(&every).iter().any(|id| id.contains(chat)),
                "{engine}: {chat}"
            );
        }

        let (_, newest) = get(&mock, &all("")).await;
        assert_eq!(timestamps(&newest).len(), 10, "{engine}: 10 by default");
        assert_eq!(
            timestamps(&newest)[0],
            every_ts[32],
            "{engine}: newest first"
        );

        let (low, high) = (every_ts[5], every_ts[12]);
        let query = format!(
            "sortOrder=asc&limit=3&offset=1&filter.timestamp.gte={low}&filter.timestamp.lte={high}"
        );
        let (_, page) = get(&mock, &all(&query)).await;
        assert_eq!(timestamps(&page), every_ts[6..9], "{engine}");

        let (_, no_media) = get(&mock, &all("limit=100&downloadMedia=false")).await;
        for message in rows(&no_media).iter().filter(|m| m["hasMedia"] == true) {
            assert_eq!(message["media"]["url"], Value::Null, "{engine}");
        }
        let (_, with_media) = get(&mock, &all("limit=100")).await;
        assert!(
            rows(&with_media)
                .iter()
                .any(|m| m["media"]["url"].is_string()),
            "{engine}: downloadMedia defaults to true"
        );
    }
}

#[tokio::test]
async fn chats_all_messages_is_404_on_webjs_and_wpp() {
    for engine in [Engine::Webjs, Engine::Wpp] {
        let mock = start_engine(engine).await;
        let (status, body) = get(&mock, &format!("/api/{SESSION}/chats/all/messages")).await;
        assert_eq!(status, 404, "{engine}");
        assert_eq!(body["statusCode"], 404, "{engine}: WAHA's error body");
    }
}

/// The newest message of `chat` (without merging), and one from a group member.
async fn sample_ids(mock: &MockHandle) -> (String, String) {
    let (_, english) = get(mock, &messages_path(ENGLISH_CHAT, "limit=1&merge=false")).await;
    let (_, group) = get(mock, &messages_path(GROUP_CHAT, "limit=100")).await;
    let member = rows(&group)
        .iter()
        .find(|m| m["participant"].is_string())
        .expect("a member's message");
    (
        english[0]["id"].as_str().expect("an id").to_owned(),
        member["id"].as_str().expect("an id").to_owned(),
    )
}

fn single_path(chat: &str, id: &str) -> String {
    format!(
        "/api/{SESSION}/chats/{}/messages/{}",
        encoded(chat),
        encoded(id)
    )
}

fn bare(id: &str) -> &str {
    id.split('_').nth(2).expect("a serialized id")
}

#[tokio::test]
async fn a_message_by_full_id_is_found_on_every_engine() {
    for engine in ENGINES {
        let mock = start_engine(engine).await;
        let (direct, member) = sample_ids(&mock).await;
        for (chat, id) in [(ENGLISH_CHAT, &direct), (GROUP_CHAT, &member)] {
            let (status, message) = get(&mock, &single_path(chat, id)).await;
            assert_eq!(status, 200, "{engine}: {id}");
            assert_eq!(message["id"], id.as_str(), "{engine}");
            assert!(message["timestamp"].is_i64(), "{engine}");
        }
        // With merge, the @lid half of the thread is found under the @c.us id.
        let (_, lid) = get(&mock, &messages_path(LID_CHAT, "limit=1&merge=false")).await;
        let lid_id = lid[0]["id"].as_str().expect("an id");
        let (status, _) = get(&mock, &single_path(ENGLISH_CHAT, lid_id)).await;
        assert_eq!(status, 200, "{engine}");
    }
}

#[tokio::test]
async fn a_message_by_plain_id_is_found_on_gows_and_noweb_only() {
    for engine in ENGINES {
        let mock = start_engine(engine).await;
        let (direct, _) = sample_ids(&mock).await;
        let (status, message) = get(&mock, &single_path(ENGLISH_CHAT, bare(&direct))).await;
        if matches!(engine, Engine::Gows | Engine::Noweb) {
            assert_eq!(status, 200, "{engine}");
            assert_eq!(
                message["id"],
                direct.as_str(),
                "{engine}: the full id comes back"
            );
        } else {
            assert_eq!(status, 404, "{engine}");
            assert_eq!(message["statusCode"], 404, "{engine}");
        }
    }
}

#[tokio::test]
async fn chats_all_messages_by_plain_id_works_on_gows_and_noweb_only() {
    for engine in ENGINES {
        let mock = start_engine(engine).await;
        let (_, member) = sample_ids(&mock).await;
        let path = format!("/api/{SESSION}/chats/all/messages/{}", bare(&member));
        let (status, message) = get(&mock, &path).await;
        if matches!(engine, Engine::Gows | Engine::Noweb) {
            assert_eq!(status, 200, "{engine}");
            assert_eq!(message["id"], member.as_str(), "{engine}");
        } else {
            assert_eq!(status, 404, "{engine}");
        }
    }
}

#[tokio::test]
async fn a_single_message_downloads_media_by_default() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (_, english) = get(&mock, &messages_path(ENGLISH_CHAT, "limit=100")).await;
        let image = rows(&english)
            .iter()
            .find(|m| m["hasMedia"] == true)
            .expect("the seed image");
        let id = image["id"].as_str().expect("an id");
        let (_, shown) = get(&mock, &single_path(ENGLISH_CHAT, id)).await;
        assert!(shown["media"]["url"].is_string(), "{engine}");
        let (_, hidden) = get(
            &mock,
            &format!("{}?downloadMedia=false", single_path(ENGLISH_CHAT, id)),
        )
        .await;
        assert_eq!(hidden["media"]["url"], Value::Null, "{engine}");
    }
}

#[tokio::test]
async fn an_unknown_message_id_is_404() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (_, member) = sample_ids(&mock).await;
        for path in [
            single_path(ENGLISH_CHAT, "false_22222222222@c.us_3EB0FFFFFFFFFFFFFFFF"),
            single_path(ENGLISH_CHAT, "3EB0FFFFFFFFFFFFFFFF"),
            // A real message, but in another chat.
            single_path(ARABIC_CHAT, &member),
        ] {
            let (status, body) = get(&mock, &path).await;
            assert_eq!(status, 404, "{engine}: {path}");
            assert_eq!(body["statusCode"], 404, "{engine}");
        }
        let path = format!(
            "/api/nobody/chats/{}/messages/{}",
            encoded(ENGLISH_CHAT),
            encoded(&member)
        );
        assert_eq!(get(&mock, &path).await.0, 404, "{engine}: unknown session");
    }
}

fn read_path(chat: &str, query: &str) -> String {
    format!(
        "/api/{SESSION}/chats/{}/messages/read?{query}",
        encoded(chat)
    )
}

/// The ids of incoming messages among the newest `count` of `chat`, newest first.
async fn incoming_among_newest(mock: &MockHandle, chat: &str, count: usize) -> Vec<String> {
    let (_, page) = get(mock, &messages_path(chat, "limit=1000&merge=false")).await;
    rows(&page)
        .iter()
        .take(count)
        .filter(|message| message["fromMe"] == false)
        .map(|message| message["id"].as_str().expect("an id").to_owned())
        .collect()
}

#[tokio::test]
async fn read_messages_answers_201_with_the_marked_ids() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (status, body) = post_raw(&mock, &read_path(ENGLISH_CHAT, ""), None, "").await;
        assert_eq!(status, 201, "{engine}");
        assert_eq!(keys(&body), ["ids"], "{engine}");
        let expected = incoming_among_newest(&mock, ENGLISH_CHAT, 30).await;
        assert!(!expected.is_empty());
        assert_eq!(body["ids"], json!(expected), "{engine}");

        // `messages` as a query param, then as a JSON body (the docs disagree).
        let newest_two = incoming_among_newest(&mock, ENGLISH_CHAT, 2).await;
        let (status, body) =
            post_raw(&mock, &read_path(ENGLISH_CHAT, "messages=2"), None, "").await;
        assert_eq!(
            (status.as_u16(), &body["ids"]),
            (201, &json!(newest_two)),
            "{engine}"
        );
        let (status, body) = post_json(
            &mock,
            &read_path(ENGLISH_CHAT, ""),
            Some(KEY),
            &json!({ "messages": 2, "days": 7 }),
        )
        .await;
        assert_eq!(
            (status.as_u16(), &body["ids"]),
            (201, &json!(newest_two)),
            "{engine}"
        );

        // Older than `days` (7 by default): nothing to mark.
        mock.advance_clock(Duration::from_secs(8 * 24 * 3600));
        let (status, body) = post_raw(&mock, &read_path(ENGLISH_CHAT, ""), None, "").await;
        assert_eq!(
            (status.as_u16(), &body),
            (201, &json!({ "ids": [] })),
            "{engine}"
        );
        let (_, body) = post_raw(&mock, &read_path(ENGLISH_CHAT, "days=9"), None, "").await;
        assert_eq!(body["ids"], json!(expected), "{engine}: a wider window");

        let (status, _) = post_raw(
            &mock,
            &format!("/api/nobody/chats/{}/messages/read", encoded(ENGLISH_CHAT)),
            None,
            "",
        )
        .await;
        assert_eq!(status, 404, "{engine}: unknown session");
    }
}

#[tokio::test]
async fn read_messages_defaults_to_30_direct_and_100_in_groups() {
    let mock = start().await;
    let start_s = CLOCK_START_MS / 1000;
    let direct = "55555555555@c.us";
    let group = "120363000000000055@g.us";
    for n in 0..120_i64 {
        let wa_id = format!("READ{n:04}");
        mock.emit(
            SESSION,
            "message.any",
            incoming_text(direct, &wa_id, start_s - n, "hi"),
        )
        .expect("emit");
        let mut in_group = incoming_text(group, &format!("G{wa_id}"), start_s - n, "hi");
        in_group["participant"] = json!("100000000000099@lid");
        mock.emit(SESSION, "message.any", in_group).expect("emit");
    }
    let (_, body) = post_raw(&mock, &read_path(direct, ""), None, "").await;
    assert_eq!(body["ids"].as_array().map(Vec::len), Some(30));
    let (_, body) = post_raw(&mock, &read_path(group, ""), None, "").await;
    assert_eq!(body["ids"].as_array().map(Vec::len), Some(100));
}

#[tokio::test]
async fn send_seen_answers_201() {
    for engine in GOWS_AND_WEBJS {
        let mock = start_engine(engine).await;
        let (direct, _) = sample_ids(&mock).await;
        let body = json!({ "session": SESSION, "chatId": ENGLISH_CHAT, "messageIds": [direct] });
        let (status, answer) = post_json(&mock, "/api/sendSeen", Some(KEY), &body).await;
        assert_eq!(status, 201, "{engine}");
        assert!(answer.is_object(), "{engine}: {answer}");

        let minimal = json!({ "session": SESSION, "chatId": GROUP_CHAT, "participant": null });
        let (status, _) = post_json(&mock, "/api/sendSeen", Some(KEY), &minimal).await;
        assert_eq!(status, 201, "{engine}: messageIds is optional");

        for bad in [
            json!({ "session": SESSION }),
            json!({ "chatId": ENGLISH_CHAT }),
            json!({ "session": SESSION, "chatId": 5 }),
        ] {
            let (status, answer) = post_json(&mock, "/api/sendSeen", Some(KEY), &bad).await;
            assert_eq!(status, 400, "{engine}: {bad}");
            assert_eq!(answer["statusCode"], 400, "{engine}");
        }
        let (status, _) = post_raw(&mock, "/api/sendSeen", Some("application/json"), "{").await;
        assert_eq!(status, 400, "{engine}: broken JSON");
        let unknown = json!({ "session": "nobody", "chatId": ENGLISH_CHAT });
        let (status, _) = post_json(&mock, "/api/sendSeen", Some(KEY), &unknown).await;
        assert_eq!(status, 404, "{engine}");
    }
}
