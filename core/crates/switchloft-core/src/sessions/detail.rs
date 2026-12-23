//! Everything the detail panel of a session shows, in one read (spec M2-03,
//! R6 to R8; Plan §5.3 Sessions).
//!
//! Nothing in it is secret: not the API key, and not the session's config,
//! which can hold a proxy password and webhook keys (R8).

use std::fmt;

use switchloft_store::repo::servers;
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::status_history::{self, StatusChange};
use switchloft_store::{ReadConn, StoreError};
use waha_types::{
    ChatId, Engine, FailedEvent, FailedReason, MessageCapping, ReachoutTimelock, SessionKey,
    SessionStatus, StatusData, Tier, WahaVersion,
};

use super::restrictions_in;

/// How many changes of the status the detail has, the newest first (R6).
pub const DETAIL_HISTORY: usize = 20;

/// A session's detail (R6).
///
/// **Privacy:** it identifies the account, `metadata_json` is free-form user
/// data, and a failure's `raw` is the engine's own text. `Debug` prints the
/// metadata only as its length, and of the failure only its event. Never log
/// it at `info` or above.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionDetail {
    /// The server and session name.
    pub key: SessionKey,
    /// The last status WAHA reported.
    pub status: SessionStatus,
    /// When WAHA sent it, by the server's clock, in Unix **milliseconds**.
    /// `None` when that isn't known.
    pub status_at: Option<i64>,
    /// The session's metadata, as JSON text.
    pub metadata_json: Option<String>,
    /// The session's color: an index into the six session colors.
    pub color: Option<u8>,
    /// The last activity, in Unix **seconds**.
    pub last_activity_at: Option<i64>,
    /// Who is logged in, also while the session is stopped. `None` when
    /// nobody is known.
    pub me: Option<Me>,
    /// The engine of the session's server.
    pub engine: Engine,
    /// The server's WAHA version, once known.
    pub version: Option<WahaVersion>,
    /// The server's tier.
    pub tier: Tier,
    /// The WAHA worker that runs the session, as the last list of sessions
    /// said.
    pub assigned_worker: Option<String>,
    /// The reach-out timelock, from the latest `WORKING` data, or else from
    /// the account's `me` (R7).
    pub timelock: Option<ReachoutTimelock>,
    /// The message capping, the same way.
    pub capping: Option<MessageCapping>,
    /// Why the session failed, while its status is `FAILED` and the engine
    /// said why (GOWS only).
    pub failure: Option<FailedReason>,
    /// The newest [`DETAIL_HISTORY`] changes of the status, newest first.
    pub history: Vec<HistoryItem>,
}

/// The account of a session, as `me` names it (R6).
///
/// **Privacy:** it holds the phone number. Never log it at `info` or above.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    /// The account's `@c.us` id.
    pub id: ChatId,
    /// The account's `@lid` id.
    pub lid: Option<ChatId>,
    /// The id with the device number, for example `123:12@s.whatsapp.net`.
    pub jid: Option<String>,
    /// The account's display name.
    pub push_name: Option<String>,
}

/// One change of a session's status (R6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryItem {
    /// The status.
    pub status: SessionStatus,
    /// When, in Unix **milliseconds**: by the server's clock when an event
    /// said it, by this computer's when the app saw it without one.
    pub ts_ms: i64,
    /// Why a `FAILED` failed, when GOWS said it.
    pub reason_event: Option<FailedEvent>,
}

impl fmt::Debug for SessionDetail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Destructured, so a new field can't be left out by accident.
        let Self {
            key,
            status,
            status_at,
            metadata_json,
            color,
            last_activity_at,
            me,
            engine,
            version,
            tier,
            assigned_worker,
            timelock,
            capping,
            failure,
            history,
        } = self;
        f.debug_struct("SessionDetail")
            .field("key", key)
            .field("status", status)
            .field("status_at", status_at)
            .field("metadata_bytes", &metadata_json.as_ref().map(String::len))
            .field("color", color)
            .field("last_activity_at", last_activity_at)
            .field("me", me)
            .field("engine", engine)
            .field("version", version)
            .field("tier", tier)
            .field("assigned_worker", assigned_worker)
            .field("timelock", timelock)
            .field("capping", capping)
            .field("failure", &failure.as_ref().map(|failure| &failure.event))
            .field("history", history)
            .finish()
    }
}

/// The detail of `session`, or `None` when it isn't stored.
///
/// # Errors
///
/// [`StoreError`] when the database can't be read, or a stored value doesn't
/// decode.
pub(crate) fn read(
    conn: &ReadConn<'_>,
    session: &SessionKey,
) -> Result<Option<SessionDetail>, StoreError> {
    let Some(row) = sessions::get(conn, session)? else {
        return Ok(None);
    };
    // A session's row goes with its server's.
    let Some(server) = servers::get(conn, session.server)? else {
        return Ok(None);
    };
    let (timelock, capping) = restrictions(conn, &row)?;
    let failure = match typed(&row.status, row.status_data_json.as_deref()) {
        StatusData::Failed { reason } => reason,
        _ => None,
    };
    let history = status_history::newest(conn, session, DETAIL_HISTORY)?;
    let Session {
        key,
        status,
        status_at,
        me_id,
        me_lid,
        me_pushname,
        me_jid,
        metadata_json,
        color,
        last_activity_at,
        assigned_worker,
        // The config can hold a proxy password and webhook keys (R8).
        config_json: _,
        config_hash: _,
        // In `timelock`, `capping` and `failure`.
        status_data_json: _,
        // In `timelock` and `capping`.
        me_restrictions_json: _,
    } = row;
    Ok(Some(SessionDetail {
        key,
        status,
        status_at,
        metadata_json,
        color,
        last_activity_at,
        me: me_id.map(|id| Me {
            id,
            lid: me_lid,
            jid: me_jid,
            push_name: me_pushname,
        }),
        engine: server.engine,
        version: server.version,
        tier: server.tier,
        assigned_worker,
        timelock,
        capping,
        failure,
        history: history.into_iter().map(item).collect(),
    }))
}

/// The restrictions (R7): those of the latest `WORKING` data, which is the
/// row's while it is `WORKING`, or else the newest `WORKING` change's in the
/// history, also when it brought none. What that data doesn't name comes
/// from the account's `me`, whatever the status.
///
/// Neither reaches back to another account: when one logs in, what the old
/// one's `WORKING` brought goes, and `me` is the current one's.
fn restrictions(
    conn: &ReadConn<'_>,
    row: &Session,
) -> Result<(Option<ReachoutTimelock>, Option<MessageCapping>), StoreError> {
    let working = SessionStatus::Working;
    let data = if row.status == working {
        row.status_data_json.clone()
    } else {
        status_history::newest_of(conn, &row.key, &working)?.and_then(|change| change.data_json)
    };
    let (timelock, capping) = restrictions_in(data.as_deref());
    let (me_timelock, me_capping) = restrictions_in(row.me_restrictions_json.as_deref());
    Ok((timelock.or(me_timelock), capping.or(me_capping)))
}

/// A change of the history, with the event of a GOWS reason.
fn item(change: StatusChange) -> HistoryItem {
    let reason_event = match typed(&change.status, change.data_json.as_deref()) {
        StatusData::Failed {
            reason: Some(reason),
        } => Some(reason.event),
        _ => None,
    };
    HistoryItem {
        status: change.status,
        ts_ms: change.ts_ms,
        reason_event,
    }
}

/// Stored data, typed by its status. Text that isn't JSON is no data.
fn typed(status: &SessionStatus, data_json: Option<&str>) -> StatusData {
    let data = data_json.and_then(|json| serde_json::from_str(json).ok());
    StatusData::from_parts(status, data)
}
