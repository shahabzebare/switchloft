//! The server endpoints (spec M1-04, R1; research sessions §3.5 and engines
//! §6).

use std::collections::BTreeMap;

use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value};
use waha_types::{WahaEnvironment, WorkerInfo, wire_leaf, wire_model};

use crate::client::ResponseRule;
use crate::client::endpoint::endpoints;
use crate::models::session::opaque_debug;
use crate::{ApiError, EndpointSpec, Scope, WahaClient};

endpoints! {
    PING = EndpointSpec::new(Method::GET, "/ping").response::<Ping>();
    VERSION = EndpointSpec::new(Method::GET, "/api/server/version").response::<WahaEnvironment>();
    STATUS = EndpointSpec::new(Method::GET, "/api/server/status").response::<ServerStatus>();
    HEALTH = EndpointSpec::new(Method::GET, "/health").response::<HealthReport>();
    // WAHA's document says only that it is an object.
    ENVIRONMENT = EndpointSpec::new(Method::GET, "/api/server/environment").query(&["all"]);
}

/// The answer to `GET /ping`. Anything but `{"message": "pong"}` fails to
/// decode.
#[derive(Deserialize)]
struct Ping {
    #[serde(rename = "message")]
    _message: Pong,
}

wire_model!(response Ping { _message = "message" });

#[derive(Deserialize)]
enum Pong {
    #[serde(rename = "pong")]
    Pong,
}

wire_leaf!(Pong);

/// How long the server has run, from `GET /api/server/status`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    /// When the server started, in Unix **milliseconds**.
    pub start_timestamp: i64,
    /// How long it has run, in **milliseconds**.
    pub uptime: i64,
    /// The worker that answered.
    pub worker: Option<WorkerInfo>,
}

wire_model!(response ServerStatus { start_timestamp, uptime, worker });

/// The server's health, from `GET /health`.
///
/// The indicator names are an open set, such as `mediaFiles.space`,
/// `sessionsFiles.space` and `mongodb`, and each has its own fields, so they
/// are kept as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthReport {
    /// `ok`, `error` or `shutting_down`.
    pub status: String,
    /// The indicators that are up.
    pub info: Option<Map<String, Value>>,
    /// The indicators that are down.
    pub error: Option<Map<String, Value>>,
    /// Every indicator. Required: it tells a health report from the JSON a
    /// proxy can send with its own 503.
    pub details: Map<String, Value>,
}

wire_model!(response HealthReport { status, info, error, details });

/// The server's environment variables, from `GET /api/server/environment`.
///
/// They hold secrets, such as `WAHA_API_KEY_PLAIN`, database URLs and proxy
/// passwords. `Debug` shows none of them; never log a value.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct ServerEnvironment(
    /// The values by variable name.
    pub BTreeMap<String, String>,
);

wire_leaf!(ServerEnvironment);
opaque_debug!(ServerEnvironment);

impl WahaClient {
    /// `GET /ping`: whether a WAHA server answers here. It sends no API key,
    /// so it works before the user has entered one.
    ///
    /// # Errors
    ///
    /// [`ApiError::Decode`] when something else answers, and any other
    /// [`ApiError`] when the request fails.
    pub async fn ping(&self) -> Result<(), ApiError> {
        let _pong: Ping = self.call(&PING, Scope::Server, &[]).send().await?;
        Ok(())
    }

    /// `GET /api/server/version`: the server's version, engine and tier.
    ///
    /// It doesn't record the version. Pass that to
    /// [`WahaClient::set_server_version`].
    ///
    /// # Errors
    ///
    /// Any [`ApiError`]; [`ApiError::Unauthorized`] for a wrong key.
    pub async fn server_version(&self) -> Result<WahaEnvironment, ApiError> {
        self.call(&VERSION, Scope::Server, &[]).send().await
    }

    /// `GET /api/server/status`: the start time and uptime.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn server_status(&self) -> Result<ServerStatus, ApiError> {
        self.call(&STATUS, Scope::Server, &[]).send().await
    }

    /// `GET /health`: the server's health report. An unhealthy server answers
    /// with a 503 and a report, which is returned as `Ok`.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`]; [`ApiError::Server`] for a 503 without a report,
    /// such as one from a proxy.
    pub async fn health(&self) -> Result<HealthReport, ApiError> {
        self.call(&HEALTH, Scope::Server, &[])
            .rule(ResponseRule::Accept503)
            .send()
            .await
    }

    /// `GET /api/server/environment`: the server's WAHA variables, or with
    /// `all` every variable of its process.
    ///
    /// The values hold secrets (see [`ServerEnvironment`]). The client never
    /// logs them, and [`ApiError::message`] can repeat them.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn server_environment(&self, all: bool) -> Result<ServerEnvironment, ApiError> {
        self.call(&ENVIRONMENT, Scope::Server, &[])
            .query([("all", all.to_string())])
            .rule(ResponseRule::PrivateBody)
            .send()
            .await
    }
}
