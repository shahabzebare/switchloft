//! Search over the messages stored on this computer, everywhere or in one
//! chat (spec M3-21).

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, SearchPageDto, SearchQueryDto};

/// One page of the stored messages that `q` finds, newest first, each with
/// a snippet of its text and the matched words highlighted. The server has
/// no search: only what this computer stores is searched, and nothing is
/// asked of a server. Status updates and channels are never searched, as
/// the inbox never lists them. The first page (no cursor) also counts the
/// hits, up to 1,000. Ask for the next page with [`SearchPageDto::next`],
/// in the same query.
///
/// # Errors
/// `InvalidInput` for a session, chat or cursor that isn't one, or a
/// cursor of another query, and `Store`. No text is an error: quotes,
/// stars, brackets and `NEAR` are searched as text.
pub async fn search(q: SearchQueryDto) -> Result<SearchPageDto, BridgeError> {
    BRIDGE.core()?.search(q).await
}
