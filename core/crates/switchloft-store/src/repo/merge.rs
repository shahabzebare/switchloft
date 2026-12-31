//! Merging two chats of one person (spec M3-03, R4): WAHA reported the
//! person under their `@lid` and under their phone id, and now a pair links
//! the two.

use std::cmp::Ordering;

use rusqlite::{OptionalExtension, Params};
use waha_types::{Ack, ChatId, SessionKey};

use crate::repo::chats::{self, Chat, StoredChat};
use crate::repo::messages::{self, Message, MessagePk};
use crate::repo::{Direction, ack_from_column, corrupt, merge_ack};
use crate::{StoreError, WriteConn, search};

/// The messages of `?3` that `?4` has too, under the same bare id, each with
/// the one that stays. The `+` keeps SQLite off the chat index for `kept`:
/// it would read the whole surviving thread for every message.
const DUPLICATES: &str = "SELECT dropped.pk, min(kept.pk) FROM messages AS dropped \
     JOIN messages AS kept ON kept.server_id = dropped.server_id \
     AND kept.session = dropped.session AND kept.short_id = dropped.short_id \
     AND +kept.chat_id = ?4 \
     WHERE dropped.server_id = ?1 AND dropped.session = ?2 AND dropped.chat_id = ?3 \
     GROUP BY dropped.pk";

const MOVE_MESSAGES: &str = "UPDATE messages SET chat_id = ?4 \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3";

const MOVE_OUTBOX: &str = "UPDATE outbox SET chat_id = ?4 \
     WHERE server_id = ?1 AND session = ?2 AND chat_id = ?3";

/// Copies the label links of chat row `?1` to `?2`.
const COPY_LABELS: &str = "INSERT OR IGNORE INTO chat_labels (chat_pk, label_pk) \
     SELECT ?2, label_pk FROM chat_labels WHERE chat_pk = ?1";

/// One sender has one reaction per message: the newer one wins, and the one
/// already there when the times don't tell.
macro_rules! newer_reaction_wins {
    () => {
        " ON CONFLICT (message_pk, sender_id) DO UPDATE SET emoji = excluded.emoji, \
         ts = excluded.ts WHERE excluded.ts > reactions.ts \
         OR (reactions.ts IS NULL AND excluded.ts IS NOT NULL)"
    };
}

/// Copies the reactions of message `?1` to `?2`.
const COPY_REACTIONS: &str = concat!(
    "INSERT INTO reactions (message_pk, sender_id, emoji, ts) \
     SELECT ?2, sender_id, emoji, ts FROM reactions WHERE message_pk = ?1",
    newer_reaction_wins!()
);

/// Files what `?3` reacted in chat `?4` under `?4` as well, the same person.
/// [`DELETE_REACTIONS`] then removes the rows of `?3`.
const REFILE_REACTIONS: &str = concat!(
    "INSERT INTO reactions (message_pk, sender_id, emoji, ts) \
     SELECT other.message_pk, ?4, other.emoji, other.ts FROM messages \
     JOIN reactions AS other ON other.message_pk = messages.pk AND other.sender_id = ?3 \
     WHERE messages.server_id = ?1 AND messages.session = ?2 AND messages.chat_id = ?4",
    newer_reaction_wins!()
);

const DELETE_REACTIONS: &str = "DELETE FROM reactions WHERE sender_id = ?3 AND message_pk IN \
     (SELECT pk FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?4)";

const RECEIPTS: &str =
    "SELECT message_pk, participant, ack, ts FROM receipts WHERE message_pk = ?1";

/// The receipts `?3` left in chat `?4`.
const RECEIPTS_IN_CHAT: &str = "SELECT other.message_pk, other.participant, other.ack, other.ts \
     FROM messages \
     JOIN receipts AS other ON other.message_pk = messages.pk AND other.participant = ?3 \
     WHERE messages.server_id = ?1 AND messages.session = ?2 AND messages.chat_id = ?4";

const DELETE_RECEIPTS: &str = "DELETE FROM receipts WHERE participant = ?3 AND message_pk IN \
     (SELECT pk FROM messages WHERE server_id = ?1 AND session = ?2 AND chat_id = ?4)";

const RECEIPT_ACK: &str = "SELECT ack FROM receipts WHERE message_pk = ?1 AND participant = ?2";

const SET_RECEIPT: &str = "INSERT INTO receipts (message_pk, participant, ack, ts) \
     VALUES (?1, ?2, ?3, ?4) \
     ON CONFLICT (message_pk, participant) DO UPDATE SET ack = excluded.ack, ts = excluded.ts";

/// What [`merge_into`] changed (spec M3-03b).
///
/// **Privacy:** it holds phone numbers, names and drafts. Never log its
/// `Debug` output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Merged {
    /// The row of `from` is gone. Everything is in the chat that is left:
    /// the row of `into`, or the row of `from`, which became it.
    RowRemoved {
        /// The chat that is left, as it is stored.
        survivor: StoredChat,
    },
    /// `from` had no row, but the thread of `into` changed: messages moved
    /// into it, a second copy was folded into a message it has, or the
    /// person's reactions or receipts in it were filed under `into`.
    ThreadChanged {
        /// The row of `into` as it is stored, when it has one.
        survivor: Option<StoredChat>,
    },
}

/// Moves everything filed under `from` to `into`, the canonical chat of the
/// same person, and deletes the row of `from`. Returns what changed, or
/// `None` when nothing the UI shows did: `from` had no row, and nothing of
/// the thread of `into` changed. Queued sends of `from` can move even then:
/// no view reads the outbox.
///
/// Call it in the write operation that stores the pair
/// ([`aliases::upsert`](crate::repo::aliases::upsert)), so both commit or
/// neither does.
///
/// - **Messages** move and keep their full ids as WAHA sent them. One whose
///   bare id `into` already has is a second copy of that message and is
///   dropped. What only the copy knew goes to the message that stays: its
///   reactions and receipts, a higher ack, a later edit, a revoke, and every
///   value the message that stays doesn't have, such as the text of a
///   placeholder. Values it has stay as they are. That includes its `kind`,
///   its `ts` and its own `raw_json`, so a placeholder that takes the copy's
///   text keeps the `kind` it was stored with. A revoked message whose
///   text is gone doesn't get its content back: it takes no text, media,
///   quote, `extra_json` or `raw_json` from the copy.
/// - **The person's reactions and receipts** under `from`, on every message
///   of the thread, are filed under `into`, where their next ones go. Of two
///   on one message, the newer reaction and the higher ack stay.
/// - **Queued sends and label links** move.
/// - **The chat row** keeps `into`'s row id. Unread counts and unread
///   mentions add up. The last message is the one the merged thread shows
///   last, so messages that were filed without a chat row count too. It is
///   unknown when a chat knows of a newer one that isn't stored. `last_ts`
///   never goes down, so it can be later than the time of that message. For
///   the columns #66 doesn't name, nothing the user set is lost: a name,
///   avatar, draft or raw data missing from `into` comes from `from`, the
///   chat is pinned when either was, archived only when both were, and muted
///   until the later time.
/// - **Without a row for `into`**, the row of `from` becomes that chat and
///   keeps its row id.
///
/// The search index follows: moved messages are found in the new chat,
/// dropped copies not any more, and a message that took its text from its
/// copy by that text.
///
/// # Errors
///
/// [`StoreError::Corrupt`] when a stored value doesn't decode, or any SQLite
/// error.
pub fn merge_into(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    from: &ChatId,
    into: &ChatId,
) -> Result<Option<Merged>, StoreError> {
    if from == into {
        return Ok(None);
    }
    let thread_changed = merge_messages(conn, session, from, into)?;
    move_chat(conn, MOVE_OUTBOX, session, from, into)?;

    let other = chats::get(conn, session, from)?;
    if other.is_none() && !thread_changed {
        return Ok(None);
    }
    let survivor = chats::get(conn, session, into)?;
    // The last message is the one the thread shows last, by `(ts, ord, pk)`. A
    // chat row that names a message adds nothing to that. One that names none
    // can know of a newer message that isn't stored.
    let thread = messages::page(conn, session, into, None, Direction::Older, 1)?;
    let newest = thread.items.first().map(|m| (m.message.ts, Some(m.pk)));
    let rows = || survivor.iter().chain(&other).map(|stored| &stored.chat);
    let last_msg_pk = rows()
        .filter(|chat| chat.last_msg_pk.is_none())
        .map(|chat| (chat.last_ts, None))
        .chain(newest)
        .max()
        .and_then(|(_, pk)| pk);
    let last_ts = rows()
        .map(|chat| chat.last_ts)
        .chain(newest.map(|(ts, _)| ts))
        .max();
    let chat_is_gone = other.is_some();
    let mut merged = match (survivor, other) {
        (None, None) => return Ok(Some(Merged::ThreadChanged { survivor: None })),
        (Some(survivor), None) => survivor,
        (None, Some(other)) => StoredChat {
            pk: other.pk,
            chat: Chat {
                chat_id: into.clone(),
                ..other.chat
            },
        },
        (Some(survivor), Some(other)) => {
            conn.inner
                .prepare_cached(COPY_LABELS)?
                .execute([other.pk.get(), survivor.pk.get()])?;
            chats::delete(conn, other.pk)?;
            StoredChat {
                pk: survivor.pk,
                chat: fold_chats(survivor.chat, other.chat),
            }
        }
    };
    merged.chat.last_ts = last_ts.unwrap_or(merged.chat.last_ts);
    merged.chat.last_msg_pk = last_msg_pk;
    chats::replace(conn, &merged)?;
    Ok(Some(if chat_is_gone {
        Merged::RowRemoved { survivor: merged }
    } else {
        Merged::ThreadChanged {
            survivor: Some(merged),
        }
    }))
}

/// Moves the messages of `from`, dropping the copies, and files the person's
/// reactions and receipts in the thread under `into`. Returns whether that
/// changed the thread of `into`: a message moved into it, a copy was folded
/// into one of its messages, or a reaction or receipt of `from` in it was
/// filed under `into` (spec M3-03b, R2).
fn merge_messages(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    from: &ChatId,
    into: &ChatId,
) -> Result<bool, StoreError> {
    let duplicates: Vec<(MessagePk, MessagePk)> = conn
        .inner
        .prepare_cached(DUPLICATES)?
        .query_map(
            rusqlite::params![
                session.server.to_string(),
                session.name,
                from.to_string(),
                into.to_string()
            ],
            |row| Ok((MessagePk::new(row.get(0)?), MessagePk::new(row.get(1)?))),
        )?
        .collect::<Result<_, _>>()?;
    let folded = !duplicates.is_empty();
    for (dropped, kept) in duplicates {
        absorb_message(conn, dropped, kept)?;
    }
    let moved = move_chat(conn, MOVE_MESSAGES, session, from, into)?;
    // Last, when every message of the thread is in `into`: the ones that
    // stayed there can have rows under `from` too.
    move_chat(conn, REFILE_REACTIONS, session, from, into)?;
    let reactions = move_chat(conn, DELETE_REACTIONS, session, from, into)?;
    let receipts = refile_receipts(conn, session, from, into)?;
    Ok(folded || moved > 0 || reactions > 0 || receipts > 0)
}

/// Runs a statement that refiles rows from one chat id (`?3`) to another
/// (`?4`). Returns how many rows it changed.
fn move_chat(
    conn: &WriteConn<'_>,
    sql: &str,
    session: &SessionKey,
    from: &ChatId,
    into: &ChatId,
) -> Result<usize, StoreError> {
    let changed = conn.inner.prepare_cached(sql)?.execute(rusqlite::params![
        session.server.to_string(),
        session.name,
        from.to_string(),
        into.to_string()
    ])?;
    Ok(changed)
}

/// Moves what only the copy `dropped` knew to the message `kept`, then
/// deletes the copy.
fn absorb_message(
    conn: &WriteConn<'_>,
    dropped: MessagePk,
    kept: MessagePk,
) -> Result<(), StoreError> {
    let copy = messages::get_by_pk(conn, dropped)?.message;
    let message = fold_messages(messages::get_by_pk(conn, kept)?.message, copy);
    messages::upsert(conn, &message)?;
    search::index_merged(conn, kept, dropped, message.body.as_deref())?;
    conn.inner
        .prepare_cached(COPY_REACTIONS)?
        .execute([dropped.get(), kept.get()])?;
    for receipt in receipts(conn, RECEIPTS, [dropped.get()])? {
        merge_receipt(
            conn,
            &Receipt {
                message: kept,
                ..receipt
            },
        )?;
    }
    messages::delete(conn, dropped)
}

/// Files the receipts of `from` in the chat `into` under `into`. Returns how
/// many receipts of `from` there were.
fn refile_receipts(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    from: &ChatId,
    into: &ChatId,
) -> Result<usize, StoreError> {
    let into_text = into.to_string();
    let params = rusqlite::params![
        session.server.to_string(),
        session.name,
        from.to_string(),
        into_text
    ];
    for receipt in receipts(conn, RECEIPTS_IN_CHAT, params)? {
        merge_receipt(
            conn,
            &Receipt {
                participant: into_text.clone(),
                ..receipt
            },
        )?;
    }
    move_chat(conn, DELETE_RECEIPTS, session, from, into)
}

/// A row of `receipts`.
struct Receipt {
    message: MessagePk,
    participant: String,
    ack: Ack,
    ts: Option<i64>,
}

/// The receipts a query finds.
fn receipts(
    conn: &WriteConn<'_>,
    sql: &str,
    params: impl Params,
) -> Result<Vec<Receipt>, StoreError> {
    let mut stmt = conn.inner.prepare_cached(sql)?;
    let mut rows = stmt.query(params)?;
    let mut found = Vec::new();
    while let Some(row) = rows.next()? {
        found.push(Receipt {
            message: MessagePk::new(row.get(0)?),
            participant: row.get(1)?,
            ack: Ack::from_code(row.get(2)?).ok_or_else(|| corrupt("receipts", "ack"))?,
            ts: row.get(3)?,
        });
    }
    Ok(found)
}

/// Stores a receipt, unless the participant's ack for the message is as high
/// already: it never moves backwards.
fn merge_receipt(conn: &WriteConn<'_>, receipt: &Receipt) -> Result<(), StoreError> {
    let message = receipt.message.get();
    let stored: Option<i64> = conn
        .inner
        .prepare_cached(RECEIPT_ACK)?
        .query_row(rusqlite::params![message, receipt.participant], |row| {
            row.get(0)
        })
        .optional()?;
    let stored = ack_from_column(stored, "receipts")?;
    if merge_ack(stored, Some(receipt.ack)) != stored {
        conn.inner
            .prepare_cached(SET_RECEIPT)?
            .execute(rusqlite::params![
                message,
                receipt.participant,
                receipt.ack.code(),
                receipt.ts
            ])?;
    }
    Ok(())
}

/// `kept` with what only its second copy knew (see [`merge_into`]). Unless
/// both know a value and don't agree on it, the result is the same whichever
/// of the two stays. The exception is a revoked message whose text is gone.
fn fold_messages(kept: Message, mut copy: Message) -> Message {
    if kept.revoked && is_blank(kept.body.as_deref()) {
        // Deleted for everyone, and the text is gone. No column that can
        // hold it, its media or what it quoted may bring that back.
        copy = Message {
            body: None,
            has_media: false,
            media_hash: None,
            quoted_msg_id: None,
            quoted_body: None,
            extra_json: None,
            raw_json: None,
            ..copy
        };
    }
    let body = match copy.edited_at.cmp(&kept.edited_at) {
        Ordering::Greater => copy.body.or(kept.body),
        Ordering::Equal => text_of_either(kept.body, copy.body),
        Ordering::Less => kept.body.or(copy.body),
    };
    Message {
        body,
        edited_at: kept.edited_at.max(copy.edited_at),
        ack: merge_ack(kept.ack, copy.ack),
        revoked: kept.revoked || copy.revoked,
        temp_id: kept.temp_id.or(copy.temp_id),
        sender_id: kept.sender_id.or(copy.sender_id),
        has_media: kept.has_media || copy.has_media,
        media_hash: kept.media_hash.or(copy.media_hash),
        quoted_msg_id: kept.quoted_msg_id.or(copy.quoted_msg_id),
        quoted_body: text_of_either(kept.quoted_body, copy.quoted_body),
        source: kept.source.or(copy.source),
        extra_json: kept.extra_json.or(copy.extra_json),
        raw_json: kept.raw_json.or(copy.raw_json),
        ..kept
    }
}

/// The text of `kept`, or the one of `copy` when `kept` has none.
fn text_of_either(kept: Option<String>, copy: Option<String>) -> Option<String> {
    if is_blank(kept.as_deref()) && !is_blank(copy.as_deref()) {
        copy
    } else {
        kept.or(copy)
    }
}

/// Whether a text column holds no text: NULL, or an empty string.
fn is_blank(text: Option<&str>) -> bool {
    text.is_none_or(str::is_empty)
}

/// The surviving chat with `other` folded into it, all but the last message
/// (see [`merge_into`]).
fn fold_chats(survivor: Chat, other: Chat) -> Chat {
    Chat {
        unread: survivor.unread.saturating_add(other.unread),
        unread_mentions: survivor
            .unread_mentions
            .saturating_add(other.unread_mentions),
        name: survivor.name.or(other.name),
        avatar_media: survivor.avatar_media.or(other.avatar_media),
        archived: survivor.archived && other.archived,
        pinned: survivor.pinned || other.pinned,
        muted_until: survivor.muted_until.max(other.muted_until),
        draft: survivor.draft.or(other.draft),
        raw_json: survivor.raw_json.or(other.raw_json),
        ..survivor
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;
    use rusqlite::Connection;
    use waha_types::MessageId;

    use super::*;
    use crate::repo::chats::{self, Chat};
    use crate::repo::messages::{self, Message, MessagePk};
    use crate::search::{self, SearchQuery};
    use crate::test_support::{self as support, TempDir};
    use crate::{ReadConn, Store};

    const PN: &str = "15550001111";
    const LID: &str = "100000000000001";

    /// Two ids of one person, in server 1's `default` session.
    struct Person {
        _dir: TempDir,
        conn: Connection,
        key: SessionKey,
        pn: ChatId,
        lid: ChatId,
    }

    impl Person {
        fn new(name: &str) -> Self {
            let dir = TempDir::new(name);
            let conn = support::migrated_conn(&dir);
            let key = support::seed_session(&conn);
            Self {
                _dir: dir,
                conn,
                key,
                pn: support::chat_id(PN),
                lid: support::lid(LID),
            }
        }

        fn write(&self) -> WriteConn<'_> {
            WriteConn::new(&self.conn)
        }

        fn chat(&self, id: &ChatId) -> Option<StoredChat> {
            chats::get(&ReadConn::new(&self.conn), &self.key, id).expect("reads")
        }

        fn store_chat(&self, chat: &Chat) -> chats::ChatPk {
            chats::upsert(&self.write(), chat).expect("stores the chat")
        }

        /// Stores and indexes an incoming message of `chat`.
        fn store(&self, chat: &ChatId, bare: &str, ts: i64, body: &str) -> MessagePk {
            self.store_message(&support::message_with_body(&self.key, chat, bare, ts, body))
        }

        fn store_message(&self, message: &Message) -> MessagePk {
            support::store_and_index(&self.write(), message, Some("Alex")).expect("stores")
        }

        fn merge(&self) -> Option<Merged> {
            merge_into(&self.write(), &self.key, &self.lid, &self.pn).expect("merges")
        }

        /// Merges two chats: the row of the `@lid` goes. Returns the chat
        /// that is left.
        fn merge_rows(&self) -> StoredChat {
            match self.merge() {
                Some(Merged::RowRemoved { survivor }) => survivor,
                other => panic!("the row of the @lid should go: {other:?}"),
            }
        }

        /// The messages filed under `chat`, oldest first.
        fn thread(&self, chat: &ChatId) -> Vec<messages::StoredMessage> {
            messages::page(
                &ReadConn::new(&self.conn),
                &self.key,
                chat,
                None,
                crate::repo::Direction::Newer,
                500,
            )
            .expect("pages")
            .items
        }

        fn count(&self, sql: &str) -> i64 {
            self.conn
                .query_row(sql, [], |row| row.get(0))
                .expect("counts")
        }

        fn run(&self, sql: &str, params: impl Params) {
            self.conn.execute(sql, params).expect("runs");
        }

        /// Stores a reaction. A later call for the same message and sender
        /// replaces it, as a newer reaction does.
        fn react(&self, message: MessagePk, sender: &str, emoji: &str, ts: Option<i64>) {
            self.run(
                "INSERT OR REPLACE INTO reactions (message_pk, sender_id, emoji, ts) \
                 VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![message.get(), sender, emoji, ts],
            );
        }

        /// Stores a receipt, unless the participant has a higher ack.
        fn receipt(&self, message: MessagePk, participant: &str, ack: i64, ts: i64) {
            self.run(
                "INSERT INTO receipts (message_pk, participant, ack, ts) VALUES (?1, ?2, ?3, ?4) \
                 ON CONFLICT DO UPDATE SET ack = excluded.ack, ts = excluded.ts \
                 WHERE excluded.ack > receipts.ack",
                rusqlite::params![message.get(), participant, ack, ts],
            );
        }

        /// Every reaction: message, sender, emoji and time.
        fn reactions(&self) -> Vec<(i64, String, String, Option<i64>)> {
            self.conn
                .prepare("SELECT message_pk, sender_id, emoji, ts FROM reactions ORDER BY 1, 2")
                .expect("prepares")
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .expect("queries")
                .collect::<Result<_, _>>()
                .expect("reads")
        }

        /// Every receipt: message, participant, ack and time.
        fn receipts(&self) -> Vec<(i64, String, i64, i64)> {
            self.conn
                .prepare("SELECT message_pk, participant, ack, ts FROM receipts ORDER BY 1, 2")
                .expect("prepares")
                .query_map([], |row| {
                    Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
                })
                .expect("queries")
                .collect::<Result<_, _>>()
                .expect("reads")
        }
    }

    fn reaction(
        message: MessagePk,
        sender: &str,
        emoji: &str,
        ts: Option<i64>,
    ) -> (i64, String, String, Option<i64>) {
        (message.get(), sender.to_owned(), emoji.to_owned(), ts)
    }

    fn receipt(
        message: MessagePk,
        participant: &str,
        ack: i64,
        ts: i64,
    ) -> (i64, String, i64, i64) {
        (message.get(), participant.to_owned(), ack, ts)
    }

    /// One message without any text, as the thread of the phone id (`PN`)
    /// and the one of the `@lid` have it. The sender is the same in both.
    fn two_copies() -> (Message, Message) {
        let key = support::session_key(support::server_id(1), "default");
        let copy_in = |chat: &ChatId| Message {
            body: None,
            sender_id: Some(support::chat_id(PN)),
            ..support::message(&key, chat, "AAAA", 10)
        };
        (copy_in(&support::chat_id(PN)), copy_in(&support::lid(LID)))
    }

    /// Merges two threads that hold `kept` and `copy`, indexed as ingest
    /// does, and returns the one message that is left.
    fn merge_copies(kept: &Message, copy: &Message) -> (Person, Message) {
        let person = Person::new("merge-copies");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store_chat(&support::chat(&person.key, &person.lid, 10));
        let pk = person.store_message(kept);
        person.store_message(copy);
        person.merge().expect("merged");
        let mut thread = person.thread(&person.pn);
        assert_eq!(thread.len(), 1);
        let left = thread.remove(0);
        assert_eq!(left.pk, pk);
        support::fts_integrity_check(&person.conn);
        (person, left.message)
    }

    fn bare_ids(thread: &[messages::StoredMessage]) -> Vec<&str> {
        thread.iter().map(|m| m.message.id.bare()).collect()
    }

    /// R4: every message ends up in the surviving chat, and one that is
    /// already there (the same bare id) is not stored twice. The full ids
    /// stay as WAHA sent them: the server may know a message only under the
    /// other id.
    #[test]
    fn merge_moves_messages_and_drops_the_ones_already_there() {
        let person = Person::new("merge-messages");
        person.store_chat(&support::chat(&person.key, &person.pn, 30));
        person.store_chat(&support::chat(&person.key, &person.lid, 40));
        let first = person.store(&person.pn, "AAAA", 10, "one");
        let shared = person.store(&person.pn, "BBBB", 20, "two");
        let copy = person.store(&person.lid, "BBBB", 20, "two");
        let moved = person.store(&person.lid, "CCCC", 40, "three");

        let survivor = person.merge_rows();

        assert_eq!(survivor.chat.chat_id, person.pn);
        assert_eq!(person.chat(&person.lid), None, "one chat row");
        assert_eq!(person.chat(&person.pn), Some(survivor));
        let thread = person.thread(&person.pn);
        assert_eq!(bare_ids(&thread), ["AAAA", "BBBB", "CCCC"]);
        let pks: Vec<MessagePk> = thread.iter().map(|m| m.pk).collect();
        assert_eq!(pks, [first, shared, moved], "row ids stay");
        assert!(!pks.contains(&copy));
        assert_eq!(
            thread[2].message.id.as_str(),
            format!("false_{LID}@lid_CCCC")
        );
        assert_eq!(person.count("SELECT count(*) FROM messages"), 3);
        assert_eq!(person.thread(&person.lid), []);
    }

    /// R4: unread counts add up and the newer last message wins, whichever
    /// chat it is in. When that message is a dropped copy, the chat points
    /// at the one that was kept.
    #[test]
    fn merge_sums_unread_and_keeps_the_newest_last_message() {
        for lid_is_newer in [true, false] {
            let person = Person::new("merge-counts");
            let in_pn = person.store(&person.pn, "AAAA", 50, "one");
            let shared = person.store(&person.pn, "BBBB", 60, "two");
            let in_lid = person.store(&person.lid, "CCCC", 40, "three");
            let copy = person.store(&person.lid, "BBBB", 60, "two");
            let (pn_last, lid_last) = if lid_is_newer {
                ((50, in_pn), (60, copy))
            } else {
                ((60, shared), (40, in_lid))
            };
            person.store_chat(&Chat {
                unread: 3,
                unread_mentions: 1,
                last_msg_pk: Some(pn_last.1),
                ..support::chat(&person.key, &person.pn, pn_last.0)
            });
            person.store_chat(&Chat {
                unread: 4,
                unread_mentions: 2,
                last_msg_pk: Some(lid_last.1),
                ..support::chat(&person.key, &person.lid, lid_last.0)
            });

            let chat = person.merge_rows().chat;
            assert_eq!((chat.unread, chat.unread_mentions), (7, 3));
            assert_eq!(chat.last_ts, 60);
            assert_eq!(chat.last_msg_pk, Some(shared), "lid newer: {lid_is_newer}");
        }
    }

    /// Both chats end with a message of the same second, and only the other
    /// one knows which message it is.
    #[test]
    fn merge_takes_the_last_message_the_survivor_does_not_know() {
        let person = Person::new("merge-last-tie");
        let last = person.store(&person.lid, "AAAA", 50, "one");
        person.store_chat(&support::chat(&person.key, &person.pn, 50));
        person.store_chat(&Chat {
            last_msg_pk: Some(last),
            ..support::chat(&person.key, &person.lid, 50)
        });
        let chat = person.merge_rows().chat;
        assert_eq!((chat.last_ts, chat.last_msg_pk), (50, Some(last)));
    }

    /// Both chats end in the same second. A thread is read by `(ts, ord,
    /// pk)`, and both rows sort at 0 in their second, so its last message
    /// is the one with the higher row id, whichever chat it was in.
    #[test]
    fn merge_points_at_the_last_message_shown_when_both_chats_end_together() {
        for lid_is_stored_last in [true, false] {
            let person = Person::new("merge-tie");
            let mut ids = [&person.pn, &person.lid];
            if !lid_is_stored_last {
                ids.reverse();
            }
            for (id, bare) in ids.into_iter().zip(["AAAA", "BBBB"]) {
                let last = person.store(id, bare, 50, "one");
                person.store_chat(&Chat {
                    last_msg_pk: Some(last),
                    ..support::chat(&person.key, id, 50)
                });
            }
            let chat = person.merge_rows().chat;
            let shown = person.thread(&person.pn).last().expect("two messages").pk;
            assert_eq!(
                (chat.last_ts, chat.last_msg_pk),
                (50, Some(shown)),
                "lid stored last: {lid_is_stored_last}"
            );
        }
    }

    /// Spec M3-06e, R2: both chats end in the same second, and the `@lid`
    /// chat's last message is one a history page stored, under its second.
    /// Its row id is the highest, but the thread shows it under the other,
    /// so the other is the merged chat's last message.
    #[test]
    fn merge_points_at_the_last_message_shown_when_one_was_stored_below() {
        let person = Person::new("merge-tie-below");
        let shown = person.store(&person.pn, "AAAA", 50, "one");
        person.store_chat(&Chat {
            last_msg_pk: Some(shown),
            ..support::chat(&person.key, &person.pn, 50)
        });
        let message = support::message_with_body(&person.key, &person.lid, "BBBB", 50, "two");
        let below =
            messages::upsert_at(&person.write(), &message, messages::Place::Below).expect("stores");
        assert!(below.pk > shown);
        person.store_chat(&Chat {
            last_msg_pk: Some(below.pk),
            ..support::chat(&person.key, &person.lid, 50)
        });

        let chat = person.merge_rows().chat;

        let thread: Vec<MessagePk> = person.thread(&person.pn).iter().map(|row| row.pk).collect();
        assert_eq!(thread, [below.pk, shown]);
        assert_eq!((chat.last_ts, chat.last_msg_pk), (50, Some(shown)));
    }

    /// The same, when the `@lid` chat ends with a copy that is dropped. Its
    /// row id is the highest, but the message that was kept for it isn't the
    /// last one of the thread.
    #[test]
    fn merge_compares_the_message_kept_for_a_dropped_last_one() {
        let person = Person::new("merge-tie-copy");
        person.store(&person.pn, "AAAA", 50, "one");
        let shown = person.store(&person.pn, "BBBB", 50, "two");
        let copy = person.store(&person.lid, "AAAA", 50, "one");
        for (id, last) in [(&person.pn, shown), (&person.lid, copy)] {
            person.store_chat(&Chat {
                last_msg_pk: Some(last),
                ..support::chat(&person.key, id, 50)
            });
        }
        let chat = person.merge_rows().chat;
        assert_eq!(chat.last_msg_pk, Some(shown));
        assert_eq!(person.thread(&person.pn).last().expect("two").pk, shown);
    }

    /// The two copies of a message have different times, and the dropped one
    /// is the last of its chat. The thread has the message at the time of the
    /// copy that stays, so it isn't the last one there. `last_ts` is still
    /// the max of both chats (R4).
    #[test]
    fn merge_places_a_dropped_last_message_by_the_time_that_stays() {
        let person = Person::new("merge-copy-times");
        person.store(&person.pn, "AAAA", 50, "one");
        let shown = person.store(&person.pn, "BBBB", 55, "two");
        let copy = person.store(&person.lid, "AAAA", 60, "one");
        for (id, ts, last) in [(&person.pn, 55, shown), (&person.lid, 60, copy)] {
            person.store_chat(&Chat {
                last_msg_pk: Some(last),
                ..support::chat(&person.key, id, ts)
            });
        }
        let chat = person.merge_rows().chat;
        assert_eq!(person.thread(&person.pn).last().expect("two").pk, shown);
        assert_eq!((chat.last_ts, chat.last_msg_pk), (60, Some(shown)));
    }

    /// A chat's `last_ts` can be ahead of its last message, for example after
    /// the merge above. The message still counts at its own time, so a later
    /// one of the other chat comes after it.
    #[test]
    fn merge_counts_a_last_message_at_its_own_time() {
        let person = Person::new("merge-time-ahead");
        let behind = person.store(&person.pn, "AAAA", 55, "one");
        let shown = person.store(&person.lid, "BBBB", 58, "two");
        for (id, ts, last) in [(&person.pn, 60, behind), (&person.lid, 58, shown)] {
            person.store_chat(&Chat {
                last_msg_pk: Some(last),
                ..support::chat(&person.key, id, ts)
            });
        }
        let chat = person.merge_rows().chat;
        assert_eq!(person.thread(&person.pn).last().expect("two").pk, shown);
        assert_eq!((chat.last_ts, chat.last_msg_pk), (60, Some(shown)));
    }

    /// R4: `last_ts` never goes down. A chat can know of a newer message
    /// than any that is stored, whichever of the two it is.
    #[test]
    fn merge_keeps_a_last_time_newer_than_every_stored_message() {
        for lid_is_newer in [true, false] {
            let person = Person::new("merge-last-not-stored");
            let (newer, older) = if lid_is_newer {
                (&person.lid, &person.pn)
            } else {
                (&person.pn, &person.lid)
            };
            let stored = person.store(older, "AAAA", 50, "one");
            person.store_chat(&support::chat(&person.key, newer, 100));
            person.store_chat(&Chat {
                last_msg_pk: Some(stored),
                ..support::chat(&person.key, older, 50)
            });
            let chat = person.merge_rows().chat;
            assert_eq!((chat.last_ts, chat.last_msg_pk), (100, None));
        }
    }

    /// Messages can be filed under an id that has no chat row. After the
    /// merge they are in the thread, so they count for its last message,
    /// whichever of the two ids has no row.
    #[test]
    fn merge_counts_messages_without_a_chat_row_for_the_last_message() {
        for lid_has_the_row in [false, true] {
            for ts in [5, 10, 20] {
                let person = Person::new("merge-last-no-row");
                let (with_row, without_row) = if lid_has_the_row {
                    (&person.lid, &person.pn)
                } else {
                    (&person.pn, &person.lid)
                };
                let known = person.store(with_row, "AAAA", 10, "one");
                let chat = Chat {
                    last_msg_pk: Some(known),
                    unread: 2,
                    ..support::chat(&person.key, with_row, 10)
                };
                person.store_chat(&chat);
                person.store(without_row, "BBBB", ts, "two");

                let merged = person.merge();

                let stored = person.chat(&person.pn).expect("one chat");
                let thread = person.thread(&person.pn);
                let shown = thread.last().expect("two messages");
                assert_eq!(
                    stored.chat,
                    Chat {
                        chat_id: person.pn.clone(),
                        last_ts: shown.message.ts,
                        last_msg_pk: Some(shown.pk),
                        ..chat
                    },
                    "lid has the row: {lid_has_the_row}, the other message at {ts}"
                );
                // Spec M3-03b, R1: without the row of the `@lid`, the
                // thread still changed.
                let expected = if lid_has_the_row {
                    Merged::RowRemoved { survivor: stored }
                } else {
                    Merged::ThreadChanged {
                        survivor: Some(stored),
                    }
                };
                assert_eq!(merged, Some(expected));
            }
        }
    }

    #[test]
    fn merge_caps_unread_at_the_columns_range() {
        let person = Person::new("merge-overflow");
        for id in [&person.pn, &person.lid] {
            person.store_chat(&Chat {
                unread: u32::MAX,
                unread_mentions: u32::MAX - 1,
                ..support::chat(&person.key, id, 1)
            });
        }
        let chat = person.merge_rows().chat;
        assert_eq!((chat.unread, chat.unread_mentions), (u32::MAX, u32::MAX));
        assert_eq!(person.chat(&person.pn).expect("stored").chat, chat);
    }

    /// Design notes of #66: before a duplicate message is dropped, its
    /// reactions and receipts move to the message that stays. One person has
    /// one reaction per message, so the newer of two wins, also when the two
    /// came under the person's two ids. A receipt keeps the higher ack.
    #[test]
    fn merge_moves_a_dropped_messages_reactions_and_receipts() {
        let person = Person::new("merge-reactions");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store_chat(&support::chat(&person.key, &person.lid, 10));
        let kept = person.store(&person.pn, "AAAA", 10, "one");
        let dropped = person.store(&person.lid, "AAAA", 10, "one");
        let alone = person.store(&person.lid, "BBBB", 20, "two");
        let pn = person.pn.to_string();
        let lid = person.lid.to_string();
        for (message, sender, emoji, ts) in [
            (kept, pn.as_str(), "old", Some(100)),
            (dropped, lid.as_str(), "new", Some(200)),
            (kept, "me@c.us", "stays", Some(300)),
            (dropped, "me@c.us", "older", Some(250)),
            (dropped, "third@c.us", "moves", None),
            (alone, "me@c.us", "untouched", Some(1)),
        ] {
            person.react(message, sender, emoji, ts);
        }
        for (message, participant, ack, ts) in [
            (kept, pn.as_str(), 2, 10),
            (dropped, lid.as_str(), 3, 20),
            (kept, "other@c.us", 4, 30),
            (dropped, "other@c.us", 3, 40),
            (dropped, "third@c.us", 2, 50),
        ] {
            person.receipt(message, participant, ack, ts);
        }

        person.merge().expect("merged");

        assert_eq!(
            person.reactions(),
            [
                reaction(kept, &pn, "new", Some(200)),
                reaction(kept, "me@c.us", "stays", Some(300)),
                reaction(kept, "third@c.us", "moves", None),
                reaction(alone, "me@c.us", "untouched", Some(1)),
            ]
        );
        assert_eq!(
            person.receipts(),
            [
                receipt(kept, &pn, 3, 20),
                receipt(kept, "other@c.us", 4, 30),
                receipt(kept, "third@c.us", 2, 50),
            ]
        );
    }

    /// One person has one reaction and one receipt per message, whichever of
    /// their ids the two copies have them under: the message that stays can
    /// have them under the `@lid` too.
    #[test]
    fn merge_leaves_one_reaction_and_receipt_whichever_id_the_copies_used() {
        for (kept_under_lid, dropped_under_lid) in
            [(true, true), (true, false), (false, true), (false, false)]
        {
            for kept_is_newer in [true, false] {
                let person = Person::new("merge-one-reaction");
                person.store_chat(&support::chat(&person.key, &person.pn, 10));
                person.store_chat(&support::chat(&person.key, &person.lid, 10));
                let kept = person.store(&person.pn, "AAAA", 10, "one");
                let dropped = person.store(&person.lid, "AAAA", 10, "one");
                let pn = person.pn.to_string();
                for (message, under_lid, newer) in [
                    (kept, kept_under_lid, kept_is_newer),
                    (dropped, dropped_under_lid, !kept_is_newer),
                ] {
                    let sender = if under_lid { &person.lid } else { &person.pn }.to_string();
                    let (emoji, ack, ts) = if newer {
                        ("new", 3, 200)
                    } else {
                        ("old", 2, 100)
                    };
                    person.react(message, &sender, emoji, Some(ts));
                    person.receipt(message, &sender, ack, ts);
                }
                person.merge().expect("merged");
                let case = format!(
                    "lid on kept: {kept_under_lid}, on dropped: {dropped_under_lid}, \
                     kept is newer: {kept_is_newer}"
                );
                assert_eq!(
                    person.reactions(),
                    [reaction(kept, &pn, "new", Some(200))],
                    "{case}"
                );
                assert_eq!(person.receipts(), [receipt(kept, &pn, 3, 200)], "{case}");
            }
        }
    }

    /// The person's later reactions and receipts come in under the phone id,
    /// so what they left under the `@lid` is filed under it too, on every
    /// message of the thread: else the next reaction would be a second one,
    /// and a removal would leave the old one behind. With and without a
    /// thread under the phone id, and in this session only.
    #[test]
    fn merge_files_every_reaction_and_receipt_of_the_lid_under_the_phone_id() {
        for pn_has_a_row in [true, false] {
            let person = Person::new("merge-refile");
            let work = support::session_key(person.key.server, "work");
            crate::repo::sessions::upsert(&person.write(), &support::session(work.clone()))
                .expect("stores the session");
            if pn_has_a_row {
                person.store_chat(&support::chat(&person.key, &person.pn, 10));
            }
            person.store_chat(&support::chat(&person.key, &person.lid, 20));
            let in_pn = person.store(&person.pn, "AAAA", 10, "one");
            let moved = person.store(&person.lid, "BBBB", 20, "two");
            let elsewhere = person.store_message(&support::message(&work, &person.lid, "BBBB", 20));
            let pn = person.pn.to_string();
            let lid = person.lid.to_string();
            for (message, sender, emoji, ts) in [
                (in_pn, pn.as_str(), "old", Some(100)),
                (in_pn, lid.as_str(), "new", Some(200)),
                (moved, pn.as_str(), "known time", Some(100)),
                (moved, lid.as_str(), "unknown time", None),
                (moved, "me@c.us", "untouched", Some(1)),
                (elsewhere, lid.as_str(), "another inbox", Some(1)),
            ] {
                person.react(message, sender, emoji, ts);
            }
            for (message, participant, ack, ts) in [
                (in_pn, pn.as_str(), 4, 10),
                (in_pn, lid.as_str(), 3, 20),
                (moved, lid.as_str(), 2, 30),
                (moved, "me@c.us", 3, 40),
                (elsewhere, lid.as_str(), 2, 50),
            ] {
                person.receipt(message, participant, ack, ts);
            }

            person.merge().expect("merged");

            assert_eq!(
                person.reactions(),
                [
                    reaction(in_pn, &pn, "new", Some(200)),
                    reaction(moved, &pn, "known time", Some(100)),
                    reaction(moved, "me@c.us", "untouched", Some(1)),
                    reaction(elsewhere, &lid, "another inbox", Some(1)),
                ],
                "a row for the phone id: {pn_has_a_row}"
            );
            assert_eq!(
                person.receipts(),
                [
                    receipt(in_pn, &pn, 4, 10),
                    receipt(moved, &pn, 2, 30),
                    receipt(moved, "me@c.us", 3, 40),
                    receipt(elsewhere, &lid, 2, 50),
                ],
                "a row for the phone id: {pn_has_a_row}"
            );
        }
    }

    /// Nothing is filed under the `@lid` but a reaction, a receipt or both,
    /// on a message of the phone id's thread: no chat merges, and they still
    /// get the canonical id. Each of them alone changed the thread (spec
    /// M3-03b, R2, AC3; review M1).
    #[test]
    fn merge_without_a_lid_thread_still_refiles_reactions_and_receipts() {
        for (reacted, received) in [(true, false), (false, true), (true, true)] {
            let person = Person::new("merge-refile-only");
            person.store_chat(&support::chat(&person.key, &person.pn, 10));
            let message = person.store(&person.pn, "AAAA", 10, "one");
            let (pn, lid) = (person.pn.to_string(), person.lid.to_string());
            if reacted {
                person.react(message, &lid, "new", Some(100));
            }
            if received {
                person.receipt(message, &lid, 3, 100);
            }

            let merged = person.merge();

            let case = format!("reaction: {reacted}, receipt: {received}");
            let survivor = person.chat(&person.pn);
            assert!(survivor.is_some(), "{case}");
            assert_eq!(merged, Some(Merged::ThreadChanged { survivor }), "{case}");
            let reactions: &[_] = if reacted {
                &[reaction(message, &pn, "new", Some(100))]
            } else {
                &[]
            };
            assert_eq!(person.reactions(), reactions, "{case}");
            let receipts: &[_] = if received {
                &[receipt(message, &pn, 3, 100)]
            } else {
                &[]
            };
            assert_eq!(person.receipts(), receipts, "{case}");
        }
    }

    /// A reaction and a receipt come in for one message of the person's
    /// thread. Until the pair is known they can come under either id.
    #[derive(Debug, Clone)]
    struct Mark {
        message: usize,
        /// For a message both threads have: whether the copy in the `@lid`
        /// thread gets them.
        on_the_lid_copy: bool,
        by: Sender,
        ack: i64,
    }

    #[derive(Debug, Clone, Copy)]
    enum Sender {
        Lid,
        Pn,
        Me,
    }

    /// The bare id of each message, and whether it is in the thread of the
    /// phone id and in the one of the `@lid`.
    const THREADS: [(&str, bool, bool); 3] = [
        ("AAAA", true, true),
        ("BBBB", true, false),
        ("CCCC", false, true),
    ];

    fn arb_mark() -> impl Strategy<Value = Mark> {
        let by = proptest::sample::select(&[Sender::Lid, Sender::Pn, Sender::Me][..]);
        (0..THREADS.len(), any::<bool>(), by, 1_i64..=4).prop_map(
            |(message, on_the_lid_copy, by, ack)| Mark {
                message,
                on_the_lid_copy,
                by,
                ack,
            },
        )
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(48))]

        /// AC3 for reactions and receipts: whenever the pair is learned, each
        /// message ends with one reaction per person, their last one, and one
        /// receipt with their highest ack.
        #[test]
        fn prop_one_reaction_and_receipt_per_person_whenever_the_pair_is_learned(
            (marks, learned_after) in proptest::collection::vec(arb_mark(), 0..12)
                .prop_flat_map(|marks| {
                    let count = marks.len();
                    (Just(marks), 0..=count)
                }),
        ) {
            let person = Person::new("merge-prop-marks");
            let (pn, lid) = (person.pn.to_string(), person.lid.to_string());
            for id in [&person.pn, &person.lid] {
                person.store_chat(&support::chat(&person.key, id, 10));
            }
            let stored = THREADS.map(|(bare, in_pn, in_lid)| {
                let store = |id: &ChatId| person.store(id, bare, 10, "hello");
                (in_pn.then(|| store(&person.pn)), in_lid.then(|| store(&person.lid)))
            });
            let mut reactions = BTreeMap::new();
            let mut receipts = BTreeMap::new();
            for (n, mark) in marks.iter().enumerate() {
                if n == learned_after {
                    person.merge().expect("merged");
                }
                let learned = n >= learned_after;
                let (in_pn, in_lid) = stored[mark.message];
                let left = in_pn.or(in_lid).expect("stored in a thread");
                let copy = in_lid.filter(|_| mark.on_the_lid_copy && !learned);
                let sender = match mark.by {
                    Sender::Me => "me@c.us",
                    Sender::Lid if !learned => &lid,
                    Sender::Lid | Sender::Pn => &pn,
                };
                let (ts, emoji) = (i64::try_from(n).expect("small"), format!("emoji {n}"));
                person.react(copy.unwrap_or(left), sender, &emoji, Some(ts));
                person.receipt(copy.unwrap_or(left), sender, mark.ack, ts);

                let canonical = if matches!(mark.by, Sender::Me) { "me@c.us" } else { &pn };
                let of = (left.get(), canonical.to_owned());
                reactions.insert(of.clone(), (emoji, Some(ts)));
                let highest = receipts.entry(of).or_insert(mark.ack);
                *highest = mark.ack.max(*highest);
            }
            if learned_after == marks.len() {
                person.merge().expect("merged");
            }

            let stored: BTreeMap<_, _> = person
                .reactions()
                .into_iter()
                .map(|(message, sender, emoji, ts)| ((message, sender), (emoji, ts)))
                .collect();
            prop_assert_eq!(stored, reactions);
            let stored: BTreeMap<_, _> = person
                .receipts()
                .into_iter()
                .map(|(message, participant, ack, _)| ((message, participant), ack))
                .collect();
            prop_assert_eq!(stored, receipts);
        }
    }

    /// A dropped copy can know more than the message that stays: an ack, an
    /// edit, a revoke, the optimistic send or the downloaded file that came
    /// in under the other id. None of it is lost, and acks never move
    /// backwards.
    #[test]
    fn merge_keeps_what_only_the_dropped_copy_knew() {
        let person = Person::new("merge-fold");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store_chat(&support::chat(&person.key, &person.lid, 10));
        let sent = |chat: &ChatId| Message {
            id: MessageId::parse(&format!("true_{chat}_AAAA")).expect("valid"),
            ..support::message_with_body(&person.key, chat, "AAAA", 10, "see you at nine")
        };
        let kept = Message {
            ack: Some(Ack::Server),
            media_hash: Some("kept-hash".to_owned()),
            ..sent(&person.pn)
        };
        let copy = Message {
            ack: Some(Ack::Read),
            temp_id: Some("tmp-1".to_owned()),
            media_hash: Some("copy-hash".to_owned()),
            body: Some("see you at ten".to_owned()),
            edited_at: Some(15),
            revoked: true,
            ..sent(&person.lid)
        };
        let pk = person.store_message(&kept);
        person.store_message(&copy);
        person.merge().expect("merged");
        assert_eq!(
            person.thread(&person.pn),
            [messages::StoredMessage {
                pk,
                ord: 0,
                message: Message {
                    ack: Some(Ack::Read),
                    temp_id: Some("tmp-1".to_owned()),
                    body: Some("see you at ten".to_owned()),
                    edited_at: Some(15),
                    revoked: true,
                    ..kept
                }
            }]
        );
    }

    /// The other way round: the copy is behind, so nothing changes.
    #[test]
    fn merge_ignores_an_older_dropped_copy() {
        let person = Person::new("merge-fold-older");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store_chat(&support::chat(&person.key, &person.lid, 10));
        let kept = Message {
            ack: Some(Ack::Read),
            edited_at: Some(20),
            ..support::message_with_body(&person.key, &person.pn, "AAAA", 10, "final")
        };
        let copy = Message {
            ack: Some(Ack::Device),
            edited_at: Some(15),
            ..support::message_with_body(&person.key, &person.lid, "AAAA", 10, "draft")
        };
        let pk = person.store_message(&kept);
        person.store_message(&copy);
        person.merge().expect("merged");
        assert_eq!(
            person.thread(&person.pn),
            [messages::StoredMessage {
                pk,
                ord: 0,
                message: kept
            }]
        );
    }

    /// Whatever only one of the two copies knows is in the message that is
    /// left, whichever of them stays: the copy is deleted, and a merge can't
    /// be undone. Search finds the message by that text, unless it was
    /// revoked.
    #[test]
    fn merge_loses_nothing_that_only_one_copy_knew() {
        for (no_text, revoked) in [
            (None, false),
            (Some(String::new()), false),
            (None, true),
            (Some(String::new()), true),
        ] {
            let knows_nothing = |copy: &Message| Message {
                sender_id: None,
                body: no_text.clone(),
                quoted_body: no_text.clone(),
                ..copy.clone()
            };
            let knows_all = |copy: &Message| Message {
                temp_id: Some("tmp-1".to_owned()),
                body: Some("see you at nine".to_owned()),
                has_media: true,
                media_hash: Some("hash-1".to_owned()),
                quoted_msg_id: Some("QUOTED".to_owned()),
                quoted_body: Some("when?".to_owned()),
                ack: Some(Ack::Read),
                revoked,
                source: Some("app".to_owned()),
                extra_json: Some(r#"{"location":{}}"#.to_owned()),
                raw_json: Some(r#"{"body":"see you at nine"}"#.to_owned()),
                ..copy.clone()
            };
            let (in_pn, in_lid) = two_copies();
            for (kept, copy) in [
                (knows_nothing(&in_pn), knows_all(&in_lid)),
                (knows_all(&in_pn), knows_nothing(&in_lid)),
            ] {
                let (person, left) = merge_copies(&kept, &copy);
                assert_eq!(left, knows_all(&in_pn));
                let found = support::search_pks(&ReadConn::new(&person.conn), "nine").len();
                assert_eq!(found, usize::from(!revoked), "revoked: {revoked}");
            }
        }
    }

    /// Only what is missing is filled. Where the copies differ, the message
    /// that stays keeps its own values.
    #[test]
    fn merge_replaces_nothing_the_kept_message_knows() {
        let knows = |copy: Message, what: &str| Message {
            temp_id: Some(what.to_owned()),
            sender_id: Some(copy.chat_id.clone()),
            kind: what.to_owned(),
            body: Some(what.to_owned()),
            media_hash: Some(what.to_owned()),
            quoted_msg_id: Some(what.to_owned()),
            quoted_body: Some(what.to_owned()),
            edited_at: Some(15),
            source: Some(what.to_owned()),
            extra_json: Some(what.to_owned()),
            raw_json: Some(what.to_owned()),
            ..copy
        };
        let (in_pn, in_lid) = two_copies();
        let kept = knows(in_pn, "kept");
        let (person, left) = merge_copies(&kept, &knows(in_lid, "copy"));
        assert_eq!(left, kept);
        let read = ReadConn::new(&person.conn);
        assert_eq!(support::search_pks(&read, "copy"), []);
        assert_eq!(support::search_pks(&read, "kept").len(), 1);
    }

    /// A later edit wins with the text it brings, an empty one too. One that
    /// came without a text says nothing about it, so the text stays.
    #[test]
    fn merge_keeps_the_text_when_the_later_edit_came_without_one() {
        for (edited_text, expected) in [
            (None, Some("first".to_owned())),
            (Some(String::new()), Some(String::new())),
            (Some("second".to_owned()), Some("second".to_owned())),
        ] {
            let first = |copy: &Message| Message {
                body: Some("first".to_owned()),
                ..copy.clone()
            };
            let edited = |copy: &Message| Message {
                body: edited_text.clone(),
                edited_at: Some(15),
                ..copy.clone()
            };
            let (in_pn, in_lid) = two_copies();
            for (kept, copy) in [
                (first(&in_pn), edited(&in_lid)),
                (edited(&in_pn), first(&in_lid)),
            ] {
                let (person, left) = merge_copies(&kept, &copy);
                assert_eq!((&left.body, left.edited_at), (&expected, Some(15)));
                let found = support::search_pks(&ReadConn::new(&person.conn), "first").len();
                assert_eq!(found, usize::from(edited_text.is_none()));
            }
        }
    }

    /// What one copy of a message can know. Both copies tell of the same
    /// message, so what both know is the same. Only the text can be older.
    fn arb_copy() -> impl Strategy<Value = Message> {
        let ack = proptest::sample::select(&[-1_i64, 0, 1, 2, 3, 4][..]);
        (
            any::<[bool; 10]>(),
            proptest::sample::select(&[None, Some(""), Some("text")][..]),
            proptest::option::of(1_i64..4),
            proptest::option::of(ack),
        )
            .prop_map(|(knows, body, edited_at, ack)| {
                let value = |n: usize| knows[n].then(|| format!("value {n}"));
                Message {
                    temp_id: value(0),
                    media_hash: value(1),
                    quoted_msg_id: value(2),
                    quoted_body: value(3),
                    source: value(4),
                    extra_json: value(5),
                    raw_json: value(6),
                    has_media: knows[7],
                    revoked: knows[8],
                    sender_id: knows[9].then(|| support::chat_id(PN)),
                    body: body.map(|text| match text {
                        "" => String::new(),
                        text => format!("{text} {edited_at:?}"),
                    }),
                    edited_at,
                    ack: ack.and_then(Ack::from_code),
                    ..two_copies().0
                }
            })
    }

    /// The message without its content: what a revoke can have deleted.
    fn without_content(message: Message) -> Message {
        Message {
            body: None,
            has_media: false,
            media_hash: None,
            quoted_msg_id: None,
            quoted_body: None,
            extra_json: None,
            raw_json: None,
            ..message
        }
    }

    proptest! {
        /// AC3 for what a message says: which of the two copies stays makes
        /// no difference. The one exception is the content of a revoked copy
        /// whose text is gone. When that copy stays, it keeps what content it
        /// has and gets no more.
        #[test]
        fn prop_two_copies_give_the_same_message_whichever_stays(
            one in arb_copy(),
            other in arb_copy(),
        ) {
            let text_is_gone = |m: &Message| m.revoked && is_blank(m.body.as_deref());
            let merged = fold_messages(one.clone(), other.clone());
            let swapped = fold_messages(other.clone(), one.clone());
            if text_is_gone(&one) {
                let only_the_rest_changed = Message {
                    edited_at: merged.edited_at,
                    ack: merged.ack,
                    temp_id: merged.temp_id.clone(),
                    sender_id: merged.sender_id.clone(),
                    source: merged.source.clone(),
                    ..one
                };
                prop_assert_eq!(&merged, &only_the_rest_changed);
                prop_assert_eq!(without_content(merged), without_content(swapped));
            } else if !text_is_gone(&other) {
                prop_assert_eq!(merged, swapped);
            }
        }
    }

    /// The sender deleted the message for everyone, and its row has no text,
    /// stored as NULL or as an empty string. A copy that still has the text
    /// doesn't bring it back, also when the copy has a later edit: not as
    /// text, quote or payload, and not in search. Nor does its photo or voice
    /// note come back.
    #[test]
    fn merge_never_gives_a_revoked_message_its_content_back() {
        for no_text in [None, Some(String::new())] {
            for edited_at in [None, Some(15)] {
                let (kept, copy) = two_copies();
                let kept = Message {
                    body: no_text.clone(),
                    revoked: true,
                    ..kept
                };
                let copy = Message {
                    body: Some("the secret plan".to_owned()),
                    has_media: true,
                    media_hash: Some("secret-photo".to_owned()),
                    quoted_msg_id: Some("QUOTED".to_owned()),
                    quoted_body: Some("which secret".to_owned()),
                    extra_json: Some(r#"{"poll":"secret"}"#.to_owned()),
                    raw_json: Some(r#"{"body":"the secret plan"}"#.to_owned()),
                    edited_at,
                    ..copy
                };
                let (person, left) = merge_copies(&kept, &copy);
                assert_eq!(left, Message { edited_at, ..kept });
                assert_eq!(
                    support::search_pks(&ReadConn::new(&person.conn), "secret"),
                    []
                );
                assert_eq!(
                    person.count("SELECT count(*) FROM message_search WHERE body_norm <> ''"),
                    0,
                    "its text isn't in the index either"
                );
            }
        }
    }

    /// The other way round: the copy was revoked, and the message that stays
    /// has its text. As with any revoke, the row keeps the text and only the
    /// flag hides it.
    #[test]
    fn merge_hides_a_message_that_only_the_copy_knows_is_revoked() {
        for no_text in [None, Some(String::new())] {
            let (kept, copy) = two_copies();
            let kept = Message {
                body: Some("the secret plan".to_owned()),
                ..kept
            };
            let copy = Message {
                body: no_text,
                revoked: true,
                ..copy
            };
            let (person, left) = merge_copies(&kept, &copy);
            assert_eq!(
                left,
                Message {
                    revoked: true,
                    ..kept
                }
            );
            let read = ReadConn::new(&person.conn);
            assert_eq!(support::search_pks(&read, "secret"), []);
        }
    }

    /// R4: queued sends and label links move to the survivor. A label both
    /// chats have stays one link.
    #[test]
    fn merge_moves_outbox_rows_and_label_links() {
        let person = Person::new("merge-outbox");
        let survivor = person
            .store_chat(&support::chat(&person.key, &person.pn, 10))
            .get();
        let other = person
            .store_chat(&support::chat(&person.key, &person.lid, 10))
            .get();
        let server = person.key.server.to_string();
        for (pk, id) in [(1, "1"), (2, "2"), (3, "3")] {
            person.run(
                "INSERT INTO labels (pk, server_id, session, id) VALUES (?1, ?2, 'default', ?3)",
                rusqlite::params![pk, server, id],
            );
        }
        for (chat, label) in [(survivor, 1), (survivor, 2), (other, 2), (other, 3)] {
            person.run(
                "INSERT INTO chat_labels (chat_pk, label_pk) VALUES (?1, ?2)",
                [chat, label],
            );
        }
        let group = "120363000000000002@g.us".to_owned();
        for (temp_id, chat) in [
            ("tmp-1", person.pn.to_string()),
            ("tmp-2", person.lid.to_string()),
            ("tmp-3", group.clone()),
        ] {
            person.run(
                "INSERT INTO outbox (temp_id, server_id, session, chat_id, kind, payload_json, \
                 state, created_at) VALUES (?1, ?2, 'default', ?3, 'text', '{}', 'queued', 1)",
                rusqlite::params![temp_id, server, chat],
            );
        }

        person.merge().expect("merged");

        let links: Vec<(i64, i64)> = person
            .conn
            .prepare("SELECT chat_pk, label_pk FROM chat_labels ORDER BY 1, 2")
            .expect("prepares")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        assert_eq!(links, [(survivor, 1), (survivor, 2), (survivor, 3)]);
        let outbox: Vec<(String, String)> = person
            .conn
            .prepare("SELECT temp_id, chat_id FROM outbox ORDER BY pk")
            .expect("prepares")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let pn = person.pn.to_string();
        assert_eq!(
            outbox,
            [("tmp-1", pn.clone()), ("tmp-2", pn), ("tmp-3", group)]
                .map(|(temp_id, chat)| (temp_id.to_owned(), chat))
        );
    }

    /// Design notes of #66, rekeying: without a chat under the phone id, the
    /// `@lid` row itself becomes that chat and keeps its row id.
    #[test]
    fn merge_without_a_survivor_rekeys_the_chat() {
        let person = Person::new("merge-rekey");
        let message = person.store(&person.lid, "AAAA", 10, "one");
        let lid_only = Chat {
            name: Some("Alex".to_owned()),
            avatar_media: Some("hash".to_owned()),
            last_msg_pk: Some(message),
            unread: 2,
            unread_mentions: 1,
            archived: true,
            pinned: true,
            muted_until: Some(99),
            draft: Some("half a thought".to_owned()),
            raw_json: Some("{}".to_owned()),
            ..support::chat(&person.key, &person.lid, 10)
        };
        let pk = person.store_chat(&lid_only);
        let expected = StoredChat {
            pk,
            chat: Chat {
                chat_id: person.pn.clone(),
                ..lid_only
            },
        };
        assert_eq!(
            person.merge(),
            Some(Merged::RowRemoved {
                survivor: expected.clone()
            })
        );
        assert_eq!(person.chat(&person.pn), Some(expected));
        assert_eq!(person.chat(&person.lid), None);
        let kind: String = person
            .conn
            .query_row("SELECT kind FROM chats", [], |row| row.get(0))
            .expect("reads");
        assert_eq!(kind, "contact");
        assert_eq!(bare_ids(&person.thread(&person.pn)), ["AAAA"]);
    }

    /// The columns R4 doesn't name: nothing the user set on either chat is
    /// lost, and a thread visible before the merge stays visible.
    #[test]
    fn merge_keeps_both_chats_local_settings() {
        let bare = |person: &Person, id: &ChatId| support::chat(&person.key, id, 10);
        let person = Person::new("merge-settings");
        person.store_chat(&Chat {
            archived: true,
            muted_until: Some(100),
            ..bare(&person, &person.pn)
        });
        person.store_chat(&Chat {
            name: Some("From the LID".to_owned()),
            avatar_media: Some("lid-hash".to_owned()),
            pinned: true,
            muted_until: Some(200),
            draft: Some("typed in the LID thread".to_owned()),
            raw_json: Some("{}".to_owned()),
            ..bare(&person, &person.lid)
        });
        let chat = person.merge_rows().chat;
        assert_eq!(
            chat,
            Chat {
                name: Some("From the LID".to_owned()),
                avatar_media: Some("lid-hash".to_owned()),
                archived: false,
                pinned: true,
                muted_until: Some(200),
                draft: Some("typed in the LID thread".to_owned()),
                raw_json: Some("{}".to_owned()),
                ..bare(&person, &person.pn)
            }
        );

        let person = Person::new("merge-settings-both");
        for (id, text) in [(&person.pn, "pn"), (&person.lid, "lid")] {
            person.store_chat(&Chat {
                name: Some(text.to_owned()),
                avatar_media: Some(text.to_owned()),
                archived: true,
                draft: Some(text.to_owned()),
                raw_json: Some(text.to_owned()),
                ..bare(&person, id)
            });
        }
        let chat = person.merge_rows().chat;
        assert!(chat.archived, "both were archived");
        assert!(!chat.pinned);
        assert_eq!(chat.muted_until, None);
        for value in [chat.name, chat.avatar_media, chat.draft, chat.raw_json] {
            assert_eq!(value.as_deref(), Some("pn"), "the survivor's own value");
        }
    }

    /// Without a chat row for the other id there is nothing to remove, but
    /// messages filed under it still move. That changes the thread and the
    /// row of the phone id (spec M3-03b, R1, R2). A merge that changes
    /// nothing says so (R3).
    #[test]
    fn merge_without_the_other_chat_row_still_moves_its_messages() {
        let person = Person::new("merge-no-row");
        assert_eq!(person.merge(), None, "nothing stored at all");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store(&person.pn, "AAAA", 10, "one");
        assert_eq!(person.merge(), None, "nothing under the @lid");
        person.store(&person.lid, "BBBB", 20, "two");

        let merged = person.merge();

        assert_eq!(bare_ids(&person.thread(&person.pn)), ["AAAA", "BBBB"]);
        let survivor = person.chat(&person.pn).expect("stays");
        assert_eq!(survivor.chat.last_ts, 20);
        assert_eq!(
            merged,
            Some(Merged::ThreadChanged {
                survivor: Some(survivor)
            })
        );
        assert_eq!(person.merge(), None, "nothing left to move");
    }

    /// Spec M3-03b, R2: neither id has a chat row, and messages still move.
    #[test]
    fn merge_without_any_chat_row_still_says_the_thread_changed() {
        let person = Person::new("merge-no-rows");
        person.store(&person.lid, "AAAA", 10, "one");
        assert_eq!(
            person.merge(),
            Some(Merged::ThreadChanged { survivor: None })
        );
        assert_eq!(bare_ids(&person.thread(&person.pn)), ["AAAA"]);
        assert_eq!(person.count("SELECT count(*) FROM chats"), 0);
    }

    /// Spec M3-03b, R2 (AC3): the `@lid` has no row and no message moves,
    /// but its copy of a message the thread has is folded into it. Here the
    /// copy has the text the placeholder lacked.
    #[test]
    fn merge_of_a_copy_without_a_chat_row_says_the_thread_changed() {
        let person = Person::new("merge-copy-no-row");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        let placeholder = Message {
            body: None,
            ..support::message(&person.key, &person.pn, "AAAA", 10)
        };
        let kept = person.store_message(&placeholder);
        person.store(&person.lid, "AAAA", 10, "the text");

        let merged = person.merge();

        let thread = person.thread(&person.pn);
        assert_eq!(thread.len(), 1);
        assert_eq!(thread[0].pk, kept);
        assert_eq!(thread[0].message.body.as_deref(), Some("the text"));
        let survivor = person.chat(&person.pn);
        assert!(survivor.is_some());
        assert_eq!(merged, Some(Merged::ThreadChanged { survivor }));
    }

    /// Merging a chat into itself must not count its messages as duplicates
    /// of themselves and drop them.
    #[test]
    fn merging_a_chat_into_itself_changes_nothing() {
        let person = Person::new("merge-self");
        let chat = Chat {
            unread: 2,
            ..support::chat(&person.key, &person.pn, 10)
        };
        person.store_chat(&chat);
        person.store(&person.pn, "AAAA", 10, "one");
        let merged = merge_into(&person.write(), &person.key, &person.pn, &person.pn);
        assert_eq!(merged.expect("merges"), None);
        assert_eq!(person.chat(&person.pn).expect("stays").chat, chat);
        assert_eq!(bare_ids(&person.thread(&person.pn)), ["AAAA"]);
    }

    /// The same two ids in another session are another inbox: only the
    /// session that learned the pair merges.
    #[test]
    fn merge_touches_one_session_and_one_person() {
        let person = Person::new("merge-scope");
        let work = support::session_key(person.key.server, "work");
        crate::repo::sessions::upsert(&person.write(), &support::session(work.clone()))
            .expect("stores the session");
        let stranger = support::lid("100000000000777");
        for (key, id) in [
            (&person.key, &person.pn),
            (&person.key, &person.lid),
            (&person.key, &stranger),
            (&work, &person.pn),
            (&work, &person.lid),
        ] {
            person.store_chat(&support::chat(key, id, 10));
            person.store_message(&support::message(key, id, "AAAA", 10));
        }
        person.merge().expect("merged");
        let rows: Vec<(String, String)> = person
            .conn
            .prepare("SELECT session, chat_id FROM chats ORDER BY 1, 2")
            .expect("prepares")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let expected = [
            ("default", &stranger),
            ("default", &person.pn),
            ("work", &person.lid),
            ("work", &person.pn),
        ]
        .map(|(session, id)| (session.to_owned(), id.to_string()));
        assert_eq!(rows, expected);
        let messages: Vec<(String, String)> = person
            .conn
            .prepare("SELECT session, chat_id FROM messages ORDER BY 1, 2")
            .expect("prepares")
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        assert_eq!(messages, expected);
    }

    /// Search finds each message of the merged thread once, in the surviving
    /// chat: moved ones too, a dropped copy not any more, and an edit only
    /// the copy had by its new text.
    #[test]
    fn merge_keeps_the_search_index_right() {
        let person = Person::new("merge-search");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store_chat(&support::chat(&person.key, &person.lid, 20));
        let kept = person.store(&person.pn, "AAAA", 10, "hello at nine");
        person.store_message(&Message {
            edited_at: Some(15),
            ..support::message_with_body(&person.key, &person.lid, "AAAA", 10, "hello at ten")
        });
        let moved = person.store(&person.lid, "BBBB", 20, "hello again");
        person.merge().expect("merged");

        let read = ReadConn::new(&person.conn);
        assert_eq!(support::search_pks(&read, "hello"), [moved, kept]);
        assert_eq!(support::search_pks(&read, "ten"), [kept]);
        assert_eq!(support::search_pks(&read, "nine"), []);
        assert_eq!(support::search_pks(&read, "alex"), [moved, kept]);
        let in_chat = |chat: &ChatId| {
            let query = SearchQuery {
                chat: Some(chat.clone()),
                ..SearchQuery::new("hello", 10)
            };
            search::search(&read, &query).expect("searches").items.len()
        };
        assert_eq!((in_chat(&person.pn), in_chat(&person.lid)), (2, 0));
        assert_eq!(person.count("SELECT count(*) FROM message_search"), 2);
        support::fts_integrity_check(&person.conn);
    }

    /// Only the dropped copy was indexed with a sender name: the name moves
    /// with it, and a message that was never indexed stays that way.
    #[test]
    fn merge_keeps_the_sender_name_only_the_copy_had() {
        let person = Person::new("merge-sender");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store_chat(&support::chat(&person.key, &person.lid, 10));
        let store = |id: &ChatId, bare: &str, sender: Option<&str>| {
            let message = support::message(&person.key, id, bare, 10);
            support::store_and_index(&person.write(), &message, sender).expect("stores")
        };
        let kept = store(&person.pn, "AAAA", None);
        store(&person.lid, "AAAA", Some("Alex"));
        for id in [&person.pn, &person.lid] {
            let message = support::message(&person.key, id, "BBBB", 10);
            messages::upsert(&person.write(), &message).expect("stores, not indexed");
        }
        person.merge().expect("merged");
        let read = ReadConn::new(&person.conn);
        assert_eq!(support::search_pks(&read, "alex"), [kept]);
        assert_eq!(person.count("SELECT count(*) FROM message_search"), 1);
        support::fts_integrity_check(&person.conn);
    }

    /// A merge reads the two threads through their indexes, so the writer is
    /// never held up by a scan of every message.
    #[test]
    fn merge_queries_use_their_indexes() {
        const CHAT: &str =
            "USING INDEX messages_by_chat_order (server_id=? AND session=? AND chat_id=?)";
        const IN_CHAT: &str =
            "USING COVERING INDEX messages_by_chat_order (server_id=? AND session=? AND chat_id=?)";
        let dir = TempDir::new("merge-plans");
        let conn = support::migrated_conn(&dir);
        for (sql, expected) in [
            (
                DUPLICATES,
                format!(
                    "SEARCH dropped {CHAT}\nSEARCH kept USING INDEX messages_by_short_id \
                     (server_id=? AND session=? AND short_id=?)\nUSE TEMP B-TREE FOR GROUP BY"
                ),
            ),
            (MOVE_MESSAGES, format!("SEARCH messages {CHAT}")),
            (
                MOVE_OUTBOX,
                "SEARCH outbox USING INDEX outbox_by_session (server_id=? AND session=?)"
                    .to_owned(),
            ),
            (
                REFILE_REACTIONS,
                format!(
                    "SEARCH messages {IN_CHAT}\nSEARCH other USING INDEX \
                     sqlite_autoindex_reactions_1 (message_pk=? AND sender_id=?)"
                ),
            ),
            (
                DELETE_REACTIONS,
                format!(
                    "SEARCH reactions USING COVERING INDEX sqlite_autoindex_reactions_1 \
                     (message_pk=? AND sender_id=?)\nLIST SUBQUERY 1\nSEARCH messages {IN_CHAT}"
                ),
            ),
            (
                RECEIPTS_IN_CHAT,
                format!(
                    "SEARCH messages {IN_CHAT}\nSEARCH other USING INDEX \
                     sqlite_autoindex_receipts_1 (message_pk=? AND participant=?)"
                ),
            ),
            (
                DELETE_RECEIPTS,
                format!(
                    "SEARCH receipts USING COVERING INDEX sqlite_autoindex_receipts_1 \
                     (message_pk=? AND participant=?)\nLIST SUBQUERY 1\nSEARCH messages {IN_CHAT}"
                ),
            ),
        ] {
            assert_eq!(support::query_plan(&conn, sql), expected);
        }
    }

    /// R4: one write transaction. When the operation fails after the merge,
    /// both chats are as they were.
    #[tokio::test]
    async fn a_failed_operation_leaves_both_chats_untouched() {
        let dir = TempDir::new("merge-atomic");
        let store = Store::open(dir.path()).await.expect("opens");
        let (pn, lid) = (support::chat_id(PN), support::lid(LID));
        let ids = [pn.clone(), lid.clone()];
        let key = store
            .write(move |conn| {
                let key = support::seed_session_in(conn)?;
                for id in &ids {
                    chats::upsert(conn, &support::chat(&key, id, 10))?;
                    support::store_and_index(conn, &support::message(&key, id, "AAAA", 10), None)?;
                }
                Ok(key)
            })
            .await
            .expect("seeds");
        let (session, from, into) = (key.clone(), lid.clone(), pn.clone());
        let error = store
            .write(move |conn| {
                assert!(merge_into(conn, &session, &from, &into)?.is_some());
                Err::<(), _>(StoreError::NotFound)
            })
            .await
            .expect_err("fails after the merge");
        assert!(matches!(error, StoreError::NotFound), "{error:?}");
        let counts = store
            .read(move |conn| {
                let mut counts = Vec::new();
                for id in [&pn, &lid] {
                    let rows = messages::find_by_short_id(conn, &key, "AAAA")?;
                    let filed = rows.iter().filter(|m| m.message.chat_id == *id).count();
                    counts.push((chats::get(conn, &key, id)?.is_some(), filed));
                }
                Ok(counts)
            })
            .await
            .expect("reads");
        assert_eq!(counts, [(true, 1), (true, 1)]);
    }
}
