//! Getting messages into the store (Plan §4.9 `sync`, §6.4).
//!
//! [`ingest`] is the one way into the message store, for events from the
//! sockets and for pages from REST (spec M3-04). [`kinds`] tells what a
//! message is.

pub mod ingest;
pub mod kinds;
