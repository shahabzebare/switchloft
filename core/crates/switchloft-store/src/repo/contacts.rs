//! What is stored about people (Plan §4.5 `contacts`): their saved name,
//! their own name (`pushname`) and their avatar. A group's members read it
//! (spec M3-22, R6). A contact row exists for someone whose avatar was
//! fetched without a chat row ([`avatars`](crate::repo::avatars)); nothing
//! fills the names yet.
//!
//! **Privacy:** names and phone numbers. Never log them at `info` or above.

use rusqlite::OptionalExtension;
use waha_types::{ChatId, SessionKey};

use crate::{ReadConn, StoreError};

const GET: &str = "SELECT name, pushname, avatar_media FROM contacts \
     WHERE server_id = ?1 AND session = ?2 AND id = ?3";

/// What is stored about one person.
///
/// **Privacy:** names. Never log it at `info` or above.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Contact {
    /// The name the account saved them under.
    pub name: Option<String>,
    /// The name they gave themselves.
    pub pushname: Option<String>,
    /// Their avatar's `media.hash`.
    pub avatar_media: Option<String>,
}

/// The person `id`, or `None` when nothing is stored about them.
///
/// # Errors
///
/// Any SQLite error.
pub fn get(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    id: &ChatId,
) -> Result<Option<Contact>, StoreError> {
    conn.inner
        .prepare_cached(GET)?
        .query_row(
            rusqlite::params![session.server.to_string(), session.name, id.to_string()],
            |row| {
                Ok(Contact {
                    name: row.get(0)?,
                    pushname: row.get(1)?,
                    avatar_media: row.get(2)?,
                })
            },
        )
        .optional()
        .map_err(StoreError::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WriteConn;
    use crate::repo::avatars;
    use crate::test_support::{self as support, TempDir};

    /// Spec M3-22, R6: nobody is stored at first; a person's names and
    /// avatar read back as stored.
    #[test]
    fn a_contact_reads_back_with_its_names_and_avatar() {
        let dir = TempDir::new("contacts-get");
        let conn = support::migrated_conn(&dir);
        let key = support::seed_session(&conn);
        let id = support::chat_id("15550001111");
        assert_eq!(get(&ReadConn::new(&conn), &key, &id).expect("reads"), None);
        avatars::set_contact(&WriteConn::new(&conn), &key, &id, Some("aa11"), 100).expect("adds");
        conn.execute("UPDATE contacts SET name = 'Sara', pushname = 'S'", [])
            .expect("names");
        assert_eq!(
            get(&ReadConn::new(&conn), &key, &id).expect("reads"),
            Some(Contact {
                name: Some("Sara".to_owned()),
                pushname: Some("S".to_owned()),
                avatar_media: Some("aa11".to_owned()),
            })
        );
    }
}
