//! The pairing endpoints (spec M1-04, R3). Stubs: nothing is sent.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use waha_types::PasskeyChallenge;

use crate::server::STUB;
use crate::{ApiError, WahaClient};

/// The value to show as a QR code.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QrCode {
    /// The text to encode.
    pub value: String,
}

/// How WhatsApp sends the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeMethod {
    /// By SMS.
    Sms,
    /// By a voice call.
    Voice,
}

/// The pairing code.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PairingCode {
    /// The code, when the response had one.
    pub code: Option<String>,
}

/// The code to compare with the phone.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PasskeyConfirmation {
    /// The code.
    pub code: String,
}

#[expect(missing_docs, reason = "stubs")]
impl WahaClient {
    pub async fn qr_raw(&self, _session: &str) -> Result<QrCode, ApiError> {
        Err(STUB)
    }

    pub async fn request_code(
        &self,
        _session: &str,
        _phone_number: &str,
        _method: Option<CodeMethod>,
    ) -> Result<PairingCode, ApiError> {
        Err(STUB)
    }

    pub async fn passkey_challenge(
        &self,
        _session: &str,
    ) -> Result<Option<PasskeyChallenge>, ApiError> {
        Err(STUB)
    }

    pub async fn submit_passkey(&self, _session: &str, _assertion: Value) -> Result<(), ApiError> {
        Err(STUB)
    }

    pub async fn passkey_confirmation(
        &self,
        _session: &str,
    ) -> Result<Option<PasskeyConfirmation>, ApiError> {
        Err(STUB)
    }

    pub async fn confirm_passkey(&self, _session: &str) -> Result<(), ApiError> {
        Err(STUB)
    }
}
