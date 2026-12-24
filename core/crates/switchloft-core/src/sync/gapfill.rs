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
//!   answers the overview: then the route was missing, not the session. It
//!   counts only on the first page of a gap-fill's first call, from offset
//!   0, too: once the route has served a page, a 404 or 501 is an error
//!   like any other, and the gap stays open (spec M3-06b, R1). So it is in
//!   a gap-fill that asked for a stall's last page again (below), even on
//!   the second's first page after it: the route answered that request.
//! - **WEBJS and WPP**: the first overview page, stored with its time as
//!   `last_overview_at`, then each chat whose `lastMessage` is newer than
//!   its newest stored message, newest first, 50 at a time by offset until
//!   a page is shorter, from that message (or from the cursor, whichever is
//!   older). A chat with no stored message is filled from the cursor, and
//!   so is one whose newest stored message is past the cursor: the socket
//!   brought it after the gap.
//!
//! **Calls** (spec M3-06b, R1). Both page in calls of at most
//! [`PAGES_PER_CALL`] pages, and store each page as it comes, in a batch of
//! its own. A call of every chat that stops at the cap leaves the cursor at
//! its newest stored message, and the next call asks from there: its offsets
//! start at 0 again. A call of one chat that stops at the cap gives the
//! offset of its next page, and the next call goes on there, with the same
//! filter.
//!
//! **A crowded second** (spec M3-06c, R1). A call of every chat whose pages
//! all had one time, the second it asked from, didn't get past that second:
//! asked from it again, the next call would bring the same pages. So the
//! next call keeps the filter and goes on at the next offset: offsets hold
//! while the filter stays the same, as above. Once a page reaches a later
//! second, every message of the crowded one is in, and the call after asks
//! from the later one as usual. A gap-fill makes at most [`CROWDED_CALLS`]
//! calls from one second. Then it stops ([`SyncError::Stalled`]) and logs it
//! at warn. The gap stays open at that second, and the session's machine
//! keeps where the gap-fill stopped, for the run ([`Stall`]): the second,
//! and the last page its last call read, with how many messages that page
//! had and the id of its last one. That page can be short: a call goes on
//! until a page is empty. The next gap-fill whose cursor is still that
//! second asks for that page again, with the same filter and offset. If the
//! message the stall read last is at the same place in it, the second is as
//! it was up to there: the page is stored, with any message that came into
//! its places since, and the gap-fill goes on at the page after it, its cap
//! counted from there. So that page is asked for twice, and no other page
//! of the second. Else the second changed, as when messages came into it or
//! went, or another account's are there. Going on could skip messages: one
//! that came into the second before that page would never be read, and
//! more going than that page had would skip some after it; an empty page
//! after it could close the gap over every later second. So the gap-fill
//! reads the second from offset 0. While the second stays as it was, each
//! gap-fill of a run gets further through it; one that finds it changed
//! gets only as far as the cap from its first page. Once a page reaches a
//! later second, the cursor moves past it as usual. Until then a gap-fill
//! brings nothing after that second; no message is skipped.
//!
//! Each gap-fill of every chat takes what is kept as it starts. One from
//! another cursor drops it. One from that second keeps where it stalls
//! instead, if it stalls again, or puts it back when going on fails: when
//! asking for the stall's last page again fails, or storing it does,
//! nothing past the stall was read. A 404 or 501 to that page drops it,
//! though, whoever's 404 it is: the `all` chat may be gone, and the next
//! gap-fill starts at the second's first page, where that may fall back
//! to chat by chat. Any other failure after it asked for that page drops
//! it too: a later gap-fill from that second reads it from its first page.
//! A gap-fill that fills its gap drops it, whichever way it filled it; so
//! does a first sync as it starts, and forgetting the session. A gap-fill
//! that fails before it asks every chat, as when its gap can't be opened,
//! or one of a server it fills chat by chat that fails, leaves it as it
//! was. Nothing is kept after the app starts again: its first gap-fill
//! reads the second from offset 0 again up to the cap, and the one after
//! goes on.
//!
//! Offsets hold only while the filter stays the same and what arrives
//! meanwhile comes at the end, as above: within a gap-fill, and for the
//! second a gap-fill stalled on, across the gap-fills of one run. That also
//! needs WAHA to keep one second's messages in the same order from one
//! query to the next, which isn't confirmed yet (#223, open question 7,
//! waiting on the #207 captures). The page asked for again catches a second
//! that lost or gained messages before the one the stall read last: then
//! the gap-fill reads the second again, as it did before it kept where a
//! stall stopped. It doesn't catch as many messages going as coming before
//! it, or an order that changed but left that message in its place: those
//! are still the open question.
//!
//! **The end.** A gap-fill that fills its gap closes it and goes `Live`. One
//! that fails leaves the gap open and goes `Idle` (spec M3-06b, R4), and a
//! `WORKING` status doesn't make the session `Live` till a gap-fill fills
//! it: the next gap-fill, after a reconnect or a wake, goes on from the
//! cursor. One that stalled leaves the gap open too, but goes `Live` at
//! once (spec M3-06c, R1): the next gap-fill goes on where it stopped, and
//! a session that waited `Idle` for `WORKING` could wait for the rest of
//! the run: a `WORKING` session hears it again when its timelock or capping
//! changes (research receiving, gotcha 25), which may not happen in this
//! run.
//!
//! [`Action::GapFillAllMessages`]: crate::caps::Action::GapFillAllMessages

use switchloft_store::repo::sync_state;
use waha_api::{ApiError, ChatSummary, MessagesQuery, SortOrder};
use waha_types::{ChatId, Engine, SessionKey, WaMessage};

use crate::caps::{Action, Learned, SettingsLearnedStore};

use super::engine::{
    ALL_PAGE, Facts, LastPage, PAGE, PAGES_PER_CALL, Paged, Shared, Stall, SyncError, SyncPhase,
    unix_s,
};
use super::ingest::Origin;
use super::remote::RemoteError;

/// The most calls of [`Shared::fill_all`] one gap-fill makes from the same
/// second (spec M3-06c, R1). Those calls, of [`PAGES_PER_CALL`] pages of
/// [`ALL_PAGE`] each, read 10,000 messages sent in one second over every
/// chat, far more than one second of a gap is expected to hold. The cap is
/// there so that a second whose pages never end, whatever the cause, costs
/// a gap-fill no more requests than `CROWDED_CALLS` calls that move on.
pub(super) const CROWDED_CALLS: u32 = 10;
const _: () = assert!(CROWDED_CALLS * PAGES_PER_CALL * ALL_PAGE == 10_000);

/// What the calls of one gap-fill of every chat read so far.
#[derive(Debug, Default)]
pub(super) struct Tally {
    /// How many messages came.
    pub(super) done: usize,
    /// The last page that had messages.
    pub(super) last: Option<LastPage>,
}

impl Shared {
    /// Fills the session's gap, then goes `Live`. The gap closes, unless the
    /// fill failed or another gap opened meanwhile: then the next gap-fill
    /// goes on from the cursor. One that failed goes `Idle`, not `Live`, and
    /// holds the session there (spec M3-06b, R4). One that stalled goes
    /// `Live`, its gap open at the second it stalled on, and the next one
    /// goes on where it stopped (spec M3-06c, R1).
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
                        self.fill_every_chat(session, facts, from).await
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
        let ended = filled.and(closed);
        // The next gap-fill goes on where this one stalled, and `WORKING`
        // may not come again in this run: the session goes `Live`, its gap
        // open there (spec M3-06c, R1).
        let stalled = matches!(ended, Err(SyncError::Stalled));
        if let Some(machine) = self.machines().get_mut(session) {
            machine.gap_failed = ended.is_err() && !stalled;
            // A gap that is filled has no second to go on in.
            if ended.is_ok() {
                machine.stalled = None;
            }
        }
        let phase = if ended.is_ok() || stalled {
            SyncPhase::Live
        } else {
            SyncPhase::Idle
        };
        self.enter(session, phase).await;
        ended
    }

    /// Every chat at once, from `from` (NOWEB, GOWS): [`Shared::fill_all`]
    /// until its pages are all in, each call from the cursor the last one
    /// left. A call that didn't get past the second it asked from is
    /// followed by one with the same filter, at the next offset, at most
    /// [`CROWDED_CALLS`] in all (spec M3-06c, R1). Then it stops, and the
    /// session's machine keeps where ([`Stall`]): the next gap-fill from
    /// the second it stalled on goes on there, while the second is as it
    /// was. The last progress event says how many messages came.
    async fn fill_every_chat(
        &self,
        session: &SessionKey,
        facts: &Facts,
        from: i64,
    ) -> Result<(), SyncError> {
        // Where the last gap-fill stalled, if it asked from this cursor.
        let kept = self
            .machines()
            .get_mut(session)
            .and_then(|machine| machine.stalled.take());
        let mut tally = Tally::default();
        // Whether the `all` chat has yet to answer this gap-fill: only its
        // first page may fall back to chat by chat (spec M3-06b, R1).
        let mut first = true;
        let start = match kept {
            Some(stall) if stall.second == from => {
                match self.resume(session, facts, &stall, &mut tally).await {
                    Ok(start) => {
                        // It answered with the stall's last page.
                        first = false;
                        start
                    }
                    Err(error) => {
                        // Nothing past the stall's last page was read: the
                        // stall still holds. Unless the `all` chat answered
                        // 404 or 501: then it may be gone, and the next
                        // gap-fill starts at the second's first page, where
                        // that may fall back to chat by chat (spec M3-06b,
                        // R1).
                        let gone = matches!(
                            error,
                            SyncError::Remote(RemoteError::Api(
                                ApiError::NotFound { .. } | ApiError::Unsupported { .. }
                            ))
                        );
                        if !gone && let Some(machine) = self.machines().get_mut(session) {
                            machine.stalled = Some(stall);
                        }
                        return Err(error);
                    }
                }
            }
            _ => 0,
        };
        let (mut from, mut offset) = (from, start);
        // The calls so far that asked from `from`.
        let mut calls = 0;
        let cap = self.crowded_calls();
        let call = PAGES_PER_CALL * ALL_PAGE;
        loop {
            let paged = self
                .fill_all(session, facts, from, offset, &mut tally, first)
                .await?;
            first = false;
            calls += 1;
            match paged {
                Paged::Done => break,
                Paged::More(cursor) if cursor > from => (from, offset, calls) = (cursor, 0, 0),
                Paged::More(_) if calls < cap => offset = offset.saturating_add(call),
                Paged::More(_) => {
                    let next = offset.saturating_add(call);
                    // A call that stopped at its cap read pages with
                    // messages, its last perhaps short.
                    if let Some(page) = tally.last.take()
                        && let Some(machine) = self.machines().get_mut(session)
                    {
                        machine.stalled = Some(Stall { second: from, page });
                    }
                    tracing::warn!(
                        server = %session.server,
                        session = %session.name,
                        pages = calls * PAGES_PER_CALL,
                        offset = next,
                        "a gap-fill stalled: one second has more messages than it reads"
                    );
                    return Err(SyncError::Stalled);
                }
            }
        }
        if tally.done > 0 {
            self.progress(session, tally.done, tally.done).await;
        }
        Ok(())
    }

    /// Goes on after `stall`, in a gap-fill from its second: asks for the
    /// stall's last page again. If the message the stall read last is at
    /// the same place in it, the second is as it was up to there: the page
    /// is stored, with any message that came into its places since, and
    /// the gap-fill goes on at the page after it. Else the second changed,
    /// and going on would skip messages: the gap-fill reads it from its
    /// first page (spec M3-06c, R1). Returns the offset to go on at.
    async fn resume(
        &self,
        session: &SessionKey,
        facts: &Facts,
        stall: &Stall,
        tally: &mut Tally,
    ) -> Result<u32, SyncError> {
        let offset = stall.page.offset;
        let page = self
            .remote
            .all_messages(session, stall.second, ALL_PAGE, offset)
            .await?;
        let same = stall
            .page
            .rows
            .checked_sub(1)
            .and_then(|place| page.get(place))
            .is_some_and(|message| message.id == stall.page.last);
        if !same {
            tracing::debug!(server = %session.server, session = %session.name, "the second a gap-fill stalled on changed: it is read from its first page");
            return Ok(0);
        }
        let next = offset.saturating_add(ALL_PAGE);
        tracing::debug!(server = %session.server, session = %session.name, offset = next, "a gap-fill goes on where the last one stalled");
        let mut cursor = stall.second;
        self.take_page(session, facts, offset, page, &mut cursor, tally)
            .await?;
        Ok(next)
    }

    /// One call of [`Shared::fill_every_chat`]: at most [`PAGES_PER_CALL`]
    /// pages of every chat from `from`, oldest first, from the page at
    /// `start`, each stored as it comes (spec M3-06b, R1). The gap cursor
    /// moves to each stored page's newest message. Returns that cursor when
    /// it stopped at the cap, for the next call to ask from; it is still
    /// `from` when every page was of that second (spec M3-06c, R1). `tally`
    /// counts the messages that came, and keeps the last page that had any.
    /// Only a call with `first` set falls back to chat by chat on a 404 or
    /// 501 to its first page, from offset 0: one before the `all` chat
    /// answered any request of the gap-fill.
    pub(super) async fn fill_all(
        &self,
        session: &SessionKey,
        facts: &Facts,
        from: i64,
        start: u32,
        tally: &mut Tally,
        first: bool,
    ) -> Result<Paged<i64>, SyncError> {
        let mut cursor = from;
        for offset in (0..PAGES_PER_CALL).map(|page| start.saturating_add(page * ALL_PAGE)) {
            let page = match self
                .remote
                .all_messages(session, from, ALL_PAGE, offset)
                .await
            {
                Ok(page) => page,
                // Not on a later call: the route served its pages (R1).
                Err(RemoteError::Api(ApiError::NotFound { .. } | ApiError::Unsupported { .. }))
                    if first && offset == 0 =>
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
            let had_messages = self
                .take_page(session, facts, offset, page, &mut cursor, tally)
                .await?;
            if !had_messages {
                return Ok(Paged::Done);
            }
        }
        Ok(Paged::More(cursor))
    }

    /// Stores a page of every chat read at `offset`, each in a batch of its
    /// own, and moves the gap cursor, `cursor`, to its newest message.
    /// `tally` counts it. Returns whether it had messages: an empty one
    /// stores nothing.
    async fn take_page(
        &self,
        session: &SessionKey,
        facts: &Facts,
        offset: u32,
        page: Vec<WaMessage>,
        cursor: &mut i64,
        tally: &mut Tally,
    ) -> Result<bool, SyncError> {
        let Some(reached) = page.iter().map(|message| message.timestamp).max() else {
            return Ok(false);
        };
        tally.done += page.len();
        tally.last = page.last().map(|message| LastPage {
            offset,
            rows: page.len(),
            last: message.id.clone(),
        });
        self.ingest
            .page(session.clone(), facts.engine, Origin::GapFill, page)
            .await?;
        *cursor = (*cursor).max(reached);
        let (key, stored) = (session.clone(), *cursor);
        self.changes
            .write(move |conn| {
                sync_state::set_gap_fill_cursor(conn, &key, Some(stored))?;
                Ok(((), Vec::new()))
            })
            .await?;
        self.progress(session, tally.done, 0).await;
        Ok(true)
    }

    /// The most calls one gap-fill makes from one second: [`CROWDED_CALLS`],
    /// but what a test set, so that a stall takes few messages.
    fn crowded_calls(&self) -> u32 {
        #[cfg(test)]
        return self
            .crowded_calls
            .load(std::sync::atomic::Ordering::Relaxed);
        #[cfg(not(test))]
        CROWDED_CALLS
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
    /// page is stored, and so is when the chat list was paged. Each chat
    /// that is behind fills in calls of [`Shared::newest_since`], each
    /// from where the last one stopped.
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
            let mut offset = 0;
            while let Paged::More(next) = self
                .newest_since(session, facts.engine, chat, *since, offset)
                .await?
            {
                offset = next;
            }
            self.progress(session, done + 1, total).await;
        }
        Ok(())
    }

    /// One call for the messages of the chat sent at or after `since`,
    /// newest first: at most [`PAGES_PER_CALL`] pages from `offset`, until
    /// one is shorter (spec M3-06b, R1). Each page is stored as it comes,
    /// in a batch of its own: a gap-fill that stops after it leaves its gap
    /// open, and the next one fills the chat from the cursor again. Returns
    /// the offset of the next page when it stopped at the cap.
    pub(super) async fn newest_since(
        &self,
        session: &SessionKey,
        engine: Engine,
        chat: &ChatId,
        since: i64,
        offset: u32,
    ) -> Result<Paged<u32>, SyncError> {
        let mut offset = offset;
        for _ in 0..PAGES_PER_CALL {
            let query = MessagesQuery {
                offset: (offset > 0).then_some(offset),
                sort_order: Some(SortOrder::Desc),
                timestamp_gte: Some(since),
                ..MessagesQuery::new(PAGE)
            };
            let page = self.remote.chat_messages(session, chat, query).await?;
            let count = page.len();
            if count > 0 {
                self.ingest
                    .page(session.clone(), engine, Origin::GapFill, page)
                    .await?;
            }
            offset += PAGE;
            if count < PAGE as usize {
                return Ok(Paged::Done);
            }
        }
        Ok(Paged::More(offset))
    }
}
