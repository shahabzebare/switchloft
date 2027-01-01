//! A group's details and members, for its drawer (spec M3-22; Plan §4.3,
//! §4.5, §5.3; research contacts §3.4 to §3.7, §4.6).
//!
//! **Cache first** (R2). [`Groups::info`] answers at once from the store.
//! When the group was never fetched, or more than [`GROUP_TTL`] ago, it
//! starts a refresh in the background, one per group at a time: a second
//! open while one runs starts nothing, and neither does one within
//! [`FAILURE_WAIT`] of a refresh that failed ([`GROUP_TTL`] after
//! [`GroupsUnavailable::NotSupported`]). A refresh asks
//! `GET /api/{s}/groups/{id}`, read by the engine's [`adapter`], then
//! `GET /api/{s}/groups/{id}/participants/v2`, and stores both in one
//! write, with the pairs of ids its members carry (R3). Nothing here calls
//! `POST /groups/refresh` or `GET /invite-code`.
//!
//! **Telling the UI.** When a refresh ends, well or not, the UI hears
//! [`UiEvent::ChatsUpsert`] of the group's chat, so an open drawer reads it
//! again: its data, or why there is none (R9). Events keep the cache
//! current in between (`sync::ingest`, R4).
//!
//! **When it fails** (R9), the cache stays as it was, and the reason is kept
//! in memory, with when, until a refresh of the group succeeds. The wait
//! after it keeps a lasting failure from looping: the UI reads again when a
//! refresh ends. A view without cached data says why
//! ([`GroupInfoView::unavailable`]). A 501 or a 404, an answer that says
//! nothing, as GOWS gives with its group storage off, and one in a shape
//! this build doesn't know are [`GroupsUnavailable::NotSupported`]; the
//! members of the last still come from `participants/v2`. No capability
//! covers reading a group, so none is asked first.
//!
//! **Whole answers.** A refresh replaces the stored details: what the group
//! no longer has goes. When its members list the account as a member, that
//! ends a stored leave; when they list it only as `left`, that records one,
//! unless one is stored (R8). When they don't list it, nothing changes.
//!
//! **Members** (R6) are read whole and sorted, filtered and paged here: a
//! group has at most about 1,024 of them. The core sends each one's name
//! parts; the UI puts the display name together, as it needs its
//! translations.
//!
//! **Privacy:** members' ids are phone numbers, and a group's subject and
//! description are user content. Nothing here logs them.

mod adapter;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use switchloft_store::repo::groups::{
    self as stored, InfoWrite, Participant, ROLE_ADMIN, ROLE_LEFT, ROLE_PARTICIPANT,
    ROLE_SUPERADMIN, StoredParticipant,
};
use switchloft_store::repo::{aliases, chats, contacts, servers, sessions};
use switchloft_store::{ReadConn, StoreError, WriteConn};
use tokio::task::JoinSet;
use tracing::Instrument;
use waha_api::ApiError;
use waha_types::{ChatId, Engine, GroupParticipant, GroupRole as WireRole, SessionKey};

use crate::events::{Changes, ChatRef, UiEvent};
use crate::media::MediaLookup;
use crate::normalize::{self, AliasSource, lid_pair, without_device};
use crate::servers::WeakServers;
use crate::sleep::{Clock, unix_ms};

/// A group's subject, description, owner, invite link and settings, as
/// [`GroupInfoView::fields`] has them.
pub use switchloft_store::repo::groups::GroupFields;
/// A group's settings, by `GroupInfo`'s names.
pub use switchloft_store::repo::groups::GroupSettings;

/// How long a group's fetched details stay as they are before the drawer
/// fetches them again (R2). The spec proposes it.
pub const GROUP_TTL: Duration = Duration::from_secs(60 * 60);

/// How long a group waits after a refresh that failed, as the server or
/// the network did, before it is asked again (review H1). After a
/// [`GroupsUnavailable::NotSupported`] it waits [`GROUP_TTL`]. Without a
/// wait, a lasting failure would loop: the UI reads the details again when
/// a refresh ends, also a failed one.
pub const FAILURE_WAIT: Duration = Duration::from_secs(60);

/// The most members one [`Groups::participants`] page has.
pub const MAX_PARTICIPANTS_PAGE: u32 = 500;

/// Why a group's details couldn't be fetched (R9).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum GroupsUnavailable {
    /// The server or its engine doesn't have them: a 501 or a 404, an
    /// answer that says nothing, as GOWS gives with its group storage off,
    /// or one in a shape this build doesn't know. Also a refresh whose
    /// session was deleted while it ran.
    NotSupported,
    /// The server isn't connected, or didn't answer.
    Network,
    /// The server failed, with this status when there was one.
    Server {
        /// The HTTP status.
        status: Option<u16>,
    },
}

/// Why [`Groups::info`] or [`Groups::participants`] answered nothing.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GroupsError {
    /// The chat isn't a group.
    #[error("this chat isn't a group")]
    NotAGroup,
    /// The database failed.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// What a group's drawer shows (R5, R8, R9), from the store.
///
/// **Privacy:** user content. Never log it at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GroupInfoView {
    /// Its subject, description, owner, invite link and settings, as
    /// stored. Everything is `None` before anything was.
    pub fields: GroupFields,
    /// How many members are stored.
    pub member_count: u32,
    /// Whether the account is a member: no leave of its own is stored (R8).
    pub is_member: bool,
    /// Whether the account is one of its admins, as the stored members say.
    pub me_is_admin: bool,
    /// Whether a refresh runs now.
    pub loading: bool,
    /// Why there is no data: nothing is stored, and the last refresh failed
    /// (R9).
    pub unavailable: Option<GroupsUnavailable>,
}

/// A member's role, as the drawer badges it (R6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[non_exhaustive]
pub enum MemberRole {
    /// The group's creator.
    SuperAdmin,
    /// An admin.
    Admin,
    /// Anyone else, also a role this build doesn't know.
    Participant,
}

/// One member, as the drawer lists them (R6, R7).
///
/// **Privacy:** names and phone numbers. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberView {
    /// Their id as WAHA sent it, `@lid` or `@c.us`.
    pub id: String,
    /// Their phone id (`@c.us`): the stored one, or the id itself when it
    /// is one.
    pub pn: Option<String>,
    /// The name the account saved them under, or their direct chat's name.
    pub name: Option<String>,
    /// The name they gave themselves.
    pub pushname: Option<String>,
    /// Their role.
    pub role: MemberRole,
    /// Whether it is the account itself, by `me.id` or `me.lid`.
    pub is_me: bool,
    /// Their direct chat in the same session, when one is stored (R7).
    pub direct_chat: Option<ChatRef>,
    /// Their avatar's file on this computer, when the cache has it.
    pub avatar_path: Option<String>,
}

/// One page of a group's members (R6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MemberPage {
    /// The members, admins first, then by name.
    pub items: Vec<MemberView>,
    /// Where the next page starts: `None` after the last.
    pub next: Option<u32>,
    /// How many members are stored.
    pub total: u32,
    /// How many of them the query matches.
    pub total_matching: u32,
}

/// The group service. See the module docs. Dropping it stops its
/// refreshes; each one's ending still marks it done, and tells the UI in a
/// task of its own, which a runtime that shuts down drops.
pub(crate) struct Groups {
    inner: Arc<Inner>,
    /// The refreshes it started: they stop with it.
    tasks: Mutex<JoinSet<()>>,
    /// The runtime they run on.
    runtime: tokio::runtime::Handle,
}

struct Inner {
    changes: Changes,
    servers: WeakServers,
    media: MediaLookup,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Each refresh that ended, for the tests.
    #[cfg(test)]
    refreshed: tokio::sync::broadcast::Sender<(ChatRef, Result<(), GroupsUnavailable>)>,
    /// Makes the next refresh panic, for the tests.
    #[cfg(test)]
    panic_next: std::sync::atomic::AtomicBool,
}

#[derive(Default)]
struct State {
    /// The groups whose refresh runs now.
    refreshing: HashSet<ChatRef>,
    /// Why the last refresh of each group failed, and when, in Unix
    /// seconds, until one succeeds.
    failed: HashMap<ChatRef, (GroupsUnavailable, i64)>,
}

/// A poisoned lock is recovered: every change is a few set writes.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Groups {
    /// The service: it writes and tells through `changes`, asks the servers
    /// of `servers`, finds avatar files through `media`, and reads the time
    /// from `clock`. Its refreshes run on the runtime it is made on.
    pub(crate) fn new(
        changes: Changes,
        servers: WeakServers,
        media: MediaLookup,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                changes,
                servers,
                media,
                clock,
                state: Mutex::default(),
                #[cfg(test)]
                refreshed: tokio::sync::broadcast::channel(64).0,
                #[cfg(test)]
                panic_next: std::sync::atomic::AtomicBool::new(false),
            }),
            tasks: Mutex::default(),
            runtime: tokio::runtime::Handle::current(),
        }
    }

    /// The group's details as stored, at once (R2), and a refresh in the
    /// background when they were never fetched or are older than
    /// [`GROUP_TTL`], unless one runs, or the last one failed less than
    /// [`FAILURE_WAIT`] ago ([`GROUP_TTL`] after
    /// [`GroupsUnavailable::NotSupported`]). A row whose settings don't
    /// decode reads as nothing cached but its leave, and is refreshed: no
    /// error.
    ///
    /// # Errors
    ///
    /// [`GroupsError::NotAGroup`] for a chat that isn't a group, or
    /// [`GroupsError::Store`].
    pub(crate) async fn info(&self, chat: ChatRef) -> Result<GroupInfoView, GroupsError> {
        if !matches!(chat.chat_id, ChatId::Group(_)) {
            return Err(GroupsError::NotAGroup);
        }
        let (session, id) = (chat.session.clone(), chat.chat_id.clone());
        let read = self.inner.changes.store.read(move |conn| {
            // Settings that don't decode read as nothing cached: the refresh
            // starts, and its whole answer replaces them (fix round 3, L1).
            let group = match stored::get(conn, &session, &id) {
                Err(StoreError::Corrupt { table, column }) => {
                    tracing::debug!(table, column, "a group's row doesn't decode: refreshing it");
                    // Nothing cached, but a stored leave still counts (R8;
                    // review of fix round 3, M-1).
                    let left_at = stored::left_at(conn, &session, &id)?;
                    Some(stored::StoredGroup {
                        left_at,
                        ..stored::StoredGroup::default()
                    })
                }
                read => read?,
            };
            let members = stored::participants(conn, &session, &id)?;
            let me = Me::of(conn, &session)?;
            let left = group.as_ref().is_some_and(|group| group.left_at.is_some());
            let mut me_is_admin = false;
            // Once it left, the account is no admin (review L2).
            if !left {
                for member in &members {
                    let admin =
                        matches!(role_of(member), MemberRole::SuperAdmin | MemberRole::Admin);
                    if admin && me.is(conn, &session, &member.id, member.pn.as_deref())? {
                        me_is_admin = true;
                    }
                }
            }
            Ok((
                group,
                u32::try_from(members.len()).unwrap_or(u32::MAX),
                me_is_admin,
            ))
        });
        let (group, member_count, me_is_admin) = read.await?;
        let now = self.inner.now();
        let stale = group
            .as_ref()
            .is_none_or(|group| !is_fresh(group.fetched_at, now));
        let (loading, failed) = {
            let mut state = lock(&self.inner.state);
            let failed = state.failed.get(&chat).copied();
            let waits = failed.is_some_and(|(reason, at)| waits_after(reason, at, now));
            if stale && !waits && state.refreshing.insert(chat.clone()) {
                self.start_refresh(chat.clone());
            }
            (
                state.refreshing.contains(&chat),
                failed.map(|(reason, _)| reason),
            )
        };
        // A row that only events made, such as the account's leave, holds
        // no details (review L6).
        let cached = group.as_ref().is_some_and(|group| {
            group.fetched_at.is_some() || group.fields != GroupFields::default()
        });
        let group = group.unwrap_or_default();
        Ok(GroupInfoView {
            fields: group.fields,
            member_count,
            is_member: group.left_at.is_none(),
            me_is_admin,
            loading,
            unavailable: failed.filter(|_| !cached),
        })
    }

    /// One page of the group's stored members (R6, R7): those `query`
    /// matches, from the `cursor`-th on, at most `limit` of them (1 to
    /// [`MAX_PARTICIPANTS_PAGE`]). They sort superadmin first, then admins,
    /// then the rest; within each, by name (see [`sort_key`]), then by id.
    /// `query` matches a member's name or pushname in any case, or, when it
    /// looks like a number, the digits of their phone number or id; an empty
    /// one matches everyone.
    ///
    /// # Errors
    ///
    /// [`GroupsError::NotAGroup`] for a chat that isn't a group, or
    /// [`GroupsError::Store`].
    pub(crate) async fn participants(
        &self,
        chat: ChatRef,
        query: String,
        cursor: Option<u32>,
        limit: u32,
    ) -> Result<MemberPage, GroupsError> {
        if !matches!(chat.chat_id, ChatId::Group(_)) {
            return Err(GroupsError::NotAGroup);
        }
        let media = self.inner.media.clone();
        let filter = Filter::new(&query);
        let start = usize::try_from(cursor.unwrap_or(0)).unwrap_or(usize::MAX);
        let limit = limit.clamp(1, MAX_PARTICIPANTS_PAGE);
        let take = usize::try_from(limit).unwrap_or(usize::MAX);
        let read = self.inner.changes.store.read(move |conn| {
            let members = stored::participants(conn, &chat.session, &chat.chat_id)?;
            let total = members.len();
            let me = Me::of(conn, &chat.session)?;
            let mut rows = Vec::with_capacity(total);
            for member in members {
                let row = member_row(conn, &chat.session, &me, member)?;
                if filter.matches(&row.view) {
                    rows.push(row);
                }
            }
            // Each member's key once (fix round 2, L7).
            rows.sort_by_cached_key(|row| sort_key(&row.view));
            let matching = rows.len();
            // The files only of the page's members: each takes a look at the
            // disk.
            let mut items = Vec::with_capacity(take.min(matching));
            for MemberRow { mut view, avatar } in rows.into_iter().skip(start).take(take) {
                view.avatar_path = media.cached_file(conn, avatar.as_deref())?;
                items.push(view);
            }
            Ok((items, total, matching))
        });
        let (items, total, matching) = read.await?;
        let total = u32::try_from(total).unwrap_or(u32::MAX);
        let total_matching = u32::try_from(matching).unwrap_or(u32::MAX);
        let end = cursor.unwrap_or(0).saturating_add(limit);
        let next = (end < total_matching).then_some(end);
        Ok(MemberPage {
            items,
            next,
            total,
            total_matching,
        })
    }

    /// Starts the group's refresh in the background. The caller has marked
    /// it as refreshing.
    fn start_refresh(&self, chat: ChatRef) {
        let mut tasks = lock(&self.tasks);
        while let Some(joined) = tasks.try_join_next() {
            // Its message could say anything: only that it did.
            if joined.is_err_and(|error| error.is_panic()) {
                tracing::warn!("a group's refresh panicked");
            }
        }
        let span = tracing::debug_span!(
            "group",
            server = %chat.session.server,
            session = %chat.session.name
        );
        let inner = Arc::clone(&self.inner);
        tasks.spawn_on(inner.refresh(chat).instrument(span), &self.runtime);
    }

    /// Makes the next refresh panic.
    #[cfg(test)]
    pub(crate) fn panic_next_refresh(&self) {
        self.inner
            .panic_next
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    /// How each refresh ends, from now on.
    #[cfg(test)]
    pub(crate) fn refreshed(
        &self,
    ) -> tokio::sync::broadcast::Receiver<(ChatRef, Result<(), GroupsUnavailable>)> {
        self.inner.refreshed.subscribe()
    }
}

impl Inner {
    /// The time now, in Unix seconds.
    fn now(&self) -> i64 {
        unix_ms(self.clock.now()) / 1000
    }

    /// One refresh (R2, R3): fetches and stores. [`Ending`] then marks it
    /// done and tells the UI, with the reason kept when it failed (R9):
    /// also when it panicked or stopped (fix round 2, L2).
    async fn refresh(self: Arc<Self>, chat: ChatRef) {
        let mut ending = Ending {
            inner: Arc::clone(&self),
            chat: chat.clone(),
            result: Err(GroupsUnavailable::Server { status: None }),
        };
        ending.result = self.fetch_and_store(&chat).await;
    }

    /// Tells the UI of the group's chat, so a drawer reads it again.
    async fn tell_ended(self: Arc<Self>, chat: ChatRef) {
        let (session, id) = (chat.session.clone(), chat.chat_id.clone());
        let row = self
            .changes
            .store
            .read(move |conn| chats::get(conn, &session, &id))
            .await;
        match row {
            Ok(Some(row)) => self
                .changes
                .tell_after(vec![UiEvent::ChatsUpsert { chats: vec![row] }]),
            Ok(None) => {}
            Err(error) => tracing::debug!(%error, "a group's chat wasn't read"),
        }
    }

    /// Asks the server for the group and its members, and stores both, with
    /// the pairs of ids the members carry (R3). An answer in a shape this
    /// build doesn't know stores none of its details, and the refresh fails
    /// as [`GroupsUnavailable::NotSupported`]; its members are still asked
    /// for and stored (fix round 2, M1).
    async fn fetch_and_store(&self, chat: &ChatRef) -> Result<(), GroupsUnavailable> {
        #[cfg(test)]
        if self
            .panic_next
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            panic!("a test asked this refresh to panic");
        }
        let server = chat.session.server;
        let client = match self.servers.upgrade() {
            Some(servers) => servers.client(server).await,
            None => None,
        };
        let client = client.ok_or(GroupsUnavailable::Network)?;
        let read = self
            .changes
            .store
            .read(move |conn| Ok(servers::get(conn, server)?.map(|row| row.engine)));
        let engine = read
            .await
            .map_err(|error| stored_failed(&error))?
            .unwrap_or(Engine::Unknown);
        let (name, id) = (&chat.session.name, &chat.chat_id);
        let raw = client.group(name, id).await.map_err(|e| unavailable(&e))?;
        let fields = match adapter::read(engine, &raw) {
            adapter::Answer::Empty => return Err(GroupsUnavailable::NotSupported),
            adapter::Answer::Unrecognised(keys) => {
                tracing::debug!(
                    ?keys,
                    "a group's answer is in a shape this build doesn't know"
                );
                None
            }
            adapter::Answer::Group(fields) => Some(fields),
        };
        let members = match client.group_participants(name, id).await {
            Ok(members) => members,
            // The details' own failure says more.
            Err(_) if fields.is_none() => return Err(GroupsUnavailable::NotSupported),
            Err(error) => return Err(unavailable(&error)),
        };
        let now = self.now();
        let (session, id) = (chat.session.clone(), chat.chat_id.clone());
        let known = fields.is_some();
        let write = self.changes.write(move |conn| {
            // A session deleted meanwhile keeps nothing (spec M2-03b).
            if sessions::is_deleted(conn, &session)? {
                return Ok((false, Vec::new()));
            }
            // The whole group: what it no longer has goes (fix round 2, M2).
            if let Some(fields) = &fields {
                stored::upsert_info(conn, &session, &id, fields, InfoWrite::Replace, Some(now))?;
            }
            // An empty list says nothing about the members: GOWS with its
            // group storage off gives one (R9). The stored ones stay.
            if !members.is_empty() {
                let stored_members: Vec<_> = members.iter().map(participant).collect();
                stored::replace_participants(conn, &session, &id, &stored_members)?;
                // Listed as a member, the account is one again, as after it
                // was added back while the app was closed (fix round 2, M3);
                // listed only as `left`, it isn't, since now unless a leave
                // is stored (fix round 3, M1). Not listed says nothing: the
                // list can be partial.
                match own_in(conn, &session, &members)? {
                    Own::Member => stored::set_left(conn, &session, &id, None)?,
                    Own::Left => stored::mark_left(conn, &session, &id, now)?,
                    Own::Absent => {}
                }
            }
            let pairs = pairs(&members);
            let events = normalize::learn_in(conn, &session, &pairs, AliasSource::Participants)?;
            Ok((true, events))
        });
        let stored = write.await.map_err(|error| stored_failed(&error))?;
        if stored && known {
            Ok(())
        } else {
            // A deleted session's (fix round 2, L3), or a shape this build
            // doesn't know.
            Err(GroupsUnavailable::NotSupported)
        }
    }
}

/// Ends a refresh as it is dropped, however it ended: the group isn't
/// refreshing any more, the failure is kept, and the UI hears of it (fix
/// round 2, L2). A refresh that panicked or stopped ends as `result` was
/// set before it: a failure.
struct Ending {
    inner: Arc<Inner>,
    chat: ChatRef,
    result: Result<(), GroupsUnavailable>,
}

impl Drop for Ending {
    fn drop(&mut self) {
        if let Err(reason) = &self.result {
            tracing::debug!(?reason, "a group's details weren't fetched");
        }
        let now = self.inner.now();
        {
            let mut state = lock(&self.inner.state);
            state.refreshing.remove(&self.chat);
            match self.result {
                Ok(()) => state.failed.remove(&self.chat),
                Err(reason) => state.failed.insert(self.chat.clone(), (reason, now)),
            };
        }
        // After the state: a drawer that reads again sees the refresh end.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let inner = Arc::clone(&self.inner);
            runtime.spawn(inner.tell_ended(self.chat.clone()).in_current_span());
        }
        #[cfg(test)]
        let _ = self.inner.refreshed.send((self.chat.clone(), self.result));
    }
}

/// A member as the store keeps them, from `participants/v2` or an event.
pub(crate) fn participant(member: &GroupParticipant) -> Participant {
    let role = member.role.as_ref().map(|role| {
        match role {
            WireRole::Left => ROLE_LEFT,
            WireRole::Participant => ROLE_PARTICIPANT,
            WireRole::Admin => ROLE_ADMIN,
            WireRole::Superadmin => ROLE_SUPERADMIN,
            WireRole::Unknown(role) => role.as_str(),
        }
        .to_owned()
    });
    Participant {
        id: member.id.clone(),
        pn: member.pn.clone(),
        role,
    }
}

/// Where a list of members has the session's own account (R8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Own {
    /// Not in the list.
    Absent,
    /// In it as a member, with any role but `left`.
    Member,
    /// In it only as `left`.
    Left,
}

/// Where `members` has the session's own account, by `me.id` or `me.lid`,
/// as sent or as the store files them: as a member when any of its entries
/// is one, else as `left` when one of them comes so.
///
/// # Errors
///
/// Any [`StoreError`].
pub(crate) fn own_in(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    members: &[GroupParticipant],
) -> Result<Own, StoreError> {
    let me = Me::of(conn, session)?;
    let mut own = Own::Absent;
    for member in members {
        if me.is(conn, session, &member.id, member.pn.as_deref())? {
            if !has_left(member) {
                return Ok(Own::Member);
            }
            own = Own::Left;
        }
    }
    Ok(own)
}

/// Whether a member comes as `left`: no longer one (R3).
pub(crate) fn has_left(member: &GroupParticipant) -> bool {
    matches!(member.role, Some(WireRole::Left))
}

/// The pairs `(@lid, phone id)` that members carry, as `id` and `pn` (R3).
pub(crate) fn pairs(members: &[GroupParticipant]) -> Vec<(ChatId, ChatId)> {
    members
        .iter()
        .filter_map(|member| lid_pair(&member.id, member.pn.as_deref()?))
        .collect()
}

/// What a refresh whose store read or write failed says: the store's own
/// error goes to the log (review L10).
fn stored_failed(error: &StoreError) -> GroupsUnavailable {
    tracing::debug!(%error, "a group's refresh failed in the store");
    GroupsUnavailable::Server { status: None }
}

/// Whether a group whose refresh failed for `reason` at `at` still waits at
/// `now`, all in Unix seconds (review H1).
fn waits_after(reason: GroupsUnavailable, at: i64, now: i64) -> bool {
    let wait = match reason {
        GroupsUnavailable::NotSupported => GROUP_TTL,
        GroupsUnavailable::Network | GroupsUnavailable::Server { .. } => FAILURE_WAIT,
    };
    let wait = i64::try_from(wait.as_secs()).unwrap_or(i64::MAX);
    (0..wait).contains(&now.saturating_sub(at))
}

/// Drops the session's own account from the group's stored members, every
/// row of it: after its own leave (fix round 2, L4).
///
/// # Errors
///
/// Any [`StoreError`].
pub(crate) fn drop_own_members(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<(), StoreError> {
    let me = Me::of(conn, session)?;
    let mut own = Vec::new();
    for member in stored::participants(conn, session, id)? {
        if me.is(conn, session, &member.id, member.pn.as_deref())? {
            own.push(Participant {
                id: member.id,
                pn: member.pn,
                role: None,
            });
        }
    }
    if own.is_empty() {
        return Ok(());
    }
    stored::apply_participants(conn, session, id, stored::ParticipantChange::Leave, &own)
}

/// Why a request for the group failed (R9).
fn unavailable(error: &ApiError) -> GroupsUnavailable {
    match error {
        ApiError::NotFound { .. } | ApiError::Unsupported { .. } => GroupsUnavailable::NotSupported,
        ApiError::Network { .. } => GroupsUnavailable::Network,
        error => GroupsUnavailable::Server {
            status: error.status(),
        },
    }
}

/// Whether details fetched at `fetched_at` are younger than [`GROUP_TTL`] at
/// `now`, both in Unix seconds. A fetch time ahead of `now`, as after the
/// clock went back, isn't fresh.
fn is_fresh(fetched_at: Option<i64>, now: i64) -> bool {
    let ttl = i64::try_from(GROUP_TTL.as_secs()).unwrap_or(i64::MAX);
    fetched_at.is_some_and(|at| (0..ttl).contains(&now.saturating_sub(at)))
}

/// A stored member's role as the drawer badges it.
fn role_of(member: &StoredParticipant) -> MemberRole {
    match member.role.as_deref() {
        Some(ROLE_SUPERADMIN) => MemberRole::SuperAdmin,
        Some(ROLE_ADMIN) => MemberRole::Admin,
        _ => MemberRole::Participant,
    }
}

/// The account's ids in a session, as sent and as the store files them.
struct Me(Vec<ChatId>);

impl Me {
    fn of(conn: &ReadConn<'_>, session: &SessionKey) -> Result<Self, StoreError> {
        let mut ids = Vec::new();
        if let Some(row) = sessions::get(conn, session)? {
            for id in [row.me_id, row.me_lid].into_iter().flatten() {
                if let Some(id) = without_device(&id) {
                    ids.push(aliases::canonical(conn, session, &id)?);
                    ids.push(id);
                }
            }
        }
        Ok(Self(ids))
    }

    /// Whether the member with this id and phone id is the account: either
    /// id, or the id the store files them under, is one of its own.
    fn is(
        &self,
        conn: &ReadConn<'_>,
        session: &SessionKey,
        id: &str,
        pn: Option<&str>,
    ) -> Result<bool, StoreError> {
        for text in [Some(id), pn].into_iter().flatten() {
            let Some(parsed) = ChatId::parse(text).ok().and_then(|id| without_device(&id)) else {
                continue;
            };
            if self.0.contains(&parsed)
                || self
                    .0
                    .contains(&aliases::canonical(conn, session, &parsed)?)
            {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// A member as the drawer lists them, but for their avatar's file, and the
/// hash of that file.
struct MemberRow {
    view: MemberView,
    avatar: Option<String>,
}

/// A stored member as the drawer lists them (R6, R7), with the hash of
/// their avatar, whose file only the page's members look up (fix round 2,
/// L7). Their direct chat comes with the read their name needs anyway.
fn member_row(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    me: &Me,
    member: StoredParticipant,
) -> Result<MemberRow, StoreError> {
    let role = role_of(&member);
    let is_me = me.is(conn, session, &member.id, member.pn.as_deref())?;
    let parsed = ChatId::parse(&member.id)
        .ok()
        .and_then(|id| without_device(&id));
    let pn = member.pn.clone().or_else(|| {
        parsed
            .as_ref()
            .filter(|id| matches!(id, ChatId::Contact(_)))
            .map(ToString::to_string)
    });
    // Filed under their phone id when it is known: by the alias table, else
    // by the `pn` they came with (fix round 2, L14).
    let phone = pn.as_deref().and_then(|pn| ChatId::parse(pn).ok());
    let filed = match (&parsed, phone) {
        (Some(id), phone) => {
            let canonical = aliases::canonical(conn, session, id)?;
            match phone {
                Some(phone) if canonical == *id && matches!(id, ChatId::Lid(_)) => Some(phone),
                _ => Some(canonical),
            }
        }
        (None, phone) => phone,
    };
    // The phone id the store knows for them, as `ContactAvatars` names them
    // (review M2).
    let pn = pn.or_else(|| {
        filed
            .as_ref()
            .filter(|id| matches!(id, ChatId::Contact(_)))
            .map(ToString::to_string)
    });
    let (mut name, mut pushname, mut avatar, mut direct_chat) = (None, None, None, None);
    if let Some(filed) = &filed {
        if let Some(contact) = contacts::get(conn, session, filed)? {
            name = contact.name;
            pushname = contact.pushname;
            avatar = contact.avatar_media;
        }
        if let Some(row) = chats::get(conn, session, filed)? {
            name = name.or(row.chat.name);
            // A person with a chat row keeps their avatar there.
            avatar = row.chat.avatar_media.or(avatar);
            direct_chat = Some(ChatRef {
                session: session.clone(),
                chat_id: filed.clone(),
            });
        }
    }
    if is_me && pushname.is_none() {
        pushname = sessions::get(conn, session)?.and_then(|row| row.me_pushname);
    }
    let blank = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
    let view = MemberView {
        id: member.id,
        pn,
        name: blank(name),
        pushname: blank(pushname),
        role,
        is_me,
        direct_chat,
        avatar_path: None,
    };
    Ok(MemberRow { view, avatar })
}

/// Where a member sorts (R6): by role, the creator first, then admins;
/// within a role by the name the drawer shows, a saved name first, then a
/// pushname, then a phone number, then a LID, each in any case; then by id.
fn sort_key(member: &MemberView) -> (MemberRole, u8, String, String) {
    let (tier, name) = if let Some(name) = &member.name {
        (0, name.to_lowercase())
    } else if let Some(pushname) = &member.pushname {
        (1, pushname.to_lowercase())
    } else if let Some(pn) = &member.pn {
        (2, digits(pn))
    } else {
        (3, digits(&member.id))
    };
    (member.role, tier, name, member.id.clone())
}

/// The digits of an id's user part: a phone number, or a LID's number.
fn digits(id: &str) -> String {
    let user = id.split('@').next().unwrap_or(id);
    user.chars().filter(char::is_ascii_digit).collect()
}

/// What a search matches (R6).
struct Filter {
    /// The query in lower case, trimmed. Empty matches everyone.
    text: String,
    /// Its digits, when it looks like a number: it matches a phone number
    /// or id with them.
    digits: String,
}

impl Filter {
    fn new(query: &str) -> Self {
        let text = query.trim().to_lowercase();
        // Only a query that looks like a number matches by number: "bob 1"
        // is a name (review L3).
        let number_like = text
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | ' ' | '-' | '(' | ')' | '.'));
        let digits = if number_like {
            text.chars().filter(char::is_ascii_digit).collect()
        } else {
            String::new()
        };
        Self { text, digits }
    }

    fn matches(&self, member: &MemberView) -> bool {
        if self.text.is_empty() {
            return true;
        }
        let named = [&member.name, &member.pushname]
            .into_iter()
            .flatten()
            .any(|name| name.to_lowercase().contains(&self.text));
        let numbered = !self.digits.is_empty()
            && [member.pn.as_deref(), Some(member.id.as_str())]
                .into_iter()
                .flatten()
                .any(|id| digits(id).contains(&self.digits));
        named || numbered
    }
}
