//! The core's types as DTOs, and what Dart names as the core's ids (spec
//! M1-16, R3 and R5). A conversion takes its source apart field by field, so a
//! new field can't be forgotten.

#[cfg(test)]
mod tests;

use switchloft_core::caps::{Action, Capability, Reason};
use switchloft_core::events::{self as core, Server, ServerView, SessionView};
use switchloft_core::inbox::{self, ChatCursor, ChatKind, MediaState, MessageCursor, MessageRef};
use switchloft_core::servers::{
    DisconnectReason, KeyProblem, KeyScope, ProbeStep, ServerState, StepState,
};
use switchloft_core::sessions::{HistoryItem, Me, SessionAction, SessionDetail};
use switchloft_core::sync::kinds::MessageKind;
use switchloft_core::unread::UnreadSummary;
use waha_types::{
    Ack, CappingStatus, ChatId, Engine, FailedEvent, FailedReason, MessageCapping, MessageId,
    ReachoutTimelock, ServerId, SessionKey, SessionStatus, StatusData, Tier,
};

use crate::dto::{
    AckDto, ActionDto, BridgeError, CapabilityDto, CappingDto, CappingStatusDto, ChatKindDto,
    ChatPage, ChatRef, ConnectionDto, Cursor, Direction, DisconnectReasonDto, EngineDto, ErrorCode,
    FailedEventDto, FailedReasonDto, FailureDto, InboxQuery, KeyProblemDto, KeyScopeDto, MeDto,
    MediaStateDto, MessageCappingDto, MessageKindDto, MessagePage, MsgRef, ProbeStateDto,
    ProbeStepDto, ReachoutTimelockDto, ServerDto, SessionActionDto, SessionDetailDto, SessionDto,
    SessionRef, SessionStatusDto, SessionUnreadDto, StatusChangeDto, StatusDataDto, SupportDto,
    TierDto, TimelockDto, UiEvent, UnreadSummaryDto, UnsupportedReasonDto,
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

// ---- The inbox and its threads (spec M3-08) -------------------------------------

/// The core's query for the one Dart sends.
pub(crate) fn inbox_query(_query: InboxQuery) -> Result<inbox::InboxQuery, BridgeError> {
    Ok(inbox::InboxQuery::default())
}

/// Where an inbox page goes on, for Dart.
pub(crate) fn chat_cursor_dto(_cursor: ChatCursor) -> Cursor {
    Cursor {
        value: String::new(),
    }
}

/// The core's inbox cursor for the one Dart sends back.
pub(crate) fn chat_cursor(_cursor: Cursor) -> Result<ChatCursor, BridgeError> {
    Err(BridgeError::new(ErrorCode::InvalidInput, "not a cursor"))
}

/// Where a thread page goes on, for Dart.
pub(crate) fn message_cursor_dto(_cursor: MessageCursor) -> Cursor {
    Cursor {
        value: String::new(),
    }
}

/// The core's thread cursor for the one Dart sends back.
pub(crate) fn message_cursor(_cursor: Cursor) -> Result<MessageCursor, BridgeError> {
    Err(BridgeError::new(ErrorCode::InvalidInput, "not a cursor"))
}

/// The core's direction for the one Dart names.
pub(crate) fn direction(_direction: Direction) -> inbox::Direction {
    inbox::Direction::Older
}

/// The message Dart names, in `chat`'s session.
pub(crate) fn message_id(_msg: MsgRef, _chat: &core::ChatRef) -> Result<MessageId, BridgeError> {
    Err(BridgeError::new(
        ErrorCode::InvalidInput,
        "not a message id",
    ))
}

/// A stored message, for Dart.
pub(crate) fn msg_ref(_msg: MessageRef) -> MsgRef {
    MsgRef {
        server_id: String::new(),
        session: String::new(),
        msg_id: String::new(),
    }
}

/// An inbox page.
pub(crate) fn chat_page(_page: inbox::ChatPage) -> ChatPage {
    ChatPage {
        items: Vec::new(),
        next: None,
    }
}

/// A thread page.
pub(crate) fn message_page(_page: inbox::MessagePage) -> MessagePage {
    MessagePage {
        items: Vec::new(),
        older: None,
        newer: None,
    }
}

fn message_kind(_kind: MessageKind) -> MessageKindDto {
    MessageKindDto::Unknown
}

fn ack(_ack: Ack) -> AckDto {
    AckDto::Pending
}

fn chat_kind(_kind: ChatKind) -> ChatKindDto {
    ChatKindDto::Direct
}

fn media_state(_state: MediaState) -> MediaStateDto {
    MediaStateDto::NotDownloaded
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
        // views, which bring their DTOs. A message's patches (spec M3-05) wait
        // for the same views.
        core::UiEvent::ChatsUpsert { .. }
        | core::UiEvent::ChatRemoved { .. }
        | core::UiEvent::MessagesUpsert { .. }
        | core::UiEvent::MessagePatch { .. } => return None,
        // The sync progress UI brings its DTO (#72).
        core::UiEvent::SyncProgress { .. } => return None,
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
        engine: self::engine(engine),
        version: version.map(|version| version.as_str().to_owned()),
        tier: self::tier(tier),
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

fn engine(engine: Engine) -> EngineDto {
    match engine {
        Engine::Webjs => EngineDto::Webjs,
        Engine::Wpp => EngineDto::Wpp,
        Engine::Noweb => EngineDto::Noweb,
        Engine::Gows => EngineDto::Gows,
        Engine::Unknown => EngineDto::Unknown,
    }
}

fn tier(tier: Tier) -> TierDto {
    match tier {
        Tier::Core => TierDto::Core,
        Tier::Plus => TierDto::Plus,
        Tier::Unknown => TierDto::Unknown,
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
        unread,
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
        unread_chats: unread.chats,
        unread_messages: unread.messages,
        unread_mentions: unread.mentions,
    }
}

/// Every session's unread counts, and their sums (spec M3-07, R7).
pub(crate) fn unread_summary(summary: UnreadSummary) -> UnreadSummaryDto {
    let UnreadSummary { per_session, total } = summary;
    let per_session = per_session
        .into_iter()
        .map(|(key, unread)| SessionUnreadDto {
            session: session_ref(key),
            unread_chats: unread.chats,
            unread_messages: unread.messages,
            unread_mentions: unread.mentions,
        })
        .collect();
    UnreadSummaryDto {
        per_session,
        total_chats: total.chats,
        total_messages: total.messages,
        total_mentions: total.mentions,
    }
}

/// A session's detail (spec M2-03). Open sets go as the strings WAHA sent,
/// and every time keeps its unit, which its name says (R7).
pub(crate) fn session_detail(detail: SessionDetail) -> SessionDetailDto {
    let SessionDetail {
        key: SessionKey { server, name },
        status,
        status_at,
        metadata_json,
        color,
        last_activity_at,
        me,
        engine,
        version,
        tier,
        assigned_worker,
        timelock,
        capping,
        failure,
        history,
    } = detail;
    SessionDetailDto {
        server_id: server.to_string(),
        name,
        status: self::status(status),
        status_at_ms: status_at,
        metadata: metadata_json,
        color,
        last_activity_at_s: last_activity_at,
        me: me.map(self::me),
        engine: self::engine(engine),
        waha_version: version.map(|version| version.as_str().to_owned()),
        tier: self::tier(tier),
        assigned_worker,
        timelock: timelock.map(|timelock| {
            let ReachoutTimelock {
                enforcement_type,
                is_active,
                time_enforcement_ends,
            } = timelock;
            TimelockDto {
                active: is_active,
                ends_at_s: time_enforcement_ends,
                enforcement_type,
            }
        }),
        capping: capping.map(|capping| {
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
            CappingDto {
                status: capping_status.as_str().to_owned(),
                total: total_quota,
                used: used_quota,
                cycle_start_s: cycle_start,
                cycle_end_s: cycle_end,
            }
        }),
        failure: failure.map(self::failure),
        history: history.into_iter().map(status_change).collect(),
    }
}

fn me(me: Me) -> MeDto {
    let Me {
        id,
        lid,
        jid,
        push_name,
    } = me;
    MeDto {
        id: id.to_string(),
        lid: lid.map(|lid| lid.to_string()),
        jid,
        push_name,
    }
}

/// The reason as it came: `Expire` unchanged, and the whole of it as text.
fn failure(reason: FailedReason) -> FailureDto {
    let FailedReason {
        event,
        reason,
        code,
        expire,
        // In `raw` too.
        message: _,
        raw,
    } = reason;
    FailureDto {
        event: event.as_str().to_owned(),
        code,
        reason_code: reason,
        expire_ns: expire,
        raw_json: raw.to_string(),
    }
}

fn status_change(item: HistoryItem) -> StatusChangeDto {
    let HistoryItem {
        status,
        ts_ms,
        reason_event,
    } = item;
    StatusChangeDto {
        status: self::status(status),
        ts_ms,
        reason_event: reason_event.map(|event| event.as_str().to_owned()),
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
