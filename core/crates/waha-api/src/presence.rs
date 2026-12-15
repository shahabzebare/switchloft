//! The presence endpoints (spec M1-06). Stubs for now: every function fails
//! without sending anything.

use waha_types::ChatId;

use crate::{ApiError, WahaClient};

/// What the session shows to others.
///
/// Typing needs a chat, so this doesn't compile:
///
/// ```compile_fail,E0533
/// let typing = waha_api::Presence::Typing;
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Presence {
    /// `online`
    Online,
    /// `offline`
    Offline,
    /// `typing`
    Typing {
        /// The chat that sees it.
        chat: ChatId,
    },
    /// `recording`
    Recording {
        /// The chat that sees it.
        chat: ChatId,
    },
    /// `paused`
    Paused {
        /// The chat that sees it.
        chat: ChatId,
    },
}

const STUB: ApiError = ApiError::InvalidRequest {
    reason: "not implemented yet",
};

impl WahaClient {
    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn set_presence(&self, _session: &str, _presence: &Presence) -> Result<(), ApiError> {
        Err(STUB)
    }

    /// Stub.
    ///
    /// # Errors
    ///
    /// Always.
    pub async fn subscribe_presence(&self, _session: &str, _chat: &ChatId) -> Result<(), ApiError> {
        Err(STUB)
    }
}
