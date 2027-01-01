//! Avatars of chats and contacts (spec M3-17): which file of the media
//! cache each one is (`avatar_media`, a `media.hash`, without a foreign
//! key: the cache evicts files), and when it was last fetched
//! (`avatar_fetched_at`, Unix seconds). A fetch that found no picture stores
//! no file with its time, so the next one waits as long as after a picture.
//!
//! A chat's `avatar_media` is also a column of [`Chat`], which sync writes
//! back as it read it. `avatar_fetched_at` isn't: only this module writes it.
//!
//! [`Chat`]: crate::repo::chats::Chat

use rusqlite::OptionalExtension;
use waha_types::{ChatId, SessionKey};

use crate::repo::chats::{self, StoredChat};
use crate::{ReadConn, StoreError, WriteConn};

const CHAT: &str = "SELECT avatar_media, avatar_fetched_at FROM chats \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3";

const SET_CHAT: &str = "UPDATE chats SET avatar_media = ?4, avatar_fetched_at = ?5 \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3";

const CONTACT: &str = "SELECT avatar_media, avatar_fetched_at FROM contacts \
     WHERE server_id = ?1 AND session = ?2 AND id = ?3";

const SET_CONTACT: &str = "INSERT INTO contacts (server_id, session, id, avatar_media, avatar_fetched_at) \
     VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (server_id, session, id) DO UPDATE SET \
     avatar_media = excluded.avatar_media, avatar_fetched_at = excluded.avatar_fetched_at";

/// What the last fetch of an avatar found.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Avatar {
    /// The picture's `media.hash`. `None` before the first fetch, or when
    /// it found no picture.
    pub media: Option<String>,
    /// When it was last fetched, in Unix seconds. `None` before the first
    /// fetch.
    pub fetched_at: Option<i64>,
}

/// The chat's avatar, or `None` when the chat isn't stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn chat(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
) -> Result<Option<Avatar>, StoreError> {
    conn.inner
        .prepare_cached(CHAT)?
        .query_row(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                chat_id.to_string()
            ],
            avatar_of,
        )
        .optional()
        .map_err(StoreError::from)
}

/// Stores what a fetch of the chat's avatar found at `at`: its file, or
/// `None` for no picture. Returns the chat as it is stored now, or `None`
/// when it isn't stored: nothing is written then.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when the chat's row doesn't decode, or any SQLite
/// error.
pub fn set_chat(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    chat_id: &ChatId,
    media: Option<&str>,
    at: i64,
) -> Result<Option<StoredChat>, StoreError> {
    let changed = conn
        .inner
        .prepare_cached(SET_CHAT)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            chat_id.to_string(),
            media,
            at
        ])?;
    if changed == 0 {
        return Ok(None);
    }
    chats::get(conn, session, chat_id)
}

/// The contact's avatar, or `None` when the contact isn't stored.
///
/// # Errors
///
/// Any SQLite error.
pub fn contact(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Option<Avatar>, StoreError> {
    conn.inner
        .prepare_cached(CONTACT)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, id.to_string()],
            avatar_of,
        )
        .optional()
        .map_err(StoreError::from)
}

/// Stores what a fetch of the contact's avatar found at `at`, like
/// [`set_chat`]. A contact that isn't stored is added, with nothing else
/// known about it.
///
/// # Errors
///
/// Any SQLite error.
pub fn set_contact(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    id: &ChatId,
    media: Option<&str>,
    at: i64,
) -> Result<(), StoreError> {
    conn.inner
        .prepare_cached(SET_CONTACT)?
        .execute(rusqlite::params![
            session.server.to_string(),
            session.name,
            id.to_string(),
            media,
            at
        ])?;
    Ok(())
}

/// An avatar's two columns.
fn avatar_of(row: &rusqlite::Row<'_>) -> rusqlite::Result<Avatar> {
    Ok(Avatar {
        media: row.get(0)?,
        fetched_at: row.get(1)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{self as support, TempDir};

    /// Spec M3-17, R3, R5: a chat that isn't stored has no avatar, and a
    /// fetch for it stores nothing. A stored chat starts with none; a fetch
    /// stores its file and time, and one that found no picture stores the
    /// time alone.
    #[test]
    fn a_chats_avatar_is_its_file_and_when_it_was_fetched() {
        let dir = TempDir::new("avatars-chat");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let read =
            |conn: &rusqlite::Connection| chat(&ReadConn::new(conn), &key, &id).expect("reads");
        assert_eq!(read(&conn), None);
        assert_eq!(
            set_chat(&WriteConn::new(&conn), &key, &id, Some("aa11"), 100).expect("writes"),
            None
        );
        let count: i64 = conn
            .query_row("SELECT count(*) FROM chats", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(count, 0, "nothing was added");

        chats::upsert(&WriteConn::new(&conn), &support::chat(&key, &id, 10)).expect("stores");
        assert_eq!(read(&conn), Some(Avatar::default()));
        let stored = set_chat(&WriteConn::new(&conn), &key, &id, Some("aa11"), 100)
            .expect("writes")
            .expect("the chat is stored");
        assert_eq!(stored.chat.avatar_media.as_deref(), Some("aa11"));
        assert_eq!(
            read(&conn),
            Some(Avatar {
                media: Some("aa11".to_owned()),
                fetched_at: Some(100)
            })
        );
        let none = set_chat(&WriteConn::new(&conn), &key, &id, None, 200)
            .expect("writes")
            .expect("the chat is stored");
        assert_eq!(none.chat.avatar_media, None);
        assert_eq!(
            read(&conn),
            Some(Avatar {
                media: None,
                fetched_at: Some(200)
            })
        );
    }

    /// Spec M3-17, R3: sync writes a chat back as it read it, and keeps
    /// when its avatar was fetched.
    #[test]
    fn syncing_a_chat_keeps_its_avatar() {
        let dir = TempDir::new("avatars-sync");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        chats::upsert(&WriteConn::new(&conn), &support::chat(&key, &id, 10)).expect("stores");
        let stored = set_chat(&WriteConn::new(&conn), &key, &id, Some("aa11"), 100)
            .expect("writes")
            .expect("the chat is stored");
        let renamed = chats::Chat {
            name: Some("Renamed".to_owned()),
            last_ts: 20,
            ..stored.chat
        };
        chats::upsert(&WriteConn::new(&conn), &renamed).expect("syncs");
        assert_eq!(
            chat(&ReadConn::new(&conn), &key, &id).expect("reads"),
            Some(Avatar {
                media: Some("aa11".to_owned()),
                fetched_at: Some(100)
            })
        );
    }

    /// Spec M3-17, R3, R5: a contact that isn't stored has no avatar, and a
    /// fetch adds it; the next fetch replaces what it found.
    #[test]
    fn a_contacts_avatar_is_stored_and_replaced() {
        let dir = TempDir::new("avatars-contact");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        let read =
            |conn: &rusqlite::Connection| contact(&ReadConn::new(conn), &key, &id).expect("reads");
        assert_eq!(read(&conn), None);
        set_contact(&WriteConn::new(&conn), &key, &id, Some("aa11"), 100).expect("adds");
        assert_eq!(
            read(&conn),
            Some(Avatar {
                media: Some("aa11".to_owned()),
                fetched_at: Some(100)
            })
        );
        set_contact(&WriteConn::new(&conn), &key, &id, None, 200).expect("replaces");
        assert_eq!(
            read(&conn),
            Some(Avatar {
                media: None,
                fetched_at: Some(200)
            })
        );
        let count: i64 = conn
            .query_row("SELECT count(*) FROM contacts", [], |row| row.get(0))
            .expect("counts");
        assert_eq!(count, 1);
    }
}
