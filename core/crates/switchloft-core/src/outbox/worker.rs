//! One worker per session (spec M4-01, R2 to R9, R11; Plan §2, principle 7).
//!
//! It waits for a wake-up, then takes one step at a time until there is
//! nothing to do now: each step reads the session and its sends again, so a
//! send that was cancelled, retried or confirmed meanwhile is seen as it is.
//! A step does nothing while the session isn't `WORKING` or its server's
//! socket is closed (R9). Otherwise it checks a send that the last run left
//! on its way (R11), else sends the first queued send of a chat whose turn
//! it is: each chat's sends go in queue order, and a send that waits for its
//! next try holds up its own chat only. The worker's only timer is the pause
//! of such a send.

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

use super::state::{self, Failure, MAY_HAVE_BEEN_SENT, Next};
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
}

/// A send that waits for its next try.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wait {
    until: Instant,
    /// How many network errors in a row it had (R5).
    network_tries: u32,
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
    loop {
        let seen = wanted.load(Ordering::Acquire);
        let step = {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            shared.step(&session, &mut waits).await
        };
        match step {
            Step::Again => {}
            Step::Idle => {
                settled.send_replace(seen);
                wake.notified().await;
            }
            Step::Until(at) => {
                settled.send_replace(seen);
                tokio::select! {
                    () = wake.notified() => {}
                    () = tokio::time::sleep_until(at) => {}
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

impl Shared {
    /// One step of the session's worker. A database that fails leaves the
    /// sends as they are, until the next wake-up.
    pub(super) async fn step(
        &self,
        session: &SessionKey,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Step {
        match self.try_step(session, waits).await {
            Ok(step) => step,
            Err(error) => {
                let server = session.server;
                tracing::warn!(%server, %error, "the outbox couldn't go on");
                Step::Idle
            }
        }
    }

    async fn try_step(
        &self,
        session: &SessionKey,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<Step, StoreError> {
        let Some(facts) = self.facts(session).await? else {
            return Ok(Step::Idle);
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
        let mut next_try: Option<Instant> = None;
        // R11: what the last run left on its way goes first.
        let checked = sending
            .iter()
            .find(|entry| is_due(waits, &entry.temp_id, now, &mut next_try));
        if let Some(entry) = checked {
            let lookup = can_look_up(&self.caps, &server, &session_facts);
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
            self.send_one(session, &server, &session_facts, entry, waits)
                .await?;
            return Ok(Step::Again);
        }
        Ok(next_try.map_or(Step::Idle, Step::Until))
    }

    /// The session's facts and sends, or `None` when it can't send now: it
    /// isn't stored, isn't `WORKING`, or its server's socket is closed (R9).
    async fn facts(&self, session: &SessionKey) -> Result<Option<Facts>, StoreError> {
        if !self.transport.connected(session.server) {
            return Ok(None);
        }
        let key = session.clone();
        let read = self.changes.store.read(move |conn| {
            let row = sessions::get(conn, &key)?;
            let server = servers::get(conn, key.server)?;
            let (Some(row), Some(server)) = (row, server) else {
                return Ok(None);
            };
            if row.status != SessionStatus::Working {
                return Ok(None);
            }
            let entries = |state| {
                outbox::of_session_in_state(conn, &key, state).map(|stored| {
                    stored
                        .into_iter()
                        .map(|stored| stored.entry)
                        .collect::<Vec<_>>()
                })
            };
            Ok(Some(Facts {
                server: ServerFacts::of(&server),
                session: SessionFacts::from_config_json(row.config_json.as_deref()),
                sending: entries(OutboxState::Sending)?,
                queued: entries(OutboxState::Queued)?,
            }))
        });
        read.await
    }

    /// Sends one queued send: first its pre-generated id when it needs one
    /// (R2), then the send, then what came of it (R3, R5 to R8).
    async fn send_one(
        &self,
        session: &SessionKey,
        server: &ServerFacts,
        session_facts: &SessionFacts,
        entry: OutboxEntry,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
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
                Err(error) => match Failure::of(&error) {
                    // The server has none; this send goes without (design notes).
                    Failure::Unsupported => self.learn_no_ids(session, server).await,
                    // R5: the server can't be reached; the send waits.
                    Failure::Network => {
                        return self
                            .failed(session, server, temp, &error, false, waits)
                            .await;
                    }
                    // Anything else: the id is optional, the send goes without.
                    _ => {}
                },
            }
        }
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
                self.failed(session, server, temp, &error, with_id, waits)
                    .await
            }
        }
    }

    /// Stores what a failed try means (R5 to R8, R12), and when the send
    /// goes again. A 404 or 501 to a send with a pre-generated id teaches
    /// the registry that the server has none (R8).
    async fn failed(
        &self,
        session: &SessionKey,
        server: &ServerFacts,
        temp: TempId,
        error: &RemoteError,
        with_id: bool,
        waits: &mut HashMap<TempId, Wait>,
    ) -> Result<(), StoreError> {
        let failure = Failure::of(error);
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
                let network_tries = if failure == Failure::Network {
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
                    },
                );
            }
            Some(Next::Fail | Next::Sent) | None => {
                waits.remove(&temp);
            }
        }
        // A 501 to a send with an id: the server has no pre-generated ids
        // (R8). A 404 names no missing route here, as every WAHA has
        // `sendText`: it is about the session, the chat or the quote.
        if with_id && refuses_ids(error) {
            self.learn_no_ids(session, server).await;
        }
        Ok(())
    }

    /// R11: asks whether a send the last run left on its way went out, by
    /// its pre-generated id. Found, it is `SENT`; not there (404), it goes
    /// back in the queue and out again with the same id. A server that
    /// can't be asked now is asked again after a pause. Without an id, on a
    /// server that can't look it up (`lookup` is false), or when the lookup
    /// fails otherwise, it fails: it may have gone out. A 404 from a server
    /// that can't look it up would send it twice.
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
            self.changes
                .write(move |conn| interrupted(conn, temp))
                .await?;
            return Ok(());
        };
        match self.transport.message(session, &entry.chat_id, &id).await {
            Ok(message) => {
                waits.remove(&temp);
                self.changes
                    .write(move |conn| confirm(conn, temp, Some(&message)))
                    .await?;
            }
            Err(error) => match (&error, Failure::of(&error)) {
                (RemoteError::Api(waha_api::ApiError::NotFound { .. }), _) => {
                    waits.remove(&temp);
                    self.changes.write(move |conn| requeue(conn, temp)).await?;
                }
                (_, Failure::Network | Failure::Retryable) => {
                    let tries = waits
                        .get(&temp)
                        .map_or(0, |wait| wait.network_tries)
                        .saturating_add(1);
                    let until = Instant::now() + self.backoff(tries);
                    waits.insert(
                        temp,
                        Wait {
                            until,
                            network_tries: tries,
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
/// names the message (R4).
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
    if let Some(named) = &named {
        if row.message.id != *named {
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
        Next::Fail => {
            entry.state = OutboxState::Failed;
            entry.last_error = Some(text);
            outbox::update(conn, &entry)?;
            events.extend(mark_failed(conn, &entry)?);
            if let Failure::Restricted(restriction) = failure {
                let resets_at = resets_at(conn, &entry.session, restriction)?;
                events.push(UiEvent::SendRestricted {
                    session: entry.session.clone(),
                    restriction,
                    resets_at,
                });
            }
        }
    }
    Ok((Some(next), events))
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

/// R11: a send that was on its way and didn't go out goes back in the queue.
fn requeue(conn: &WriteConn<'_>, temp: TempId) -> Result<((), Vec<UiEvent>), StoreError> {
    if let Some(stored) = outbox::get(conn, &temp)?
        && stored.entry.state == OutboxState::Sending
    {
        let entry = OutboxEntry {
            state: OutboxState::Queued,
            ..stored.entry
        };
        outbox::update(conn, &entry)?;
    }
    Ok(((), Vec::new()))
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
