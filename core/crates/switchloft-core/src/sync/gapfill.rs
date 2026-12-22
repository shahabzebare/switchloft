//! Filling what the socket missed (spec M3-06, R4, R5; Plan §6.7; research
//! receiving §7.3).
//!
//! The gap starts at the session's gap cursor: its last event when the
//! socket opened or dropped, or where an earlier gap-fill stopped. A row
//! without either starts at its last overview, and one without that too has
//! nothing to start from: a gap-fill never asks from 0, which is every
//! message the server has.
//!
//! - **NOWEB and GOWS** ([`Action::GapFillAllMessages`]): one query over every
//!   chat, `chats/all/messages` from the cursor, oldest first, 100 at a time
//!   by offset until a page is empty. The filter stays the same, so what
//!   arrives meanwhile comes at the end and the offsets hold. The cursor
//!   moves to each stored page's newest message, so a gap-fill that stops
//!   goes on from there. A server without the `all` chat (404, 501) is filled
//!   chat by chat instead, and the registry learns it (Plan §7: a 404 or 501
//!   downgrades the action for that server at runtime), so its next
//!   gap-fills go chat by chat at once. A 404 counts only once the session
//!   answers the overview: then the route was missing, not the session.
//! - **WEBJS and WPP**: the first overview page, stored with its time as
//!   `last_overview_at`, then each chat whose `lastMessage` is newer than
//!   its newest stored message, newest first, 50 at a time by offset until
//!   a page is shorter, from that message (or from the cursor, whichever is
//!   older). A chat with no stored message is filled from the cursor, and
//!   so is one whose newest stored message is past the cursor: the socket
//!   brought it after the gap.
//!
//! [`Action::GapFillAllMessages`]: crate::caps::Action::GapFillAllMessages

use switchloft_store::repo::sync_state;
use waha_api::{ApiError, ChatSummary, MessagesQuery, SortOrder};
use waha_types::{ChatId, Engine, SessionKey};

use crate::caps::{Action, Learned, SettingsLearnedStore};

use super::engine::{ALL_PAGE, Facts, PAGE, Paged, Shared, SyncError, SyncPhase, unix_s};
use super::ingest::Origin;
use super::remote::RemoteError;

impl Shared {
    /// Fills the session's gap, then goes `Live`. The gap closes, unless the
    /// fill failed or another gap opened meanwhile: then the next gap-fill
    /// goes on from the cursor.
    pub(super) async fn gap_fill(
        &self,
        session: &SessionKey,
        facts: &Facts,
    ) -> Result<(), SyncError> {
        let opened = {
            let _gaps = self.gaps.lock().await;
            self.enter(session, SyncPhase::GapFill).await;
            let key = session.clone();
            self.changes
                .write(move |conn| Ok((sync_state::open_gap(conn, &key)?, Vec::new())))
                .await
        };
        let filled = match opened {
            // No row: the session's rows went with its account meanwhile.
            Ok(None) => Ok(()),
            Ok(Some(cursor)) => {
                let overview = facts
                    .state
                    .as_ref()
                    .and_then(|state| state.last_overview_at);
                match cursor.or(overview) {
                    Some(from) if facts.all_messages => {
                        let mut done = 0;
                        self.fill_all(session, facts, from, &mut done)
                            .await
                            .map(|_| ())
                    }
                    Some(from) => self.fill_by_chat(session, facts, from).await,
                    None => {
                        tracing::debug!(server = %session.server, session = %session.name, "a gap without a start was not filled");
                        Ok(())
                    }
                }
            }
            Err(error) => Err(error.into()),
        };
        let _gaps = self.gaps.lock().await;
        let reopened = self
            .machines()
            .get_mut(session)
            .is_some_and(|machine| std::mem::take(&mut machine.reopened));
        let closed = if filled.is_ok() && !reopened {
            let key = session.clone();
            self.changes
                .write(move |conn| {
                    sync_state::set_gap_fill_cursor(conn, &key, None)?;
                    Ok(((), Vec::new()))
                })
                .await
                .map_err(SyncError::from)
        } else {
            Ok(())
        };
        self.enter(session, SyncPhase::Live).await;
        filled.and(closed)
    }

    /// Every chat at once, from `from` (NOWEB, GOWS).
    pub(super) async fn fill_all(
        &self,
        session: &SessionKey,
        facts: &Facts,
        from: i64,
        done: &mut usize,
    ) -> Result<Paged<i64>, SyncError> {
        let mut offset = 0;
        loop {
            let page = match self
                .remote
                .all_messages(session, from, ALL_PAGE, offset)
                .await
            {
                Ok(page) => page,
                Err(RemoteError::Api(ApiError::NotFound { .. } | ApiError::Unsupported { .. }))
                    if offset == 0 =>
                {
                    tracing::debug!(server = %session.server, session = %session.name, "no all chat: the gap fills chat by chat");
                    // A session that answers the overview exists: the 404
                    // was the route's.
                    let rows = self.remote.overview(session, PAGE, 0).await?;
                    self.learn_no_all_chat(session, facts).await;
                    self.fill_from_overview(session, facts, from, rows).await?;
                    return Ok(Paged::Done);
                }
                Err(error) => return Err(error.into()),
            };
            let Some(reached) = page.iter().map(|message| message.timestamp).max() else {
                return Ok(Paged::Done);
            };
            *done += page.len();
            self.ingest
                .page(session.clone(), facts.engine, Origin::GapFill, page)
                .await?;
            let key = session.clone();
            self.changes
                .write(move |conn| {
                    sync_state::set_gap_fill_cursor(conn, &key, Some(reached))?;
                    Ok(((), Vec::new()))
                })
                .await?;
            self.progress(session, *done, 0).await;
            offset += ALL_PAGE;
        }
    }

    /// Records that the session's server has no `all` chat. A save that
    /// fails still holds for this run.
    async fn learn_no_all_chat(&self, session: &SessionKey, facts: &Facts) {
        let learned = SettingsLearnedStore::new(self.changes.store.clone());
        let saved = self
            .caps
            .learn(
                &learned,
                &facts.server,
                Action::GapFillAllMessages,
                Learned::Unsupported,
            )
            .await;
        if let Err(error) = saved {
            tracing::warn!(server = %session.server, %error, "that the server has no all chat was not saved");
        }
    }

    /// Chat by chat, from the first overview page (WEBJS, WPP).
    async fn fill_by_chat(
        &self,
        session: &SessionKey,
        facts: &Facts,
        from: i64,
    ) -> Result<(), SyncError> {
        let rows = self.remote.overview(session, PAGE, 0).await?;
        self.fill_from_overview(session, facts, from, rows).await
    }

    /// [`Shared::fill_by_chat`] once the first overview page is in. The
    /// page is stored, and so is when the chat list was paged.
    async fn fill_from_overview(
        &self,
        session: &SessionKey,
        facts: &Facts,
        from: i64,
        rows: Vec<ChatSummary>,
    ) -> Result<(), SyncError> {
        let heads = self.store_overview(session, rows).await?;
        let (key, now) = (session.clone(), unix_s(&*self.clock));
        self.changes
            .write(move |conn| {
                sync_state::set_last_overview_at(conn, &key, now)?;
                Ok(((), Vec::new()))
            })
            .await?;
        let behind: Vec<(ChatId, i64)> = heads
            .into_iter()
            .filter_map(|head| {
                let newest = head.last_message_ts?;
                let cached = head.cached_ts;
                let since = if cached == 0 { from } else { cached.min(from) };
                let is_behind = newest > cached || cached > from;
                (is_behind && newest >= since).then_some((head.chat, since))
            })
            .collect();
        let total = behind.len();
        self.progress(session, 0, total).await;
        for (done, (chat, since)) in behind.iter().enumerate() {
            self.newest_since(session, facts.engine, chat, *since, 0)
                .await?;
            self.progress(session, done + 1, total).await;
        }
        Ok(())
    }

    /// Every message of the chat sent at or after `since`, newest first, in
    /// pages until one is shorter. Stored together, so the chat's newest
    /// message moves only once all of them are in.
    pub(super) async fn newest_since(
        &self,
        session: &SessionKey,
        engine: Engine,
        chat: &ChatId,
        since: i64,
        offset: u32,
    ) -> Result<Paged<u32>, SyncError> {
        let mut messages = Vec::new();
        let mut offset = offset;
        loop {
            let query = MessagesQuery {
                offset: (offset > 0).then_some(offset),
                sort_order: Some(SortOrder::Desc),
                timestamp_gte: Some(since),
                ..MessagesQuery::new(PAGE)
            };
            let page = self.remote.chat_messages(session, chat, query).await?;
            let count = page.len();
            messages.extend(page);
            if count < PAGE as usize {
                self.ingest
                    .page(session.clone(), engine, Origin::GapFill, messages)
                    .await?;
                return Ok(Paged::Done);
            }
            offset += PAGE;
        }
    }
}
