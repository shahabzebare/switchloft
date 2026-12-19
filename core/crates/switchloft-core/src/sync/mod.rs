//! Getting messages into the store (Plan §4.9 `sync`, §6.4).
//!
//! [`ingest`] is the one way into the message store, for events from the
//! sockets and for pages from REST (spec M3-04). [`kinds`] tells what a
//! message is. `patches` changes stored messages by ack, edit, revoke and
//! reaction events, and `pending` keeps the patches whose message isn't
//! stored yet (spec M3-05).

pub mod ingest;
pub mod kinds;
pub(crate) mod patches;
pub(crate) mod pending;
