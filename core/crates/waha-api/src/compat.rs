//! The old start and stop routes, which take the session's name in the body
//! (spec M1-04, R7; research sessions §3.1).
//!
//! WAHA deprecates them. They are fallbacks **only** for servers that don't
//! have the per-session routes, so call [`WahaClient::start`] and
//! [`WahaClient::stop`] first. No other module may name these routes; a test
//! checks that.

use reqwest::Method;
use serde::Serialize;
use waha_types::wire_model;

use crate::client::ResponseRule;
use crate::client::endpoint::endpoints;
use crate::sessions::session_scope;
use crate::{ApiError, EndpointSpec, WahaClient};

endpoints! {
    START = EndpointSpec::new(Method::POST, "/api/sessions/start").request::<StartBody<'_>>();
    STOP = EndpointSpec::new(Method::POST, "/api/sessions/stop").request::<StopBody<'_>>();
}

#[derive(Serialize)]
struct StartBody<'a> {
    name: &'a str,
}

wire_model!(request StartBody<'_> { name });

#[derive(Serialize)]
struct StopBody<'a> {
    name: &'a str,
    logout: bool,
}

wire_model!(request StopBody<'_> { name, logout });

impl WahaClient {
    /// `POST /api/sessions/start {name}`: starts a session on a server
    /// without `/api/sessions/{name}/start`. It also creates the session if
    /// there is none. Use [`WahaClient::start`] on every other server.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn compat_start(&self, name: &str) -> Result<(), ApiError> {
        self.call(&START, session_scope(name), &[])
            .body(&StartBody { name })
            .rule(ResponseRule::PrivateBody)
            .send_ignoring_body()
            .await
    }

    /// `POST /api/sessions/stop {name, logout: false}`: stops a session on a
    /// server without `/api/sessions/{name}/stop`. It keeps the login. Use
    /// [`WahaClient::stop`] on every other server.
    ///
    /// `logout` is never `true`: that would **delete** the session.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn compat_stop(&self, name: &str) -> Result<(), ApiError> {
        let body = StopBody {
            name,
            logout: false,
        };
        self.call(&STOP, session_scope(name), &[])
            .body(&body)
            .rule(ResponseRule::PrivateBody)
            .send_ignoring_body()
            .await
    }
}
