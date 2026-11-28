//! Chats overview and message history (research chats §5.1, R2, R8).
//!
//! `merge` is accepted and ignored: the seed has no `@lid` chats to merge.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State as Shared};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::state::{Chat, State, message_timestamp};

const OVERVIEW_LIMIT: usize = 20;
const MESSAGES_LIMIT: usize = 10;

#[derive(Deserialize)]
pub(crate) struct OverviewQuery {
    limit: Option<usize>,
    offset: Option<usize>,
}

/// `ChatSummary[]`, newest last message first.
pub(crate) async fn overview(
    Shared(state): Shared<Arc<State>>,
    Path(session): Path<String>,
    Query(query): Query<OverviewQuery>,
) -> Response {
    let sessions = state.read_sessions();
    let Some(found) = sessions.iter().find(|candidate| candidate.name == session) else {
        return super::unknown_session(&session);
    };
    let mut chats: Vec<&Chat> = found.chats.iter().collect();
    // Newest first; chats without messages go last. The sort is stable, so
    // ties keep seed order and the output is deterministic.
    chats.sort_by_key(|chat| std::cmp::Reverse(chat.last_timestamp()));
    let page: Vec<Value> = chats
        .into_iter()
        .skip(query.offset.unwrap_or(0))
        .take(query.limit.unwrap_or(OVERVIEW_LIMIT))
        .map(summary)
        .collect();
    Json(Value::Array(page)).into_response()
}

fn summary(chat: &Chat) -> Value {
    let last_message = chat.messages.last().map(|message| {
        let mut message = message.clone();
        // `ChatSummary.lastMessage` never has media (research chats §9, item 7).
        message["media"] = Value::Null;
        message
    });
    json!({
        "id": chat.id,
        "name": chat.name,
        "picture": null,
        "lastMessage": last_message,
        "_chat": {},
    })
}

#[derive(Deserialize, Clone, Copy, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SortOrder {
    #[default]
    Desc,
    Asc,
}

#[derive(Deserialize)]
pub(crate) struct MessagesQuery {
    limit: Option<usize>,
    offset: Option<usize>,
    /// `desc` when omitted. The research doesn't document the default; to be
    /// confirmed on a real server (#42).
    #[serde(rename = "sortOrder")]
    sort_order: Option<SortOrder>,
    /// Inclusive, in seconds.
    #[serde(rename = "filter.timestamp.lte")]
    lte: Option<i64>,
    /// Inclusive, in seconds.
    #[serde(rename = "filter.timestamp.gte")]
    gte: Option<i64>,
    /// `true` when omitted, like WAHA's `WAHA_API_DOWNLOAD_MEDIA` default.
    #[serde(rename = "downloadMedia")]
    download_media: Option<bool>,
}

/// `WAMessage[]` for one chat: filtered, sorted, then paged.
pub(crate) async fn messages(
    Shared(state): Shared<Arc<State>>,
    Path((session, chat_id)): Path<(String, String)>,
    Query(query): Query<MessagesQuery>,
) -> Response {
    let sessions = state.read_sessions();
    let Some(found) = sessions.iter().find(|candidate| candidate.name == session) else {
        return super::unknown_session(&session);
    };
    let Some(chat) = found.chats.iter().find(|chat| chat.id == chat_id) else {
        return Json(Value::Array(Vec::new())).into_response();
    };
    let in_range = |message: &&Value| {
        let at = message_timestamp(message);
        query.gte.is_none_or(|gte| at >= gte) && query.lte.is_none_or(|lte| at <= lte)
    };
    let mut selected: Vec<&Value> = chat.messages.iter().filter(in_range).collect();
    if query.sort_order.unwrap_or_default() == SortOrder::Desc {
        selected.reverse();
    }
    let download = query.download_media.unwrap_or(true);
    let page: Vec<Value> = selected
        .into_iter()
        .skip(query.offset.unwrap_or(0))
        .take(query.limit.unwrap_or(MESSAGES_LIMIT))
        .map(|message| with_media_url(message, download, &state.base_url))
        .collect();
    Json(Value::Array(page)).into_response()
}

/// Applies `downloadMedia` (R8): without it, `media.url` is null. With it, a
/// stored path gets the mock's base URL; a full URL is left as it is.
fn with_media_url(message: &Value, download: bool, base_url: &str) -> Value {
    let mut message = message.clone();
    if let Some(media) = message.get_mut("media").filter(|media| media.is_object()) {
        let url = media.get("url").and_then(Value::as_str).map(str::to_owned);
        media["url"] = match url {
            Some(path) if download && path.starts_with('/') => json!(format!("{base_url}{path}")),
            Some(full) if download => json!(full),
            _ => Value::Null,
        };
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_paths_get_the_base_url_and_full_urls_stay() {
        let stored = json!({ "media": { "url": "/api/files/default/A.jpg" } });
        let shown = with_media_url(&stored, true, "http://127.0.0.1:9");
        assert_eq!(
            shown["media"]["url"],
            "http://127.0.0.1:9/api/files/default/A.jpg"
        );
        let full = json!({ "media": { "url": "https://cdn.example/a.jpg" } });
        assert_eq!(
            with_media_url(&full, true, "http://x")["media"]["url"],
            "https://cdn.example/a.jpg"
        );
    }

    #[test]
    fn without_download_media_the_url_is_null() {
        let stored =
            json!({ "hasMedia": true, "media": { "url": "/a.jpg", "mimetype": "image/jpeg" } });
        let shown = with_media_url(&stored, false, "http://x");
        assert_eq!(shown["media"]["url"], Value::Null);
        assert_eq!(shown["media"]["mimetype"], "image/jpeg");
        assert_eq!(shown["hasMedia"], true);
    }

    #[test]
    fn messages_without_media_are_unchanged() {
        let stored = json!({ "hasMedia": false, "media": null });
        assert_eq!(with_media_url(&stored, true, "http://x"), stored);
    }
}
