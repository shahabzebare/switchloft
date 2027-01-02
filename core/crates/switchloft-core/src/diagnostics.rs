//! Diagnostics (spec M5-05; Plan §8): the recent errors of every server, and
//! the report a user can paste into a public bug report.
//!
//! [`ErrorRing`] keeps the last [`ERROR_RING_CAPACITY`] errors of the REST
//! clients and the sockets, in memory only. An entry names the endpoint by
//! its definition's path template, never by the path that was sent, and
//! holds no body, no URL and no chat or message id.
//!
//! [`crate::app::App::diagnostics_report`] writes the report, with what the
//! bridge and the UI say in a [`ReportEnv`]. Servers and sessions are
//! `server-1`, `session-1` and so on, unless the user wants their names in
//! it. It never holds a URL or host, a chat or message id, a phone number,
//! message text, a caption, a file name or the account's ids, with names or
//! without, nor an API key that the core holds (R5). With names on, a name
//! is normalized (invisible characters out, NFKC), loses those keys and the
//! known hosts, URLs and ids, and shows only when what is left is plain:
//! letters of any script, spaces, `-`, `_` and two digits at most. Else it
//! is `(name hidden)`, as every name is while the keys can't be masked.
//!
//! A key the core doesn't hold, because the keychain didn't give it, can't
//! be masked: the report never reads the keychain. A name that has such a
//! key in it, made of letters, `-`, `_` and two digits at most, shows with
//! names on.

mod error_ring;
mod report;
#[cfg(test)]
mod tests;

pub use error_ring::{ERROR_RING_CAPACITY, ErrorEntry, ErrorRing, ErrorSource};
pub(crate) use error_ring::{RestErrors, SocketErrors};
pub use report::ReportEnv;
pub(crate) use report::{ReportInput, ReportServer, ReportSession, normalized_name, render};
