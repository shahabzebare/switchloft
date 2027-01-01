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
//! Chats and messages are stored by the session's name, and a session can be
//! logged in as someone else later. So the account is stored together with
//! whose chats those are ([`Account::log_in`]; spec M1-15b, R2).
//!
//! Nothing here asks WAHA on a timer (R10).
//!
//! [`LiveSessions`] does this for one socket. The task behind the socket in
//! [`servers`](crate::servers) owns it, and hands it every connect and event
//! in order.
//!
//! [`action`] starts, stops, restarts, logs out and deletes a session (spec
//! M2-02). Its request goes through the same task, so that its answer is
//! stored in order with the events.
//!
//! Each status a session goes into is recorded in its status history, in the
//! same write that stores the status (spec M2-03). [`SessionDetail`] is what
//! the detail panel shows of a session, with the newest of that history.

mod actions;
mod calls;
mod detail;
mod history;
mod resync;
mod status;
#[cfg(test)]
pub(crate) mod tests;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::Value;
use switchloft_store::repo::accounts;
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::{settings, status_history};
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
use crate::normalize::{AliasSource, Normalizer, lid_pair, without_device};
use crate::servers::KeyScope;
use crate::sleep::{Clock, unix_ms};
use calls::Heard;
use status::StatusReport;

pub use actions::{ActionError, SessionAction, StartedAction};
pub(crate) use actions::{ActionLog, action};
#[cfg(test)]
pub(crate) use calls::forget_session;
pub(crate) use calls::{Call, CallRequest, Called};
pub(crate) use detail::read as detail;
pub use detail::{DETAIL_HISTORY, HistoryItem, Me, SessionDetail};
pub(crate) use resync::reconcile;

/// How many session colors there are: indigo, magenta, orange, ocean, violet
/// and olive, in the order of `brand/README.md`.
const COLORS: u8 = 6;

/// How many statuses may wait for a resync. With more, the socket waits too.
const MAX_WAITING: usize = waha_ws::OUTPUT_CAPACITY;

/// What the request for the sessions came back with.
pub(crate) type Listed = Result<Result<Vec<SessionInfo>, ApiError>, JoinError>;

/// How every key of [`empty_list_key`] starts. The UI can't see or set them
/// ([`App::settings`](crate::app::App::settings)).
pub(crate) const EMPTY_LIST_PREFIX: &str = "sessions.empty_list.";

/// The `settings` key that marks a server whose last list was empty, while
/// nothing has shown a session since (spec M1-15b, R1). It is stored, so the
/// next run knows it too. A removed server takes it along.
pub(crate) fn empty_list_key(server: ServerId) -> String {
    format!("{EMPTY_LIST_PREFIX}{server}")
}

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
    accounts: HashMap<String, Named>,
    /// Whether the server has more or fewer sessions than when somebody last
    /// asked ([`LiveSessions::take_new_count`]).
    has_new_count: bool,
    /// Whether the store may hold the mark of an empty list for the server
    /// ([`empty_list_key`]). Until a write here says otherwise it may: the
    /// mark outlives the app (spec M1-15b, R1).
    may_be_marked: bool,
    /// Whether an event has come since the request in flight was sent. It may
    /// be newer than the answer, so an empty answer isn't the last word.
    saw_event: bool,
    /// Whether an event has come since the last list was stored. The mark
    /// says so too, unless deleting it failed.
    event_since_list: bool,
    /// The names of the sessions the last list removed, or that were deleted
    /// since (spec M2-02, R8), as long as nothing says that there is one
    /// again (spec M1-15b, R3).
    removed: HashSet<String>,
    /// How many `session.status` events of each session have come, and how
    /// many answers to a Delete of it were stored, so that the answer to a
    /// lifecycle request can tell what came after the request was taken
    /// (spec M2-02). Never cleared, not even on a reconnect: a request can
    /// be out for as long as this lives, and a count that starts again
    /// would let an older one match.
    heard: HashMap<String, Heard>,
    /// This computer's clock, for the changes of a status that came without
    /// an event (spec M2-03, R3).
    clock: Arc<dyn Clock>,
}

/// The account a session's events name.
struct Named {
    account: Account,
    /// Whether its two ids are known as one person's. If not, the next event
    /// tries again (spec M1-15b, R5).
    is_paired: bool,
}

impl LiveSessions {
    pub(crate) fn new(
        server: ServerId,
        scope: KeyScope,
        client: WahaClient,
        changes: Changes,
        normalizer: Normalizer,
        clock: Arc<dyn Clock>,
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
            may_be_marked: true,
            saw_event: false,
            event_since_list: false,
            removed: HashSet::new(),
            heard: HashMap::new(),
            clock,
        }
    }

    /// Now, by this computer's clock, in Unix milliseconds.
    fn now_ms(&self) -> i64 {
        unix_ms(self.clock.now())
    }

    /// Asks the server for its sessions, once: the socket has just opened
    /// (R1). [`LiveSessions::listed`] has the answer.
    pub(crate) async fn start_resync(&mut self) {
        // An answer that is still on its way is out of date. What waits for it
        // came on the last socket, so it is older than the new answer.
        self.request = JoinSet::new();
        let waiting = std::mem::take(&mut self.waiting);
        self.store_said(waiting, Vec::new()).await;
        self.drop_passkey_data().await;
        self.accounts.clear();
        self.removed.clear();
        self.saw_event = false;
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
    /// asks again: there is no timer that would (R10). An empty answer deletes
    /// nothing either, unless the one before it was empty too, also in an
    /// earlier run, and no event came in between (spec M1-15b, R1). A status
    /// that waited for the answer can't bring back a session the answer
    /// removed: it is the older one (spec M1-15b, R3).
    pub(crate) async fn finish_resync(&mut self, listed: Listed) {
        let server = self.server;
        match listed {
            Ok(Ok(listed)) => self.store_list(listed).await,
            Ok(Err(error)) => {
                tracing::warn!(%server, %error, "the sessions were not resynced");
            }
            Err(_) => tracing::error!(%server, "a resync panicked"),
        }
        let mut waiting = std::mem::take(&mut self.waiting);
        waiting.retain(|report| !self.removed.contains(&report.key.name));
        let accounts = self.accounts.iter();
        let accounts =
            accounts.map(|(name, named)| (self.key(name.clone()), named.account.clone()));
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
        let account = me.and_then(Account::of);
        self.shown().await;
        if let Some(account) = account.clone() {
            self.on_account(&key, account).await;
        }
        if let Event::SessionStatus(body) = &envelope.payload {
            self.hear(&key.name);
            // It can come just after the list that removed the session.
            if body.status == SessionStatus::Stopped && self.removed.contains(&key.name) {
                return;
            }
            self.removed.remove(&key.name);
            let report = StatusReport::new(key.clone(), envelope.timestamp, body, me);
            if self.request.is_empty() {
                self.store_said(vec![report], Vec::new()).await;
                // The status can bring back a session that was deleted, whose
                // account the store took nothing of until now: the pair of
                // its ids comes with it (spec M2-03b). Otherwise it is known,
                // and this does nothing.
                if let Some(account) = account {
                    self.on_account(&key, account).await;
                }
            } else {
                self.waiting.push(report);
            }
        }
    }

    /// Something has shown that the server has a session: an event, or the
    /// answer to a lifecycle request. A list that is on its way may be older,
    /// so an empty one isn't the last word, and the mark of an empty list goes
    /// (spec M1-15b, R1).
    async fn shown(&mut self) {
        self.saw_event = true;
        self.event_since_list = true;
        if self.may_be_marked {
            self.may_be_marked = !self.unmark_empty().await;
        }
    }

    /// Stores the account an event names, unless it is the one the last event
    /// named and all of it is stored.
    ///
    /// An account the store doesn't take, because the session was deleted
    /// (spec M2-03b), isn't kept as named: the next event tries again, and
    /// counts once something has brought the session back.
    async fn on_account(&mut self, key: &SessionKey, account: Account) {
        let named = self.accounts.get(&key.name);
        if named.is_some_and(|named| named.is_paired && named.account == account) {
            return;
        }
        let accounts = vec![(key.clone(), account.clone())];
        if self.store_said(Vec::new(), accounts).await {
            let is_paired = self.learn_pair(key, &account).await;
            let named = Named { account, is_paired };
            self.accounts.insert(key.name.clone(), named);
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
    /// Every write this makes to the server's sessions goes through here, so
    /// that no count is missed (spec M1-16, with M1-15b's lists and accounts).
    /// The probe's first list and a removed server's cascade don't: the new
    /// socket tells the count first, and a removed server has none.
    async fn write<T, F>(&mut self, op: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&WriteConn<'_>) -> Result<(T, Vec<UiEvent>), StoreError> + Send + 'static,
    {
        let server = self.server;
        let (value, is_new) = self
            .changes
            .write(move |conn| {
                let before = sessions::count_by_server(conn, server)?;
                let (value, events) = op(conn)?;
                let after = sessions::count_by_server(conn, server)?;
                Ok(((value, before != after), events))
            })
            .await?;
        self.has_new_count |= is_new;
        Ok(value)
    }

    /// Makes the table match a list the server sent. A session that isn't in
    /// it is gone, if the key would show it.
    async fn store_list(&mut self, mut listed: Vec<SessionInfo>) {
        let is_empty = listed.is_empty();
        // An event that came in the meantime may be newer than the answer.
        let marks = is_empty && !self.saw_event;
        // The sessions deleted since the request was sent (spec M2-02, R8):
        // the answer can be older than that.
        let deleted = self.removed.clone();
        listed.retain(|info| !deleted.contains(&info.name));
        for info in &mut listed {
            // An event has named another account since the request was sent.
            // The old one must not come back, not even until the events are
            // stored: what they brought may be stored at the same time.
            if let Some(Named { account, .. }) = self.accounts.get(&info.name) {
                let is_same = |me: &MeInfo| Account::of(me).is_some_and(|me| me.is_same(account));
                info.me = info.me.take().filter(is_same);
            }
        }
        let accounts: Vec<_> = listed
            .iter()
            .filter_map(|info| {
                let account = Account::of(info.me.as_ref()?)?;
                Some((self.key(info.name.clone()), account))
            })
            .collect();
        let server = self.server;
        let is_admin = self.scope == KeyScope::Admin;
        let event_since_list = self.event_since_list;
        let now_ms = self.now_ms();
        let stored = self
            .write(move |conn| {
                // Research doesn't say whether WAHA can list nothing while it
                // starts (sessions §10, item 14). So an empty list counts only
                // when the one after the next connect says the same, with no
                // event in between, also when the app was closed in between.
                let was_empty = !event_since_list && is_marked_empty(conn, server)?;
                let is_first_empty = is_empty && !was_empty;
                mark_empty(conn, server, marks)?;
                let is_whole_list = is_admin && !is_first_empty;
                let events = reconcile(conn, server, listed, is_whole_list, now_ms)?;
                let removed = events.iter().filter_map(|event| match event {
                    UiEvent::SessionRemoved { session } => Some(session.name.clone()),
                    _ => None,
                });
                Ok(((removed.collect(), is_first_empty), events))
            })
            .await;
        match stored {
            Ok((removed, is_first_empty)) => {
                self.removed = removed;
                self.removed.extend(deleted);
                self.may_be_marked = marks;
                self.event_since_list = false;
                tracing::debug!(%server, is_first_empty, "the sessions were resynced");
            }
            Err(error) => {
                tracing::warn!(%server, %error, "the resynced sessions were not stored");
            }
        }
        for (session, account) in accounts {
            self.learn_pair(&session, &account).await;
        }
    }

    /// Stores what events have said, in one write: the statuses in the order
    /// they came, then the accounts. Returns whether all of it is stored. The
    /// account of a session that was deleted isn't, and nothing of it is
    /// (spec M2-03b).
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
                let mut is_all = true;
                for (key, account) in &accounts {
                    match status::store_account(conn, key, account)? {
                        Some(told) => events.extend(told),
                        None => is_all = false,
                    }
                }
                Ok((is_all, events))
            })
            .await;
        match stored {
            Ok(is_all) => {
                if !is_all {
                    let server = self.server;
                    tracing::debug!(%server, "the account of a deleted session was left out");
                }
                is_all
            }
            Err(error) => {
                tracing::warn!(server = %self.server, %error, "what an event said was not stored");
                false
            }
        }
    }

    /// Deletes the mark of an empty list: an event has shown a session (spec
    /// M1-15b, R1). Returns whether it is gone. If not, the next event tries
    /// again.
    async fn unmark_empty(&self) -> bool {
        let server = self.server;
        let unmarked = self
            .changes
            .store
            .write(move |conn| mark_empty(conn, server, false))
            .await;
        if let Err(error) = &unmarked {
            tracing::warn!(%server, %error, "the mark of an empty list was not deleted");
        }
        unmarked.is_ok()
    }

    /// Forgets the passkey challenges and codes from before this connect: they
    /// expire quickly (spec M1-15b, R6). A new one waits for the list like
    /// every status, so this can't reach it.
    async fn drop_passkey_data(&mut self) {
        let server = self.server;
        let dropped = self
            .write(move |conn| Ok(((), status::drop_passkey_data(conn, server)?)))
            .await;
        if let Err(error) = dropped {
            tracing::warn!(%server, %error, "old passkey data was not dropped");
        }
    }

    /// Both ids of the account are one person. `normalize` needs this pair
    /// before any other, to tell a wrong one: see [`AliasSource`]. Returns
    /// whether it is known now, also when there is no pair.
    async fn learn_pair(&self, session: &SessionKey, account: &Account) -> bool {
        let Some(lid) = account.lid.clone() else {
            return true;
        };
        let learned = self
            .normalizer
            .learn_alias(session, lid, account.id.clone(), AliasSource::Me)
            .await;
        if let Err(error) = &learned {
            tracing::warn!(server = %self.server, %error, "the account's two ids were not stored");
        }
        learned.is_ok()
    }
}

/// Whether the server's last list was empty, and nothing has shown a session
/// since. A stored value that doesn't decode is no mark: the next list writes
/// over it.
fn is_marked_empty(conn: &ReadConn<'_>, server: ServerId) -> Result<bool, StoreError> {
    match settings::get(conn, &empty_list_key(server)) {
        Ok(value) => Ok(value == Some(Value::Bool(true))),
        Err(StoreError::Corrupt { .. }) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Stores whether the server's last list was empty, while nothing has shown a
/// session since.
fn mark_empty(conn: &WriteConn<'_>, server: ServerId, is_empty: bool) -> Result<(), StoreError> {
    let key = empty_list_key(server);
    if is_empty {
        settings::set(conn, &key, &Value::Bool(true))
    } else {
        settings::delete(conn, &key).map(|_| ())
    }
}

/// Whether `me`, the account an event named, is the account the session has
/// now, as far as the store knows it. Whoever stores what came with such an
/// event checks this in the same write (`accounts`; spec M1-15b, R2). An `me`
/// that names no person, and a session without a stored account, count as
/// the same.
pub(crate) fn is_current_account(
    conn: &ReadConn<'_>,
    key: &SessionKey,
    me: &MeInfo,
) -> Result<bool, StoreError> {
    let Some(account) = Account::of(me) else {
        return Ok(true);
    };
    let stored = sessions::get(conn, key)?;
    let stored = stored.as_ref().and_then(Account::stored);
    Ok(stored.is_none_or(|stored| stored.is_same(&account)))
}

/// Who is logged in, as `me` says it. It holds a phone number: never log it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Account {
    id: ChatId,
    lid: Option<ChatId>,
    pushname: Option<String>,
    /// The id with the device number, as sent (spec M2-03, R6).
    jid: Option<String>,
    /// `me.reachoutTimelock`, once WAHA has seen one (spec M2-03, R7).
    reachout_timelock: Option<ReachoutTimelock>,
    /// `me.messageCapping`, once WAHA has seen it.
    message_capping: Option<MessageCapping>,
}

impl Account {
    /// `None` when the id isn't a person's. The ids come without a device
    /// number, like the chat ids they are compared with; `jid` keeps it.
    fn of(me: &MeInfo) -> Option<Self> {
        let pair = me.lid.as_deref().and_then(|lid| lid_pair(lid, &me.id));
        let (id, lid) = match pair {
            Some((lid, id)) => (id, Some(lid)),
            None => (without_device(&ChatId::parse(&me.id).ok()?)?, None),
        };
        matches!(id, ChatId::Contact(_) | ChatId::Lid(_)).then(|| Self {
            id,
            lid,
            pushname: me.push_name.clone(),
            jid: me.jid.clone(),
            reachout_timelock: me.reachout_timelock.clone(),
            message_capping: me.message_capping.clone(),
        })
    }

    /// Whether both are known to be one account. `me` can name it by the phone
    /// number, by both ids, or by the LID alone.
    fn is_same(&self, other: &Self) -> bool {
        self.id == other.id
            || self.lid.as_ref() == Some(&other.id)
            || other.lid.as_ref() == Some(&self.id)
    }

    /// The account in a row.
    fn stored(row: &Session) -> Option<Self> {
        let (reachout_timelock, message_capping) =
            restrictions_in(row.me_restrictions_json.as_deref());
        Some(Self {
            id: row.me_id.clone()?,
            lid: row.me_lid.clone(),
            pushname: row.me_pushname.clone(),
            jid: row.me_jid.clone(),
            reachout_timelock,
            message_capping,
        })
    }

    /// Makes what is stored under the session's name this account's: the chats
    /// and messages of another one are kept apart from here on, and come back
    /// with it (spec M1-15b, R2). Returns whether that is another account than
    /// before.
    fn claim(&self, conn: &WriteConn<'_>, session: &SessionKey) -> Result<bool, StoreError> {
        let is_another = accounts::claim(conn, session, &self.id, self.lid.as_ref())?;
        if is_another {
            let server = session.server;
            tracing::info!(%server, "a session has another account, the old one's chats are kept apart");
        }
        Ok(is_another)
    }

    /// Writes the account into a row, and [claims](Self::claim) what is stored
    /// for the session. Both are one write, so nobody sees one account with
    /// the other's chats.
    ///
    /// The restrictions are an account's too (spec M2-03, R7). When this is
    /// another account than before, what the old one's `WORKING` brought
    /// leaves the status history, so that the detail never shows it for this
    /// one. Returns whether it is another account: the data of a `WORKING`
    /// row is then the old one's, unless it came with this account.
    fn log_in(&self, conn: &WriteConn<'_>, row: &mut Session) -> Result<bool, StoreError> {
        let is_another = self.claim(conn, &row.key)?;
        if is_another {
            status_history::forget_data(conn, &row.key, &SessionStatus::Working)?;
        }
        self.apply_to(row);
        Ok(is_another)
    }

    /// Some events leave the LID, the phone number, the name, the jid or a
    /// restriction out: for the same account the stored ones still stand.
    /// `me` names a restriction only once WAHA has seen one (research
    /// sessions §4.4), and a WAHA that restarted hasn't yet.
    fn apply_to(&self, row: &mut Session) {
        let mut account = self.clone();
        if let Some(stored) = Self::stored(row).filter(|stored| stored.is_same(self)) {
            if stored.lid.as_ref() == Some(&account.id) {
                account.id = stored.id;
            }
            account.lid = account.lid.or(stored.lid);
            account.pushname = account.pushname.or(stored.pushname);
            account.jid = account.jid.or(stored.jid);
            account.reachout_timelock = account.reachout_timelock.or(stored.reachout_timelock);
            account.message_capping = account.message_capping.or(stored.message_capping);
        }
        let restrictions = restrictions(account.reachout_timelock, account.message_capping, None);
        row.me_id = Some(account.id);
        row.me_lid = account.lid;
        row.me_pushname = account.pushname;
        row.me_jid = account.jid;
        row.me_restrictions_json = restrictions.to_json().map(|json| json.to_string());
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

/// The restrictions stored for a session: those of its `WORKING` data, and
/// from what is stored of `me`'s the ones that data doesn't give (spec
/// M4-01, R7).
pub(crate) fn stored_restrictions(
    row: &Session,
) -> (Option<ReachoutTimelock>, Option<MessageCapping>) {
    let data = row
        .status_data_json
        .as_deref()
        .filter(|_| row.status == SessionStatus::Working);
    let (timelock, capping) = restrictions_in(data);
    let (me_timelock, me_capping) = restrictions_in(row.me_restrictions_json.as_deref());
    (timelock.or(me_timelock), capping.or(me_capping))
}

/// The restrictions in stored `WORKING` data, or in what is stored of `me`'s.
/// Text that isn't JSON has none.
pub(super) fn restrictions_in(
    data_json: Option<&str>,
) -> (Option<ReachoutTimelock>, Option<MessageCapping>) {
    let data = data_json.and_then(|json| serde_json::from_str(json).ok());
    match StatusData::from_parts(&SessionStatus::Working, data) {
        StatusData::Working {
            reachout_timelock,
            message_capping,
        } => (reachout_timelock, message_capping),
        _ => (None, None),
    }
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
        me_jid: None,
        assigned_worker: None,
        me_restrictions_json: None,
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
    let session = SessionView::read(conn, row)?;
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
