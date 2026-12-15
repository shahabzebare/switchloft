//! Learning pairs and merging the threads they link (spec R2, R4, R5). Both
//! functions here run inside a store operation.

use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::{self, StoredChat};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::{ReadConn, StoreError, WriteConn};
use waha_types::{ChatId, SessionKey};

use super::AliasSource;
use crate::events::{ChatRef, UiEvent};

/// Two threads of one person that became one, or a thread that moved from
/// the person's `@lid` to their phone id.
///
/// **Privacy:** it holds phone numbers and names. Never log its `Debug`
/// output at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MergeOutcome {
    /// The chat that is gone.
    pub removed: ChatRef,
    /// The chat everything is in now, as it is stored.
    pub survivor: StoredChat,
}

impl MergeOutcome {
    /// What the UI hears about it (R5).
    pub(super) fn events(&self) -> [UiEvent; 2] {
        let survivor = &self.survivor.chat;
        [
            UiEvent::ChatRemoved {
                chat: self.removed.clone(),
                merged_into: Some(ChatRef {
                    session: survivor.session.clone(),
                    chat_id: survivor.chat_id.clone(),
                }),
            },
            UiEvent::ChatsUpsert {
                chats: vec![self.survivor.clone()],
            },
        ]
    }
}

/// The pairs worth a write: those the store doesn't have, or has while a
/// thread is still filed under the `@lid`. Pairs that contradict the
/// session's own account are left out.
pub(super) fn news(
    conn: &ReadConn<'_>,
    session: &SessionKey,
    pairs: &[(ChatId, ChatId)],
    source: AliasSource,
) -> Result<Vec<(ChatId, ChatId)>, StoreError> {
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
        if let Some(survivor) = chats::merge_into(conn, session, &lid, &pn)? {
            let removed = ChatRef {
                session: session.clone(),
                chat_id: lid,
            };
            outcomes.push(MergeOutcome { removed, survivor });
        }
    }
    Ok(outcomes)
}
