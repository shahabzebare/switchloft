//! A group's details drawer (spec M3-22): its details and its members, as
//! they are stored on this computer. The core refreshes them in the
//! background, at most once an hour, and events keep them current.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ChatRef, Cursor, GroupInfoDto, ParticipantPageDto};

/// A group's details, at once, from this computer (R2). When they were
/// never fetched, or more than an hour ago, the server is asked in the
/// background; when that ends, well or not, the group's chat comes as
/// `ChatChanged`: read them again then. After a refresh that failed, the
/// server isn't asked again for a minute, or for an hour when it doesn't
/// support it. The same `ChatChanged` comes when an event changes the
/// group.
///
/// # Errors
/// `InvalidInput` for a chat that isn't a group, and `Store` when the
/// database can't be read.
pub async fn group_info(chat: ChatRef) -> Result<GroupInfoDto, BridgeError> {
    BRIDGE.core()?.group_info(chat).await
}

/// One page of a group's members, from this computer (R6): those `query`
/// matches, by name or pushname in any case, or, for a query that looks
/// like a number, by the digits of their number; every one for an empty
/// query. Admins come first, then by name. The first
/// page has no cursor; the next one passes `next` back with the same query.
/// `limit` is 1 to 500. Read them again when the group's chat comes as
/// `ChatChanged`, or `ContactAvatars` names one of them.
///
/// # Errors
/// `InvalidInput` for a chat that isn't a group, or a cursor of another
/// chat or list, and `Store` when the database can't be read.
pub async fn group_participants(
    chat: ChatRef,
    query: String,
    cursor: Option<Cursor>,
    limit: u32,
) -> Result<ParticipantPageDto, BridgeError> {
    BRIDGE
        .core()?
        .group_participants(chat, query, cursor, limit)
        .await
}
