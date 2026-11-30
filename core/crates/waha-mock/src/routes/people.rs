//! People: pictures, groups, contacts, LIDs and check-exists (research
//! contacts §3.1, §3.2, §3.5, §3.7, §4; M3-02: R4).
//!
//! Every picture URL points at the foreign origin, so a client that sends
//! its key there is caught. Shapes the research leaves engine-specific
//! (`GET /groups/{id}`, `GET /contacts/all`) use the documented shape on every
//! engine until real captures (#64) replace them.
//!
//! This is a deviation from M3-02 R4, which asks for an engine-shaped
//! `GET /groups/{id}`. The research marks that response "Untyped
//! (engine-specific)" with no per-engine shapes (contacts §3.4 and §7,
//! item 1) and lists recording them as an open question (§10), so the mock
//! answers the `GroupInfo` shape of §4.6 on every engine rather than guess.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, Query, State as Shared};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::{Failure, Params, bad_request, chat_id, with_session};
use crate::state::State;

const LIDS_LIMIT: usize = 100;

/// The foreign-origin URL of `id`'s picture, or null when it has none.
async fn picture(state: &State, id: &str, has_one: bool) -> Result<Value, Failure> {
    if !has_one {
        return Ok(Value::Null);
    }
    let foreign = state
        .foreign()
        .await
        .map_err(|error| Failure::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let user = id.split('@').next().unwrap_or(id);
    Ok(json!(format!("{}/pictures/{user}.jpg", foreign.base_url())))
}

fn has_picture(state: &State, session: &str, id: &str) -> Result<bool, Failure> {
    with_session(state, session, |found| {
        found.pictures.iter().any(|known| known == id)
    })
}

/// `GET /api/{session}/chats/{chatId}/picture?refresh` → `{url}`.
pub(crate) async fn chat_picture(
    Shared(state): Shared<Arc<State>>,
    Path((session, chat)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let has_one = has_picture(&state, &session, &chat)?;
    let url = picture(&state, &chat, has_one).await?;
    Ok(Json(json!({ "url": url })).into_response())
}

/// `GET /api/{session}/groups/{id}/picture?refresh` → `{url}`.
pub(crate) async fn group_picture(
    Shared(state): Shared<Arc<State>>,
    Path((session, group)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let has_one = has_picture(&state, &session, &group)?;
    let url = picture(&state, &group, has_one).await?;
    Ok(Json(json!({ "url": url })).into_response())
}

/// `GET /api/contacts/profile-picture?contactId&session&refresh` →
/// `{profilePictureURL}`.
pub(crate) async fn profile_picture(
    Shared(state): Shared<Arc<State>>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let params = Params(pairs);
    let contact = chat_id(params.required("contactId")?);
    let session = params.required("session")?;
    let has_one = has_picture(&state, session, &contact)?;
    let url = picture(&state, &contact, has_one).await?;
    Ok(Json(json!({ "profilePictureURL": url })).into_response())
}

/// The seeded `GroupInfo` for `group`, or a 404.
fn group_info(state: &State, session: &str, group: &str) -> Result<Value, Failure> {
    with_session(state, session, |found| {
        found
            .groups
            .iter()
            .find(|info| info.get("id").and_then(Value::as_str) == Some(group))
            .cloned()
    })?
    .ok_or_else(|| Failure::new(StatusCode::NOT_FOUND, "Group not found"))
}

/// `GET /api/{session}/groups/{id}` → `GroupInfo`.
pub(crate) async fn group(
    Shared(state): Shared<Arc<State>>,
    Path((session, group)): Path<(String, String)>,
) -> Result<Response, Failure> {
    Ok(Json(group_info(&state, &session, &group)?).into_response())
}

/// `GET /api/{session}/groups/{id}/participants/v2` → `[{id, pn?, role}]`.
pub(crate) async fn participants(
    Shared(state): Shared<Arc<State>>,
    Path((session, group)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let info = group_info(&state, &session, &group)?;
    let participants = info.get("participants").cloned().unwrap_or(json!([]));
    Ok(Json(participants).into_response())
}

/// `GET /api/contacts/all?session&limit&offset&sortBy&sortOrder`. Without a
/// limit every contact comes back. The default order is by id, ascending;
/// `asc` means A→Z (OpenAPI), and contacts without a name come last.
pub(crate) async fn contacts(
    Shared(state): Shared<Arc<State>>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let params = Params(pairs);
    let session = params.required("session")?;
    let limit = params.parse::<usize>("limit")?;
    let offset = params.parse::<usize>("offset")?.unwrap_or(0);
    let by_name = match params.get("sortBy") {
        None | Some("id") => false,
        Some("name") => true,
        Some(_) => return Err(bad_request("sortBy must be id or name")),
    };
    let descending = match params.get("sortOrder") {
        None | Some("asc") => false,
        Some("desc") => true,
        Some(_) => return Err(bad_request("sortOrder must be asc or desc")),
    };
    let mut contacts = with_session(&state, session, |found| found.contacts.clone())?;
    // `sort_by` compares borrowed text, so sorting allocates nothing.
    contacts.sort_by(|a, b| text(a, "id").cmp(&text(b, "id")));
    if by_name {
        let (mut named, unnamed): (Vec<Value>, Vec<Value>) = contacts
            .into_iter()
            .partition(|contact| text(contact, "name").is_some());
        // Stable: equal names stay in id order.
        named.sort_by(|a, b| text(a, "name").cmp(&text(b, "name")));
        if descending {
            named.reverse();
        }
        named.extend(unnamed);
        contacts = named;
    } else if descending {
        contacts.reverse();
    }
    let page: Vec<Value> = contacts
        .into_iter()
        .skip(offset)
        .take(limit.unwrap_or(usize::MAX))
        .collect();
    Ok(Json(Value::Array(page)).into_response())
}

/// A contact's string field, if it has one.
fn text<'a>(contact: &'a Value, field: &str) -> Option<&'a str> {
    contact.get(field).and_then(Value::as_str)
}

fn pair(lid: Option<&str>, pn: Option<&str>) -> Value {
    json!({ "lid": lid, "pn": pn })
}

/// `GET /api/{session}/lids?limit&offset` → `[{lid, pn}]`, 100 by default.
pub(crate) async fn lids(
    Shared(state): Shared<Arc<State>>,
    Path(session): Path<String>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let params = Params(pairs);
    let limit = params.parse("limit")?.unwrap_or(LIDS_LIMIT);
    let offset = params.parse("offset")?.unwrap_or(0);
    let page = with_session(&state, &session, |found| {
        found
            .lid_pairs
            .iter()
            .skip(offset)
            .take(limit)
            .map(|(lid, pn)| pair(Some(lid), Some(pn)))
            .collect::<Vec<Value>>()
    })?;
    Ok(Json(Value::Array(page)).into_response())
}

/// `digits` or `digits@{suffix}` as a full id; `None` for anything else, so
/// `GET /lids/count` (not served) is a 404 rather than a fake LID.
fn numeric_id(text: &str, suffix: &str) -> Option<String> {
    let digits = text.strip_suffix(suffix).unwrap_or(text);
    (!digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| format!("{digits}{suffix}"))
}

fn not_an_id() -> Failure {
    Failure::new(StatusCode::NOT_FOUND, "Not Found")
}

/// `GET /api/{session}/lids/{lid}` → `{lid, pn}`; `pn` is null when unknown.
pub(crate) async fn pn_by_lid(
    Shared(state): Shared<Arc<State>>,
    Path((session, lid)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let lid = numeric_id(&lid, "@lid").ok_or_else(not_an_id)?;
    let pn = with_session(&state, &session, |found| {
        found
            .lid_pairs
            .iter()
            .find(|(known, _)| *known == lid)
            .map(|(_, pn)| pn.clone())
    })?;
    Ok(Json(pair(Some(&lid), pn.as_deref())).into_response())
}

/// `GET /api/{session}/lids/pn/{phoneNumber}` → `{lid, pn}`; `lid` is null
/// when unknown.
pub(crate) async fn lid_by_pn(
    Shared(state): Shared<Arc<State>>,
    Path((session, phone)): Path<(String, String)>,
) -> Result<Response, Failure> {
    let pn = numeric_id(&phone, "@c.us").ok_or_else(not_an_id)?;
    let lid = with_session(&state, &session, |found| {
        found
            .lid_pairs
            .iter()
            .find(|(_, known)| *known == pn)
            .map(|(lid, _)| lid.clone())
    })?;
    Ok(Json(pair(lid.as_deref(), Some(&pn))).into_response())
}

/// `GET /api/contacts/check-exists?phone&session` →
/// `{numberExists, chatId?, pn?}`. A number with a chat or a contact under
/// its `@c.us` id exists under that id; one known only through a LID pair
/// exists under the `@lid` id, with `pn` set; any other number doesn't.
pub(crate) async fn check_exists(
    Shared(state): Shared<Arc<State>>,
    Query(pairs): Query<Vec<(String, String)>>,
) -> Result<Response, Failure> {
    let params = Params(pairs);
    let phone = params.required("phone")?;
    let session = params.required("session")?;
    let pn = numeric_id(phone.trim_start_matches('+'), "@c.us");
    let answer = with_session(&state, session, |found| {
        let Some(pn) = pn else {
            return json!({ "numberExists": false });
        };
        let known_as_pn = found.chat(&pn).is_some()
            || found
                .contacts
                .iter()
                .any(|contact| contact.get("id").and_then(Value::as_str) == Some(pn.as_str()));
        if known_as_pn {
            return json!({ "numberExists": true, "chatId": pn, "pn": pn });
        }
        match found.lid_pairs.iter().find(|(_, known)| *known == pn) {
            Some((lid, _)) => json!({ "numberExists": true, "chatId": lid, "pn": pn }),
            None => json!({ "numberExists": false }),
        }
    })?;
    Ok(Json(answer).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_ids_take_a_bare_number_or_the_suffix() {
        assert_eq!(numeric_id("123", "@lid").as_deref(), Some("123@lid"));
        assert_eq!(numeric_id("123@lid", "@lid").as_deref(), Some("123@lid"));
        assert_eq!(numeric_id("count", "@lid"), None);
        assert_eq!(numeric_id("123@c.us", "@lid"), None);
        assert_eq!(numeric_id("@lid", "@lid"), None);
    }
}
