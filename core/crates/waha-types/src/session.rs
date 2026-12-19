//! Session status and the account info WAHA attaches to it.
//!
//! Wire formats: research receiving §2 and §4.1; sessions §2.1, §4.4, §4.5,
//! §4.8, §4.11 and §4.12; engines §2.7.
//!
//! Units are mixed (research receiving gotcha 11), so every timestamp field
//! names its unit.
//!
//! **Privacy:** a status's data can hold passkey secrets and the engine's raw
//! text. Log `status.as_str()` and, on `FAILED`, the [`FailedEvent`] at
//! `info`; never the `Debug` of [`StatusData`] or of a body that holds it.

use std::fmt;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, json};

use crate::{wire_leaf, wire_model};

/// A session's state. Unknown statuses from a newer WAHA keep their string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SessionStatus {
    /// `STOPPED`
    Stopped,
    /// `STARTING`, also during GOWS reconnects.
    Starting,
    /// `SCAN_QR_CODE`, re-sent each time the QR rotates.
    ScanQrCode,
    /// `PASSKEY_REQUIRED`: a WebAuthn challenge (GOWS).
    PasskeyRequired,
    /// `PASSKEY_CONFIRMATION_REQUIRED`: compare a code with the phone.
    PasskeyConfirmationRequired,
    /// `WORKING`, re-sent when the timelock or capping changes.
    Working,
    /// `FAILED`
    Failed,
    /// A status this build doesn't know, as sent.
    Unknown(String),
}

impl SessionStatus {
    /// The status for a wire string. Never fails: unknown strings give
    /// [`SessionStatus::Unknown`].
    pub fn from_wire(s: &str) -> Self {
        Self::known(s).unwrap_or_else(|| SessionStatus::Unknown(s.to_owned()))
    }

    /// The wire string.
    pub fn as_str(&self) -> &str {
        match self {
            SessionStatus::Stopped => "STOPPED",
            SessionStatus::Starting => "STARTING",
            SessionStatus::ScanQrCode => "SCAN_QR_CODE",
            SessionStatus::PasskeyRequired => "PASSKEY_REQUIRED",
            SessionStatus::PasskeyConfirmationRequired => "PASSKEY_CONFIRMATION_REQUIRED",
            SessionStatus::Working => "WORKING",
            SessionStatus::Failed => "FAILED",
            SessionStatus::Unknown(status) => status,
        }
    }

    fn known(s: &str) -> Option<Self> {
        Some(match s {
            "STOPPED" => SessionStatus::Stopped,
            "STARTING" => SessionStatus::Starting,
            "SCAN_QR_CODE" => SessionStatus::ScanQrCode,
            "PASSKEY_REQUIRED" => SessionStatus::PasskeyRequired,
            "PASSKEY_CONFIRMATION_REQUIRED" => SessionStatus::PasskeyConfirmationRequired,
            "WORKING" => SessionStatus::Working,
            "FAILED" => SessionStatus::Failed,
            _ => return None,
        })
    }
}

impl<'de> Deserialize<'de> for SessionStatus {
    /// Any string decodes; unknown ones give [`SessionStatus::Unknown`].
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let status = String::deserialize(deserializer)?;
        Ok(match Self::known(&status) {
            Some(known) => known,
            None => SessionStatus::Unknown(status),
        })
    }
}

/// One entry of `statuses`: the last few status changes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusEntry {
    /// The status.
    pub status: SessionStatus,
    /// When it changed, in Unix **milliseconds**. A float is rounded down;
    /// anything else that isn't a number gives `None`.
    #[serde(default, deserialize_with = "crate::de::lenient_int")]
    pub timestamp: Option<i64>,
}

wire_model!(response StatusEntry { status, timestamp });

/// `WASessionStatusBody`: the `session.status` event payload (research
/// receiving §4.1, sessions §4.11).
///
/// `data` is decoded with the status as context, by [`StatusData::from_parts`].
///
/// **Privacy:** `data` can hold passkey data and the engine's raw text (see
/// [`StatusData`]). Log `status.as_str()` and, on `FAILED`, the
/// [`FailedEvent`] at `info`; never the `Debug` of the body or its data.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(from = "SessionStatusBodyWire")]
pub struct SessionStatusBody {
    /// The session name. Some examples leave it out.
    pub name: Option<String>,
    /// The current status.
    pub status: SessionStatus,
    /// The last few status changes, oldest first. Empty when missing; an
    /// entry without a string `status` is skipped.
    pub statuses: Vec<StatusEntry>,
    /// What the status carries.
    pub data: StatusData,
}

wire_model!(response SessionStatusBody { name, status, statuses, data });

/// `SessionStatusBody` as sent, before `data` is typed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionStatusBodyWire {
    name: Option<String>,
    status: SessionStatus,
    statuses: Option<Value>,
    data: Option<Value>,
}

impl From<SessionStatusBodyWire> for SessionStatusBody {
    fn from(wire: SessionStatusBodyWire) -> Self {
        let data = StatusData::from_parts(&wire.status, wire.data);
        Self {
            name: wire.name,
            status: wire.status,
            statuses: match wire.statuses {
                Some(Value::Array(entries)) => entries
                    .into_iter()
                    .filter_map(|entry| StatusEntry::deserialize(entry).ok())
                    .collect(),
                _ => Vec::new(),
            },
            data,
        }
    }
}

/// What a `session.status` event carries in `data`, typed by its status.
///
/// Shapes overlap between statuses, so this is decoded by
/// [`StatusData::from_parts`], never by serde's `untagged`. When nothing in
/// `data` fits its status, the whole value is kept as [`StatusData::Raw`].
/// Once a part is typed, the rest is treated like any unknown field and
/// dropped: unknown keys, and on `WORKING` a malformed `reachoutTimelock` or
/// `messageCapping` next to one that decodes.
///
/// **Privacy:** log `status.as_str()` and, on `FAILED`, the [`FailedEvent`]
/// at `info`; never the `Debug` of the data. `Debug` prints the
/// `PASSKEY_CONFIRMATION_REQUIRED` code and the WebAuthn challenge as `***`,
/// but [`StatusData::Raw`] and a [`FailedReason`] print what the engine sent,
/// which can hold anything.
#[derive(Clone, PartialEq, Eq)]
pub enum StatusData {
    /// `data` was `null` or missing.
    None,
    /// `PASSKEY_REQUIRED`: the WebAuthn request options.
    PasskeyChallenge(PasskeyChallenge),
    /// `PASSKEY_CONFIRMATION_REQUIRED`: the code to compare with the phone.
    PasskeyConfirmation {
        /// The code, for example `1234`.
        code: String,
    },
    /// `WORKING` with a restriction (research receiving §4.1).
    Working {
        /// The reach-out timelock (error 463), if sent.
        reachout_timelock: Option<ReachoutTimelock>,
        /// New-contact message capping (error 475), if sent.
        message_capping: Option<MessageCapping>,
    },
    /// `FAILED` with GOWS's `reason` (research sessions §4.12).
    Failed {
        /// The reason, or `None` when `reason` is `null`.
        reason: Option<FailedReason>,
    },
    /// Data this build can't type: an unknown status, or a shape that doesn't
    /// match the status.
    Raw(Value),
}

impl StatusData {
    /// Types `data` using the status it arrived with. Never fails and never
    /// panics: `null` or missing data gives [`StatusData::None`], and any
    /// shape that doesn't fit gives [`StatusData::Raw`].
    #[must_use]
    pub fn from_parts(status: &SessionStatus, data: Option<Value>) -> StatusData {
        let data = match data {
            None | Some(Value::Null) => return StatusData::None,
            Some(data) => data,
        };
        let typed = match status {
            SessionStatus::PasskeyRequired => PasskeyChallenge::deserialize(&data)
                .ok()
                .map(StatusData::PasskeyChallenge),
            SessionStatus::PasskeyConfirmationRequired => data
                .get("code")
                .and_then(Value::as_str)
                .map(|code| StatusData::PasskeyConfirmation {
                    code: code.to_owned(),
                }),
            SessionStatus::Working => Self::working(&data),
            SessionStatus::Failed => Self::failed(&data),
            _ => None,
        };
        match typed {
            Some(typed) => typed,
            None => StatusData::Raw(data),
        }
    }

    /// The data as JSON, in the shape WAHA sends: [`StatusData::from_parts`]
    /// with the same status gives an equal value back. `None` when there is
    /// no data.
    ///
    /// What typing dropped (unknown keys, a malformed restriction next to a
    /// good one) isn't in it.
    ///
    /// **Privacy:** it holds the passkey challenge and code in clear text.
    /// Never log it.
    #[must_use]
    pub fn to_json(&self) -> Option<Value> {
        Some(match self {
            StatusData::None => return None,
            StatusData::PasskeyChallenge(challenge) => challenge.to_json(),
            StatusData::PasskeyConfirmation { code } => json!({ "code": code }),
            StatusData::Working {
                reachout_timelock,
                message_capping,
            } => object([
                (
                    "reachoutTimelock",
                    reachout_timelock.as_ref().map(ReachoutTimelock::to_json),
                ),
                (
                    "messageCapping",
                    message_capping.as_ref().map(MessageCapping::to_json),
                ),
            ]),
            StatusData::Failed { reason } => {
                json!({ "reason": reason.as_ref().map(|reason| &reason.raw) })
            }
            StatusData::Raw(data) => data.clone(),
        })
    }

    /// `{reachoutTimelock?, messageCapping?}`. Each key decodes on its own:
    ///
    /// - once one decodes, it is kept, and a malformed other one gives `None`;
    /// - when none decodes and one is malformed, the caller keeps the data
    ///   as `Raw`, so a broken restriction never looks like no restriction;
    /// - `null` keys, or an empty object, mean no restriction;
    /// - an object with neither key but other keys is kept as `Raw`.
    fn working(data: &Value) -> Option<StatusData> {
        let object = data.as_object()?;
        let timelock = Field::<ReachoutTimelock>::decode(object.get("reachoutTimelock"));
        let capping = Field::<MessageCapping>::decode(object.get("messageCapping"));
        let fits = match (&timelock, &capping) {
            (Field::Typed(_), _) | (_, Field::Typed(_)) => true,
            (Field::Malformed, _) | (_, Field::Malformed) => false,
            (Field::Null, _) | (_, Field::Null) => true,
            (Field::Missing, Field::Missing) => object.is_empty(),
        };
        fits.then(|| StatusData::Working {
            reachout_timelock: timelock.into_option(),
            message_capping: capping.into_option(),
        })
    }

    /// `{reason: null}` or `{reason: {event, …}}`.
    fn failed(data: &Value) -> Option<StatusData> {
        match data.as_object()?.get("reason")? {
            Value::Null => Some(StatusData::Failed { reason: None }),
            reason => FailedReason::from_value(reason).map(|reason| StatusData::Failed {
                reason: Some(reason),
            }),
        }
    }
}

impl fmt::Debug for StatusData {
    /// Like a derived `Debug`, but the passkey confirmation code prints as
    /// `***`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StatusData::None => f.write_str("None"),
            StatusData::PasskeyChallenge(challenge) => {
                f.debug_tuple("PasskeyChallenge").field(challenge).finish()
            }
            StatusData::PasskeyConfirmation { code: _ } => f
                .debug_struct("PasskeyConfirmation")
                .field("code", &Redacted)
                .finish(),
            StatusData::Working {
                reachout_timelock,
                message_capping,
            } => f
                .debug_struct("Working")
                .field("reachout_timelock", reachout_timelock)
                .field("message_capping", message_capping)
                .finish(),
            StatusData::Failed { reason } => {
                f.debug_struct("Failed").field("reason", reason).finish()
            }
            StatusData::Raw(value) => f.debug_tuple("Raw").field(value).finish(),
        }
    }
}

/// A JSON object with the fields that have a value.
fn object<const N: usize>(fields: [(&str, Option<Value>); N]) -> Value {
    let fields = fields
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_owned(), value?)));
    Value::Object(fields.collect::<Map<_, _>>())
}

/// Stands in for a secret in `Debug` output: it prints `***`.
struct Redacted;

impl fmt::Debug for Redacted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// One optional key of a `data` object.
enum Field<T> {
    /// The key is missing.
    Missing,
    /// The key is `null`.
    Null,
    /// The key decoded.
    Typed(T),
    /// The key is present but doesn't decode.
    Malformed,
}

impl<T: DeserializeOwned> Field<T> {
    fn decode(value: Option<&Value>) -> Self {
        match value {
            None => Field::Missing,
            Some(Value::Null) => Field::Null,
            Some(value) => T::deserialize(value).map_or(Field::Malformed, Field::Typed),
        }
    }

    fn into_option(self) -> Option<T> {
        match self {
            Field::Typed(value) => Some(value),
            Field::Missing | Field::Null | Field::Malformed => None,
        }
    }
}

/// The WebAuthn request options of `PASSKEY_REQUIRED` (research sessions §4.8).
///
/// **Privacy:** the challenge is a one-time secret for the passkey sign-in.
/// `Debug` prints it as `***`; never log the field itself.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyChallenge {
    /// The base64url challenge.
    pub challenge: String,
    /// How long the challenge is valid, in **milliseconds**.
    pub timeout: Option<u64>,
    /// The relying party, `web.whatsapp.com`.
    pub rp_id: Option<String>,
    /// The credentials WhatsApp accepts. Empty when missing or `null`.
    #[serde(default, deserialize_with = "crate::de::null_as_default")]
    pub allow_credentials: Vec<PasskeyCredential>,
    /// The WebAuthn user-verification requirement, for example `required`.
    pub user_verification: Option<String>,
    /// WebAuthn extensions, passed through as sent.
    pub extensions: Option<Value>,
}

wire_model!(response PasskeyChallenge {
    challenge, timeout, rp_id, allow_credentials, user_verification, extensions,
});

impl PasskeyChallenge {
    /// For [`StatusData::to_json`]. The challenge is in it in clear text.
    fn to_json(&self) -> Value {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            challenge,
            timeout,
            rp_id,
            allow_credentials,
            user_verification,
            extensions,
        } = self;
        let credentials = allow_credentials.iter().map(PasskeyCredential::to_json);
        object([
            ("challenge", Some(json!(challenge))),
            ("timeout", timeout.map(Value::from)),
            ("rpId", rp_id.as_deref().map(Value::from)),
            ("allowCredentials", Some(credentials.collect())),
            (
                "userVerification",
                user_verification.as_deref().map(Value::from),
            ),
            ("extensions", extensions.clone()),
        ])
    }
}

impl fmt::Debug for PasskeyChallenge {
    /// Like a derived `Debug`, but the challenge prints as `***`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            challenge: _,
            timeout,
            rp_id,
            allow_credentials,
            user_verification,
            extensions,
        } = self;
        f.debug_struct("PasskeyChallenge")
            .field("challenge", &Redacted)
            .field("timeout", timeout)
            .field("rp_id", rp_id)
            .field("allow_credentials", allow_credentials)
            .field("user_verification", user_verification)
            .field("extensions", extensions)
            .finish()
    }
}

/// One entry of `allowCredentials`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasskeyCredential {
    /// The base64url credential id.
    pub id: String,
    /// The credential type (`type`), `public-key`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// The transports, for example `internal` and `hybrid`. Empty when
    /// missing or `null`.
    #[serde(default, deserialize_with = "crate::de::null_as_default")]
    pub transports: Vec<String>,
}

wire_model!(response PasskeyCredential { id, kind = "type", transports });

impl PasskeyCredential {
    /// For [`StatusData::to_json`].
    fn to_json(&self) -> Value {
        let Self {
            id,
            kind,
            transports,
        } = self;
        object([
            ("id", Some(json!(id))),
            ("type", kind.as_deref().map(Value::from)),
            ("transports", Some(json!(transports))),
        ])
    }
}

/// GOWS's `data.reason` on `FAILED` (research sessions §4.12, engines §2.7).
///
/// `event` is camelCase on the wire and every other field is PascalCase:
/// `Reason`, `Code`, `Expire` and `Message`. Which fields are present depends
/// on the event. The whole object, including `Raw`, is kept in `raw`.
///
/// **Privacy:** `message` and `raw` are the engine's text as sent, and
/// `Debug` prints them. Log only [`FailedReason::event`] at `info`, never the
/// `Debug` of the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedReason {
    /// What happened.
    pub event: FailedEvent,
    /// `Reason`: WhatsApp's connect failure code, for example 401 or 403.
    pub reason: Option<i64>,
    /// `Code`: the `TemporaryBan` code, for example 101.
    pub code: Option<i64>,
    /// `Expire`: how long the ban lasts, in **nanoseconds**, as sent; 0 means
    /// unknown. It is a duration, not a point in time (#181): whatsmeow's
    /// `TemporaryBan.Expire` is a Go `time.Duration`, which serialises as
    /// nanoseconds, and research's one example, `86400000000000`, is 24
    /// hours (engines §2.7). See [`FailedReason::ban_duration`].
    pub expire: Option<i64>,
    /// `Message`: a human-readable message.
    pub message: Option<String>,
    /// The whole `reason` object as sent.
    pub raw: Value,
}

impl FailedReason {
    /// How long a `TemporaryBan` lasts: `Expire` read as a duration, or `None`
    /// when it is missing, 0 (unknown) or negative.
    ///
    /// It is counted from the event. With the `session.status` envelope, the
    /// ban ends at the envelope's `timestamp` (milliseconds) plus this
    /// duration; research doesn't name a start without the envelope. Research
    /// says to wait until the ban ends and never to re-pair (engines §2.7,
    /// sessions §4.12).
    #[must_use]
    pub fn ban_duration(&self) -> Option<Duration> {
        self.expire
            .and_then(|nanos| u64::try_from(nanos).ok())
            .filter(|&nanos| nanos > 0)
            .map(Duration::from_nanos)
    }

    /// Reads the reason object by hand: `event` must be a string; the
    /// PascalCase fields are taken when they have the expected type and left
    /// out otherwise (they stay in `raw`).
    fn from_value(reason: &Value) -> Option<Self> {
        let object = reason.as_object()?;
        let event = FailedEvent::from_wire(object.get("event")?.as_str()?);
        let int = |key: &str| object.get(key).and_then(Value::as_i64);
        Some(Self {
            event,
            reason: int("Reason"),
            code: int("Code"),
            expire: int("Expire"),
            message: object
                .get("Message")
                .and_then(Value::as_str)
                .map(str::to_owned),
            raw: reason.clone(),
        })
    }
}

/// `reason.event` on a GOWS `FAILED` status (research sessions §4.12).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FailedEvent {
    /// `LoggedOut`: unpaired; logged out from the phone, locked or banned.
    LoggedOut,
    /// `TemporaryBan`: the account is temporarily banned.
    TemporaryBan,
    /// `ClientOutdated`: WhatsApp rejects the client version.
    ClientOutdated,
    /// `StreamReplaced`: another client uses the same session keys.
    StreamReplaced,
    /// `ConnectFailure`: any other connect failure.
    ConnectFailure,
    /// `CATRefreshError`: Meta's crypto token refresh failed.
    CatRefreshError,
    /// An event this build doesn't know, as sent.
    Unknown(String),
}

impl FailedEvent {
    /// The wire string, for example `TemporaryBan`. An unknown event keeps
    /// the one it came with.
    pub fn as_str(&self) -> &str {
        match self {
            FailedEvent::LoggedOut => "LoggedOut",
            FailedEvent::TemporaryBan => "TemporaryBan",
            FailedEvent::ClientOutdated => "ClientOutdated",
            FailedEvent::StreamReplaced => "StreamReplaced",
            FailedEvent::ConnectFailure => "ConnectFailure",
            FailedEvent::CatRefreshError => "CATRefreshError",
            FailedEvent::Unknown(event) => event,
        }
    }

    fn from_wire(event: &str) -> Self {
        match event {
            "LoggedOut" => FailedEvent::LoggedOut,
            "TemporaryBan" => FailedEvent::TemporaryBan,
            "ClientOutdated" => FailedEvent::ClientOutdated,
            "StreamReplaced" => FailedEvent::StreamReplaced,
            "ConnectFailure" => FailedEvent::ConnectFailure,
            "CATRefreshError" => FailedEvent::CatRefreshError,
            other => FailedEvent::Unknown(other.to_owned()),
        }
    }
}

/// `ReachoutTimelockData`: sends to new contacts fail with error 463 while it
/// is active (research sessions §4.4).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReachoutTimelock {
    /// The enforcement type, an open set such as `RESTRICT_ALL_COMPANIONS`.
    pub enforcement_type: String,
    /// Whether the lock is active now.
    pub is_active: bool,
    /// When the lock ends, in Unix **seconds**.
    pub time_enforcement_ends: Option<i64>,
}

wire_model!(response ReachoutTimelock { enforcement_type, is_active, time_enforcement_ends });

impl ReachoutTimelock {
    /// For [`StatusData::to_json`].
    fn to_json(&self) -> Value {
        let Self {
            enforcement_type,
            is_active,
            time_enforcement_ends,
        } = self;
        object([
            ("enforcementType", Some(json!(enforcement_type))),
            ("isActive", Some(json!(is_active))),
            (
                "timeEnforcementEnds",
                time_enforcement_ends.map(Value::from),
            ),
        ])
    }
}

/// `MessageCappingData`: once capped, sends to new contacts fail with error
/// 475 until the cycle ends (research sessions §4.5).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageCapping {
    /// How close the account is to the cap.
    pub capping_status: CappingStatus,
    /// New chats allowed this cycle; `-1` means no cap.
    pub total_quota: i64,
    /// New chats used this cycle.
    pub used_quota: i64,
    /// When the cycle started, in Unix **seconds**.
    pub cycle_start: Option<i64>,
    /// When the cycle ends, in Unix **seconds**.
    pub cycle_end: Option<i64>,
    /// Meta Verified status, informational.
    pub mv_status: Option<String>,
    /// One-time engagement status, informational.
    pub ote_status: Option<String>,
}

wire_model!(response MessageCapping {
    capping_status, total_quota, used_quota, cycle_start, cycle_end, mv_status, ote_status,
});

impl MessageCapping {
    /// For [`StatusData::to_json`].
    fn to_json(&self) -> Value {
        let Self {
            capping_status,
            total_quota,
            used_quota,
            cycle_start,
            cycle_end,
            mv_status,
            ote_status,
        } = self;
        object([
            ("cappingStatus", Some(json!(capping_status.as_str()))),
            ("totalQuota", Some(json!(total_quota))),
            ("usedQuota", Some(json!(used_quota))),
            ("cycleStart", cycle_start.map(Value::from)),
            ("cycleEnd", cycle_end.map(Value::from)),
            ("mvStatus", mv_status.as_deref().map(Value::from)),
            ("oteStatus", ote_status.as_deref().map(Value::from)),
        ])
    }
}

/// `cappingStatus`, an open set.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CappingStatus {
    /// `NONE`
    None,
    /// `FIRST_WARNING`
    FirstWarning,
    /// `SECOND_WARNING`
    SecondWarning,
    /// `CAPPED`
    Capped,
    /// A status this build doesn't know, as sent.
    Unknown(String),
}

impl CappingStatus {
    /// The wire string. An unknown status keeps the one it came with.
    pub fn as_str(&self) -> &str {
        match self {
            CappingStatus::None => "NONE",
            CappingStatus::FirstWarning => "FIRST_WARNING",
            CappingStatus::SecondWarning => "SECOND_WARNING",
            CappingStatus::Capped => "CAPPED",
            CappingStatus::Unknown(status) => status,
        }
    }
}

impl<'de> Deserialize<'de> for CappingStatus {
    /// Any string decodes; unknown ones give [`CappingStatus::Unknown`].
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let status = String::deserialize(deserializer)?;
        Ok(match status.as_str() {
            "NONE" => CappingStatus::None,
            "FIRST_WARNING" => CappingStatus::FirstWarning,
            "SECOND_WARNING" => CappingStatus::SecondWarning,
            "CAPPED" => CappingStatus::Capped,
            _ => CappingStatus::Unknown(status),
        })
    }
}

/// `MeInfo`: the logged-in account, in `me` on every event envelope and in
/// session info (research receiving §2, sessions §4.1).
///
/// `me` is on every envelope, so only `id` is required: every other field
/// gives `None` when it is missing or has the wrong type, instead of failing
/// the envelope.
///
/// **Privacy:** it holds the user's phone number and name. Never log it at
/// `info` or above.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeInfo {
    /// The account's `@c.us` id. Kept as text; the core parses it.
    pub id: String,
    /// The account's `@lid` id (GOWS and NOWEB since 2025.8.2, WEBJS since
    /// 2026.7.1). `None` when not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub lid: Option<String>,
    /// The id with the device number, for example `123:12@s.whatsapp.net`.
    /// Kept as a plain string (spec #21). `None` when not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub jid: Option<String>,
    /// The account's own display name. `None` when not a string.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub push_name: Option<String>,
    /// The reach-out timelock, once one has been seen. A value that doesn't
    /// decode gives `None` instead of failing the whole envelope.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub reachout_timelock: Option<ReachoutTimelock>,
    /// Message capping, once seen. A value that doesn't decode gives `None`.
    #[serde(default, deserialize_with = "crate::de::lenient_option")]
    pub message_capping: Option<MessageCapping>,
}

wire_model!(response MeInfo { id, lid, jid, push_name, reachout_timelock, message_capping });

// `StatusData` depends on the status, so WAHA declares no fields for it.
wire_leaf!(SessionStatus, StatusData, CappingStatus);

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    const ALL_STATUSES: [(&str, SessionStatus); 7] = [
        ("STOPPED", SessionStatus::Stopped),
        ("STARTING", SessionStatus::Starting),
        ("SCAN_QR_CODE", SessionStatus::ScanQrCode),
        ("PASSKEY_REQUIRED", SessionStatus::PasskeyRequired),
        (
            "PASSKEY_CONFIRMATION_REQUIRED",
            SessionStatus::PasskeyConfirmationRequired,
        ),
        ("WORKING", SessionStatus::Working),
        ("FAILED", SessionStatus::Failed),
    ];

    fn body(value: Value) -> SessionStatusBody {
        serde_json::from_value(value).unwrap_or_else(|e| panic!("body should decode: {e}"))
    }

    fn failed(reason: Value) -> StatusData {
        StatusData::from_parts(&SessionStatus::Failed, Some(json!({ "reason": reason })))
    }

    fn failed_reason(reason: Value) -> FailedReason {
        match failed(reason) {
            StatusData::Failed {
                reason: Some(reason),
            } => reason,
            other => panic!("expected a typed FAILED reason, got {other:?}"),
        }
    }

    #[test]
    fn session_status_decodes_the_seven_statuses() {
        for (wire, status) in ALL_STATUSES {
            assert_eq!(
                serde_json::from_value::<SessionStatus>(json!(wire)).ok(),
                Some(status.clone())
            );
            assert_eq!(SessionStatus::from_wire(wire), status);
            assert_eq!(status.as_str(), wire);
        }
    }

    #[test]
    fn unknown_session_status_keeps_its_string() {
        let status = serde_json::from_value::<SessionStatus>(json!("PAIRING_CODE")).ok();
        assert_eq!(
            status,
            Some(SessionStatus::Unknown("PAIRING_CODE".to_owned()))
        );
        assert_eq!(SessionStatus::from_wire("working").as_str(), "working");
        assert_eq!(
            SessionStatus::from_wire("working"),
            SessionStatus::Unknown("working".to_owned())
        );
    }

    /// AC4, first half.
    #[test]
    fn working_payload_decodes_timelock_and_capping() {
        let decoded = body(json!({
            "name": "default",
            "status": "WORKING",
            "statuses": [{ "status": "STARTING", "timestamp": 1_700_000_002_000_i64 }],
            "data": {
                "reachoutTimelock": {
                    "enforcementType": "RESTRICT_ALL_COMPANIONS",
                    "isActive": true,
                    "timeEnforcementEnds": 1_784_477_333
                },
                "messageCapping": {
                    "cappingStatus": "FIRST_WARNING",
                    "totalQuota": 1000,
                    "usedQuota": 640,
                    "cycleStart": 1_782_874_800,
                    "cycleEnd": 1_785_553_199,
                    "mvStatus": "NOT_ELIGIBLE",
                    "oteStatus": "NOT_ELIGIBLE"
                }
            }
        }));
        assert_eq!(decoded.status, SessionStatus::Working);
        assert_eq!(
            decoded.statuses,
            [StatusEntry {
                status: SessionStatus::Starting,
                timestamp: Some(1_700_000_002_000)
            }]
        );
        assert_eq!(
            decoded.data,
            StatusData::Working {
                reachout_timelock: Some(ReachoutTimelock {
                    enforcement_type: "RESTRICT_ALL_COMPANIONS".to_owned(),
                    is_active: true,
                    time_enforcement_ends: Some(1_784_477_333), // Unix s
                }),
                message_capping: Some(MessageCapping {
                    capping_status: CappingStatus::FirstWarning,
                    total_quota: 1000,
                    used_quota: 640,
                    cycle_start: Some(1_782_874_800), // Unix s
                    cycle_end: Some(1_785_553_199),   // Unix s
                    mv_status: Some("NOT_ELIGIBLE".to_owned()),
                    ote_status: Some("NOT_ELIGIBLE".to_owned()),
                }),
            }
        );

        // Only one of the two, and no cap (-1) with null cycle times.
        let capping_only = StatusData::from_parts(
            &SessionStatus::Working,
            Some(json!({ "messageCapping": {
                "cappingStatus": "NONE", "totalQuota": -1, "usedQuota": 0,
                "cycleStart": null, "cycleEnd": null
            }})),
        );
        assert_eq!(
            capping_only,
            StatusData::Working {
                reachout_timelock: None,
                message_capping: Some(MessageCapping {
                    capping_status: CappingStatus::None,
                    total_quota: -1,
                    used_quota: 0,
                    cycle_start: None,
                    cycle_end: None,
                    mv_status: None,
                    ote_status: None,
                }),
            }
        );
        let lifted = StatusData::from_parts(
            &SessionStatus::Working,
            Some(json!({ "reachoutTimelock": {
                "enforcementType": "DEFAULT", "isActive": false, "timeEnforcementEnds": null
            }, "messageCapping": null })),
        );
        assert_eq!(
            lifted,
            StatusData::Working {
                reachout_timelock: Some(ReachoutTimelock {
                    enforcement_type: "DEFAULT".to_owned(),
                    is_active: false,
                    time_enforcement_ends: None,
                }),
                message_capping: None,
            }
        );
    }

    /// AC4, second half: an unknown status, an unknown `cappingStatus` and an
    /// unknown `reason.event` decode into their fallbacks.
    #[test]
    fn unknown_status_capping_and_failure_event_fall_back() {
        let unknown = body(json!({
            "name": "default",
            "status": "HIBERNATING",
            "statuses": [{ "status": "HIBERNATING", "timestamp": 1 }],
            "data": { "wakeAt": 1_800_000_000 }
        }));
        assert_eq!(
            unknown.status,
            SessionStatus::Unknown("HIBERNATING".to_owned())
        );
        assert_eq!(
            unknown.statuses[0].status,
            SessionStatus::Unknown("HIBERNATING".to_owned())
        );
        assert_eq!(
            unknown.data,
            StatusData::Raw(json!({ "wakeAt": 1_800_000_000 }))
        );

        let capped = body(json!({
            "status": "WORKING",
            "data": { "messageCapping": {
                "cappingStatus": "THIRD_WARNING", "totalQuota": 1000, "usedQuota": 999
            }}
        }));
        match capped.data {
            StatusData::Working {
                message_capping: Some(capping),
                reachout_timelock: None,
            } => {
                assert_eq!(
                    capping.capping_status,
                    CappingStatus::Unknown("THIRD_WARNING".to_owned())
                );
                assert_eq!((capping.total_quota, capping.used_quota), (1000, 999));
            }
            other => panic!("expected typed capping, got {other:?}"),
        }

        let reason = json!({ "event": "AccountMigrated", "Reason": 499, "Note": "new" });
        let failed = body(json!({ "status": "FAILED", "data": { "reason": reason } }));
        match failed.data {
            StatusData::Failed {
                reason: Some(failure),
            } => {
                assert_eq!(
                    failure.event,
                    FailedEvent::Unknown("AccountMigrated".to_owned())
                );
                assert_eq!(failure.reason, Some(499));
                assert_eq!(failure.raw, reason);
            }
            other => panic!("expected a typed FAILED reason, got {other:?}"),
        }
    }

    #[test]
    fn passkey_statuses_decode_challenge_and_code() {
        // research sessions §4.8
        let challenge = StatusData::from_parts(
            &SessionStatus::PasskeyRequired,
            Some(json!({
                "challenge": "9WVUYm9AsQ", "timeout": 60000, "rpId": "web.whatsapp.com",
                "allowCredentials": [{ "id": "AX8bTgH2", "type": "public-key",
                                       "transports": ["internal", "hybrid"] }],
                "userVerification": "required", "extensions": {}
            })),
        );
        assert_eq!(
            challenge,
            StatusData::PasskeyChallenge(PasskeyChallenge {
                challenge: "9WVUYm9AsQ".to_owned(),
                timeout: Some(60_000),
                rp_id: Some("web.whatsapp.com".to_owned()),
                allow_credentials: vec![PasskeyCredential {
                    id: "AX8bTgH2".to_owned(),
                    kind: Some("public-key".to_owned()),
                    transports: vec!["internal".to_owned(), "hybrid".to_owned()],
                }],
                user_verification: Some("required".to_owned()),
                extensions: Some(json!({})),
            })
        );
        // `extensions` is optional (sessions §2.1).
        let minimal = StatusData::from_parts(
            &SessionStatus::PasskeyRequired,
            Some(json!({ "challenge": "c", "allowCredentials": [] })),
        );
        assert!(matches!(
            minimal,
            StatusData::PasskeyChallenge(PasskeyChallenge {
                extensions: None,
                ..
            })
        ));

        let code = StatusData::from_parts(
            &SessionStatus::PasskeyConfirmationRequired,
            Some(json!({ "code": "1234" })),
        );
        assert_eq!(
            code,
            StatusData::PasskeyConfirmation {
                code: "1234".to_owned()
            }
        );
    }

    /// Spec M1-15, R1 and R3: the core stores a status's data as JSON. It is
    /// WAHA's own shape, so whoever reads it back types it with `from_parts`.
    #[test]
    fn status_data_json_has_the_shape_waha_sends() {
        let timelock = json!({ "enforcementType": "RESTRICT_ALL_COMPANIONS", "isActive": true,
                               "timeEnforcementEnds": 1_784_477_333 });
        let capping = json!({ "cappingStatus": "FIRST_WARNING", "totalQuota": 1000, "usedQuota": 640,
                              "cycleStart": 1_782_874_800, "cycleEnd": 1_785_553_199,
                              "mvStatus": "NOT_ELIGIBLE", "oteStatus": "NOT_ELIGIBLE" });
        let challenge = json!({
            "challenge": "9WVUYm9AsQ", "timeout": 60000, "rpId": "web.whatsapp.com",
            "allowCredentials": [{ "id": "AX8bTgH2", "type": "public-key",
                                   "transports": ["internal", "hybrid"] }],
            "userVerification": "required", "extensions": {}
        });
        let reason = json!({ "reason": { "event": "ConnectFailure", "Reason": 403,
                                         "Message": "locked", "Raw": { "attrs": {} } } });
        for (status, data) in [
            (
                SessionStatus::Working,
                json!({ "reachoutTimelock": timelock }),
            ),
            (SessionStatus::Working, json!({ "messageCapping": capping })),
            (
                SessionStatus::Working,
                json!({ "reachoutTimelock": timelock, "messageCapping": capping }),
            ),
            (SessionStatus::PasskeyRequired, challenge),
            (
                SessionStatus::PasskeyConfirmationRequired,
                json!({ "code": "1234" }),
            ),
            (SessionStatus::Failed, reason),
            (SessionStatus::Failed, json!({ "reason": null })),
            (SessionStatus::ScanQrCode, json!({ "new": ["shape"] })),
        ] {
            let typed = StatusData::from_parts(&status, Some(data.clone()));
            assert_eq!(typed.to_json(), Some(data), "{status:?}");
        }
        assert_eq!(StatusData::None.to_json(), None);
    }

    /// Review finding: the derived `Debug` printed the passkey confirmation
    /// code and the WebAuthn challenge, so logging a status or its body
    /// would leak them. They print as `***`; the other fields still print.
    #[test]
    fn status_data_debug_hides_the_passkey_code_and_challenge() {
        let code = StatusData::from_parts(
            &SessionStatus::PasskeyConfirmationRequired,
            Some(json!({ "code": "8642" })),
        );
        let challenge = StatusData::from_parts(
            &SessionStatus::PasskeyRequired,
            Some(json!({
                "challenge": "Zx9QsecretQ", "timeout": 60000, "rpId": "web.whatsapp.com",
                "allowCredentials": [{ "id": "AX8bTgH2", "type": "public-key" }]
            })),
        );
        assert_eq!(
            code,
            StatusData::PasskeyConfirmation {
                code: "8642".to_owned()
            },
            "the value itself is kept"
        );
        let StatusData::PasskeyChallenge(inner) = &challenge else {
            panic!("expected a typed challenge, got {challenge:?}");
        };
        assert_eq!(inner.challenge, "Zx9QsecretQ", "the value itself is kept");
        let body = body(json!({
            "name": "default", "status": "PASSKEY_CONFIRMATION_REQUIRED",
            "data": { "code": "8642" }
        }));

        let printed = [
            ("8642", format!("{code:?}")),
            ("8642", format!("{code:#?}")),
            ("8642", format!("{body:?}")),
            ("8642", format!("{body:#?}")),
            ("Zx9QsecretQ", format!("{challenge:?}")),
            ("Zx9QsecretQ", format!("{challenge:#?}")),
            ("Zx9QsecretQ", format!("{inner:?}")),
            ("Zx9QsecretQ", format!("{inner:#?}")),
        ];
        for (secret, text) in &printed {
            assert!(!text.contains(secret), "{secret} leaked: {text}");
            assert!(text.contains("***"), "no redaction marker: {text}");
        }
        let challenge_text = format!("{inner:?}");
        for field in ["web.whatsapp.com", "60000", "AX8bTgH2", "public-key"] {
            assert!(challenge_text.contains(field), "{field}: {challenge_text}");
        }
        assert!(format!("{body:?}").contains("PasskeyConfirmationRequired"));
    }

    /// R11: all six events from research sessions §4.12 / engines §2.7, with
    /// their PascalCase fields.
    #[test]
    fn gows_failed_reasons_map_to_events_and_keep_raw() {
        let cases = [
            (
                json!({ "event": "LoggedOut", "Reason": 401 }),
                FailedEvent::LoggedOut,
                Some(401),
                None,
                None,
                None,
            ),
            (
                json!({ "event": "TemporaryBan", "Code": 101, "Expire": 86_400_000_000_000_i64 }),
                FailedEvent::TemporaryBan,
                None,
                Some(101),
                Some(86_400_000_000_000),
                None,
            ),
            (
                json!({ "event": "ClientOutdated" }),
                FailedEvent::ClientOutdated,
                None,
                None,
                None,
                None,
            ),
            (
                json!({ "event": "StreamReplaced" }),
                FailedEvent::StreamReplaced,
                None,
                None,
                None,
                None,
            ),
            (
                json!({ "event": "ConnectFailure", "Reason": 403, "Message": "locked",
                        "Raw": { "attrs": { "reason": "403" } } }),
                FailedEvent::ConnectFailure,
                Some(403),
                None,
                None,
                Some("locked"),
            ),
            (
                json!({ "event": "CATRefreshError" }),
                FailedEvent::CatRefreshError,
                None,
                None,
                None,
                None,
            ),
        ];
        for (raw, event, reason, code, expire, message) in cases {
            let failure = failed_reason(raw.clone());
            assert_eq!(failure.event, event, "{raw}");
            assert_eq!(failure.reason, reason, "{raw}");
            assert_eq!(failure.code, code, "{raw}");
            assert_eq!(failure.expire, expire, "{raw}");
            assert_eq!(failure.message.as_deref(), message, "{raw}");
            assert_eq!(failure.raw, raw);
        }

        // Only the PascalCase keys count: lowercase ones stay in `raw` only.
        let lowercase = failed_reason(json!({ "event": "TemporaryBan", "code": 101, "expire": 5 }));
        assert_eq!((lowercase.code, lowercase.expire), (None, None));
        // A field of the wrong type is left out instead of failing.
        let odd = failed_reason(json!({ "event": "LoggedOut", "Reason": "401" }));
        assert_eq!(odd.reason, None);
        assert_eq!(odd.raw["Reason"], json!("401"));
    }

    /// Spec M2-03, R7: the open sets pass through as the strings WAHA sent,
    /// the ones this build doesn't know too.
    #[test]
    fn open_set_values_name_themselves_as_sent() {
        for event in [
            "LoggedOut",
            "TemporaryBan",
            "ClientOutdated",
            "StreamReplaced",
            "ConnectFailure",
            "CATRefreshError",
            "AccountMigrated",
        ] {
            let failure = failed_reason(json!({ "event": event }));
            assert_eq!(failure.event.as_str(), event);
        }
        for status in [
            "NONE",
            "FIRST_WARNING",
            "SECOND_WARNING",
            "CAPPED",
            "THIRD_WARNING",
        ] {
            let capping = serde_json::from_value::<CappingStatus>(json!(status));
            assert_eq!(capping.expect("decodes").as_str(), status);
        }
    }

    /// #181: GOWS's `Expire` is how long the ban lasts (whatsmeow's
    /// `TemporaryBan.Expire` is a Go `time.Duration`, which serialises as
    /// nanoseconds). Research engines §2.7's example is 24 hours.
    #[test]
    fn temporary_ban_duration_is_expire_in_nanoseconds() {
        let ban = |expire: Value| {
            failed_reason(json!({ "event": "TemporaryBan", "Code": 101, "Expire": expire }))
        };
        assert_eq!(
            ban(json!(86_400_000_000_000_i64)).ban_duration(),
            Some(Duration::from_secs(24 * 60 * 60))
        );
        assert_eq!(
            ban(json!(1_500_000_000)).ban_duration(),
            Some(Duration::from_millis(1_500))
        );
        assert_eq!(ban(json!(0)).ban_duration(), None, "0 means unknown");
        assert_eq!(ban(json!(-5)).ban_duration(), None);
        assert_eq!(
            failed_reason(json!({ "event": "TemporaryBan", "Code": 101 })).ban_duration(),
            None
        );
        // The largest Go duration converts without wrapping or panicking.
        assert_eq!(
            ban(json!(i64::MAX)).ban_duration(),
            Some(Duration::from_nanos(i64::MAX.unsigned_abs()))
        );
    }

    #[test]
    fn null_or_missing_data_is_none_for_every_status() {
        let mut statuses: Vec<SessionStatus> = ALL_STATUSES.into_iter().map(|(_, s)| s).collect();
        statuses.push(SessionStatus::Unknown("NEW".to_owned()));
        for status in statuses {
            assert_eq!(
                StatusData::from_parts(&status, None),
                StatusData::None,
                "{status:?}"
            );
            assert_eq!(
                StatusData::from_parts(&status, Some(Value::Null)),
                StatusData::None,
                "{status:?}"
            );
        }
        assert_eq!(body(json!({ "status": "STOPPED" })).data, StatusData::None);
        assert_eq!(
            body(json!({ "status": "STOPPED", "data": null })).data,
            StatusData::None
        );
        assert_eq!(failed(Value::Null), StatusData::Failed { reason: None });
    }

    #[test]
    fn unexpected_data_shapes_fall_back_to_raw() {
        let cases = [
            (
                SessionStatus::Stopped,
                json!({ "reason": "stopped by user" }),
            ),
            (SessionStatus::ScanQrCode, json!({ "qr": "data" })),
            (SessionStatus::Working, json!({ "something": "else" })),
            (
                SessionStatus::Working,
                json!({ "reachoutTimelock": { "isActive": "yes" } }),
            ),
            (SessionStatus::Working, json!([1, 2])),
            (SessionStatus::PasskeyRequired, json!({ "timeout": 60000 })),
            (SessionStatus::PasskeyRequired, json!("challenge")),
            (
                SessionStatus::PasskeyConfirmationRequired,
                json!({ "code": 1234 }),
            ),
            (SessionStatus::Failed, json!({ "message": "no reason key" })),
            (SessionStatus::Failed, json!({ "reason": "a string" })),
            (SessionStatus::Failed, json!({ "reason": { "Code": 101 } })),
            (SessionStatus::Failed, json!("FAILED")),
            (
                SessionStatus::Unknown("NEW".to_owned()),
                json!({ "anything": true }),
            ),
        ];
        for (status, data) in cases {
            assert_eq!(
                StatusData::from_parts(&status, Some(data.clone())),
                StatusData::Raw(data.clone()),
                "{status:?} with {data}"
            );
        }
    }

    #[test]
    fn me_info_decodes_envelope_examples() {
        // receiving §2: the full `me`.
        let full: MeInfo = serde_json::from_value(json!({
            "id": "71111111111@c.us", "lid": "123@lid", "jid": "123:12@s.whatsapp.net",
            "pushName": "~", "reachoutTimelock": null, "messageCapping": null
        }))
        .expect("receiving §2 me decodes");
        assert_eq!(
            full,
            MeInfo {
                id: "71111111111@c.us".to_owned(),
                lid: Some("123@lid".to_owned()),
                jid: Some("123:12@s.whatsapp.net".to_owned()),
                push_name: Some("~".to_owned()),
                reachout_timelock: None,
                message_capping: None,
            }
        );
        // sessions §4.11: only id and pushName.
        let minimal: MeInfo =
            serde_json::from_value(json!({ "id": "71111111111@c.us", "pushName": "~" }))
                .expect("sessions §4.11 me decodes");
        assert_eq!((minimal.lid, minimal.jid), (None, None));
        // With a timelock and capping (as in the working-* fixtures).
        let restricted: MeInfo = serde_json::from_value(json!({
            "id": "1@c.us", "pushName": "x",
            "reachoutTimelock": { "enforcementType": "DEFAULT", "isActive": true, "timeEnforcementEnds": 1 },
            "messageCapping": { "cappingStatus": "CAPPED", "totalQuota": 10, "usedQuota": 10 }
        }))
        .expect("me with restrictions decodes");
        assert_eq!(
            restricted.reachout_timelock.map(|t| t.is_active),
            Some(true)
        );
        assert_eq!(
            restricted.message_capping.map(|c| c.capping_status),
            Some(CappingStatus::Capped)
        );
    }

    /// Review finding: Go writes an empty slice as `null`, so GOWS may send
    /// `null` lists in the passkey challenge.
    #[test]
    fn passkey_challenge_treats_null_lists_as_empty() {
        let challenge = StatusData::from_parts(
            &SessionStatus::PasskeyRequired,
            Some(json!({ "challenge": "c", "allowCredentials": null })),
        );
        match challenge {
            StatusData::PasskeyChallenge(challenge) => {
                assert!(challenge.allow_credentials.is_empty())
            }
            other => panic!("expected a typed challenge, got {other:?}"),
        }
        let credential = StatusData::from_parts(
            &SessionStatus::PasskeyRequired,
            Some(json!({ "challenge": "c",
                         "allowCredentials": [{ "id": "x", "type": "public-key", "transports": null }] })),
        );
        match credential {
            StatusData::PasskeyChallenge(challenge) => {
                assert_eq!(challenge.allow_credentials.len(), 1);
                assert!(challenge.allow_credentials[0].transports.is_empty());
            }
            other => panic!("expected a typed challenge, got {other:?}"),
        }
    }

    /// Review finding: a malformed timelock must not hide a valid capping
    /// (and the other way round).
    #[test]
    fn working_keeps_a_good_restriction_next_to_a_bad_one() {
        let capping = json!({ "cappingStatus": "CAPPED", "totalQuota": 1000, "usedQuota": 1000 });
        let bad_timelock = json!({ "enforcementType": "DEFAULT", "isActive": "yes" });
        let mixed = StatusData::from_parts(
            &SessionStatus::Working,
            Some(json!({ "reachoutTimelock": bad_timelock, "messageCapping": capping })),
        );
        match mixed {
            StatusData::Working {
                reachout_timelock: None,
                message_capping: Some(capping),
            } => {
                assert_eq!(capping.capping_status, CappingStatus::Capped);
            }
            other => panic!("expected the capping to survive, got {other:?}"),
        }
        let timelock = json!({ "enforcementType": "DEFAULT", "isActive": true });
        let mixed = StatusData::from_parts(
            &SessionStatus::Working,
            Some(json!({ "reachoutTimelock": timelock, "messageCapping": { "cappingStatus": 1 } })),
        );
        assert!(matches!(
            mixed,
            StatusData::Working {
                reachout_timelock: Some(_),
                message_capping: None
            }
        ));
        // When nothing decodes, the data is kept whole.
        let both_bad = json!({ "reachoutTimelock": { "isActive": 1 }, "messageCapping": [] });
        assert_eq!(
            StatusData::from_parts(&SessionStatus::Working, Some(both_bad.clone())),
            StatusData::Raw(both_bad)
        );
    }

    /// Review finding: a malformed restriction next to a `null` one must not
    /// look like "no restriction" (the 475 banner would never show). With
    /// nothing typed, the data is kept whole.
    #[test]
    fn working_keeps_data_raw_when_a_key_is_malformed_and_none_decodes() {
        for data in [
            json!({ "reachoutTimelock": null, "messageCapping": { "cappingStatus": 1 } }),
            json!({ "reachoutTimelock": { "isActive": "yes" }, "messageCapping": null }),
            json!({ "messageCapping": { "cappingStatus": "CAPPED" } }),
        ] {
            assert_eq!(
                StatusData::from_parts(&SessionStatus::Working, Some(data.clone())),
                StatusData::Raw(data.clone()),
                "{data}"
            );
        }
        // Only nulls, or an empty object, fit the shape: no restriction.
        for data in [
            json!({ "reachoutTimelock": null, "messageCapping": null }),
            json!({ "messageCapping": null }),
            json!({}),
        ] {
            assert_eq!(
                StatusData::from_parts(&SessionStatus::Working, Some(data.clone())),
                StatusData::Working {
                    reachout_timelock: None,
                    message_capping: None
                },
                "{data}"
            );
        }
    }

    /// Review finding: one odd `statuses` entry must not fail the event.
    #[test]
    fn odd_statuses_entries_are_skipped_or_kept_leniently() {
        let decoded = body(json!({
            "name": "default",
            "status": "WORKING",
            "statuses": [
                { "status": null, "timestamp": 1 },
                { "status": "STARTING", "timestamp": 1.7e12 },
                { "status": "WORKING", "timestamp": "soon" },
                "garbage",
                { "status": "WORKING", "timestamp": 2 }
            ]
        }));
        assert_eq!(decoded.status, SessionStatus::Working);
        assert_eq!(
            decoded.statuses,
            [
                StatusEntry {
                    status: SessionStatus::Starting,
                    timestamp: Some(1_700_000_000_000)
                },
                StatusEntry {
                    status: SessionStatus::Working,
                    timestamp: None
                },
                StatusEntry {
                    status: SessionStatus::Working,
                    timestamp: Some(2)
                },
            ]
        );
        assert!(
            body(json!({ "status": "STOPPED", "statuses": "garbage" }))
                .statuses
                .is_empty()
        );
    }

    /// `me` is on every envelope, so a malformed restriction must not fail it.
    #[test]
    fn me_info_survives_malformed_restrictions() {
        let me: MeInfo = serde_json::from_value(json!({
            "id": "1@c.us", "pushName": "x",
            "reachoutTimelock": { "isActive": "soon" },
            "messageCapping": { "cappingStatus": 3 }
        }))
        .expect("me decodes despite malformed restrictions");
        assert_eq!(me.id, "1@c.us");
        assert_eq!(me.push_name.as_deref(), Some("x"));
        assert_eq!((me.reachout_timelock, me.message_capping), (None, None));
    }

    /// Review finding: `me` is on every envelope, so a non-string `lid`,
    /// `jid` or `pushName` must give `None` instead of failing it. `id` is
    /// the account itself and stays required.
    #[test]
    fn me_info_survives_non_string_text_fields() {
        for odd in [
            json!(123),
            json!(true),
            json!(["123@lid"]),
            json!({ "x": 1 }),
        ] {
            let me = serde_json::from_value::<MeInfo>(json!({
                "id": "1@c.us", "lid": odd, "jid": odd, "pushName": odd,
                "messageCapping": { "cappingStatus": "CAPPED", "totalQuota": 10, "usedQuota": 10 }
            }));
            let me = me.map(|me| {
                (
                    me.id,
                    me.lid,
                    me.jid,
                    me.push_name,
                    me.message_capping.is_some(),
                )
            });
            assert_eq!(
                me.ok(),
                Some(("1@c.us".to_owned(), None, None, None, true)),
                "{odd}"
            );
        }
        assert!(
            serde_json::from_value::<MeInfo>(json!({ "id": 1, "pushName": "x" })).is_err(),
            "a non-string id is still an error"
        );
    }

    /// AC6: the research examples of the `session.status` payload.
    #[test]
    fn session_status_body_decodes_research_examples() {
        // sessions §4.11, with a name and `data: null`.
        let with_name = body(json!({
            "name": "default", "status": "WORKING",
            "statuses": [
                { "status": "STOPPED", "timestamp": 1_700_000_001_000_i64 },
                { "status": "STARTING", "timestamp": 1_700_000_002_000_i64 },
                { "status": "WORKING", "timestamp": 1_700_000_003_000_i64 }
            ],
            "data": null
        }));
        assert_eq!(with_name.name.as_deref(), Some("default"));
        assert_eq!(with_name.statuses.len(), 3);
        assert_eq!(with_name.statuses[2].timestamp, Some(1_700_000_003_000)); // Unix ms
        assert_eq!(with_name.data, StatusData::None);

        // receiving §4.1 without a name ("present in some examples").
        let without_name = body(json!({ "status": "SCAN_QR_CODE", "statuses": [], "data": null }));
        assert_eq!(
            (without_name.name, without_name.status),
            (None, SessionStatus::ScanQrCode)
        );

        // engines §2.7: no name, no statuses.
        let ban = body(json!({ "status": "FAILED",
            "data": { "reason": { "event": "TemporaryBan", "Code": 101, "Expire": 86_400_000_000_000_i64 } } }));
        assert!(ban.statuses.is_empty());
        match ban.data {
            StatusData::Failed {
                reason: Some(reason),
            } => {
                assert_eq!(reason.event, FailedEvent::TemporaryBan);
                assert_eq!(reason.code, Some(101));
                assert_eq!(reason.ban_duration(), Some(Duration::from_secs(86_400)));
            }
            other => panic!("expected a TemporaryBan, got {other:?}"),
        }

        // `statuses: null` is treated as empty.
        assert!(
            body(json!({ "status": "STOPPED", "statuses": null }))
                .statuses
                .is_empty()
        );
    }

    fn arb_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<f64>().prop_map(Value::from),
            "\\PC{0,8}".prop_map(Value::from),
            proptest::sample::select(vec![
                "FIRST_WARNING",
                "TemporaryBan",
                "public-key",
                "LoggedOut"
            ])
            .prop_map(Value::from),
        ];
        let key = proptest::sample::select(vec![
            "reason",
            "event",
            "Code",
            "Expire",
            "Reason",
            "Message",
            "code",
            "challenge",
            "allowCredentials",
            "reachoutTimelock",
            "messageCapping",
            "enforcementType",
            "isActive",
            "cappingStatus",
            "totalQuota",
            "usedQuota",
            "id",
            "x",
        ]);
        leaf.prop_recursive(4, 32, 5, move |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..4).prop_map(Value::Array),
                proptest::collection::btree_map(key.clone(), inner, 0..5).prop_map(|m| {
                    Value::Object(m.into_iter().map(|(k, v)| (k.to_owned(), v)).collect())
                }),
            ]
        })
    }

    fn arb_status() -> impl Strategy<Value = SessionStatus> {
        prop_oneof![
            proptest::sample::select(ALL_STATUSES.map(|(_, s)| s).to_vec()),
            "[A-Z_]{1,12}".prop_map(|s| SessionStatus::from_wire(&s)),
        ]
    }

    proptest! {
        /// What was typed once comes back the same from its JSON.
        #[test]
        fn prop_status_data_survives_its_json(
            status in arb_status(),
            data in proptest::option::of(arb_json()),
        ) {
            let typed = StatusData::from_parts(&status, data);
            let again = StatusData::from_parts(&status, typed.to_json());
            prop_assert_eq!(again, typed);
        }

        #[test]
        fn prop_status_data_from_parts_is_total(
            status in arb_status(),
            data in proptest::option::of(arb_json()),
        ) {
            let typed = StatusData::from_parts(&status, data.clone());
            // Nothing is lost: an untyped shape comes back whole.
            if let StatusData::Raw(raw) = &typed {
                prop_assert_eq!(Some(raw), data.as_ref());
            }
            if data.as_ref().is_none_or(Value::is_null) {
                prop_assert_eq!(typed, StatusData::None);
            }
        }
    }
}
