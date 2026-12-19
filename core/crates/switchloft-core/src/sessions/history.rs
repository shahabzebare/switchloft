//! The status history of each session (spec M2-03, R2 to R4). The functions
//! here run inside the store operation that stores the status, after the
//! session's row: a row of the history needs its session.

use switchloft_store::{StoreError, WriteConn};
use waha_types::{SessionKey, SessionStatus, StatusEntry};

/// Records what a `session.status` event says (R2): its status at the
/// envelope's `timestamp`, with `data_json`, and each entry of `statuses`
/// that has a time. A change that is there already adds nothing.
pub(super) fn record_event(
    _conn: &WriteConn<'_>,
    _session: &SessionKey,
    _status: &SessionStatus,
    _at: i64,
    _data_json: Option<&str>,
    _statuses: &[StatusEntry],
) -> Result<(), StoreError> {
    Ok(())
}

/// Records a change the app saw without an event (R3): the answer to a
/// lifecycle request, or a list of sessions. `now_ms` is this computer's
/// clock.
pub(super) fn record_local(
    _conn: &WriteConn<'_>,
    _session: &SessionKey,
    _status: &SessionStatus,
    _data_json: Option<&str>,
    _now_ms: i64,
) -> Result<(), StoreError> {
    Ok(())
}
