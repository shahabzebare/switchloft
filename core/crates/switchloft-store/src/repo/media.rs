//! The `media` table (schema v1, spec M3-12): one row per file in the media
//! cache, by the SHA-256 of its bytes. Messages link to a row by
//! `messages.media_hash`, without a foreign key: rows are shared, and the
//! cache evicts them (R2), the least recently used first, by
//! `last_access_at` (indexed since schema v12).
//!
//! **Secrets.** `source_url` is where the file came from, which can be a
//! presigned URL: it stays in this table. `Debug` never prints it, and
//! nothing should log it.

use std::fmt;

use rusqlite::OptionalExtension;

use crate::repo::corrupt;
use crate::{ReadConn, StoreError, WriteConn};

/// The stored value wins where the new row doesn't know one; the waveform,
/// which the voice task writes, is never touched here.
const UPSERT: &str = "INSERT INTO media \
     (hash, mime, bytes, path, width, height, duration_ms, source_url, last_access_at) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) \
     ON CONFLICT (hash) DO UPDATE SET \
     mime = COALESCE(excluded.mime, media.mime), bytes = excluded.bytes, \
     path = excluded.path, width = COALESCE(excluded.width, media.width), \
     height = COALESCE(excluded.height, media.height), \
     duration_ms = COALESCE(excluded.duration_ms, media.duration_ms), \
     source_url = COALESCE(excluded.source_url, media.source_url), \
     last_access_at = excluded.last_access_at";

const GET: &str = "SELECT hash, mime, bytes, path, width, height, duration_ms, source_url, \
     last_access_at FROM media WHERE hash = ?1";

/// A new rowid puts the row last among the rows of its second too: the
/// least recently used come first by `(last_access_at, rowid)`. Rows are
/// named by their hash, so nothing refers to a rowid.
const TOUCH: &str = "UPDATE media SET last_access_at = ?2, \
     rowid = (SELECT max(rowid) FROM media) + 1 WHERE hash = ?1";

const TOTAL: &str = "SELECT COALESCE(SUM(bytes), 0) FROM media";

/// The least recently used rows first: through `media_by_last_access`,
/// whose entries are in rowid order within one time.
const OLDEST: &str = "SELECT hash, mime, bytes, path, width, height, duration_ms, source_url, \
     last_access_at FROM media ORDER BY last_access_at, rowid LIMIT ?1";

const DELETE: &str = "DELETE FROM media WHERE hash = ?1";

/// One cached file.
#[derive(Clone, PartialEq, Eq)]
pub struct MediaRow {
    /// The lowercase hex SHA-256 of its bytes.
    pub hash: String,
    /// Its MIME type.
    pub mime: Option<String>,
    /// Its size in bytes.
    pub bytes: Option<i64>,
    /// Where it is: an absolute path.
    pub path: Option<String>,
    /// Its width in pixels, for an image.
    pub width: Option<u32>,
    /// Its height in pixels, for an image.
    pub height: Option<u32>,
    /// How long it plays, in milliseconds.
    pub duration_ms: Option<i64>,
    /// Where it was downloaded from. Never log it.
    pub source_url: Option<String>,
    /// When it was last stored or read, in Unix seconds.
    pub last_access_at: Option<i64>,
}

impl fmt::Debug for MediaRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            hash,
            mime,
            bytes,
            path,
            width,
            height,
            duration_ms,
            source_url,
            last_access_at,
        } = self;
        f.debug_struct("MediaRow")
            .field("hash", hash)
            .field("mime", mime)
            .field("bytes", bytes)
            .field("path", path)
            .field("width", width)
            .field("height", height)
            .field("duration_ms", duration_ms)
            .field("has_source_url", &source_url.is_some())
            .field("last_access_at", last_access_at)
            .finish()
    }
}

/// Stores `row`, or replaces the row with its hash. What `row` doesn't know
/// (a `None` MIME type, size in pixels, duration or source) keeps the stored
/// value.
///
/// # Errors
///
/// Any SQLite error.
pub fn upsert(conn: &WriteConn<'_>, row: &MediaRow) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(UPSERT)?
        .execute(rusqlite::params![
            row.hash,
            row.mime,
            row.bytes,
            row.path,
            row.width,
            row.height,
            row.duration_ms,
            row.source_url,
            row.last_access_at,
        ])?;
    Ok(())
}

/// The row with this hash, if any.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored size in pixels doesn't fit, or any
/// SQLite error.
pub fn get(conn: &ReadConn<'_>, hash: &str) -> Result<Option<MediaRow>, StoreError> {
    conn.inner
        .prepare_cached(GET)?
        .query_row([hash], RawRow::from_row)
        .optional()?
        .map(RawRow::decode)
        .transpose()
}

/// Sets when the file was last used, and makes it the most recently used
/// row, also among those of the same second. Returns whether there is such
/// a row.
///
/// # Errors
///
/// Any SQLite error.
pub fn touch(conn: &WriteConn<'_>, hash: &str, at: i64) -> Result<bool, StoreError> {
    let changed = conn
        .inner
        .prepare_cached(TOUCH)?
        .execute(rusqlite::params![hash, at])?;
    Ok(changed > 0)
}

/// The size of every cached file, summed.
///
/// # Errors
///
/// Any SQLite error.
pub fn total_bytes(conn: &ReadConn<'_>) -> Result<i64, StoreError> {
    let total = conn
        .inner
        .prepare_cached(TOTAL)?
        .query_row([], |row| row.get(0))?;
    Ok(total)
}

/// Up to `limit` rows, least recently used first: by `last_access_at`, a
/// row without one first, then in the order they were added or last
/// touched.
///
/// # Errors
///
/// [`StoreError::Corrupt`] like [`get`], or any SQLite error.
pub fn oldest(conn: &ReadConn<'_>, limit: usize) -> Result<Vec<MediaRow>, StoreError> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let mut stmt = conn.inner.prepare_cached(OLDEST)?;
    let rows = stmt
        .query_map([limit], RawRow::from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter().map(RawRow::decode).collect()
}

/// Deletes the row with this hash. Returns whether there was one. Messages
/// keep their `media_hash`: a hash without a row is a file that isn't here.
///
/// # Errors
///
/// Any SQLite error.
pub fn delete(conn: &WriteConn<'_>, hash: &str) -> Result<bool, StoreError> {
    let deleted = conn.inner.prepare_cached(DELETE)?.execute([hash])?;
    Ok(deleted > 0)
}

/// A row as SQLite has it: the sizes in pixels are checked as it decodes.
struct RawRow {
    hash: String,
    mime: Option<String>,
    bytes: Option<i64>,
    path: Option<String>,
    width: Option<i64>,
    height: Option<i64>,
    duration_ms: Option<i64>,
    source_url: Option<String>,
    last_access_at: Option<i64>,
}

impl RawRow {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            hash: row.get(0)?,
            mime: row.get(1)?,
            bytes: row.get(2)?,
            path: row.get(3)?,
            width: row.get(4)?,
            height: row.get(5)?,
            duration_ms: row.get(6)?,
            source_url: row.get(7)?,
            last_access_at: row.get(8)?,
        })
    }

    fn decode(self) -> Result<MediaRow, StoreError> {
        let pixels = |value: Option<i64>, column| {
            value
                .map(|value| u32::try_from(value).map_err(|_| corrupt("media", column)))
                .transpose()
        };
        Ok(MediaRow {
            width: pixels(self.width, "width")?,
            height: pixels(self.height, "height")?,
            hash: self.hash,
            mime: self.mime,
            bytes: self.bytes,
            path: self.path,
            duration_ms: self.duration_ms,
            source_url: self.source_url,
            last_access_at: self.last_access_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{self as support, TempDir};

    /// A row of `bytes` bytes last read at `at`.
    fn row(hash: &str, bytes: i64, at: Option<i64>) -> MediaRow {
        MediaRow {
            hash: hash.to_owned(),
            mime: Some("image/jpeg".to_owned()),
            bytes: Some(bytes),
            path: Some(format!("/cache/media/{}/{hash}", &hash[..2])),
            width: Some(64),
            height: Some(48),
            duration_ms: None,
            source_url: Some("https://s3.example.com/a?X-Amz-Signature=abc".to_owned()),
            last_access_at: at,
        }
    }

    /// Spec M3-12, R1: a row is stored and read by its hash, and a new copy
    /// replaces it but for what the copy doesn't know.
    #[test]
    fn a_row_is_stored_read_and_replaced_by_its_hash() {
        let dir = TempDir::new("media-upsert");
        let conn = support::migrated_conn(&dir);
        let first = row("aa11", 100, Some(10));
        upsert(&WriteConn::new(&conn), &first).expect("stores");
        assert_eq!(
            get(&ReadConn::new(&conn), "aa11").expect("reads"),
            Some(first.clone())
        );
        assert_eq!(get(&ReadConn::new(&conn), "bb22").expect("reads"), None);

        let again = MediaRow {
            mime: None,
            width: None,
            height: None,
            source_url: None,
            path: Some("/elsewhere/aa11".to_owned()),
            last_access_at: Some(20),
            ..first.clone()
        };
        upsert(&WriteConn::new(&conn), &again).expect("replaces");
        assert_eq!(
            get(&ReadConn::new(&conn), "aa11").expect("reads"),
            Some(MediaRow {
                path: Some("/elsewhere/aa11".to_owned()),
                last_access_at: Some(20),
                ..first
            })
        );
        let count: i64 = conn
            .query_row("SELECT count(*) FROM media", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(count, 1);
    }

    /// Spec M3-12, R8: a read moves `last_access_at`.
    #[test]
    fn touch_moves_when_the_file_was_last_read() {
        let dir = TempDir::new("media-touch");
        let conn = support::migrated_conn(&dir);
        upsert(&WriteConn::new(&conn), &row("aa11", 100, Some(10))).expect("stores");
        assert!(touch(&WriteConn::new(&conn), "aa11", 99).expect("touches"));
        assert!(!touch(&WriteConn::new(&conn), "bb22", 99).expect("no such row"));
        let stored = get(&ReadConn::new(&conn), "aa11").expect("reads");
        assert_eq!(stored.and_then(|row| row.last_access_at), Some(99));
    }

    /// Spec M3-12, R2 (review M2): a touch makes a row the most recently
    /// used, also among rows of the same second: least recently used first
    /// is the order they were last used in.
    #[test]
    fn a_touch_makes_a_row_the_most_recently_used_within_its_second() {
        let dir = TempDir::new("media-touch-order");
        let conn = support::migrated_conn(&dir);
        for hash in ["aa11", "bb22", "cc33"] {
            upsert(&WriteConn::new(&conn), &row(hash, 100, Some(10))).expect("stores");
        }
        assert!(touch(&WriteConn::new(&conn), "aa11", 10).expect("touches"));
        let order = |conn: &rusqlite::Connection| -> Vec<String> {
            oldest(&ReadConn::new(conn), 10)
                .expect("reads")
                .into_iter()
                .map(|row| row.hash)
                .collect()
        };
        assert_eq!(order(&conn), ["bb22", "cc33", "aa11"]);
        assert!(touch(&WriteConn::new(&conn), "cc33", 10).expect("touches"));
        assert!(touch(&WriteConn::new(&conn), "cc33", 10).expect("again"));
        assert_eq!(order(&conn), ["bb22", "aa11", "cc33"]);
        let stored = get(&ReadConn::new(&conn), "cc33").expect("reads");
        assert_eq!(
            stored,
            Some(row("cc33", 100, Some(10))),
            "nothing else changed"
        );
    }

    /// Spec M3-12, R2: the cache's size is every row's, summed, and the
    /// least recently used come first, a row without a time first of all,
    /// then by the order they were added.
    #[test]
    fn the_total_and_the_least_recently_used_first() {
        let dir = TempDir::new("media-oldest");
        let conn = support::migrated_conn(&dir);
        assert_eq!(total_bytes(&ReadConn::new(&conn)).expect("sums"), 0);
        let rows = [
            row("cc33", 300, Some(30)),
            row("aa11", 100, Some(10)),
            row("bb22", 200, Some(10)),
            row("dd44", 400, None),
        ];
        for row in &rows {
            upsert(&WriteConn::new(&conn), row).expect("stores");
        }
        assert_eq!(total_bytes(&ReadConn::new(&conn)).expect("sums"), 1000);
        let order: Vec<String> = oldest(&ReadConn::new(&conn), 10)
            .expect("reads")
            .into_iter()
            .map(|row| row.hash)
            .collect();
        assert_eq!(order, ["dd44", "aa11", "bb22", "cc33"]);
        let two: Vec<String> = oldest(&ReadConn::new(&conn), 2)
            .expect("reads")
            .into_iter()
            .map(|row| row.hash)
            .collect();
        assert_eq!(two, ["dd44", "aa11"]);
        let plan = support::query_plan(&conn, OLDEST);
        assert!(plan.contains("media_by_last_access"), "{plan}");
    }

    /// Spec M3-12, R2: an evicted row goes, and its messages keep their
    /// hash.
    #[test]
    fn delete_takes_the_row_and_leaves_the_messages_hash() {
        let dir = TempDir::new("media-delete");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let chat = support::chat_id("15550001111");
        let message = crate::repo::messages::Message {
            media_hash: Some("aa11".to_owned()),
            has_media: true,
            ..support::message(&key, &chat, "AAAA", 10)
        };
        crate::repo::messages::upsert(&WriteConn::new(&conn), &message).expect("stores");
        upsert(&WriteConn::new(&conn), &row("aa11", 100, Some(10))).expect("stores");
        assert!(delete(&WriteConn::new(&conn), "aa11").expect("deletes"));
        assert!(!delete(&WriteConn::new(&conn), "aa11").expect("gone"));
        assert_eq!(get(&ReadConn::new(&conn), "aa11").expect("reads"), None);
        let stored = crate::repo::messages::get(&ReadConn::new(&conn), &key, &message.id)
            .expect("reads")
            .expect("stored");
        assert_eq!(stored.message.media_hash.as_deref(), Some("aa11"));
    }

    /// R11: `Debug` never prints the source URL.
    #[test]
    fn debug_never_prints_the_source_url() {
        let text = format!("{:?}", row("aa11", 100, Some(10)));
        assert!(
            !text.contains("X-Amz") && !text.contains("s3.example.com"),
            "{text}"
        );
        assert!(text.contains("has_source_url: true"), "{text}");
    }
}
