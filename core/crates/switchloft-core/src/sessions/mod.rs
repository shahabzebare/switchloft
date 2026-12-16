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
use waha_types::{
    ChatId, MeInfo, MessageCapping, ReachoutTimelock, SessionKey, SessionStatus, StatusData,
};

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
    /// `None` when the id isn't a chat id. The ids come without a device
    /// number, like the chat ids they are compared with.
    fn of(me: &MeInfo) -> Option<Self> {
        let pair = me.lid.as_deref().and_then(|lid| lid_pair(lid, &me.id));
        let (id, lid) = match pair {
            Some((lid, id)) => (id, Some(lid)),
            None => (ChatId::parse(&me.id).ok()?, None),
        };
        Some(Self {
            id,
            lid,
            pushname: me.push_name.clone(),
        })
    }

    /// Writes the account into a row. Some events leave the LID or the name
    /// out: for the same account the stored ones still stand.
    fn apply_to(&self, row: &mut Session) {
        let Self { id, lid, pushname } = self.clone();
        let is_same = row.me_id.as_ref() == Some(&id);
        row.me_id = Some(id);
        row.me_lid = lid.or(row.me_lid.take().filter(|_| is_same));
        row.me_pushname = pushname.or(row.me_pushname.take().filter(|_| is_same));
    }
}

/// The stored form of what comes with a status: JSON text in WAHA's own shape
/// ([`StatusData::to_json`]), or `None` when there is nothing.
///
/// A `WORKING` event names only the restriction that changed, and `me` has
/// both (research receiving §4.1), so what the event leaves out comes from
/// there.
fn data_json(status: &SessionStatus, data: StatusData, me: Option<&MeInfo>) -> Option<String> {
    let data = match data {
        StatusData::None if *status == SessionStatus::Working => restrictions(None, None, me),
        StatusData::Working {
            reachout_timelock,
            message_capping,
        } => restrictions(reachout_timelock, message_capping, me),
        data => data,
    };
    data.to_json().map(|json| json.to_string())
}

/// What comes with `WORKING`: the given restrictions, and from `me` the ones
/// that aren't given.
fn restrictions(
    reachout_timelock: Option<ReachoutTimelock>,
    message_capping: Option<MessageCapping>,
    me: Option<&MeInfo>,
) -> StatusData {
    let reachout_timelock = reachout_timelock.or_else(|| me?.reachout_timelock.clone());
    let message_capping = message_capping.or_else(|| me?.message_capping.clone());
    if reachout_timelock.is_none() && message_capping.is_none() {
        return StatusData::None;
    }
    StatusData::Working {
        reachout_timelock,
        message_capping,
    }
}

/// The row of a session nobody has stored yet, with the next color (R11).
fn new_row(
    conn: &ReadConn<'_>,
    key: SessionKey,
    status: SessionStatus,
) -> Result<Session, StoreError> {
    let newest = sessions::newest_color(conn)?;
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
        color: Some(newest.map_or(0, |color| (color % COLORS + 1) % COLORS)),
        last_activity_at: None,
    })
}

/// Stores `row` over `stored`, the row that is there now, and returns what
/// the UI hears about it: nothing when they are the same.
fn put(
    conn: &WriteConn<'_>,
    stored: Option<&Session>,
    row: &Session,
) -> Result<Option<UiEvent>, StoreError> {
    if stored == Some(row) {
        return Ok(None);
    }
    sessions::upsert(conn, row)?;
    let session = SessionView::of(row);
    let is_only_the_status = stored.is_some_and(|stored| {
        let with_the_status = Session {
            status: row.status.clone(),
            status_data_json: row.status_data_json.clone(),
            status_at: row.status_at,
            ..stored.clone()
        };
        with_the_status == *row
    });
    Ok(Some(if is_only_the_status {
        UiEvent::SessionStatus {
            session: session.key,
            status: session.status,
            data: session.data,
            status_at: session.status_at,
        }
    } else {
        UiEvent::SessionUpsert { session }
    }))
}
