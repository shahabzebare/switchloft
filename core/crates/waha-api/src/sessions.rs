//! The session and restriction endpoints (spec M1-04, R2 and R4). Stubs:
//! nothing is sent.

use waha_types::{MeInfo, MessageCapping, ReachoutTimelock};

use crate::models::session::{SessionCreateRequest, SessionDto, SessionInfo, SessionUpdateRequest};
use crate::server::STUB;
use crate::{ApiError, WahaClient};

#[expect(missing_docs, reason = "stubs")]
impl WahaClient {
    pub async fn list_sessions(&self, _expand_apps: bool) -> Result<Vec<SessionInfo>, ApiError> {
        Err(STUB)
    }

    pub async fn get_session(
        &self,
        _name: &str,
        _expand_apps: bool,
    ) -> Result<SessionInfo, ApiError> {
        Err(STUB)
    }

    pub async fn create_session(
        &self,
        _request: &SessionCreateRequest,
    ) -> Result<SessionDto, ApiError> {
        Err(STUB)
    }

    pub async fn update_session(
        &self,
        _name: &str,
        _request: &SessionUpdateRequest,
    ) -> Result<SessionDto, ApiError> {
        Err(STUB)
    }

    pub async fn delete_session(&self, _name: &str) -> Result<(), ApiError> {
        Err(STUB)
    }

    pub async fn start(&self, _name: &str) -> Result<SessionDto, ApiError> {
        Err(STUB)
    }

    pub async fn stop(&self, _name: &str) -> Result<SessionDto, ApiError> {
        Err(STUB)
    }

    pub async fn restart(&self, _name: &str) -> Result<SessionDto, ApiError> {
        Err(STUB)
    }

    pub async fn logout(&self, _name: &str, _purge_apps: bool) -> Result<SessionDto, ApiError> {
        Err(STUB)
    }

    pub async fn me(&self, _name: &str) -> Result<Option<MeInfo>, ApiError> {
        Err(STUB)
    }

    pub async fn timelock(&self, _session: &str) -> Result<ReachoutTimelock, ApiError> {
        Err(STUB)
    }

    pub async fn capping(&self, _session: &str) -> Result<MessageCapping, ApiError> {
        Err(STUB)
    }
}
