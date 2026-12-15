//! The old start and stop routes, which take the session's name in the body
//! (spec M1-04, R7; research sessions §3.1).
//!
//! WAHA deprecates them. They are fallbacks **only** for servers that don't
//! have the per-session routes, so call [`WahaClient::start`] and
//! [`WahaClient::stop`] first. No other module may name these routes; a test
//! checks that.

use reqwest::Method;
use serde::de::IgnoredAny;
use serde_json::{Value, json};

use crate::sessions::session_scope;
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
        self.compat_post(name, "/api/sessions/start", &json!({ "name": name }))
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
        self.compat_post(name, "/api/sessions/stop", &body).await
    }

    /// The response isn't documented for these routes, so it is ignored.
    async fn compat_post(&self, name: &str, path: &str, body: &Value) -> Result<(), ApiError> {
        self.send::<_, IgnoredAny>(session_scope(name), Method::POST, path, Some(body))
            .await?;
        Ok(())
    }
}
