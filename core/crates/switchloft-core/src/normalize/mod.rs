//! One thread per person (spec M3-03; Plan §4.9 `normalize`).
//!
//! WhatsApp names a person by phone number (`@c.us`) and by a hidden id
//! (`@lid`), and WAHA can report either one, for the same person in the same
//! session (research receiving §6). The phone id is the canonical one: every
//! chat and message is filed under it as soon as it is known, and under the
//! `@lid` until then.
//!
//! - [`Normalizer::canonical`] maps an id to its canonical chat id.
//! - [`Normalizer::learn_alias`] takes a fact, "this `@lid` is this phone
//!   number", from any [`AliasSource`]. When each id already has a thread,
//!   the two become one, and the UI hears about it ([`UiEvent`]).
//!   [`lid_pair`] and [`sender_lid_pair`] read the facts out of what WAHA
//!   sends.
//! - [`Normalizer::resolve`] asks the server for the phone number behind an
//!   unknown `@lid`, and [`Normalizer::sync_lids`] reads every pair it
//!   knows. GOWS can pass such a question on to WhatsApp (research contacts
//!   §2), so call them from a sync or when the user needs the answer, never
//!   on a timer.
//! - [`merge_param`] is the rule for asking a server for merged chats. The
//!   read calls of [`WahaClient`] apply it themselves, to the version
//!   recorded with [`WahaClient::set_server_version`], so no caller passes
//!   it.
//!
//! **Calls about one message** (its media, an edit, a delete) use the chat
//! inside its full id, [`MessageId::chat`](waha_types::MessageId::chat), not
//! the canonical chat id: WAHA may know the message only under the other id.

mod aliases;
mod lookups;
mod merge;

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;

use switchloft_store::repo::chats;
use switchloft_store::{Store, StoreError, WriteConn};
use tokio::sync::mpsc;
use tracing::Instrument;
use waha_api::{ApiError, WahaClient};
use waha_types::{ChatId, SessionKey};

use crate::events::{Changes, UiEvent};
use crate::unread;
use lookups::{Lookup, LookupKey, Lookups};

pub(crate) use aliases::without_device;
pub use aliases::{AliasSource, lid_pair, sender_lid_pair};
pub use merge::MergeOutcome;
pub use waha_api::merge_param;

/// How many pairs one `GET /api/{session}/lids` asks for (spec R3).
const LID_PAGE: u32 = 100;

/// Why an id couldn't be looked up or a pair couldn't be learned.
///
/// Its messages never hold an id. It is `Clone` so that everyone waiting for
/// the same lookup gets the error.
#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum NormalizeError {
    /// The database failed.
    #[error(transparent)]
    Store(Arc<StoreError>),
    /// The server didn't answer the lookup.
    #[error(transparent)]
    Api(Arc<ApiError>),
    /// A background task panicked, or the app is shutting down.
    #[error("a background task stopped early")]
    TaskFailed,
}

impl From<StoreError> for NormalizeError {
    fn from(error: StoreError) -> Self {
        Self::Store(Arc::new(error))
    }
}

impl From<ApiError> for NormalizeError {
    fn from(error: ApiError) -> Self {
        Self::Api(Arc::new(error))
    }
}

/// Canonical chat ids, the pairs behind them, and the merges they cause.
///
/// The pairs live in the store's `chat_aliases` table. Clones share
/// everything. Its calls need a Tokio runtime: what they start runs to the
/// end even when the caller stops waiting.
#[derive(Clone)]
pub struct Normalizer {
    inner: Arc<Inner>,
}

struct Inner {
    /// The store, and the channel for the events of merges.
    changes: Changes,
    lookups: Lookups,
    /// How many store writes learning pairs has queued: each one waits for
    /// the writer's batch window, so tests count them.
    #[cfg(test)]
    writes: std::sync::atomic::AtomicUsize,
}

impl fmt::Debug for Normalizer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Normalizer").finish_non_exhaustive()
    }
}

impl Normalizer {
    /// A normalizer over `store` that tells the UI about merges on `events`.
    ///
    /// Keep reading the channel: while it is full, a call that merged two
    /// threads waits. Once it is closed, merges go on without events.
    pub fn new(store: Store, events: mpsc::Sender<UiEvent>) -> Self {
        Self::with_changes(Changes::new(store, events))
    }

    /// A normalizer that writes and tells through `changes`, so its events
    /// keep their place among those of the other writers that share it (see
    /// [`Changes`]).
    pub(crate) fn with_changes(changes: Changes) -> Self {
        Self {
            inner: Arc::new(Inner {
                changes,
                lookups: Lookups::default(),
                #[cfg(test)]
                writes: std::sync::atomic::AtomicUsize::new(0),
            }),
        }
    }

    /// The id a chat is filed under (R1): the `@c.us` id of a `@lid` whose
    /// phone number is known in this session, otherwise the id itself.
    ///
    /// A write operation calls
    /// [`aliases::canonical`](switchloft_store::repo::aliases::canonical)
    /// itself instead. An id looked up before the operation can be out of
    /// date when it runs.
    ///
    /// # Errors
    ///
    /// [`NormalizeError::Store`]. Don't fall back to the id as it came: a
    /// message filed under it would start a second thread.
    pub async fn canonical(
        &self,
        session: &SessionKey,
        id: &ChatId,
    ) -> Result<ChatId, NormalizeError> {
        if !matches!(id, ChatId::Lid(_)) {
            return Ok(id.canonical());
        }
        let (session, id) = (session.clone(), id.clone());
        let canonical = self
            .inner
            .changes
            .store
            .read(move |conn| switchloft_store::repo::aliases::canonical(conn, &session, &id))
            .await?;
        Ok(canonical)
    }

    /// Learns that `lid` and `pn` are one person in this session (R2, R3).
    /// From then on both have the same canonical id. A thread filed under
    /// `lid` becomes the thread of `pn`, in one write transaction (R4), and
    /// once that is committed the UI gets [`UiEvent::ChatRemoved`] and
    /// [`UiEvent::ChatsUpsert`] (R5), then [`UiEvent::SessionUpsert`] when
    /// the session's unread totals changed with it (spec M3-07, R6). When
    /// `lid` had no chat row but the merge changed the thread of `pn`, the
    /// UI gets [`UiEvent::ChatsUpsert`] when `pn` has a row, and
    /// [`UiEvent::ThreadChanged`] (spec M3-03b, R1, R2). Returns what
    /// changed, or `None` when nothing did.
    ///
    /// It is cheap to call with a pair that is known already.
    ///
    /// Ignored, with `None`: ids that aren't a `@lid` and a phone id, and a
    /// pair that contradicts the session's own account (see
    /// [`AliasSource`]). A device number (`123:12@…`) is cut off. When the
    /// `@lid` was known under another phone number, the new one replaces it
    /// for what comes next, and the old number's thread stays as it is.
    ///
    /// # Errors
    ///
    /// [`NormalizeError::Store`] when nothing was learned or merged, also
    /// when the write's task stopped early ([`StoreError::TaskFailed`]).
    pub async fn learn_alias(
        &self,
        session: &SessionKey,
        lid: ChatId,
        pn: ChatId,
        source: AliasSource,
    ) -> Result<Option<MergeOutcome>, NormalizeError> {
        let Some(pair) = aliases::person_pair(&lid, &pn) else {
            return Ok(None);
        };
        let mut outcomes = self.learn(session, vec![pair], source).await?;
        Ok(outcomes.pop())
    }

    /// [`Normalizer::learn_alias`] for many pairs `(lid, phone id)` of one
    /// session: one read, and at most one write, for all of them. Each write
    /// waits for the store's batch window, so a caller with several pairs
    /// passes them here together. A pair that isn't one `@lid` and one phone
    /// id is left out, and so is a repeat. Returns the merges, in the order
    /// of the pairs.
    ///
    /// # Errors
    ///
    /// As [`Normalizer::learn_alias`]. Nothing was learned then.
    pub(crate) async fn learn_aliases(
        &self,
        session: &SessionKey,
        pairs: Vec<(ChatId, ChatId)>,
        source: AliasSource,
    ) -> Result<Vec<MergeOutcome>, NormalizeError> {
        let mut seen = HashSet::new();
        let pairs: Vec<_> = pairs
            .iter()
            .filter_map(|(lid, pn)| aliases::person_pair(lid, pn))
            .filter(|pair| seen.insert(pair.clone()))
            .collect();
        if pairs.is_empty() {
            return Ok(Vec::new());
        }
        self.learn(session, pairs, source).await
    }

    /// The canonical id, like [`Normalizer::canonical`], but asks the server
    /// for the phone number behind a `@lid` nobody has told us about:
    /// `GET /api/{session}/lids/{lid}` (R3). The `@lid` itself comes back
    /// when the server doesn't know either.
    ///
    /// Callers asking about one `@lid` at the same time share one request,
    /// and after a `null` the server isn't asked about it again for 24 h
    /// (R7). Failures aren't remembered.
    ///
    /// The caller must check `can(ChatsApi)` for the session first
    /// ([`Action::ChatsApi`](crate::caps::Action::ChatsApi)), because this
    /// doesn't: NOWEB knows LIDs only with its store switched on.
    ///
    /// # Errors
    ///
    /// [`NormalizeError::Api`] when the server didn't answer: the canonical
    /// id so far is still the `@lid`. [`NormalizeError::Store`] or
    /// [`NormalizeError::TaskFailed`] otherwise.
    pub async fn resolve(
        &self,
        client: &WahaClient,
        session: &SessionKey,
        id: &ChatId,
    ) -> Result<ChatId, NormalizeError> {
        let known = self.canonical(session, id).await?;
        if !matches!(known, ChatId::Lid(_)) {
            return Ok(known);
        }
        let key = LookupKey {
            session: session.clone(),
            lid: known,
        };
        let mut answer = match self.inner.lookups.start(&key) {
            Lookup::Unknown => return Ok(key.lid),
            Lookup::Pending(answer) => answer,
            Lookup::New(reply) => {
                let answer = reply.subscribe();
                let (this, client) = (self.clone(), client.clone());
                let span = request_span(session);
                tokio::spawn(
                    async move {
                        let found = this.look_up(&client, &key).await;
                        this.inner.lookups.finish(&key, &found);
                        // Everyone may have stopped waiting.
                        let _ = reply.send(Some(found));
                    }
                    .instrument(span),
                );
                answer
            }
        };
        let found = answer.wait_for(Option::is_some).await;
        found
            .ok()
            .and_then(|found| found.clone())
            .unwrap_or(Err(NormalizeError::TaskFailed))
    }

    /// Learns every pair the server knows for this session:
    /// `GET /api/{session}/lids`, page by page until a short page (R3), or
    /// one that brings nothing new: a server that ignores `offset` would
    /// never send a short one. Each page is stored, and its threads merged,
    /// in one write transaction.
    ///
    /// The caller must check `can(ChatsApi)` for the session first
    /// ([`Action::ChatsApi`](crate::caps::Action::ChatsApi)), because this
    /// doesn't: NOWEB knows LIDs only with its store switched on.
    ///
    /// # Errors
    ///
    /// [`NormalizeError::Api`] when a page fails. The pages before it stay
    /// learned. [`NormalizeError::Store`] otherwise.
    pub async fn sync_lids(
        &self,
        client: &WahaClient,
        session: &SessionKey,
    ) -> Result<(), NormalizeError> {
        let span = request_span(session);
        async {
            let mut offset = 0;
            // Every row so far, also those that are no pair: a full page of
            // them isn't the end.
            let mut seen = HashSet::new();
            loop {
                let mut page = client.lids(&session.name, LID_PAGE, offset).await?;
                let is_last = page.len() < LID_PAGE as usize;
                page.retain(|row| seen.insert((row.lid.clone(), row.pn.clone())));
                if page.is_empty() {
                    return Ok(());
                }
                let pairs = page
                    .iter()
                    .filter_map(|row| lid_pair(row.lid.as_deref()?, row.pn.as_deref()?))
                    .collect();
                self.learn(session, pairs, AliasSource::LidList).await?;
                if is_last {
                    return Ok(());
                }
                offset += LID_PAGE;
            }
        }
        .instrument(span)
        .await
    }

    /// Asks the server for one `@lid`, learns the answer, and returns the
    /// canonical id after that.
    async fn look_up(
        &self,
        client: &WahaClient,
        LookupKey { session, lid }: &LookupKey,
    ) -> Result<ChatId, NormalizeError> {
        // The pair can have been learned after the caller read the store.
        let known = self.canonical(session, lid).await?;
        if known != *lid {
            return Ok(known);
        }
        let answer = client.lid_to_pn(&session.name, lid).await?;
        let pair = answer.pn.and_then(|pn| lid_pair(&lid.to_string(), &pn));
        let Some(pair) = pair else {
            return Ok(known);
        };
        self.learn(session, vec![pair], AliasSource::LidLookup)
            .await?;
        self.canonical(session, lid).await
    }

    /// Stores the pairs that are news, merges the threads they link, and
    /// sends the events once that is committed.
    async fn learn(
        &self,
        session: &SessionKey,
        pairs: Vec<(ChatId, ChatId)>,
        source: AliasSource,
    ) -> Result<Vec<MergeOutcome>, NormalizeError> {
        // Most facts are known already (each message of a person can repeat
        // theirs), and a read costs far less than a place in the writer's
        // batch.
        let reader = session.clone();
        let news = self
            .inner
            .changes
            .store
            .read(move |conn| merge::news(conn, &reader, &pairs, source))
            .await?;
        if news.is_empty() {
            return Ok(Vec::new());
        }
        #[cfg(test)]
        self.inner
            .writes
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let session = session.clone();
        // Changes::write sends the events even when the caller stops waiting,
        // after those of every write that ran before this one.
        let outcomes = self
            .inner
            .changes
            .write(move |conn| merge_and_tell(conn, &session, &news, source))
            .await?;
        Ok(outcomes)
    }
}

/// [`Normalizer::learn_aliases`] inside a write operation that does more,
/// such as storing a group's members (spec M3-22, R3): it stores the pairs
/// that are news and merges the threads they link in that operation, and
/// returns the events to send once it is committed. A pair that isn't one
/// `@lid` and one phone id is left out.
///
/// # Errors
///
/// [`StoreError`]. The operation's caller rolls it back then.
pub(crate) fn learn_in(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    pairs: &[(ChatId, ChatId)],
    source: AliasSource,
) -> Result<Vec<UiEvent>, StoreError> {
    let mut seen = HashSet::new();
    let pairs: Vec<_> = pairs
        .iter()
        .filter_map(|(lid, pn)| aliases::person_pair(lid, pn))
        .filter(|pair| seen.insert(pair.clone()))
        .collect();
    if pairs.is_empty() {
        return Ok(Vec::new());
    }
    Ok(merge_and_tell(conn, session, &pairs, source)?.1)
}

/// Stores the pairs that are news, merges the threads they link, and
/// returns what merged with the events that tell it.
fn merge_and_tell(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    pairs: &[(ChatId, ChatId)],
    source: AliasSource,
) -> Result<(Vec<MergeOutcome>, Vec<UiEvent>), StoreError> {
    // A merge of two threads with unread messages leaves the session one
    // unread chat less (spec M3-07, R6).
    let before = chats::unread_totals(conn, session)?;
    let outcomes = merge::learn(conn, session, pairs, source)?;
    let totals = if outcomes.is_empty() {
        None
    } else {
        unread::changed_totals(conn, session, before)?
    };
    let merges = outcomes.iter().flat_map(MergeOutcome::events);
    let events = merges.chain(totals).collect();
    Ok((outcomes, events))
}

#[cfg(test)]
impl Normalizer {
    /// How many store writes learning pairs has queued so far.
    pub(crate) fn writes(&self) -> usize {
        self.inner.writes.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// What it writes and tells through.
    pub(crate) fn changes(&self) -> &Changes {
        &self.inner.changes
    }
}

/// Names the server in the log lines of a request: the client doesn't know
/// which one it serves.
fn request_span(session: &SessionKey) -> tracing::Span {
    tracing::debug_span!("lids", server = %session.server, session = %session.name)
}
