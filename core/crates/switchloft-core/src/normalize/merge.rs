//! Learning pairs and merging the threads they link (spec R2, R4, R5). Both
//! functions here run inside a store operation.

use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::{self, Merged, StoredChat};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::{ReadConn, StoreError, WriteConn};
use waha_types::{ChatId, SessionKey};

use super::AliasSource;
use crate::events::{ChatRef, UiEvent};

/// What learning a pair changed in the person's threads.
///
/// **Privacy:** it holds phone numbers and names. Never log its `Debug`
/// output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    /// Two threads of one person became one, or a thread moved from the
    /// person's `@lid` to their phone id: the chat row of the `@lid` is
    /// gone.
    ChatMerged {
        /// The chat that is gone.
        removed: ChatRef,
        /// The chat everything is in now, as it is stored.
        survivor: StoredChat,
    },
    /// The `@lid` had no chat row, but the merge changed the thread of the
    /// phone id (spec M3-03b): messages filed under the `@lid` moved into
    /// it, copies were folded into its messages, or the person's reactions
    /// or receipts in it were filed under the phone id.
    ThreadChanged {
        /// The chat of the phone id.
        chat: ChatRef,
        /// Its row as it is stored, when it has one.
        survivor: Option<StoredChat>,
    },
}

impl MergeOutcome {
    /// What the UI hears about it (R5; spec M3-03b, R1, R2).
    pub(super) fn events(&self) -> Vec<UiEvent> {
        match self {
            Self::ChatMerged { removed, survivor } => vec![
                UiEvent::ChatRemoved {
                    chat: removed.clone(),
                    merged_into: Some(ChatRef {
                        session: survivor.chat.session.clone(),
                        chat_id: survivor.chat.chat_id.clone(),
                    }),
                },
                UiEvent::ChatsUpsert {
                    chats: vec![survivor.clone()],
                },
            ],
            Self::ThreadChanged { chat, survivor } => {
                let row = survivor.iter().map(|survivor| UiEvent::ChatsUpsert {
                    chats: vec![survivor.clone()],
                });
                let thread = UiEvent::ThreadChanged { chat: chat.clone() };
                row.chain([thread]).collect()
            }
        }
    }
}

/// The pairs worth a write: those the store doesn't have, or has while a
/// thread is still filed under the `@lid`. Pairs that contradict the
/// session's own account are left out.
///
/// A session that was deleted, and that nothing has brought back since,
/// learns none (spec M2-03b, R1): what named them came late. [`learn`]
/// checks this again in its write.
pub(super) fn news(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    pairs: &[(ChatId, ChatId)],
    source: AliasSource,
) -> Result<Vec<(ChatId, ChatId)>, StoreError> {
    if sessions::is_deleted(conn, session)? {
        return Ok(Vec::new());
    }
    let mut news = Vec::new();
    for (lid, pn) in pairs {
        let settled = aliases::canonical(conn, session, lid)? == *pn
            && chats::get(conn, session, lid)?.is_none();
        if !settled {
            news.push((lid.clone(), pn.clone()));
        }
    }
    if source != AliasSource::Me
        && !news.is_empty()
        && let Some(account) = sessions::get(conn, session)?
    {
        news.retain(|(lid, pn)| !contradicts(&account, lid, pn));
    }
    Ok(news)
}

/// Whether only one id of the pair is the account's own, so the pair would
/// make someone else the account itself.
fn contradicts(account: &Session, lid: &ChatId, pn: &ChatId) -> bool {
    (account.me_lid.as_ref() == Some(lid)) != (account.me_id.as_ref() == Some(pn))
}

/// Stores the pairs that are still news and merges the threads they link.
pub(super) fn learn(
    conn: &WriteConn<'_>,
    session: &SessionKey,
    pairs: &[(ChatId, ChatId)],
    source: AliasSource,
) -> Result<Vec<MergeOutcome>, StoreError> {
    let mut outcomes = Vec::new();
    for (lid, pn) in news(conn, session, pairs, source)? {
        aliases::upsert(conn, session, &lid, &pn)?;
        let outcome = match chats::merge_into(conn, session, &lid, &pn)? {
            None => continue,
            Some(Merged::RowRemoved { survivor }) => MergeOutcome::ChatMerged {
                removed: ChatRef {
                    session: session.clone(),
                    chat_id: lid,
                },
                survivor,
            },
            Some(Merged::ThreadChanged { survivor }) => MergeOutcome::ThreadChanged {
                chat: ChatRef {
                    session: session.clone(),
                    chat_id: pn,
                },
                survivor,
            },
        };
        outcomes.push(outcome);
    }
    Ok(outcomes)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use switchloft_store::Store;
    use switchloft_store::repo::chats::Chat;
    use switchloft_store::repo::servers::{self, Server};
    use waha_types::{Engine, ServerId, SessionStatus, Tier};

    use super::*;

    /// A folder under the system temp folder, removed on drop. Removal
    /// errors are ignored: on Windows the store can hold the files for a
    /// moment after it is dropped.
    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn id(text: &str) -> ChatId {
        ChatId::parse(text).expect("a valid chat id")
    }

    /// The account, as the session row has it once `me` came in.
    fn account(key: SessionKey) -> Session {
        Session {
            key,
            status: SessionStatus::Working,
            status_data_json: None,
            status_at: None,
            me_id: Some(id("15550001111@c.us")),
            me_lid: None,
            me_pushname: None,
            metadata_json: None,
            config_json: None,
            config_hash: None,
            color: None,
            last_activity_at: None,
            me_jid: None,
            assigned_worker: None,
            me_restrictions_json: None,
        }
    }

    /// The pairs are checked before the write waits for its turn, and what
    /// they are checked against can change until then. Here the account is
    /// stored in between, and the pair would pour a stranger's thread into
    /// the chat with oneself. So the write checks again.
    #[tokio::test]
    async fn a_pair_that_became_wrong_before_the_write_is_not_learned() {
        let session = SessionKey {
            server: ServerId::new(),
            name: "default".to_owned(),
        };
        let name = format!("switchloft-core-merge-{}", session.server);
        let dir = TempDir(std::env::temp_dir().join(name));
        std::fs::create_dir_all(&dir.0).expect("creates the temp folder");
        let store = Store::open(&dir.0).await.expect("opens");
        let stranger = id("100000000000077@lid");
        let pairs = vec![(stranger.clone(), id("15550001111@c.us"))];

        let (key, chat_id) = (session.clone(), stranger.clone());
        store
            .write(move |conn| {
                servers::insert(
                    conn,
                    &Server {
                        id: key.server,
                        name: "Test".to_owned(),
                        base_url: "http://localhost:3000".to_owned(),
                        engine: Engine::Gows,
                        version: None,
                        tier: Tier::Core,
                        worker_id: None,
                        key_ref: None,
                        key_scope: None,
                        tls_mode: None,
                        insecure_http: false,
                        ssh_profile_id: None,
                        last_seen_at: None,
                    },
                )?;
                chats::upsert(
                    conn,
                    &Chat {
                        session: key,
                        chat_id,
                        name: None,
                        avatar_media: None,
                        last_msg_pk: None,
                        last_ts: 0,
                        unread: 0,
                        unread_mentions: 0,
                        archived: false,
                        pinned: false,
                        muted_until: None,
                        draft: None,
                        raw_json: None,
                    },
                )
            })
            .await
            .expect("stores the stranger's chat");

        let key = session.clone();
        let checked = store
            .read(move |conn| news(conn, &key, &pairs, AliasSource::LidLookup))
            .await
            .expect("checks");
        assert_eq!(checked.len(), 1, "nothing speaks against it yet");
        let row = account(session.clone());
        store
            .write(move |conn| sessions::upsert(conn, &row))
            .await
            .expect("stores the account");
        let key = session.clone();
        let outcomes = store
            .write(move |conn| learn(conn, &key, &checked, AliasSource::LidLookup))
            .await
            .expect("checks again");

        assert_eq!(outcomes, []);
        let (canonical, chat) = store
            .read(move |conn| {
                Ok((
                    aliases::canonical(conn, &session, &stranger)?,
                    chats::get(conn, &session, &stranger)?,
                ))
            })
            .await
            .expect("reads");
        assert_eq!(canonical, id("100000000000077@lid"));
        assert!(chat.is_some(), "the stranger keeps their chat");
    }

    /// Spec M2-03b, R1 and R2: a pair that was checked before a Delete of
    /// the session and is written after it is not learned. The write checks
    /// again, and a deleted session learns no pair that came for it late.
    #[tokio::test]
    async fn a_pair_of_a_session_deleted_before_the_write_is_not_learned() {
        let session = SessionKey {
            server: ServerId::new(),
            name: "default".to_owned(),
        };
        let name = format!("switchloft-core-merge-deleted-{}", session.server);
        let dir = TempDir(std::env::temp_dir().join(name));
        std::fs::create_dir_all(&dir.0).expect("creates the temp folder");
        let store = Store::open(&dir.0).await.expect("opens");
        let server = Server {
            id: session.server,
            name: "Test".to_owned(),
            base_url: "http://localhost:3000".to_owned(),
            engine: Engine::Gows,
            version: None,
            tier: Tier::Core,
            worker_id: None,
            key_ref: None,
            key_scope: None,
            tls_mode: None,
            insecure_http: false,
            ssh_profile_id: None,
            last_seen_at: None,
        };
        store
            .write(move |conn| servers::insert(conn, &server))
            .await
            .expect("stores the server");
        let lid = id("100000000000022@lid");
        let pairs = vec![(lid.clone(), id("15550002222@c.us"))];

        let key = session.clone();
        let checked = store
            .read(move |conn| news(conn, &key, &pairs, AliasSource::Payload))
            .await
            .expect("checks");
        assert_eq!(checked.len(), 1, "the session is there yet");
        let key = session.clone();
        store
            .write(move |conn| sessions::mark_deleted(conn, &key, 1))
            .await
            .expect("deletes the session");
        let key = session.clone();
        let outcomes = store
            .write(move |conn| learn(conn, &key, &checked, AliasSource::Payload))
            .await
            .expect("checks again");

        assert_eq!(outcomes, []);
        let canonical = store
            .read(move |conn| aliases::canonical(conn, &session, &lid))
            .await
            .expect("reads");
        assert_eq!(canonical, id("100000000000022@lid"), "nothing learned");
    }
}
