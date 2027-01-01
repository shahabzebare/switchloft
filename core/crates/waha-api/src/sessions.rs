//! The session and restriction endpoints (spec M1-04, R2 and R4; research
//! sessions §2.3 and §3.1).

use reqwest::Method;
use serde::Serialize;
use serde::de::DeserializeOwned;
use waha_types::{MeInfo, MessageCapping, ReachoutTimelock, WahaVersion, WireType, wire_model};

use crate::client::ResponseRule;
use crate::client::endpoint::{Call, endpoints};
use crate::models::session::{SessionCreateRequest, SessionDto, SessionInfo, SessionUpdateRequest};
use crate::{ApiError, EndpointSpec, Scope, WahaClient};

endpoints! {
    LIST = EndpointSpec::new(Method::GET, "/api/sessions")
        .query(&["all", "expand"])
        .response::<Vec<SessionInfo>>();
    GET = EndpointSpec::new(Method::GET, "/api/sessions/{session}")
        .query(&["expand"])
        .response::<SessionInfo>();
    CREATE = EndpointSpec::new(Method::POST, "/api/sessions")
        .request::<SessionCreateRequest>()
        .response::<SessionDto>();
    UPDATE = EndpointSpec::new(Method::PUT, "/api/sessions/{session}")
        .request::<SessionUpdateRequest>()
        .response::<SessionDto>();
    DELETE = EndpointSpec::new(Method::DELETE, "/api/sessions/{session}");
    START = EndpointSpec::new(Method::POST, "/api/sessions/{session}/start").response::<SessionDto>();
    STOP = EndpointSpec::new(Method::POST, "/api/sessions/{session}/stop").response::<SessionDto>();
    RESTART = EndpointSpec::new(Method::POST, "/api/sessions/{session}/restart")
        .response::<SessionDto>();
    LOGOUT = EndpointSpec::new(Method::POST, "/api/sessions/{session}/logout")
        .request::<LogoutBody>()
        .response::<SessionDto>();
    ME = EndpointSpec::new(Method::GET, "/api/sessions/{session}/me").response::<MeInfo>();
    // Each asks WhatsApp (research sessions §10, item 3; spec M3-19, R3).
    TIMELOCK = EndpointSpec::new(Method::GET, "/api/sessions/{session}/timelock")
        .response::<ReachoutTimelock>()
        .reaches_whatsapp();
    CAPPING = EndpointSpec::new(Method::GET, "/api/sessions/{session}/capping")
        .response::<MessageCapping>()
        .reaches_whatsapp();
}

/// The body of a logout that also deletes what the session's apps stored.
#[derive(Serialize)]
struct LogoutBody {
    apps: LogoutApps,
}

wire_model!(request LogoutBody { apps });

#[derive(Serialize)]
struct LogoutApps {
    purge: bool,
}

wire_model!(request LogoutApps { purge });

/// The rate-limit scope of one session.
pub(crate) fn session_scope(name: &str) -> Scope {
    Scope::Session(name.to_owned())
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
        self.call(&LIST, Scope::Server, &[])
            .query(query)
            .rule(ResponseRule::PrivateBody)
            .send()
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
        self.call(&GET, session_scope(name), &[name])
            .query(expand_apps.then(|| ("expand", "apps".to_owned())))
            .rule(ResponseRule::PrivateBody)
            .send()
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
        self.call(&CREATE, scope, &[])
            .body(request)
            .rule(ResponseRule::PrivateBody)
            .send()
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
        self.call(&UPDATE, session_scope(name), &[name])
            .body(request)
            .rule(ResponseRule::PrivateBody)
            .send()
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
        self.session_call(&DELETE, name).send_ignoring_body().await
    }

    /// `POST /api/sessions/{name}/start`. Starting a started session does
    /// nothing.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn start(&self, name: &str) -> Result<SessionDto, ApiError> {
        self.session_call(&START, name).send().await
    }

    /// `POST /api/sessions/{name}/stop`. It keeps the login and the config.
    /// Stopping a stopped session does nothing.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn stop(&self, name: &str) -> Result<SessionDto, ApiError> {
        self.session_call(&STOP, name).send().await
    }

    /// `POST /api/sessions/{name}/restart`: stops the session if it runs,
    /// then starts it. It never lifts a reach-out timelock or message
    /// capping.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn restart(&self, name: &str) -> Result<SessionDto, ApiError> {
        self.session_call(&RESTART, name).send().await
    }

    /// A request to one of the session's own routes. It acts on the stored
    /// config, so an error might repeat the secrets in it.
    fn session_call(&self, endpoint: &'static EndpointSpec, name: &str) -> Call<'_> {
        self.call(endpoint, session_scope(name), &[name])
            .rule(ResponseRule::PrivateBody)
    }

    /// `POST /api/sessions/{name}/logout`: removes the login and keeps the
    /// config. A running session starts again from scratch, so it asks for a
    /// new QR code. `purge_apps` also deletes what the session's apps stored.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn logout(&self, name: &str, purge_apps: bool) -> Result<SessionDto, ApiError> {
        let mut call = self.session_call(&LOGOUT, name);
        if purge_apps {
            let apps = LogoutApps { purge: true };
            call = call.body(&LogoutBody { apps });
        }
        call.send().await
    }

    /// `GET /api/sessions/{name}/me`: the logged-in account, or `None` when
    /// the session is stopped or not logged in.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn me(&self, name: &str) -> Result<Option<MeInfo>, ApiError> {
        self.call(&ME, session_scope(name), &[name]).send().await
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
        self.restriction(&TIMELOCK, session).await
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
        self.restriction(&CAPPING, session).await
    }

    /// A request to one of the two restriction routes, which exist since
    /// 2026.8.1 (research sessions §7.4). It is sent once: each request asks
    /// WhatsApp (research sessions §10, item 3).
    async fn restriction<T: DeserializeOwned + WireType>(
        &self,
        endpoint: &'static EndpointSpec,
        session: &str,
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
        self.call(endpoint, session_scope(session), &[session])
            .rule(ResponseRule::Once)
            .send()
            .await
    }
}
