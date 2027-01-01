//! What crosses the bridge (Plan §4.10; spec M1-16): plain structs and enums.
//! flutter_rust_bridge scans this module and [`crate::api`].
//!
//! **No secret goes to Dart.** Only [`AddServerInput`] and [`ServerPatchInput`]
//! hold a key, and they only come from Dart. A session's config, the challenge
//! of a passkey and the name of a keychain entry stay in Rust.
//!
//! **Privacy.** Many types here hold phone numbers, names and free-form user
//! data. So they have `Debug` in tests only: nothing can log them by accident.
//!
//! Times are in Unix seconds, unless the field says something else. Whole
//! numbers are `i64` at most: `u64` would be a `BigInt` in Dart.

use std::fmt;

// ---- Starting ------------------------------------------------------------------

/// What Flutter passes to `init`. The folders are absolute paths, and are
/// created when they are missing.
pub struct InitConfig {
    /// For the database.
    pub app_data_dir: String,
    /// For downloaded media: the files are in its `media` folder.
    pub cache_dir: String,
    /// For the log files.
    pub logs_dir: String,
    /// The UI locale, for example `en` or `ar`. Nothing uses it yet.
    pub locale: String,
    /// The OS the app runs on: `macos`, `windows` or `linux`. For the log.
    pub platform: String,
}

/// What `init` returns.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct AppInfo {
    /// The version of the app.
    pub app_version: String,
    /// The version of `switchloft-core`.
    pub core_version: String,
    /// The version of the database's schema.
    pub schema_version: i64,
}

// ---- Errors ----------------------------------------------------------------------

/// Why a call failed, or what went wrong in the background.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct BridgeError {
    /// What kind of problem it is. The UI picks its text by this.
    pub code: ErrorCode,
    /// What happened, in English, for a detail line or a bug report. It never
    /// holds a key, a URL as typed, or the server's own words.
    pub message: String,
    /// The server's trace id, to find the request in WAHA's log.
    pub trace_id: Option<String>,
    /// For [`ErrorCode::Cooldown`]: in how many seconds it may be asked
    /// again. `None` for every other code.
    pub retry_after_secs: Option<i64>,
}

/// The kinds of problem.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum ErrorCode {
    /// The server doesn't know the API key.
    WrongKey,
    /// The key reaches one session only: ask for its name.
    NeedsSessionName,
    /// The key doesn't reach a session with the given name.
    ScopedSessionNotFound,
    /// Nothing answered: wrong address, no network, or too slow.
    Unreachable,
    /// The secure connection failed.
    Tls,
    /// Something answered, but it isn't WAHA.
    NotWaha,
    /// This server is already there.
    AlreadyAdded,
    /// The keychain has no key for this server: ask for it again.
    KeyMissing,
    /// This server, engine or version can't do it.
    Unsupported,
    /// The server got too many requests.
    RateLimited,
    /// The server failed, or gave an answer that makes no sense here.
    Server,
    /// The local database failed.
    Store,
    /// The keychain is locked, refused the app, or failed.
    Keychain,
    /// A bug, or a computer that is out of resources.
    Internal,

    /// `init` hasn't finished yet.
    NotInitialized,
    /// The URL as typed can't be used. The message says why.
    InvalidUrl,
    /// The API key is empty or has characters a key can't have.
    InvalidKey,
    /// Another argument can't be used, such as an id that isn't one.
    InvalidInput,
    /// There is no such server or session any more.
    NotFound,
    /// The API key may not do this.
    Forbidden,
    /// WhatsApp blocks messages to new contacts for now (463). Never try again
    /// automatically, and don't suggest a restart.
    ReachoutTimelock,
    /// The quota for new contacts is used up (475). The same holds.
    MessageCapped,
    /// The message isn't stored here, so nothing can be read around it.
    NotCached,
    /// A newer call for the same chat took over. Nothing to show.
    Cancelled,
    /// It was asked a moment ago, and may be asked again only after a while:
    /// `retry_after_secs` says when. A chat's picture refreshes once in 10
    /// minutes (spec M3-17, R7).
    Cooldown,
}

// ---- Servers ---------------------------------------------------------------------

/// Stands in for what was typed, in `Debug` output.
const HIDDEN: fmt::Arguments<'static> = format_args!("***");

/// What the user filled in to add a server.
pub struct AddServerInput {
    /// Made up by the caller. [`UiEvent::ProbeProgress`] has the same one.
    pub request_id: String,
    /// The server's name. Its host when missing or blank.
    pub name: Option<String>,
    /// The URL as typed.
    pub base_url: String,
    /// The API key as typed.
    pub api_key: String,
    /// The one session that a scoped key reaches.
    pub session_name: Option<String>,
}

impl fmt::Debug for AddServerInput {
    /// Without what was typed: a URL can hold a key or a password too.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AddServerInput")
            .field("request_id", &self.request_id)
            .field("base_url", &HIDDEN)
            .field("api_key", &HIDDEN)
            .finish_non_exhaustive()
    }
}

/// What to change about a server. What is missing stays as it is.
pub struct ServerPatchInput {
    /// The new name. A blank one resets it to the host.
    pub name: Option<String>,
    /// The new URL as typed.
    pub base_url: Option<String>,
    /// The new API key as typed.
    pub api_key: Option<String>,
}

impl fmt::Debug for ServerPatchInput {
    /// Without what was typed, like [`AddServerInput`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerPatchInput")
            .field("name", &self.name)
            .field("base_url", &self.base_url.as_ref().map(|_| HIDDEN))
            .field("api_key", &self.api_key.as_ref().map(|_| HIDDEN))
            .finish()
    }
}

/// A server.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ServerDto {
    /// The local id. It is never used again for another server.
    pub id: String,
    /// The name the user gave it.
    pub name: String,
    /// The URL, tidied up. It holds no password.
    pub base_url: String,
    /// The engine its sessions run on.
    pub engine: EngineDto,
    /// The WAHA version, for example `2026.10.1`. Missing until it is known.
    pub version: Option<String>,
    /// The WAHA tier. It only matters before 2026.6.1.
    pub tier: TierDto,
    /// The worker's name, when the server has one.
    pub worker_id: Option<String>,
    /// What the API key reaches. Missing when this build doesn't know the
    /// stored value.
    pub key_scope: Option<KeyScopeDto>,
    /// The live connection.
    pub connection: ConnectionDto,
    /// Whether the key and the messages cross the network in clear text.
    pub insecure_http: bool,
    /// How many sessions it has.
    pub session_count: u32,
    /// When it was last reached.
    pub last_seen_at: Option<i64>,
}

/// A WAHA engine.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum EngineDto {
    /// whatsapp-web.js in a browser.
    Webjs,
    /// WPPConnect in a browser.
    Wpp,
    /// Baileys, without a browser.
    Noweb,
    /// whatsmeow, without a browser.
    Gows,
    /// Not known yet, or an engine this build doesn't know.
    Unknown,
}

/// A WAHA tier.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum TierDto {
    /// WAHA Core.
    Core,
    /// WAHA Plus.
    Plus,
    /// Not known yet, or a tier this build doesn't know.
    Unknown,
}

/// What an API key reaches.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum KeyScopeDto {
    /// Every session.
    Admin,
    /// One session.
    Session {
        /// Its name.
        name: String,
    },
}

/// A server's live connection.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum ConnectionDto {
    /// Nothing has tried yet, or the server is being removed.
    NotStarted,
    /// It is opening for the first time.
    Connecting,
    /// It is open.
    Connected,
    /// It dropped or didn't open, and keeps trying.
    Reconnecting {
        /// Which try in a row comes next, from 1.
        attempt: u32,
        /// Why the last one failed.
        reason: DisconnectReasonDto,
    },
    /// The server refused the key: it needs a new one.
    AuthFailed,
    /// The keychain has no key for this server: ask for it again.
    KeyMissing,
    /// The key is there, but can't be read.
    KeyUnavailable {
        /// What to do about it.
        problem: KeyProblemDto,
    },
    /// This build can't use what is stored about the server.
    Unusable,
}

/// Why a connection dropped or didn't open.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum DisconnectReasonDto {
    /// The server refused the key.
    Unauthorized,
    /// The key may not open a connection.
    Forbidden,
    /// The server refused for another reason.
    Rejected {
        /// The HTTP status.
        status: u16,
    },
    /// The server closed it.
    Closed {
        /// The WebSocket close code; 1005 when there was none.
        code: u16,
    },
    /// Nothing came for too long.
    TimedOut,
    /// The network failed: refused, reset, or no secure connection.
    Network,
    /// The app opens it again, for example after a sleep.
    Reopening,
}

/// Why a key can't be read.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum KeyProblemDto {
    /// The encrypted file with the keys needs its passphrase.
    Locked,
    /// The keychain is locked, or the app may not use it.
    AccessDenied,
    /// This computer has no keychain the app can use.
    NoKeychain,
    /// Anything else.
    Failed,
}

// ---- Sessions ----------------------------------------------------------------------

/// Names a session.
#[derive(Clone, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct SessionRef {
    /// The server's id.
    pub server_id: String,
    /// The session's name.
    pub name: String,
}

/// What the user can do to a session.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum SessionActionDto {
    /// Start it.
    Start,
    /// Stop it, keeping its login and config.
    Stop,
    /// Stop it if it runs, then start it.
    Restart,
    /// Remove its login, keeping its config. A running session starts again
    /// and asks for a new QR code.
    Logout {
        /// Also delete what the session's apps stored. From WAHA 2026.8.2.
        purge_apps: bool,
    },
    /// Delete it on the server, with its login and config. It can't be
    /// undone.
    Delete,
}

/// Names a chat.
#[derive(Clone, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ChatRef {
    /// The server's id.
    pub server_id: String,
    /// The session's name.
    pub session: String,
    /// The chat's WhatsApp id.
    pub chat_id: String,
}

/// Which sessions to list.
pub struct SessionFilter {
    /// Only those of this server. Every server's when missing.
    pub server_id: Option<String>,
}

/// A session.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct SessionDto {
    /// The server's id.
    pub server_id: String,
    /// The session's name.
    pub name: String,
    /// What it is doing.
    pub status: SessionStatusDto,
    /// What comes with the status.
    pub status_data: StatusDataDto,
    /// When WAHA sent the status, by the server's clock, in Unix
    /// **milliseconds**. Missing when that isn't known.
    pub status_at: Option<i64>,
    /// The account's WhatsApp id, also while the session is stopped.
    pub me_id: Option<String>,
    /// The account's name.
    pub me_pushname: Option<String>,
    /// The session's metadata, as JSON text.
    pub metadata: Option<String>,
    /// An index into the six session colors.
    pub color: Option<u8>,
    /// The last activity.
    pub last_activity_at: Option<i64>,
    /// How many of its chats have unread messages (spec M3-07, R6).
    pub unread_chats: u32,
    /// The unread messages of its chats.
    pub unread_messages: u32,
    /// The unread mentions of the account in its chats.
    pub unread_mentions: u32,
}

/// The unread counts of every session, and their sums, for the first paint
/// (spec M3-07, R7). Later changes come with each `SessionUpsert`.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct UnreadSummaryDto {
    /// Each stored session's counts, by server and name: also the ones with
    /// none.
    pub per_session: Vec<SessionUnreadDto>,
    /// How many chats have unread messages, in every session.
    pub total_chats: u32,
    /// The unread messages of every session.
    pub total_messages: u32,
    /// The unread mentions of every session.
    pub total_mentions: u32,
}

/// One session's unread counts: like the ones in its [`SessionDto`].
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct SessionUnreadDto {
    /// The session.
    pub session: SessionRef,
    /// How many of its chats have unread messages.
    pub unread_chats: u32,
    /// The unread messages of its chats.
    pub unread_messages: u32,
    /// The unread mentions of the account in its chats.
    pub unread_mentions: u32,
}

/// Everything the detail panel shows of a session (spec M2-03). Nothing in it
/// is secret: not the API key, and nothing of the session's config but its
/// metadata.
///
/// The units are in the names: `_ms` is Unix milliseconds, `_s` Unix
/// seconds, and `_ns` a duration in nanoseconds.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct SessionDetailDto {
    /// The server's id.
    pub server_id: String,
    /// The session's name.
    pub name: String,
    /// What it is doing.
    pub status: SessionStatusDto,
    /// When WAHA sent the status, by the server's clock. Missing when that
    /// isn't known.
    pub status_at_ms: Option<i64>,
    /// The session's metadata, as JSON text.
    pub metadata: Option<String>,
    /// An index into the six session colors.
    pub color: Option<u8>,
    /// The last activity.
    pub last_activity_at_s: Option<i64>,
    /// Who is logged in, also while the session is stopped.
    pub me: Option<MeDto>,
    /// The engine of the session's server.
    pub engine: EngineDto,
    /// The server's WAHA version, for example `2026.10.1`. Missing until it is
    /// known.
    pub waha_version: Option<String>,
    /// The server's tier.
    pub tier: TierDto,
    /// The WAHA worker that runs the session.
    pub assigned_worker: Option<String>,
    /// WhatsApp's block on messages to new contacts, as last known.
    pub timelock: Option<TimelockDto>,
    /// WhatsApp's quota for new contacts, as last known.
    pub capping: Option<CappingDto>,
    /// Why the session failed, while it is failed and the engine said why.
    pub failure: Option<FailureDto>,
    /// The newest 20 changes of the status, newest first.
    pub history: Vec<StatusChangeDto>,
}

/// Who is logged in to a session.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MeDto {
    /// The account's WhatsApp id, `…@c.us`.
    pub id: String,
    /// The same account's `…@lid` id.
    pub lid: Option<String>,
    /// The id with the device number, for example `123:12@s.whatsapp.net`.
    pub jid: Option<String>,
    /// The account's name.
    pub push_name: Option<String>,
}

/// WhatsApp's block on messages to new contacts (463).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct TimelockDto {
    /// Whether it counts now.
    pub active: bool,
    /// When it ends.
    pub ends_at_s: Option<i64>,
    /// WhatsApp's name for this kind of block, as sent, for example
    /// `RESTRICT_ALL_COMPANIONS`.
    pub enforcement_type: String,
}

/// WhatsApp's quota for new contacts (475).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct CappingDto {
    /// How close the account is to it, as sent: `NONE`, `FIRST_WARNING`,
    /// `SECOND_WARNING`, `CAPPED` or one this build doesn't know.
    pub status: String,
    /// New chats allowed this cycle; `-1` means no limit.
    pub total: i64,
    /// New chats used this cycle.
    pub used: i64,
    /// When the cycle started.
    pub cycle_start_s: Option<i64>,
    /// When it ends.
    pub cycle_end_s: Option<i64>,
}

/// Why a session failed, as the engine said it (GOWS only).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct FailureDto {
    /// What happened, as sent, for example `TemporaryBan`.
    pub event: String,
    /// The `Code` of a temporary ban, for example 101.
    pub code: Option<i64>,
    /// The `Reason`: WhatsApp's code for a refused connection, for example
    /// 401.
    pub reason_code: Option<i64>,
    /// The `Expire` of a temporary ban, as sent: how long it lasts, counted
    /// from [`SessionDetailDto::status_at_ms`]. 0 means unknown.
    pub expire_ns: Option<i64>,
    /// The whole reason as the engine sent it, as JSON text. It is the
    /// engine's own words: show them, never log them.
    pub raw_json: String,
}

/// One change of a session's status.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct StatusChangeDto {
    /// The status.
    pub status: SessionStatusDto,
    /// When: by the server's clock when an event said it, by this
    /// computer's when the app saw it without one.
    pub ts_ms: i64,
    /// Why a `Failed` failed, as the engine said it, for example
    /// `TemporaryBan`.
    pub reason_event: Option<String>,
}

/// What a session is doing.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum SessionStatusDto {
    /// It is stopped.
    Stopped,
    /// It is starting, or connecting again.
    Starting,
    /// It waits for the user to scan a QR code.
    ScanQrCode,
    /// It waits for a passkey.
    PasskeyRequired,
    /// It waits for the user to compare a code with the phone.
    PasskeyConfirmationRequired,
    /// It works.
    Working,
    /// It failed.
    Failed,
    /// A status this build doesn't know.
    Unknown {
        /// As WAHA sent it.
        status: String,
    },
}

/// What comes with a session's status.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum StatusDataDto {
    /// Nothing, or something that stays in Rust: the challenge of a passkey,
    /// and data this build doesn't know.
    None,
    /// With `PasskeyConfirmationRequired`.
    PasskeyConfirmation {
        /// The code to compare with the phone. Show it, never log it.
        code: String,
    },
    /// With `Working`: WhatsApp restricts the account.
    Restricted {
        /// Messages to new contacts are blocked for a while (463).
        reachout_timelock: Option<ReachoutTimelockDto>,
        /// There is a quota for new contacts (475).
        message_capping: Option<MessageCappingDto>,
    },
    /// With `Failed`.
    Failed {
        /// Why, when the engine said it.
        reason: Option<FailedReasonDto>,
    },
}

/// WhatsApp's block on messages to new contacts.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ReachoutTimelockDto {
    /// WhatsApp's name for this kind of block.
    pub enforcement_type: String,
    /// Whether it counts now.
    pub is_active: bool,
    /// When it ends.
    pub ends_at: Option<i64>,
}

/// WhatsApp's quota for new contacts.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MessageCappingDto {
    /// How close the account is to it.
    pub status: CappingStatusDto,
    /// New chats allowed this cycle; `-1` means no limit.
    pub total_quota: i64,
    /// New chats used this cycle.
    pub used_quota: i64,
    /// When the cycle started.
    pub cycle_start: Option<i64>,
    /// When it ends.
    pub cycle_end: Option<i64>,
}

/// How close an account is to its quota.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum CappingStatusDto {
    /// Far away.
    None,
    /// The first warning.
    FirstWarning,
    /// The second warning.
    SecondWarning,
    /// It is used up.
    Capped,
    /// A status this build doesn't know.
    Unknown {
        /// As WAHA sent it.
        status: String,
    },
}

/// Why a session failed.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct FailedReasonDto {
    /// What happened.
    pub event: FailedEventDto,
    /// WhatsApp's code for a refused connection, for example 401.
    pub failure_code: Option<i64>,
    /// WhatsApp's code for a temporary ban, for example 101.
    pub ban_code: Option<i64>,
    /// How long the ban lasts, in seconds, counted from
    /// [`SessionDto::status_at`]. Missing when that isn't known.
    pub ban_seconds: Option<i64>,
    /// The engine's own words.
    pub message: Option<String>,
}

/// What made a session fail.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum FailedEventDto {
    /// The account was logged out, on the phone or by WhatsApp.
    LoggedOut,
    /// The account is banned for a while.
    TemporaryBan,
    /// WhatsApp doesn't take this engine version any more.
    ClientOutdated,
    /// Something else uses the same session.
    StreamReplaced,
    /// WhatsApp refused the connection for another reason.
    ConnectFailure,
    /// The engine couldn't renew its token.
    CatRefreshError,
    /// Something this build doesn't know.
    Unknown {
        /// As the engine sent it.
        event: String,
    },
}

// ---- Capabilities --------------------------------------------------------------------

/// What can be done with a session.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct CapsDto {
    /// One answer for each [`ActionDto`], in that order.
    pub capabilities: Vec<CapabilityDto>,
}

/// Whether one action can be done.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct CapabilityDto {
    /// The action.
    pub action: ActionDto,
    /// The answer.
    pub support: SupportDto,
}

/// Whether an action can be done.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum SupportDto {
    /// Offer it.
    Yes,
    /// Hide it, or say why it can't be done. Never let it fail.
    No {
        /// Why.
        reason: UnsupportedReasonDto,
    },
    /// Nobody knows. Offer it: the first try shows.
    Unknown,
}

/// Why an action can't be done.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum UnsupportedReasonDto {
    /// The engine doesn't have it.
    Engine,
    /// The server is too old.
    VersionTooOld {
        /// The first version that has it.
        min: String,
    },
    /// The server's tier doesn't have it.
    Tier,
    /// The session's config turns it off.
    SessionConfig,
    /// The server said so when it was tried.
    Learned,
    /// The server's API key may not do it: the server said so when it was
    /// tried. It holds until the key changes, or the app starts again.
    KeyScope,
}

/// What a session may be able to do. `switchloft_core::caps::Action` says
/// what each one needs.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum ActionDto {
    /// The chat list, the history and the contacts.
    ChatsApi,
    /// One chat for the two ids of a person, on the server.
    Merge,
    /// Fill a gap in every chat with one request.
    GapFillAllMessages,
    /// Give a message its id before it is sent.
    PregeneratedMessageId,
    /// Hear about read receipts and who is typing.
    AckPresenceEvents,
    /// Archive a chat, and take it back.
    ArchiveChat,
    /// Delete a chat.
    DeleteChat,
    /// Hear that a chat was archived elsewhere.
    ChatArchiveEvent,
    /// Star a message.
    StarMessage,
    /// Pin a message.
    PinMessage,
    /// Forward a message.
    Forward,
    /// Read a contact's About text.
    ContactAbout,
    /// Block a contact.
    BlockContact,
    /// Hear about changed labels.
    LabelEvents,
    /// Pair with a passkey.
    PasskeyPairing,
    /// Know that messages to new contacts are blocked.
    ReachoutTimelock,
    /// Know the quota for new contacts.
    MessageCapping,
    /// Answer requests to join a group.
    GroupJoinRequests,
    /// Send a sticker.
    SendSticker,
    /// Show and change the tags of group members.
    MemberTags,
    /// Follow or mute a channel.
    FollowMuteChannel,
    /// Create a channel.
    CreateChannel,
    /// Pick who sees a status.
    StatusAudience,
    /// Send an event and answer one.
    EventMessages,
    /// See the session's browser.
    SessionScreenshot,
    /// Make API keys that reach one session.
    ScopedApiKeys,
    /// Have more than one session on the server.
    MultipleSessions,
    /// Send images, files, voice notes and videos.
    SendMedia,
    /// Start a session.
    StartSession,
    /// Stop a session.
    StopSession,
    /// Restart a session.
    RestartSession,
    /// Log a session out.
    LogoutSession,
    /// Purge the data of the session's apps as it logs out.
    LogoutPurgeApps,
    /// Delete a session.
    DeleteSession,
    /// Not an action to offer: whether the server has the routes of each
    /// session. Without them, start and stop still work.
    LifecycleRoutes,
    /// Download received media. Without it, media shows as unavailable.
    DownloadMedia,
}

// ---- The inbox and its threads (spec M3-08) -----------------------------------------

/// Where the next page of a list starts. Pass it back as it came: what it
/// holds is the core's, and can change in a later version. A thread's
/// cursor is for its chat as it was named for that page only: after the
/// chat is named another way, such as by the other id of a merged `@lid`
/// and `@c.us` pair, start again from the newest page.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct Cursor {
    /// The place, as text only the core reads.
    pub value: String,
}

/// Which chats an `inbox` page lists, and from where. Status updates and
/// channels are never in it.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct InboxQuery {
    /// Only these sessions' chats; every session's when empty.
    pub sessions: Vec<SessionRef>,
    /// Only chats with unread messages.
    pub unread_only: bool,
    /// Only groups.
    pub groups_only: bool,
    /// Only chats with the label of this WAHA id, in their own session.
    pub label_id: Option<String>,
    /// `true` lists only archived chats; `false` leaves them out.
    pub archived: bool,
    /// [`ChatPage::next`] of the page before; none for the first page.
    pub cursor: Option<Cursor>,
    /// How many chats, at most 200. 0 counts as 1.
    pub limit: u32,
}

/// One page of the inbox.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ChatPage {
    /// The chats, newest last message first.
    pub items: Vec<ChatRowDto>,
    /// Where the next page starts: none when this is the last. A chat that
    /// gets a new message moves above it, and comes as an event.
    pub next: Option<Cursor>,
}

/// What a chat is.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum ChatKindDto {
    /// One person.
    Direct,
    /// A group.
    Group,
    /// A channel.
    Channel,
    /// A broadcast list.
    Broadcast,
    /// Status updates.
    Status,
}

/// One row of the inbox.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ChatRowDto {
    /// The chat.
    pub chat: ChatRef,
    /// The chat's number in this computer's store. With `last_ts` it is the
    /// inbox's order, both descending (newest first, then the higher `pk`):
    /// a list places a changed chat by them without a cursor. It means
    /// nothing else.
    pub pk: i64,
    /// What it is.
    pub kind: ChatKindDto,
    /// Its name: the chat's own, else the phone number, else the LID's
    /// number. "Switchloft" and every other text are the app's to translate.
    pub display_name: String,
    /// The avatar's file on this computer. None until the avatar cache
    /// stores one.
    pub avatar_path: Option<String>,
    /// The session's name.
    pub session_name: String,
    /// The session's color: an index into the six session colors.
    pub session_color: Option<u8>,
    /// The last message's time; 0 without one.
    pub last_ts: i64,
    /// The last message, when one is known.
    pub preview: Option<PreviewDto>,
    /// Unread messages, counted on this computer.
    pub unread: u32,
    /// Unread mentions of the account.
    pub unread_mentions: u32,
    /// Archived in the app.
    pub archived: bool,
    /// Muted now.
    pub muted: bool,
    /// A group the account is no longer a member of (spec M3-22, R8): its
    /// thread says so. Always false for other chats.
    pub left_group: bool,
}

/// A chat's last message, as its inbox row shows it.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct PreviewDto {
    /// What it is.
    pub kind: MessageKindDto,
    /// Its text or caption.
    pub text: Option<String>,
    /// Whether the account sent it.
    pub from_me: bool,
    /// Who sent it, in a group, when it isn't the account.
    pub sender_name: Option<String>,
    /// Its ticks.
    pub ack: Option<AckDto>,
    /// Whether it was deleted for everyone.
    pub revoked: bool,
}

/// What a message is.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum MessageKindDto {
    /// Text without media.
    Text,
    /// An image.
    Image,
    /// A video.
    Video,
    /// A voice note.
    Voice,
    /// Any other audio.
    Audio,
    /// A file of any other type.
    Document,
    /// A sticker.
    Sticker,
    /// A shared location.
    Location,
    /// Shared contacts.
    VCard,
    /// A poll.
    Poll,
    /// A line the app writes itself, such as a member who joined a group.
    System,
    /// A message this build can't show.
    Unknown,
}

/// A message's ticks.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum AckDto {
    /// Sending failed.
    Error,
    /// Not on the server yet: a clock.
    Pending,
    /// On WhatsApp's server: one grey tick.
    Server,
    /// On the recipient's device: two grey ticks.
    Device,
    /// Read: two blue ticks.
    Read,
    /// A voice note or video played.
    Played,
}

/// Which way a thread page reads from its cursor.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum Direction {
    /// Older messages, from [`MessagePage::older`]. Without a cursor: the
    /// newest page.
    Older,
    /// Newer messages, from [`MessagePage::newer`]. Without a cursor: the
    /// oldest stored page.
    Newer,
}

/// Names a stored message.
#[derive(Clone, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MsgRef {
    /// The server's id.
    pub server_id: String,
    /// The session's name.
    pub session: String,
    /// The message's WhatsApp id, `{fromMe}_{chat}_{id}[_{participant}]`.
    pub msg_id: String,
}

/// One page of a thread, oldest first.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MessagePage {
    /// The messages, oldest first.
    pub items: Vec<MessageDto>,
    /// Where to page back from with [`Direction::Older`]: none when the
    /// chat's history starts here. An older page can be empty before that:
    /// page back from here again.
    pub older: Option<Cursor>,
    /// Where to page on from with [`Direction::Newer`]: none at the newest
    /// stored message. Newer ones come as events.
    pub newer: Option<Cursor>,
}

/// A message.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MessageDto {
    /// The local row id: the key of its bubble.
    pub pk: i64,
    /// Its WhatsApp id, for [`MsgRef::msg_id`].
    pub msg_id: String,
    /// Whether the account sent it.
    pub from_me: bool,
    /// Who sent it, when that is known: also the account, for its own.
    pub sender: Option<PersonDto>,
    /// When it was sent.
    pub ts: i64,
    /// What it is.
    pub kind: MessageKindDto,
    /// Its text or caption.
    pub body: Option<String>,
    /// Whom it mentions. Empty until the engines' mentions are read.
    pub mentions: Vec<PersonDto>,
    /// Its ticks.
    pub ack: Option<AckDto>,
    /// Whether sending it failed.
    pub failed: bool,
    /// Whether it was edited.
    pub edited: bool,
    /// Whether it was deleted for everyone.
    pub revoked: bool,
    /// The message it answers.
    pub quoted: Option<QuotedDto>,
    /// Its reactions, one per emoji.
    pub reactions: Vec<ReactionDto>,
    /// Its media, when it has some.
    pub media: Option<MediaDto>,
    /// A shared location. A later task fills it.
    pub location: Option<LocationDto>,
    /// Shared contacts, as vCard text. A later task fills it.
    pub vcards: Option<Vec<String>>,
    /// A poll. A later task fills it.
    pub poll: Option<PollDto>,
    /// What a system line says. A later task fills it.
    pub system: Option<SystemDto>,
}

/// A person, with the name to show.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct PersonDto {
    /// Their WhatsApp id.
    pub id: String,
    /// Their name: see [`ChatRowDto::display_name`].
    pub display_name: String,
}

/// The message a message answers.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct QuotedDto {
    /// The quoted message, when it is stored in the same chat: jump to it
    /// with `messages_around`.
    pub msg: Option<MsgRef>,
    /// Who sent it, when that is known.
    pub sender_name: Option<String>,
    /// Its text.
    pub body: Option<String>,
    /// What it is.
    pub kind: MessageKindDto,
}

/// One emoji's reactions.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ReactionDto {
    /// The emoji.
    pub emoji: String,
    /// How many reacted with it.
    pub count: u32,
    /// Whether the account is one of them.
    pub mine: bool,
}

/// A message's media. Files are on this computer: never a URL.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MediaDto {
    /// The MIME type.
    pub mime: Option<String>,
    /// The file name, for documents.
    pub filename: Option<String>,
    /// The size in bytes, once the file is here.
    pub size: Option<i64>,
    /// The width in pixels, once the file is here.
    pub width: Option<u32>,
    /// The height in pixels, once the file is here.
    pub height: Option<u32>,
    /// How long it plays, in milliseconds, once the file is here.
    pub duration_ms: Option<i64>,
    /// Whether the file is here.
    pub state: MediaStateDto,
    /// The file. Showing it from here doesn't count as a use for the
    /// cache, which evicts the least recently used: `ensure_media` does.
    pub path: Option<String>,
    /// Its thumbnail's file, when it was made.
    pub thumb_path: Option<String>,
}

/// Whether a message's media file is here.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum MediaStateDto {
    /// Not downloaded yet.
    NotDownloaded,
    /// Here: see [`MediaDto::path`].
    Ready,
    /// The server couldn't download it. `ensure_media` tries again.
    Failed,
    /// The server can't download media at all, as an old server of the free
    /// tier. Don't offer it.
    Unavailable,
}

/// Which file of a message's media.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum MediaVariant {
    /// The file as it was sent.
    Original,
    /// A tiny copy, about 32 pixels on its long edge, to blur while the rest
    /// loads. Images and stickers only.
    Thumb,
    /// About 480 pixels on its long edge, for a bubble. Images and stickers
    /// only.
    Preview,
}

/// A media file on this computer. Never a URL.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct MediaFileDto {
    /// Where it is: an absolute path.
    pub path: String,
    /// The original's width in pixels, for an image or a sticker, also for a
    /// thumbnail or preview: what the bubble is laid out by.
    pub width: Option<u32>,
    /// The original's height in pixels, like `width`.
    pub height: Option<u32>,
    /// How many bytes this file has.
    pub bytes: i64,
    /// What this file is: the original's MIME type, or `image/jpeg` or
    /// `image/png` for a thumbnail or preview.
    pub mime: Option<String>,
}

/// How much disk Switchloft uses (spec M3-13, R1), for Settings › Storage.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct StorageUsageDto {
    /// The media cache's files, summed as its limit counts them: the
    /// originals, whose thumbnails and previews go with them.
    pub media_bytes: i64,
    /// How many files the media cache holds.
    pub media_files: i64,
    /// The database: `store.db` and its WAL.
    pub db_bytes: i64,
    /// The media cache's limit: the `storage.media_cache_max_bytes` setting,
    /// or its default of 2 GiB.
    pub cap_bytes: i64,
}

/// What clearing the media cache did (spec M3-13, R6, R7).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ClearResultDto {
    /// The deleted files' sizes, summed like [`StorageUsageDto::media_bytes`].
    pub freed_bytes: i64,
    /// The files the OS wouldn't delete now, as Windows doesn't while a
    /// viewer has one open. They stay cached; a later clear tries again.
    pub skipped_files: i64,
}

/// A shared location.
#[derive(Clone, PartialEq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct LocationDto {
    /// Degrees north.
    pub latitude: f64,
    /// Degrees east.
    pub longitude: f64,
    /// The place's name.
    pub name: Option<String>,
    /// Its address.
    pub address: Option<String>,
    /// Whether it is a live location.
    pub live: bool,
}

/// A poll.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct PollDto {
    /// The question.
    pub question: String,
    /// The answers to pick from.
    pub options: Vec<String>,
}

/// What a system line says.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct SystemDto {
    /// What happened, for example `join`.
    pub action: String,
    /// Whom it happened to.
    pub participants: Vec<PersonDto>,
}

// ---- Settings -------------------------------------------------------------------------

/// A setting of the user.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct SettingDto {
    /// What `set_setting` calls its key, for example `appearance.theme`.
    pub name: String,
    /// The value, as JSON text.
    pub value_json: String,
}

// ---- Groups (spec M3-22) ---------------------------------------------------------

/// What a group's drawer shows, as it is stored on this computer (R2, R5,
/// R8, R9). Nothing is known before the first refresh: then `loading` is
/// true, or `unavailable` says why there is nothing.
///
/// **Privacy:** user content and, in `owner`, a phone number.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct GroupInfoDto {
    /// The group.
    pub chat: ChatRef,
    /// Its name.
    pub subject: Option<String>,
    /// Its description, as WhatsApp formats it, with links.
    pub description: Option<String>,
    /// Who created it, as WAHA names them.
    pub owner: Option<String>,
    /// Its invite link: shown only when it is known.
    pub invite: Option<String>,
    /// `false` means only admins send messages.
    pub members_can_send_messages: Option<bool>,
    /// `false` means only admins add members.
    pub members_can_add_new_member: Option<bool>,
    /// `true` means admins approve new members.
    pub new_members_approval_required: Option<bool>,
    /// How many members are stored.
    pub member_count: u32,
    /// Whether the account is still a member.
    pub is_member: bool,
    /// Whether the account is one of its admins.
    pub me_is_admin: bool,
    /// Whether a refresh from the server runs now. When it ends, the group's
    /// chat comes as `ChatChanged`: read this again then.
    pub loading: bool,
    /// Why there are no details: nothing is stored, and the last refresh
    /// failed. `None` while something is stored.
    pub unavailable: Option<GroupUnavailableDto>,
}

/// Why a group's details couldn't be fetched (R9).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum GroupUnavailableDto {
    /// The server or its engine doesn't have them.
    NotSupported,
    /// The server isn't connected, or didn't answer.
    Network,
    /// The server failed.
    Server {
        /// The HTTP status, when there was one.
        status: Option<u16>,
    },
}

/// A member's role, as the drawer badges it (R6).
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum GroupRoleDto {
    /// The group's creator: "Owner".
    SuperAdmin,
    /// "Group admin".
    Admin,
    /// No badge.
    Participant,
}

/// One member of a group (R6, R7). The drawer shows the saved `name`, else
/// `~pushname`, else the phone number from `pn`, else the LID's last digits.
///
/// **Privacy:** names and phone numbers.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ParticipantDto {
    /// Their id as WhatsApp sent it, `…@lid` or `…@c.us`.
    pub id: String,
    /// Their phone id, `…@c.us`, when known.
    pub pn: Option<String>,
    /// The name the account saved them under.
    pub name: Option<String>,
    /// The name they gave themselves.
    pub pushname: Option<String>,
    /// Their role.
    pub role: GroupRoleDto,
    /// Whether it is the account itself: "You".
    pub is_me: bool,
    /// Their direct chat in the same session, when there is one: a click
    /// opens it (R7).
    pub direct_chat: Option<ChatRef>,
    /// Their avatar's file on this computer. None until one is fetched.
    pub avatar_path: Option<String>,
}

/// One page of a group's members (R6).
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct ParticipantPageDto {
    /// The members: admins first, then by name.
    pub items: Vec<ParticipantDto>,
    /// Where the next page of the same query starts: none after the last.
    pub next: Option<Cursor>,
    /// How many members the group has, as stored.
    pub total: u32,
    /// How many of them the query matches.
    pub total_matching: u32,
}

// ---- Events ------------------------------------------------------------------------------

/// What changed since the last batch.
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub struct UiEventBatch {
    /// What changed, never none. Apply the events in this order.
    ///
    /// Mostly one event for each thing that changed. A session that went and
    /// came back has its `SessionRemoved` first, then its `SessionUpsert`. One
    /// that also went again may have `SessionRemoved` twice: a removal of a
    /// session that is gone already changes nothing. A chat is the same, with
    /// `ChatRemoved` and `ChatChanged` (spec M3-09, R11).
    ///
    /// Each thing keeps the place where it first changed, so a chat's
    /// `ChatChanged` can come before a `SessionRemoved` of its session in
    /// the same batch. A view drops a removed session's rows, also the ones
    /// it reads after the removal, until a `SessionUpsert` of that session
    /// comes: the store can still list them, as a session that the server's
    /// list leaves out keeps its chats in case it comes back.
    ///
    /// A chat's `MessagesChanged` is a thing of its own too (spec M3-10,
    /// R10): it keeps the place where the chat's messages first changed, so
    /// it can come before or after its chat's `ChatChanged` or
    /// `ChatRemoved`, or its session's `SessionRemoved`, in the same batch.
    pub events: Vec<UiEvent>,
}

/// One change. Most events have everything there is to know about their
/// thing, so the last one is enough. A `ChatChanged` says only which chat
/// changed and where it goes: read its row with `chat_rows`. A
/// `MessagesChanged` says only which messages of a chat changed: read them
/// with `message_rows`. A `SessionRemoved` or a `ChatRemoved` counts even
/// when a newer event of its thing comes: see [`UiEventBatch::events`].
#[derive(Clone, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum UiEvent {
    /// This server is new, or something about it changed. A server that was
    /// removed has no event: `remove_server` says when it is gone.
    ServerChanged(ServerDto),
    /// This session is new, more than its status changed, or its unread
    /// counts changed (spec M3-07, R6). When its `me_id` is another account
    /// than before, its chats are other ones now: a view that shows them reads
    /// them again (spec M1-15b, R2).
    SessionUpsert(SessionDto),
    /// Only this session's status changed, or what comes with it.
    SessionStatus {
        /// The session.
        session: SessionRef,
        /// Like [`SessionDto::status`].
        status: SessionStatusDto,
        /// Like [`SessionDto::status_data`].
        status_data: StatusDataDto,
        /// Like [`SessionDto::status_at`].
        status_at: Option<i64>,
    },
    /// This session is gone, on its own or with its server.
    SessionRemoved(SessionRef),
    /// How far an `add_server` call got. A batch has only the newest step of a
    /// call: every step before it is done.
    ProbeProgress {
        /// From [`AddServerInput::request_id`].
        request_id: String,
        /// The step.
        step: ProbeStepDto,
        /// How far it got.
        state: ProbeStateDto,
    },
    /// A message's media file, or its thumbnail or preview, is on this
    /// computer now (spec M3-12, R10). A batch has the newest of each file.
    MediaReady {
        /// The message.
        msg: MsgRef,
        /// Which file.
        variant: MediaVariant,
        /// Where it is: an absolute path.
        path: String,
        /// Like [`MediaFileDto::width`].
        width: Option<u32>,
        /// Like [`MediaFileDto::height`].
        height: Option<u32>,
    },
    /// This chat is new, or its row changed (spec M3-09, R11): read it with
    /// `chat_rows`. Only for chats the inbox can list: never a status chat or
    /// a channel. A batch has the newest change of each chat.
    ChatChanged {
        /// The chat.
        chat: ChatRef,
        /// Its last message's time now, like [`ChatRowDto::last_ts`].
        last_ts: i64,
        /// Like [`ChatRowDto::pk`]: with `last_ts`, where it goes.
        pk: i64,
    },
    /// These messages of this chat are new, or changed: their text, ticks,
    /// deletion, reactions or media (spec M3-10, R10). Only for chats the
    /// inbox can list: never a status update or a channel post.
    ///
    /// A view reads them with `message_rows`, at most 200 a call, so up to
    /// 500 told row ids take up to three calls. It reads the ones it shows,
    /// and also the ones it doesn't know: a new message, or one stored inside
    /// the range it shows, as by a gap-fill or a merge.
    ///
    /// A batch has one of these per chat, with every message that changed
    /// in it once, in the order they first changed, up to 500. Past that,
    /// `pks` is empty, which means "too many to tell": page the range the
    /// view shows again from its cursors, as rows can be new inside it, not
    /// only read again the ones it knows, and look for newer ones. A chat
    /// that another chat was merged into gets an empty list too: the merge
    /// moved the other chat's messages into it.
    MessagesChanged {
        /// The chat, as the inbox names it.
        chat: ChatRef,
        /// The messages' row ids, like [`MessageDto::pk`]. Empty means
        /// "too many to tell".
        pks: Vec<i64>,
    },
    /// This chat is gone (spec M3-09, R11). A chat that comes back in the
    /// same batch comes after its removal, as a [`UiEvent::ChatChanged`].
    ChatRemoved {
        /// The chat that is gone.
        chat: ChatRef,
        /// The chat of the same person that its messages are in now. A view
        /// that shows the old one switches to it.
        merged_into: Option<ChatRef>,
    },
    /// These people, who have no chat in this session, have a new avatar
    /// (spec M3-22): a group's drawer that lists one of them, by `id` or
    /// `pn`, reads its members again. A batch has one of these per session,
    /// with each id once.
    ContactAvatars {
        /// The session.
        session: SessionRef,
        /// Their ids.
        ids: Vec<String>,
    },
    /// Something went wrong in the background, or `init` hasn't finished yet.
    Error(BridgeError),
}

/// A step of adding a server, in order.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum ProbeStepDto {
    /// Tidy up the URL, and check it and the key.
    Normalize,
    /// Does WAHA answer?
    Ping,
    /// What does it run?
    Version,
    /// What does the key reach?
    Sessions,
    /// Store the key and the server.
    SaveKey,
    /// Start the live connection.
    Connect,
}

/// How far a step got.
#[derive(Clone, Copy, PartialEq, Eq)]
#[cfg_attr(test, derive(Debug, serde::Serialize))]
pub enum ProbeStateDto {
    /// It started.
    Running,
    /// It is done.
    Done,
    /// It failed, and the call with it.
    Failed,
}
