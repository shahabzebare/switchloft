//! AC4: every error of the core and of the REST client has its code.

use super::*;

/// What a server can put in its error text.
const PRIVATE: &str = "no such chat 15550001111@c.us, proxy password hunter2";

const TRACE: &str = "4bf92f3577b34da6a3ce929d0e0e4736";

/// Every [`ApiError`], with its code. The match fails to compile when one is
/// added.
fn api_errors() -> Vec<(ApiError, ErrorCode)> {
    let message = || Some(PRIVATE.to_owned());
    let trace_id = || Some(TRACE.to_owned());
    macro_rules! answer {
        ($kind:ident $(, $status:literal)?) => {
            ApiError::$kind { $(status: $status,)? message: message(), trace_id: trace_id() }
        };
    }
    let network = |kind| ApiError::Network {
        kind,
        trace_id: trace_id(),
    };
    let errors = vec![
        answer!(Unauthorized),
        answer!(Forbidden),
        answer!(NotFound),
        answer!(Unsupported),
        answer!(ReachoutTimelock, 463),
        answer!(MessageCapped, 475),
        answer!(RateLimited),
        answer!(Rejected, 422),
        answer!(Server, 500),
        answer!(Decode, 200),
        network(NetworkKind::Tls),
        network(NetworkKind::Connect),
        network(NetworkKind::Dns),
        network(NetworkKind::Timeout),
        network(NetworkKind::Other),
        ApiError::InvalidRequest { reason: "a bug" },
    ];
    errors
        .into_iter()
        .map(|error| {
            let code = match &error {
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
            };
            (error, code)
        })
        .collect()
}

#[test]
fn every_api_error_has_its_code_and_its_trace_id() {
    for (error, code) in api_errors() {
        let what = format!("{error:?}");
        let has_trace = error.trace_id().is_some();
        let error = BridgeError::from(error);
        assert_eq!(error.code, code, "{what}");
        assert_eq!(error.trace_id.is_some(), has_trace, "{what}");
        assert!(!error.message.is_empty());
        assert!(!error.message.contains("15550001111"), "{error:?}");
        assert!(!error.message.contains("hunter2"), "{error:?}");
    }
}

#[test]
fn every_add_server_error_has_its_code() {
    for (error, code) in [
        (
            AddServerError::InvalidUrl("the URL is empty"),
            ErrorCode::InvalidUrl,
        ),
        (AddServerError::InvalidKey, ErrorCode::InvalidKey),
        (
            AddServerError::Unreachable(NetworkKind::Dns),
            ErrorCode::Unreachable,
        ),
        (AddServerError::Tls, ErrorCode::Tls),
        (AddServerError::NotWaha, ErrorCode::NotWaha),
        (AddServerError::WrongKey, ErrorCode::WrongKey),
        (
            AddServerError::NeedsSessionName,
            ErrorCode::NeedsSessionName,
        ),
        (
            AddServerError::ScopedSessionNotFound,
            ErrorCode::ScopedSessionNotFound,
        ),
        (AddServerError::AlreadyAdded, ErrorCode::AlreadyAdded),
        (
            AddServerError::Local(ServersError::TaskFailed),
            ErrorCode::Internal,
        ),
        (
            AddServerError::Local(ServersError::Store(StoreError::WriterGone)),
            ErrorCode::Store,
        ),
    ] {
        let text = error.to_string();
        let error = BridgeError::from(error);
        assert_eq!(error, BridgeError::new(code, text));
    }
}

/// The answers none of the other errors covers keep their code and trace id,
/// but for two that would mislead.
#[test]
fn an_unexpected_answer_while_adding_keeps_its_code() {
    for step in [ProbeStep::Ping, ProbeStep::Version, ProbeStep::Sessions] {
        for (source, code) in api_errors() {
            let expected = match (step, code) {
                // Ping sends no key: something in front of WAHA wants one of
                // its own.
                (ProbeStep::Ping, ErrorCode::WrongKey | ErrorCode::Forbidden) => ErrorCode::Server,
                // WAHA has had this route since 2024.9.1.
                (ProbeStep::Version, ErrorCode::NotFound) => ErrorCode::Unsupported,
                (_, code) => code,
            };
            let trace_id = source.trace_id().map(str::to_owned);
            let what = format!("{step} {source:?}");
            let error = BridgeError::from(AddServerError::Api { step, source });
            assert_eq!(error.code, expected, "{what}");
            assert_eq!(error.trace_id, trace_id, "{what}");
            assert!(error.message.contains(&step.to_string()), "{error:?}");
            assert!(!error.message.contains("15550001111"), "{error:?}");
        }
    }
}

#[test]
fn every_other_error_has_its_code() {
    for (error, code) in [
        (
            BridgeError::from(UpdateServerError::UnknownServer),
            ErrorCode::NotFound,
        ),
        (UpdateServerError::KeyMissing.into(), ErrorCode::KeyMissing),
        (
            UpdateServerError::Rejected(AddServerError::WrongKey).into(),
            ErrorCode::WrongKey,
        ),
        (ServersError::TaskFailed.into(), ErrorCode::Internal),
        (
            ServersError::Store(StoreError::WriterGone).into(),
            ErrorCode::Store,
        ),
        (StoreError::NotFound.into(), ErrorCode::Store),
        (SettingError::Reserved.into(), ErrorCode::InvalidInput),
        (
            SettingError::Store(StoreError::WriterGone).into(),
            ErrorCode::Store,
        ),
    ] {
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(error.trace_id, None);
    }
}

/// Spec M2-02, R10: a session action's errors. What wasn't allowed says why,
/// and never what the server said.
#[test]
fn every_action_error_has_its_code() {
    use switchloft_core::caps::Reason;

    let too_old = || Reason::VersionTooOld {
        min: "2024.9.1".parse().expect("a version"),
    };
    let forbidden = || ApiError::Forbidden {
        message: Some(PRIVATE.to_owned()),
        trace_id: Some(TRACE.to_owned()),
    };
    let failed = ApiError::Server {
        status: 500,
        message: Some(PRIVATE.to_owned()),
        trace_id: Some(TRACE.to_owned()),
    };
    for (error, code, trace_id) in [
        (ActionError::UnknownSession, ErrorCode::NotFound, None),
        (
            ActionError::NotAllowed(too_old()),
            ErrorCode::Unsupported,
            None,
        ),
        (
            ActionError::NotAllowed(Reason::EngineUnsupported),
            ErrorCode::Unsupported,
            None,
        ),
        (
            ActionError::NotAllowed(Reason::KeyScope),
            ErrorCode::Forbidden,
            None,
        ),
        (
            ActionError::Forbidden(forbidden()),
            ErrorCode::Forbidden,
            Some(TRACE),
        ),
        (ActionError::NoConnection, ErrorCode::Unreachable, None),
        (ActionError::Api(failed), ErrorCode::Server, Some(TRACE)),
        (
            ActionError::Store(StoreError::WriterGone),
            ErrorCode::Store,
            None,
        ),
    ] {
        let error = BridgeError::from(error);
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(error.trace_id.as_deref(), trace_id, "{error:?}");
        assert!(!error.message.contains("15550001111"), "{error:?}");
    }
    let error = BridgeError::from(ActionError::NotAllowed(too_old()));
    assert!(error.message.contains("2024.9.1"), "{error:?}");
}

/// Spec M3-08: the inbox's and the threads' errors. A server's answer keeps
/// its trace id, and never its words.
#[test]
fn every_inbox_error_has_its_code() {
    use switchloft_core::inbox::InboxError;
    use switchloft_core::sync::{RemoteError, SyncError, Unavailable};

    let failed = || ApiError::Server {
        status: 500,
        message: Some(PRIVATE.to_owned()),
        trace_id: Some(TRACE.to_owned()),
    };
    for (error, code, trace_id) in [
        (InboxError::NotCached, ErrorCode::NotCached, None),
        (InboxError::Cancelled, ErrorCode::Cancelled, None),
        // Spec M3-09, R11: more chats than `chat_rows` reads at once.
        (InboxError::TooManyChats, ErrorCode::InvalidInput, None),
        (
            InboxError::Store(StoreError::WriterGone),
            ErrorCode::Store,
            None,
        ),
        (
            InboxError::Sync(SyncError::UnknownSession),
            ErrorCode::NotFound,
            None,
        ),
        (
            InboxError::Sync(SyncError::Unavailable(Unavailable::NowebStore)),
            ErrorCode::Unsupported,
            None,
        ),
        (
            InboxError::Sync(SyncError::Store(StoreError::WriterGone)),
            ErrorCode::Store,
            None,
        ),
        (
            InboxError::Sync(SyncError::Remote(RemoteError::NotConnected)),
            ErrorCode::Unreachable,
            None,
        ),
        (
            InboxError::Sync(SyncError::Remote(RemoteError::Api(failed()))),
            ErrorCode::Server,
            Some(TRACE),
        ),
        (
            InboxError::Sync(SyncError::Stalled),
            ErrorCode::Server,
            None,
        ),
        (
            InboxError::Remote(RemoteError::NotConnected),
            ErrorCode::Unreachable,
            None,
        ),
        (
            InboxError::Remote(RemoteError::Api(failed())),
            ErrorCode::Server,
            Some(TRACE),
        ),
    ] {
        let error = BridgeError::from(error);
        assert_eq!(error.code, code, "{error:?}");
        assert_eq!(error.trace_id.as_deref(), trace_id, "{error:?}");
        assert!(!error.message.is_empty());
        assert!(!error.message.contains("15550001111"), "{error:?}");
        assert!(!error.message.contains("hunter2"), "{error:?}");
    }
}

/// Spec M3-08b, AC5 (R4): a store failure inside a sync call, also one that
/// ingest shares with its whole batch, keeps the store error's cause in the
/// message, as a store failure of its own does.
#[test]
fn a_store_failure_inside_a_sync_call_keeps_its_cause() {
    use std::sync::Arc;

    use switchloft_core::inbox::InboxError;

    let failed = || StoreError::Io(std::io::Error::other("the disk is full"));
    let own = BridgeError::from(failed());
    assert!(own.message.contains("the disk is full"), "{own:?}");

    for error in [
        BridgeError::from(SyncError::Store(failed())),
        BridgeError::from(SyncError::Ingest(IngestError::Store(Arc::new(failed())))),
        BridgeError::from(InboxError::Sync(SyncError::Ingest(IngestError::Store(
            Arc::new(failed()),
        )))),
    ] {
        assert_eq!(error, own);
    }
}

/// Spec M3-12, R8: every media error has its code. A failed download is the
/// server's, but for a network that failed; its text never repeats the
/// server's words or a link.
#[test]
fn every_media_error_has_its_code() {
    use switchloft_core::caps::Reason;
    use switchloft_core::media::MediaError;

    let cases = vec![
        (MediaError::NotCached, ErrorCode::NotCached),
        (MediaError::NoMedia, ErrorCode::InvalidInput),
        (MediaError::NoVariant, ErrorCode::InvalidInput),
        (
            MediaError::Unavailable(Reason::TierLimit),
            ErrorCode::Unsupported,
        ),
        (MediaError::NotConnected, ErrorCode::Unreachable),
        (MediaError::Failed, ErrorCode::Server),
        (MediaError::BadLink, ErrorCode::Server),
        (MediaError::TooLarge, ErrorCode::Internal),
        (MediaError::Store(StoreError::WriterGone), ErrorCode::Store),
    ];
    for (error, code) in cases {
        let what = format!("{error:?}");
        assert_eq!(BridgeError::from(error).code, code, "{what}");
    }
    // Listed one by one, not worked out the way the code does it.
    let expected = [
        ErrorCode::Server,      // Unauthorized: can be another host's
        ErrorCode::Server,      // Forbidden: likewise
        ErrorCode::Server,      // NotFound
        ErrorCode::Server,      // Unsupported
        ErrorCode::Server,      // ReachoutTimelock
        ErrorCode::Server,      // MessageCapped
        ErrorCode::Server,      // RateLimited
        ErrorCode::Server,      // Rejected
        ErrorCode::Server,      // Server
        ErrorCode::Server,      // Decode
        ErrorCode::Tls,         // Network: Tls
        ErrorCode::Unreachable, // Network: Connect
        ErrorCode::Unreachable, // Network: Dns
        ErrorCode::Unreachable, // Network: Timeout
        ErrorCode::Unreachable, // Network: Other
        ErrorCode::Internal,    // InvalidRequest
    ];
    let sources = api_errors();
    assert_eq!(sources.len(), expected.len());
    for ((source, _), code) in sources.into_iter().zip(expected) {
        let trace_id = source.trace_id().map(str::to_owned);
        let what = format!("{source:?}");
        let error = BridgeError::from(MediaError::Api(source));
        assert_eq!(error.code, code, "{what}");
        assert_eq!(error.trace_id, trace_id, "{what}");
        assert!(!error.message.contains("15550001111"), "{error:?}");
        assert!(!error.message.contains("hunter2"), "{error:?}");
    }
}

/// Spec M4-01, design notes (bridge): a temp id of no send, a send that can't do it now and a
/// mention that isn't one are invalid input; a session that isn't stored is
/// not found.
#[test]
fn outbox_errors_have_their_codes() {
    use switchloft_core::outbox::{OutboxError, OutboxState};

    for (error, code) in [
        (OutboxError::UnknownSession, ErrorCode::NotFound),
        (OutboxError::UnknownSend, ErrorCode::InvalidInput),
        (
            OutboxError::WrongState(OutboxState::Sending),
            ErrorCode::InvalidInput,
        ),
        (OutboxError::InvalidMention, ErrorCode::InvalidInput),
        (OutboxError::EmptyText, ErrorCode::InvalidInput),
        (OutboxError::UnusableChat, ErrorCode::InvalidInput),
        (OutboxError::Store(StoreError::WriterGone), ErrorCode::Store),
    ] {
        let text = error.to_string();
        let bridged = BridgeError::from(error);
        assert_eq!(bridged.code, code, "{text}");
        assert_eq!(bridged.trace_id, None);
    }
    let wrong = BridgeError::from(OutboxError::WrongState(OutboxState::Sent));
    assert_eq!(wrong.message, "the send can't do that now: it is sent");
}
