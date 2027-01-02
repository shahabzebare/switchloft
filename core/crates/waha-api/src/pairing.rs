//! The pairing endpoints (spec M1-04, R3; research sessions §3.2 and §4.6 to
//! §4.8).

use reqwest::Method;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use waha_types::{PasskeyChallenge, WireType, wire_leaf, wire_model};

use crate::client::ResponseRule;
use crate::client::endpoint::endpoints;
use crate::models::session::opaque_debug;
use crate::sessions::session_scope;
use crate::{ApiError, EndpointSpec, WahaClient};

endpoints! {
    QR = EndpointSpec::new(Method::GET, "/api/{session}/auth/qr")
        .query(&["format"])
        .response::<QrCode>();
    // WAHA's document gives the answer no schema.
    REQUEST_CODE = EndpointSpec::new(Method::POST, "/api/{session}/auth/request-code")
        .request::<RequestCode<'_>>();
    PASSKEY_CHALLENGE = EndpointSpec::new(Method::GET, "/api/{session}/auth/passkey/challenge")
        .response::<PasskeyChallenge>();
    // The browser's own JSON, sent as given.
    PASSKEY = EndpointSpec::new(Method::POST, "/api/{session}/auth/passkey").request::<Value>();
    PASSKEY_CONFIRMATION =
        EndpointSpec::new(Method::GET, "/api/{session}/auth/passkey/confirmation")
            .response::<PasskeyConfirmation>();
    PASSKEY_CONFIRM = EndpointSpec::new(Method::POST, "/api/{session}/auth/passkey/confirm");
}

/// The session's current QR code, from `GET /api/{session}/auth/qr`.
///
/// Whoever scans it links a device to the server, so `Debug` doesn't show it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct QrCode {
    /// The text to draw as a QR code.
    pub value: String,
}

wire_model!(response QrCode { value });

/// How WhatsApp delivers a code. Leave it out to pair a linked device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CodeMethod {
    /// `sms`
    Sms,
    /// `voice`
    Voice,
}

wire_leaf!(CodeMethod);

/// The body of `POST /api/{session}/auth/request-code`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestCode<'a> {
    phone_number: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<CodeMethod>,
}

wire_model!(request RequestCode<'_> { phone_number, method });

/// The code to type on the phone, under "Link with phone number".
///
/// `Debug` doesn't show it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "Value")]
pub struct PairingCode {
    /// The code, such as `ABCD-ABCD`. `None` when the response held none:
    /// WAHA's spec declares no schema for it. Offer the QR code then.
    pub code: Option<String>,
}

wire_leaf!(PairingCode);

impl From<Value> for PairingCode {
    fn from(body: Value) -> Self {
        Self {
            code: body.get("code").and_then(Value::as_str).map(str::to_owned),
        }
    }
}

/// The code that the user compares with the one on the phone.
///
/// `Debug` doesn't show it.
#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct PasskeyConfirmation {
    /// The code, such as `1234`.
    pub code: String,
}

wire_model!(response PasskeyConfirmation { code });

opaque_debug!(QrCode, PairingCode, PasskeyConfirmation);

impl WahaClient {
    /// `GET /api/{session}/auth/qr?format=raw`: the current QR code as text.
    /// WAHA sends `session.status` again each time the code changes; read it
    /// again then.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn qr_raw(&self, session: &str) -> Result<QrCode, ApiError> {
        self.call(&QR, session_scope(session), &[session])
            .query([("format", "raw".to_owned())])
            .send()
            .await
    }

    /// `POST /api/{session}/auth/request-code`: a code for pairing by phone
    /// number, instead of a QR code.
    ///
    /// `phone_number` is the international number in digits only, without a
    /// `+`. It is sent as given. `method` is `None` to pair a linked device.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`]. A response without a code is not one: see
    /// [`PairingCode::code`].
    pub async fn request_code(
        &self,
        session: &str,
        phone_number: &str,
        method: Option<CodeMethod>,
    ) -> Result<PairingCode, ApiError> {
        let body = RequestCode {
            phone_number,
            method,
        };
        let call = self.call(&REQUEST_CODE, session_scope(session), &[session]);
        let sent = call
            .body(&body)
            .send_accepting(|error| matches!(error, ApiError::Decode { .. }));
        match sent.await {
            // A 2xx that isn't JSON: the request worked, but gave no code.
            Err(ApiError::Decode { .. }) => Ok(PairingCode { code: None }),
            result => result,
        }
    }

    /// `GET /api/{session}/auth/passkey/challenge`: the WebAuthn request to
    /// sign while the session is `PASSKEY_REQUIRED`, or `None` when nothing
    /// is pending. GOWS only.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`] other than a 422, which is `None`.
    pub async fn passkey_challenge(
        &self,
        session: &str,
    ) -> Result<Option<PasskeyChallenge>, ApiError> {
        self.pending(&PASSKEY_CHALLENGE, session).await
    }

    /// `POST /api/{session}/auth/passkey`: the signed WebAuthn assertion.
    /// `assertion` is the browser's `credential.toJSON()`, sent as given.
    /// GOWS only.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn submit_passkey(&self, session: &str, assertion: Value) -> Result<(), ApiError> {
        // An error might repeat the assertion.
        self.call(&PASSKEY, session_scope(session), &[session])
            .body(&assertion)
            .rule(ResponseRule::PrivateBody)
            .send_ignoring_body()
            .await
    }

    /// `GET /api/{session}/auth/passkey/confirmation`: the code to compare
    /// with the phone while the session is `PASSKEY_CONFIRMATION_REQUIRED`,
    /// or `None` when nothing is pending. GOWS only.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`] other than a 422, which is `None`.
    pub async fn passkey_confirmation(
        &self,
        session: &str,
    ) -> Result<Option<PasskeyConfirmation>, ApiError> {
        self.pending(&PASSKEY_CONFIRMATION, session).await
    }

    /// `POST /api/{session}/auth/passkey/confirm`: the user says that the
    /// codes match. GOWS only.
    ///
    /// # Errors
    ///
    /// Any [`ApiError`].
    pub async fn confirm_passkey(&self, session: &str) -> Result<(), ApiError> {
        self.call(&PASSKEY_CONFIRM, session_scope(session), &[session])
            .rule(ResponseRule::PrivateBody)
            .send_ignoring_body()
            .await
    }

    /// A `GET` that WAHA answers with 422 when nothing is pending.
    async fn pending<T: DeserializeOwned + WireType>(
        &self,
        endpoint: &'static EndpointSpec,
        session: &str,
    ) -> Result<Option<T>, ApiError> {
        let call = self.call(endpoint, session_scope(session), &[session]);
        let nothing_pending =
            |error: &ApiError| matches!(error, ApiError::Rejected { status: 422, .. });
        match call.send_accepting(nothing_pending).await {
            Ok(pending) => Ok(Some(pending)),
            Err(ApiError::Rejected { status: 422, .. }) => Ok(None),
            Err(err) => Err(err),
        }
    }
}
