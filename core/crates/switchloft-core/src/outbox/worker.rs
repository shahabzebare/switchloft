//! One worker per session (spec M4-01, R2 to R9, R11; Plan §2, principle 7).
//!
//! It waits for a wake-up, then takes one step at a time until there is
//! nothing to do now: each step reads the session and its sends again, so a
//! send that was cancelled, retried or confirmed meanwhile is seen as it is.
//! A step does nothing while the session isn't `WORKING` or its server's
//! socket is closed (R9). Otherwise it checks a send on its way: one the
//! last run left so (R11), or one whose try may have reached WhatsApp
//! (review 2, H1). Else it sends the first queued send of a chat whose turn
//! it is: each chat's sends go in queue order, and a send that waits for its
//! next try, or is in doubt, holds up its own chat only. The worker's only
//! timers are the pause of such a send, the grace and the deadline of a send
//! in doubt (which ends at its deadline also while the session can't send),
//! and the pause after a database error, a few times in a row at most. A
//! worker ends once its server is gone, or its session's row is gone and it
//! has no sends left. A send on its way that isn't in doubt starts a doubt
//! (review 4, M-A; review 5, M-1); one the last run left so starts it only
//! once its session can send (R11; review 5, M-2).

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::Duration;

use switchloft_store::repo::messages::{self, MessagePk, StoredMessage};
use switchloft_store::repo::outbox::{self, OutboxEntry, OutboxState};
use switchloft_store::repo::{reactions, servers, sessions};
use switchloft_store::{StoreError, WriteConn};
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use waha_api::SendTextRequest;
use waha_types::{Ack, ChatId, Engine, MessageId, SessionKey, SessionStatus, TempId, WaMessage};

use super::state::{self, Failure, IdAnswer, MAY_HAVE_BEEN_SENT, Next};
use super::{Payload, Restriction, Shared, forget_last, is_temp_id, parse_mention};
use crate::caps::{Action, Capability, Learned, ServerFacts, SessionFacts, SettingsLearnedStore};
use crate::events::{ChatRef, UiEvent};
use crate::sync::RemoteError;
use crate::sync::ingest::full_id;

/// What a worker does after a step.
pub(super) enum Step {
    /// Takes the next step at once.
    Again,
    /// Waits for a wake-up: there is nothing to do, or the session can't
    /// send now.
    Idle,
    /// Waits for a wake-up, or until a send's next try.
    Until(Instant),
    /// Ends: the server is gone, or the session's row is gone and it has no
    /// sends left (review 2, L1; review 4, M-B). A send for it starts a new
    /// worker.
    Gone,
}

/// A send that waits for its next try, or for a lookup.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wait {
    until: Instant,
    /// How many network errors in a row it had (R5).
    network_tries: u32,
    /// How many times its `new-message-id` failed with a server error, a 429
    /// or an answer that doesn't decode. Not its attempts, which R6 keeps
    /// for its POSTs: it was never POSTed (review 5, L-1).
    id_troubles: u32,
    /// For a send in doubt: when it fails as "may have been sent", if
    /// nothing settled it by then (review 3, M-1). Set once, when the doubt
    /// starts; lookups that fail never move it.
    doubt_until: Option<Instant>,
}

impl Wait {
    /// A send in doubt: looked up, or given up, at `until`, and failed as
    /// "may have been sent" at `doubt_until`.
    pub(super) fn doubt(until: Instant, doubt_until: Instant) -> Self {
        Self {
            until,
            network_tries: 0,
            id_troubles: 0,
            doubt_until: Some(doubt_until),
        }
    }

    /// A send that waits for its next try at `until`, not in doubt.
    #[cfg(test)]
    pub(super) fn retry(until: Instant) -> Self {
        Self {
            until,
            network_tries: 0,
            id_troubles: 0,
            doubt_until: None,
        }
    }
}

/// The worker of `session`, until the outbox is gone. `settled` says which
/// of the `wanted` wake-ups were dealt with each time it has nothing to do
/// now.
pub(super) async fn run(
    shared: Weak<Shared>,
    session: SessionKey,
    wake: Arc<Notify>,
    wanted: Arc<AtomicU64>,
    settled: watch::Sender<u64>,
) {
    let mut waits: HashMap<TempId, Wait> = HashMap::new();
    let mut failures = 0;
    loop {
        let seen = wanted.load(Ordering::Acquire);
        let step = {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            shared.step(&session, &mut waits, &mut failures).await
        };
        match step {
            Step::Again => {}
            Step::Gone => {
                #[cfg(test)]
                if let Some(shared) = shared.upgrade() {
                    shared.held_when_gone().await;
                }
                // A wake-up since the step's read may be a send of the
                // session, which came back: then it goes on (review 3, L-1).
                let ended = shared
                    .upgrade()
                    .is_none_or(|shared| shared.forget_worker(&session, tokio::task::id(), seen));
                if ended {
                    return;
                }
            }
            Step::Idle => {
                settled.send_replace(seen);
                wake.notified().await;
            }
            Step::Until(at) => {
                settled.send_replace(seen);
                tokio::select! {
                    () = wake.notified() => {}
                    // A timer is a wake-up too, which the next step deals
                    // with.
                    () = tokio::time::sleep_until(at) => {
                        wanted.fetch_add(1, Ordering::AcqRel);
                    }
                }
            }
        }
    }
}

/// What the store says about a session, for one step.
struct Facts {
    server: ServerFacts,
    session: SessionFacts,
    /// The sends the last run left on its way, in queue order.
    sending: Vec<OutboxEntry>,
    /// The sends that wait, in queue order.
    queued: Vec<OutboxEntry>,
}

/// What the store says of a session for one step.
enum Read {
    /// The server is gone, or the session's row is and it has no sends left
    /// (review 4, M-B).
    Gone,
    /// Its sends, and whether it can send now: it is `WORKING`, and its
    /// server's socket is open (R9).
    Sends { facts: Facts, ready: bool },
}

impl Shared {
    /// One step of the session's worker. A database that fails leaves the
    /// sends as they are, and the step is tried again after a pause that
    /// grows with each failure in a row (review 2, L2).
    pub(super) async fn step(
        &self,
        session: &SessionKey,
        waits: &mut HashMap<TempId, Wait>,
        failures: &mut u32,
    ) -> Step {
        match self.try_step(session, waits).await {
            Ok(step) => {
                *failures = 0;
                step
            }
            Err(error) => {
                *failures = failures.saturating_add(1);
                let server = session.server;
                tracing::warn!(%server, %error, "the outbox couldn't go on");
                // A few times by itself, then at the next wake-up (review 3,
                // L-3).
                if state::retries_store_error(*failures) {
                    Step::Until(Instant::now() + self.backoff(*failures))
                } else {
                    Step::Idle
                }
            }
        }
    }

    async fn try_step(
        &self,
        session: &SessionKey,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<Step, StoreError> {
        let (facts, ready) = match self.facts(session).await? {
            Read::Gone => return Ok(Step::Gone),
            Read::Sends { facts, ready } => (facts, ready),
        };
        let Facts {
            server,
            session: session_facts,
            sending,
            queued,
        } = facts;
        waits.retain(|temp, _| {
            sending
                .iter()
                .chain(&queued)
                .any(|entry| entry.temp_id == *temp)
        });
        let now = Instant::now();
        let lookup = can_look_up(&self.caps, &server, &session_facts);
        let left = self.left_by_the_last_run(session, &sending, ready);
        // A send on its way that isn't in doubt starts a doubt: a write
        // after its try failed, whatever wait it had before (review 4, M-A;
        // review 5, M-1), or the last run left it so, once its session can
        // send (R11; review 5, M-2). WAHA may not have it yet, so it waits
        // the grace too.
        for entry in &sending {
            let in_doubt = waits
                .get(&entry.temp_id)
                .is_some_and(|wait| wait.doubt_until.is_some());
            if in_doubt || left.contains(&entry.temp_id) {
                continue;
            }
            let with_id =
                Payload::parse(&entry.payload_json).is_some_and(|payload| payload.id.is_some());
            waits.insert(entry.temp_id, self.doubt(now, with_id && lookup));
        }
        // A doubt past its deadline ends, also while the session can't send:
        // that is a write to the store (review 3, M-1).
        let expired = sending.iter().find(|entry| {
            waits
                .get(&entry.temp_id)
                .and_then(|wait| wait.doubt_until)
                .is_some_and(|deadline| deadline <= now)
        });
        if let Some(entry) = expired {
            let temp = entry.temp_id;
            waits.remove(&temp);
            self.changes
                .write(move |conn| interrupted(conn, temp))
                .await?;
            return Ok(Step::Again);
        }
        if !ready {
            let deadline = doubt_deadline(&sending, waits);
            return Ok(deadline.map_or(Step::Idle, Step::Until));
        }
        let mut next_try: Option<Instant> = None;
        // R11: what the last run left on its way goes first.
        let checked = sending
            .iter()
            .find(|entry| is_due(waits, &entry.temp_id, now, &mut next_try));
        if let Some(entry) = checked {
            self.check(session, entry.clone(), lookup, waits).await?;
            return Ok(Step::Again);
        }
        // A send still on its way, waiting to be checked, holds up its chat.
        let mut turns: HashSet<ChatId> = HashSet::new();
        for entry in &sending {
            turns.insert(entry.chat_id.clone());
        }
        for entry in queued {
            // R9: a chat's sends go in queue order.
            if !turns.insert(entry.chat_id.clone())
                || !is_due(waits, &entry.temp_id, now, &mut next_try)
            {
                continue;
            }
            let on = On {
                server: &server,
                session: &session_facts,
                lookup,
            };
            self.send_one(session, on, entry, waits).await?;
            return Ok(Step::Again);
        }
        Ok(next_try.map_or(Step::Idle, Step::Until))
    }

    /// The session's facts and sends, and whether it can send now: it is
    /// `WORKING` and its server's socket is open (R9). Gone when its server
    /// is gone, or its row is and it has no sends to do.
    async fn facts(&self, session: &SessionKey) -> Result<Read, StoreError> {
        let key = session.clone();
        let read = self.changes.store.read(move |conn| {
            // The server's sends went with it.
            let Some(server) = servers::get(conn, key.server)? else {
                return Ok(Read::Gone);
            };
            let entries = |state| {
                outbox::of_session_in_state(conn, &key, state).map(|stored| {
                    stored
                        .into_iter()
                        .map(|stored| stored.entry)
                        .collect::<Vec<_>>()
                })
            };
            let sending = entries(OutboxState::Sending)?;
            let queued = entries(OutboxState::Queued)?;
            let (session, working) = match sessions::get(conn, &key)? {
                Some(row) => (
                    SessionFacts::from_config_json(row.config_json.as_deref()),
                    row.status == SessionStatus::Working,
                ),
                // The session's row went, as after a resync that didn't list
                // it, but not its sends: the worker stays, and they wait for
                // it to come back (review 4, M-B).
                None if sending.is_empty() && queued.is_empty() => return Ok(Read::Gone),
                None => (SessionFacts::default(), false),
            };
            let facts = Facts {
                server: ServerFacts::of(&server),
                session,
                sending,
                queued,
            };
            Ok(Read::Sends {
                facts,
                ready: working,
            })
        });
        let read = read.await?;
        Ok(match read {
            Read::Sends { facts, ready } => Read::Sends {
                facts,
                ready: ready && self.transport.connected(session.server),
            },
            gone @ Read::Gone => gone,
        })
    }

    /// Sends one queued send: first its pre-generated id when it needs one
    /// (R2), then the send, then what came of it (R3, R5 to R8).
    async fn send_one(
        &self,
        session: &SessionKey,
        on: On<'_>,
        entry: OutboxEntry,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
        let On {
            server,
            session: session_facts,
            ..
        } = on;
        let temp = entry.temp_id;
        let Some(payload) = Payload::parse(&entry.payload_json) else {
            self.changes
                .write(move |conn| unreadable(conn, temp))
                .await?;
            return Ok(());
        };
        let wants_id = payload.id.is_none()
            && self
                .caps
                .can(server, Some(session_facts), Action::PregeneratedMessageId)
                == Capability::Yes;
        let mut minted = None;
        if wants_id {
            match self.transport.new_message_id(session).await {
                Ok(id) => minted = Some(id),
                // The send goes without an id only when the server has none
                // (design notes), or refuses the request for this send (a
                // 4xx, review 6): one without could never go again safely.
                // Else it waits and asks again, or fails, never POSTed
                // (review 3, L-7; review 4, L-B).
                Err(error) => {
                    let failure = match IdAnswer::of(&error) {
                        IdAnswer::NoIds => {
                            self.learn_no_ids(session, server).await;
                            return self.send_claimed(session, on, temp, None, waits).await;
                        }
                        IdAnswer::Without => {
                            return self.send_claimed(session, on, temp, None, waits).await;
                        }
                        IdAnswer::NotNow => Failure::NotSent,
                        // Counted as a 429 is, at most three retries, but
                        // in its wait (review 5, L-1).
                        IdAnswer::Trouble => Failure::RateLimited,
                        IdAnswer::Refused(failure) => failure,
                    };
                    return self.id_failed(temp, &error, failure, waits).await;
                }
            }
        }
        self.send_claimed(session, on, temp, minted, waits).await
    }

    /// Takes a queued send for its try, with the id WAHA pre-generated for
    /// it when there is one, and sends it (R2, R3).
    async fn send_claimed(
        &self,
        session: &SessionKey,
        on: On<'_>,
        temp: TempId,
        minted: Option<String>,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
        let claimed = self
            .changes
            .write(move |conn| claim(conn, temp, minted))
            .await?;
        // Cancelled, or sent meanwhile.
        let Some((chat, payload)) = claimed else {
            return Ok(());
        };
        let request = request(chat, payload);
        let with_id = request.id.is_some();
        match self.transport.send_text(session, request).await {
            Ok(message) => {
                waits.remove(&temp);
                self.changes
                    .write(move |conn| confirm(conn, temp, Some(&message)))
                    .await?;
                Ok(())
            }
            Err(error) => {
                let tried = Tried {
                    failure: Failure::of(&error),
                    with_id,
                };
                self.failed(session, on, temp, &error, tried, waits).await
            }
        }
    }

    /// Stores what a failed try means (R5 to R8, R12), and when the send
    /// goes again, or is looked up. A 501 to a send with a pre-generated id
    /// teaches the registry that the server has none (R8).
    ///
    /// A try that may have reached WhatsApp never goes again blindly
    /// (review 2, H1): the send stays `SENDING`, in doubt, and waits the
    /// grace for its echo. Then, with a pre-generated id on a server that can
    /// look it up, it is looked up until its deadline; else it fails as "may
    /// have been sent".
    async fn failed(
        &self,
        session: &SessionKey,
        on: On<'_>,
        temp: TempId,
        error: &RemoteError,
        tried: Tried,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
        let Tried { failure, with_id } = tried;
        let text = state::last_error(error);
        // The kind and status only: never the server's words or the text.
        tracing::debug!(error = %text, "a send failed");
        let network_tries = waits.get(&temp).map_or(0, |wait| wait.network_tries);
        let drop_id = with_id && refuses_ids(error);
        let next = self
            .changes
            .write(move |conn| fail(conn, temp, failure, text, network_tries, drop_id))
            .await?;
        match next {
            Some(Next::Retry { tries }) => {
                let network_tries = if failure == Failure::NotSent {
                    tries
                } else {
                    0
                };
                let until = Instant::now() + self.backoff(tries);
                waits.insert(
                    temp,
                    Wait {
                        until,
                        network_tries,
                        id_troubles: 0,
                        doubt_until: None,
                    },
                );
            }
            // The first lookup waits the grace too: WAHA has the message
            // only once it went, which can be after this client gave up
            // (review 3, M-2). Lookups that fail go on until the deadline.
            Some(Next::Doubt) => {
                let wait = self.doubt(Instant::now(), with_id && on.lookup);
                waits.insert(temp, wait);
            }
            Some(Next::Fail | Next::Sent) | None => {
                waits.remove(&temp);
            }
        }
        // A 501 to a send with an id: the server has no pre-generated ids
        // (R8). A 404 names no missing route here, as every WAHA has
        // `sendText`: it is about the session, the chat or the quote.
        if with_id && refuses_ids(error) {
            self.learn_no_ids(session, on.server).await;
        }
        Ok(())
    }

    /// Stores what a failed `new-message-id` means for a queued send, which
    /// was never POSTed (review 4, L-B; review 5, L-1). Nothing counts in its
    /// attempts, which R6 keeps for its POSTs: the troubles of its id
    /// requests count in its wait, with the same cap as a 429's. So it asks
    /// again after a pause, or fails. `last_error` says that its id request
    /// failed, so no echo is ever taken for it.
    async fn id_failed(
        &self,
        temp: TempId,
        error: &RemoteError,
        failure: Failure,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
        let mut text = state::last_error(error);
        text.push_str(state::AT_ID);
        // The kind and status only: never the server's words or the text.
        tracing::debug!(error = %text, "a send's id request failed");
        let before = waits.get(&temp).copied();
        let network_tries = before.map_or(0, |wait| wait.network_tries);
        let troubles = before.map_or(0, |wait| wait.id_troubles);
        let (troubles, next) = state::after(failure, troubles, network_tries);
        let fails = !matches!(next, Next::Retry { .. });
        let queued = self
            .changes
            .write(move |conn| id_failed(conn, temp, failure, text, fails))
            .await?;
        match next {
            Next::Retry { tries } if queued => {
                let network_tries = if failure == Failure::NotSent {
                    tries
                } else {
                    0
                };
                waits.insert(
                    temp,
                    Wait {
                        until: Instant::now() + self.backoff(tries),
                        network_tries,
                        id_troubles: troubles,
                        doubt_until: None,
                    },
                );
            }
            // Failed, or cancelled meanwhile.
            Next::Retry { .. } | Next::Doubt | Next::Fail | Next::Sent => {
                waits.remove(&temp);
            }
        }
        Ok(())
    }

    /// R11, review 2 H1: asks whether a send on its way, which the last run
    /// left so or whose try may have reached WhatsApp, went out, by its
    /// pre-generated id: in its chat, then in every chat, as WAHA may file it
    /// under the person's other id (review 2, L6). Found, it is `SENT`; not
    /// there (a 404), it goes back in the queue and out again with the same
    /// id while that is at most its third retry, else it fails (R6).
    ///
    /// A 2xx answer that doesn't decode is unclear: `waha-api` reads an
    /// empty body as `null`, so it may be an empty one for a message the
    /// server doesn't have (review 5, L-2). From its chat, every chat is
    /// asked too (review 6, L-1); a 404 there then says nothing for sure,
    /// and it is asked again, as when the server can't be asked now: after a
    /// pause, until the doubt's deadline. Without an id, on a server that
    /// can't look it up (`lookup` is false), or when the lookup fails
    /// otherwise, it fails: it may have gone out. A 404 from a server that
    /// can't look it up would send it twice.
    async fn check(
        &self,
        session: &SessionKey,
        entry: OutboxEntry,
        lookup: bool,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
        let temp = entry.temp_id;
        let id = Payload::parse(&entry.payload_json)
            .and_then(|payload| payload.id)
            .filter(|_| lookup);
        let Some(id) = id else {
            waits.remove(&temp);
            self.changes
                .write(move |conn| interrupted(conn, temp))
                .await?;
            return Ok(());
        };
        let mut found = self.transport.message(session, &entry.chat_id, &id).await;
        let unclear = is_undecodable(&found);
        if unclear || is_not_found(&found) {
            found = self.transport.message_anywhere(session, &id).await;
        }
        match found {
            Ok(message) => {
                waits.remove(&temp);
                self.changes
                    .write(move |conn| confirm(conn, temp, Some(&message)))
                    .await?;
            }
            Err(error) => match (&error, Failure::of(&error)) {
                (RemoteError::Api(waha_api::ApiError::NotFound { .. }), _) if !unclear => {
                    waits.remove(&temp);
                    self.changes
                        .write(move |conn| not_there(conn, temp))
                        .await?;
                }
                // Asked again after a pause, until the doubt's deadline
                // (review 3, M-1). A 2xx that doesn't decode may be an empty
                // answer: never taken as found (review 5, L-2). After one
                // from its chat, a 404 elsewhere is unclear too (review 6,
                // L-1).
                (RemoteError::Api(waha_api::ApiError::NotFound { .. }), _)
                | (
                    _,
                    Failure::NotSent
                    | Failure::MaybeSent
                    | Failure::RateLimited
                    | Failure::Accepted,
                ) => {
                    let now = Instant::now();
                    let before = waits.get(&temp).copied();
                    let tries = before
                        .map_or(0, |wait| wait.network_tries)
                        .saturating_add(1);
                    let deadline = before
                        .and_then(|wait| wait.doubt_until)
                        .unwrap_or(now + state::LOOKUPS);
                    let until = (now + self.backoff(tries)).min(deadline);
                    waits.insert(
                        temp,
                        Wait {
                            until,
                            network_tries: tries,
                            id_troubles: 0,
                            doubt_until: Some(deadline),
                        },
                    );
                }
                _ => {
                    waits.remove(&temp);
                    self.changes
                        .write(move |conn| interrupted(conn, temp))
                        .await?;
                }
            },
        }
        Ok(())
    }

    /// Records that the server has no pre-generated ids (design notes). A
    /// save that fails still holds for this run.
    async fn learn_no_ids(&self, session: &SessionKey, server: &ServerFacts) {
        let learned = SettingsLearnedStore::new(self.changes.store.clone());
        let saved = self
            .caps
            .learn(
                &learned,
                server,
                Action::PregeneratedMessageId,
                Learned::Unsupported,
            )
            .await;
        if let Err(error) = saved {
            let server = session.server;
            tracing::warn!(%server, %error, "that the server has no message ids was not saved");
        }
    }

    /// A doubt that starts `now`: the grace, then, with `lookups`, the time
    /// lookups that fail are tried again (review 3, M-1, M-2).
    fn doubt(&self, now: Instant, lookups: bool) -> Wait {
        let grace = self.grace();
        let lookups = if lookups {
            state::LOOKUPS
        } else {
            Duration::ZERO
        };
        Wait::doubt(now + grace, now + grace + lookups)
    }

    /// The sends of `session` that the last run left on its way, and that
    /// wait for the session to be able to send: their doubt, its grace and
    /// its deadline start only then, so while the session can't send they
    /// stay on their way with no timer (R11; review 5, M-2). Once it is
    /// `ready`, or once they aren't on their way any more, they are
    /// forgotten here.
    fn left_by_the_last_run(
        &self,
        session: &SessionKey,
        sending: &[OutboxEntry],
        ready: bool,
    ) -> HashSet<TempId> {
        let mut recovered = super::lock(&self.recovered);
        let Some(left) = recovered.get_mut(session) else {
            return HashSet::new();
        };
        left.retain(|temp| sending.iter().any(|entry| entry.temp_id == *temp));
        if ready || left.is_empty() {
            recovered.remove(session);
            return HashSet::new();
        }
        left.clone()
    }

    /// The pause before try `tries + 1` (R5).
    fn backoff(&self, tries: u32) -> Duration {
        #[cfg(test)]
        if let Some(pause) = *super::lock(&self.backoff) {
            return pause;
        }
        state::backoff(tries, state::jitter())
    }
}

/// Whether the server can look a message of a chat up by its bare id (R11):
/// only GOWS and NOWEB take a bare id there (research sending §2.3), and
/// only a session whose messages can be read (NOWEB needs its store:
/// [`Action::ChatsApi`]).
fn can_look_up(caps: &crate::caps::Caps, server: &ServerFacts, session: &SessionFacts) -> bool {
    matches!(server.engine, Engine::Gows | Engine::Noweb)
        && caps.can(server, Some(session), Action::ChatsApi) == Capability::Yes
}

/// The earliest deadline of a send in doubt, for a session that can't send
/// now: only a send on its way has one (review 4, L-A).
pub(super) fn doubt_deadline(
    sending: &[OutboxEntry],
    waits: &HashMap<TempId, Wait>,
) -> Option<Instant> {
    sending
        .iter()
        .filter_map(|entry| waits.get(&entry.temp_id)?.doubt_until)
        .min()
}

/// Whether a send's next try is due at `now`. One that waits makes
/// `next_try` no later than its own.
fn is_due(
    waits: &HashMap<TempId, Wait>,
    temp: &TempId,
    now: Instant,
    next_try: &mut Option<Instant>,
) -> bool {
    match waits.get(temp) {
        Some(wait) if wait.until > now => {
            *next_try = Some(next_try.map_or(wait.until, |next| next.min(wait.until)));
            false
        }
        _ => true,
    }
}

/// Where a send goes: what its server and session are known to do, and
/// whether a send of theirs can be looked up by its id.
#[derive(Clone, Copy)]
struct On<'a> {
    server: &'a ServerFacts,
    session: &'a SessionFacts,
    lookup: bool,
}

/// A POST that failed: what it means, and whether it carried a
/// pre-generated id.
#[derive(Clone, Copy)]
struct Tried {
    failure: Failure,
    with_id: bool,
}

/// Whether a lookup said "no such message".
fn is_not_found<T>(found: &Result<T, RemoteError>) -> bool {
    matches!(
        found,
        Err(RemoteError::Api(waha_api::ApiError::NotFound { .. }))
    )
}

/// Whether a lookup's 2xx answer didn't decode, as an empty one doesn't.
fn is_undecodable<T>(found: &Result<T, RemoteError>) -> bool {
    matches!(
        found,
        Err(RemoteError::Api(waha_api::ApiError::Decode { .. }))
    )
}

/// Whether an answer to a send with a pre-generated id says that the server
/// has none: a 501.
fn refuses_ids(error: &RemoteError) -> bool {
    matches!(
        error,
        RemoteError::Api(waha_api::ApiError::Unsupported { .. })
    )
}

/// The request of a send (R2).
fn request(chat: ChatId, payload: Payload) -> SendTextRequest {
    let Payload { text, id, .. } = payload;
    SendTextRequest {
        chat,
        text: text.body,
        reply_to: text
            .reply_to
            .and_then(|reply_to| MessageId::parse(&reply_to).ok())
            .filter(|quoted| !is_temp_id(quoted)),
        mentions: text
            .mentions
            .iter()
            .filter_map(|mention| parse_mention(mention).ok())
            .collect(),
        link_preview: text.link_preview,
        link_preview_high_quality: false,
        id,
    }
}

/// The message a payload names, or `None` when it is gone.
pub(super) fn message_of(
    conn: &WriteConn<'_>,
    pk: MessagePk,
) -> Result<Option<StoredMessage>, StoreError> {
    match messages::get_by_pk(conn, pk) {
        Ok(row) => Ok(Some(row)),
        Err(StoreError::NotFound) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The patch the UI hears of a message that changed.
pub(super) fn patch(conn: &WriteConn<'_>, pk: MessagePk) -> Result<UiEvent, StoreError> {
    Ok(UiEvent::MessagePatch {
        message: messages::get_by_pk(conn, pk)?,
        reactions: reactions::list(conn, pk)?,
    })
}

/// Whether WhatsApp has the message, as far as the outbox knows: one that
/// isn't a send of the outbox, or whose send went out (`SENT`; a send that
/// went is forgotten at the next start). One with the app's own id has none
/// WAHA knows.
fn went_out(conn: &WriteConn<'_>, row: &StoredMessage) -> Result<bool, StoreError> {
    if is_temp_id(&row.message.id) {
        return Ok(false);
    }
    let send = row
        .message
        .temp_id
        .as_deref()
        .and_then(|temp| temp.parse::<TempId>().ok());
    let Some(temp) = send else {
        return Ok(true);
    };
    Ok(outbox::get(conn, &temp)?.is_none_or(|send| send.entry.state == OutboxState::Sent))
}

/// A send taken for its try: the chat it goes to, and what it holds.
type Claimed = (ChatId, Payload);

/// Takes a queued send for its try: keeps the id WAHA pre-generated for it,
/// which its message takes as its id too (R2), and marks it `SENDING`.
/// `None` when it isn't queued any more.
fn claim(
    conn: &WriteConn<'_>,
    temp: TempId,
    minted: Option<String>,
) -> Result<(Option<Claimed>, Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok((None, Vec::new()));
    };
    let mut entry = stored.entry;
    let Some(mut payload) = Payload::parse(&entry.payload_json) else {
        return Ok((None, Vec::new()));
    };
    if entry.state != OutboxState::Queued {
        return Ok((None, Vec::new()));
    }
    let mut events = Vec::new();
    // A quoted send of the outbox goes by the id WAHA gave it, once it went
    // out; else the quote stays behind (review M1).
    if let Some(pk) = payload.text.reply_pk {
        payload.text.reply_to = match message_of(conn, pk)? {
            Some(row) if went_out(conn, &row)? => Some(row.message.id.canonical_string()),
            _ => None,
        };
        entry.payload_json = payload.to_json();
    }
    if let Some(id) = minted.filter(|_| payload.id.is_none()) {
        if let Some(row) = message_of(conn, payload.message_pk)? {
            let named = MessageId::parse(&format!("true_{}_{id}", row.message.chat_id)).ok();
            // An id that can't name a message, or names another stored one,
            // stays the send's only.
            if let Some(named) = named
                && messages::get(conn, &entry.session, &named)?.is_none()
            {
                messages::set_id(conn, row.pk, &named)?;
                events.push(patch(conn, row.pk)?);
            }
        }
        payload.id = Some(id);
        entry.payload_json = payload.to_json();
    }
    entry.state = OutboxState::Sending;
    outbox::update(conn, &entry)?;
    Ok((Some((entry.chat_id, payload)), events))
}

/// WAHA took the send (R3): its message takes the id WAHA names it by, in
/// place, its ack goes up to `SERVER`, and the send is `SENT`. When the
/// message is stored already under that id as a row of its own, that row
/// stays and the send's goes: it is never there twice. With no message, as
/// for an answer whose body didn't fit, the send is `SENT`, and its echo
/// names the message (R4). A send that is `SENT` under a name already keeps
/// its row as it is, but for the ack (review 2, M1).
pub(super) fn confirm(
    conn: &WriteConn<'_>,
    temp: TempId,
    message: Option<&WaMessage>,
) -> Result<((), Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok(((), Vec::new()));
    };
    let mut entry = stored.entry;
    let mut events = Vec::new();
    let Some(mut payload) = Payload::parse(&entry.payload_json) else {
        entry.state = OutboxState::Sent;
        outbox::update(conn, &entry)?;
        return Ok(((), events));
    };
    let named = message.and_then(full_id);
    let Some(row) = message_of(conn, payload.message_pk)? else {
        entry.state = OutboxState::Sent;
        entry.server_msg_id = named.map(|id| id.canonical_string());
        outbox::update(conn, &entry)?;
        return Ok(((), events));
    };
    let mut pk = row.pk;
    // A send WAHA named already keeps its row and its name; so does a row
    // that has WAHA's id for it, in another form. Only the app's own id,
    // or the pre-generated one, gives way to WAHA's (review 2, M1): a second
    // delivery never renames or deletes the first.
    let named_before = entry.state == OutboxState::Sent && entry.server_msg_id.is_some();
    let ours = is_temp_id(&row.message.id) || payload.id.as_deref() == Some(row.message.id.bare());
    if let Some(named) = named.as_ref().filter(|_| !named_before) {
        if ours && row.message.id.bare() != named.bare() {
            match messages::get(conn, &entry.session, named)? {
                Some(other) => {
                    let text = temp.to_string();
                    messages::set_temp_id(conn, &entry.session, named, Some(&text))?;
                    messages::delete(conn, pk)?;
                    let chat = ChatRef {
                        session: entry.session.clone(),
                        chat_id: row.message.chat_id.clone(),
                    };
                    events.extend(forget_last(conn, &chat, pk)?);
                    events.push(UiEvent::MessageRemoved { chat, pk });
                    pk = other.pk;
                    payload.message_pk = pk;
                    entry.payload_json = payload.to_json();
                }
                None => messages::set_id(conn, pk, named)?,
            }
        }
        entry.server_msg_id = Some(named.canonical_string());
    }
    let ack = message
        .and_then(|message| message.ack)
        .map_or(Ack::Server, |ack| Ack::Server.merge(ack));
    messages::set_ack(conn, pk, ack)?;
    entry.state = OutboxState::Sent;
    entry.last_error = None;
    outbox::update(conn, &entry)?;
    events.push(patch(conn, pk)?);
    Ok(((), events))
}

/// Stores what a failed try means, and returns what comes next. `None` when
/// the send is gone, or its echo confirmed it meanwhile: then the failure
/// changes nothing. With `drop_id`, the send forgets its pre-generated id,
/// which the server refused.
fn fail(
    conn: &WriteConn<'_>,
    temp: TempId,
    failure: Failure,
    text: String,
    network_tries: u32,
    drop_id: bool,
) -> Result<(Option<Next>, Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok((None, Vec::new()));
    };
    let mut entry = stored.entry;
    if entry.state == OutboxState::Sent {
        return Ok((None, Vec::new()));
    }
    // The server refused the pre-generated id: a retry goes without it.
    if drop_id && let Some(mut payload) = Payload::parse(&entry.payload_json) {
        payload.id = None;
        entry.payload_json = payload.to_json();
    }
    let (attempts, next) = state::after(failure, entry.attempts, network_tries);
    entry.attempts = attempts;
    let mut events = Vec::new();
    match next {
        Next::Sent => {
            let ((), told) = confirm(conn, temp, None)?;
            return Ok((Some(next), told));
        }
        Next::Retry { .. } => {
            entry.state = OutboxState::Queued;
            entry.last_error = Some(text);
            outbox::update(conn, &entry)?;
        }
        // It may have gone out: it stays on its way, to be looked up or to
        // wait for its echo (review 2, H1).
        Next::Doubt => {
            entry.last_error = Some(text);
            outbox::update(conn, &entry)?;
        }
        Next::Fail => events.extend(fail_for_good(conn, &mut entry, failure, text)?),
    }
    Ok((Some(next), events))
}

/// Stores what a failed `new-message-id` means for a queued send: it stays
/// queued with `text` as its `last_error`, or, with `fails`, fails. Its
/// attempts stay as they are (review 5, L-1). `false` when it isn't queued
/// any more: it was cancelled meanwhile.
fn id_failed(
    conn: &WriteConn<'_>,
    temp: TempId,
    failure: Failure,
    text: String,
    fails: bool,
) -> Result<(bool, Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok((false, Vec::new()));
    };
    let mut entry = stored.entry;
    if entry.state != OutboxState::Queued {
        return Ok((false, Vec::new()));
    }
    if fails {
        let events = fail_for_good(conn, &mut entry, failure, text)?;
        return Ok((true, events));
    }
    entry.last_error = Some(text);
    outbox::update(conn, &entry)?;
    Ok((true, Vec::new()))
}

/// The send fails with `text`, and its message goes to `ERROR` (R6). A
/// restriction tells the UI when it ends (R7).
fn fail_for_good(
    conn: &WriteConn<'_>,
    entry: &mut OutboxEntry,
    failure: Failure,
    text: String,
) -> Result<Vec<UiEvent>, StoreError> {
    entry.state = OutboxState::Failed;
    entry.last_error = Some(text);
    outbox::update(conn, entry)?;
    let mut events: Vec<UiEvent> = mark_failed(conn, entry)?.into_iter().collect();
    if let Failure::Restricted(restriction) = failure {
        let resets_at = resets_at(conn, &entry.session, restriction)?;
        events.push(UiEvent::SendRestricted {
            session: entry.session.clone(),
            restriction,
            resets_at,
        });
    }
    Ok(events)
}

/// A failed send's message goes to `ERROR` (R6).
fn mark_failed(conn: &WriteConn<'_>, entry: &OutboxEntry) -> Result<Option<UiEvent>, StoreError> {
    let Some(payload) = Payload::parse(&entry.payload_json) else {
        return Ok(None);
    };
    let Some(row) = message_of(conn, payload.message_pk)? else {
        return Ok(None);
    };
    if messages::set_ack(conn, row.pk, Ack::Error)? {
        return Ok(Some(patch(conn, row.pk)?));
    }
    Ok(None)
}

/// When the restriction ends, as the session's stored data says (R7, design notes).
fn resets_at(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    restriction: Restriction,
) -> Result<Option<i64>, StoreError> {
    let Some(row) = sessions::get(conn, session)? else {
        return Ok(None);
    };
    let (timelock, capping) = crate::sessions::stored_restrictions(&row);
    Ok(match restriction {
        Restriction::ReachoutTimelock => timelock.and_then(|lock| lock.time_enforcement_ends),
        Restriction::MessageCapping => capping.and_then(|capping| capping.cycle_end),
    })
}

/// R11: a send that was on its way and may have gone out fails, with a
/// message that says so.
pub(super) fn interrupted(
    conn: &WriteConn<'_>,
    temp: TempId,
) -> Result<((), Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok(((), Vec::new()));
    };
    let mut entry = stored.entry;
    if entry.state != OutboxState::Sending {
        return Ok(((), Vec::new()));
    }
    entry.state = OutboxState::Failed;
    entry.last_error = Some(MAY_HAVE_BEEN_SENT.to_owned());
    outbox::update(conn, &entry)?;
    let events = mark_failed(conn, &entry)?.into_iter().collect();
    Ok(((), events))
}

/// R11, review 2 H1: a send on its way that a lookup didn't find didn't go
/// out. It goes back in the queue while it may go again (R6); else it fails,
/// with the error of its last try.
fn not_there(conn: &WriteConn<'_>, temp: TempId) -> Result<((), Vec<UiEvent>), StoreError> {
    let Some(stored) = outbox::get(conn, &temp)? else {
        return Ok(((), Vec::new()));
    };
    let mut entry = stored.entry;
    if entry.state != OutboxState::Sending {
        return Ok(((), Vec::new()));
    }
    if state::may_go_again(entry.attempts) {
        entry.state = OutboxState::Queued;
        outbox::update(conn, &entry)?;
        return Ok(((), Vec::new()));
    }
    entry.state = OutboxState::Failed;
    outbox::update(conn, &entry)?;
    let events = mark_failed(conn, &entry)?.into_iter().collect();
    Ok(((), events))
}

/// A send whose payload this build can't read fails.
fn unreadable(conn: &WriteConn<'_>, temp: TempId) -> Result<((), Vec<UiEvent>), StoreError> {
    if let Some(stored) = outbox::get(conn, &temp)? {
        let entry = OutboxEntry {
            state: OutboxState::Failed,
            last_error: Some("kind=unreadable".to_owned()),
            ..stored.entry
        };
        outbox::update(conn, &entry)?;
    }
    Ok(((), Vec::new()))
}
