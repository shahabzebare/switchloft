//! What the client sends to its owner (spec R6, R11): connection signals and
//! envelopes, in order, on one bounded channel.

use std::fmt;

use waha_types::ServerId;

use crate::envelope::Envelope;

/// How many outputs the channel holds before the reader waits for the
/// consumer.
pub const OUTPUT_CAPACITY: usize = 256;

/// One item from the client, in the order things happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsOutput {
    /// The socket opened, dropped or reopened.
    Signal(WsSignal),
    /// One decoded event, never seen before on this server.
    Event(Box<Envelope>),
}

/// The socket's state changes (spec R6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsSignal {
    /// The first socket opened.
    Connected {
        /// The server, from [`crate::WsConfig::server`].
        server: ServerId,
    },
    /// The socket dropped, or an attempt to open one failed. Sent once per
    /// drop and once per failed attempt, so a 401 before the first open is
    /// reported too.
    Disconnected {
        /// The server.
        server: ServerId,
        /// Why.
        reason: DisconnectReason,
    },
    /// A socket opened again after a drop. Events between `gap_since` and
    /// now may be missing: `/ws` has no replay, so the owner gap-fills over
    /// REST (#69).
    Reconnected {
        /// The server.
        server: ServerId,
        /// Local Unix milliseconds when the last frame before the drop was
        /// read: an event, a pong, a ping, or any other frame (spec R6).
        /// When the dropped socket got no frame at all, the time it opened.
        /// The server's frames arrive in order, so everything it sent
        /// before that time has arrived.
        gap_since: i64,
    },
}

/// Why the socket dropped or didn't open. Texts are scrubbed of keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisconnectReason {
    /// The handshake got 401: the key is wrong.
    Unauthorized,
    /// The handshake got 403: the key can't open this socket (for example a
    /// key scoped to another session).
    Forbidden,
    /// The handshake got another HTTP status.
    HandshakeRejected {
        /// The status code.
        status: u16,
    },
    /// The server closed the socket with a close frame.
    Closed {
        /// The close code; 1005 when the frame had none.
        code: u16,
        /// The close reason, scrubbed.
        reason: String,
    },
    /// No frame arrived for the idle timeout.
    PingTimeout,
    /// The connection failed or broke: refused, reset, timed out, TLS, or a
    /// protocol error.
    Network {
        /// What happened, scrubbed. For diagnostics only.
        message: String,
    },
    /// [`crate::WsHandle::reconnect_now`] closed the socket.
    ReconnectRequested,
}

impl fmt::Display for DisconnectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unauthorized => f.write_str("the handshake got 401 Unauthorized"),
            Self::Forbidden => f.write_str("the handshake got 403 Forbidden"),
            Self::HandshakeRejected { status } => write!(f, "the handshake got HTTP {status}"),
            Self::Closed { code, reason } if reason.is_empty() => {
                write!(f, "the server closed the socket ({code})")
            }
            Self::Closed { code, reason } => {
                write!(f, "the server closed the socket ({code}: {reason})")
            }
            Self::PingTimeout => f.write_str("no frame or pong arrived in time"),
            Self::Network { message } => write!(f, "network error: {message}"),
            Self::ReconnectRequested => f.write_str("a reconnect was requested"),
        }
    }
}
