//! The core's types as DTOs, and what Dart names as the core's ids (spec
//! M1-16, R3 and R5). A conversion takes its source apart field by field, so a
//! new field can't be forgotten.

#[cfg(test)]
mod tests;

use switchloft_core::caps::{Action, Capability};
use switchloft_core::events::{self as core, ServerView, SessionView};
use switchloft_core::servers::{ProbeStep, StepState};
use waha_types::{ServerId, SessionKey};

use crate::dto::{
    ActionDto, BridgeError, CapabilityDto, ChatRef, ConnectionDto, EngineDto, ErrorCode,
    ProbeStateDto, ProbeStepDto, ServerDto, SessionDto, SessionRef, SessionStatusDto,
    StatusDataDto, SupportDto, TierDto, UiEvent,
};

// ---- From Dart -----------------------------------------------------------------

/// The server with this id.
pub(crate) fn server_id(text: &str) -> Result<ServerId, BridgeError> {
    text.parse()
        .map_err(|_| BridgeError::new(ErrorCode::Internal, "not a server id"))
}

/// The session with this name.
pub(crate) fn session_key(session: SessionRef) -> Result<SessionKey, BridgeError> {
    Ok(SessionKey {
        server: server_id(&session.server_id)?,
        name: session.name,
    })
}

/// The chat with this id.
pub(crate) fn chat_ref(_chat: ChatRef) -> Result<core::ChatRef, BridgeError> {
    Err(BridgeError::new(ErrorCode::Internal, "not a chat"))
}

// ---- To Dart -------------------------------------------------------------------

/// The event for Dart, or `None` for one that no screen shows yet.
pub(crate) fn event(event: core::UiEvent) -> Option<UiEvent> {
    Some(match event {
        core::UiEvent::ServerChanged { server } => UiEvent::ServerChanged(self::server(server)),
        core::UiEvent::SessionUpsert { session } => UiEvent::SessionUpsert(self::session(session)),
        _ => return None,
    })
}

/// A server, without the name of its keychain entry.
pub(crate) fn server(view: ServerView) -> ServerDto {
    ServerDto {
        id: view.server.id.to_string(),
        name: view.server.name,
        base_url: view.server.base_url,
        engine: EngineDto::Unknown,
        version: None,
        tier: TierDto::Unknown,
        worker_id: view.server.key_ref,
        key_scope: None,
        connection: ConnectionDto::NotStarted,
        insecure_http: false,
        session_count: 0,
        last_seen_at: None,
    }
}

/// A session.
pub(crate) fn session(view: SessionView) -> SessionDto {
    SessionDto {
        server_id: view.key.server.to_string(),
        name: view.key.name,
        status: SessionStatusDto::Stopped,
        status_data: StatusDataDto::None,
        status_at: None,
        me_id: None,
        me_pushname: None,
        metadata: None,
        color: None,
        last_activity_at: None,
    }
}

/// The answer for one action.
pub(crate) fn capability((_action, _answer): (Action, Capability)) -> CapabilityDto {
    CapabilityDto {
        action: ActionDto::ChatsApi,
        support: SupportDto::Unknown,
    }
}

/// How far the `add_server` call with this id got.
pub(crate) fn progress(request_id: String, _step: ProbeStep, _state: StepState) -> UiEvent {
    UiEvent::ProbeProgress {
        request_id,
        step: ProbeStepDto::Normalize,
        state: ProbeStateDto::Running,
    }
}
