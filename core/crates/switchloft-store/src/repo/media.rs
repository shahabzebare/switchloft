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
use waha_types::{ChatId, SessionKey};

use crate::repo::{chat_key, corrupt};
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

const USAGE: &str = "SELECT count(*), COALESCE(SUM(bytes), 0) FROM media";

/// One scan of `chats`, with a lookup of `media` by its key for each avatar.
const FORGET_CHAT_AVATARS: &str = "UPDATE chats SET avatar_media = NULL, avatar_fetched_at = NULL \
     WHERE avatar_media IS NOT NULL \
     AND NOT EXISTS (SELECT 1 FROM media WHERE media.hash = chats.avatar_media) \
     RETURNING server_id, session, chat_id";

/// One scan of `contacts`, like [`FORGET_CHAT_AVATARS`].
const FORGET_CONTACT_AVATARS: &str = "UPDATE contacts \
     SET avatar_media = NULL, avatar_fetched_at = NULL \
     WHERE avatar_media IS NOT NULL \
     AND NOT EXISTS (SELECT 1 FROM media WHERE media.hash = contacts.avatar_media)";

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

/// How many files the cache holds, and their sizes summed (spec M3-13, R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MediaUsage {
    /// How many rows there are.
    pub files: i64,
    /// Every row's size, summed, as [`total_bytes`] has it.
    pub bytes: i64,
}

/// How many files the cache holds, and their sizes summed (spec M3-13, R1),
/// from the rows: the folder isn't walked.
///
/// # Errors
///
/// Any SQLite error.
pub fn usage(conn: &ReadConn<'_>) -> Result<MediaUsage, StoreError> {
    let usage = conn.inner.prepare_cached(USAGE)?.query_row([], |row| {
        Ok(MediaUsage {
            files: row.get(0)?,
            bytes: row.get(1)?,
        })
    })?;
    Ok(usage)
}

/// Forgets every avatar whose file has no row any more (spec M3-13, R6), so
/// it loads again at once: a chat's or a contact's `avatar_media` with its
/// `avatar_fetched_at` (spec M3-17). An avatar whose row stays, as a file the OS
/// wouldn't delete, stays too. Returns the chats whose avatar it forgot, but
/// for one whose key doesn't decode: it can't be named to the UI.
///
/// # Errors
///
/// Any SQLite error.
pub fn forget_lost_avatars(conn: &WriteConn<'_>) -> Result<Vec<(SessionKey, ChatId)>, StoreError> {
    conn.inner
        .prepare_cached(FORGET_CONTACT_AVATARS)?
        .execute([])?;
    let mut stmt = conn.inner.prepare_cached(FORGET_CHAT_AVATARS)?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut chats: Vec<_> = rows
        .into_iter()
        .filter_map(|(server, session, chat)| chat_key(&server, session, &chat))
        .collect();
    // `RETURNING` gives no order.
    chats.sort_by_cached_key(|(session, chat)| {
        (session.server, session.name.clone(), chat.to_string())
    });
    Ok(chats)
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

    /// Spec M3-13, R1: the usage is how many rows there are and their
    /// sizes summed; a row without a size counts as a file of 0 bytes.
    #[test]
    fn usage_counts_the_files_and_sums_their_sizes() {
        let dir = TempDir::new("media-usage");
        let conn = support::migrated_conn(&dir);
        assert_eq!(
            usage(&ReadConn::new(&conn)).expect("reads"),
            MediaUsage { files: 0, bytes: 0 }
        );
        upsert(&WriteConn::new(&conn), &row("aa11", 100, Some(10))).expect("stores");
        upsert(&WriteConn::new(&conn), &row("bb22", 250, Some(20))).expect("stores");
        let no_size = MediaRow {
            bytes: None,
            ..row("cc33", 0, Some(30))
        };
        upsert(&WriteConn::new(&conn), &no_size).expect("stores");
        assert_eq!(
            usage(&ReadConn::new(&conn)).expect("reads"),
            MediaUsage {
                files: 3,
                bytes: 350
            }
        );
    }

    /// One contact with an avatar file, fetched at `at`.
    fn contact(conn: &rusqlite::Connection, key: &SessionKey, id: &str, avatar: &str, at: i64) {
        conn.execute(
            "INSERT INTO contacts (server_id, session, id, avatar_media, avatar_fetched_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![key.server.to_string(), key.name, id, avatar, at],
        )
        .expect("stores a contact");
    }

    /// A contact's avatar file and when it was fetched.
    fn contact_avatar(conn: &rusqlite::Connection, id: &str) -> (Option<String>, Option<i64>) {
        conn.query_row(
            "SELECT avatar_media, avatar_fetched_at FROM contacts WHERE id = ?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("reads a contact")
    }

    /// Spec M3-13, R6, R7: an avatar whose row is gone is forgotten, so it
    /// loads again: a chat's file, and a contact's file and when it was
    /// fetched. One whose row stays (a file the OS wouldn't delete) stays,
    /// and a contact fetched without a picture keeps its time. The chats
    /// whose avatar went come back.
    #[test]
    fn avatars_whose_file_is_gone_are_forgotten() {
        let dir = TempDir::new("media-avatars");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        upsert(&WriteConn::new(&conn), &row("aa11", 100, Some(10))).expect("stores");
        let gone = support::chat_id("15550001111");
        let kept = support::chat_id("15550002222");
        let plain = support::chat_id("15550003333");
        for (chat, avatar) in [(&gone, Some("ff99")), (&kept, Some("aa11")), (&plain, None)] {
            let chat = crate::repo::chats::Chat {
                avatar_media: avatar.map(str::to_owned),
                ..support::chat(&key, chat, 10)
            };
            crate::repo::chats::upsert(&WriteConn::new(&conn), &chat).expect("stores a chat");
        }
        contact(&conn, &key, "15550001111@c.us", "ff99", 40);
        contact(&conn, &key, "15550002222@c.us", "aa11", 50);
        conn.execute(
            "INSERT INTO contacts (server_id, session, id, avatar_fetched_at) \
             VALUES (?1, ?2, '15550003333@c.us', 60)",
            rusqlite::params![key.server.to_string(), key.name],
        )
        .expect("stores a contact without a picture");

        // Review L3: a chat whose id doesn't decode is forgotten too, and
        // left out of what comes back.
        conn.execute(
            "INSERT INTO chats (server_id, session, chat_id, kind, avatar_media) \
             VALUES (?1, ?2, 'not a chat', 'contact', 'ff99')",
            rusqlite::params![key.server.to_string(), key.name],
        )
        .expect("stores a chat with a bad id");

        conn.execute(
            "UPDATE chats SET avatar_fetched_at = 70 WHERE avatar_media IS NOT NULL",
            [],
        )
        .expect("the chats' avatars were fetched");

        let forgot = forget_lost_avatars(&WriteConn::new(&conn)).expect("forgets");
        assert_eq!(forgot, [(key.clone(), gone.clone())]);
        // Review H1 (M3-17): the chat's fetch time goes too, so it loads
        // again at once; the kept one keeps its time.
        let fetched = |chat: &ChatId| -> Option<i64> {
            conn.query_row(
                "SELECT avatar_fetched_at FROM chats WHERE chat_id = ?1",
                [chat.to_string()],
                |row| row.get(0),
            )
            .expect("reads")
        };
        assert_eq!(fetched(&gone), None);
        assert_eq!(fetched(&kept), Some(70));
        let bad: Option<String> = conn
            .query_row(
                "SELECT avatar_media FROM chats WHERE chat_id = 'not a chat'",
                [],
                |row| row.get(0),
            )
            .expect("reads");
        assert_eq!(bad, None);
        let avatar = |chat: &ChatId| {
            crate::repo::chats::get(&ReadConn::new(&conn), &key, chat)
                .expect("reads")
                .expect("stored")
                .chat
                .avatar_media
        };
        assert_eq!(avatar(&gone), None);
        assert_eq!(avatar(&kept).as_deref(), Some("aa11"));
        assert_eq!(avatar(&plain), None);
        assert_eq!(contact_avatar(&conn, "15550001111@c.us"), (None, None));
        assert_eq!(
            contact_avatar(&conn, "15550002222@c.us"),
            (Some("aa11".to_owned()), Some(50))
        );
        assert_eq!(contact_avatar(&conn, "15550003333@c.us"), (None, Some(60)));
        assert_eq!(
            forget_lost_avatars(&WriteConn::new(&conn)).expect("again"),
            [],
            "nothing more to forget"
        );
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
