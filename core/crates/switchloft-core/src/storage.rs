//! Settings › Storage (spec M3-13; Plan §4.6, §5.3): how much disk
//! Switchloft uses, and clearing the media cache.
//!
//! [`App::storage_usage`] counts the media cache from its rows in `media`,
//! never by walking its folder, and the database from the sizes of
//! `store.db` and its WAL. Lowering the cache's limit ([`CACHE_MAX_BYTES`])
//! through [`App::set_setting`] evicts down to it at once, the least
//! recently used files first (R4). [`App::clear_media_cache`] deletes every
//! cached file and its row (R6): see [`Cleared`].
//!
//! [`App::storage_usage`]: crate::app::App::storage_usage
//! [`App::set_setting`]: crate::app::App::set_setting
//! [`App::clear_media_cache`]: crate::app::App::clear_media_cache
//! [`CACHE_MAX_BYTES`]: crate::media::CACHE_MAX_BYTES

use std::path::Path;

use switchloft_store::STORE_FILE_NAME;

/// How much disk Switchloft uses (spec M3-13, R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageUsage {
    /// The media cache's files, summed as eviction counts them: the
    /// originals, whose thumbnails and previews go with them.
    pub media_bytes: u64,
    /// How many files the media cache holds.
    pub media_files: u64,
    /// `store.db` and its WAL.
    pub db_bytes: u64,
    /// The media cache's limit: [`CACHE_MAX_BYTES`], or its default.
    ///
    /// [`CACHE_MAX_BYTES`]: crate::media::CACHE_MAX_BYTES
    pub cap_bytes: u64,
}

/// What clearing the media cache did (spec M3-13, R6, R7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Cleared {
    /// The deleted files' sizes, summed like [`StorageUsage::media_bytes`].
    pub freed_bytes: u64,
    /// The files the OS wouldn't delete now, as Windows doesn't while a
    /// viewer has one open. They stay, with their rows, and count as cached.
    pub skipped_files: u64,
}

/// The size of `store.db` in `data_dir` and of its WAL: a file that isn't
/// there counts as 0 bytes.
pub(crate) async fn db_bytes(data_dir: &Path) -> u64 {
    let files = [
        data_dir.join(STORE_FILE_NAME),
        data_dir.join(format!("{STORE_FILE_NAME}-wal")),
    ];
    let mut bytes = 0;
    for file in files {
        if let Ok(metadata) = tokio::fs::metadata(&file).await {
            bytes += metadata.len();
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh folder under the system temp folder, removed on drop.
    struct TempDir(std::path::PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "switchloft-core-storage-{name}-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("creates the temp folder");
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// R1: the database's size is `store.db`'s and its WAL's; a file that
    /// isn't there counts as 0, and no other file counts.
    #[tokio::test]
    async fn the_database_is_store_db_and_its_wal() {
        let dir = TempDir::new("db-bytes");
        assert_eq!(db_bytes(&dir.0).await, 0, "nothing there yet");
        std::fs::write(dir.0.join("store.db"), [0; 100]).expect("writes");
        assert_eq!(db_bytes(&dir.0).await, 100);
        std::fs::write(dir.0.join("store.db-wal"), [0; 20]).expect("writes");
        std::fs::write(dir.0.join("store.db-shm"), [0; 7]).expect("writes");
        std::fs::write(dir.0.join("other.db"), [0; 3]).expect("writes");
        assert_eq!(db_bytes(&dir.0).await, 120);
    }
}
