//! The chats and messages read endpoints (spec M1-05; Plan §4.3, "Chats";
//! research receiving §5.1).
//!
//! From server version 2026.3.1 on, every `GET` here sends `merge=true`, so
//! a person's `@lid` and `@c.us` chats come back as one (R6). Older servers
//! don't have the param, so it is left out for them and while the version
//! isn't known.
//!
//! On NOWEB these return nothing unless the session's store is enabled.

use std::time::Duration;

use reqwest::Method;
use waha_types::{ChatId, MessageId, WaMessage, WahaVersion};

use crate::client::ResponseRule;
use crate::client::endpoint::{Param, endpoints};
use crate::models::chat::{ChatSummary, MessagesQuery, ReadMessages, SortOrder};
use crate::sessions::session_scope;
use crate::{ApiError, EndpointSpec, WahaClient};

endpoints! {
    OVERVIEW = EndpointSpec::new(Method::GET, "/api/{session}/chats/overview")
        .query(&["limit", "offset", "ids", "merge"])
        .response::<Vec<ChatSummary>>();
    // With `downloadMedia=true`, WAHA downloads each file from WhatsApp
    // before it answers (research receiving §5.6, `WAHA_API_DOWNLOAD_MEDIA`),
    // so those calls reach WhatsApp (M3-19, R3).
    MESSAGES = EndpointSpec::new(Method::GET, "/api/{session}/chats/{chatId}/messages")
        .query(&[
            "limit",
            "offset",
            "sortBy",
            "sortOrder",
            "filter.timestamp.lte",
            "filter.timestamp.gte",
            "downloadMedia",
            "merge",
        ])
        .response::<Vec<WaMessage>>()
        .reaches_whatsapp_with("downloadMedia", "true");
    MESSAGE = EndpointSpec::new(Method::GET, "/api/{session}/chats/{chatId}/messages/{messageId}")
        .query(&["downloadMedia", "merge"])
        .response::<WaMessage>()
        .reaches_whatsapp_with("downloadMedia", "true");
    // Marking a chat read reaches WhatsApp (spec M3-19, R3). The reads
    // without media are answered from what WAHA has stored (M3-19, open
    // question).
    READ = EndpointSpec::new(Method::POST, "/api/{session}/chats/{chatId}/messages/read")
        .query(&["messages", "days"])
        .response::<ReadMessages>()
        .reaches_whatsapp();
}

/// The chat id that stands for every chat of the session.
const ALL_CHATS: &str = "all";

/// How long [`WahaClient::message`] with `download_media` may take: WAHA
/// downloads the whole file from WhatsApp before it answers. It replaces
/// the client's request timeout for that call, which is sent once.
pub const MEDIA_MESSAGE_TIMEOUT: Duration = Duration::from_secs(10 * 60);

impl WahaClient {
    /// One page of the session's chats, sorted by the time of their last
    /// message: `GET /api/{session}/chats/overview`.
    ///
    /// `ids` keeps only those chats; an empty list keeps every chat. They all
    /// go in the URL, so keep the list short: for more than about 400 ids
    /// WAHA has a `POST` form, which is not in the MVP endpoint set.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn chats_overview(
        &self,
        session: &str,
        limit: u32,
        offset: u32,
        ids: &[ChatId],
    ) -> Result<Vec<ChatSummary>, ApiError> {
        let mut query = vec![("limit", limit.to_string()), ("offset", offset.to_string())];
        query.extend(ids.iter().map(|id| ("ids", id.to_string())));
        query.extend(self.merge_param());
        self.call(&OVERVIEW, session_scope(session), &[session])
            .query(query)
            .send()
            .await
    }

    /// Messages of one chat: `GET /api/{session}/chats/{chat}/messages`.
    ///
    /// With [`MessagesQuery::download_media`], the server downloads each
    /// message's media from WhatsApp before it answers. That call reaches
    /// WhatsApp, which marks the account online for 90 s, and the client's
    /// [`WhatsAppTap`](crate::WhatsAppTap) hears it (spec M3-19, R3).
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn chat_messages(
        &self,
        session: &str,
        chat: &ChatId,
        query: &MessagesQuery,
    ) -> Result<Vec<WaMessage>, ApiError> {
        self.history(session, &chat.to_string(), query).await
    }

    /// One message by its full id, with its latest ack:
    /// `GET /api/{session}/chats/{chat}/messages/{id}`.
    ///
    /// With `download_media`, the server downloads the message's media before
    /// it answers. That is also how to get a new link once the old one has
    /// expired. Such a call is sent once, never retried, and may take
    /// [`MEDIA_MESSAGE_TIMEOUT`] instead of the client's request timeout.
    /// It reaches WhatsApp, which marks the account online for 90 s, and the
    /// client's [`WhatsAppTap`](crate::WhatsAppTap) hears it once it ends
    /// (spec M3-19, R3).
    ///
    /// # Errors
    ///
    /// Any [`ApiError`], such as `NotFound` when there is no such message.
    pub async fn message(
        &self,
        session: &str,
        chat: &ChatId,
        id: &MessageId,
        download_media: bool,
    ) -> Result<WaMessage, ApiError> {
        // The canonical form, so an `@s.whatsapp.net` id is never sent.
        let (chat, id) = (chat.to_string(), id.canonical_string());
        self.one_message([session, &chat, &id], download_media)
            .await
    }

    /// Messages of every chat sent at or after `timestamp_gte` (Unix
    /// seconds, inclusive), oldest first, without media:
    /// `GET /api/{session}/chats/all/messages`.
    ///
    /// Oldest first, so that with the same `timestamp_gte` what arrives
    /// meanwhile comes at the end, and the next `offset` still starts where
    /// the last page ended (research receiving §7.2).
    ///
    /// **NOWEB and GOWS only.** WEBJS and WPP don't have the `all` chat.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn all_messages(
        &self,
        session: &str,
        timestamp_gte: i64,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<WaMessage>, ApiError> {
        let query = MessagesQuery {
            offset: Some(offset),
            sort_order: Some(SortOrder::Asc),
            timestamp_gte: Some(timestamp_gte),
            ..MessagesQuery::new(limit)
        };
        self.history(session, ALL_CHATS, &query).await
    }

    /// One message by its bare id (`3EB0…`), in whatever chat it is:
    /// `GET /api/{session}/chats/all/messages/{id}`. Edits, revokes and
    /// `replyTo` name their message by this id.
    ///
    /// **NOWEB and GOWS only.** WEBJS and WPP know neither the `all` chat nor
    /// bare ids; use [`Self::message`] there.
    ///
    /// The server doesn't download the message's media, whatever its own
    /// setting. Use [`Self::message`] to get it.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`]. `InvalidRequest`, with nothing sent, when `bare_id`
    /// is empty, `.` or `..`.
    pub async fn message_by_bare_id(
        &self,
        session: &str,
        bare_id: &str,
    ) -> Result<WaMessage, ApiError> {
        self.one_message([session, ALL_CHATS, bare_id], false).await
    }

    /// Marks the chat's unread messages as read, which sends read receipts:
    /// `POST /api/{session}/chats/{chat}/messages/read`.
    ///
    /// `messages` is how many messages to look at, newest first, and `days`
    /// how far back. With `None` the server uses its own defaults: 30
    /// messages (100 in a group) and 7 days.
    ///
    /// Both go in the query, as the OpenAPI spec says. WAHA's docs show a
    /// JSON body instead (research receiving §9, item 13).
    ///
    /// The call reaches WhatsApp, which marks the account online for 90 s and
    /// silences the user's phone meanwhile (research receiving §9, item 19),
    /// so make it only when the user reads the chat.
    ///
    /// A success without a body is `Ok` with no ids: the receipts are sent.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`]. The request is never retried.
    pub async fn read_chat(
        &self,
        session: &str,
        chat: &ChatId,
        messages: Option<u32>,
        days: Option<u32>,
    ) -> Result<ReadMessages, ApiError> {
        let mut query: Vec<Param> = Vec::new();
        query.extend(messages.map(|count| ("messages", count.to_string())));
        query.extend(days.map(|days| ("days", days.to_string())));
        let values = [session, &chat.to_string()];
        // The client reads an empty body as `null`.
        let read: Option<ReadMessages> = self
            .call(&READ, session_scope(session), &values)
            .query(query)
            .send()
            .await?;
        Ok(read.unwrap_or_default())
    }

    /// A page of messages of one chat, or of [`ALL_CHATS`].
    async fn history(
        &self,
        session: &str,
        chat: &str,
        query: &MessagesQuery,
    ) -> Result<Vec<WaMessage>, ApiError> {
        self.call(&MESSAGES, session_scope(session), &[session, chat])
            .query(history_params(query))
            .query(self.merge_param())
            .send()
            .await
    }

    /// The message at `[session, chat, message]`.
    async fn one_message(
        &self,
        at: [&str; 3],
        download_media: bool,
    ) -> Result<WaMessage, ApiError> {
        let call = self
            .call(&MESSAGE, session_scope(at[0]), &at)
            .query([download_media_param(download_media)])
            .query(self.merge_param());
        let call = if download_media {
            // WAHA downloads the whole file before it answers: once, and
            // with the time that takes (spec M3-12).
            call.rule(ResponseRule::Once).timeout(MEDIA_MESSAGE_TIMEOUT)
        } else {
            call
        };
        call.send().await
    }

    /// [`merge_param`] for the recorded version, as a query param (R6). It is
    /// left out while the version isn't known.
    fn merge_param(&self) -> Option<Param> {
        let merge = merge_param(&self.known_server_version()?)?;
        Some(("merge", merge.to_string()))
    }
}

/// The `merge` param for a server of this version: `Some(true)` from
/// 2026.3.1 on, and `None`, which leaves it out, for older servers: they
/// don't have the param.
///
/// This is the only place with the rule. The read calls of [`WahaClient`]
/// apply it to the version recorded with
/// [`WahaClient::set_server_version`], so callers don't pass it.
pub fn merge_param(version: &WahaVersion) -> Option<bool> {
    (*version >= WahaVersion::V2026_3_1).then_some(true)
}

fn download_media_param(download_media: bool) -> Param {
    ("downloadMedia", download_media.to_string())
}

/// The params of a history request, without `merge`.
fn history_params(query: &MessagesQuery) -> Vec<Param> {
    let mut params = vec![("limit", query.limit.to_string())];
    params.extend(query.offset.map(|offset| ("offset", offset.to_string())));
    params.extend(query.sort_by.map(|by| ("sortBy", by.as_str().to_owned())));
    params.extend(
        query
            .sort_order
            .map(|order| ("sortOrder", order.as_str().to_owned())),
    );
    params.extend(
        query
            .timestamp_lte
            .map(|at| ("filter.timestamp.lte", at.to_string())),
    );
    params.extend(
        query
            .timestamp_gte
            .map(|at| ("filter.timestamp.gte", at.to_string())),
    );
    params.push(download_media_param(query.download_media));
    params
}
