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

mod table;

use serde_json::Value;
use waha_types::{Engine, ServerId, Tier, WahaVersion};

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
}

/// One action the UI may offer: one per Plan §7 row, with rows that cover
/// two actions split. `table.rs` says which engines, versions and tiers
/// support each.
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
    /// Unknown on WEBJS and WPP: research sending §4 says "not stated" for
    /// them, and apps §8.3 names only NOWEB and GOWS. Plan §7 marks every
    /// engine. An engine may ignore `id` without an error, so record
    /// `Learned::Supported` only when the returned message id is the one
    /// that was sent.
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
}

impl Action {
    /// Every action, in Plan §7 row order.
    pub const ALL: [Action; 28] = [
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
    ];
}

/// The capability registry.
///
/// It holds no store: [`Caps::can`] reads only memory.
#[derive(Debug, Default)]
pub struct Caps {}

impl Caps {
    /// An empty registry: nothing learned yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether `server`, and `session` when given, support `action`.
    ///
    /// Synchronous and without I/O (spec R8): it reads the static table and
    /// the answers learned in memory.
    pub fn can(
        &self,
        server: &ServerFacts,
        session: Option<&SessionFacts>,
        action: Action,
    ) -> Capability {
        table::rule(action).map_or(Capability::Unknown, |rule| {
            table::evaluate(rule, server, session)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
