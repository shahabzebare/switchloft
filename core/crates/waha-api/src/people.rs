//! The people and picture endpoints (spec M1-06). Stubs for now: every
//! function fails without sending anything.

use serde_json::Value;
use waha_types::{ChatId, GroupParticipant};

use crate::models::people::{
    ContactPicture, ContactsSortBy, LidPair, NumberStatus, Picture, SortOrder,
};
use crate::{ApiError, WahaClient};

const STUB: ApiError = ApiError::InvalidRequest {
    reason: "not implemented yet",
};

impl WahaClient {
    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn check_exists(
        &self,
        _session: &str,
        _phone: &str,
    ) -> Result<NumberStatus, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn contacts_all(
        &self,
        _session: &str,
        _limit: u32,
        _offset: u32,
        _sort_by: Option<ContactsSortBy>,
        _sort_order: Option<SortOrder>,
    ) -> Result<Vec<Value>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn lids(
        &self,
        _session: &str,
        _limit: u32,
        _offset: u32,
    ) -> Result<Vec<LidPair>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn lids_count(&self, _session: &str) -> Result<u64, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn lid_to_pn(&self, _session: &str, _lid: &ChatId) -> Result<LidPair, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn pn_to_lid(&self, _session: &str, _pn: &ChatId) -> Result<LidPair, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn groups(
        &self,
        _session: &str,
        _limit: u32,
        _offset: u32,
    ) -> Result<Value, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn group(&self, _session: &str, _group: &ChatId) -> Result<Value, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn group_participants(
        &self,
        _session: &str,
        _group: &ChatId,
    ) -> Result<Vec<GroupParticipant>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn chat_picture(
        &self,
        _session: &str,
        _chat: &ChatId,
        _refresh: bool,
    ) -> Result<Picture, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn contact_picture(
        &self,
        _session: &str,
        _contact: &ChatId,
        _refresh: bool,
    ) -> Result<Option<ContactPicture>, ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn group_picture(
        &self,
        _session: &str,
        _group: &ChatId,
        _refresh: bool,
    ) -> Result<Picture, ApiError> {
        Err(STUB)
    }
}
