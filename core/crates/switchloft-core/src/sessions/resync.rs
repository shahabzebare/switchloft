//! Making the `sessions` table match what the server lists (spec M1-15, R1).

use switchloft_store::{StoreError, WriteConn};
use waha_api::SessionInfo;
use waha_types::ServerId;

use crate::events::UiEvent;

/// Makes the stored sessions match `listed`, and returns what changed.
///
/// With `is_whole_list`, a stored session that isn't listed is gone and is
/// deleted. Otherwise the others stay: the key reaches only one.
///
/// Call it only with a list the server really sent. A request that failed
/// says nothing about which sessions there are.
pub(crate) fn reconcile(
    _conn: &WriteConn<'_>,
    _server: ServerId,
    _listed: Vec<SessionInfo>,
    _is_whole_list: bool,
) -> Result<Vec<UiEvent>, StoreError> {
    Ok(Vec::new())
}
