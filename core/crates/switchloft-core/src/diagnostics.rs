//! Diagnostics (spec M5-05; Plan §8): the recent errors of every server, and
//! the report a user can paste into a public bug report.
//!
//! [`ErrorRing`] keeps the last [`ERROR_RING_CAPACITY`] errors of the REST
//! clients and the sockets, in memory only. An entry names the endpoint by
//! its definition's path template, never by the path that was sent, and
//! holds no body, no URL and no chat or message id.

mod error_ring;

pub use error_ring::{ERROR_RING_CAPACITY, ErrorEntry, ErrorRing, ErrorSource};
pub(crate) use error_ring::{RestErrors, SocketErrors};
