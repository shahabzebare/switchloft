//! The session and restriction endpoints (spec M1-04, R2 and R4; research
//! sessions §2.3 and §3.1).

use reqwest::Method;
use serde::Serialize;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde_json::json;
use waha_types::{MeInfo, MessageCapping, ReachoutTimelock, WahaVersion};

use crate::client::ResponseRule;
use crate::models::session::{SessionCreateRequest, SessionDto, SessionInfo, SessionUpdateRequest};
use crate::path::segment;
use crate::{ApiError, Scope, WahaClient};

/// The rate-limit scope of one session.
pub(crate) fn session_scope(name: &str) -> Scope {
    Scope::Session(name.to_owned())
}

/// `/api/sessions/{name}`.
fn session_path(name: &str) -> String {
    format!("/api/sessions/{}", segment(name))
}

impl WahaClient {
    /// `GET /api/sessions?all=true`: every session, also the stopped ones
    /// that WAHA leaves out by default. `expand_apps` adds each session's
    /// apps.
    ///
    /// The configs can hold secrets, such as proxy passwords and webhook HMAC
    /// keys. The client never logs them, and [`ApiError::message`] can repeat
    /// them.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn list_sessions(&self, expand_apps: bool) -> Result<Vec<SessionInfo>, ApiError> {
        let mut query = vec![("all", "true".to_owned())];
        if expand_apps {
            query.push(("expand", "apps".to_owned()));
        }
        self.get_with(
            Scope::Server,
            "/api/sessions",
            &query,
            ResponseRule::PrivateBody,
        )
        .await
    }

    /// `GET /api/sessions/{name}`: one session. `expand_apps` adds its apps.
    ///
    /// The config can hold secrets, as in [`WahaClient::list_sessions`].
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn get_session(
        &self,
        name: &str,
        expand_apps: bool,
    ) -> Result<SessionInfo, ApiError> {
        let expand = [("expand", "apps".to_owned())];
        let query = if expand_apps { &expand[..] } else { &[] };
        self.get_with(
            session_scope(name),
            &session_path(name),
            query,
            ResponseRule::PrivateBody,
        )
        .await
    }

    /// `POST /api/sessions`: creates a session, and starts it unless
    /// `request.start` is `Some(false)`.
    ///
    /// An error might repeat the config, secrets included, so the client
    /// never logs its text. [`ApiError::message`] returns it.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn create_session(
        &self,
        request: &SessionCreateRequest,
    ) -> Result<SessionDto, ApiError> {
        let scope = match &request.name {
            Some(name) => session_scope(name),
            None => Scope::Server,
        };
        self.send_with(
            scope,
            Method::POST,
            "/api/sessions",
            Some(request),
            ResponseRule::PrivateBody,
        )
        .await
    }

    /// `PUT /api/sessions/{name}`: replaces the session's **whole** config.
    /// WAHA doesn't merge, and it restarts a session that isn't stopped.
    ///
    /// The request is sent exactly as given. To change one setting, read the
    /// session, edit its config and send all of it back.
    ///
    /// An error might repeat the config, as in [`WahaClient::create_session`].
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn update_session(
        &self,
        name: &str,
        request: &SessionUpdateRequest,
    ) -> Result<SessionDto, ApiError> {
        self.send_with(
            session_scope(name),
            Method::PUT,
            &session_path(name),
            Some(request),
            ResponseRule::PrivateBody,
        )
        .await
    }

    /// `DELETE /api/sessions/{name}`: stops the session, logs it out and
    /// removes its config and data. This can't be undone. WAHA documents it
    /// as idempotent.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn delete_session(&self, name: &str) -> Result<(), ApiError> {
        self.send_ignoring_body::<()>(name, Method::DELETE, &session_path(name), None)
            .await
    }

    /// `POST /api/sessions/{name}/start`. Starting a started session does
    /// nothing.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn start(&self, name: &str) -> Result<SessionDto, ApiError> {
        self.session_action(name, "start").await
    }

    /// `POST /api/sessions/{name}/stop`. It keeps the login and the config.
    /// Stopping a stopped session does nothing.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn stop(&self, name: &str) -> Result<SessionDto, ApiError> {
        self.session_action(name, "stop").await
    }

    /// `POST /api/sessions/{name}/restart`: stops the session if it runs,
    /// then starts it. It never lifts a reach-out timelock or message
    /// capping.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn restart(&self, name: &str) -> Result<SessionDto, ApiError> {
        self.session_action(name, "restart").await
    }

    /// A `POST` without a body to one of the session's own routes.
    async fn session_action(&self, name: &str, action: &str) -> Result<SessionDto, ApiError> {
        self.session_post::<()>(name, action, None).await
    }

    /// A `POST` to one of the session's own routes. It acts on the stored
    /// config, so an error might repeat the secrets in it.
    async fn session_post<B: Serialize + ?Sized>(
        &self,
        name: &str,
        action: &str,
        body: Option<&B>,
    ) -> Result<SessionDto, ApiError> {
        let path = format!("{}/{action}", session_path(name));
        self.send_with(
            session_scope(name),
            Method::POST,
            &path,
            body,
            ResponseRule::PrivateBody,
        )
        .await
    }

    /// `POST /api/sessions/{name}/logout`: removes the login and keeps the
    /// config. A running session starts again from scratch, so it asks for a
    /// new QR code. `purge_apps` also deletes what the session's apps stored.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn logout(&self, name: &str, purge_apps: bool) -> Result<SessionDto, ApiError> {
        let body = purge_apps.then(|| json!({ "apps": { "purge": true } }));
        self.session_post(name, "logout", body.as_ref()).await
    }

    /// `GET /api/sessions/{name}/me`: the logged-in account, or `None` when
    /// the session is stopped or not logged in.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn me(&self, name: &str) -> Result<Option<MeInfo>, ApiError> {
        let path = format!("{}/me", session_path(name));
        self.get(session_scope(name), &path, &[]).await
    }

    /// `GET /api/sessions/{session}/timelock`: the reach-out timelock, which
    /// blocks messages to new contacts (error 463).
    ///
    /// **Not a passive read:** WAHA asks WhatsApp each time, and may send
    /// `session.status` again. Call it when the user asks or after a 463,
    /// and never poll it. A failed request isn't retried.
    ///
    /// WAHA documents it for WEBJS, NOWEB and GOWS. This checks only the
    /// version; the caller checks the engine.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unsupported`] without a message, and without sending
    /// anything, when the server is known to be older than 2026.8.1.
    /// Otherwise any [`ApiError`].
    pub async fn timelock(&self, session: &str) -> Result<ReachoutTimelock, ApiError> {
        self.restriction(session, "timelock").await
    }

    /// `GET /api/sessions/{session}/capping`: the quota for messages to new
    /// contacts (error 475 once it is used up).
    ///
    /// **Not a passive read:** WAHA asks WhatsApp each time, and may send
    /// `session.status` again. Call it when the user asks or after a 475,
    /// and never poll it. A failed request isn't retried.
    ///
    /// WAHA doesn't document which engines have it. This checks only the
    /// version; the caller checks the engine.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unsupported`] without a message, and without sending
    /// anything, when the server is known to be older than 2026.8.1.
    /// Otherwise any [`ApiError`].
    pub async fn capping(&self, session: &str) -> Result<MessageCapping, ApiError> {
        self.restriction(session, "capping").await
    }

    /// A request for the session `name` whose 2xx means it worked, whatever
    /// the body: WAHA documents none for these routes.
    ///
    /// They carry a passkey assertion or act on the session's config, so the
    /// text of an error isn't logged.
    pub(crate) async fn send_ignoring_body<B: Serialize + ?Sized>(
        &self,
        name: &str,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<(), ApiError> {
        let result = self
            .send_with::<B, IgnoredAny>(
                session_scope(name),
                method,
                path,
                body,
                ResponseRule::PrivateBody,
            )
            .await;
        match result {
            // `Decode` only comes from a 2xx, here one that isn't JSON.
            Ok(_) | Err(ApiError::Decode { .. }) => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// `GET /api/sessions/{session}/{route}` for the two restriction routes,
    /// which exist since 2026.8.1 (research sessions §7.4). It is sent once:
    /// each request asks WhatsApp (research sessions §10, item 3).
    async fn restriction<T: DeserializeOwned>(
        &self,
        session: &str,
        route: &str,
    ) -> Result<T, ApiError> {
        if self
            .known_server_version()
            .is_some_and(|version| version < WahaVersion::V2026_8_1)
        {
            return Err(ApiError::Unsupported {
                message: None,
                trace_id: None,
            });
        }
        let path = format!("{}/{route}", session_path(session));
        self.get_with(session_scope(session), &path, &[], ResponseRule::Once)
            .await
    }
}
