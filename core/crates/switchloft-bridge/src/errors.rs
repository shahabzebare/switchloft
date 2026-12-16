//! The core's errors as [`BridgeError`] (spec M1-16, R6).
//!
//! Each message is the core's own text. It never holds the server's answer,
//! which can repeat phone numbers and a session's config, or the name of a
//! keychain entry.

#[cfg(test)]
mod tests;

use switchloft_core::StoreError;
use switchloft_core::app::SettingError;
use switchloft_core::servers::{AddServerError, ApiError, ServersError, UpdateServerError};

use crate::dto::{BridgeError, ErrorCode};

impl BridgeError {
    /// An error without a trace id.
    pub(crate) fn new(code: ErrorCode, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
            trace_id: None,
        }
    }
}

impl From<StoreError> for BridgeError {
    fn from(error: StoreError) -> Self {
        Self::new(ErrorCode::Internal, error)
    }
}

impl From<SettingError> for BridgeError {
    fn from(error: SettingError) -> Self {
        Self::new(ErrorCode::Internal, error)
    }
}

impl From<ServersError> for BridgeError {
    fn from(error: ServersError) -> Self {
        Self::new(ErrorCode::Internal, error)
    }
}

impl From<ApiError> for BridgeError {
    fn from(error: ApiError) -> Self {
        Self::new(ErrorCode::Internal, error)
    }
}

impl From<AddServerError> for BridgeError {
    fn from(error: AddServerError) -> Self {
        Self::new(ErrorCode::Internal, error)
    }
}

impl From<UpdateServerError> for BridgeError {
    fn from(error: UpdateServerError) -> Self {
        Self::new(ErrorCode::Internal, error)
    }
}
