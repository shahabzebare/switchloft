//! Settings › Storage (spec M3-13): how much disk Switchloft uses, and
//! clearing the media cache. The cache's limit is the
//! `storage.media_cache_max_bytes` setting: `set_setting` with a lower one
//! evicts down to it before it returns.

use crate::bridge::BRIDGE;
use crate::dto::{BridgeError, ClearResultDto, StorageUsageDto};

/// How much disk Switchloft uses: the media cache against its limit, and the
/// database. Read it again each time Settings › Storage opens.
///
/// # Errors
/// `Store` when the database can't be read.
pub async fn storage_usage() -> Result<StorageUsageDto, BridgeError> {
    BRIDGE.core()?.storage_usage().await
}

/// Deletes every file of the media cache. Messages, settings and the rest of
/// the database stay: a message's media downloads again when it is asked
/// for, and avatars load again. Each chat whose messages lost their files
/// comes as `MessagesChanged` with an empty list, and a chat whose avatar
/// went as `ChatChanged`. A file the OS won't delete now, as one open in a
/// viewer on Windows, stays, and is counted in `skipped_files`.
///
/// # Errors
/// `Store` when the database fails: what was cleared before stays cleared.
pub async fn clear_media_cache() -> Result<ClearResultDto, BridgeError> {
    BRIDGE.core()?.clear_media_cache().await
}
