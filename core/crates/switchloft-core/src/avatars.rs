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
//! has the file's path.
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
use switchloft_store::repo::{avatars as stored, chats};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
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
    whose: Whose,
    avatar: stored::Avatar,
    /// The overview's `picture` link.
    overview: Option<String>,
}

/// The avatar service. See the module docs.
pub(crate) struct Avatars {
    inner: Arc<Inner>,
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
}

#[derive(Default)]
struct State {
    /// The chats of the last [`Avatars::ensure`] call (R6).
    wanted: HashSet<ChatRef>,
    /// The chats whose fetch is waiting or running.
    busy: HashSet<ChatRef>,
    /// Each session's [`AVATARS_PER_SESSION`] turns.
    sessions: HashMap<SessionKey, Arc<Semaphore>>,
    /// When the user last refreshed each chat's picture (R7).
    refreshed: HashMap<ChatRef, SystemTime>,
}

/// A poisoned lock is recovered: every change is a few map writes.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Avatars {
    /// The service: it writes through `changes`, fetches through `pictures`,
    /// and reads the time from `clock`.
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
            }),
        }
    }

    /// Fetches the avatars of `chats`, what a list shows now, that aren't
    /// fresh, in the background (R1 to R6). The chats of an earlier call
    /// that are still waiting for their session's turn, and aren't in
    /// `chats`, are dropped. A chat whose fetch is under way isn't fetched
    /// twice.
    pub(crate) fn ensure(&self, chats: Vec<ChatRef>) {
        let mut state = lock(&self.inner.state);
        state.wanted = chats.iter().cloned().collect();
        for chat in chats {
            if state.busy.insert(chat.clone()) {
                let inner = Arc::clone(&self.inner);
                let span = tracing::debug_span!("avatar", server = %chat.session.server);
                tokio::spawn(inner.ensure_one(chat).instrument(span));
            }
        }
    }

    /// Asks WAHA for the chat's new picture, with `refresh=true`, which
    /// skips WAHA's 24 h cache (R7), and stores it like a fetch.
    ///
    /// # Errors
    ///
    /// [`AvatarError::Cooldown`] when the last refresh of this chat was less
    /// than [`REFRESH_COOLDOWN`] ago: nothing is asked then. Otherwise
    /// [`AvatarError::NoAvatar`] or the fetch's own error.
    pub(crate) async fn refresh(&self, chat: ChatRef) -> Result<(), AvatarError> {
        let now = self.inner.clock.now();
        {
            let mut state = lock(&self.inner.state);
            if let Some(last) = state.refreshed.get(&chat) {
                let since = now.duration_since(*last).unwrap_or_default();
                if since < REFRESH_COOLDOWN {
                    return Err(AvatarError::Cooldown {
                        retry_after: REFRESH_COOLDOWN - since,
                    });
                }
            }
            // Only the chats whose cooldown runs are kept.
            state.refreshed.retain(|_, at| {
                now.duration_since(*at)
                    .is_ok_and(|since| since < REFRESH_COOLDOWN)
            });
            state.refreshed.insert(chat.clone(), now);
        }
        let span = tracing::debug_span!("avatar", server = %chat.session.server);
        async {
            let _turn = self.inner.session_turn(&chat.session).await;
            self.inner.fetch(&chat, true).await.map(|_| ())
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
    matches!(error, MediaError::Api(_) | MediaError::BadLink)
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

    /// One fetch that [`Avatars::ensure`] started: after its session's
    /// turn, only while the chat is still shown.
    async fn ensure_one(self: Arc<Self>, chat: ChatRef) {
        let outcome = async {
            let _turn = self.session_turn(&chat.session).await;
            // No longer shown while it waited (R6).
            if !lock(&self.state).wanted.contains(&chat) {
                return Outcome::Dropped;
            }
            #[cfg(test)]
            let _flight = InFlight::enter(&self, &chat.session);
            match self.fetch(&chat, false).await {
                Ok(outcome) => outcome,
                Err(error) => {
                    tracing::debug!(%error, "an avatar wasn't fetched");
                    Outcome::Failed
                }
            }
        }
        .await;
        lock(&self.state).busy.remove(&chat);
        tracing::debug!(?outcome, "an avatar fetch ended");
        #[cfg(test)]
        let _ = self.outcomes.send((chat, outcome));
    }

    /// What the store knows of the chat's avatar.
    async fn known(&self, chat: &ChatRef) -> Result<Known, AvatarError> {
        let (session, id) = (chat.session.clone(), chat.chat_id.clone());
        let read = self.changes.store.read(move |conn| {
            if let Some(row) = chats::get(conn, &session, &id)? {
                let whose = if matches!(id, ChatId::Group(_)) {
                    Whose::Group
                } else {
                    Whose::Chat
                };
                let avatar = stored::chat(conn, &session, &id)?.unwrap_or_default();
                let overview = overview_picture(row.chat.raw_json.as_deref());
                return Ok(Some(Known {
                    whose,
                    avatar,
                    overview,
                }));
            }
            if !matches!(id, ChatId::Contact(_) | ChatId::Lid(_)) {
                return Ok(None);
            }
            let avatar = stored::contact(conn, &session, &id)?.unwrap_or_default();
            Ok(Some(Known {
                whose: Whose::Contact,
                avatar,
                overview: None,
            }))
        });
        read.await?.ok_or(AvatarError::NoAvatar)
    }

    /// Fetches the chat's avatar (R3 to R5), with `refresh=true` when
    /// `refresh`, which skips the overview's link and the time it was last
    /// fetched. The caller holds the session's turn.
    async fn fetch(&self, chat: &ChatRef, refresh: bool) -> Result<Outcome, AvatarError> {
        if !matches!(
            chat.chat_id,
            ChatId::Contact(_) | ChatId::Lid(_) | ChatId::Group(_)
        ) {
            return Err(AvatarError::NoAvatar);
        }
        let known = self.known(chat).await?;
        let now = self.now();
        let ttl = i64::try_from(AVATAR_TTL.as_secs()).unwrap_or(i64::MAX);
        if !refresh
            && known
                .avatar
                .fetched_at
                .is_some_and(|at| now.saturating_sub(at) < ttl)
        {
            return Ok(Outcome::Fresh);
        }
        let server = chat.session.server;
        let _turn = self.pictures.turn(server).await?;
        let client = self.pictures.client(server).await?;
        if !refresh && let Some(link) = known.overview.as_deref() {
            match self.pictures.download(&client, link).await {
                Ok(hash) => return self.store(chat, &known, Some(hash), now).await,
                Err(error) if link_failed(&error) => {
                    tracing::debug!(%error, "the overview's picture link failed: asking for one");
                }
                Err(error) => return Err(error.into()),
            }
        }
        let (name, id) = (&chat.session.name, &chat.chat_id);
        let link = match known.whose {
            Whose::Chat => client.chat_picture(name, id, refresh).await?.url,
            Whose::Group => client.group_picture(name, id, refresh).await?.url,
            Whose::Contact => client
                .contact_picture(name, id, refresh)
                .await?
                .and_then(|picture| picture.profile_picture_url),
        };
        let hash = match link {
            Some(link) => Some(self.pictures.download(&client, &link).await?),
            None => None,
        };
        self.store(chat, &known, hash, now).await
    }

    /// Stores what a fetch found at `now` (R4, R5), and tells the UI of a
    /// chat whose avatar file changed.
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
        let changed = known.avatar.media != hash;
        let (session, id, whose) = (chat.session.clone(), chat.chat_id.clone(), known.whose);
        self.changes
            .write(move |conn| {
                let mut events = Vec::new();
                match whose {
                    Whose::Chat | Whose::Group => {
                        let stored = stored::set_chat(conn, &session, &id, hash.as_deref(), now)?;
                        if let Some(stored) = stored.filter(|_| changed) {
                            events.push(UiEvent::ChatsUpsert {
                                chats: vec![stored],
                            });
                        }
                    }
                    Whose::Contact => {
                        stored::set_contact(conn, &session, &id, hash.as_deref(), now)?;
                    }
                }
                Ok(((), events))
            })
            .await?;
        Ok(outcome)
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
