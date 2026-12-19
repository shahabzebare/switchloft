//! Starting, stopping, restarting, logging out and deleting a session (spec
//! M2-02; Plan §4.9 `sessions`; research sessions §2.3).
//!
//! [`action`] asks [`Caps`](crate::caps::Caps) first, and sends nothing when
//! the answer is No (R5). A server older than 2024.9.1 starts and stops
//! through the deprecated routes of `waha_api`'s compat module, and has no
//! other action (R3). The core never sends `POST /api/sessions/logout` or
//! `logout: true`: on WAHA both **delete** the session (R4; research sessions
//! §3.1).
//!
//! The request itself runs in the task behind the server's socket
//! ([`LiveSessions`](super::LiveSessions)), which stores the answer in order
//! with the events (R7, R8). A 403 teaches the registry that the server's key
//! may not do the action (R6). The action is recorded as started once that
//! task has the request, and only then (R9).

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use switchloft_store::StoreError;
use waha_api::ApiError;
use waha_types::SessionKey;

use super::Call;
use crate::caps::{Action, Capability, Reason};
use crate::servers::Servers;

/// What the user can do to a session (R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionAction {
    /// Start it. Starting a started session does nothing.
    Start,
    /// Stop it, keeping its login and config.
    Stop,
    /// Stop it if it runs, then start it.
    Restart,
    /// Remove its login, keeping its config. A running session starts again
    /// from scratch and asks for a new QR code (research sessions §10, item
    /// 21).
    Logout {
        /// Also delete what the session's apps stored. From WAHA 2026.8.2.
        purge_apps: bool,
    },
    /// Delete it on the server, with its login and config. It can't be
    /// undone (research sessions §10, item 22). The chats stored here stay
    /// with the server (spec M1-15b).
    Delete,
}

/// An action the core started on a session, and when (R9): for the
/// notifications (#57) and the pairing dialog (#52).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartedAction {
    /// The action.
    pub action: SessionAction,
    /// When its request was handed to the task that sends it at once, by
    /// this computer's clock, in Unix **milliseconds**.
    pub at_ms: i64,
}

/// Why [`action`] didn't do it.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ActionError {
    /// No such server, or the session isn't stored. Nothing was sent.
    #[error("no such session")]
    UnknownSession,
    /// The server, its engine, its version or its key can't do it (R5).
    /// Nothing was sent.
    #[error("this can't be done here: {0}")]
    NotAllowed(Reason),
    /// The server answered 403: its API key may not do it, for example a key
    /// without the `control` or `delete` scope (R6). The next try is
    /// [`ActionError::NotAllowed`], with nothing sent.
    #[error("the API key may not do this")]
    Forbidden(ApiError),
    /// The server has no running connection: its key is missing or can't be
    /// read, and nothing was sent or recorded (R9). Or it was changed or
    /// removed while the request was out: then the server may have done it
    /// all the same, and the action is recorded as started.
    #[error("the server isn't connected")]
    NoConnection,
    /// The request failed in another way.
    #[error(transparent)]
    Api(ApiError),
    /// The database couldn't be read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// The last action started on each session (R9). In memory only.
#[derive(Debug, Default)]
pub(crate) struct ActionLog {
    started: Mutex<HashMap<SessionKey, StartedAction>>,
}

impl ActionLog {
    /// Records that `action` starts now on `session`.
    pub(crate) fn record(&self, session: &SessionKey, action: SessionAction) {
        let started = StartedAction {
            action,
            at_ms: now_ms(),
        };
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(session.clone(), started);
    }

    /// The last action started on `session`, if any.
    pub(crate) fn last(&self, session: &SessionKey) -> Option<StartedAction> {
        self.started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(session)
            .copied()
    }
}

/// Now, in Unix milliseconds. 0 for a clock before 1970.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

/// Does `action` to `session` (R1, R2): asks the registry, sends the request
/// through the session's server, and returns once the answer is stored.
///
/// # Errors
///
/// [`ActionError`]. The first three send nothing.
pub(crate) async fn action(
    servers: &Servers,
    session: &SessionKey,
    action: SessionAction,
) -> Result<(), ActionError> {
    let (server, facts) = servers
        .facts(session.clone())
        .await?
        .ok_or(ActionError::UnknownSession)?;
    let caps = servers.caps();
    for &needed in needs(action) {
        if let Capability::No(reason) = caps.can(&server, Some(&facts), needed) {
            return Err(ActionError::NotAllowed(reason));
        }
    }
    let routes = caps.can(&server, Some(&facts), Action::LifecycleRoutes);
    let call = Call::of(action, &routes);
    match servers.call(session, action, call).await {
        None => Err(ActionError::NoConnection),
        Some(Ok(())) => Ok(()),
        Some(Err(error @ ApiError::Forbidden { .. })) => Err(ActionError::Forbidden(error)),
        Some(Err(error)) => Err(ActionError::Api(error)),
    }
}

/// What the registry must allow for `action` (R5).
fn needs(action: SessionAction) -> &'static [Action] {
    match action {
        SessionAction::Start => &[Action::StartSession],
        SessionAction::Stop => &[Action::StopSession],
        SessionAction::Restart => &[Action::RestartSession],
        SessionAction::Logout { purge_apps: false } => &[Action::LogoutSession],
        SessionAction::Logout { purge_apps: true } => {
            &[Action::LogoutSession, Action::LogoutPurgeApps]
        }
        SessionAction::Delete => &[Action::DeleteSession],
    }
}
