//! The lifecycle requests, as the task behind a server's socket sends them,
//! and what their answers do to the `sessions` table (spec M2-02, R2, R7 and
//! R8).

use switchloft_store::repo::{accounts, sessions};
use switchloft_store::{StoreError, WriteConn};
use tokio::sync::oneshot;
use tracing::Instrument;
use waha_api::{ApiError, SessionDto, WahaClient};
use waha_types::SessionKey;

use super::actions::SessionAction;
use super::resync::set_config;
use super::{LiveSessions, history, new_row};
use crate::caps::{self, Capability};
use crate::events::{SessionView, UiEvent};

/// One lifecycle request (R2, R3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    /// `POST /api/sessions/{name}/start`.
    Start,
    /// `POST /api/sessions/{name}/stop`.
    Stop,
    /// `POST /api/sessions/start {name}`, on a server before 2024.9.1.
    CompatStart,
    /// `POST /api/sessions/stop {name, logout: false}`, on a server before
    /// 2024.9.1.
    CompatStop,
    /// `POST /api/sessions/{name}/restart`.
    Restart,
    /// `POST /api/sessions/{name}/logout`, with `{"apps":{"purge":true}}`
    /// only to purge the apps' data.
    Logout {
        /// Whether to purge the apps' data.
        purge_apps: bool,
    },
    /// `DELETE /api/sessions/{name}`.
    Delete,
}

impl Call {
    /// The request for `action`, on a server for which the registry answers
    /// `routes` to [`caps::Action::LifecycleRoutes`].
    ///
    /// Only a definite No takes the deprecated routes: a server whose
    /// version isn't known is most likely a newer one.
    pub(crate) fn of(action: SessionAction, routes: &Capability) -> Self {
        let has_routes = !matches!(routes, Capability::No(_));
        match action {
            SessionAction::Start if has_routes => Call::Start,
            SessionAction::Start => Call::CompatStart,
            SessionAction::Stop if has_routes => Call::Stop,
            SessionAction::Stop => Call::CompatStop,
            SessionAction::Restart => Call::Restart,
            SessionAction::Logout { purge_apps } => Call::Logout { purge_apps },
            SessionAction::Delete => Call::Delete,
        }
    }

    /// The registry's action for it: the one a 403 forbids (R6).
    pub(crate) fn action(self) -> caps::Action {
        match self {
            Call::Start | Call::CompatStart => caps::Action::StartSession,
            Call::Stop | Call::CompatStop => caps::Action::StopSession,
            Call::Restart => caps::Action::RestartSession,
            Call::Logout { .. } => caps::Action::LogoutSession,
            Call::Delete => caps::Action::DeleteSession,
        }
    }

    /// Sends the request for the session `name`.
    async fn send(self, client: &WahaClient, name: &str) -> Result<Answer, ApiError> {
        let session = match self {
            Call::Start => client.start(name).await?,
            Call::Stop => client.stop(name).await?,
            Call::Restart => client.restart(name).await?,
            Call::Logout { purge_apps } => client.logout(name, purge_apps).await?,
            Call::CompatStart => return client.compat_start(name).await.map(|()| Answer::Sent),
            Call::CompatStop => return client.compat_stop(name).await.map(|()| Answer::Sent),
            Call::Delete => return client.delete_session(name).await.map(|()| Answer::Deleted),
        };
        Ok(Answer::Session(Box::new(session)))
    }
}

/// Where the outcome of a request goes: the caller of
/// [`action`](super::action), if it still waits.
pub(crate) type Reply = oneshot::Sender<Result<(), ApiError>>;

/// A request for the task behind the server's socket.
pub(crate) struct CallRequest {
    /// The session's name.
    pub(crate) name: String,
    /// The request.
    pub(crate) call: Call,
    /// Where the outcome goes.
    pub(crate) reply: Reply,
}

/// A request that is done, with its answer.
pub(crate) struct Called {
    pub(super) request: CallRequest,
    /// What had come about the session when the socket's task took it,
    /// before it was sent ([`LiveSessions::heard`]).
    pub(super) heard: Heard,
    pub(super) answer: Result<Answer, ApiError>,
}

/// What has come about one session, counted, so that the answer to a
/// lifecycle request can tell what came after the request was sent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Heard {
    /// Its `session.status` events.
    statuses: u64,
    /// The answers to a Delete of it that were stored (R8).
    deletes: u64,
}

/// What a request that worked brought back.
pub(super) enum Answer {
    /// The session as the call left it: `201 SessionDTO`. Boxed: a config
    /// is large, and the other answers are nothing.
    Session(Box<SessionDto>),
    /// Nothing to store: the deprecated routes.
    Sent,
    /// The session is gone.
    Deleted,
}

impl LiveSessions {
    /// The request, to send in a task of its own, so that the socket is read
    /// in the meantime. The task's output goes to
    /// [`LiveSessions::finish_call`].
    pub(crate) fn call(&self, request: CallRequest) -> impl Future<Output = Called> + use<> {
        let heard = self.heard(&request.name);
        let client = self.client.clone();
        let span =
            tracing::info_span!("session_action", server = %self.server, call = ?request.call);
        async move {
            let answer = request.call.send(&client, &request.name).await;
            Called {
                request,
                heard,
                answer,
            }
        }
        .instrument(span)
    }

    /// Stores what a request brought back (R7, R8), and returns it with
    /// where it goes.
    ///
    /// A store that fails is logged, and the outcome is still the server's:
    /// it did the action, and the next resync stores what came of it.
    pub(crate) async fn finish_call(
        &mut self,
        called: Called,
    ) -> (Call, Reply, Result<(), ApiError>) {
        let Called {
            request,
            heard,
            answer,
        } = called;
        let CallRequest { name, call, reply } = request;
        let outcome = match answer {
            Ok(Answer::Session(session)) => {
                self.store_answer(name, heard, *session).await;
                Ok(())
            }
            Ok(Answer::Deleted) => {
                self.store_deleted(name).await;
                Ok(())
            }
            Ok(Answer::Sent) => Ok(()),
            Err(error) => Err(error),
        };
        (call, reply, outcome)
    }

    /// What has come about the session `name` so far.
    pub(super) fn heard(&self, name: &str) -> Heard {
        self.heard.get(name).copied().unwrap_or_default()
    }

    /// Counts a status of the session `name`.
    pub(super) fn hear(&mut self, name: &str) {
        let heard = self.heard.entry(name.to_owned()).or_default();
        heard.statuses = heard.statuses.wrapping_add(1);
    }

    /// Stores the session as a call left it (R7): its config, and its status
    /// unless a status of it came after the request was sent, which is at
    /// least as new. Then the UI hears a `SessionUpsert`. The answer has no
    /// `me`, so the account stays as it is.
    ///
    /// The answer shows that the session is there, as an event does: an
    /// empty list in flight isn't the last word, a STOPPED for it counts
    /// again, and the mark of an empty list goes (spec M1-15b, R1 and R3).
    ///
    /// An answer changes nothing when a Delete of the session was stored
    /// after the socket's task took its request (R8). The answers come in
    /// any order, and the server may have done the request first and the
    /// Delete after it: the answer is older than the Delete's, and the
    /// session stays gone.
    async fn store_answer(&mut self, name: String, sent: Heard, session: SessionDto) {
        let heard = self.heard(&name);
        if heard.deletes != sent.deletes {
            tracing::debug!(server = %self.server, "an answer older than a delete was dropped");
            return;
        }
        let is_newest = heard.statuses == sent.statuses;
        if is_newest {
            // They came before the request was sent: the answer is newer.
            self.waiting.retain(|report| report.key.name != name);
        }
        self.removed.remove(&name);
        self.shown().await;
        let key = self.key(name);
        let now_ms = is_newest.then(|| self.now_ms());
        let stored = self
            .write(move |conn| Ok(((), vec![answered(conn, key, session, now_ms)?])))
            .await;
        if let Err(error) = stored {
            tracing::warn!(server = %self.server, %error, "a session's answer was not stored");
        }
    }

    /// Deletes the row of a session the server deleted (R8), and with it
    /// every row stored for it (spec M2-03, R5): its status history, chats,
    /// messages and the rest, those of its earlier accounts, kept apart
    /// (spec M1-15b, R2), and the accounts themselves. In the same write, the
    /// UI hears `SessionRemoved`, once: a session that is gone already, as
    /// after a list that removed it, was told then. Its rows go all the same.
    ///
    /// The mark of an empty list stays as it was. A status that waits for
    /// a resync, or a STOPPED that comes late, doesn't bring the session back
    /// (spec M1-15b, R3); a list that is on its way leaves it out too, and so
    /// does the answer to a request that was sent before this is stored.
    ///
    /// What the last events named as the session's account is forgotten
    /// too: its pair of ids goes with the aliases. An event that names it
    /// stores it again only once something has brought the session back
    /// (spec M2-03b).
    ///
    /// The same write marks the session as deleted (spec M2-03b, R1): an
    /// event that was on its way, on the socket or in ingest's window, stores
    /// nothing under the name. A status or a list entry that brings the
    /// session back clears the mark, and so do removing the server and the
    /// app's next start.
    async fn store_deleted(&mut self, name: String) {
        let heard = self.heard.entry(name.clone()).or_default();
        heard.deletes = heard.deletes.wrapping_add(1);
        self.waiting.retain(|report| report.key.name != name);
        self.removed.insert(name.clone());
        self.accounts.remove(&name);
        let key = self.key(name);
        let now_ms = self.now_ms();
        let deleted = self
            .write(move |conn| Ok(((), forget_session(conn, key, now_ms)?.into_iter().collect())))
            .await;
        if let Err(error) = deleted {
            tracing::warn!(server = %self.server, %error, "a deleted session's row was not deleted");
        }
    }
}

/// The write that stores the answer to a Delete of the session (R8; see
/// [`LiveSessions::store_deleted`]): the session's row and every row under
/// its name go, and the session is marked as deleted at `now_ms`, by this
/// computer's clock (spec M2-03b). Returns the `SessionRemoved` for the UI
/// when the session had a row.
pub(crate) fn forget_session(
    conn: &WriteConn<'_>,
    key: SessionKey,
    now_ms: i64,
) -> Result<Option<UiEvent>, StoreError> {
    let is_deleted = sessions::delete(conn, &key)?;
    accounts::forget(conn, &key)?;
    sessions::mark_deleted(conn, &key, now_ms)?;
    Ok(is_deleted.then_some(UiEvent::SessionRemoved { session: key }))
}

/// Stores the session as an answer has it, and returns the `SessionUpsert`
/// for it. With `now_ms`, the answer is the newest word on the status: its
/// status counts, and a new one goes into the session's history at that
/// time, this computer's clock (spec M2-03, R3). Without, the stored status
/// stays. A new status comes without its data and time, as from a list.
fn answered(
    conn: &WriteConn<'_>,
    key: SessionKey,
    session: SessionDto,
    now_ms: Option<i64>,
) -> Result<UiEvent, StoreError> {
    let stored = sessions::get(conn, &key)?;
    let mut row = match &stored {
        Some(stored) => stored.clone(),
        None => new_row(conn, key.clone(), session.status.clone())?,
    };
    let is_new_status = stored
        .as_ref()
        .is_none_or(|stored| stored.status != session.status);
    if now_ms.is_some() && row.status != session.status {
        row.status = session.status;
        row.status_data_json = None;
        row.status_at = None;
    }
    set_config(&mut row, session.config.as_ref());
    if stored.as_ref() != Some(&row) {
        sessions::upsert(conn, &row)?;
    }
    if let Some(now_ms) = now_ms.filter(|_| is_new_status) {
        history::record_local(conn, &key, &row.status, None, now_ms)?;
    }
    let session = SessionView::read(conn, &row)?;
    Ok(UiEvent::SessionUpsert { session })
}
