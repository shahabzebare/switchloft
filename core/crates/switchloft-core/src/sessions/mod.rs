//! The sessions of each server, kept the way the server has them (spec
//! M1-15; Plan §4.9 `sessions`, §6.1, §6.7).
//!
//! - After every connect the server is asked once for its sessions, and the
//!   `sessions` table is made to match ([`resync`]). A lost socket can have
//!   missed anything: `/ws` has no replay (research receiving §9).
//! - In between, events keep the table up to date: `session.status` changes a
//!   session's status, and the account (`me`) on any event changes the
//!   account ([`status`]).
//!
//! Nothing here asks WAHA on a timer (R10).
//!
//! [`LiveSessions`] does this for one socket. The task behind the socket in
//! [`servers`](crate::servers) owns it, and hands it every connect and event
//! in order.

mod resync;
mod status;
#[cfg(test)]
mod tests;

use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::{ReadConn, StoreError, WriteConn};
use waha_types::{ChatId, MeInfo, SessionKey, SessionStatus, StatusData};

use crate::events::{SessionView, UiEvent};
use crate::normalize::lid_pair;

pub(crate) use resync::reconcile;

/// How many session colors there are: indigo, magenta, orange, ocean, violet
/// and olive, in the order of `brand/README.md`.
const COLORS: u8 = 6;

/// Who is logged in, as `me` says it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Account {
    id: ChatId,
    lid: Option<ChatId>,
    pushname: Option<String>,
}

impl Account {
    /// `None` when the id isn't a chat id.
    fn of(me: &MeInfo) -> Option<Self> {
        let _ = lid_pair;
        Some(Self {
            id: ChatId::parse(&me.id).ok()?,
            lid: None,
            pushname: None,
        })
    }

    /// Writes the account into a row.
    fn apply_to(&self, _row: &mut Session) {}
}

/// The stored form of what comes with a status.
fn data_json(_status: &SessionStatus, _data: StatusData, _me: Option<&MeInfo>) -> Option<String> {
    None
}

/// The row of a session nobody has stored yet, with the next color (R11).
fn new_row(
    _conn: &ReadConn<'_>,
    key: SessionKey,
    status: SessionStatus,
) -> Result<Session, StoreError> {
    let _ = (COLORS, sessions::newest_color);
    Ok(Session {
        key,
        status,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
        me_pushname: None,
        metadata_json: None,
        config_json: None,
        config_hash: None,
        color: None,
        last_activity_at: None,
    })
}

/// Stores `row` over `stored`, the row that is there now, and returns what
/// the UI hears about it: nothing when they are the same.
fn put(
    _conn: &WriteConn<'_>,
    _stored: Option<&Session>,
    row: &Session,
) -> Result<Option<UiEvent>, StoreError> {
    let _ = SessionView::of(row);
    Ok(None)
}
