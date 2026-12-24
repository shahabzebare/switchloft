//! A chat's older pages and its newest messages, on demand (spec M3-06, R6,
//! R7; research receiving §7.2).
//!
//! **History** pages back by time, never by offset: offsets move as new
//! messages arrive. The store answers first, from the oldest message of the
//! page before, by `(ts, pk)`. A page has at most 500 rows, so it can end
//! inside a second, and the next one goes on there (spec M3-06b, R2). When
//! the store has fewer messages than the page needs, or the page reaches the
//! second of its oldest message, which may have more that it doesn't have,
//! WAHA is asked for the page before the oldest stored message. So is a page
//! that the 500 rows end inside that second: what the store lacks of it is
//! stored before the page is read again, so the next page's cursor doesn't
//! leave it out (R2). That bound is inclusive, so what the store has of that
//! second is dropped first. Once WAHA sends fewer than asked for, the chat's
//! history has reached its start, and WAHA isn't asked again. A page says
//! it is at the start only when its last row is the oldest stored message,
//! not just one of its second: a page that the 500 rows end inside the
//! oldest second has more of it to come (R2). A page from WAHA that adds no
//! row to the chat, such as one whose messages name another chat or have no
//! id, ends the call with what the store has: asking again would send the
//! same query (R10). So does a fourth page in one call, less the oldest
//! stored second, as below.
//!
//! **A crowded second** (spec M3-06b, R2). When more stored messages share
//! the bound's second than a page holds, WAHA's page of that second can be
//! all stored. Then the next page of the same filter, by offset, goes on
//! past them: offsets hold within one filter, since what arrives is newer
//! than the bound. It does so while the store has at least as many messages
//! of that second as were paged through; else WAHA's order isn't the
//! store's, and the call ends as above. These pages don't count towards
//! [`MAX_FETCHES`], but have a cap of their own, [`MAX_CROWDED_FETCHES`] a
//! call (spec M3-06c, R2): a call that reaches it ends with what the store
//! has, as above, so one call sends a bounded number of requests whatever
//! its `limit`.
//!
//! Every page of one filter after its first goes on through the bound's
//! second: the page before it brought the chat nothing older, or the bound
//! would have moved. So it asks for [`CROWDED_PAGE`] rows, not `limit` (spec
//! M3-06c, R2): with pages of a small `limit`, every call would stop at the
//! same depth into the second, and a second the store lacks more of than
//! that could never be paged past. What such a page brings is stored, and
//! the page the call returns is still the store's page for `limit`.
//!
//! **A call that [`MAX_FETCHES`] ends** hands out no row of the chat's
//! oldest stored second (spec M3-06d, R1). That call stored some of the
//! chat, and the store may lack more of that second: what a later call
//! stores of it gets higher row ids, so it would sort above a cursor handed
//! out inside that second, where paging back never shows it. The next call,
//! from the page's last row, goes on in that second, so a page can be empty
//! short of the start: the caller asks again from the same place. Three
//! cases keep those rows, each at a cost that #235 takes:
//!
//! - A newest page whose rows are all of that second: an empty one would
//!   leave nothing to page back from. That second is then the chat's
//!   newest, so what later calls store of it sorts above the page, as newer
//!   messages, and paging back from the page doesn't show it.
//! - A call that [`MAX_CROWDED_FETCHES`] ends: it paged only through what
//!   the store has, so every later call at the same `limit` pages through
//!   the same to the same cap, and stores no more of that second. Cutting
//!   would hide those rows for good. A later call at a larger `limit`
//!   reaches a little further, and what it stores sorts above the cursor.
//! - A page that WAHA fails for, or whose WAHA page adds nothing to the
//!   chat: the chat paints from the store offline (plan §2, rule 4). What a
//!   later call stores of that second sorts above the cursor.
//!
//! **The head** of a chat that opens comes newest first, by offset, until a
//! page reaches the newest stored message, at most [`PAGES_PER_CALL`] pages
//! a call, each stored in a batch of its own (spec M3-06b, R1). Where the
//! call goes on is in the chat's row ([`chats::head_cursor`]) before a page
//! that doesn't reach the stored messages is stored, and moves after it. So
//! a call that stops before it gets there, at the cap, on an error,
//! cancelled, or with the app, leaves no hole: the next call goes on there,
//! towards the same message, also after a restart. A chat whose row goes
//! meanwhile, as with its session, ends the call (R4).
//!
//! Both store what comes as [`Origin::History`]: the user reads it, so it
//! counts as unread nowhere, and it doesn't move the session's last event.

use switchloft_store::StoreError;
use switchloft_store::repo::chats::HeadCursor;
use switchloft_store::repo::messages::MessageCursor;
use switchloft_store::repo::{MAX_PAGE_LIMIT, chats, messages};
use waha_api::{MessagesQuery, SortOrder};
use waha_types::{ChatId, SessionKey, WaMessage};

use super::engine::{HistoryPage, PAGE, PAGES_PER_CALL, Shared, SyncError};
use super::ingest::{Origin, full_id};
use crate::events::{ChatRef, StoredMessage};

/// The most pages one history call asks WAHA for, but for those that page
/// on past what the store has of a crowded second
/// ([`MAX_CROWDED_FETCHES`]). Two are usual: the page the store lacks, then
/// the one before it, so the page doesn't end at the oldest stored message.
/// Only a backstop: a page that adds nothing to the chat ends the call first.
pub(super) const MAX_FETCHES: usize = 4;

/// The most pages one history call asks WAHA for to page on past what the
/// store has of a crowded second, on top of [`MAX_FETCHES`] (spec M3-06c,
/// R2). Each asks for [`CROWDED_PAGE`] rows. With it, one call sends at
/// most `MAX_FETCHES + MAX_CROWDED_FETCHES` requests, whatever its `limit`.
pub(super) const MAX_CROWDED_FETCHES: usize = MAX_FETCHES * 5;

/// How many rows a page that goes on through a crowded second asks WAHA
/// for, whatever the call's `limit` (spec M3-06c, R2): as many as a page
/// from the store may hold, [`MAX_PAGE_LIMIT`].
const CROWDED_PAGE: u32 = MAX_PAGE_LIMIT as u32;
const _: () = assert!(CROWDED_PAGE as usize == MAX_PAGE_LIMIT);

/// What the store has of a chat, for one page.
struct Cached {
    /// The page: see [`messages::older_than`].
    rows: Vec<StoredMessage>,
    /// The chat's oldest stored message.
    oldest: Option<MessageCursor>,
    /// Whether its history reached its start.
    at_start: bool,
    /// Where its head refresh goes on.
    head: Option<HeadCursor>,
}

impl Shared {
    /// See [`SyncEngine::history_page`](super::engine::SyncEngine::history_page).
    pub(super) async fn history_page(
        &self,
        chat: ChatRef,
        before: Option<MessageCursor>,
        limit: u32,
    ) -> Result<HistoryPage, SyncError> {
        let limit =
            usize::try_from(limit).map_or(MAX_PAGE_LIMIT, |limit| limit.min(MAX_PAGE_LIMIT));
        if limit == 0 {
            return Ok(HistoryPage::default());
        }
        let page_size = u32::try_from(limit).unwrap_or(PAGE);
        let facts = self
            .facts(&chat.session)
            .await?
            .ok_or(SyncError::UnknownSession)?;
        let session = chat.session.clone();
        let chat_id = self.canonical(&chat).await?;
        // The fetches that count towards MAX_FETCHES, and the ones that
        // paged on past what the store has of a crowded second (R2).
        let (mut fetches, mut crowded_fetches) = (0, 0);
        // The bound of the last fetch, and the offset of its next page:
        // offsets hold only within one filter.
        let mut last: Option<(Option<i64>, u32)> = None;
        // Whether the last fetch paged through a crowded second.
        let mut crowded = false;
        loop {
            let cached = self.cached(&session, &chat_id, before, limit).await?;
            let last_row = cached.rows.last().map(|row| MessageCursor {
                ts: row.message.ts,
                pk: row.pk,
            });
            // WAHA is asked by second: a page that ends in the oldest stored
            // second, even inside it, asks for what the store lacks of it
            // first, so the page read again has it and its last row's cursor
            // doesn't leave it out (R2).
            let reaches_oldest_second = match (last_row, cached.oldest) {
                (Some(last), Some(oldest)) => last.ts <= oldest.ts,
                _ => true,
            };
            // The start is said by row: a page that the 500 rows end inside
            // the oldest second has more of it to come (R2).
            let reaches_oldest_row = last_row.is_none_or(|last| Some(last) == cached.oldest);
            if cached.at_start || (cached.rows.len() >= limit && !reaches_oldest_second) {
                return Ok(HistoryPage {
                    at_start: cached.at_start && reaches_oldest_row,
                    messages: cached.rows,
                    incomplete: false,
                    head: cached.head,
                });
            }
            let incomplete = HistoryPage {
                messages: cached.rows,
                at_start: false,
                incomplete: true,
                head: cached.head,
            };
            if facts.unavailable.is_some() {
                return Ok(incomplete);
            }
            let oldest = cached.oldest.map(|cursor| cursor.ts);
            let bound = match (oldest, before.map(|cursor| cursor.ts)) {
                (Some(oldest), Some(before)) => Some(oldest.min(before)),
                (oldest, before) => oldest.or(before),
            };
            let offset = match last {
                Some((filter, next)) if filter == bound => next,
                _ => 0,
            };
            if crowded && offset > 0 {
                if crowded_fetches == MAX_CROWDED_FETCHES {
                    tracing::debug!(server = %session.server, session = %session.name, "a history page stopped in a crowded second");
                    return Ok(incomplete);
                }
                crowded_fetches += 1;
            } else {
                if fetches == MAX_FETCHES {
                    tracing::debug!(server = %session.server, session = %session.name, "a history page stopped after its last fetch");
                    return Ok(without_oldest_second(incomplete, oldest, before));
                }
                fetches += 1;
            }
            // A page of the same filter as the last goes on through the
            // bound's second, as the bound didn't move: it asks for
            // CROWDED_PAGE rows, whatever `limit` is (spec M3-06c, R2).
            let asked = if offset > 0 { CROWDED_PAGE } else { page_size };
            let query = MessagesQuery {
                offset: (offset > 0).then_some(offset),
                sort_order: Some(SortOrder::Desc),
                timestamp_lte: bound,
                ..MessagesQuery::new(asked)
            };
            let fetched = match self.remote.chat_messages(&session, &chat_id, query).await {
                Ok(fetched) => fetched,
                Err(error) => {
                    tracing::debug!(server = %session.server, session = %session.name, %error, "older messages were not fetched");
                    return Ok(incomplete);
                }
            };
            // Fewer than the page asked for, which isn't always `limit`: the
            // chat's history reached its start.
            let is_last = usize::try_from(asked).is_ok_and(|asked| fetched.len() < asked);
            let next = offset.saturating_add(asked);
            last = Some((bound, next));
            let fresh = self.without_stored(&session, bound, fetched).await?;
            // Every message of a whole page was of the bound's second, and
            // stored.
            let all_stored = fresh.is_empty();
            // Progress is what the store gained in this chat: a message that
            // names another chat, or has no id, adds nothing here.
            let landed = if fresh.is_empty() {
                0
            } else {
                let ingested = self
                    .ingest
                    .page(session.clone(), facts.engine, Origin::History, fresh)
                    .await?;
                ingested
                    .iter()
                    .filter(|row| row.inserted && row.chat.chat_id == chat_id)
                    .count()
            };
            crowded = false;
            if is_last {
                self.mark_start(&session, &chat_id).await?;
            } else if landed == 0 {
                // A whole page of the bound's second that the store has:
                // the next page of the same filter goes on past it, while
                // the store has that many of the second (R2).
                if all_stored && let Some(bound) = bound {
                    let stored = self.stored_at(&session, &chat_id, bound).await?;
                    if usize::try_from(next).is_ok_and(|next| next <= stored) {
                        crowded = true;
                        continue;
                    }
                }
                // A page of messages filed elsewhere, or a crowded second
                // that WAHA orders otherwise: the same query would bring the
                // same page.
                tracing::debug!(server = %session.server, session = %session.name, "a page of history added nothing to the chat");
                return Ok(incomplete);
            }
        }
    }

    /// See [`SyncEngine::refresh_head`](super::engine::SyncEngine::refresh_head).
    pub(super) async fn refresh_head(&self, chat: ChatRef) -> Result<bool, SyncError> {
        let facts = self
            .facts(&chat.session)
            .await?
            .ok_or(SyncError::UnknownSession)?;
        if let Some(reason) = facts.unavailable {
            return Err(SyncError::Unavailable(reason));
        }
        let session = chat.session.clone();
        let chat_id = self.canonical(&chat).await?;
        // Where the last call stopped, if it did before the stored messages,
        // and the time it pages towards.
        let (key, id) = (session.clone(), chat_id.clone());
        let (mut kept, newest) = self
            .changes
            .store
            .read(move |conn| {
                let kept = chats::head_cursor(conn, &key, &id)?;
                let newest = match kept {
                    Some(head) => Some(head.newest),
                    None => messages::ts_bounds(conn, &key, &id)?.map(|(_, newest)| newest),
                };
                Ok((kept, newest))
            })
            .await?;
        let mut offset = kept.map_or(0, |head| head.offset);
        for _ in 0..PAGES_PER_CALL {
            let query = MessagesQuery {
                offset: (offset > 0).then_some(offset),
                sort_order: Some(SortOrder::Desc),
                ..MessagesQuery::new(PAGE)
            };
            let page = self.remote.chat_messages(&session, &chat_id, query).await?;
            let count = page.len();
            let is_last = count < PAGE as usize
                || newest
                    .is_none_or(|newest| page.iter().any(|message| message.timestamp <= newest));
            // A page that doesn't reach the stored messages leaves a hole
            // under it until the next call fills it: the store says where
            // that call goes on before the page is in (R1).
            let here = newest.map(|newest| HeadCursor { newest, offset });
            if !is_last && kept != here {
                self.keep_head(&session, &chat_id, here).await?;
                kept = here;
            }
            if count > 0 {
                self.ingest
                    .page(session.clone(), facts.engine, Origin::History, page)
                    .await?;
            }
            // The offset comes from the store too: never overflow on it.
            offset = offset.saturating_add(PAGE);
            let next = if is_last {
                None
            } else {
                newest.map(|newest| HeadCursor { newest, offset })
            };
            if kept != next {
                self.keep_head(&session, &chat_id, next).await?;
                kept = next;
            }
            if is_last {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Stores where the chat's head refresh goes on: `None` once it reached
    /// the stored messages. A chat whose row is gone, as with its session,
    /// ends the call (spec M3-06b, R4).
    async fn keep_head(
        &self,
        session: &SessionKey,
        chat_id: &ChatId,
        cursor: Option<HeadCursor>,
    ) -> Result<(), SyncError> {
        let (key, id) = (session.clone(), chat_id.clone());
        let kept = self
            .changes
            .write(move |conn| {
                chats::set_head_cursor(conn, &key, &id, cursor)?;
                Ok(((), Vec::new()))
            })
            .await;
        match kept {
            Ok(()) => Ok(()),
            Err(StoreError::NotFound) => Err(SyncError::UnknownSession),
            Err(error) => Err(error.into()),
        }
    }

    /// How many of the chat's stored messages were sent in the second `ts`.
    async fn stored_at(
        &self,
        session: &SessionKey,
        chat_id: &ChatId,
        ts: i64,
    ) -> Result<usize, SyncError> {
        let (session, chat_id) = (session.clone(), chat_id.clone());
        let counted = self
            .changes
            .store
            .read(move |conn| messages::count_at(conn, &session, &chat_id, ts));
        Ok(counted.await?)
    }

    /// The page from the store, with the chat's oldest stored message,
    /// whether its history reached its start, and where its head refresh
    /// goes on, read back to back in one store call. Each statement has its
    /// own read transaction: it is not one snapshot.
    async fn cached(
        &self,
        session: &SessionKey,
        chat_id: &ChatId,
        before: Option<MessageCursor>,
        limit: usize,
    ) -> Result<Cached, SyncError> {
        let (session, chat_id) = (session.clone(), chat_id.clone());
        let cached = self.changes.store.read(move |conn| {
            Ok(Cached {
                rows: messages::older_than(conn, &session, &chat_id, before, limit)?,
                oldest: messages::oldest(conn, &session, &chat_id)?,
                at_start: chats::history_start_reached(conn, &session, &chat_id)?,
                head: chats::head_cursor(conn, &session, &chat_id)?,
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

/// `page`, which [`MAX_FETCHES`] ended, without its rows of the second
/// `oldest`, the chat's oldest stored one (spec M3-06d, R1): see the module
/// docs. The rows come newest first, so those are its last. The newest
/// page, `before` none, keeps them when they are all it has.
fn without_oldest_second(
    mut page: HistoryPage,
    oldest: Option<i64>,
    before: Option<MessageCursor>,
) -> HistoryPage {
    let Some(oldest) = oldest else {
        return page;
    };
    let newer = page
        .messages
        .iter()
        .take_while(|row| row.message.ts > oldest)
        .count();
    if newer > 0 || before.is_some() {
        page.messages.truncate(newer);
    }
    page
}
