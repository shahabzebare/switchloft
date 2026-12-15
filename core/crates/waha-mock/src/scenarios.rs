//! The named session scenarios (spec M2-01, R9).

use std::fmt;
use std::str::FromStr;

/// What a session does on the mock clock, for
/// [`crate::MockHandle::start_scenario`] and `--scenario`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// `qr_expire`
    QrExpire,
    /// `qr_success`
    QrSuccess,
    /// `phone_code`
    PhoneCode,
    /// `passkey`
    Passkey,
    /// `restricted`
    Restricted,
    /// `failed:<reason>`
    Failed(Failure),
}

/// Why a session goes `FAILED`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// `LoggedOut`
    LoggedOut,
    /// `TemporaryBan`
    TemporaryBan,
    /// `ClientOutdated`
    ClientOutdated,
    /// `StreamReplaced`
    StreamReplaced,
    /// `ConnectFailure`
    ConnectFailure,
    /// `CATRefreshError`
    CatRefreshError,
    /// `none`: FAILED with no data.
    NoData,
}

impl Failure {
    /// The name after `failed:`.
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
}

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
}

impl fmt::Display for Scenario {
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
#[error("unknown scenario {0:?}")]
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
