//! The core's types as DTOs, and what Dart names as the core's ids (spec
//! M1-16, R3 and R5). A conversion takes its source apart field by field, so a
//! new field can't be forgotten.

#[cfg(test)]
mod tests;

use switchloft_core::caps::{Action, Capability, Reason};
use switchloft_core::events::{self as core, Server, ServerView, SessionView};
use switchloft_core::servers::{
    DisconnectReason, KeyProblem, KeyScope, ProbeStep, ServerState, StepState,
};
use switchloft_core::sessions::SessionAction;
use waha_types::{
    CappingStatus, ChatId, Engine, FailedEvent, FailedReason, MessageCapping, ReachoutTimelock,
    ServerId, SessionKey, SessionStatus, StatusData, Tier,
};

use crate::dto::{
    ActionDto, BridgeError, CapabilityDto, CappingStatusDto, ChatRef, ConnectionDto,
    DisconnectReasonDto, EngineDto, ErrorCode, FailedEventDto, FailedReasonDto, KeyProblemDto,
    KeyScopeDto, MessageCappingDto, ProbeStateDto, ProbeStepDto, ReachoutTimelockDto, ServerDto,
    SessionActionDto, SessionDto, SessionRef, SessionStatusDto, StatusDataDto, SupportDto, TierDto,
    UiEvent, UnsupportedReasonDto,
};

// ---- From Dart -----------------------------------------------------------------

/// The core's action for the one Dart names.
pub(crate) fn session_action(action: SessionActionDto) -> SessionAction {
    match action {
        SessionActionDto::Start => SessionAction::Start,
        SessionActionDto::Stop => SessionAction::Stop,
        SessionActionDto::Restart => SessionAction::Restart,
        SessionActionDto::Logout { purge_apps } => SessionAction::Logout { purge_apps },
        SessionActionDto::Delete => SessionAction::Delete,
    }
}

/// The server with this id.
pub(crate) fn server_id(text: &str) -> Result<ServerId, BridgeError> {
    text.parse()
        .map_err(|_| BridgeError::new(ErrorCode::InvalidInput, "not a server id"))
}

/// The session with this name.
pub(crate) fn session_key(session: SessionRef) -> Result<SessionKey, BridgeError> {
    let SessionRef { server_id, name } = session;
    Ok(SessionKey {
        server: self::server_id(&server_id)?,
        name,
    })
}

/// The chat with this id.
pub(crate) fn chat_ref(chat: ChatRef) -> Result<core::ChatRef, BridgeError> {
    let ChatRef {
        server_id,
        session: name,
        chat_id,
    } = chat;
    // The error doesn't repeat the id: it can be a phone number.
    let chat_id = ChatId::parse(&chat_id)
        .map_err(|_| BridgeError::new(ErrorCode::InvalidInput, "not a chat id"))?;
    Ok(core::ChatRef {
        session: session_key(SessionRef { server_id, name })?,
        chat_id,
    })
}

// ---- Events --------------------------------------------------------------------

/// The event for Dart, or `None` for one that no screen shows yet.
pub(crate) fn event(event: core::UiEvent) -> Option<UiEvent> {
    Some(match event {
        core::UiEvent::ServerChanged { server } => UiEvent::ServerChanged(self::server(server)),
        core::UiEvent::SessionUpsert { session } => UiEvent::SessionUpsert(self::session(session)),
        core::UiEvent::SessionStatus {
            session,
            status,
            data,
            status_at,
        } => UiEvent::SessionStatus {
            session: session_ref(session),
            status: self::status(status),
            status_data: status_data(data),
            status_at,
        },
        core::UiEvent::SessionRemoved { session } => UiEvent::SessionRemoved(session_ref(session)),
        // Their variants come with the inbox (#71), and no function returns a
        // chat before that. Until then nothing is lost: the chats are stored.
        // Dart gets chats and messages with the inbox (#71) and the thread
        // views, which bring their DTOs.
        core::UiEvent::ChatsUpsert { .. }
        | core::UiEvent::ChatRemoved { .. }
        | core::UiEvent::MessagesUpsert { .. } => return None,
    })
}

/// How far the `add_server` call with this id got.
pub(crate) fn progress(request_id: String, step: ProbeStep, state: StepState) -> UiEvent {
    UiEvent::ProbeProgress {
        request_id,
        step: match step {
            ProbeStep::Normalize => ProbeStepDto::Normalize,
            ProbeStep::Ping => ProbeStepDto::Ping,
            ProbeStep::Version => ProbeStepDto::Version,
            ProbeStep::Sessions => ProbeStepDto::Sessions,
            ProbeStep::SaveKey => ProbeStepDto::SaveKey,
            ProbeStep::Connect => ProbeStepDto::Connect,
        },
        state: match state {
            StepState::Running => ProbeStateDto::Running,
            StepState::Done => ProbeStateDto::Done,
            StepState::Failed => ProbeStateDto::Failed,
        },
    }
}

// ---- Servers -------------------------------------------------------------------

/// A server, without the name of its keychain entry.
pub(crate) fn server(view: ServerView) -> ServerDto {
    let ServerView {
        server,
        state,
        session_count,
    } = view;
    let Server {
        id,
        name,
        base_url,
        engine,
        version,
        tier,
        worker_id,
        key_ref: _,
        key_scope,
        // Always the same so far, and no screen shows them.
        tls_mode: _,
        ssh_profile_id: _,
        insecure_http,
        last_seen_at,
    } = server;
    ServerDto {
        id: id.to_string(),
        name,
        base_url,
        engine: match engine {
            Engine::Webjs => EngineDto::Webjs,
            Engine::Wpp => EngineDto::Wpp,
            Engine::Noweb => EngineDto::Noweb,
            Engine::Gows => EngineDto::Gows,
            Engine::Unknown => EngineDto::Unknown,
        },
        version: version.map(|version| version.as_str().to_owned()),
        tier: match tier {
            Tier::Core => TierDto::Core,
            Tier::Plus => TierDto::Plus,
            Tier::Unknown => TierDto::Unknown,
        },
        worker_id,
        key_scope: key_scope
            .as_deref()
            .and_then(KeyScope::parse)
            .map(|scope| match scope {
                KeyScope::Admin => KeyScopeDto::Admin,
                KeyScope::Session(name) => KeyScopeDto::Session { name },
            }),
        connection: connection(state),
        insecure_http,
        session_count,
        last_seen_at,
    }
}

fn connection(state: Option<ServerState>) -> ConnectionDto {
    match state {
        None => ConnectionDto::NotStarted,
        Some(ServerState::Connecting) => ConnectionDto::Connecting,
        Some(ServerState::Connected) => ConnectionDto::Connected,
        Some(ServerState::Reconnecting { attempt, reason }) => ConnectionDto::Reconnecting {
            attempt,
            reason: disconnect_reason(&reason),
        },
        Some(ServerState::AuthFailed) => ConnectionDto::AuthFailed,
        Some(ServerState::KeyMissing) => ConnectionDto::KeyMissing,
        Some(ServerState::KeyUnavailable(error)) => ConnectionDto::KeyUnavailable {
            problem: key_problem(KeyProblem::from(&error)),
        },
        Some(ServerState::Unusable) => ConnectionDto::Unusable,
    }
}

/// Without the texts: they come from the server or the OS, in no language the
/// user picked.
fn disconnect_reason(reason: &DisconnectReason) -> DisconnectReasonDto {
    match reason {
        DisconnectReason::Unauthorized => DisconnectReasonDto::Unauthorized,
        DisconnectReason::Forbidden => DisconnectReasonDto::Forbidden,
        DisconnectReason::HandshakeRejected { status } => {
            DisconnectReasonDto::Rejected { status: *status }
        }
        DisconnectReason::Closed { code, reason: _ } => DisconnectReasonDto::Closed { code: *code },
        DisconnectReason::PingTimeout => DisconnectReasonDto::TimedOut,
        DisconnectReason::Network { message: _ } => DisconnectReasonDto::Network,
        DisconnectReason::ReconnectRequested => DisconnectReasonDto::Reopening,
    }
}

fn key_problem(problem: KeyProblem) -> KeyProblemDto {
    match problem {
        KeyProblem::Locked => KeyProblemDto::Locked,
        KeyProblem::AccessDenied => KeyProblemDto::AccessDenied,
        KeyProblem::NoKeychain => KeyProblemDto::NoKeychain,
        // `KeyProblem` can get more cases.
        _ => KeyProblemDto::Failed,
    }
}

// ---- Sessions ------------------------------------------------------------------

fn session_ref(key: SessionKey) -> SessionRef {
    let SessionKey { server, name } = key;
    SessionRef {
        server_id: server.to_string(),
        name,
    }
}

/// A session.
pub(crate) fn session(view: SessionView) -> SessionDto {
    let SessionView {
        key: SessionKey { server, name },
        status,
        data,
        status_at,
        me_id,
        // The same account under another id. No screen shows it.
        me_lid: _,
        me_pushname,
        metadata_json,
        color,
        last_activity_at,
    } = view;
    SessionDto {
        server_id: server.to_string(),
        name,
        status: self::status(status),
        status_data: status_data(data),
        status_at,
        me_id: me_id.map(|id| id.to_string()),
        me_pushname,
        metadata: metadata_json,
        color,
        last_activity_at,
    }
}

fn status(status: SessionStatus) -> SessionStatusDto {
    match status {
        SessionStatus::Stopped => SessionStatusDto::Stopped,
        SessionStatus::Starting => SessionStatusDto::Starting,
        SessionStatus::ScanQrCode => SessionStatusDto::ScanQrCode,
        SessionStatus::PasskeyRequired => SessionStatusDto::PasskeyRequired,
        SessionStatus::PasskeyConfirmationRequired => SessionStatusDto::PasskeyConfirmationRequired,
        SessionStatus::Working => SessionStatusDto::Working,
        SessionStatus::Failed => SessionStatusDto::Failed,
        SessionStatus::Unknown(status) => SessionStatusDto::Unknown { status },
    }
}

fn status_data(data: StatusData) -> StatusDataDto {
    match data {
        // The core keeps the last two back already (`SessionView::data`). They
        // end here if they ever come: a challenge is a secret until it is
        // signed, and unknown data can be anything.
        StatusData::None | StatusData::PasskeyChallenge(_) | StatusData::Raw(_) => {
            StatusDataDto::None
        }
        StatusData::PasskeyConfirmation { code } => StatusDataDto::PasskeyConfirmation { code },
        StatusData::Working {
            reachout_timelock,
            message_capping,
        } => StatusDataDto::Restricted {
            reachout_timelock: reachout_timelock.map(self::reachout_timelock),
            message_capping: message_capping.map(self::message_capping),
        },
        StatusData::Failed { reason } => StatusDataDto::Failed {
            reason: reason.map(failed_reason),
        },
    }
}

fn reachout_timelock(timelock: ReachoutTimelock) -> ReachoutTimelockDto {
    let ReachoutTimelock {
        enforcement_type,
        is_active,
        time_enforcement_ends,
    } = timelock;
    ReachoutTimelockDto {
        enforcement_type,
        is_active,
        ends_at: time_enforcement_ends,
    }
}

fn message_capping(capping: MessageCapping) -> MessageCappingDto {
    let MessageCapping {
        capping_status,
        total_quota,
        used_quota,
        cycle_start,
        cycle_end,
        // Only informational.
        mv_status: _,
        ote_status: _,
    } = capping;
    MessageCappingDto {
        status: match capping_status {
            CappingStatus::None => CappingStatusDto::None,
            CappingStatus::FirstWarning => CappingStatusDto::FirstWarning,
            CappingStatus::SecondWarning => CappingStatusDto::SecondWarning,
            CappingStatus::Capped => CappingStatusDto::Capped,
            CappingStatus::Unknown(status) => CappingStatusDto::Unknown { status },
        },
        total_quota,
        used_quota,
        cycle_start,
        cycle_end,
    }
}

fn failed_reason(reason: FailedReason) -> FailedReasonDto {
    let ban = reason.ban_duration();
    let FailedReason {
        event,
        reason,
        code,
        expire: _,
        message,
        // It can hold anything.
        raw: _,
    } = reason;
    FailedReasonDto {
        event: match event {
            FailedEvent::LoggedOut => FailedEventDto::LoggedOut,
            FailedEvent::TemporaryBan => FailedEventDto::TemporaryBan,
            FailedEvent::ClientOutdated => FailedEventDto::ClientOutdated,
            FailedEvent::StreamReplaced => FailedEventDto::StreamReplaced,
            FailedEvent::ConnectFailure => FailedEventDto::ConnectFailure,
            FailedEvent::CatRefreshError => FailedEventDto::CatRefreshError,
            FailedEvent::Unknown(event) => FailedEventDto::Unknown { event },
        },
        failure_code: reason,
        ban_code: code,
        ban_seconds: ban.and_then(|ban| i64::try_from(ban.as_secs()).ok()),
        message,
    }
}

// ---- Capabilities ----------------------------------------------------------------

/// The answer for one action.
pub(crate) fn capability((action, answer): (Action, Capability)) -> CapabilityDto {
    CapabilityDto {
        action: self::action(action),
        support: match answer {
            Capability::Yes => SupportDto::Yes,
            Capability::Unknown => SupportDto::Unknown,
            Capability::No(reason) => SupportDto::No {
                reason: match reason {
                    Reason::EngineUnsupported => UnsupportedReasonDto::Engine,
                    Reason::VersionTooOld { min } => UnsupportedReasonDto::VersionTooOld {
                        min: min.as_str().to_owned(),
                    },
                    Reason::TierLimit => UnsupportedReasonDto::Tier,
                    Reason::SessionConfig => UnsupportedReasonDto::SessionConfig,
                    Reason::LearnedUnsupported => UnsupportedReasonDto::Learned,
                    Reason::KeyScope => UnsupportedReasonDto::KeyScope,
                },
            },
        },
    }
}

fn action(action: Action) -> ActionDto {
    match action {
        Action::ChatsApi => ActionDto::ChatsApi,
        Action::Merge => ActionDto::Merge,
        Action::GapFillAllMessages => ActionDto::GapFillAllMessages,
        Action::PregeneratedMessageId => ActionDto::PregeneratedMessageId,
        Action::AckPresenceEvents => ActionDto::AckPresenceEvents,
        Action::ArchiveChat => ActionDto::ArchiveChat,
        Action::DeleteChat => ActionDto::DeleteChat,
        Action::ChatArchiveEvent => ActionDto::ChatArchiveEvent,
        Action::StarMessage => ActionDto::StarMessage,
        Action::PinMessage => ActionDto::PinMessage,
        Action::Forward => ActionDto::Forward,
        Action::ContactAbout => ActionDto::ContactAbout,
        Action::BlockContact => ActionDto::BlockContact,
        Action::LabelEvents => ActionDto::LabelEvents,
        Action::PasskeyPairing => ActionDto::PasskeyPairing,
        Action::ReachoutTimelock => ActionDto::ReachoutTimelock,
        Action::MessageCapping => ActionDto::MessageCapping,
        Action::GroupJoinRequests => ActionDto::GroupJoinRequests,
        Action::SendSticker => ActionDto::SendSticker,
        Action::MemberTags => ActionDto::MemberTags,
        Action::FollowMuteChannel => ActionDto::FollowMuteChannel,
        Action::CreateChannel => ActionDto::CreateChannel,
        Action::StatusAudience => ActionDto::StatusAudience,
        Action::EventMessages => ActionDto::EventMessages,
        Action::SessionScreenshot => ActionDto::SessionScreenshot,
        Action::ScopedApiKeys => ActionDto::ScopedApiKeys,
        Action::MultipleSessions => ActionDto::MultipleSessions,
        Action::SendMedia => ActionDto::SendMedia,
        Action::StartSession => ActionDto::StartSession,
        Action::StopSession => ActionDto::StopSession,
        Action::RestartSession => ActionDto::RestartSession,
        Action::LogoutSession => ActionDto::LogoutSession,
        Action::LogoutPurgeApps => ActionDto::LogoutPurgeApps,
        Action::DeleteSession => ActionDto::DeleteSession,
        Action::LifecycleRoutes => ActionDto::LifecycleRoutes,
    }
}
