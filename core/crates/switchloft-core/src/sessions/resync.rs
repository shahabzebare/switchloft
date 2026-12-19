//! Making the `sessions` table match what the server lists (spec M1-15, R1).

use std::collections::HashSet;

use serde_json::Value;
use sha2::{Digest, Sha256};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::{StoreError, WriteConn};
use waha_api::{SessionConfig, SessionInfo};
use waha_types::{ServerId, SessionKey, SessionStatus, StatusData};

use super::{Account, data_json, history, new_row, put};
use crate::events::UiEvent;

/// Makes the stored sessions match `listed`, and returns what changed.
///
/// With `is_whole_list`, a stored session that isn't listed is gone and is
/// deleted. Otherwise the others stay: the key reaches only one.
///
/// Call it only with a list the server really sent. A request that failed
/// says nothing about which sessions there are.
///
/// A status that is new or other than the stored one is recorded in the
/// session's history at `now_ms`, this computer's clock (spec M2-03, R3).
pub(crate) fn reconcile(
    conn: &WriteConn<'_>,
    server: ServerId,
    listed: Vec<SessionInfo>,
    is_whole_list: bool,
    now_ms: i64,
) -> Result<Vec<UiEvent>, StoreError> {
    let mut events = Vec::new();
    if is_whole_list {
        let names: HashSet<&str> = listed.iter().map(|info| info.name.as_str()).collect();
        for Session { key, .. } in sessions::list_by_server(conn, server)? {
            if !names.contains(key.name.as_str()) {
                // Its status history goes with the row.
                sessions::delete(conn, &key)?;
                events.push(UiEvent::SessionRemoved { session: key });
            }
        }
    }
    for info in listed {
        let key = SessionKey {
            server,
            name: info.name.clone(),
        };
        let stored = sessions::get(conn, &key)?;
        let row = match &stored {
            Some(stored) => stored.clone(),
            None => new_row(conn, key.clone(), info.status.clone())?,
        };
        let mut row = listed_row(row, &info);
        if let Some(account) = info.me.as_ref().and_then(Account::of) {
            // The data is the list's, which names this account.
            account.log_in(conn, &mut row)?;
        }
        events.extend(put(conn, stored.as_ref(), &row)?);
        if stored.is_none_or(|stored| stored.status != row.status) {
            let data = row.status_data_json.as_deref();
            history::record_local(conn, &key, &row.status, data, now_ms)?;
        }
    }
    Ok(events)
}

/// `row` with what the server says about the session now, but for the account.
fn listed_row(mut row: Session, info: &SessionInfo) -> Session {
    let data = if info.status == SessionStatus::Working {
        // The list has no `data`, but `me` has what comes with WORKING.
        data_json(&info.status, StatusData::None, info.me.as_ref())
    } else if info.status == row.status {
        // What an event said about this status: why it failed, for example.
        row.status_data_json.clone()
    } else {
        None
    };
    if (&info.status, &data) != (&row.status, &row.status_data_json) {
        // An event that brought this was missed, and with it the time.
        row.status_at = None;
    }
    row.status = info.status.clone();
    row.status_data_json = data;
    set_config(&mut row, info.config.as_ref());
    row.assigned_worker.clone_from(&info.assigned_worker);
    // `last_activity_at` stays: it holds seconds, and WAHA doesn't document
    // the unit of `timestamps.activity` (research sessions §10, item 10).
    row
}

/// Writes the session's config into `row`: its metadata, the config itself
/// and its hash. `None` when the server sent none.
pub(super) fn set_config(row: &mut Session, config: Option<&SessionConfig>) {
    row.metadata_json = config
        .and_then(|config| config.metadata.get())
        .and_then(|metadata| serde_json::to_string(metadata).ok());
    row.config_json = config.and_then(sorted_json);
    row.config_hash = row.config_json.as_deref().map(sha_256);
}

/// The config as JSON text with the keys of every object sorted, so that the
/// same config always gives the same text. `sessions.config_hash` is the
/// SHA-256 of this text.
fn sorted_json(config: &SessionConfig) -> Option<String> {
    let mut config: Value = serde_json::to_value(config).ok()?;
    // Does nothing as long as serde_json's maps are sorted anyway. Any crate
    // in the build can turn its `preserve_order` feature on.
    config.sort_all_objects();
    Some(config.to_string())
}

/// The SHA-256 of `text`, as 64 lowercase hex digits.
fn sha_256(text: &str) -> String {
    Sha256::digest(text)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
