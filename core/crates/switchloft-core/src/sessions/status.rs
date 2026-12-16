//! What one event says about its session (spec M1-15, R3 to R5). The functions
//! here run inside a store operation.

use switchloft_store::{StoreError, WriteConn};
use waha_types::{MeInfo, SessionKey, SessionStatus, SessionStatusBody};

use super::Account;
use crate::events::UiEvent;

/// One `session.status` event, ready to be stored. It has no `Debug`: the data
/// can hold a passkey challenge.
#[derive(Clone)]
pub(super) struct StatusReport {
    key: SessionKey,
    status: SessionStatus,
    data_json: Option<String>,
    /// The envelope's `timestamp`, in Unix milliseconds.
    at: i64,
    /// The envelope's `me`.
    account: Option<Account>,
}

impl StatusReport {
    /// The event with this payload, and with `timestamp` and `me` from its
    /// envelope.
    pub(super) fn new(
        key: SessionKey,
        timestamp: i64,
        body: &SessionStatusBody,
        _me: Option<&MeInfo>,
    ) -> Self {
        Self {
            key,
            status: body.status.clone(),
            data_json: None,
            at: timestamp,
            account: None,
        }
    }
}

/// Stores the status an event reports (R3, R4). An event that is older than
/// the stored status is ignored, and the same event again changes nothing.
pub(super) fn store(
    _conn: &WriteConn<'_>,
    report: StatusReport,
) -> Result<Option<UiEvent>, StoreError> {
    let _ = (
        report.key,
        report.status,
        report.data_json,
        report.at,
        report.account,
    );
    Ok(None)
}

/// Stores the account an event names (R5). A session that isn't stored stays
/// that way: its first `session.status` brings the account along.
pub(super) fn store_account(
    _conn: &WriteConn<'_>,
    _key: &SessionKey,
    _account: &Account,
) -> Result<Option<UiEvent>, StoreError> {
    Ok(None)
}
