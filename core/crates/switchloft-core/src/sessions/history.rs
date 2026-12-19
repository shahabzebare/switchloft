//! The status history of each session (spec M2-03, R2 to R4). The functions
//! here run inside the store operation that stores the status, after the
//! session's row: a row of the history needs its session.
//!
//! What a passkey status brings is a one-time secret (spec M1-15b, R6), so
//! the history keeps those statuses without their data.

use switchloft_store::repo::status_history::{self, Source, StatusChange};
use switchloft_store::{StoreError, WriteConn};
use waha_types::{SessionKey, SessionStatus, StatusEntry};

/// Records what a `session.status` event says (R2): each entry of
/// `statuses` that has a time, oldest first, and then the event's own
/// status at the envelope's `timestamp` with `data_json`. A change that is
/// there already adds nothing.
///
/// The event's own status comes last, so that it is the newest of the
/// changes with the same time. Its entry in `statuses` is skipped: the event
/// brings its data.
pub(super) fn record_event(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    status: &SessionStatus,
    at: i64,
    data_json: Option<&str>,
    statuses: &[StatusEntry],
) -> Result<(), StoreError> {
    for entry in statuses {
        let Some(ts_ms) = entry.timestamp else {
            continue;
        };
        if (&entry.status, ts_ms) == (status, at) {
            continue;
        }
        let change = StatusChange {
            status: entry.status.clone(),
            ts_ms,
            data_json: None,
            source: Source::Statuses,
        };
        status_history::insert(conn, session, &change)?;
    }
    let change = StatusChange {
        status: status.clone(),
        ts_ms: at,
        data_json: kept_data(status, data_json),
        source: Source::Event,
    };
    status_history::insert(conn, session, &change)
}

/// Records a change the app saw without an event (R3): the answer to a
/// lifecycle request, or a list of sessions. `now_ms` is this computer's
/// clock.
pub(super) fn record_local(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    status: &SessionStatus,
    data_json: Option<&str>,
    now_ms: i64,
) -> Result<(), StoreError> {
    let change = StatusChange {
        status: status.clone(),
        ts_ms: now_ms,
        data_json: kept_data(status, data_json),
        source: Source::Local,
    };
    status_history::insert(conn, session, &change)
}

/// What the history keeps of a status's data: all of it, but for a passkey
/// status.
fn kept_data(status: &SessionStatus, data_json: Option<&str>) -> Option<String> {
    match status {
        SessionStatus::PasskeyRequired | SessionStatus::PasskeyConfirmationRequired => None,
        _ => data_json.map(str::to_owned),
    }
}
