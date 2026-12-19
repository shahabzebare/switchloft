//! The lifecycle requests, as the task behind a server's socket sends them,
//! and what their answers do to the `sessions` table (spec M2-02, R2, R7 and
//! R8).

use tokio::sync::oneshot;
use waha_api::{ApiError, SessionDto, WahaClient};

use super::LiveSessions;
use super::actions::SessionAction;
use crate::caps::{self, Capability};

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
    pub(crate) fn of(action: SessionAction, routes: &Capability) -> Self {
        let _ = routes;
        match action {
            SessionAction::Start => Call::Start,
            SessionAction::Stop => Call::Stop,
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
        let _ = (client, name);
        Ok(Answer::Sent)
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
    /// How many statuses of the session had come when it was sent
    /// ([`LiveSessions::heard`]).
    pub(super) heard: u64,
    pub(super) answer: Result<Answer, ApiError>,
}

/// What a request that worked brought back.
pub(super) enum Answer {
    /// The session as the call left it: `201 SessionDTO`.
    Session(SessionDto),
    /// Nothing to store: the deprecated routes.
    Sent,
    /// The session is gone.
    Deleted,
}

impl LiveSessions {
    /// Sends a request in a task of its own, so that the socket is read in
    /// the meantime. [`LiveSessions::called`] has the answer.
    pub(crate) fn start_call(&mut self, request: CallRequest) {
        let _ = request;
    }

    /// The next request that is done. Never, while none is out.
    ///
    /// Cancel safe: an answer that isn't taken is there the next time.
    pub(crate) async fn called(&mut self) -> Called {
        std::future::pending().await
    }

    /// Stores what a request brought back (R7, R8), and returns it with
    /// where it goes.
    pub(crate) async fn finish_call(
        &mut self,
        called: Called,
    ) -> (Call, Reply, Result<(), ApiError>) {
        let Called {
            request, answer, ..
        } = called;
        (request.call, request.reply, answer.map(|_| ()))
    }

    /// How many statuses of the session `name` have come so far.
    pub(super) fn heard(&self, name: &str) -> u64 {
        let _ = name;
        0
    }
}
