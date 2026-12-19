//! What one event says about its session (spec M1-15, R3 to R5). The functions
//! here run inside a store operation.

use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::{StoreError, WriteConn};
use waha_types::{MeInfo, ServerId, SessionKey, SessionStatus, SessionStatusBody, StatusEntry};

use super::{Account, data_json, history, new_row, put};
use crate::events::UiEvent;

/// One `session.status` event, ready to be stored. It has no `Debug`: the data
/// can hold a passkey challenge.
#[derive(Clone)]
pub(super) struct StatusReport {
    pub(super) key: SessionKey,
    status: SessionStatus,
    data_json: Option<String>,
    /// The envelope's `timestamp`, in Unix milliseconds.
    at: i64,
    /// The envelope's `me`.
    account: Option<Account>,
    /// The last few changes the event lists, oldest first (spec M2-03, R2).
    statuses: Vec<StatusEntry>,
}

impl StatusReport {
    /// The event with this payload, and with `timestamp` and `me` from its
    /// envelope.
    pub(super) fn new(
        key: SessionKey,
        timestamp: i64,
        body: &SessionStatusBody,
        me: Option<&MeInfo>,
    ) -> Self {
        Self {
            key,
            status: body.status.clone(),
            data_json: data_json(&body.status, body.data.clone(), me),
            at: timestamp,
            account: me.and_then(Account::of),
            statuses: body.statuses.clone(),
        }
    }
}

/// Stores the status an event reports (R3, R4). An event that is older than
/// the stored status is ignored, and the same event again changes nothing.
///
/// Either way it goes into the session's status history, with the changes
/// it lists (spec M2-03, R2): an older event is a change all the same.
pub(super) fn store(
    conn: &WriteConn<'_>,
    report: StatusReport,
) -> Result<Option<UiEvent>, StoreError> {
    let StatusReport {
        key,
        status,
        data_json,
        at,
        account,
        statuses,
    } = report;
    let record = |conn: &WriteConn<'_>| {
        let data = data_json.as_deref();
        history::record_event(conn, &key, &status, at, data, &statuses)
    };
    let stored = sessions::get(conn, &key)?;
    let mut row = match &stored {
        Some(stored) if stored.status_at.is_some_and(|stored_at| at < stored_at) => {
            record(conn)?;
            return Ok(None);
        }
        Some(stored) => stored.clone(),
        None => new_row(conn, key.clone(), status.clone())?,
    };
    row.status = status.clone();
    row.status_data_json = data_json.clone();
    row.status_at = Some(at);
    if let Some(account) = account {
        // The data is this event's, which came with this account.
        account.log_in(conn, &mut row)?;
    }
    let told = put(conn, stored.as_ref(), &row)?;
    record(conn)?;
    Ok(told)
}

/// Stores the account an event names (R5). A session that isn't stored stays
/// that way: its first `session.status` brings the account along. Chats are
/// stored under its name even so, and they are this account's from now on.
///
/// A `WORKING` session that has another account now keeps its status, but
/// not what the old account's `WORKING` brought: its restrictions are that
/// account's (spec M2-03, R7).
///
/// A session that was deleted, and that nothing has brought back since,
/// takes no account (spec M2-03b, R1): the event came late. Its account
/// would be the first one of the name, and would claim what the next
/// account stores under it.
///
/// Returns `None` then, when nothing is stored. Otherwise what the UI hears
/// about it, if anything.
pub(super) fn store_account(
    conn: &WriteConn<'_>,
    key: &SessionKey,
    account: &Account,
) -> Result<Option<Option<UiEvent>>, StoreError> {
    let Some(stored) = sessions::get(conn, key)? else {
        if sessions::is_deleted(conn, key)? {
            return Ok(None);
        }
        account.claim(conn, key)?;
        return Ok(Some(None));
    };
    let mut row = stored.clone();
    if account.log_in(conn, &mut row)? && row.status == SessionStatus::Working {
        row.status_data_json = None;
    }
    put(conn, Some(&stored), &row).map(Some)
}

/// Drops what came with a passkey status of the server's sessions. The status
/// stays: only the server can say that it is over.
pub(super) fn drop_passkey_data(
    conn: &WriteConn<'_>,
    server: ServerId,
) -> Result<Vec<UiEvent>, StoreError> {
    let mut events = Vec::new();
    for stored in sessions::list_by_server(conn, server)? {
        if matches!(
            stored.status,
            SessionStatus::PasskeyRequired | SessionStatus::PasskeyConfirmationRequired
        ) {
            let row = Session {
                status_data_json: None,
                ..stored.clone()
            };
            events.extend(put(conn, Some(&stored), &row)?);
        }
    }
    Ok(events)
}
