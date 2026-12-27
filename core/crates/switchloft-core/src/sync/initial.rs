//! A session's first sync (spec M3-06, R2, R3; research receiving §7.1).
//!
//! The chat list comes in overview pages of 50 until one is shorter, and
//! each row is stored as a chat (R3). Then the 30 newest direct and group
//! chats get their 50 newest messages: channels, statuses and broadcasts
//! wait until the user opens them. Last, the session's `sync_state` row says
//! that it is synced, with the newest stored message as its last event, or
//! the time the first sync started when it stored none: a gap-fill never
//! starts from nothing, which would be every message the server has. The
//! same write forgets the messages the first sync stored without counting
//! them as unread (spec M3-07b): a socket copy that comes from then on is a
//! duplicate, and counts nothing. That write is an item in ingest's queue:
//! every event queued there before it is written first, so a socket copy
//! that waits in ingest when the first sync ends still takes its mark, and
//! one queued after it counts nothing (spec M3-07c, R1). A gap-fill that
//! failed on an earlier row, as on another account's, no longer holds the
//! session (spec M3-06c, R3).
//! Where a gap-fill stalled is forgotten as soon as a first sync starts
//! (spec M3-06c, R1).

use switchloft_store::repo::chats;
use switchloft_store::repo::sync_state::{self, SyncState};
use switchloft_store::repo::uncounted;
use waha_api::{ApiError, MessagesQuery, SortOrder};
use waha_types::{ChatId, SessionKey};

use super::engine::{Facts, INITIAL_CHATS, PAGE, Shared, SyncError, SyncPhase, Trigger, unix_s};
use super::ingest::Origin;
use super::remote::RemoteError;

impl Shared {
    /// Runs the session's first sync. A chat the server says it doesn't
    /// have is left out; any other failure stops it, and the next trigger
    /// runs it again from the start.
    pub(super) async fn initial(
        &self,
        session: &SessionKey,
        facts: &Facts,
    ) -> Result<(), SyncError> {
        let started = unix_s(&*self.clock);
        // What WAHA has may not be what it was, as with another account:
        // the next gap-fill reads a second one stalled on from its first
        // page again (spec M3-06c, R1).
        if let Some(machine) = self.machines().get_mut(session) {
            machine.stalled = None;
        }
        self.enter(session, SyncPhase::Initial).await;
        let chats = self.page_overview(session).await?;
        let newest: Vec<ChatId> = chats
            .into_iter()
            .filter(|chat| matches!(chat, ChatId::Contact(_) | ChatId::Lid(_) | ChatId::Group(_)))
            .take(INITIAL_CHATS)
            .collect();
        let total = newest.len();
        self.progress(session, 0, total).await;
        for (done, chat) in newest.iter().enumerate() {
            let query = MessagesQuery {
                sort_order: Some(SortOrder::Desc),
                ..MessagesQuery::new(PAGE)
            };
            match self.remote.chat_messages(session, chat, query).await {
                Ok(messages) => {
                    self.ingest
                        .page(session.clone(), facts.engine, Origin::Initial, messages)
                        .await?;
                }
                Err(RemoteError::Api(ApiError::NotFound { .. })) => {
                    tracing::debug!(server = %session.server, "a chat of the overview has no messages to give");
                }
                Err(error) => return Err(error.into()),
            }
            self.progress(session, done + 1, total).await;
        }
        #[cfg(test)]
        {
            let pause = self
                .before_end
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(pause) = pause {
                pause.await;
            }
        }
        self.finish_initial(session, started).await
    }

    /// Every overview page, stored as it comes (R3), until one has fewer
    /// than [`PAGE`] rows. Returns the chats' ids as the server sent them,
    /// newest first.
    async fn page_overview(&self, session: &SessionKey) -> Result<Vec<ChatId>, SyncError> {
        let mut chats = Vec::new();
        let mut offset = 0;
        loop {
            let rows = self.remote.overview(session, PAGE, offset).await?;
            let count = rows.len();
            let heads = self.store_overview(session, rows).await?;
            chats.extend(heads.into_iter().map(|head| head.chat));
            if count < PAGE as usize {
                return Ok(chats);
            }
            offset += PAGE;
        }
    }

    /// Stores the session's `sync_state` row, and forgets the messages the
    /// first sync didn't count (spec M3-07b), then goes `Live`. The write is
    /// an item in ingest's queue: what was queued there before it is written
    /// first, as during the first sync, and what is queued after it is
    /// written after it (spec M3-07c, R1). Its last event is the newest
    /// stored message, or `started`, the time the first sync started, in
    /// Unix seconds, when there is none. When its socket dropped during the
    /// first sync, the row has a gap open from the newest message stored
    /// before the drop, and a gap-fill follows. Otherwise a resync that came
    /// meanwhile has nothing more to bring.
    ///
    /// No gap-fill failed on the new row: a gap-fill that failed on the
    /// session's row before, as on another account's, holds the session no
    /// more (spec M3-06c, R3). That is once the row is stored, not when the
    /// first sync starts: one that fails partway stores no row, and the
    /// flag still tells of the gap of the row that is stored, such as an
    /// account's that comes back.
    async fn finish_initial(&self, session: &SessionKey, started: i64) -> Result<(), SyncError> {
        let _gaps = self.gaps.lock().await;
        let gap = self
            .machines()
            .get_mut(session)
            .and_then(|machine| machine.gap_from.take());
        // A drop before any message was stored left nothing to start from:
        // what the first sync fetched after it is newer than the drop.
        let cursor = gap.flatten();
        let key = session.clone();
        let now = unix_s(&*self.clock);
        // Ingest leaves it out for a session that was deleted meanwhile.
        let stored = self
            .ingest
            .write_in_order(session.clone(), move |conn| {
                let state = SyncState {
                    last_event_ts: chats::newest_ts(conn, &key)?.or(Some(started)),
                    last_overview_at: Some(now),
                    gap_fill_cursor: cursor,
                    session: key,
                };
                sync_state::upsert(conn, &state)?;
                uncounted::forget(conn, &state.session)?;
                Ok(())
            })
            .await?;
        if !stored {
            self.enter(session, SyncPhase::Idle).await;
            return Ok(());
        }
        if let Some(machine) = self.machines().get_mut(session) {
            machine.gap_failed = false;
            machine.next = match (cursor, machine.next) {
                (Some(_), next) => next.max(Some(Trigger::Resynced)),
                (None, Some(Trigger::Resynced)) => None,
                (None, next) => next,
            };
        }
        self.enter(session, SyncPhase::Live).await;
        Ok(())
    }
}
