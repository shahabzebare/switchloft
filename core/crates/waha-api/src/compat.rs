//! The old start and stop routes, which take the session's name in the body
//! (spec M1-04, R7; research sessions §3.1).
//!
//! WAHA deprecates them. They are fallbacks **only** for servers that don't
//! have the per-session routes, so call [`WahaClient::start`] and
//! [`WahaClient::stop`] first. No other module may name these routes; a test
//! checks that.

use reqwest::Method;
use serde_json::json;

use crate::{ApiError, WahaClient};

impl WahaClient {
    /// `POST /api/sessions/start {name}`: starts a session on a server
    /// without `/api/sessions/{name}/start`. It also creates the session if
    /// there is none. Use [`WahaClient::start`] on every other server.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn compat_start(&self, name: &str) -> Result<(), ApiError> {
        let body = json!({ "name": name });
        self.send_ignoring_body(name, Method::POST, "/api/sessions/start", Some(&body))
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
        let body = json!({ "name": name, "logout": false });
        self.send_ignoring_body(name, Method::POST, "/api/sessions/stop", Some(&body))
            .await
    }
}
