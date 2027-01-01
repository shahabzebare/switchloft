//! Avatars (spec M3-17; Plan §4.9 `avatars`; research contacts §7 items 2
//! and 3, §8.1; receiving-chats §5.1, §7.1): profile pictures of chats,
//! groups and contacts, fetched only for what the UI shows, kept as files in
//! the media cache (#75).
//!
//! **What is fetched** (R1 to R3). [`Avatars::ensure`] takes the chats a
//! list shows now. A chat whose avatar was fetched less than [`AVATAR_TTL`]
//! ago is skipped, also when that fetch found no picture (R5). Otherwise the
//! picture comes, in this order, from:
//! - the overview's `picture` link, which sync keeps in the chat's
//!   `raw_json` (it falls back when that link fails);
//! - `GET /api/{s}/chats/{id}/picture` for a direct chat,
//!   `GET /api/{s}/groups/{id}/picture` for a group, or, for someone with no
//!   chat row (a contact, a group member),
//!   `GET /api/contacts/profile-picture`. Each with `refresh=false`.
//!
//! **What is stored** (R4, R5). The picture's bytes, in the cache, never its
//! link: the research doesn't say whether WhatsApp's links expire before
//! 24 h. Its hash goes into `avatar_media`, with the time in
//! `avatar_fetched_at`; a null link stores no file with the time. A chat
//! whose avatar file changed is told as [`UiEvent::ChatsUpsert`], whose row
//! has the file's path, and someone without a chat row as
//! [`UiEvent::ContactAvatars`] (spec M3-22, D7).
//!
//! **How many at once** (R6). A fetch holds one of its server's
//! [`DOWNLOADS_PER_SERVER`] turns, which downloads use too, and one of its
//! session's [`AVATARS_PER_SESSION`]. Each call of [`Avatars::ensure`]
//! replaces the chats of the one before: a chat that is still waiting for
//! its session's turn when it is no longer shown is dropped.
//!
//! **Refresh** (R7). Nothing here sends `refresh=true` on its own: only
//! [`Avatars::refresh`], which the user asks for, does, and at most once per
//! chat in [`REFRESH_COOLDOWN`].
//!
//! [`DOWNLOADS_PER_SERVER`]: crate::media::DOWNLOADS_PER_SERVER

#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::Value;
use switchloft_store::StoreError;
use switchloft_store::repo::media as media_repo;
use switchloft_store::repo::{aliases, avatars as stored, chats, sessions};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::task::JoinSet;
use tracing::Instrument;
use waha_api::ApiError;
use waha_types::{ChatId, SessionKey};

use crate::events::{Changes, ChatRef, UiEvent};
use crate::media::{MediaError, Pictures};
use crate::sleep::{Clock, unix_ms};

/// How long a fetched avatar stays as it is, also "no picture" (R3, R5):
/// WAHA's own cache of pictures lasts as long.
pub const AVATAR_TTL: Duration = Duration::from_secs(24 * 60 * 60);

/// How many avatars of one session are fetched at once (R6).
pub const AVATARS_PER_SESSION: usize = 2;

/// How often the user may ask WAHA for a chat's new picture (R7).
pub const REFRESH_COOLDOWN: Duration = Duration::from_secs(10 * 60);

/// How long a chat whose fetch failed waits before it is fetched again; it
/// doubles with each failure in a row, up to [`FAILURE_BACKOFF_MAX`]. WAHA
/// answers `rate-overlimit` to a client that keeps asking (research
/// contacts §8.1).
pub const FAILURE_BACKOFF: Duration = Duration::from_secs(5 * 60);

/// The longest wait after failures in a row.
pub const FAILURE_BACKOFF_MAX: Duration = Duration::from_secs(60 * 60);

/// The most chats one [`Avatars::ensure`] takes: more than any list shows.
pub const MAX_ENSURE: usize = 200;

/// Why an avatar wasn't fetched.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum AvatarError {
    /// [`Avatars::refresh`] ran for this chat less than [`REFRESH_COOLDOWN`]
    /// ago (R7).
    #[error("the picture was refreshed a moment ago")]
    Cooldown {
        /// How long until the next refresh may run.
        retry_after: Duration,
    },
    /// This chat has no avatar: a channel, the status chat, a broadcast
    /// list, or a group the store doesn't have.
    #[error("this chat has no avatar")]
    NoAvatar,
    /// The fetch failed: the server, the network, the cache or the store.
    #[error(transparent)]
    Media(#[from] MediaError),
}

impl From<StoreError> for AvatarError {
    fn from(error: StoreError) -> Self {
        Self::Media(MediaError::Store(error))
    }
}

impl From<ApiError> for AvatarError {
    fn from(error: ApiError) -> Self {
        Self::Media(MediaError::Api(error))
    }
}

/// How one fetch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Fetched less than [`AVATAR_TTL`] ago: nothing was asked.
    Fresh,
    /// No longer shown when its turn came: nothing was asked.
    Dropped,
    /// A picture is stored.
    Picture,
    /// The server has no picture, or privacy hides it.
    NoPicture,
    /// It failed: see the log.
    Failed,
    /// It failed a moment ago, and waits before it is asked again.
    BackedOff,
}

/// Whose picture a chat's avatar is, which says which endpoint has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Whose {
    /// A direct chat with a chat row.
    Chat,
    /// A group with a chat row.
    Group,
    /// Someone without a chat row: a contact, a group member.
    Contact,
}

/// What the store knows of an avatar before it is fetched.
struct Known {
    /// The chat's id as the store files it: an `@lid` that is an alias is
    /// its person's chat (review H2).
    id: ChatId,
    whose: Whose,
    avatar: stored::Avatar,
    /// Whether the cache still has the avatar's file: a row for its hash,
    /// and the file (review N3).
    has_file: bool,
    /// The overview's `picture` link.
    overview: Option<String>,
}

impl Known {
    /// Whether it was fetched less than [`AVATAR_TTL`] before `now`, and
    /// what it found is still here: no picture, or a file the cache has
    /// (review M1). A fetch time ahead of `now`, as after the clock went
    /// back, isn't fresh.
    fn is_fresh(&self, now: i64) -> bool {
        let ttl = i64::try_from(AVATAR_TTL.as_secs()).unwrap_or(i64::MAX);
        let here = self.avatar.media.is_none() || self.has_file;
        here && self
            .avatar
            .fetched_at
            .is_some_and(|at| (0..ttl).contains(&now.saturating_sub(at)))
    }
}

/// The failures in a row of one chat's fetch (review M4).
#[derive(Debug, Clone, Copy)]
struct Failures {
    /// How many.
    count: u32,
    /// When it may be fetched again.
    until: SystemTime,
}

/// The avatar service. See the module docs. Dropping it stops its fetches.
pub(crate) struct Avatars {
    inner: Arc<Inner>,
    /// The fetches it started: they stop with it.
    tasks: Mutex<JoinSet<()>>,
    /// The runtime they run on.
    runtime: tokio::runtime::Handle,
}

struct Inner {
    changes: Changes,
    pictures: Pictures,
    clock: Arc<dyn Clock>,
    state: Mutex<State>,
    /// Each fetch that ended, for the tests.
    #[cfg(test)]
    outcomes: tokio::sync::broadcast::Sender<(ChatRef, Outcome)>,
    /// Each session's fetches now, and the most at once, for the tests.
    #[cfg(test)]
    in_flight: Mutex<HashMap<SessionKey, (usize, usize)>>,
    /// How many fetches wait for a server turn, for the tests.
    #[cfg(test)]
    waiting: tokio::sync::watch::Sender<usize>,
}

#[derive(Default)]
struct State {
    /// The chats of the last [`Avatars::ensure`] call (R6).
    wanted: HashSet<ChatRef>,
    /// The chats whose fetch is waiting or running, each with its fetch's
    /// number.
    busy: HashMap<ChatRef, u64>,
    /// The number of the next fetch.
    next: u64,
    /// Each session's [`AVATARS_PER_SESSION`] turns.
    sessions: HashMap<SessionKey, Arc<Semaphore>>,
    /// When a refresh last asked WAHA for each chat's picture (R7), by the
    /// chat the store files it under.
    refreshed: HashMap<ChatRef, SystemTime>,
    /// The chats whose refresh waits for its turns: another refresh of one
    /// is a cooldown too.
    refreshing: HashSet<ChatRef>,
    /// The chats whose fetches failed in a row (review M4).
    failed: HashMap<ChatRef, Failures>,
}

/// A poisoned lock is recovered: every change is a few map writes.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Avatars {
    /// The service: it writes through `changes`, fetches through `pictures`,
    /// and reads the time from `clock`. Its fetches run on the runtime it is
    /// made on.
    pub(crate) fn new(changes: Changes, pictures: Pictures, clock: Arc<dyn Clock>) -> Self {
        Self {
            inner: Arc::new(Inner {
                changes,
                pictures,
                clock,
                state: Mutex::default(),
                #[cfg(test)]
                outcomes: tokio::sync::broadcast::channel(1024).0,
                #[cfg(test)]
                in_flight: Mutex::default(),
                #[cfg(test)]
                waiting: tokio::sync::watch::channel(0).0,
            }),
            tasks: Mutex::default(),
            runtime: tokio::runtime::Handle::current(),
        }
    }

    /// Fetches the avatars of `chats`, what a list shows now, that aren't
    /// fresh, in the background (R1 to R6); at most [`MAX_ENSURE`] of them.
    /// The chats of an earlier call that are still waiting for a turn, and
    /// aren't in `chats`, are dropped. A chat whose fetch is under way isn't
    /// fetched twice; one whose fetch failed a moment ago waits.
    pub(crate) fn ensure(&self, mut chats: Vec<ChatRef>) {
        chats.truncate(MAX_ENSURE);
        let mut tasks = lock(&self.tasks);
        while tasks.try_join_next().is_some() {}
        let mut state = lock(&self.inner.state);
        state.wanted = chats.iter().cloned().collect();
        for chat in chats {
            if state.busy.contains_key(&chat) {
                continue;
            }
            let number = state.next;
            state.next += 1;
            state.busy.insert(chat.clone(), number);
            let inner = Arc::clone(&self.inner);
            let span = tracing::debug_span!(
                "avatar",
                server = %chat.session.server,
                session = %chat.session.name
            );
            tasks.spawn_on(
                inner.ensure_one(chat, number).instrument(span),
                &self.runtime,
            );
        }
    }

    /// Asks WAHA for the chat's new picture, with `refresh=true`, which
    /// skips WAHA's 24 h cache (R7), and stores it like a fetch.
    ///
    /// # Errors
    ///
    /// [`AvatarError::Cooldown`] when the last refresh of this chat that
    /// asked WAHA was less than [`REFRESH_COOLDOWN`] ago: nothing is asked
    /// then. Otherwise [`AvatarError::NoAvatar`] or the fetch's own error.
    ///
    /// The cooldown starts as the `refresh=true` request is sent, also when
    /// it then fails on the way, as a connection refused: it counts as
    /// asked. A refresh that failed before that, as for a server that isn't
    /// connected, or that was cancelled while it waited for its turns,
    /// starts none (review M2).
    pub(crate) async fn refresh(&self, chat: ChatRef) -> Result<(), AvatarError> {
        let span = tracing::debug_span!(
            "avatar",
            server = %chat.session.server,
            session = %chat.session.name
        );
        async {
            // What can fail before WAHA is asked fails before the cooldown.
            let known = self.inner.known(&chat).await?;
            self.inner.pictures.client(chat.session.server).await?;
            let filed = ChatRef {
                session: chat.session.clone(),
                chat_id: known.id.clone(),
            };
            let now = self.inner.clock.now();
            {
                let mut state = lock(&self.inner.state);
                if state.refreshing.contains(&filed) {
                    return Err(AvatarError::Cooldown {
                        retry_after: REFRESH_COOLDOWN,
                    });
                }
                let since = |at: &SystemTime| {
                    now.duration_since(*at)
                        .ok()
                        .filter(|since| *since < REFRESH_COOLDOWN)
                };
                if let Some(since) = state.refreshed.get(&filed).and_then(since) {
                    return Err(AvatarError::Cooldown {
                        retry_after: REFRESH_COOLDOWN - since,
                    });
                }
                // Only the chats whose cooldown runs are kept.
                state.refreshed.retain(|_, at| since(at).is_some());
                state.refreshing.insert(filed.clone());
            }
            // Its cooldown starts when it asks WAHA (PR #251 review); until
            // then, and also when it stops before, only this reservation.
            let _reserved = Reserved {
                state: &self.inner.state,
                chat: filed,
            };
            let _turn = self.inner.session_turn(&chat.session).await;
            self.inner.fetch(&chat, None).await?;
            lock(&self.inner.state).failed.remove(&chat);
            Ok(())
        }
        .instrument(span)
        .await
    }

    /// How each fetch that [`Avatars::ensure`] started ends, from now on.
    #[cfg(test)]
    pub(crate) fn outcomes(&self) -> tokio::sync::broadcast::Receiver<(ChatRef, Outcome)> {
        self.inner.outcomes.subscribe()
    }

    /// Takes every one of the session's turns, so its fetches wait until
    /// the permits are dropped.
    #[cfg(test)]
    pub(crate) async fn hold_turns(&self, session: &SessionKey) -> Vec<OwnedSemaphorePermit> {
        let mut held = Vec::new();
        for _ in 0..AVATARS_PER_SESSION {
            held.extend(self.inner.session_turn(session).await);
        }
        held
    }

    /// Whether a refresh of `chat`, as the store files it, holds its
    /// reservation.
    #[cfg(test)]
    pub(crate) fn is_refreshing(&self, chat: &ChatRef) -> bool {
        lock(&self.inner.state).refreshing.contains(chat)
    }

    /// How many fetches wait for one of their server's download turns.
    #[cfg(test)]
    pub(crate) fn waiting_for_turns(&self) -> tokio::sync::watch::Receiver<usize> {
        self.inner.waiting.subscribe()
    }

    /// The most fetches of `session` that ran at once so far.
    #[cfg(test)]
    pub(crate) fn peak_in_flight(&self, session: &SessionKey) -> usize {
        lock(&self.inner.in_flight)
            .get(session)
            .map_or(0, |(_, peak)| *peak)
    }
}

/// The link in a chat's stored overview: its `picture`, when it is one.
fn overview_picture(raw_json: Option<&str>) -> Option<String> {
    let value: Value = serde_json::from_str(raw_json?).ok()?;
    value
        .get("picture")
        .and_then(Value::as_str)
        .filter(|link| !link.is_empty())
        .map(str::to_owned)
}

/// Whether a download from a link failed because of the link: it expired,
/// isn't one, or is forbidden now. The endpoint may have a new one.
fn link_failed(error: &MediaError) -> bool {
    matches!(
        error,
        MediaError::Api(_) | MediaError::BadLink | MediaError::NotAPicture
    )
}

/// Whether a server answered the fetch with a failure, which the chat waits
/// after (review M4): an error status, a link that isn't one, a picture too
/// large, or no link in the answer. A fetch that no server answered, as when
/// it isn't connected yet or the computer is offline, or that failed here,
/// isn't one: the next scroll stop asks again (review N1).
fn server_failed(error: &AvatarError) -> bool {
    match error {
        AvatarError::Media(MediaError::Api(error)) => error.status().is_some(),
        AvatarError::Media(
            MediaError::BadLink
            | MediaError::TooLarge
            | MediaError::Failed
            | MediaError::NotAPicture,
        ) => true,
        _ => false,
    }
}

/// How long a chat waits after `count` failures in a row: [`FAILURE_BACKOFF`],
/// doubled for each one after the first, at most [`FAILURE_BACKOFF_MAX`].
fn backoff(count: u32) -> Duration {
    let doublings = count.saturating_sub(1).min(16);
    FAILURE_BACKOFF
        .saturating_mul(1 << doublings)
        .min(FAILURE_BACKOFF_MAX)
}

/// Takes a chat off the busy list when its fetch ends, also when it panics
/// (review L1), unless a later fetch of it has taken its place.
struct Busy<'a> {
    state: &'a Mutex<State>,
    chat: ChatRef,
    number: u64,
}

impl Drop for Busy<'_> {
    fn drop(&mut self) {
        let mut state = lock(self.state);
        if state.busy.get(&self.chat) == Some(&self.number) {
            state.busy.remove(&self.chat);
        }
    }
}

/// Holds a chat's refresh reservation until the refresh ends, also when it
/// is cancelled.
struct Reserved<'a> {
    state: &'a Mutex<State>,
    chat: ChatRef,
}

impl Drop for Reserved<'_> {
    fn drop(&mut self) {
        lock(self.state).refreshing.remove(&self.chat);
    }
}

impl Inner {
    /// The time now, in Unix seconds.
    fn now(&self) -> i64 {
        unix_ms(self.clock.now()) / 1000
    }

    /// Waits for one of the session's [`AVATARS_PER_SESSION`] turns (R6).
    async fn session_turn(&self, session: &SessionKey) -> Option<OwnedSemaphorePermit> {
        let turns = Arc::clone(
            lock(&self.state)
                .sessions
                .entry(session.clone())
                .or_insert_with(|| Arc::new(Semaphore::new(AVATARS_PER_SESSION))),
        );
        // Never closed: the semaphore is only ever dropped.
        turns.acquire_owned().await.ok()
    }

    /// Waits for one of the server's download turns, which downloads use
    /// too (R6).
    async fn server_turn(&self, chat: &ChatRef) -> Result<OwnedSemaphorePermit, MediaError> {
        #[cfg(test)]
        self.waiting.send_modify(|count| *count += 1);
        let turn = self.pictures.turn(chat.session.server).await;
        #[cfg(test)]
        self.waiting.send_modify(|count| *count -= 1);
        turn
    }

    /// One fetch that [`Avatars::ensure`] started: after its session's
    /// turn, only while the chat is still shown, and not while it waits
    /// after a failure.
    async fn ensure_one(self: Arc<Self>, chat: ChatRef, number: u64) {
        let busy = Busy {
            state: &self.state,
            chat: chat.clone(),
            number,
        };
        let outcome = async {
            let now = self.clock.now();
            let waits = lock(&self.state)
                .failed
                .get(&chat)
                .is_some_and(|failures| failures.until > now);
            if waits {
                return Outcome::BackedOff;
            }
            let _turn = self.session_turn(&chat.session).await;
            {
                // No longer shown while it waited (R6). Off the busy list in
                // the same breath, so the next call can start it again
                // (review L2).
                let mut state = lock(&self.state);
                if !state.wanted.contains(&chat) {
                    if state.busy.get(&chat) == Some(&number) {
                        state.busy.remove(&chat);
                    }
                    return Outcome::Dropped;
                }
            }
            #[cfg(test)]
            let _flight = InFlight::enter(&self, &chat.session);
            match self.fetch(&chat, Some(number)).await {
                Ok(outcome) => {
                    if matches!(outcome, Outcome::Picture | Outcome::NoPicture) {
                        lock(&self.state).failed.remove(&chat);
                    }
                    outcome
                }
                Err(error) => {
                    tracing::debug!(%error, "an avatar wasn't fetched");
                    if server_failed(&error) {
                        let mut state = lock(&self.state);
                        let count = state.failed.get(&chat).map_or(0, |f| f.count) + 1;
                        let until = self.clock.now() + backoff(count);
                        state.failed.insert(chat.clone(), Failures { count, until });
                    }
                    Outcome::Failed
                }
            }
        }
        .await;
        drop(busy);
        tracing::debug!(?outcome, "an avatar fetch ended");
        #[cfg(test)]
        let _ = self.outcomes.send((chat, outcome));
    }

    /// What the store knows of the chat's avatar, under the id the store
    /// files the chat under.
    async fn known(&self, chat: &ChatRef) -> Result<Known, AvatarError> {
        if !matches!(
            chat.chat_id,
            ChatId::Contact(_) | ChatId::Lid(_) | ChatId::Group(_)
        ) {
            return Err(AvatarError::NoAvatar);
        }
        let (session, asked) = (chat.session.clone(), chat.chat_id.clone());
        let read = self.changes.store.read(move |conn| {
            let id = aliases::canonical(conn, &session, &asked)?;
            let (whose, avatar, overview) = if let Some(row) = chats::get(conn, &session, &id)? {
                let whose = if matches!(id, ChatId::Group(_)) {
                    Whose::Group
                } else {
                    Whose::Chat
                };
                let avatar = stored::chat(conn, &session, &id)?.unwrap_or_default();
                (
                    whose,
                    avatar,
                    overview_picture(row.chat.raw_json.as_deref()),
                )
            } else if matches!(id, ChatId::Contact(_) | ChatId::Lid(_)) {
                let avatar = stored::contact(conn, &session, &id)?.unwrap_or_default();
                (Whose::Contact, avatar, None)
            } else {
                return Ok(None);
            };
            let has_file = match avatar.media.as_deref() {
                Some(hash) => media_repo::get(conn, hash)?.is_some(),
                None => false,
            };
            Ok(Some(Known {
                id,
                whose,
                avatar,
                has_file,
                overview,
            }))
        });
        let mut known = read.await?.ok_or(AvatarError::NoAvatar)?;
        // Deleted behind the cache's back, as an OS purge of cache folders
        // does: as if evicted.
        if known.has_file
            && let Some(hash) = known.avatar.media.as_deref()
            && !self.pictures.exists(hash).await
        {
            known.has_file = false;
        }
        Ok(known)
    }

    /// Fetches the chat's avatar (R3 to R5). `ensured` is the number of the
    /// [`Avatars::ensure`] fetch it is; `None` is a refresh, with
    /// `refresh=true`, which skips the overview's link and the time it was
    /// last fetched. The caller holds the session's turn. An ensured fetch
    /// stops when its chat is no longer shown once it has its server's turn.
    async fn fetch(&self, chat: &ChatRef, ensured: Option<u64>) -> Result<Outcome, AvatarError> {
        let refresh = ensured.is_none();
        let known = self.known(chat).await?;
        let now = self.now();
        if !refresh && known.is_fresh(now) {
            return Ok(Outcome::Fresh);
        }
        let turn = self.server_turn(chat).await?;
        // It can wait a while behind downloads (review L11). Off the busy
        // list in the same breath, as after the session's turn (review N2).
        if let Some(number) = ensured {
            let mut state = lock(&self.state);
            if !state.wanted.contains(chat) {
                if state.busy.get(chat) == Some(&number) {
                    state.busy.remove(chat);
                }
                return Ok(Outcome::Dropped);
            }
        }
        let client = self.pictures.client(chat.session.server).await?;
        let mut turn = Some(turn);
        if !refresh
            && let Some(link) = known.overview.as_deref()
            && let Some(held) = turn.take()
        {
            match self.pictures.download(&client, link, held).await {
                Ok(hash) => return self.store(chat, &known, Some(hash), now).await,
                Err(error) if link_failed(&error) => {
                    tracing::debug!(%error, "the overview's picture link failed: asking for one");
                }
                Err(error) => return Err(error.into()),
            }
        }
        let turn = match turn {
            Some(turn) => turn,
            None => self.server_turn(chat).await?,
        };
        let (name, id) = (&chat.session.name, &known.id);
        if refresh {
            // The cooldown starts now, as WAHA is asked (R7).
            let filed = ChatRef {
                session: chat.session.clone(),
                chat_id: known.id.clone(),
            };
            lock(&self.state).refreshed.insert(filed, self.clock.now());
        }
        let link = match known.whose {
            Whose::Chat => client.chat_picture(name, id, refresh).await?.url,
            Whose::Group => client.group_picture(name, id, refresh).await?.url,
            Whose::Contact => client
                .contact_picture(name, id, refresh)
                .await?
                .and_then(|picture| picture.profile_picture_url),
        };
        let hash = match link {
            Some(link) => Some(self.pictures.download(&client, &link, turn).await?),
            None => None,
        };
        self.store(chat, &known, hash, now).await
    }

    /// Stores what a fetch found at `now` (R4, R5), under the id the store
    /// files the chat under at that moment, and tells the UI of a chat whose
    /// avatar file changed or came back (review M1).
    ///
    /// # Errors
    ///
    /// [`AvatarError::NoAvatar`] for a chat that went meanwhile, as in a
    /// merge (review L9), and any store error.
    async fn store(
        &self,
        chat: &ChatRef,
        known: &Known,
        hash: Option<String>,
        now: i64,
    ) -> Result<Outcome, AvatarError> {
        let outcome = if hash.is_some() {
            Outcome::Picture
        } else {
            Outcome::NoPicture
        };
        let changed = known.avatar.media != hash || (hash.is_some() && !known.has_file);
        let (session, id, whose) = (chat.session.clone(), known.id.clone(), known.whose);
        let stored = self
            .changes
            .write(move |conn| {
                // Filed again in the write: a merge can have run since.
                let id = aliases::canonical(conn, &session, &id)?;
                let mut events = Vec::new();
                let stored = match whose {
                    Whose::Chat | Whose::Group => {
                        let stored = stored::set_chat(conn, &session, &id, hash.as_deref(), now)?;
                        if let Some(stored) = stored.clone().filter(|_| changed) {
                            events.push(UiEvent::ChatsUpsert {
                                chats: vec![stored],
                            });
                        }
                        stored.is_some()
                    }
                    // A session deleted meanwhile keeps no contact: this
                    // would add it again (PR #251 review).
                    Whose::Contact if sessions::is_deleted(conn, &session)? => false,
                    Whose::Contact => {
                        stored::set_contact(conn, &session, &id, hash.as_deref(), now)?;
                        // No chat row tells it: a group's drawer hears the
                        // person instead (spec M3-22, D7).
                        if changed {
                            events.push(UiEvent::ContactAvatars {
                                session: session.clone(),
                                ids: vec![id],
                            });
                        }
                        true
                    }
                };
                Ok((stored, events))
            })
            .await?;
        if stored {
            Ok(outcome)
        } else {
            Err(AvatarError::NoAvatar)
        }
    }
}

/// One fetch of a session, counted while it lives.
#[cfg(test)]
struct InFlight<'a> {
    inner: &'a Inner,
    session: SessionKey,
}

#[cfg(test)]
impl<'a> InFlight<'a> {
    fn enter(inner: &'a Inner, session: &SessionKey) -> Self {
        let mut flights = lock(&inner.in_flight);
        let (now, peak) = flights.entry(session.clone()).or_default();
        *now += 1;
        *peak = (*peak).max(*now);
        Self {
            inner,
            session: session.clone(),
        }
    }
}

#[cfg(test)]
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if let Some((now, _)) = lock(&self.inner.in_flight).get_mut(&self.session) {
            *now -= 1;
        }
    }
}
