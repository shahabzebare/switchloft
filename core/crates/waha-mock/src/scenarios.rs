//! The named session scenarios (spec M2-01, R9), as data: each is a list of
//! steps that the state machine in [`crate::sessions`] plays on the mock
//! clock. The payloads are those of the #9 fixtures in
//! `tools/fixtures/events/*/session.status/`, and of research sessions §4.8
//! and §4.12 where there is no fixture.
//!
//! STARTING isn't in the lists, because connecting always begins with it.

use std::fmt;
use std::str::FromStr;

use serde_json::{Value, json};

use crate::MockError;
use crate::config::Engine;

/// What a session does on the mock clock, for
/// [`crate::MockHandle::start_scenario`], `POST /__mock/scenario` and
/// `--scenario`.
///
/// Each goes STARTING first and takes its next step at once; from there only
/// [`crate::MockHandle::advance_clock`] and the calls a user makes move it. A
/// scenario ends early when its session is stopped, restarted, logged out or
/// deleted, or when another one starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// `qr_expire`: SCAN_QR_CODE with the codes `qr-1` to `qr-6`, the first
    /// for 60 s and the others for 20 s, then FAILED.
    QrExpire,
    /// `qr_success`: `qr-1` for 60 s, then WORKING 10 s into `qr-2`.
    QrSuccess,
    /// `phone_code`: SCAN_QR_CODE, for as long as nobody asks for a code;
    /// WORKING 10 s after `POST …/auth/request-code`.
    PhoneCode,
    /// `passkey` (GOWS only): PASSKEY_REQUIRED, then
    /// PASSKEY_CONFIRMATION_REQUIRED once the assertion is posted, then
    /// WORKING once the code is confirmed.
    Passkey,
    /// `restricted`: WORKING with a reach-out timelock, 60 s later with
    /// message capping (`FIRST_WARNING`, 640 of 1000), 60 s later `CAPPED`,
    /// and 60 s later both are lifted. A session that is WORKING already
    /// doesn't go STARTING first.
    Restricted,
    /// `failed:<reason>`: FAILED. Only GOWS says why.
    Failed(Failure),
}

/// Why a session goes FAILED: `data.reason` on GOWS (research sessions
/// §4.12). [`Failure::LoggedOut`] also removes the session's login.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `LoggedOut`, with `Reason` 401.
    LoggedOut,
    /// `TemporaryBan`, with `Code` 101 and an `Expire` of 24 hours (in ns).
    TemporaryBan,
    /// `ClientOutdated`.
    ClientOutdated,
    /// `StreamReplaced`.
    StreamReplaced,
    /// `ConnectFailure`, with `Reason`, `Message` and `Raw`.
    ConnectFailure,
    /// `CATRefreshError`.
    CatRefreshError,
    /// `none`: no `data` at all, on any engine.
    NoData,
}

impl Failure {
    /// The name after `failed:`, which is also `reason.event`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::LoggedOut => "LoggedOut",
            Self::TemporaryBan => "TemporaryBan",
            Self::ClientOutdated => "ClientOutdated",
            Self::StreamReplaced => "StreamReplaced",
            Self::ConnectFailure => "ConnectFailure",
            Self::CatRefreshError => "CATRefreshError",
            Self::NoData => "none",
        }
    }

    /// `payload.data` of the FAILED status.
    pub(crate) fn data(self, engine: Engine) -> Value {
        if engine != Engine::Gows || self == Self::NoData {
            return Value::Null;
        }
        let mut reason = match self {
            Self::LoggedOut => json!({ "Reason": 401 }),
            Self::TemporaryBan => json!({ "Code": 101, "Expire": 86_400_000_000_000_i64 }),
            // Research doesn't show `Raw`; clients must keep it as it comes.
            Self::ConnectFailure => json!({
                "Reason": 400,
                "Message": "bad request",
                "Raw": { "attrs": { "reason": "400" } },
            }),
            _ => json!({}),
        };
        reason["event"] = json!(self.as_str());
        json!({ "reason": reason })
    }
}

/// One entry of a scenario.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    /// Make the change this many seconds after the step before.
    After(u32, Change),
    /// Wait, however long it takes, until the user has done this.
    Wait(UserAction),
}

/// What happens to the session in one step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// SCAN_QR_CODE, with the code `qr-<n>`.
    Qr(u8),
    PasskeyRequired,
    PasskeyConfirmationRequired,
    /// WORKING, logged in.
    Working,
    Failed(Failure),
    /// WORKING again, with the timelock set or lifted.
    Timelock {
        active: bool,
    },
    /// WORKING again, with this message capping.
    Capping(Capping),
}

/// A call that moves a scenario on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UserAction {
    /// `POST …/auth/request-code`
    RequestCode,
    /// `POST …/auth/passkey`
    PasskeyAssertion,
    /// `POST …/auth/passkey/confirm`
    PasskeyConfirm,
}

/// A message capping state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Capping {
    /// No cap.
    None,
    FirstWarning,
    Capped,
}

/// What a session that is still logged in does when it starts.
pub(crate) const LOGGED_IN: &[Step] = &[Step::After(0, Change::Working)];

const QR_EXPIRE: &[Step] = &[
    Step::After(0, Change::Qr(1)),
    Step::After(60, Change::Qr(2)),
    Step::After(20, Change::Qr(3)),
    Step::After(20, Change::Qr(4)),
    Step::After(20, Change::Qr(5)),
    Step::After(20, Change::Qr(6)),
    Step::After(20, Change::Failed(Failure::NoData)),
];

const QR_SUCCESS: &[Step] = &[
    Step::After(0, Change::Qr(1)),
    Step::After(60, Change::Qr(2)),
    Step::After(10, Change::Working),
];

/// The 10 s are the user typing the code, so WORKING never overtakes the
/// answer that holds it.
const PHONE_CODE: &[Step] = &[
    Step::After(0, Change::Qr(1)),
    Step::Wait(UserAction::RequestCode),
    Step::After(10, Change::Working),
];

const PASSKEY: &[Step] = &[
    Step::After(0, Change::PasskeyRequired),
    Step::Wait(UserAction::PasskeyAssertion),
    Step::After(0, Change::PasskeyConfirmationRequired),
    Step::Wait(UserAction::PasskeyConfirm),
    Step::After(0, Change::Working),
];

/// `data` holds one restriction at a time (research receiving §4.1), so
/// lifting both takes two envelopes.
const RESTRICTED: &[Step] = &[
    Step::After(0, Change::Timelock { active: true }),
    Step::After(60, Change::Capping(Capping::FirstWarning)),
    Step::After(60, Change::Capping(Capping::Capped)),
    Step::After(60, Change::Timelock { active: false }),
    Step::After(0, Change::Capping(Capping::None)),
];

impl Scenario {
    /// Every scenario.
    pub const ALL: [Self; 12] = [
        Self::QrExpire,
        Self::QrSuccess,
        Self::PhoneCode,
        Self::Passkey,
        Self::Restricted,
        Self::Failed(Failure::LoggedOut),
        Self::Failed(Failure::TemporaryBan),
        Self::Failed(Failure::ClientOutdated),
        Self::Failed(Failure::StreamReplaced),
        Self::Failed(Failure::ConnectFailure),
        Self::Failed(Failure::CatRefreshError),
        Self::Failed(Failure::NoData),
    ];

    /// The steps after STARTING.
    pub(crate) fn steps(self) -> Vec<Step> {
        match self {
            Self::QrExpire => QR_EXPIRE.to_vec(),
            Self::QrSuccess => QR_SUCCESS.to_vec(),
            Self::PhoneCode => PHONE_CODE.to_vec(),
            Self::Passkey => PASSKEY.to_vec(),
            Self::Restricted => RESTRICTED.to_vec(),
            Self::Failed(failure) => vec![Step::After(0, Change::Failed(failure))],
        }
    }

    /// Whether the session pairs in it, so it can't be logged in before.
    pub(crate) fn pairs(self) -> bool {
        match self {
            Self::QrExpire | Self::QrSuccess | Self::PhoneCode | Self::Passkey => true,
            Self::Restricted | Self::Failed(_) => false,
        }
    }

    /// Refuses a scenario that can't happen on `engine`: only GOWS pairs with
    /// a passkey (research sessions §7.2).
    pub(crate) fn check(self, engine: Engine) -> Result<(), MockError> {
        if self == Self::Passkey && engine != Engine::Gows {
            return Err(MockError::InvalidScenario(format!(
                "{self} needs the engine GOWS, and this is {engine}"
            )));
        }
        Ok(())
    }
}

impl fmt::Display for Scenario {
    /// The name that `--scenario` and `POST /__mock/scenario` take.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QrExpire => f.write_str("qr_expire"),
            Self::QrSuccess => f.write_str("qr_success"),
            Self::PhoneCode => f.write_str("phone_code"),
            Self::Passkey => f.write_str("passkey"),
            Self::Restricted => f.write_str("restricted"),
            Self::Failed(failure) => write!(f, "failed:{}", failure.as_str()),
        }
    }
}

/// A scenario name the mock doesn't know.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown scenario {0:?}: use {names}", names = Scenario::ALL.map(|s| s.to_string()).join(", "))]
pub struct UnknownScenario(pub String);

impl FromStr for Scenario {
    type Err = UnknownScenario;

    /// Parses a scenario name, ignoring case.
    fn from_str(name: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|scenario| scenario.to_string().eq_ignore_ascii_case(name))
            .ok_or_else(|| UnknownScenario(name.to_owned()))
    }
}

/// The code for pairing by phone number (research sessions §4.7).
pub(crate) const PAIRING_CODE: &str = "ABCD-ABCD";

/// `PasskeyChallenge` (research sessions §4.8).
pub(crate) fn passkey_challenge() -> Value {
    json!({
        "challenge": "9WVUYm9AsQ",
        "timeout": 60000,
        "rpId": "web.whatsapp.com",
        "allowCredentials": [{
            "id": "AX8bTgH2",
            "type": "public-key",
            "transports": ["internal", "hybrid"],
        }],
        "userVerification": "required",
        "extensions": {},
    })
}

/// `PasskeyConfirmationResponse` (research sessions §4.8).
pub(crate) fn passkey_confirmation() -> Value {
    json!({ "code": "1234" })
}

/// `ReachoutTimelockData` (research sessions §4.4), active or not.
pub(crate) fn timelock(active: bool) -> Value {
    if active {
        json!({
            "enforcementType": "RESTRICT_ALL_COMPANIONS",
            "isActive": true,
            "timeEnforcementEnds": 1_784_477_333,
        })
    } else {
        json!({ "enforcementType": "DEFAULT", "isActive": false, "timeEnforcementEnds": null })
    }
}

/// `MessageCappingData` (research sessions §4.5). A quota of -1 is no cap.
pub(crate) fn capping(capping: Capping) -> Value {
    let (status, total, used, cycle) = match capping {
        Capping::None => ("NONE", -1, 0, None),
        Capping::FirstWarning => (
            "FIRST_WARNING",
            1000,
            640,
            Some((1_782_874_800, 1_785_553_199)),
        ),
        Capping::Capped => ("CAPPED", 1000, 1000, Some((1_782_874_800, 1_785_553_199))),
    };
    json!({
        "cappingStatus": status,
        "totalQuota": total,
        "usedQuota": used,
        "cycleStart": cycle.map(|(start, _)| start),
        "cycleEnd": cycle.map(|(_, end)| end),
        "mvStatus": "NOT_ELIGIBLE",
        "oteStatus": "NOT_ELIGIBLE",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scenarios_parse_ignoring_case_and_round_trip() {
        for scenario in Scenario::ALL {
            let name = scenario.to_string();
            assert_eq!(name.parse(), Ok(scenario));
            assert_eq!(name.to_uppercase().parse(), Ok(scenario), "{name}");
        }
        assert_eq!(
            "failed:TemporaryBan".parse(),
            Ok(Scenario::Failed(Failure::TemporaryBan))
        );
    }

    #[test]
    fn an_unknown_scenario_name_lists_the_known_ones() {
        let error = "failed".parse::<Scenario>().expect_err("no reason given");
        let message = error.to_string();
        assert!(message.contains("\"failed\""), "{message}");
        for scenario in Scenario::ALL {
            assert!(message.contains(&scenario.to_string()), "{message}");
        }
    }
}
