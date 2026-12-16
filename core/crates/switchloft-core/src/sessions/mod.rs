//! The sessions of each server, kept the way the server has them (spec
//! M1-15; Plan §4.9 `sessions`, §6.1, §6.7).
//!
//! - After every connect the server is asked once for its sessions, and the
//!   `sessions` table is made to match ([`resync`]). A lost socket can have
//!   missed anything: `/ws` has no replay (research receiving §9).
//! - In between, events keep the table up to date: `session.status` changes a
//!   session's status, and the account (`me`) on any event changes the
//!   account ([`status`]).
//!
//! Nothing here asks WAHA on a timer (R10).
//!
//! [`LiveSessions`] does this for one socket. The task behind the socket in
//! [`servers`](crate::servers) owns it, and hands it every connect and event
//! in order.

mod resync;
mod status;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::{ReadConn, StoreError, WriteConn};
use waha_types::{
    ChatId, MeInfo, MessageCapping, ReachoutTimelock, ServerId, SessionKey, SessionStatus,
    StatusData,
};

use tokio::task::{JoinError, JoinSet};
use tracing::Instrument;
use waha_api::{ApiError, SessionInfo, WahaClient};
use waha_ws::{Envelope, Event};

use crate::events::{Changes, SessionView, UiEvent};
use crate::normalize::{AliasSource, Normalizer, lid_pair};
use crate::servers::KeyScope;
use status::StatusReport;

pub(crate) use resync::reconcile;

/// How many session colors there are: indigo, magenta, orange, ocean, violet
/// and olive, in the order of `brand/README.md`.
const COLORS: u8 = 6;

/// How many statuses may wait for a resync. With more, the socket waits too.
const MAX_WAITING: usize = waha_ws::OUTPUT_CAPACITY;

/// What the request for the sessions came back with.
pub(crate) type Listed = Result<Result<Vec<SessionInfo>, ApiError>, JoinError>;

/// Keeps the sessions of one server up to date, for one socket.
pub(crate) struct LiveSessions {
    server: ServerId,
    scope: KeyScope,
    client: WahaClient,
    changes: Changes,
    normalizer: Normalizer,
    /// The request of the resync in flight, in a task of its own, so that the
    /// socket is read in the meantime. At most one.
    request: JoinSet<Result<Vec<SessionInfo>, ApiError>>,
    /// The statuses that came since it was sent, in order (R2).
    waiting: Vec<StatusReport>,
    /// The account each session's events have named since the last connect.
    /// Almost every event repeats it, and only a change is worth a write.
    accounts: HashMap<String, Account>,
    /// Whether the server has more or fewer sessions than when somebody last
    /// asked ([`LiveSessions::take_new_count`]).
    has_new_count: bool,
}

impl LiveSessions {
    pub(crate) fn new(
        server: ServerId,
        scope: KeyScope,
        client: WahaClient,
        changes: Changes,
        normalizer: Normalizer,
    ) -> Self {
        Self {
            server,
            scope,
            client,
            changes,
            normalizer,
            request: JoinSet::new(),
            waiting: Vec::new(),
            accounts: HashMap::new(),
            has_new_count: false,
        }
    }

    /// Asks the server for its sessions, once: the socket has just opened
    /// (R1). [`LiveSessions::listed`] has the answer.
    pub(crate) async fn start_resync(&mut self) {
        // An answer that is still on its way is out of date. What waits for it
        // came on the last socket, so it is older than the new answer.
        self.request = JoinSet::new();
        let waiting = std::mem::take(&mut self.waiting);
        self.store_said(waiting, Vec::new()).await;
        self.accounts.clear();
        let (client, scope) = (self.client.clone(), self.scope.clone());
        let request = async move {
            match scope {
                KeyScope::Admin => client.list_sessions(false).await,
                KeyScope::Session(name) => {
                    let session = client.get_session(&name, false).await?;
                    Ok(vec![session])
                }
            }
        };
        let span = tracing::info_span!("resync", server = %self.server);
        self.request.spawn(request.instrument(span));
    }

    /// The answer to the request in flight. Never, when there is none.
    ///
    /// Cancel safe: an answer that isn't taken is there the next time.
    pub(crate) async fn listed(&mut self) -> Listed {
        match self.request.join_next().await {
            Some(listed) => listed,
            None => std::future::pending().await,
        }
    }

    /// Stores the answer, then what events have said since the request was
    /// sent, which is newer (R2).
    ///
    /// Without a whole answer nothing is deleted or changed. The next connect
    /// asks again: there is no timer that would (R10).
    pub(crate) async fn finish_resync(&mut self, listed: Listed) {
        let server = self.server;
        match listed {
            Ok(Ok(listed)) => self.store_list(listed).await,
            Ok(Err(error)) => {
                tracing::warn!(%server, %error, "the sessions were not resynced");
            }
            Err(_) => tracing::error!(%server, "a resync panicked"),
        }
        let waiting = std::mem::take(&mut self.waiting);
        let accounts = self.accounts.iter();
        let accounts = accounts.map(|(name, account)| (self.key(name.clone()), account.clone()));
        self.store_said(waiting, accounts.collect()).await;
    }

    /// Whether the number of the server's sessions has changed since the last
    /// call.
    pub(crate) fn take_new_count(&mut self) -> bool {
        std::mem::take(&mut self.has_new_count)
    }

    /// Whether another event can be handled. If not, finish the resync first.
    pub(crate) fn has_room(&self) -> bool {
        self.waiting.len() < MAX_WAITING
    }

    /// Stores what an event says about its session.
    pub(crate) async fn on_event(&mut self, envelope: &Envelope) {
        let key = self.key(envelope.session.clone());
        let me = envelope.me.as_ref();
        if let Some(account) = me.and_then(Account::of)
            && self.accounts.get(&key.name) != Some(&account)
            && self
                .store_said(Vec::new(), vec![(key.clone(), account.clone())])
                .await
        {
            self.learn_pair(&key, &account).await;
            self.accounts.insert(key.name.clone(), account);
        }
        if let Event::SessionStatus(body) = &envelope.payload {
            let report = StatusReport::new(key, envelope.timestamp, body, me);
            if self.request.is_empty() {
                self.store_said(vec![report], Vec::new()).await;
            } else {
                self.waiting.push(report);
            }
        }
    }

    fn key(&self, name: String) -> SessionKey {
        SessionKey {
            server: self.server,
            name,
        }
    }

    /// [`Changes::write`] for what changes the server's sessions. It keeps for
    /// [`LiveSessions::take_new_count`] whether there are more or fewer now.
    async fn write<F>(&mut self, op: F) -> Result<(), StoreError>
    where
        F: FnOnce(&WriteConn<'_>) -> Result<Vec<UiEvent>, StoreError> + Send + 'static,
    {
        let server = self.server;
        let is_new = self
            .changes
            .write(move |conn| {
                let before = sessions::count_by_server(conn, server)?;
                let events = op(conn)?;
                let after = sessions::count_by_server(conn, server)?;
                Ok((before != after, events))
            })
            .await?;
        self.has_new_count |= is_new;
        Ok(())
    }

    async fn store_list(&mut self, listed: Vec<SessionInfo>) {
        let accounts: Vec<_> = listed
            .iter()
            .filter_map(|info| {
                let account = Account::of(info.me.as_ref()?)?;
                Some((self.key(info.name.clone()), account))
            })
            .collect();
        let (server, is_whole_list) = (self.server, self.scope == KeyScope::Admin);
        let stored = self
            .write(move |conn| reconcile(conn, server, listed, is_whole_list))
            .await;
        match stored {
            Ok(()) => tracing::debug!(%server, "the sessions were resynced"),
            Err(error) => {
                tracing::warn!(%server, %error, "the resynced sessions were not stored");
            }
        }
        for (session, account) in accounts {
            self.learn_pair(&session, &account).await;
        }
    }

    /// Stores what events have said, in one write: the statuses in the order
    /// they came, then the accounts. Returns whether it is stored.
    async fn store_said(
        &mut self,
        statuses: Vec<StatusReport>,
        accounts: Vec<(SessionKey, Account)>,
    ) -> bool {
        if statuses.is_empty() && accounts.is_empty() {
            return true;
        }
        let stored = self
            .write(move |conn| {
                let mut events = Vec::new();
                for report in statuses {
                    events.extend(status::store(conn, report)?);
                }
                for (key, account) in &accounts {
                    events.extend(status::store_account(conn, key, account)?);
                }
                Ok(events)
            })
            .await;
        if let Err(error) = &stored {
            tracing::warn!(server = %self.server, %error, "what an event said was not stored");
        }
        stored.is_ok()
    }

    /// Both ids of the account are one person. `normalize` needs this pair
    /// before any other, to tell a wrong one: see [`AliasSource`].
    async fn learn_pair(&self, session: &SessionKey, account: &Account) {
        let Some(lid) = account.lid.clone() else {
            return;
        };
        let learned = self
            .normalizer
            .learn_alias(session, lid, account.id.clone(), AliasSource::Me)
            .await;
        if let Err(error) = learned {
            tracing::warn!(server = %self.server, %error, "the account's two ids were not stored");
        }
    }
}

/// Who is logged in, as `me` says it. It holds a phone number: never log it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Account {
    id: ChatId,
    lid: Option<ChatId>,
    pushname: Option<String>,
}

impl Account {
    /// `None` when the id isn't a chat id. The ids come without a device
    /// number, like the chat ids they are compared with.
    fn of(me: &MeInfo) -> Option<Self> {
        let pair = me.lid.as_deref().and_then(|lid| lid_pair(lid, &me.id));
        let (id, lid) = match pair {
            Some((lid, id)) => (id, Some(lid)),
            None => (ChatId::parse(&me.id).ok()?, None),
        };
        Some(Self {
            id,
            lid,
            pushname: me.push_name.clone(),
        })
    }

    /// Writes the account into a row. Some events leave the LID or the name
    /// out: for the same account the stored ones still stand.
    fn apply_to(&self, row: &mut Session) {
        let Self { id, lid, pushname } = self.clone();
        let is_same = row.me_id.as_ref() == Some(&id);
        row.me_id = Some(id);
        row.me_lid = lid.or(row.me_lid.take().filter(|_| is_same));
        row.me_pushname = pushname.or(row.me_pushname.take().filter(|_| is_same));
    }
}

/// The stored form of what comes with a status: JSON text in WAHA's own shape
/// ([`StatusData::to_json`]), or `None` when there is nothing.
///
/// A `WORKING` event names only the restriction that changed, and `me` has
/// both (research receiving §4.1), so what the event leaves out comes from
/// there.
fn data_json(status: &SessionStatus, data: StatusData, me: Option<&MeInfo>) -> Option<String> {
    let data = match data {
        StatusData::None if *status == SessionStatus::Working => restrictions(None, None, me),
        StatusData::Working {
            reachout_timelock,
            message_capping,
        } => restrictions(reachout_timelock, message_capping, me),
        data => data,
    };
    data.to_json().map(|json| json.to_string())
}

/// What comes with `WORKING`: the given restrictions, and from `me` the ones
/// that aren't given.
fn restrictions(
    reachout_timelock: Option<ReachoutTimelock>,
    message_capping: Option<MessageCapping>,
    me: Option<&MeInfo>,
) -> StatusData {
    let reachout_timelock = reachout_timelock.or_else(|| me?.reachout_timelock.clone());
    let message_capping = message_capping.or_else(|| me?.message_capping.clone());
    if reachout_timelock.is_none() && message_capping.is_none() {
        return StatusData::None;
    }
    StatusData::Working {
        reachout_timelock,
        message_capping,
    }
}

/// The row of a session nobody has stored yet, with the next color (R11).
fn new_row(
    conn: &ReadConn<'_>,
    key: SessionKey,
    status: SessionStatus,
) -> Result<Session, StoreError> {
    let newest = sessions::newest_color(conn)?;
    Ok(Session {
        key,
        status,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
        me_pushname: None,
        metadata_json: None,
        config_json: None,
        config_hash: None,
        color: Some(newest.map_or(0, |color| (color % COLORS + 1) % COLORS)),
        last_activity_at: None,
    })
}

/// Stores `row` over `stored`, the row that is there now, and returns what
/// the UI hears about it: nothing when they are the same.
fn put(
    conn: &WriteConn<'_>,
    stored: Option<&Session>,
    row: &Session,
) -> Result<Option<UiEvent>, StoreError> {
    if stored == Some(row) {
        return Ok(None);
    }
    sessions::upsert(conn, row)?;
    let session = SessionView::of(row);
    let is_only_the_status = stored.is_some_and(|stored| {
        let with_the_status = Session {
            status: row.status.clone(),
            status_data_json: row.status_data_json.clone(),
            status_at: row.status_at,
            ..stored.clone()
        };
        with_the_status == *row
    });
    Ok(Some(if is_only_the_status {
        UiEvent::SessionStatus {
            session: session.key,
            status: session.status,
            data: session.data,
            status_at: session.status_at,
        }
    } else {
        UiEvent::SessionUpsert { session }
    }))
}
