//! The last errors of the REST clients and the sockets (spec M5-05, R3).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use waha_api::{ApiError, CallObserver, FailedCall, Method, NetworkKind, Scope};
use waha_types::ServerId;
use waha_ws::DisconnectReason;

use crate::sleep::{Clock, unix_ms};

/// How many errors [`ErrorRing`] keeps: the oldest goes first.
pub const ERROR_RING_CAPACITY: usize = 100;

/// Where an error came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorSource {
    /// A REST request.
    Rest,
    /// The server's socket: its handshake, or the open socket.
    WebSocket,
}

/// One error. Every text in it is a fixed one of this build or of the
/// endpoint definitions, but for the session's name and the trace id (32
/// hex digits): nothing comes from a URL, a body or the server's words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorEntry {
    /// When, in Unix milliseconds, by this computer's clock.
    pub at_ms: i64,
    /// The server.
    pub server: ServerId,
    /// The session's name, for a request of one session.
    pub session: Option<String>,
    /// A REST request or the socket.
    pub source: ErrorSource,
    /// The HTTP method, such as `GET`: the socket's handshake is a `GET`.
    pub method: &'static str,
    /// The endpoint's path template, such as
    /// `/api/{session}/chats/{chatId}/messages`, or `/ws` for the socket.
    pub route: &'static str,
    /// The HTTP status, when an answer came.
    pub status: Option<u16>,
    /// What kind of error: `waha_api::ApiError`'s variant, such as `Server`
    /// or `Network(Timeout)`, or why the socket dropped, such as `Closed` or
    /// `PingTimeout`.
    pub kind: &'static str,
    /// The WebSocket close code, when the server closed the socket.
    pub close_code: Option<u16>,
    /// The trace id of the answer's `traceparent` header, to find the
    /// request in WAHA's log.
    pub trace_id: Option<String>,
    /// How many times it came in a row: a socket that fails the same way
    /// again is one entry, with the time of the last (see
    /// [`ErrorRing::record`]). 1 for every other error.
    pub count: u32,
}

impl ErrorEntry {
    /// Whether `next` is this socket error again: the same server, source,
    /// route, kind, status and close code.
    fn is_again(&self, next: &ErrorEntry) -> bool {
        self.source == ErrorSource::WebSocket
            && (self.server, self.source, self.route, self.kind)
                == (next.server, next.source, next.route, next.kind)
            && (self.status, self.close_code) == (next.status, next.close_code)
    }
}

/// The last [`ERROR_RING_CAPACITY`] errors, oldest first. In memory only.
#[derive(Debug, Default)]
pub struct ErrorRing {
    entries: Mutex<VecDeque<ErrorEntry>>,
}

impl ErrorRing {
    /// Keeps `entry`, and drops the oldest when there are too many.
    ///
    /// A socket error that is the same as the newest entry of its server
    /// (the same kind, status and close code) isn't a new entry: that one
    /// counts one more and takes the new time, and moves to the end. So a
    /// server that is down all night keeps one entry, and another server's
    /// errors in between don't split it.
    pub(crate) fn record(&self, entry: ErrorEntry) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let mut entry = entry;
        if entry.source == ErrorSource::WebSocket
            && let Some(at) = entries.iter().rposition(|kept| kept.server == entry.server)
            && entries[at].is_again(&entry)
            && let Some(before) = entries.remove(at)
        {
            entry.count = before.count.saturating_add(entry.count);
        }
        if entries.len() >= ERROR_RING_CAPACITY {
            entries.pop_front();
        }
        entries.push_back(entry);
    }

    /// What it keeps now, oldest first.
    pub fn entries(&self) -> Vec<ErrorEntry> {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }
}

/// Records the failed calls of one server's REST client.
pub(crate) struct RestErrors {
    ring: Arc<ErrorRing>,
    server: ServerId,
    clock: Arc<dyn Clock>,
}

impl RestErrors {
    pub(crate) fn new(ring: Arc<ErrorRing>, server: ServerId, clock: Arc<dyn Clock>) -> Self {
        Self {
            ring,
            server,
            clock,
        }
    }
}

impl CallObserver for RestErrors {
    fn failed(&self, call: FailedCall<'_>) {
        let error = call.error;
        self.ring.record(ErrorEntry {
            at_ms: unix_ms(self.clock.now()),
            server: self.server,
            session: match call.scope {
                Scope::Server => None,
                Scope::Session(name) => Some(name.clone()),
            },
            source: ErrorSource::Rest,
            method: method_name(&call.endpoint.method),
            route: call.endpoint.path_template,
            status: error.status(),
            kind: match error {
                ApiError::Network { kind, .. } => network_kind_name(*kind),
                error => error.kind_name(),
            },
            close_code: None,
            trace_id: error.trace_id().map(str::to_owned),
            count: 1,
        });
    }
}

/// Records why one server's socket dropped or didn't open.
pub(crate) struct SocketErrors {
    ring: Arc<ErrorRing>,
    server: ServerId,
    clock: Arc<dyn Clock>,
}

impl SocketErrors {
    pub(crate) fn new(ring: Arc<ErrorRing>, server: ServerId, clock: Arc<dyn Clock>) -> Self {
        Self {
            ring,
            server,
            clock,
        }
    }

    /// The socket dropped or didn't open. A reconnect the app asked for is
    /// no error. The close reason and the network error's text are left out:
    /// they are the server's or the OS's words, and can name the host.
    pub(crate) fn dropped(&self, reason: &DisconnectReason) {
        let (kind, status, close_code) = match reason {
            DisconnectReason::ReconnectRequested => return,
            DisconnectReason::Unauthorized => ("Unauthorized", Some(401), None),
            DisconnectReason::Forbidden => ("Forbidden", Some(403), None),
            DisconnectReason::HandshakeRejected { status } => ("Rejected", Some(*status), None),
            DisconnectReason::Closed { code, .. } => ("Closed", None, Some(*code)),
            DisconnectReason::PingTimeout => ("PingTimeout", None, None),
            DisconnectReason::Network { .. } => ("Network", None, None),
        };
        self.ring.record(ErrorEntry {
            at_ms: unix_ms(self.clock.now()),
            server: self.server,
            session: None,
            source: ErrorSource::WebSocket,
            method: "GET",
            route: SOCKET_ROUTE,
            status,
            kind,
            close_code,
            trace_id: None,
            count: 1,
        });
    }
}

/// The socket's path, below the server's base URL.
const SOCKET_ROUTE: &str = "/ws";

/// The method's name. WAHA's endpoints use the five below.
fn method_name(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::PATCH => "PATCH",
        Method::DELETE => "DELETE",
        _ => "OTHER",
    }
}

/// `Network` with what failed.
fn network_kind_name(kind: NetworkKind) -> &'static str {
    match kind {
        NetworkKind::Connect => "Network(Connect)",
        NetworkKind::Dns => "Network(Dns)",
        NetworkKind::Tls => "Network(Tls)",
        NetworkKind::Timeout => "Network(Timeout)",
        NetworkKind::Other => "Network(Other)",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(at_ms: i64) -> ErrorEntry {
        ErrorEntry {
            at_ms,
            server: ServerId::new(),
            session: Some("default".to_owned()),
            source: ErrorSource::Rest,
            method: "GET",
            route: "/api/{session}/chats/overview",
            status: Some(500),
            kind: "Server",
            close_code: None,
            trace_id: None,
            count: 1,
        }
    }

    /// AC2 (R3): 150 errors keep the last 100, oldest first.
    #[test]
    fn keeps_the_last_100_of_150_errors() {
        let ring = ErrorRing::default();
        for at_ms in 0..150 {
            ring.record(entry(at_ms));
        }
        let kept: Vec<i64> = ring.entries().iter().map(|entry| entry.at_ms).collect();
        assert_eq!(kept, (50..150).collect::<Vec<_>>());
    }

    /// A socket error of `server` at `at_ms`, of `kind`.
    fn socket(
        server: ServerId,
        kind: &'static str,
        close_code: Option<u16>,
        at_ms: i64,
    ) -> ErrorEntry {
        ErrorEntry {
            at_ms,
            server,
            session: None,
            source: ErrorSource::WebSocket,
            method: "GET",
            route: "/ws",
            status: None,
            kind,
            close_code,
            trace_id: None,
            count: 1,
        }
    }

    /// LOW-3 (R3): a socket that keeps failing the same way is one entry,
    /// with how many times and the last time, so a server that is down all
    /// night doesn't push the REST errors out. Another server's errors in
    /// between don't split it; another error of the same server does.
    #[test]
    fn a_socket_that_keeps_failing_is_one_entry_with_a_count() {
        let (a, b) = (ServerId::new(), ServerId::new());
        let ring = ErrorRing::default();
        let mut rest = entry(0);
        rest.server = a;
        ring.record(rest.clone());
        for at in 1..=300 {
            ring.record(socket(a, "Network", None, at * 10));
            ring.record(socket(b, "Network", None, at * 10 + 1));
        }
        let kept = ring.entries();
        assert_eq!(kept.len(), 3, "{kept:?}");
        assert_eq!(kept[0], rest);
        assert_eq!(
            kept[1],
            ErrorEntry {
                count: 300,
                ..socket(a, "Network", None, 3000)
            }
        );
        assert_eq!(
            kept[2],
            ErrorEntry {
                count: 300,
                ..socket(b, "Network", None, 3001)
            }
        );

        // Another kind, then the first again: three entries of `a`.
        ring.record(socket(a, "Closed", Some(1011), 4000));
        ring.record(socket(a, "Closed", Some(1012), 4001));
        ring.record(socket(a, "Network", None, 4002));
        let kinds: Vec<(&str, Option<u16>, u32)> = ring
            .entries()
            .iter()
            .filter(|entry| entry.server == a && entry.source == ErrorSource::WebSocket)
            .map(|entry| (entry.kind, entry.close_code, entry.count))
            .collect();
        assert_eq!(
            kinds,
            [
                ("Network", None, 300),
                ("Closed", Some(1011), 1),
                ("Closed", Some(1012), 1),
                ("Network", None, 1),
            ]
        );
    }

    /// LOW-3: REST errors are never merged.
    #[test]
    fn rest_errors_are_never_merged() {
        let ring = ErrorRing::default();
        let (first, second) = (
            entry(1),
            ErrorEntry {
                at_ms: 2,
                ..entry(1)
            },
        );
        ring.record(first.clone());
        ring.record(second.clone());
        assert_eq!(ring.entries(), [first, second]);
    }

    /// Review nit (R3): a REST error of the same server in between splits a
    /// run of socket errors.
    #[test]
    fn a_rest_error_in_between_splits_a_run() {
        let server = ServerId::new();
        let ring = ErrorRing::default();
        ring.record(socket(server, "Network", None, 1));
        let mut rest = entry(2);
        rest.server = server;
        ring.record(rest);
        ring.record(socket(server, "Network", None, 3));
        let counts: Vec<(ErrorSource, u32)> = ring
            .entries()
            .iter()
            .map(|entry| (entry.source, entry.count))
            .collect();
        assert_eq!(
            counts,
            [
                (ErrorSource::WebSocket, 1),
                (ErrorSource::Rest, 1),
                (ErrorSource::WebSocket, 1),
            ]
        );
    }
}
