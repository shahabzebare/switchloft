//! The core's errors as [`BridgeError`] (spec M1-16, R6).
//!
//! Each message is the core's own text. It never holds the server's answer,
//! which can repeat phone numbers and a session's config, or the name of a
//! keychain entry.

#[cfg(test)]
mod tests;

use std::error::Error as _;

use switchloft_core::StoreError;
use switchloft_core::app::SettingError;
use switchloft_core::avatars::AvatarError;
use switchloft_core::caps::Reason;
use switchloft_core::inbox::InboxError;
use switchloft_core::media::MediaError;
use switchloft_core::outbox::OutboxError;
use switchloft_core::servers::{
    AddServerError, ApiError, NetworkKind, ProbeStep, ServersError, UpdateServerError,
};
use switchloft_core::sessions::ActionError;
use switchloft_core::sync::ingest::IngestError;
use switchloft_core::sync::{RemoteError, SyncError};

use crate::dto::{BridgeError, ErrorCode};

impl BridgeError {
    /// An error without a trace id.
    pub(crate) fn new(code: ErrorCode, message: impl ToString) -> Self {
        Self {
            code,
            message: message.to_string(),
            trace_id: None,
            retry_after_secs: None,
        }
    }
}

impl From<StoreError> for BridgeError {
    /// See [`store_error`].
    fn from(error: StoreError) -> Self {
        store_error(&error)
    }
}

/// A store error, with its cause, which the error's own text leaves out: a
/// disk that is full, or a database from a newer app. Neither repeats a
/// stored value.
fn store_error(error: &StoreError) -> BridgeError {
    let mut message = error.to_string();
    let mut cause = error.source();
    while let Some(error) = cause {
        message = format!("{message}: {error}");
        cause = error.source();
    }
    BridgeError::new(ErrorCode::Store, message)
}

impl From<SettingError> for BridgeError {
    fn from(error: SettingError) -> Self {
        match error {
            SettingError::Store(error) => error.into(),
            error => Self::new(ErrorCode::InvalidInput, error),
        }
    }
}

impl From<ServersError> for BridgeError {
    fn from(error: ServersError) -> Self {
        // The error's own text names the keychain entry.
        if let Some(problem) = error.key_problem() {
            return Self::new(ErrorCode::Keychain, problem);
        }
        match error {
            ServersError::Store(error) => error.into(),
            error => Self::new(ErrorCode::Internal, error),
        }
    }
}

impl From<ApiError> for BridgeError {
    fn from(error: ApiError) -> Self {
        Self {
            trace_id: error.trace_id().map(str::to_owned),
            ..Self::new(api_code(&error), error)
        }
    }
}

impl From<AddServerError> for BridgeError {
    fn from(error: AddServerError) -> Self {
        let text = error.to_string();
        let code = match error {
            AddServerError::InvalidUrl(_) => ErrorCode::InvalidUrl,
            AddServerError::InvalidKey => ErrorCode::InvalidKey,
            AddServerError::Unreachable(_) => ErrorCode::Unreachable,
            AddServerError::Tls => ErrorCode::Tls,
            AddServerError::NotWaha => ErrorCode::NotWaha,
            AddServerError::WrongKey => ErrorCode::WrongKey,
            AddServerError::NeedsSessionName => ErrorCode::NeedsSessionName,
            AddServerError::ScopedSessionNotFound => ErrorCode::ScopedSessionNotFound,
            AddServerError::AlreadyAdded => ErrorCode::AlreadyAdded,
            AddServerError::Api { step, source } => {
                return Self {
                    code: answer_code(step, &source),
                    message: format!("{text}: {source}"),
                    trace_id: source.trace_id().map(str::to_owned),
                    retry_after_secs: None,
                };
            }
            AddServerError::Local(error) => return error.into(),
            // `AddServerError` can get more cases.
            _ => ErrorCode::Internal,
        };
        Self::new(code, text)
    }
}

impl From<UpdateServerError> for BridgeError {
    fn from(error: UpdateServerError) -> Self {
        match error {
            UpdateServerError::Rejected(error) => error.into(),
            UpdateServerError::UnknownServer => Self::new(ErrorCode::NotFound, error),
            UpdateServerError::KeyMissing => Self::new(ErrorCode::KeyMissing, error),
            error => Self::new(ErrorCode::Internal, error),
        }
    }
}

impl From<ActionError> for BridgeError {
    /// The reason an action isn't allowed is in the message. A key that may
    /// not do it is `Forbidden`, whether the server said so now or before.
    fn from(error: ActionError) -> Self {
        let code = match error {
            ActionError::Api(error) => return error.into(),
            ActionError::Store(error) => return error.into(),
            ActionError::UnknownSession => ErrorCode::NotFound,
            ActionError::NotAllowed(Reason::KeyScope) | ActionError::Forbidden(_) => {
                ErrorCode::Forbidden
            }
            ActionError::NotAllowed(_) => ErrorCode::Unsupported,
            ActionError::NoConnection => ErrorCode::Unreachable,
            // `ActionError` can get more cases.
            _ => ErrorCode::Internal,
        };
        let trace_id = match &error {
            ActionError::Forbidden(source) => source.trace_id().map(str::to_owned),
            _ => None,
        };
        Self {
            trace_id,
            ..Self::new(code, error)
        }
    }
}

impl From<InboxError> for BridgeError {
    fn from(error: InboxError) -> Self {
        let code = match error {
            InboxError::NotCached => ErrorCode::NotCached,
            InboxError::Cancelled => ErrorCode::Cancelled,
            InboxError::TooManyChats | InboxError::TooManyMessages => ErrorCode::InvalidInput,
            InboxError::Store(error) => return error.into(),
            InboxError::Sync(error) => return error.into(),
            InboxError::Remote(error) => return error.into(),
            // `InboxError` can get more cases.
            _ => ErrorCode::Internal,
        };
        Self::new(code, error)
    }
}

impl From<AvatarError> for BridgeError {
    /// A refresh within its cooldown says when it may run again, in whole
    /// seconds, rounded up (spec M3-17, R7).
    fn from(error: AvatarError) -> Self {
        match error {
            AvatarError::Cooldown { retry_after } => {
                let seconds = retry_after.as_secs() + u64::from(retry_after.subsec_nanos() > 0);
                Self {
                    retry_after_secs: Some(i64::try_from(seconds).unwrap_or(i64::MAX)),
                    ..Self::new(ErrorCode::Cooldown, &error)
                }
            }
            AvatarError::NoAvatar => Self::new(ErrorCode::InvalidInput, error),
            AvatarError::Media(error) => error.into(),
            // `AvatarError` can get more cases.
            error => Self::new(ErrorCode::Internal, error),
        }
    }
}

impl From<MediaError> for BridgeError {
    /// A failed download is the server's, but for a network that failed: a
    /// 401 or 403 there can come from another host, such as S3, and says
    /// nothing about the key.
    fn from(error: MediaError) -> Self {
        let code = match &error {
            MediaError::NotCached => ErrorCode::NotCached,
            MediaError::NoMedia | MediaError::NoVariant => ErrorCode::InvalidInput,
            MediaError::Unavailable(_) => ErrorCode::Unsupported,
            MediaError::NotConnected => ErrorCode::Unreachable,
            MediaError::Failed | MediaError::BadLink | MediaError::NotAPicture => ErrorCode::Server,
            MediaError::Api(source) => match source {
                ApiError::Network {
                    kind: NetworkKind::Tls,
                    ..
                } => ErrorCode::Tls,
                ApiError::Network { .. } => ErrorCode::Unreachable,
                ApiError::InvalidRequest { .. } => ErrorCode::Internal,
                _ => ErrorCode::Server,
            },
            MediaError::Store(error) => return store_error(error),
            // Too large for the cache, a full disk, an image that doesn't
            // decode, or more cases.
            _ => ErrorCode::Internal,
        };
        let trace_id = match &error {
            MediaError::Api(source) => source.trace_id().map(str::to_owned),
            _ => None,
        };
        Self {
            trace_id,
            ..Self::new(code, error)
        }
    }
}

impl From<OutboxError> for BridgeError {
    /// A temp id of no send, a send that can't do it now, and a mention
    /// that isn't one are all the caller's input (spec M4-01, design notes).
    fn from(error: OutboxError) -> Self {
        let code = match error {
            OutboxError::UnknownSession => ErrorCode::NotFound,
            OutboxError::UnknownSend
            | OutboxError::WrongState(_)
            | OutboxError::InvalidMention
            | OutboxError::EmptyText
            | OutboxError::UnusableChat => ErrorCode::InvalidInput,
            OutboxError::Store(error) => return store_error(&error),
            // `OutboxError` can get more cases.
            _ => ErrorCode::Internal,
        };
        Self::new(code, error)
    }
}

impl From<SyncError> for BridgeError {
    fn from(error: SyncError) -> Self {
        let code = match error {
            SyncError::UnknownSession => ErrorCode::NotFound,
            SyncError::Unavailable(_) => ErrorCode::Unsupported,
            SyncError::Store(error) => return error.into(),
            // With its cause, as every store error (spec M3-08b, R4).
            SyncError::Ingest(IngestError::Store(error)) => return store_error(&error),
            SyncError::Remote(error) => return error.into(),
            // The server has more messages of one second than a gap-fill
            // reads: the gap stays open there (spec M3-06c, R1).
            SyncError::Stalled => ErrorCode::Server,
            // Ingest stopped with the app, or `SyncError` got more cases.
            _ => ErrorCode::Internal,
        };
        Self::new(code, error)
    }
}

impl From<RemoteError> for BridgeError {
    fn from(error: RemoteError) -> Self {
        match error {
            RemoteError::NotConnected => Self::new(ErrorCode::Unreachable, error),
            RemoteError::Api(error) => error.into(),
            // `RemoteError` can get more cases.
            error => Self::new(ErrorCode::Internal, error),
        }
    }
}

/// What a failed request means.
fn api_code(error: &ApiError) -> ErrorCode {
    match error {
        ApiError::Unauthorized { .. } => ErrorCode::WrongKey,
        ApiError::Forbidden { .. } => ErrorCode::Forbidden,
        ApiError::NotFound { .. } => ErrorCode::NotFound,
        ApiError::Unsupported { .. } => ErrorCode::Unsupported,
        ApiError::ReachoutTimelock { .. } => ErrorCode::ReachoutTimelock,
        ApiError::MessageCapped { .. } => ErrorCode::MessageCapped,
        ApiError::RateLimited { .. } => ErrorCode::RateLimited,
        ApiError::Rejected { .. } | ApiError::Server { .. } | ApiError::Decode { .. } => {
            ErrorCode::Server
        }
        ApiError::Network {
            kind: NetworkKind::Tls,
            ..
        } => ErrorCode::Tls,
        ApiError::Network { .. } => ErrorCode::Unreachable,
        ApiError::InvalidRequest { .. } => ErrorCode::Internal,
    }
}

/// What an answer to a step of adding a server means, when the core has no
/// error of its own for it.
fn answer_code(step: ProbeStep, source: &ApiError) -> ErrorCode {
    match (step, source) {
        // `/ping` gets no key, so this comes from something in front of WAHA.
        (ProbeStep::Ping, ApiError::Unauthorized { .. } | ApiError::Forbidden { .. }) => {
            ErrorCode::Server
        }
        // A WAHA before 2024.9.1 has no such route (`AddServerError::Api`).
        (ProbeStep::Version, ApiError::NotFound { .. }) => ErrorCode::Unsupported,
        (_, source) => api_code(source),
    }
}
