//! Getting messages into the store (Plan §4.9 `sync`, §6.4).
//!
//! [`ingest`] is the one way into the message store, for events from the
//! sockets and for pages from REST (spec M3-04). [`kinds`] tells what a
//! message is. `patches` changes stored messages by ack, edit, revoke and
//! reaction events, and `pending` keeps the patches whose message isn't
//! stored yet (spec M3-05).
//!
//! [`engine`] decides what to ask WAHA and when (spec M3-06): a session's
//! first sync, the gap-fill after each reconnect or wake, and older pages of
//! a chat on demand, through [`RemoteError`]'s `remote`.

pub mod engine;
pub mod ingest;
pub mod kinds;
pub(crate) mod patches;
pub(crate) mod pending;
pub(crate) mod remote;

pub use engine::{HistoryPage, SyncError, SyncPhase, Unavailable};
pub use remote::RemoteError;
