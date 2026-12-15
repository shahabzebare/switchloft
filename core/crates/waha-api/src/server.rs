//! The server endpoints (spec M1-04, R1). Stubs: nothing is sent.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};
use waha_types::{WahaEnvironment, WorkerInfo};

use crate::{ApiError, WahaClient};

/// Stub.
pub(crate) const STUB: ApiError = ApiError::InvalidRequest {
    reason: "not implemented yet",
};

/// `GET /api/server/status`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerStatus {
    /// When the server started, in Unix milliseconds.
    pub start_timestamp: i64,
    /// How long it has run, in milliseconds.
    pub uptime: i64,
    /// The worker that answered.
    pub worker: Option<WorkerInfo>,
}

/// `GET /health`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthReport {
    /// The overall status.
    pub status: String,
    /// The healthy indicators.
    pub info: Option<Map<String, Value>>,
    /// The failing indicators.
    pub error: Option<Map<String, Value>>,
    /// All indicators.
    pub details: Map<String, Value>,
}

/// `GET /api/server/environment`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct ServerEnvironment(pub BTreeMap<String, String>);

#[expect(missing_docs, reason = "stubs")]
impl WahaClient {
    pub async fn ping(&self) -> Result<(), ApiError> {
        Err(STUB)
    }

    pub async fn server_version(&self) -> Result<WahaEnvironment, ApiError> {
        Err(STUB)
    }

    pub async fn server_status(&self) -> Result<ServerStatus, ApiError> {
        Err(STUB)
    }

    pub async fn health(&self) -> Result<HealthReport, ApiError> {
        Err(STUB)
    }

    pub async fn server_environment(&self, _all: bool) -> Result<ServerEnvironment, ApiError> {
        Err(STUB)
    }
}
