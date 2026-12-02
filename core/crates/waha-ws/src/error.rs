//! Why [`crate::WsClient::spawn`] refused a config. Nothing here echoes the
//! base URL, which could hold a password, or the key.

/// A config [`crate::WsClient::spawn`] can't use. Checked before anything is
/// sent over the network.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WsError {
    /// The base URL isn't an `http` or `https` URL with a host, or has a
    /// query, a fragment or user info. The text says which, never the URL.
    #[error("invalid base URL: {0}")]
    InvalidBaseUrl(&'static str),
    /// The events list is empty.
    #[error("the events list is empty")]
    NoEvents,
    /// `*`, `engine.event` or an empty name in the events list (Plan §4.4).
    #[error("event {0:?} is not allowed on this socket")]
    ForbiddenEvent(String),
    /// [`crate::Scope::Session`] with an empty name.
    #[error("the session name is empty")]
    EmptySessionName,
    /// A zero ping interval, an idle timeout no longer than it, or an idle
    /// timeout longer than an hour.
    #[error("invalid heartbeat: {0}")]
    InvalidHeartbeat(&'static str),
    /// A zero delay, `initial` longer than `max`, or a zero `reset_after`.
    #[error("invalid backoff: {0}")]
    InvalidBackoff(&'static str),
    /// A zero connect timeout.
    #[error("the connect timeout is zero")]
    InvalidConnectTimeout,
    /// No Tokio runtime is running on this thread.
    #[error("no Tokio runtime is running")]
    NoRuntime,
}
