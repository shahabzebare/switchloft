//! A chat's older pages and its newest messages, on demand (spec M3-06, R6,
//! R7; research receiving §7.2).
//!
//! **History** pages back by time, never by offset: offsets move as new
//! messages arrive. The store answers first. When it has fewer messages than
//! the page needs, or the page reaches its oldest message, whose second may
//! have more that it doesn't have, WAHA is asked for the page before the
//! oldest stored message. That bound is inclusive, so what the store has of
//! that second is dropped first. Once WAHA sends fewer than asked for, the
//! chat's history has reached its start, and WAHA isn't asked again.
//!
//! **The head** of a chat that opens comes newest first, by offset, until a
//! page reaches the newest stored message.
//!
//! Both store what comes as [`Origin::History`]: the user reads it, so it
//! counts as unread nowhere, and it doesn't move the session's last event.

use switchloft_store::repo::{MAX_PAGE_LIMIT, chats, messages};
use waha_api::{MessagesQuery, SortOrder};
use waha_types::{ChatId, SessionKey, WaMessage};

use super::engine::{HistoryPage, PAGE, Shared, SyncError};
use super::ingest::{Origin, full_id};
use crate::events::{ChatRef, StoredMessage};

/// What the store has of a chat, for one page.
struct Cached {
    /// The page: see [`messages::older_than`].
    rows: Vec<StoredMessage>,
    /// The time of the chat's oldest stored message.
    oldest: Option<i64>,
    /// Whether its history reached its start.
    at_start: bool,
}

impl Shared {
    /// See [`SyncEngine::history_page`](super::engine::SyncEngine::history_page).
    pub(super) async fn history_page(
        &self,
        chat: ChatRef,
        before_ts: Option<i64>,
        limit: u32,
    ) -> Result<HistoryPage, SyncError> {
        let limit =
            usize::try_from(limit).map_or(MAX_PAGE_LIMIT, |limit| limit.min(MAX_PAGE_LIMIT));
        if limit == 0 {
            return Ok(HistoryPage::default());
        }
        let facts = self
            .facts(&chat.session)
            .await?
            .ok_or(SyncError::UnknownSession)?;
        let session = chat.session.clone();
        let chat_id = self.canonical(&chat).await?;
        loop {
            let cached = self.cached(&session, &chat_id, before_ts, limit).await?;
            let page_oldest = cached.rows.last().map(|row| row.message.ts);
            let reaches_oldest = page_oldest.is_none() || page_oldest <= cached.oldest;
            if cached.at_start || (cached.rows.len() >= limit && !reaches_oldest) {
                return Ok(HistoryPage {
                    at_start: cached.at_start && reaches_oldest,
                    messages: cached.rows,
                    incomplete: false,
                });
            }
            let incomplete = HistoryPage {
                messages: cached.rows,
                at_start: false,
                incomplete: true,
            };
            if facts.unavailable.is_some() {
                return Ok(incomplete);
            }
            let bound = match (cached.oldest, before_ts) {
                (Some(oldest), Some(before)) => Some(oldest.min(before)),
                (oldest, before) => oldest.or(before),
            };
            let query = MessagesQuery {
                sort_order: Some(SortOrder::Desc),
                timestamp_lte: bound,
                ..MessagesQuery::new(u32::try_from(limit).unwrap_or(PAGE))
            };
            let fetched = match self.remote.chat_messages(&session, &chat_id, query).await {
                Ok(fetched) => fetched,
                Err(error) => {
                    tracing::debug!(server = %session.server, %error, "older messages were not fetched");
                    return Ok(incomplete);
                }
            };
            let is_last = fetched.len() < limit;
            let fresh = self.without_stored(&session, bound, fetched).await?;
            let is_new = !fresh.is_empty();
            if is_new {
                self.ingest
                    .page(session.clone(), facts.engine, Origin::History, fresh)
                    .await?;
            }
            if is_last {
                self.mark_start(&session, &chat_id).await?;
            } else if !is_new {
                // A whole page of one second the store has: paging by time
                // can't get past it.
                tracing::debug!(server = %session.server, "a page of history brought nothing new");
                return Ok(incomplete);
            }
        }
    }

    /// See [`SyncEngine::refresh_head`](super::engine::SyncEngine::refresh_head).
    pub(super) async fn refresh_head(&self, chat: ChatRef) -> Result<(), SyncError> {
        let facts = self
            .facts(&chat.session)
            .await?
            .ok_or(SyncError::UnknownSession)?;
        if let Some(reason) = facts.unavailable {
            return Err(SyncError::Unavailable(reason));
        }
        let session = chat.session.clone();
        let chat_id = self.canonical(&chat).await?;
        let (key, id) = (session.clone(), chat_id.clone());
        let newest = self
            .changes
            .store
            .read(move |conn| messages::ts_bounds(conn, &key, &id))
            .await?
            .map(|(_, newest)| newest);
        let mut fetched = Vec::new();
        let mut offset = 0;
        loop {
            let query = MessagesQuery {
                offset: (offset > 0).then_some(offset),
                sort_order: Some(SortOrder::Desc),
                ..MessagesQuery::new(PAGE)
            };
            let page = self.remote.chat_messages(&session, &chat_id, query).await?;
            let count = page.len();
            let overlaps =
                newest.is_none_or(|newest| page.iter().any(|message| message.timestamp <= newest));
            fetched.extend(page);
            if overlaps || count < PAGE as usize {
                break;
            }
            offset += PAGE;
        }
        self.ingest
            .page(session, facts.engine, Origin::History, fetched)
            .await?;
        Ok(())
    }

    /// The page from the store, with the chat's oldest stored time and
    /// whether its history reached its start.
    async fn cached(
        &self,
        session: &SessionKey,
        chat_id: &ChatId,
        before_ts: Option<i64>,
        limit: usize,
    ) -> Result<Cached, SyncError> {
        let (session, chat_id) = (session.clone(), chat_id.clone());
        let cached = self.changes.store.read(move |conn| {
            Ok(Cached {
                rows: messages::older_than(conn, &session, &chat_id, before_ts, limit)?,
                oldest: messages::ts_bounds(conn, &session, &chat_id)?.map(|(oldest, _)| oldest),
                at_start: chats::history_start_reached(conn, &session, &chat_id)?,
            })
        });
        Ok(cached.await?)
    }

    /// `fetched` without what the store has of the second at `bound`, the
    /// inclusive bound it was asked from (R6).
    async fn without_stored(
        &self,
        session: &SessionKey,
        bound: Option<i64>,
        fetched: Vec<WaMessage>,
    ) -> Result<Vec<WaMessage>, SyncError> {
        let Some(bound) = bound else {
            return Ok(fetched);
        };
        let key = session.clone();
        let read = self.changes.store.read(move |conn| {
            let mut fresh = Vec::with_capacity(fetched.len());
            for message in fetched {
                let is_stored = message.timestamp == bound
                    && match full_id(&message) {
                        Some(id) => messages::get(conn, &key, &id)?.is_some(),
                        None => false,
                    };
                if !is_stored {
                    fresh.push(message);
                }
            }
            Ok(fresh)
        });
        Ok(read.await?)
    }

    /// Marks that the chat's history reached its start. A chat that isn't
    /// stored has nothing to mark.
    async fn mark_start(&self, session: &SessionKey, chat_id: &ChatId) -> Result<(), SyncError> {
        let (key, id) = (session.clone(), chat_id.clone());
        let marked = self
            .changes
            .write(
                move |conn| match chats::set_history_start_reached(conn, &key, &id) {
                    Ok(()) | Err(switchloft_store::StoreError::NotFound) => Ok(((), Vec::new())),
                    Err(error) => Err(error),
                },
            )
            .await;
        Ok(marked?)
    }
}
