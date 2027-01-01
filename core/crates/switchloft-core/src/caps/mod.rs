//! The capability registry (Plan §2 principle 5, §4.9 `caps`, §7).
//!
//! Before it offers an action, the core asks [`Caps::can`] whether the
//! server and session support it. The answer combines the static Plan §7
//! table (`table.rs`, one rule per [`Action`]) with what the app has
//! learned from the server at runtime.
//!
//! - [`Capability::Yes`]: offer the action.
//! - [`Capability::No`]: hide it, or disable it and show the [`Reason`].
//!   Never let it fail.
//! - [`Capability::Unknown`]: the docs don't settle it. Plan §7 says to
//!   enable the action and learn from the first response, so the UI treats
//!   `Unknown` as enabled.
//!
//! Learning: the core calls [`Caps::load`] each time it learns a server's
//! engine and version, and [`Caps::learn`] after a call that answers the
//! question (spec R5). Both take a [`LearnedStore`]:
//! [`SettingsLearnedStore`] keeps the answers in the store's `settings`
//! table between runs, and [`MemoryLearnedStore`] keeps them in memory.

mod learn;
mod table;

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{PoisonError, RwLock, RwLockWriteGuard};

use serde_json::Value;
use switchloft_store::repo::servers::Server;
use waha_types::{Engine, ServerId, Tier, WahaVersion};

pub use learn::{
    CapsError, Learned, LearnedSet, LearnedStore, MemoryLearnedStore, SettingsLearnedStore,
};
pub(crate) use learn::{LEARNED_SETTINGS_PREFIX, learned_settings_key};

/// What a server is known to run: the input to [`Caps::can`] for every
/// action. The core fills it from `GET /api/server/version` or an event's
/// `environment`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerFacts {
    /// The server.
    pub id: ServerId,
    /// Its engine. `Unknown` makes every engine cell unknown.
    pub engine: Engine,
    /// Its version, if known. `None` (no probe yet, or a version such as
    /// `latest`) makes every minimum-version rule unknown.
    pub version: Option<WahaVersion>,
    /// Its tier. Only matters before 2026.6.1.
    pub tier: Tier,
}

impl ServerFacts {
    /// What a stored server is known to run.
    pub(crate) fn of(row: &Server) -> Self {
        Self {
            id: row.id,
            engine: row.engine,
            version: row.version.clone(),
            tier: row.tier,
        }
    }

    /// Whether the engine and version are both known, so learned answers
    /// can be tagged with them and saved.
    fn is_fully_known(&self) -> bool {
        self.engine != Engine::Unknown && self.version.is_some()
    }
}

/// What a session's config says, for the rules with a session condition.
///
/// Built from the session's `config_json`. It keeps only the two flags,
/// never the JSON, which can hold a proxy password and webhook keys.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionFacts {
    /// `config.noweb.store.enabled`; `None` when there is no config.
    noweb_store_enabled: Option<bool>,
    /// `config.webjs.tagsEventsOn`; `None` when there is no config.
    webjs_tags_events_on: Option<bool>,
}

impl SessionFacts {
    /// The facts in a session's `config_json` column (the session's
    /// `config` object).
    ///
    /// - No config, or text that isn't a JSON object: both flags unknown,
    ///   so the rules that depend on them answer `Unknown`.
    /// - A config object: each flag is on only when it is `true`. WAHA
    ///   defaults both to false (research engines §2.5), and §8.1 item 5
    ///   treats anything but `true` as off.
    pub fn from_config_json(config_json: Option<&str>) -> Self {
        let config = config_json.and_then(|text| serde_json::from_str::<Value>(text).ok());
        let Some(config) = config.filter(Value::is_object) else {
            return Self::default();
        };
        let is_true = |pointer: &str| Some(config.pointer(pointer) == Some(&Value::Bool(true)));
        Self {
            noweb_store_enabled: is_true("/noweb/store/enabled"),
            webjs_tags_events_on: is_true("/webjs/tagsEventsOn"),
        }
    }
}

/// Whether a server and session support an action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Capability {
    /// Supported: offer the action.
    Yes,
    /// Not supported: hide the action or explain why.
    No(Reason),
    /// The docs don't say, or a fact is missing. Offer the action and learn
    /// from the response (Plan §7).
    Unknown,
}

/// Why an action isn't supported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reason {
    /// The server's engine doesn't have it (a `–` cell in Plan §7).
    EngineUnsupported,
    /// The server is older than the first version that has it.
    VersionTooOld {
        /// The first version that has it.
        min: WahaVersion,
    },
    /// The server's tier doesn't have it: CORE before 2026.6.1.
    TierLimit,
    /// The session's config turns it off, for example a NOWEB session
    /// without `config.noweb.store.enabled`.
    SessionConfig,
    /// The server answered an earlier call with "not implemented" (501) or
    /// a missing route (404), so the app learned it isn't there.
    LearnedUnsupported,
    /// The server's API key may not do it: the server answered an earlier
    /// call with 403, as it does for a key without the `control` or `delete`
    /// scope (research sessions §6.3). It holds until the server's URL or
    /// key changes, or the app starts again.
    KeyScope,
}

impl fmt::Display for Reason {
    /// Why, in plain English, for an error message.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reason::EngineUnsupported => f.write_str("the server's engine doesn't have it"),
            Reason::VersionTooOld { min } => {
                write!(f, "the server is older than WAHA {}", min.as_str())
            }
            Reason::TierLimit => f.write_str("the server's tier doesn't have it"),
            Reason::SessionConfig => f.write_str("the session's config turns it off"),
            Reason::LearnedUnsupported => f.write_str("the server said that it doesn't have it"),
            Reason::KeyScope => f.write_str("the server's API key may not do it"),
        }
    }
}

/// One action the UI may offer: one per Plan §7 row, with rows that cover
/// two actions split, then the session lifecycle (spec M2-02), which Plan §7
/// doesn't list. `table.rs` says which engines, versions and tiers support
/// each.
///
/// Row notes are in the variant docs. `can` doesn't check them: the
/// callers do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Action {
    /// The chats, messages and contacts read APIs: chat list, history,
    /// contacts and LIDs. NOWEB needs `config.noweb.store.enabled`.
    ///
    /// GOWS `config.gows.storage.*` flags can switch these stores off per
    /// data type (research receiving §8). They aren't modelled here.
    ChatsApi,
    /// `merge=true` on chat calls, which merges `@lid` and `@c.us` chats.
    /// From 2026.3.1.
    Merge,
    /// Gap-fill across every chat with `chats/all/messages` (NOWEB, GOWS).
    ///
    /// On NOWEB the messages API also needs the store (research receiving
    /// §5.1, ⁿ). This rule doesn't check it: callers also check
    /// [`Action::ChatsApi`] for the session.
    GapFillAllMessages,
    /// A pre-generated message id: `GET /api/{session}/new-message-id`,
    /// then `id` on the send. From 2026.4.3.
    ///
    /// Only text, poll, location, vCard and forward sends take the id
    /// (Plan §4.9 `outbox`). Callers enforce that.
    ///
    /// Yes on every engine, as Plan §7 marks it. Research sending §4 says
    /// "not stated" for WEBJS and WPP, and apps §8.3 names only NOWEB and
    /// GOWS, so an engine may ignore `id` without an error: callers
    /// reconcile with the id in the send response, not only the one they
    /// sent.
    PregeneratedMessageId,
    /// The `message.ack` and `presence.update` events. WEBJS needs
    /// `config.webjs.tagsEventsOn`, which may hurt performance and
    /// stability (research engines §2.5).
    AckPresenceEvents,
    /// Archive and unarchive a chat.
    ///
    /// On NOWEB research marks it as needing the store (receiving §5.1 ⁿ,
    /// engines §2.4 ¹). This rule doesn't check it: callers also check
    /// [`Action::ChatsApi`] for the session.
    ArchiveChat,
    /// Delete a chat. WEBJS and WPP only, as in research receiving §5.1 and
    /// §8. Plan §7 also marks NOWEB; this follows research.
    DeleteChat,
    /// The `chat.archive` event (WEBJS only). On the other engines the
    /// archive state is local, or in the engine's `_chat`.
    ChatArchiveEvent,
    /// Star and unstar a message.
    StarMessage,
    /// Pin and unpin a message.
    PinMessage,
    /// Forward a message. Unknown on GOWS: the docs don't mark it (Plan §7,
    /// "GOWS unconfirmed").
    Forward,
    /// A contact's About text.
    ContactAbout,
    /// Block and unblock a contact.
    BlockContact,
    /// The `label.upsert` and `label.deleted` events (WhatsApp Business).
    LabelEvents,
    /// Passkey pairing (GOWS). From 2026.7.1.
    PasskeyPairing,
    /// The reach-out timelock (`me.reachoutTimelock`, error 463). From
    /// 2026.7.1. Unknown on WPP.
    ReachoutTimelock,
    /// Message capping (error 475). From 2026.8.1. The docs are unclear
    /// per engine (Plan §7), so it is Unknown except on GOWS.
    MessageCapping,
    /// Group join requests. From 2026.8.2. On WEBJS and WPP only the
    /// `created` events arrive (Plan §7); callers enforce that.
    GroupJoinRequests,
    /// Send a sticker, `POST /api/sendSticker`. From 2026.8.2.
    SendSticker,
    /// Group member tags and their event. From 2026.10.1.
    MemberTags,
    /// Follow, unfollow, mute and unmute a channel.
    FollowMuteChannel,
    /// Create a channel.
    CreateChannel,
    /// Send a status to an audience list, and delete a status. NOWEB needs
    /// the store.
    ///
    /// Research channels §5 differs in two ways this rule doesn't model:
    /// WPP is `?` for a status to specific contacts, and deleting a status
    /// on NOWEB doesn't need the store.
    StatusAudience,
    /// Event messages (RSVP) and their responses (GOWS only).
    EventMessages,
    /// The session screenshot (the browser engines).
    SessionScreenshot,
    /// API keys with scopes. From 2026.4.3.
    ScopedApiKeys,
    /// More than one session on a server. CORE servers before 2026.6.1
    /// allowed only the `default` session.
    MultipleSessions,
    /// Send media: images, files, voice and video. CORE servers before
    /// 2026.6.1 couldn't.
    SendMedia,
    /// Start a session. Every server can: one older than 2024.9.1 through
    /// the deprecated route (see [`Action::LifecycleRoutes`]).
    StartSession,
    /// Stop a session, keeping its login. Every server can, like
    /// [`Action::StartSession`].
    StopSession,
    /// Restart a session. From 2024.9.1.
    RestartSession,
    /// Log a session out, keeping its config. From 2024.9.1. The deprecated
    /// route of older servers **deletes** the session, so it is never used.
    LogoutSession,
    /// Purge the data of the session's apps as it logs out. From 2026.8.2.
    /// The logout itself needs [`Action::LogoutSession`] too.
    LogoutPurgeApps,
    /// Delete a session. From 2024.9.1.
    DeleteSession,
    /// The per-session lifecycle routes, `POST /api/sessions/{name}/start`
    /// and the rest. From 2024.9.1 (research apps §8.3). Not something to
    /// offer: it says which routes start and stop take. Before it, they take
    /// the deprecated ones, which name the session in the body.
    LifecycleRoutes,
    /// Download received media (spec M3-12). CORE servers before 2026.6.1
    /// may lack media (research apps §0 item 6, §6.1), so their media is
    /// `Unavailable`.
    DownloadMedia,
    /// Mark a chat's unread messages read, which sends read receipts:
    /// `POST /api/{session}/chats/{chat}/messages/read` (spec M3-18, R5).
    /// From 2025.4.2; NOWEB needs `config.noweb.store.enabled` (research
    /// receiving §5.1, apps §8.3). Where it is `No`, the core sends `POST
    /// /api/sendSeen` instead, which every engine has.
    ReadMessages,
}

impl Action {
    /// Every action, in Plan §7 row order, then the session lifecycle, then
    /// what came after (media downloads, read receipts).
    pub const ALL: [Action; 37] = [
        Action::ChatsApi,
        Action::Merge,
        Action::GapFillAllMessages,
        Action::PregeneratedMessageId,
        Action::AckPresenceEvents,
        Action::ArchiveChat,
        Action::DeleteChat,
        Action::ChatArchiveEvent,
        Action::StarMessage,
        Action::PinMessage,
        Action::Forward,
        Action::ContactAbout,
        Action::BlockContact,
        Action::LabelEvents,
        Action::PasskeyPairing,
        Action::ReachoutTimelock,
        Action::MessageCapping,
        Action::GroupJoinRequests,
        Action::SendSticker,
        Action::MemberTags,
        Action::FollowMuteChannel,
        Action::CreateChannel,
        Action::StatusAudience,
        Action::EventMessages,
        Action::SessionScreenshot,
        Action::ScopedApiKeys,
        Action::MultipleSessions,
        Action::SendMedia,
        Action::StartSession,
        Action::StopSession,
        Action::RestartSession,
        Action::LogoutSession,
        Action::LogoutPurgeApps,
        Action::DeleteSession,
        Action::LifecycleRoutes,
        Action::DownloadMedia,
        Action::ReadMessages,
    ];

    /// The action's stable name, as stored with learned answers: for
    /// example `pin_message`. Never change a name: stored answers use it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Action::ChatsApi => "chats_api",
            Action::Merge => "merge",
            Action::GapFillAllMessages => "gap_fill_all_messages",
            Action::PregeneratedMessageId => "pregenerated_message_id",
            Action::AckPresenceEvents => "ack_presence_events",
            Action::ArchiveChat => "archive_chat",
            Action::DeleteChat => "delete_chat",
            Action::ChatArchiveEvent => "chat_archive_event",
            Action::StarMessage => "star_message",
            Action::PinMessage => "pin_message",
            Action::Forward => "forward",
            Action::ContactAbout => "contact_about",
            Action::BlockContact => "block_contact",
            Action::LabelEvents => "label_events",
            Action::PasskeyPairing => "passkey_pairing",
            Action::ReachoutTimelock => "reachout_timelock",
            Action::MessageCapping => "message_capping",
            Action::GroupJoinRequests => "group_join_requests",
            Action::SendSticker => "send_sticker",
            Action::MemberTags => "member_tags",
            Action::FollowMuteChannel => "follow_mute_channel",
            Action::CreateChannel => "create_channel",
            Action::StatusAudience => "status_audience",
            Action::EventMessages => "event_messages",
            Action::SessionScreenshot => "session_screenshot",
            Action::ScopedApiKeys => "scoped_api_keys",
            Action::MultipleSessions => "multiple_sessions",
            Action::SendMedia => "send_media",
            Action::StartSession => "start_session",
            Action::StopSession => "stop_session",
            Action::RestartSession => "restart_session",
            Action::LogoutSession => "logout_session",
            Action::LogoutPurgeApps => "logout_purge_apps",
            Action::DeleteSession => "delete_session",
            Action::LifecycleRoutes => "lifecycle_routes",
            Action::DownloadMedia => "download_media",
            Action::ReadMessages => "read_messages",
        }
    }

    /// The action with this [`Action::as_str`] name, if any.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.as_str() == name)
    }
}

/// The capability registry.
///
/// It holds no store. [`Caps::can`] reads only the static table and the
/// learned answers in memory. [`Caps::load`] and [`Caps::learn`] take the
/// [`LearnedStore`] as an argument, and they are the only calls that read
/// or save learned answers. Pass the same store to every `load` and
/// `learn` on one registry: it keeps what a read of that store may not
/// show yet (below).
///
/// Learned answers are kept per server, tagged with the engine and version
/// they were learned on. A set whose tag doesn't match the server's
/// current facts is ignored, and replaced on the next load or learn
/// (spec R6).
///
/// Dropping a `load` or `learn` future (a timeout, a `select!`) is safe,
/// and so is a store call that fails. The registry keeps what a read of
/// the store may not show yet:
///
/// - A save its caller stopped waiting for, or that failed. The store may
///   still land it, as `Store::write` does, and a read may not show it
///   yet. The next `load` or `learn` that reaches the store for that
///   server starts from that save's set instead of a read, and saves
///   again, after that one.
/// - A `learn` that moved memory to an engine and version, then stopped
///   at its read of the store. The stored set predates that move, so the
///   next `load` or `learn` for any other facts drops it, even when it
///   was saved for them: v1, v2, v1 finds none (R6). A `learn` with an
///   unknown engine or version records no move, so a failed probe never
///   drops what was learned.
#[derive(Debug, Default)]
pub struct Caps {
    /// The learned answers per server. `can` reads it. `load` and `learn`
    /// change it only while they hold `persist`, and never hold the guard
    /// across an `.await`.
    learned: RwLock<HashMap<ServerId, Slot>>,
    /// Held by `load` and `learn` from before they change memory until
    /// their save is done, so memory and the store change in one order.
    ///
    /// It holds, per server, what a read of the store may not show:
    /// see [`Unsaved`].
    persist: tokio::sync::Mutex<HashMap<ServerId, Unsaved>>,
    /// The actions each server's API key may not do ([`Caps::forbid`]), in
    /// memory only.
    forbidden: RwLock<HashMap<ServerId, BTreeSet<Action>>>,
}

/// What a read of one server's stored set may not show, kept under
/// `persist` until a sync for the server finishes (`Forgotten`: until the
/// app quits).
#[derive(Debug)]
enum Unsaved {
    /// The set of the last save that didn't finish: its caller stopped
    /// waiting, or it failed. The store may still land that save after
    /// the lock is free, so a read may not show what the store will hold.
    /// The next sync starts from this set instead of a read, and saves
    /// even if nothing changed.
    Set(LearnedSet),
    /// A `learn` moved memory to these facts, both known, and its sync
    /// didn't finish reading the store: the read was cancelled or failed.
    /// The stored set was saved before the move: a sync for these facts
    /// may still merge it, a sync for any other facts drops it.
    Moved {
        /// The engine memory moved to.
        engine: Engine,
        /// The version memory moved to: always `Some`.
        version: Option<WahaVersion>,
    },
    /// The server was removed ([`Caps::forget`]): `load` and `learn` do
    /// nothing for it.
    Forgotten,
}

impl Unsaved {
    /// A move to `server`'s facts.
    fn moved_to(server: &ServerFacts) -> Self {
        Self::Moved {
            engine: server.engine,
            version: server.version.clone(),
        }
    }

    /// Whether this is a move to facts other than `server`'s, so the
    /// stored set is stale for them.
    fn moved_away_from(&self, server: &ServerFacts) -> bool {
        match self {
            Self::Moved { engine, version } => {
                *engine != server.engine || *version != server.version
            }
            Self::Set(_) | Self::Forgotten => false,
        }
    }
}

/// One server's learned answers in memory.
#[derive(Debug)]
struct Slot {
    set: LearnedSet,
    /// Whether the set already includes what the store held for its tag.
    /// Until it does, the next `learn` reads the store first, so it never
    /// overwrites answers saved by an earlier run.
    synced: bool,
}

impl Caps {
    /// An empty registry: nothing learned yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `server`, and `session` when given, support `action`.
    ///
    /// Synchronous and without I/O (spec R8): it reads the static table and
    /// the answers learned in memory. A learned Unsupported turns a Yes or
    /// an Unknown into `No(LearnedUnsupported)` (Plan §7: a 501 or 404
    /// overrides the table); a definite No from the table keeps its own
    /// reason. A learned Supported turns an Unknown that comes from the
    /// server's engine or version (a `?` cell, an unknown engine, or an
    /// unknown version where a minimum applies) into Yes, but it never
    /// lifts a definite No or a session's config condition.
    ///
    /// An action the server's key may not do ([`Caps::forbid`]) is
    /// `No(KeyScope)` where the table and the learned answers would say Yes
    /// or Unknown.
    pub fn can(
        &self,
        server: &ServerFacts,
        session: Option<&SessionFacts>,
        action: Action,
    ) -> Capability {
        let learned = self.learned_answer(server, action);
        let rule = table::rule(action);
        debug_assert!(rule.is_some(), "{action:?} has no rule in the table");
        let answer = rule.map_or(Capability::Unknown, |rule| {
            table::evaluate(rule, server, session, learned)
        });
        match answer {
            Capability::Yes | Capability::Unknown if self.is_forbidden(server.id, action) => {
                Capability::No(Reason::KeyScope)
            }
            answer => answer,
        }
    }

    /// Restores the answers saved for `server`, for example after a
    /// restart.
    ///
    /// Call it every time the server's facts change, not only once: after
    /// the first probe, and after each re-probe that finds an engine or
    /// version. Memory holds one set per server, for the facts last used,
    /// so a `learn` with partly known facts (a failed re-probe) replaces
    /// the set in memory; the store keeps the saved one, and this call
    /// brings it back once the facts are known again.
    ///
    /// Answers saved with another engine or version are dropped: memory
    /// starts empty for the current facts, and the store's set is replaced
    /// by an empty one. When the engine or version isn't known (a failed
    /// probe, or a version such as `latest`) nothing is read or saved, so
    /// a failed probe never wipes what was learned.
    ///
    /// # Errors
    ///
    /// [`CapsError`] when the store fails. Memory keeps what it had.
    pub async fn load(
        &self,
        store: &impl LearnedStore,
        server: &ServerFacts,
    ) -> Result<(), CapsError> {
        let mut unsaved = self.persist.lock().await;
        if is_forgotten(&unsaved, server.id) || !server.is_fully_known() {
            return Ok(());
        }
        self.sync(store, server, &mut unsaved).await
    }

    /// Records what a call taught the app about `action` on `server` (spec
    /// R5).
    ///
    /// Call it with [`Learned::Unsupported`] after `ApiError::Unsupported`
    /// (a 501), or after a `NotFound` that the caller knows means a
    /// missing route. Only the caller knows whether a 404 means "no route"
    /// or "no such message", so the registry never infers it from an
    /// error. Call it with [`Learned::Supported`] after a call succeeds
    /// on an action `can` answered `Unknown` for. Don't learn from a
    /// failure that the session's own config explains, such as a NOWEB
    /// session without the store: the answer applies to every session on
    /// the server.
    ///
    /// The answer applies once any earlier `load` or `learn` has finished
    /// saving: one lock, shared by every server, orders them, so a slow
    /// save delays the next answer until it is done. It replaces the
    /// server's set in memory when the set has another engine or version.
    /// It is saved only when the engine and version are both known;
    /// otherwise it lasts until the facts change or the app quits.
    ///
    /// # Errors
    ///
    /// [`CapsError`] when the store fails. The answer still applies for
    /// this run, and the next successful save includes it.
    pub async fn learn(
        &self,
        store: &impl LearnedStore,
        server: &ServerFacts,
        action: Action,
        learned: Learned,
    ) -> Result<(), CapsError> {
        let mut unsaved = self.persist.lock().await;
        if is_forgotten(&unsaved, server.id) {
            return Ok(());
        }
        let snapshot = {
            let mut slots = self.slots_mut();
            let slot = slots.entry(server.id).or_insert_with(|| Slot::new(server));
            if !slot.set.is_for(server) {
                *slot = Slot::new(server);
            }
            slot.set.insert(action, learned);
            slot.synced.then(|| slot.set.clone())
        };
        if !server.is_fully_known() {
            return Ok(());
        }
        match snapshot {
            Some(set) => save(store, &mut unsaved, server.id, set).await,
            None => {
                note_move(&mut unsaved, server);
                self.sync(store, server, &mut unsaved).await
            }
        }
    }

    /// Drops everything learned about a server the user is removing, and
    /// learns, loads and saves nothing for it from now on: an action's
    /// answer can arrive after the removal, and saving it would bring the
    /// setting back (spec M1-14, R7). Server ids are never reused.
    ///
    /// It waits for a `load` or `learn` in progress, so a caller that
    /// deletes the stored set (`learned_settings_key`) after this call
    /// deletes what they saved too.
    pub async fn forget(&self, server: ServerId) {
        let mut unsaved = self.persist.lock().await;
        unsaved.insert(server, Unsaved::Forgotten);
        self.slots_mut().remove(&server);
        self.clear_forbidden(server);
    }

    /// Records that the server's API key may not do `action`: the server
    /// answered 403 (spec M2-02, R6). From now on `can` says
    /// `No(KeyScope)` for it, unless the table has a reason of its own,
    /// until [`Caps::clear_forbidden`].
    pub(crate) fn forbid(&self, server: ServerId, action: Action) {
        self.forbidden_mut()
            .entry(server)
            .or_default()
            .insert(action);
    }

    /// Forgets what the server's key may not do: it has another key or URL
    /// now, or none.
    pub(crate) fn clear_forbidden(&self, server: ServerId) {
        self.forbidden_mut().remove(&server);
    }

    /// Whether the server's key may not do `action` ([`Caps::forbid`]).
    fn is_forbidden(&self, server: ServerId, action: Action) -> bool {
        let forbidden = self
            .forbidden
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        forbidden
            .get(&server)
            .is_some_and(|actions| actions.contains(&action))
    }

    /// What each server's key may not do, for writing. A poisoned lock is
    /// recovered: every change is a single map operation.
    fn forbidden_mut(&self) -> RwLockWriteGuard<'_, HashMap<ServerId, BTreeSet<Action>>> {
        self.forbidden
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The answer learned for `action` on `server`, if its set's tag
    /// matches the server's facts.
    fn learned_answer(&self, server: &ServerFacts, action: Action) -> Option<Learned> {
        let slots = self.learned.read().unwrap_or_else(PoisonError::into_inner);
        let slot = slots.get(&server.id)?;
        if slot.set.is_for(server) {
            slot.set.get(action)
        } else {
            None
        }
    }

    /// The learned answers, for writing. A poisoned lock is recovered:
    /// every change is a single map operation, so the map is never left
    /// half changed.
    fn slots_mut(&self) -> RwLockWriteGuard<'_, HashMap<ServerId, Slot>> {
        self.learned.write().unwrap_or_else(PoisonError::into_inner)
    }

    /// Merges the stored set into memory, and saves the result when the
    /// store held something else. Runs while `persist` is held, for a
    /// server whose engine and version are known.
    ///
    /// Answers in memory win over stored ones: they are newer. A stored
    /// set with another engine or version is dropped, and an empty set
    /// tagged with the current facts replaces it in the store.
    ///
    /// When an earlier save for the server didn't finish
    /// ([`Unsaved::Set`]), its set stands for the stored one: it is what
    /// the store holds once that save lands, or what it was meant to hold
    /// if the save failed. The store isn't read, and the result is saved
    /// even if it is the same, so that it lands last.
    ///
    /// When a `learn` moved memory to other facts and stopped at its read
    /// ([`Unsaved::Moved`]), the stored set is dropped even if it matches
    /// these facts: it was saved before that move.
    async fn sync(
        &self,
        store: &impl LearnedStore,
        server: &ServerFacts,
        unsaved: &mut HashMap<ServerId, Unsaved>,
    ) -> Result<(), CapsError> {
        let pending = unsaved.get(&server.id);
        let unfinished = match pending {
            Some(Unsaved::Set(set)) => Some(set.clone()),
            Some(Unsaved::Moved { .. } | Unsaved::Forgotten) | None => None,
        };
        let moved_away = pending.is_some_and(|pending| pending.moved_away_from(server));
        let forced = unfinished.is_some();
        let stored = match unfinished {
            Some(set) => Some(set),
            None => store.load(server.id).await?,
        };
        let to_save = {
            let mut slots = self.slots_mut();
            let mut set = stored
                .clone()
                .filter(|stored| !moved_away && stored.is_for(server))
                .unwrap_or_else(|| LearnedSet::new(server));
            if let Some(slot) = slots.get(&server.id).filter(|slot| slot.set.is_for(server)) {
                set.extend_from(&slot.set);
            }
            let changed = forced
                || match &stored {
                    Some(stored) => *stored != set,
                    None => !set.is_empty(),
                };
            let to_save = changed.then(|| set.clone());
            slots.insert(
                server.id,
                Slot {
                    set,
                    synced: !changed,
                },
            );
            to_save
        };
        match to_save {
            Some(set) => {
                save(store, unsaved, server.id, set).await?;
                if let Some(slot) = self.slots_mut().get_mut(&server.id) {
                    slot.synced = true;
                }
            }
            // The store already holds the set for these facts (not
            // forced, so no unfinished save): a recorded move is done.
            None => {
                unsaved.remove(&server.id);
            }
        }
        Ok(())
    }
}

/// Whether the server was removed ([`Caps::forget`]).
fn is_forgotten(unsaved: &HashMap<ServerId, Unsaved>, server: ServerId) -> bool {
    matches!(unsaved.get(&server), Some(Unsaved::Forgotten))
}

/// Records, before a `learn` reads the store, that it moved memory to
/// `server`'s facts, so a read that is cancelled or fails can't undo the
/// move.
///
/// - Nothing recorded: records the move.
/// - A move to the same facts, or a save that didn't finish: kept.
/// - A move to other facts: the stored set was saved before both moves,
///   so it is stale whatever facts it was saved for. An empty set for
///   `server`'s facts stands for it, as an unfinished save's set would:
///   the sync doesn't read the store, and saves.
fn note_move(unsaved: &mut HashMap<ServerId, Unsaved>, server: &ServerFacts) {
    let note = match unsaved.get(&server.id) {
        None => Unsaved::moved_to(server),
        Some(pending) if pending.moved_away_from(server) => Unsaved::Set(LearnedSet::new(server)),
        Some(_) => return,
    };
    unsaved.insert(server.id, note);
}

/// Saves `set` for `server`, keeping a copy in `unsaved` until the store
/// confirms the save. If the caller stops waiting, or the save fails, the
/// copy stays there, and the next sync for the server starts from it.
async fn save(
    store: &impl LearnedStore,
    unsaved: &mut HashMap<ServerId, Unsaved>,
    server: ServerId,
    set: LearnedSet,
) -> Result<(), CapsError> {
    unsaved.insert(server, Unsaved::Set(set.clone()));
    store.save(server, set).await?;
    unsaved.remove(&server);
    Ok(())
}

impl Slot {
    /// An empty slot for the server's current facts, not yet synced.
    fn new(server: &ServerFacts) -> Self {
        Self {
            set: LearnedSet::new(server),
            synced: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::future::Future;
    use std::pin::{Pin, pin};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Mutex, PoisonError};
    use std::task::Poll;

    use proptest::prelude::*;
    use serde_json::json;
    use switchloft_store::StoreError;
    use tokio::sync::oneshot;

    use super::*;

    /// Any JSON value, a few levels deep: input for the parser property
    /// tests here and in `learn.rs`.
    pub(super) fn arb_json() -> impl Strategy<Value = Value> {
        let leaf = prop_oneof![
            Just(Value::Null),
            any::<bool>().prop_map(Value::Bool),
            any::<i64>().prop_map(Value::from),
            any::<f64>()
                .prop_filter("JSON has no NaN or infinity", |f| f.is_finite())
                .prop_map(Value::from),
            "\\PC{0,8}".prop_map(Value::from),
        ];
        leaf.prop_recursive(4, 48, 6, |inner| {
            prop_oneof![
                proptest::collection::vec(inner.clone(), 0..5).prop_map(Value::Array),
                proptest::collection::btree_map("\\PC{0,6}", inner, 0..5)
                    .prop_map(|m| Value::Object(m.into_iter().collect())),
            ]
        })
    }

    /// Session configs: both flags set to booleans, both set to any JSON,
    /// or any JSON value at all.
    fn arb_config_json() -> impl Strategy<Value = Value> {
        prop_oneof![
            (any::<bool>(), any::<bool>()).prop_map(|(store, tags)| json!({
                "noweb": { "store": { "enabled": store } },
                "webjs": { "tagsEventsOn": tags },
            })),
            (arb_json(), arb_json(), arb_json()).prop_map(|(store, tags, other)| json!({
                "noweb": { "store": { "enabled": store } },
                "webjs": { "tagsEventsOn": tags },
                "proxy": other,
            })),
            arb_json(),
        ]
    }

    const YES: Capability = Capability::Yes;
    const UNKNOWN: Capability = Capability::Unknown;
    const LEARNED_NO: Capability = Capability::No(Reason::LearnedUnsupported);

    fn server_id(n: u8) -> ServerId {
        format!("{n:026}").parse().expect("a valid ULID")
    }

    fn facts(n: u8, engine: Engine, version: Option<&str>) -> ServerFacts {
        ServerFacts {
            id: server_id(n),
            engine,
            version: version.map(|text| WahaVersion::parse(text).expect("a CalVer version")),
            tier: Tier::Core,
        }
    }

    /// GOWS 2026.10.1: Forward is `?`, CreateChannel and ChatsApi are ✓.
    fn gows() -> ServerFacts {
        facts(1, Engine::Gows, Some("2026.10.1"))
    }

    /// A store whose first save waits until the gate opens.
    struct GatedSaves {
        inner: MemoryLearnedStore,
        gate: Mutex<Option<oneshot::Receiver<()>>>,
    }

    impl learn::sealed::Sealed for GatedSaves {}

    impl LearnedStore for GatedSaves {
        fn load(
            &self,
            server: ServerId,
        ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
            self.inner.load(server)
        }

        fn save(
            &self,
            server: ServerId,
            set: LearnedSet,
        ) -> impl Future<Output = Result<(), CapsError>> + Send {
            let gate = self
                .gate
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let inner = self.inner.clone();
            async move {
                if let Some(gate) = gate {
                    let _ = gate.await;
                }
                inner.save(server, set).await
            }
        }
    }

    /// A store whose first load reads at once but answers only once the
    /// gate opens: a slow read that returns what was stored before.
    struct GatedLoads {
        inner: MemoryLearnedStore,
        gate: Mutex<Option<oneshot::Receiver<()>>>,
    }

    impl learn::sealed::Sealed for GatedLoads {}

    impl LearnedStore for GatedLoads {
        fn load(
            &self,
            server: ServerId,
        ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
            let gate = self
                .gate
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let read = self.inner.load(server);
            async move {
                let stored = read.await;
                if let Some(gate) = gate {
                    let _ = gate.await;
                }
                stored
            }
        }

        fn save(
            &self,
            server: ServerId,
            set: LearnedSet,
        ) -> impl Future<Output = Result<(), CapsError>> + Send {
            self.inner.save(server, set)
        }
    }

    /// A store whose first `failures` saves fail.
    struct FailingSaves {
        inner: MemoryLearnedStore,
        failures: AtomicUsize,
    }

    impl learn::sealed::Sealed for FailingSaves {}

    impl LearnedStore for FailingSaves {
        fn load(
            &self,
            server: ServerId,
        ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
            self.inner.load(server)
        }

        fn save(
            &self,
            server: ServerId,
            set: LearnedSet,
        ) -> impl Future<Output = Result<(), CapsError>> + Send {
            let fail = self
                .failures
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
            let inner = self.inner.clone();
            async move {
                if fail {
                    return Err(CapsError::Store(StoreError::WriterGone));
                }
                inner.save(server, set).await
            }
        }
    }

    /// A store whose first `failures` loads fail.
    struct FailingLoads {
        inner: MemoryLearnedStore,
        failures: AtomicUsize,
    }

    impl learn::sealed::Sealed for FailingLoads {}

    impl LearnedStore for FailingLoads {
        fn load(
            &self,
            server: ServerId,
        ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
            let fail = self
                .failures
                .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok();
            let read = self.inner.load(server);
            async move {
                if fail {
                    return Err(CapsError::Store(StoreError::Io(std::io::Error::other(
                        "the read failed",
                    ))));
                }
                read.await
            }
        }

        fn save(
            &self,
            server: ServerId,
            set: LearnedSet,
        ) -> impl Future<Output = Result<(), CapsError>> + Send {
            self.inner.save(server, set)
        }
    }

    /// A store that queues saves the way `Store::write` does once a save
    /// has joined its queue: the save lands only when the test calls
    /// [`QueuedSaves::commit`], even if its caller has stopped waiting.
    /// `Store::write` joins on its first poll, when the queue has room;
    /// here a save joins when it is called. For the registry that is the
    /// same, as it awaits each save as soon as it calls it. Loads see
    /// only the saves that have landed.
    struct QueuedSaves {
        landed: MemoryLearnedStore,
        queue: Mutex<Vec<(ServerId, LearnedSet, oneshot::Sender<()>)>>,
        /// Every save called so far, landed or not.
        saves: AtomicUsize,
    }

    impl QueuedSaves {
        fn new() -> Self {
            Self {
                landed: MemoryLearnedStore::new(),
                queue: Mutex::new(Vec::new()),
                saves: AtomicUsize::new(0),
            }
        }

        /// How many saves were called so far.
        fn saves(&self) -> usize {
            self.saves.load(Ordering::SeqCst)
        }

        /// How many saves wait in the queue, not landed yet.
        fn queued(&self) -> usize {
            self.queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .len()
        }

        /// Lands every queued save, in the order they were queued.
        async fn commit(&self) {
            let queue =
                std::mem::take(&mut *self.queue.lock().unwrap_or_else(PoisonError::into_inner));
            for (server, set, done) in queue {
                self.landed.save(server, set).await.expect("lands");
                let _ = done.send(());
            }
        }
    }

    impl learn::sealed::Sealed for QueuedSaves {}

    impl LearnedStore for QueuedSaves {
        fn load(
            &self,
            server: ServerId,
        ) -> impl Future<Output = Result<Option<LearnedSet>, CapsError>> + Send {
            self.landed.load(server)
        }

        fn save(
            &self,
            server: ServerId,
            set: LearnedSet,
        ) -> impl Future<Output = Result<(), CapsError>> + Send {
            let (done, landed) = oneshot::channel();
            self.saves.fetch_add(1, Ordering::SeqCst);
            self.queue
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((server, set, done));
            async move {
                let _ = landed.await;
                Ok(())
            }
        }
    }

    /// Polls `future` once, without waiting: `Pending` when it waits on
    /// something.
    async fn poll_once<F: Future + Unpin>(future: &mut F) -> Poll<F::Output> {
        std::future::poll_fn(|cx| Poll::Ready(Pin::new(&mut *future).poll(cx))).await
    }

    /// Runs `future` to the end, landing every queued save each time it
    /// waits. It may only wait on queued saves: when it waits with none
    /// queued, or still waits after `ROUNDS` commits, the test fails
    /// instead of hanging.
    async fn run_committing<F: Future>(store: &QueuedSaves, future: F) -> F::Output {
        const ROUNDS: usize = 8;
        let mut future = pin!(future);
        for _ in 0..ROUNDS {
            if let Poll::Ready(output) = poll_once(&mut future).await {
                return output;
            }
            assert!(
                store.queued() > 0,
                "waits on something other than a queued save"
            );
            store.commit().await;
        }
        panic!("still waits after {ROUNDS} rounds of commits");
    }

    /// Polls a `load` or `learn` once, then drops it while it waits on the
    /// one save it queued, as a timeout or a `select!` would.
    async fn cancel_once_queued<F: Future>(store: &QueuedSaves, future: F, what: &str) {
        let saves = store.saves();
        let mut future = pin!(future);
        assert!(
            poll_once(&mut future).await.is_pending(),
            "{what}: waits on its queued save"
        );
        assert_eq!(store.saves(), saves + 1, "{what}: queued one save");
    }

    /// A fresh registry that has loaded `facts` from `store`.
    async fn loaded(store: &impl LearnedStore, facts: &ServerFacts) -> Caps {
        let caps = Caps::new();
        caps.load(store, facts).await.expect("loads");
        caps
    }

    // ---- R1, R6, R7: stable action names -------------------------------

    #[test]
    fn action_names_round_trip_and_are_unique() {
        let mut names = HashSet::new();
        for action in Action::ALL {
            let name = action.as_str();
            assert!(
                !name.is_empty() && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'),
                "{action:?}: {name:?}"
            );
            assert!(names.insert(name), "{name} is used twice");
            assert_eq!(Action::from_name(name), Some(action), "{name}");
        }
        assert_eq!(Action::PinMessage.as_str(), "pin_message");
        assert_eq!(
            Action::PregeneratedMessageId.as_str(),
            "pregenerated_message_id"
        );
        assert_eq!(Action::from_name("teleport"), None);
        assert_eq!(Action::from_name("PinMessage"), None);
    }

    /// `Action::ALL` is exactly the variants in declaration order: no
    /// duplicates, no gaps, nothing moved. `table.rs` checks that the
    /// table follows the same order.
    #[test]
    fn action_all_is_every_variant_in_declaration_order() {
        for (index, action) in Action::ALL.into_iter().enumerate() {
            assert_eq!(action as usize, index, "{action:?}");
        }
    }

    // ---- R5: learning ----------------------------------------------------

    #[tokio::test]
    async fn learned_unsupported_makes_can_say_learned_unsupported() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let webjs = facts(1, Engine::Webjs, Some("2026.10.1"));
        assert_eq!(caps.can(&webjs, None, Action::PinMessage), YES);
        caps.learn(&store, &webjs, Action::PinMessage, Learned::Unsupported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&webjs, None, Action::PinMessage), LEARNED_NO);
        assert_eq!(caps.can(&webjs, None, Action::StarMessage), YES);
        // It also overrides a `?` cell.
        let gows = gows();
        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);
    }

    /// A learned Unsupported overrides Yes and Unknown (Plan §7), but a
    /// definite No from the table keeps its own reason, which tells the
    /// user more: the engine, the minimum version or the tier.
    #[tokio::test]
    async fn learned_unsupported_keeps_the_tables_reason_for_a_definite_no() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        caps.learn(&store, &gows, Action::PinMessage, Learned::Unsupported)
            .await
            .expect("learns");
        assert_eq!(
            caps.can(&gows, None, Action::PinMessage),
            Capability::No(Reason::EngineUnsupported)
        );

        // GOWS 2026.3.0 on CORE: below Merge's minimum and the tier cutoff.
        let old_core = facts(2, Engine::Gows, Some("2026.3.0"));
        for action in [Action::Merge, Action::SendMedia, Action::ChatsApi] {
            caps.learn(&store, &old_core, action, Learned::Unsupported)
                .await
                .expect("learns");
        }
        assert_eq!(
            caps.can(&old_core, None, Action::Merge),
            Capability::No(Reason::VersionTooOld {
                min: WahaVersion::V2026_3_1
            })
        );
        assert_eq!(
            caps.can(&old_core, None, Action::SendMedia),
            Capability::No(Reason::TierLimit)
        );
        // A control: on a ✓ cell the learned answer still wins.
        assert_eq!(caps.can(&old_core, None, Action::ChatsApi), LEARNED_NO);

        // It still wins over a session condition: the server lacks the
        // route, so turning the store on wouldn't help.
        let noweb = facts(3, Engine::Noweb, Some("2026.10.1"));
        caps.learn(&store, &noweb, Action::ChatsApi, Learned::Unsupported)
            .await
            .expect("learns");
        let off = SessionFacts::from_config_json(Some(r#"{"noweb":{"store":{"enabled":false}}}"#));
        assert_eq!(caps.can(&noweb, Some(&off), Action::ChatsApi), LEARNED_NO);
    }

    #[tokio::test]
    async fn learned_unsupported_applies_only_to_its_server() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let first = facts(1, Engine::Webjs, Some("2026.10.1"));
        let second = facts(2, Engine::Webjs, Some("2026.10.1"));
        caps.learn(&store, &first, Action::PinMessage, Learned::Unsupported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&first, None, Action::PinMessage), LEARNED_NO);
        assert_eq!(caps.can(&second, None, Action::PinMessage), YES);
    }

    #[tokio::test]
    async fn learned_supported_turns_an_unknown_into_yes() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        assert_eq!(caps.can(&gows, None, Action::Forward), UNKNOWN);
        caps.learn(&store, &gows, Action::Forward, Learned::Supported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&gows, None, Action::Forward), YES);

        // An unknown engine, and a `?` cell with an unknown version.
        let unknown_engine = facts(2, Engine::Unknown, Some("2026.10.1"));
        caps.learn(&store, &unknown_engine, Action::Merge, Learned::Supported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&unknown_engine, None, Action::Merge), YES);
        let unversioned = facts(3, Engine::Webjs, None);
        assert_eq!(
            caps.can(&unversioned, None, Action::MessageCapping),
            UNKNOWN
        );
        caps.learn(
            &store,
            &unversioned,
            Action::MessageCapping,
            Learned::Supported,
        )
        .await
        .expect("learns");
        assert_eq!(caps.can(&unversioned, None, Action::MessageCapping), YES);
    }

    /// A success is learned per server; it never lifts a static `No` or
    /// a session's config condition, which belongs to each session.
    #[tokio::test]
    async fn learned_supported_never_lifts_a_session_condition_or_a_static_no() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        caps.learn(&store, &gows, Action::Forward, Learned::Supported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&gows, None, Action::Forward), YES, "a control");

        caps.learn(&store, &gows, Action::PinMessage, Learned::Supported)
            .await
            .expect("learns");
        assert_eq!(
            caps.can(&gows, None, Action::PinMessage),
            Capability::No(Reason::EngineUnsupported)
        );

        let noweb = facts(2, Engine::Noweb, Some("2026.10.1"));
        caps.learn(&store, &noweb, Action::ChatsApi, Learned::Supported)
            .await
            .expect("learns");
        let off = SessionFacts::from_config_json(Some(r#"{"noweb":{"store":{"enabled":false}}}"#));
        assert_eq!(
            caps.can(&noweb, Some(&off), Action::ChatsApi),
            Capability::No(Reason::SessionConfig)
        );
        assert_eq!(caps.can(&noweb, None, Action::ChatsApi), UNKNOWN);

        let old_core = ServerFacts {
            version: Some(WahaVersion::parse("2026.3.0").expect("a CalVer version")),
            ..facts(3, Engine::Gows, None)
        };
        for action in [Action::Merge, Action::SendMedia] {
            caps.learn(&store, &old_core, action, Learned::Supported)
                .await
                .expect("learns");
        }
        assert_eq!(
            caps.can(&old_core, None, Action::Merge),
            Capability::No(Reason::VersionTooOld {
                min: WahaVersion::V2026_3_1
            })
        );
        assert_eq!(
            caps.can(&old_core, None, Action::SendMedia),
            Capability::No(Reason::TierLimit)
        );
    }

    #[tokio::test]
    async fn a_later_learned_answer_replaces_the_earlier_one() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        for (learned, expected) in [
            (Learned::Unsupported, LEARNED_NO),
            (Learned::Supported, YES),
            (Learned::Unsupported, LEARNED_NO),
        ] {
            caps.learn(&store, &gows, Action::Forward, learned)
                .await
                .expect("learns");
            assert_eq!(
                caps.can(&gows, None, Action::Forward),
                expected,
                "{learned:?}"
            );
        }
    }

    // ---- R6: engine and version tags --------------------------------------

    #[tokio::test]
    async fn learned_answers_are_ignored_after_an_engine_or_version_change() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        let upgraded = facts(1, Engine::Gows, Some("2026.11.1"));
        let switched = facts(1, Engine::Wpp, Some("2026.10.1"));

        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(caps.can(&upgraded, None, Action::Forward), UNKNOWN);
        assert_eq!(caps.can(&switched, None, Action::Forward), YES);

        caps.learn(&store, &gows, Action::Forward, Learned::Supported)
            .await
            .expect("learns");
        assert_eq!(caps.can(&gows, None, Action::Forward), YES);
        assert_eq!(caps.can(&upgraded, None, Action::Forward), UNKNOWN);
        let unknown_engine = facts(1, Engine::Unknown, Some("2026.10.1"));
        assert_eq!(caps.can(&unknown_engine, None, Action::Forward), UNKNOWN);
    }

    #[tokio::test]
    async fn learning_on_a_new_version_drops_entries_from_the_old_one() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        let upgraded = facts(1, Engine::Gows, Some("2026.11.1"));
        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        caps.learn(
            &store,
            &upgraded,
            Action::CreateChannel,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
        assert_eq!(caps.can(&upgraded, None, Action::CreateChannel), LEARNED_NO);
        assert_eq!(caps.can(&upgraded, None, Action::Forward), UNKNOWN);
        assert_eq!(caps.can(&gows, None, Action::Forward), UNKNOWN);

        let reloaded = loaded(&store, &upgraded).await;
        assert_eq!(
            reloaded.can(&upgraded, None, Action::CreateChannel),
            LEARNED_NO
        );
        assert_eq!(reloaded.can(&upgraded, None, Action::Forward), UNKNOWN);
    }

    // ---- AC5: reloads ------------------------------------------------------

    #[tokio::test]
    async fn memory_store_learned_answer_survives_a_reload() {
        let store = MemoryLearnedStore::new();
        let gows = gows();
        let caps = loaded(&store, &gows).await;
        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        caps.learn(&store, &gows, Action::CreateChannel, Learned::Supported)
            .await
            .expect("learns");

        let reloaded = loaded(&store, &gows).await;
        assert_eq!(reloaded.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(reloaded.can(&gows, None, Action::CreateChannel), YES);
    }

    #[tokio::test]
    async fn memory_store_version_change_clears_learned_answers() {
        let store = MemoryLearnedStore::new();
        let gows = gows();
        let upgraded = facts(1, Engine::Gows, Some("2026.11.1"));
        let caps = loaded(&store, &gows).await;
        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        let control = loaded(&store, &gows).await;
        assert_eq!(control.can(&gows, None, Action::Forward), LEARNED_NO);

        let after_upgrade = loaded(&store, &upgraded).await;
        assert_eq!(after_upgrade.can(&upgraded, None, Action::Forward), UNKNOWN);
        let back = loaded(&store, &gows).await;
        assert_eq!(
            back.can(&gows, None, Action::Forward),
            UNKNOWN,
            "the stale answers were removed from the store, not only hidden"
        );
    }

    /// A failed probe (unknown engine or version) never wipes what was
    /// learned on a known one, and answers learned without a known engine
    /// and version stay in memory only.
    #[tokio::test]
    async fn facts_that_are_not_fully_known_never_replace_the_stored_answers() {
        let store = MemoryLearnedStore::new();
        let gows = gows();
        let caps = Caps::new();
        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");

        for partial in [
            facts(1, Engine::Gows, None),
            facts(1, Engine::Unknown, Some("2026.10.1")),
        ] {
            let probe_failed = loaded(&store, &partial).await;
            assert_eq!(probe_failed.can(&partial, None, Action::Forward), UNKNOWN);
            probe_failed
                .learn(
                    &store,
                    &partial,
                    Action::CreateChannel,
                    Learned::Unsupported,
                )
                .await
                .expect("learns");
            assert_eq!(
                probe_failed.can(&partial, None, Action::CreateChannel),
                LEARNED_NO,
                "in memory for this run"
            );
        }

        let reloaded = loaded(&store, &gows).await;
        assert_eq!(reloaded.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(reloaded.can(&gows, None, Action::CreateChannel), YES);
    }

    /// A learn with partly known facts (a failed re-probe) replaces the
    /// answers in memory; `load` once the facts are known again brings
    /// back what was saved for them. The core calls `load` every time a
    /// server's facts change.
    #[tokio::test]
    async fn load_after_the_facts_are_known_again_restores_the_saved_answers() {
        let store = MemoryLearnedStore::new();
        let gows = gows();
        let caps = loaded(&store, &gows).await;
        caps.learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        let probe_failed = facts(1, Engine::Gows, None);
        caps.learn(
            &store,
            &probe_failed,
            Action::CreateChannel,
            Learned::Unsupported,
        )
        .await
        .expect("learns");
        assert_eq!(
            caps.can(&probe_failed, None, Action::CreateChannel),
            LEARNED_NO
        );

        caps.load(&store, &gows).await.expect("loads");
        assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(caps.can(&gows, None, Action::CreateChannel), YES);
    }

    /// `learn` before any `load` keeps what the store already had.
    #[tokio::test]
    async fn learning_without_a_load_keeps_the_stored_answers() {
        let store = MemoryLearnedStore::new();
        let gows = gows();
        Caps::new()
            .learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await
            .expect("learns");
        Caps::new()
            .learn(&store, &gows, Action::CreateChannel, Learned::Unsupported)
            .await
            .expect("learns");
        let reloaded = loaded(&store, &gows).await;
        assert_eq!(reloaded.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(reloaded.can(&gows, None, Action::CreateChannel), LEARNED_NO);
    }

    // ---- Ordering and failures ---------------------------------------------

    /// Two learns at once: the second changes memory only after the
    /// first's save is done, so the saves land in order and both answers
    /// reach the store.
    #[tokio::test]
    async fn concurrent_learns_apply_one_at_a_time_and_both_reach_the_store() {
        let (open, gate) = oneshot::channel();
        let store = GatedSaves {
            inner: MemoryLearnedStore::new(),
            gate: Mutex::new(Some(gate)),
        };
        let gows = gows();
        let caps = loaded(&store, &gows).await;
        let first = caps.learn(&store, &gows, Action::Forward, Learned::Unsupported);
        let second = caps.learn(&store, &gows, Action::CreateChannel, Learned::Unsupported);
        let check_then_open = async {
            // The first learn waits on its save, the second on the first.
            assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);
            assert_eq!(caps.can(&gows, None, Action::CreateChannel), YES);
            let _ = open.send(());
        };
        let (first, second, ()) = tokio::join!(first, second, check_then_open);
        first.expect("learns forward");
        second.expect("learns create channel");

        let reloaded = loaded(&store.inner, &gows).await;
        assert_eq!(reloaded.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(reloaded.can(&gows, None, Action::CreateChannel), LEARNED_NO);
    }

    /// A slow `load` never overwrites an answer learned while it waited.
    #[tokio::test]
    async fn a_slow_load_keeps_an_answer_learned_meanwhile() {
        let (open, gate) = oneshot::channel();
        let store = GatedLoads {
            inner: MemoryLearnedStore::new(),
            gate: Mutex::new(Some(gate)),
        };
        let gows = gows();
        let caps = Caps::new();
        let load = caps.load(&store, &gows);
        let learn = caps.learn(&store, &gows, Action::Forward, Learned::Unsupported);
        let opener = async {
            let _ = open.send(());
        };
        let (load, learn, ()) = tokio::join!(load, learn, opener);
        load.expect("loads");
        learn.expect("learns");
        assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);
        let reloaded = loaded(&store.inner, &gows).await;
        assert_eq!(reloaded.can(&gows, None, Action::Forward), LEARNED_NO);
    }

    // ---- Spec M2-02, R6: what the key may not do ----------------------------

    const KEY_NO: Capability = Capability::No(Reason::KeyScope);

    /// A 403 holds for the server's key: that action on that server only,
    /// until the key changes.
    #[test]
    fn a_forbidden_action_is_no_for_that_server_until_its_key_changes() {
        let caps = Caps::new();
        let (server, other) = (gows(), facts(2, Engine::Gows, Some("2026.10.1")));
        caps.forbid(server.id, Action::DeleteSession);
        assert_eq!(caps.can(&server, None, Action::DeleteSession), KEY_NO);
        assert_eq!(caps.can(&server, None, Action::StopSession), YES);
        assert_eq!(caps.can(&other, None, Action::DeleteSession), YES);
        // Another engine or version is the same key.
        let upgraded = facts(1, Engine::Gows, Some("2026.11.1"));
        assert_eq!(caps.can(&upgraded, None, Action::DeleteSession), KEY_NO);
        caps.clear_forbidden(server.id);
        assert_eq!(caps.can(&server, None, Action::DeleteSession), YES);
    }

    /// It overrides Yes and Unknown, never the table's own No.
    #[test]
    fn a_forbidden_action_keeps_the_tables_reason_for_a_definite_no() {
        let caps = Caps::new();
        let old = facts(1, Engine::Gows, Some("2024.8.0"));
        let unversioned = facts(1, Engine::Gows, None);
        for action in [Action::RestartSession, Action::StopSession] {
            caps.forbid(old.id, action);
        }
        let too_old = Capability::No(Reason::VersionTooOld {
            min: WahaVersion::V2024_9_1,
        });
        assert_eq!(caps.can(&old, None, Action::RestartSession), too_old);
        assert_eq!(caps.can(&old, None, Action::StopSession), KEY_NO);
        assert_eq!(caps.can(&unversioned, None, Action::RestartSession), KEY_NO);
    }

    /// A removed server's key is gone with it.
    #[tokio::test]
    async fn forget_drops_what_the_key_may_not_do() {
        let caps = Caps::new();
        let server = gows();
        caps.forbid(server.id, Action::DeleteSession);
        caps.forget(server.id).await;
        assert_eq!(caps.can(&server, None, Action::DeleteSession), YES);
    }

    #[test]
    fn each_reason_says_why_in_words() {
        let too_old = Reason::VersionTooOld {
            min: WahaVersion::V2024_9_1,
        };
        assert_eq!(
            too_old.to_string(),
            "the server is older than WAHA 2024.9.1"
        );
        assert_eq!(
            Reason::KeyScope.to_string(),
            "the server's API key may not do it"
        );
    }

    // ---- Spec M1-14, R7: a removed server ----------------------------------

    /// Forgetting a server drops its learned answers and nobody else's.
    #[tokio::test]
    async fn forget_drops_the_learned_answers_of_that_server_only() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let removed = facts(1, Engine::Webjs, Some("2026.10.1"));
        let kept = facts(2, Engine::Webjs, Some("2026.10.1"));
        for server in [&removed, &kept] {
            caps.learn(&store, server, Action::PinMessage, Learned::Unsupported)
                .await
                .expect("learns");
        }
        caps.forget(removed.id).await;
        assert_eq!(caps.can(&removed, None, Action::PinMessage), YES);
        assert_eq!(caps.can(&kept, None, Action::PinMessage), LEARNED_NO);
        assert!(
            !caps.slots_mut().contains_key(&removed.id),
            "no entry is left"
        );
    }

    /// An action's answer can arrive after its server was removed. Learning
    /// or loading it then would bring the setting back, with no server left
    /// to delete it with.
    #[tokio::test]
    async fn nothing_is_learned_loaded_or_saved_for_a_forgotten_server() {
        let store = MemoryLearnedStore::new();
        let caps = Caps::new();
        let gows = gows();
        caps.forget(gows.id).await;

        caps.learn(&store, &gows, Action::CreateChannel, Learned::Unsupported)
            .await
            .expect("does nothing");
        assert_eq!(caps.can(&gows, None, Action::CreateChannel), YES);
        assert_eq!(store.load(gows.id).await.expect("reads"), None);

        let mut stored = LearnedSet::new(&gows);
        stored.insert(Action::CreateChannel, Learned::Unsupported);
        store.save(gows.id, stored).await.expect("saves");
        caps.load(&store, &gows).await.expect("does nothing");
        assert_eq!(caps.can(&gows, None, Action::CreateChannel), YES);
    }

    /// `forget` waits for a save in progress, so a caller that deletes the
    /// stored set after it deletes what that save wrote too.
    #[tokio::test]
    async fn forget_waits_for_a_save_in_progress() {
        let (open, gate) = oneshot::channel();
        let store = GatedSaves {
            inner: MemoryLearnedStore::new(),
            gate: Mutex::new(Some(gate)),
        };
        let gows = gows();
        let caps = loaded(&store, &gows).await;
        let mut learn = pin!(caps.learn(&store, &gows, Action::Forward, Learned::Unsupported));
        assert!(poll_once(&mut learn).await.is_pending(), "its save waits");
        let mut forget = pin!(caps.forget(gows.id));
        assert!(
            poll_once(&mut forget).await.is_pending(),
            "waits for the save"
        );
        let _ = open.send(());
        learn.await.expect("learns");
        forget.await;
        assert_eq!(caps.can(&gows, None, Action::Forward), UNKNOWN);
    }

    /// A failed save returns the error and keeps the answer in memory; the
    /// next save writes it too.
    #[tokio::test]
    async fn a_failed_save_keeps_the_answer_and_the_next_save_stores_it() {
        let store = FailingSaves {
            inner: MemoryLearnedStore::new(),
            failures: AtomicUsize::new(1),
        };
        let gows = gows();
        let caps = loaded(&store, &gows).await;
        let failed = caps
            .learn(&store, &gows, Action::Forward, Learned::Unsupported)
            .await;
        assert!(
            matches!(failed, Err(CapsError::Store(StoreError::WriterGone))),
            "{failed:?}"
        );
        assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);

        caps.learn(&store, &gows, Action::CreateChannel, Learned::Unsupported)
            .await
            .expect("learns");
        let reloaded = loaded(&store.inner, &gows).await;
        assert_eq!(reloaded.can(&gows, None, Action::Forward), LEARNED_NO);
        assert_eq!(reloaded.can(&gows, None, Action::CreateChannel), LEARNED_NO);
    }

    /// A `learn` whose caller stops waiting (a timeout, a `select!`)
    /// once its save is queued: the store still lands that save, after
    /// the lock is free, as `Store::write` does. A `load` for a new
    /// version must still leave the new version's empty set on disk, so
    /// the old version's answers never come back (R6). Covers both saves
    /// in `learn`: the sync before the first load, and the plain save
    /// after it.
    #[tokio::test]
    async fn a_save_cancelled_after_it_was_queued_never_outlives_a_version_change() {
        let old = gows();
        let new = facts(1, Engine::Gows, Some("2026.11.1"));
        for load_first in [false, true] {
            let store = QueuedSaves::new();
            let caps = Caps::new();
            if load_first {
                // Nothing stored and nothing learned: nothing to save.
                caps.load(&store, &old).await.expect("loads");
            }
            cancel_once_queued(
                &store,
                caps.learn(&store, &old, Action::Forward, Learned::Unsupported),
                &format!("load_first {load_first}"),
            )
            .await;

            run_committing(&store, caps.load(&store, &new))
                .await
                .expect("loads");

            assert_eq!(
                store.landed.load(new.id).await.expect("reads"),
                Some(LearnedSet::new(&new)),
                "load_first {load_first}: the new version's empty set landed last"
            );
            let downgraded = loaded(&store.landed, &old).await;
            assert_eq!(
                downgraded.can(&old, None, Action::Forward),
                UNKNOWN,
                "load_first {load_first}: the old answers were dropped"
            );
        }
    }

    /// Once a save that followed a cancelled one has finished, nothing
    /// is unfinished any more: a further `load` with nothing new saves
    /// nothing, and doesn't write on every re-probe.
    #[tokio::test]
    async fn a_finished_save_ends_the_extra_saves_after_a_cancelled_one() {
        let gows = gows();
        let store = QueuedSaves::new();
        let caps = loaded(&store, &gows).await;
        cancel_once_queued(
            &store,
            caps.learn(&store, &gows, Action::Forward, Learned::Unsupported),
            "the learn",
        )
        .await;
        store.commit().await;
        assert_eq!(store.saves(), 1, "the cancelled save landed");

        // The store holds the set now, but that save never told the
        // registry so: the next load saves once more.
        run_committing(&store, caps.load(&store, &gows))
            .await
            .expect("loads");
        assert_eq!(store.saves(), 2, "one save after the cancelled one");

        run_committing(&store, caps.load(&store, &gows))
            .await
            .expect("loads");
        assert_eq!(store.saves(), 2, "nothing new to save");
        assert_eq!(caps.can(&gows, None, Action::Forward), LEARNED_NO);
    }

    /// The stored set for `server`: `gows {Forward: Unsupported}`.
    fn forward_unsupported(server: &ServerFacts) -> LearnedSet {
        let mut set = LearnedSet::new(server);
        set.insert(Action::Forward, Learned::Unsupported);
        set
    }

    /// A `load` for a new version whose clear is cancelled once queued,
    /// then a `load` for the old version again: the read doesn't show
    /// the queued clear yet, but the old answers must stay dropped, in
    /// memory and on disk (R6: v1, v2, v1 finds none).
    #[tokio::test]
    async fn a_cancelled_clear_never_brings_old_answers_back_on_a_downgrade() {
        let old = gows();
        let new = facts(1, Engine::Gows, Some("2026.11.1"));
        let store = QueuedSaves::new();
        store
            .landed
            .save(old.id, forward_unsupported(&old))
            .await
            .expect("seeds");
        let caps = Caps::new();
        cancel_once_queued(&store, caps.load(&store, &new), "the upgrade's clear").await;

        run_committing(&store, caps.load(&store, &old))
            .await
            .expect("loads");

        assert_eq!(caps.can(&old, None, Action::Forward), UNKNOWN, "in memory");
        assert_eq!(
            store.landed.load(old.id).await.expect("reads"),
            Some(LearnedSet::new(&old)),
            "the old version's empty set landed last"
        );
    }

    /// A save cancelled once queued, then a `learn` with partly known
    /// facts (a failed re-probe) that replaces the set in memory: the
    /// next `load` for the known facts must bring the answer back, and
    /// keep it on disk, though the read doesn't show the queued save yet.
    #[tokio::test]
    async fn a_cancelled_save_is_kept_after_a_failed_re_probe_replaced_memory() {
        let gows = gows();
        let probe_failed = facts(1, Engine::Gows, None);
        let store = QueuedSaves::new();
        // Nothing stored and nothing learned: nothing to save.
        let caps = loaded(&store, &gows).await;
        cancel_once_queued(
            &store,
            caps.learn(&store, &gows, Action::Forward, Learned::Unsupported),
            "the learn",
        )
        .await;
        // Not fully known: memory only, no save.
        caps.learn(
            &store,
            &probe_failed,
            Action::CreateChannel,
            Learned::Unsupported,
        )
        .await
        .expect("learns");

        run_committing(&store, caps.load(&store, &gows))
            .await
            .expect("loads");

        assert_eq!(
            caps.can(&gows, None, Action::Forward),
            LEARNED_NO,
            "in memory"
        );
        assert_eq!(
            store.landed.load(gows.id).await.expect("reads"),
            Some(forward_unsupported(&gows)),
            "the answer is still on disk"
        );
    }

    /// The same as a cancelled clear, with a clear that failed: the next
    /// `load` saves what the failed save meant to hold, not the store's
    /// older set, so v1, v2, v1 still finds none.
    #[tokio::test]
    async fn a_failed_clear_never_brings_old_answers_back_on_a_downgrade() {
        let old = gows();
        let new = facts(1, Engine::Gows, Some("2026.11.1"));
        let store = FailingSaves {
            inner: MemoryLearnedStore::new(),
            failures: AtomicUsize::new(1),
        };
        store
            .inner
            .save(old.id, forward_unsupported(&old))
            .await
            .expect("seeds");
        let caps = Caps::new();
        let failed = caps.load(&store, &new).await;
        assert!(
            matches!(failed, Err(CapsError::Store(StoreError::WriterGone))),
            "{failed:?}"
        );

        caps.load(&store, &old).await.expect("loads");

        assert_eq!(caps.can(&old, None, Action::Forward), UNKNOWN, "in memory");
        assert_eq!(
            store.inner.load(old.id).await.expect("reads"),
            Some(LearnedSet::new(&old)),
            "the old version's empty set is on disk"
        );
    }

    /// What brings a server back to its old facts after a `learn` on new
    /// facts stopped at its read.
    #[derive(Debug, Clone, Copy)]
    enum BackToOld {
        /// A `load` for the old facts.
        Load,
        /// A `learn` on the old facts.
        Learn,
        /// A `learn` with partly known facts (a failed re-probe), then a
        /// `load` for the old facts.
        FailedProbeThenLoad,
    }

    impl BackToOld {
        const ALL: [Self; 3] = [Self::Load, Self::Learn, Self::FailedProbeThenLoad];

        /// Runs the steps back to `old`, and returns the set the store
        /// must then hold for it: none of the answers saved before the
        /// new facts.
        async fn run(
            self,
            caps: &Caps,
            store: &impl LearnedStore,
            old: &ServerFacts,
        ) -> LearnedSet {
            let mut expected = LearnedSet::new(old);
            match self {
                Self::Load => caps.load(store, old).await.expect("loads"),
                Self::Learn => {
                    caps.learn(store, old, Action::CreateChannel, Learned::Unsupported)
                        .await
                        .expect("learns");
                    expected.insert(Action::CreateChannel, Learned::Unsupported);
                }
                Self::FailedProbeThenLoad => {
                    let probe_failed = ServerFacts {
                        version: None,
                        ..old.clone()
                    };
                    caps.learn(
                        store,
                        &probe_failed,
                        Action::CreateChannel,
                        Learned::Unsupported,
                    )
                    .await
                    .expect("learns");
                    caps.load(store, old).await.expect("loads");
                }
            }
            expected
        }
    }

    /// A `learn` on a new version moves memory to it before it reads the
    /// store. If its caller stops waiting at the read, bringing the
    /// server back to the old version must not restore the old answers
    /// the read never got to replace, in memory or on disk (R6: v1, v2,
    /// v1 finds none).
    #[tokio::test]
    async fn a_learn_cancelled_at_its_read_never_brings_old_answers_back_on_a_downgrade() {
        let old = gows();
        let new = facts(1, Engine::Gows, Some("2026.11.1"));
        for back in BackToOld::ALL {
            // Kept alive: the first read waits on the gate for good.
            let (_open, gate) = oneshot::channel();
            let store = GatedLoads {
                inner: MemoryLearnedStore::new(),
                gate: Mutex::new(Some(gate)),
            };
            store
                .inner
                .save(old.id, forward_unsupported(&old))
                .await
                .expect("seeds");
            let caps = Caps::new();
            {
                let mut learn =
                    pin!(caps.learn(&store, &new, Action::CreateChannel, Learned::Unsupported));
                assert!(
                    poll_once(&mut learn).await.is_pending(),
                    "{back:?}: the learn waits on its read"
                );
            }

            let expected = back.run(&caps, &store, &old).await;

            assert_eq!(
                caps.can(&old, None, Action::Forward),
                UNKNOWN,
                "{back:?}: in memory"
            );
            assert_eq!(
                store.inner.load(old.id).await.expect("reads"),
                Some(expected),
                "{back:?}: on disk"
            );
        }
    }

    /// The same as a `learn` cancelled at its read, with a read that
    /// failed.
    #[tokio::test]
    async fn a_learn_whose_read_failed_never_brings_old_answers_back_on_a_downgrade() {
        let old = gows();
        let new = facts(1, Engine::Gows, Some("2026.11.1"));
        for back in BackToOld::ALL {
            let store = FailingLoads {
                inner: MemoryLearnedStore::new(),
                failures: AtomicUsize::new(1),
            };
            store
                .inner
                .save(old.id, forward_unsupported(&old))
                .await
                .expect("seeds");
            let caps = Caps::new();
            let failed = caps
                .learn(&store, &new, Action::CreateChannel, Learned::Unsupported)
                .await;
            assert!(
                matches!(failed, Err(CapsError::Store(StoreError::Io(_)))),
                "{back:?}: {failed:?}"
            );

            let expected = back.run(&caps, &store, &old).await;

            assert_eq!(
                caps.can(&old, None, Action::Forward),
                UNKNOWN,
                "{back:?}: in memory"
            );
            assert_eq!(
                store.inner.load(old.id).await.expect("reads"),
                Some(expected),
                "{back:?}: on disk"
            );
        }
    }

    /// A `learn` stopped at its read on the facts the stored set was
    /// saved for is no version change, so the next `load` for those
    /// facts keeps the stored answers, also after a failed re-probe in
    /// between.
    #[tokio::test]
    async fn a_learn_stopped_at_its_read_on_the_same_facts_keeps_the_stored_answers() {
        let gows = gows();
        let probe_failed = facts(1, Engine::Gows, None);
        for failed_probe in [false, true] {
            let (_open, gate) = oneshot::channel();
            let store = GatedLoads {
                inner: MemoryLearnedStore::new(),
                gate: Mutex::new(Some(gate)),
            };
            store
                .inner
                .save(gows.id, forward_unsupported(&gows))
                .await
                .expect("seeds");
            let caps = Caps::new();
            {
                let mut learn =
                    pin!(caps.learn(&store, &gows, Action::CreateChannel, Learned::Unsupported));
                assert!(
                    poll_once(&mut learn).await.is_pending(),
                    "failed_probe {failed_probe}: the learn waits on its read"
                );
            }
            let mut expected = forward_unsupported(&gows);
            if failed_probe {
                // Replaces the set in memory, CreateChannel included.
                caps.learn(
                    &store,
                    &probe_failed,
                    Action::MessageCapping,
                    Learned::Unsupported,
                )
                .await
                .expect("learns");
            } else {
                expected.insert(Action::CreateChannel, Learned::Unsupported);
            }

            caps.load(&store, &gows).await.expect("loads");

            assert_eq!(
                caps.can(&gows, None, Action::Forward),
                LEARNED_NO,
                "failed_probe {failed_probe}: in memory"
            );
            assert_eq!(
                store.inner.load(gows.id).await.expect("reads"),
                Some(expected),
                "failed_probe {failed_probe}: on disk"
            );
        }
    }

    /// A `learn` stopped at its read on the stored set's own facts, then
    /// a `learn` on new facts while reads still fail, then a `load` for
    /// the old facts: the new facts came in between, so the old answers
    /// must be gone (R6: v1, v2, v1 finds none).
    #[tokio::test]
    async fn a_learn_on_new_facts_after_one_stopped_at_its_read_drops_the_old_answers() {
        let old = gows();
        let new = facts(1, Engine::Gows, Some("2026.11.1"));
        let store = FailingLoads {
            inner: MemoryLearnedStore::new(),
            failures: AtomicUsize::new(2),
        };
        store
            .inner
            .save(old.id, forward_unsupported(&old))
            .await
            .expect("seeds");
        let caps = Caps::new();
        let failed = caps
            .learn(&store, &old, Action::CreateChannel, Learned::Unsupported)
            .await;
        assert!(failed.is_err(), "the first read fails: {failed:?}");
        // It may fail at its read too: what counts is what is kept.
        let _second = caps
            .learn(&store, &new, Action::CreateChannel, Learned::Unsupported)
            .await;
        store.failures.store(0, Ordering::SeqCst);

        caps.load(&store, &old).await.expect("loads");

        assert_eq!(caps.can(&old, None, Action::Forward), UNKNOWN, "in memory");
        assert_eq!(
            store.inner.load(old.id).await.expect("reads"),
            Some(LearnedSet::new(&old)),
            "on disk"
        );
    }

    // ---- R8, AC6: `can` is synchronous and holds no store --------------

    /// A plain test with no Tokio runtime: `can` needs none.
    #[test]
    fn can_answers_without_a_runtime() {
        let caps = Caps::new();
        let webjs = facts(1, Engine::Webjs, Some("2026.10.1"));
        assert_eq!(caps.can(&webjs, None, Action::PinMessage), YES);
    }

    /// Compile-time checks: `can` is a plain function of the registry, the
    /// facts and the action (no store, no future), the registry has no
    /// store type parameter, and it can be shared across tasks.
    #[test]
    fn can_is_sync_and_caps_is_send_and_sync_with_send_futures() {
        let _: fn(&Caps, &ServerFacts, Option<&SessionFacts>, Action) -> Capability = Caps::can;
        fn send_sync<T: Send + Sync>() {}
        send_sync::<Caps>();
        send_sync::<SettingsLearnedStore>();
        send_sync::<MemoryLearnedStore>();
        fn futures_are_send<S: LearnedStore>(caps: &Caps, store: &S, server: &ServerFacts) {
            fn send<T: Send>(_: &T) {}
            send(&caps.load(store, server));
            send(&caps.learn(store, server, Action::Forward, Learned::Supported));
        }
        let _ = futures_are_send::<SettingsLearnedStore>;
        let _ = futures_are_send::<MemoryLearnedStore>;
    }

    fn flags(config_json: Option<&str>) -> (Option<bool>, Option<bool>) {
        let facts = SessionFacts::from_config_json(config_json);
        (facts.noweb_store_enabled, facts.webjs_tags_events_on)
    }

    /// AC3: a config object gives each flag; anything but `true` is off,
    /// as WAHA defaults both to false (research engines §2.5, §8.1 item 5).
    #[test]
    fn session_facts_read_noweb_store_and_webjs_tags_from_config_json() {
        let cases = [
            (
                r#"{"noweb":{"store":{"enabled":true,"fullSync":false}}}"#,
                (Some(true), Some(false)),
            ),
            (
                r#"{"webjs":{"tagsEventsOn":true}}"#,
                (Some(false), Some(true)),
            ),
            (
                r#"{"noweb":{"store":{"enabled":true}},"webjs":{"tagsEventsOn":true}}"#,
                (Some(true), Some(true)),
            ),
            (
                r#"{"noweb":{"store":{"enabled":"true"}},"webjs":{"tagsEventsOn":1}}"#,
                (Some(false), Some(false)),
            ),
            (r#"{"noweb":{"store":true}}"#, (Some(false), Some(false))),
            (r#"{"webhooks":[]}"#, (Some(false), Some(false))),
            ("{}", (Some(false), Some(false))),
        ];
        for (config_json, expected) in cases {
            assert_eq!(flags(Some(config_json)), expected, "{config_json}");
        }
    }

    /// AC3: no config, or one that isn't a JSON object, leaves both flags
    /// unknown.
    #[test]
    fn session_facts_without_a_config_are_unknown() {
        assert_eq!(flags(None), (None, None));
        for config_json in ["null", "not json", "[1]", "\"text\"", "true", ""] {
            assert_eq!(flags(Some(config_json)), (None, None), "{config_json:?}");
        }
        // A positive control: an empty object is a config, with both off.
        assert_eq!(flags(Some("{}")), (Some(false), Some(false)));
    }

    /// The facts keep only the two flags, never the config, which can hold
    /// a proxy password.
    #[test]
    fn session_facts_never_keep_the_config_text() {
        let facts = SessionFacts::from_config_json(Some(
            r#"{"proxy":{"server":"h:1","password":"hunter2"},"noweb":{"store":{"enabled":true}}}"#,
        ));
        assert_eq!(facts.noweb_store_enabled, Some(true));
        assert!(!format!("{facts:?}").contains("hunter2"));
    }

    proptest! {
        /// `from_config_json` reads a column the app doesn't control: any
        /// text gives facts, never a panic.
        #[test]
        fn prop_session_facts_never_panic_on_any_text(text in "\\PC{0,64}") {
            let _ = SessionFacts::from_config_json(Some(&text));
        }

        /// Any JSON object gives both flags, each on only when it is
        /// `true`; any other JSON value gives neither.
        #[test]
        fn prop_session_facts_read_only_true_as_on(config in arb_config_json()) {
            let facts = SessionFacts::from_config_json(Some(&config.to_string()));
            if config.is_object() {
                let on = |pointer: &str| Some(config.pointer(pointer) == Some(&Value::Bool(true)));
                prop_assert_eq!(facts.noweb_store_enabled, on("/noweb/store/enabled"));
                prop_assert_eq!(facts.webjs_tags_events_on, on("/webjs/tagsEventsOn"));
            } else {
                prop_assert_eq!(facts, SessionFacts::default());
            }
        }
    }
}
