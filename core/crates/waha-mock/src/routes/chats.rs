//! Chats overview, message history, single messages and read receipts
//! (research chats §5.1, §5.2; P0-07: R2, R8; M3-02: R1).
//!
//! `merge` (default true) folds a known `@lid`/`@c.us` pair into one thread
//! on servers from 2026.3.1: one overview row with the `@c.us` id and name
//! and the newer last message, and both chats' messages under either id.

use std::collections::HashSet;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::media::present;
use super::{Failure, Params, bad_request, chat_id, json_object, with_session};
use crate::state::{Chat, Session, State, bare_id, interleave, message_timestamp};

const OVERVIEW_LIMIT: usize = 20;
const MESSAGES_LIMIT: usize = 10;
/// `chatId=all`: every chat of the session (NOWEB and GOWS only).
const ALL_CHATS: &str = "all";

/// One overview row: a chat, or a merged pair.
struct Row<'a> {
    id: &'a str,
    name: Option<&'a str>,
    last: Option<&'a Value>,
    /// The chat ids the row stands for, for the `ids` filter.
    ids: Vec<&'a str>,
}

impl Row<'_> {
    fn last_timestamp(&self) -> Option<i64> {
        self.last.map(message_timestamp)
    }

    fn summary(&self) -> Value {
        let last_message = self.last.map(|message| {
            let mut message = message.clone();
            // `ChatSummary.lastMessage` never has media (research chats §9, item 7).
            message["media"] = Value::Null;
            message
        });
        json!({
            "id": self.id,
            "name": self.name,
            "picture": null,
            "lastMessage": last_message,
            "_chat": {},
        })
    }
}

/// The session's overview rows, merging pairs when `merge` is on.
fn rows(session: &Session, merge: bool) -> Vec<Row<'_>> {
    let mut rows = Vec::with_capacity(session.chats.len());
    let mut done: HashSet<&str> = HashSet::new();
    for chat in &session.chats {
        if done.contains(chat.id.as_str()) {
            continue;
        }
        let pair = session.pair_of(&chat.id).filter(|_| merge);
        let both = pair.and_then(|(lid, pn)| Some((session.chat(pn)?, session.chat(lid)?)));
        let row = match both {
            Some((pn, lid)) => {
                done.insert(pn.id.as_str());
                done.insert(lid.id.as_str());
                // The newer last message; on a tie the @c.us one.
                let last = if lid.last_timestamp() > pn.last_timestamp() {
                    lid.messages.last()
                } else {
                    pn.messages.last()
                };
                Row {
                    id: &pn.id,
                    name: pn.name.as_deref().or(lid.name.as_deref()),
                    last,
                    ids: vec![&pn.id, &lid.id],
                }
            }
            None => Row {
                id: &chat.id,
                name: chat.name.as_deref(),
                last: chat.messages.last(),
                ids: vec![&chat.id],
            },
        };
        rows.push(row);
    }
    rows
}

/// `ChatSummary[]`, newest last message first.
pub(crate) async fn overview(
    Shared(state): Shared<Arc<State>>,
    Path(session): Path<String>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let params = Params(pairs);
    let limit = params.parse("limit")?.unwrap_or(OVERVIEW_LIMIT);
    let offset = params.parse("offset")?.unwrap_or(0);
    let merge = state.merge(params.flag("merge")?);
    let wanted: HashSet<String> = params.all("ids").map(chat_id).collect();
    let page = with_session(&state, &session, |found| {
        let mut rows: Vec<Row<'_>> = rows(found, merge)
            .into_iter()
            .filter(|row| wanted.is_empty() || row.ids.iter().any(|id| wanted.contains(*id)))
            .collect();
        // Newest first; chats without messages go last. The sort is stable,
        // so ties keep seed order and the output is deterministic.
        rows.sort_by_key(|row| std::cmp::Reverse(row.last_timestamp()));
        rows.iter()
            .skip(offset)
            .take(limit)
            .map(Row::summary)
            .collect::<Vec<Value>>()
    })?;
    Ok(Json(Value::Array(page)).into_response())
}

/// The filters `chats/{chat}/messages` and `chats/all/messages` share.
struct MessageFilters {
    limit: usize,
    offset: usize,
    /// `desc` when omitted. The research doesn't document the default; to be
    /// confirmed on a real server (#42).
    ascending: bool,
    /// Inclusive, in seconds.
    gte: Option<i64>,
    /// Inclusive, in seconds.
    lte: Option<i64>,
    /// `true` when omitted, like WAHA's `WAHA_API_DOWNLOAD_MEDIA` default.
    download: bool,
    merge: Option<bool>,
}

impl MessageFilters {
    fn parse(params: &Params) -> Result<Self, Failure> {
        let ascending = match params.get("sortOrder") {
            None | Some("desc") => false,
            Some("asc") => true,
            Some(_) => return Err(bad_request("sortOrder must be asc or desc")),
        };
        Ok(Self {
            limit: params.parse("limit")?.unwrap_or(MESSAGES_LIMIT),
            offset: params.parse("offset")?.unwrap_or(0),
            ascending,
            gte: params.parse("filter.timestamp.gte")?,
            lte: params.parse("filter.timestamp.lte")?,
            download: params.flag("downloadMedia")?.unwrap_or(true),
            merge: params.flag("merge")?,
        })
    }
}

fn unsupported() -> Failure {
    Failure::new(StatusCode::NOT_FOUND, "Not Found")
}

/// The chats a request for `chat_id` reads: every chat for `all`, else the
/// chat (and, with merge, its pair).
fn chats_for<'a>(session: &'a Session, chat_id: &str, merge: bool) -> Vec<&'a Chat> {
    if chat_id == ALL_CHATS {
        session.chats.iter().collect()
    } else {
        session.thread(chat_id, merge)
    }
}

/// `WAMessage[]` for one chat, or for every chat with `chatId=all` (NOWEB
/// and GOWS only): filtered, sorted, then paged.
pub(crate) async fn messages(
    Shared(state): Shared<Arc<State>>,
    Path((session, chat_id)): Path<(String, String)>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    if chat_id == ALL_CHATS && !state.plain_ids() {
        return Err(unsupported());
    }
    let filters = MessageFilters::parse(&Params(pairs))?;
    let merge = state.merge(filters.merge);
    let now_ms = state.now_ms();
    let page = with_session(&state, &session, |found| {
        let chats = chats_for(found, &chat_id, merge);
        let in_range = |message: &&Value| {
            let at = message_timestamp(message);
            filters.gte.is_none_or(|gte| at >= gte) && filters.lte.is_none_or(|lte| at <= lte)
        };
        let mut selected: Vec<&Value> = interleave(&chats).into_iter().filter(in_range).collect();
        if !filters.ascending {
            selected.reverse();
        }
        selected
            .into_iter()
            .skip(filters.offset)
            .take(filters.limit)
            .cloned()
            .collect::<Vec<Value>>()
    })?;
    // The sessions lock is released: creating files takes only the files lock.
    let page = page
        .iter()
        .map(|message| present(message, filters.download, &state, now_ms))
        .collect();
    Ok(Json(Value::Array(page)).into_response())
}

/// One `WAMessage` by its full id (every engine) or plain id (NOWEB and
/// GOWS), in a chat or in `all` (NOWEB and GOWS). `downloadMedia` defaults
/// to true, so this is also how a client re-creates an expired file.
pub(crate) async fn message(
    Shared(state): Shared<Arc<State>>,
    Path((session, chat_id, message_id)): Path<(String, String, String)>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let full = bare_id(&message_id).is_some();
    if (chat_id == ALL_CHATS || !full) && !state.plain_ids() {
        return Err(unsupported());
    }
    let params = Params(pairs);
    let download = params.flag("downloadMedia")?.unwrap_or(true);
    let merge = state.merge(params.flag("merge")?);
    let now_ms = state.now_ms();
    let found = with_session(&state, &session, |found| {
        let chats = chats_for(found, &chat_id, merge);
        chats
            .iter()
            .flat_map(|chat| &chat.messages)
            .find(|message| {
                let id = message
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if full {
                    id == message_id
                } else {
                    bare_id(id) == Some(message_id.as_str())
                }
            })
            .cloned()
    })?;
    match found {
        Some(message) => Ok(Json(present(&message, download, &state, now_ms)).into_response()),
        None => Err(Failure::new(StatusCode::NOT_FOUND, "Message not found")),
    }
}

/// A count from the JSON body, if present (null counts as absent).
fn body_count(body: &serde_json::Map<String, Value>, name: &str) -> Result<Option<u64>, Failure> {
    match body.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .map(Some)
            .ok_or_else(|| bad_request(&format!("{name} must be a whole number"))),
    }
}

/// `POST …/messages/read`: marks incoming messages read and answers `201
/// {ids}`, newest first. It looks at the newest `messages` messages (30 in a
/// direct chat, 100 in a group) from the last `days` days (7). Both may come
/// as query params or in a JSON body (the spec and the docs disagree). The
/// mock keeps no unread state, so the same call always gives the same ids.
pub(crate) async fn read(
    Shared(state): Shared<Arc<State>>,
    Path((session, chat_id)): Path<(String, String)>,
    Query(pairs): Query<Vec<(String, String)>>,
    body: Bytes,
) -> Result<Response, Failure> {
    let params = Params(pairs);
    let body = json_object(&body)?;
    let count = match body_count(&body, "messages")? {
        Some(count) => Some(count),
        None => params.parse::<u64>("messages")?,
    };
    let days = match body_count(&body, "days")? {
        Some(days) => Some(days),
        None => params.parse::<u64>("days")?,
    };
    let count = count.unwrap_or(if chat_id.ends_with("@g.us") { 100 } else { 30 });
    let days = i64::try_from(days.unwrap_or(7)).unwrap_or(i64::MAX);
    let since_s = (state.now_ms() / 1000).saturating_sub(days.saturating_mul(86_400));
    let count = usize::try_from(count).unwrap_or(usize::MAX);
    let ids = with_session(&state, &session, |found| {
        found
            .chat(&chat_id)
            .map(|chat| {
                chat.messages
                    .iter()
                    .rev()
                    .take(count)
                    .filter(|message| {
                        message.get("fromMe") == Some(&Value::Bool(false))
                            && message_timestamp(message) >= since_s
                    })
                    .filter_map(|message| message.get("id").cloned())
                    .collect::<Vec<Value>>()
            })
            .unwrap_or_default()
    })?;
    Ok((StatusCode::CREATED, Json(json!({ "ids": ids }))).into_response())
}

/// `POST /api/sendSeen`: `{session, chatId, messageIds?, messageId?,
/// participant?}` → `201 {}`.
pub(crate) async fn send_seen(
    Shared(state): Shared<Arc<State>>,
    body: Bytes,
) -> Result<Response, Failure> {
    let body = json_object(&body)?;
    let text = |name: &str| body.get(name).and_then(Value::as_str);
    let session = text("session").ok_or_else(|| bad_request("session is required"))?;
    text("chatId").ok_or_else(|| bad_request("chatId is required"))?;
    match body.get("messageIds") {
        None | Some(Value::Null) => {}
        Some(Value::Array(ids)) if ids.iter().all(Value::is_string) => {}
        Some(_) => return Err(bad_request("messageIds must be a list of ids")),
    }
    with_session(&state, session, |_| ())?;
    Ok((StatusCode::CREATED, Json(json!({}))).into_response())
}
