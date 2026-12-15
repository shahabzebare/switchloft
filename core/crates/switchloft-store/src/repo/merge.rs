//! Merging two chats of one person (spec M3-03, R4).

use waha_types::{ChatId, SessionKey};

use crate::repo::chats::StoredChat;
use crate::{StoreError, WriteConn};

/// Moves everything filed under `from` to `into`, the canonical chat of the
/// same person, and deletes the row of `from`. Returns the chat that is left,
/// or `None` when there was no row for `from`.
pub fn merge_into(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    from: &ChatId,
    into: &ChatId,
) -> Result<Option<StoredChat>, StoreError> {
    let _ = (conn, session, from, into);
    Ok(None)
}

#[cfg(test)]
mod tests {
    use rusqlite::{Connection, Params};
    use waha_types::{Ack, MessageId};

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

        fn merge(&self) -> Option<StoredChat> {
            merge_into(&self.write(), &self.key, &self.lid, &self.pn).expect("merges")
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

        let survivor = person.merge().expect("there was a chat to merge");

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

            let chat = person.merge().expect("merged").chat;
            assert_eq!((chat.unread, chat.unread_mentions), (7, 3));
            assert_eq!(chat.last_ts, 60);
            assert_eq!(chat.last_msg_pk, Some(shared), "lid newer: {lid_is_newer}");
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
        let chat = person.merge().expect("merged").chat;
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
        let kept = person.store(&person.pn, "AAAA", 10, "one").get();
        let dropped = person.store(&person.lid, "AAAA", 10, "one").get();
        let alone = person.store(&person.lid, "BBBB", 20, "two").get();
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
            person.run(
                "INSERT INTO reactions (message_pk, sender_id, emoji, ts) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![message, sender, emoji, ts],
            );
        }
        for (message, participant, ack, ts) in [
            (kept, pn.as_str(), 2, 10),
            (dropped, lid.as_str(), 3, 20),
            (kept, "other@c.us", 4, 30),
            (dropped, "other@c.us", 3, 40),
            (dropped, "third@c.us", 2, 50),
        ] {
            person.run(
                "INSERT INTO receipts (message_pk, participant, ack, ts) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![message, participant, ack, ts],
            );
        }

        person.merge().expect("merged");

        let reactions: Vec<(i64, String, String, Option<i64>)> = person
            .conn
            .prepare("SELECT message_pk, sender_id, emoji, ts FROM reactions ORDER BY 1, 2")
            .expect("prepares")
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        let reaction =
            |pk, sender: &str, emoji: &str, ts| (pk, sender.to_owned(), emoji.to_owned(), ts);
        assert_eq!(
            reactions,
            [
                reaction(kept, &pn, "new", Some(200)),
                reaction(kept, "me@c.us", "stays", Some(300)),
                reaction(kept, "third@c.us", "moves", None),
                reaction(alone, "me@c.us", "untouched", Some(1)),
            ]
        );
        let receipts: Vec<(i64, String, i64, i64)> = person
            .conn
            .prepare("SELECT message_pk, participant, ack, ts FROM receipts ORDER BY 1, 2")
            .expect("prepares")
            .query_map([], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
            })
            .expect("queries")
            .collect::<Result<_, _>>()
            .expect("reads");
        assert_eq!(
            receipts,
            [
                (kept, pn, 3, 20),
                (kept, "other@c.us".to_owned(), 4, 30),
                (kept, "third@c.us".to_owned(), 2, 50),
            ]
        );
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
            [messages::StoredMessage { pk, message: kept }]
        );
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
        assert_eq!(person.merge(), Some(expected.clone()));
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
        let chat = person.merge().expect("merged").chat;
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
        let chat = person.merge().expect("merged").chat;
        assert!(chat.archived, "both were archived");
        assert!(!chat.pinned);
        assert_eq!(chat.muted_until, None);
        for value in [chat.name, chat.avatar_media, chat.draft, chat.raw_json] {
            assert_eq!(value.as_deref(), Some("pn"), "the survivor's own value");
        }
    }

    /// Without a chat row for the other id there is nothing to remove, but
    /// messages filed under it still move.
    #[test]
    fn merge_without_the_other_chat_row_only_moves_its_messages() {
        let person = Person::new("merge-no-row");
        assert_eq!(person.merge(), None, "nothing stored at all");
        person.store_chat(&support::chat(&person.key, &person.pn, 10));
        person.store(&person.lid, "AAAA", 10, "one");
        assert_eq!(person.merge(), None);
        assert_eq!(bare_ids(&person.thread(&person.pn)), ["AAAA"]);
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
