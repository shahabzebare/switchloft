//! The Plan §7 capability matrix as data (spec R2).
//!
//! One [`Rule`] per [`Action`], each with a comment quoting its Plan §7
//! row (or, for the session lifecycle, its research source), so a WAHA
//! change is reviewed in this one file. The rules follow
//! Plan §7, except where the spec (#33) lets research override it: delete
//! chat on NOWEB. Where research disagrees elsewhere, the rule still
//! follows Plan §7, and its comment and the [`Action`] docs say how.

use waha_types::{Engine, Tier, WahaVersion};

use super::{Action, Capability, Learned, Reason, ServerFacts, SessionFacts};

/// One engine's cell in a Plan §7 row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cell {
    /// `✓`
    Yes,
    /// `–`
    No,
    /// `?`: not stated in the docs.
    Unknown,
    /// Supported when the session's config meets the condition.
    Needs(SessionCondition),
}

/// A session config setting a cell depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionCondition {
    /// NOWEB `config.noweb.store.enabled`.
    NowebStoreEnabled,
    /// WEBJS `config.webjs.tagsEventsOn`.
    WebjsTagsEventsOn,
}

/// A tier condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TierGate {
    /// Not on tier CORE before this version.
    CoreBefore(WahaVersion),
}

/// A row's cells, one per engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Cells {
    pub(crate) webjs: Cell,
    pub(crate) wpp: Cell,
    pub(crate) noweb: Cell,
    pub(crate) gows: Cell,
}

impl Cells {
    /// The engine's cell. `None` for an engine this build doesn't know.
    fn get(self, engine: Engine) -> Option<Cell> {
        match engine {
            Engine::Webjs => Some(self.webjs),
            Engine::Wpp => Some(self.wpp),
            Engine::Noweb => Some(self.noweb),
            Engine::Gows => Some(self.gows),
            Engine::Unknown => None,
        }
    }
}

/// One row of the matrix: the action, its cells and its gates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rule {
    pub(crate) action: Action,
    pub(crate) cells: Cells,
    pub(crate) min_version: Option<WahaVersion>,
    pub(crate) tier: Option<TierGate>,
}

impl Rule {
    /// A rule with cells in WEBJS, WPP, NOWEB, GOWS order.
    const fn new(
        action: Action,
        [webjs, wpp, noweb, gows]: [Cell; 4],
        min_version: Option<WahaVersion>,
        tier: Option<TierGate>,
    ) -> Self {
        Self {
            action,
            cells: Cells {
                webjs,
                wpp,
                noweb,
                gows,
            },
            min_version,
            tier,
        }
    }
}

const Y: Cell = Cell::Yes;
const N: Cell = Cell::No;
const Q: Cell = Cell::Unknown;
/// NOWEB `config.noweb.store.enabled`.
const STORE: Cell = Cell::Needs(SessionCondition::NowebStoreEnabled);
/// WEBJS `config.webjs.tagsEventsOn`.
const TAGS: Cell = Cell::Needs(SessionCondition::WebjsTagsEventsOn);
/// Before 2026.6.1 the CORE tier allowed one session and no media.
const CORE_BEFORE_2026_6_1: Option<TierGate> = Some(TierGate::CoreBefore(WahaVersion::V2026_6_1));

/// The matrix: one rule per [`Action`], in Plan §7 row order. Cells are
/// WEBJS, WPP, NOWEB, GOWS. The comments quote Plan §7 (WAHA 2026.10.1
/// docs).
pub(crate) static TABLE: &[Rule] = &[
    // Plan §7 row: "Chats/messages/contacts APIs | ✓ | ✓ | store only | ✓ |
    // NOWEB needs `store.enabled`".
    Rule::new(Action::ChatsApi, [Y, Y, STORE, Y], None, None),
    // Plan §7 row: "`merge` (@lid + @c.us) | ✓ | ✓ | ✓ | ✓ | 2026.3.1".
    Rule::new(
        Action::Merge,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2026_3_1),
        None,
    ),
    // Plan §7 row: "Gap-fill `chats/all/messages` | – | – | ✓ | ✓".
    Rule::new(Action::GapFillAllMessages, [N, N, Y, Y], None, None),
    // Plan §7 row: "Pre-generated message id | ✓ | ✓ | ✓ | ✓ | 2026.4.3;
    // text/poll/location/vCard/forward only". Research doesn't confirm
    // WEBJS and WPP (sending §4 "not stated", apps §8.3 NOWEB and GOWS
    // only), but the spec allows a research override only for delete chat,
    // so this row follows Plan §7: see the Action docs.
    Rule::new(
        Action::PregeneratedMessageId,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2026_4_3),
        None,
    ),
    // Plan §7 row: "`message.ack` / `presence.update` | tagsEventsOn | ✓ |
    // ✓ | ✓".
    Rule::new(Action::AckPresenceEvents, [TAGS, Y, Y, Y], None, None),
    // Plan §7 row: "Archive / unarchive / delete chat | ✓ | ✓ | ✓ | –"
    // (archive and unarchive).
    Rule::new(Action::ArchiveChat, [Y, Y, Y, N], None, None),
    // Plan §7 row: "Archive / unarchive / delete chat | ✓ | ✓ | ✓ | –"
    // (delete). NOWEB follows research instead: receiving §5.1 and §8 mark
    // delete chat on WEBJS and WPP only.
    Rule::new(Action::DeleteChat, [Y, Y, N, N], None, None),
    // Plan §7 row: "`chat.archive` event | ✓ | – | – | –".
    Rule::new(Action::ChatArchiveEvent, [Y, N, N, N], None, None),
    // Plan §7 row: "Star message | ✓ | ✓ | ✓ | –".
    Rule::new(Action::StarMessage, [Y, Y, Y, N], None, None),
    // Plan §7 row: "Pin message | ✓ | – | ✓ | –".
    Rule::new(Action::PinMessage, [Y, N, Y, N], None, None),
    // Plan §7 row: "Forward | ✓ | ✓ | ✓ | ? | GOWS unconfirmed".
    Rule::new(Action::Forward, [Y, Y, Y, Q], None, None),
    // Plan §7 row: "Contact About / block | ✓ | ✓ | – | –" (About).
    Rule::new(Action::ContactAbout, [Y, Y, N, N], None, None),
    // Plan §7 row: "Contact About / block | ✓ | ✓ | – | –" (block).
    Rule::new(Action::BlockContact, [Y, Y, N, N], None, None),
    // Plan §7 row: "Label events `upsert/deleted` | – | – | ✓ | ✓".
    Rule::new(Action::LabelEvents, [N, N, Y, Y], None, None),
    // Plan §7 row: "Passkey pairing | – | – | – | ✓ | 2026.7" (2026.7.1,
    // spec R4).
    Rule::new(
        Action::PasskeyPairing,
        [N, N, N, Y],
        Some(WahaVersion::V2026_7_1),
        None,
    ),
    // Plan §7 row: "Reach-out timelock | ✓ | ? | ✓ | ✓ | 2026.7" (2026.7.1,
    // spec R4).
    Rule::new(
        Action::ReachoutTimelock,
        [Y, Q, Y, Y],
        Some(WahaVersion::V2026_7_1),
        None,
    ),
    // Plan §7 row: "Message capping | ? | ? | ? | ✓ | 2026.8; docs unclear
    // per engine" (2026.8.1, spec R4).
    Rule::new(
        Action::MessageCapping,
        [Q, Q, Q, Y],
        Some(WahaVersion::V2026_8_1),
        None,
    ),
    // Plan §7 row: "Group join requests | ✓ | ✓ | ✓ | ✓ | 2026.8
    // (WEBJS/WPP: create events only)" (2026.8.2, spec R4).
    Rule::new(
        Action::GroupJoinRequests,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2026_8_2),
        None,
    ),
    // Plan §7 row: "Stickers (send) | ✓ | ✓ | ✓ | ✓ | 2026.8" (2026.8.2,
    // spec R4).
    Rule::new(
        Action::SendSticker,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2026_8_2),
        None,
    ),
    // Plan §7 row: "Member tags | ✓ | – | ✓ | ✓ | 2026.10" (2026.10.1,
    // spec R4).
    Rule::new(
        Action::MemberTags,
        [Y, N, Y, Y],
        Some(WahaVersion::V2026_10_1),
        None,
    ),
    // Plan §7 row: "Follow / mute channel | – | ✓ | – | ✓".
    Rule::new(Action::FollowMuteChannel, [N, Y, N, Y], None, None),
    // Plan §7 row: "Create channel | – | ✓ | ✓ | ✓".
    Rule::new(Action::CreateChannel, [N, Y, Y, Y], None, None),
    // Plan §7 row: "Status audience list / delete status | – | – | ✓ | ✓ |
    // NOWEB needs store". Research channels §5 differs (WPP `?` for an
    // audience; NOWEB delete status without the store): see the Action docs.
    Rule::new(Action::StatusAudience, [N, N, STORE, Y], None, None),
    // Plan §7 row: "Event messages (RSVP) | – | – | – | ✓".
    Rule::new(Action::EventMessages, [N, N, N, Y], None, None),
    // Plan §7 row: "Session screenshot | ✓ | ✓ | – | –".
    Rule::new(Action::SessionScreenshot, [Y, Y, N, N], None, None),
    // Plan §7 row: "Scoped API keys | all | | | | 2026.4" (2026.4.3, spec R4).
    Rule::new(
        Action::ScopedApiKeys,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2026_4_3),
        None,
    ),
    // Plan §7 row: "Multiple sessions / media sending | all | | | | Before
    // 2026.6 the CORE tier allowed 1 session and no media" (sessions).
    Rule::new(
        Action::MultipleSessions,
        [Y, Y, Y, Y],
        None,
        CORE_BEFORE_2026_6_1,
    ),
    // Plan §7 row: "Multiple sessions / media sending | all | | | | Before
    // 2026.6 the CORE tier allowed 1 session and no media" (media).
    Rule::new(Action::SendMedia, [Y, Y, Y, Y], None, CORE_BEFORE_2026_6_1),
    // The session lifecycle (spec M2-02) isn't in Plan §7. Research sessions
    // §3.1 gives every engine each route ("WPNG"), and apps §8.3 dates the
    // per-session ones: "Granular Sessions API
    // (create/update/start/stop/logout/restart) | 2024.9.1". Start and stop
    // have a deprecated route before that (sessions §3.1); the others have
    // none that keeps the session (spec M2-02, R3).
    Rule::new(Action::StartSession, [Y, Y, Y, Y], None, None),
    Rule::new(Action::StopSession, [Y, Y, Y, Y], None, None),
    Rule::new(
        Action::RestartSession,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2024_9_1),
        None,
    ),
    Rule::new(
        Action::LogoutSession,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2024_9_1),
        None,
    ),
    // Research apps §2.2: logout with `{"apps":{"purge":true}}`, "Since
    // 2026.8.2".
    Rule::new(
        Action::LogoutPurgeApps,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2026_8_2),
        None,
    ),
    Rule::new(
        Action::DeleteSession,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2024_9_1),
        None,
    ),
    Rule::new(
        Action::LifecycleRoutes,
        [Y, Y, Y, Y],
        Some(WahaVersion::V2024_9_1),
        None,
    ),
    // Spec M3-12, design notes: "CORE servers older than 2026.6.1 may lack
    // media". Research apps §0 item 6: "Older servers can still report
    // `tier: "CORE"` and lack former Plus features."
    Rule::new(
        Action::DownloadMedia,
        [Y, Y, Y, Y],
        None,
        CORE_BEFORE_2026_6_1,
    ),
    // Spec M3-18, R5. Research receiving §5.1: `POST
    // …/chats/{chatId}/messages/read` "✔ ✔ ✔ⁿ ✔" (ⁿ: NOWEB requires the
    // store); apps §8.3: "Read messages API … 2025.4.2".
    Rule::new(
        Action::ReadMessages,
        [Y, Y, STORE, Y],
        Some(WahaVersion::V2025_4_2),
        None,
    ),
];

/// The rule for `action`. Tests check that every action has exactly one,
/// and that the table follows [`Action::ALL`], whose order is the
/// variants' declaration order, so an action's discriminant is its rule's
/// index. `None` if the table is ever out of order.
pub(crate) fn rule(action: Action) -> Option<&'static Rule> {
    TABLE
        .get(action as usize)
        .filter(|rule| rule.action == action)
}

impl SessionFacts {
    /// Whether the session's config meets `condition`; `None` without a
    /// config.
    fn meets(&self, condition: SessionCondition) -> Option<bool> {
        match condition {
            SessionCondition::NowebStoreEnabled => self.noweb_store_enabled,
            SessionCondition::WebjsTagsEventsOn => self.webjs_tags_events_on,
        }
    }
}

/// The rule's answer for this server and session (spec R3), given the
/// answer learned on this server's engine and version, if any (spec R5).
///
/// The checks run in R3's order, and any definite `No` wins over
/// `Unknown`: a `–` cell, then a known version below the minimum, then the
/// CORE tier limit, then a learned Unsupported, then a failed session
/// condition. A learned Unsupported (a 501 or 404) overrides a Yes or an
/// Unknown (Plan §7), but a definite No from the table keeps its own
/// reason, which tells the user more. It comes before the session
/// condition: the server lacks the action, whatever the session's config.
///
/// `Unknown` comes from a `?` cell, an unknown engine, an unknown version
/// where a minimum applies, or a session condition without a config. A
/// learned Supported clears only the first three: the session condition
/// belongs to each session, not to the server.
pub(crate) fn evaluate(
    rule: &Rule,
    server: &ServerFacts,
    session: Option<&SessionFacts>,
    learned: Option<Learned>,
) -> Capability {
    let cell = rule.cells.get(server.engine);
    if cell == Some(Cell::No) {
        return Capability::No(Reason::EngineUnsupported);
    }
    if let (Some(min), Some(version)) = (&rule.min_version, &server.version)
        && version < min
    {
        return Capability::No(Reason::VersionTooOld { min: min.clone() });
    }
    if let Some(TierGate::CoreBefore(cutoff)) = &rule.tier
        && server.tier == Tier::Core
        && server
            .version
            .as_ref()
            .is_some_and(|version| version < cutoff)
    {
        return Capability::No(Reason::TierLimit);
    }
    if learned == Some(Learned::Unsupported) {
        return Capability::No(Reason::LearnedUnsupported);
    }
    let server_unknown = matches!(cell, None | Some(Cell::Unknown))
        || (rule.min_version.is_some() && server.version.is_none());
    let mut unknown = server_unknown && learned != Some(Learned::Supported);
    if let Some(Cell::Needs(condition)) = cell {
        match session.and_then(|session| session.meets(condition)) {
            Some(false) => return Capability::No(Reason::SessionConfig),
            Some(true) => {}
            None => unknown = true,
        }
    }
    if unknown {
        Capability::Unknown
    } else {
        Capability::Yes
    }
}

#[cfg(test)]
mod tests {
    use waha_types::{Engine, ServerId, Tier, WahaVersion};

    use super::*;
    use crate::caps::{Caps, Reason};

    const ENGINES: [Engine; 4] = [Engine::Webjs, Engine::Wpp, Engine::Noweb, Engine::Gows];
    const YES: Capability = Capability::Yes;
    const UNKNOWN: Capability = Capability::Unknown;
    const NO_ENGINE: Capability = Capability::No(Reason::EngineUnsupported);
    const NO_CONFIG: Capability = Capability::No(Reason::SessionConfig);
    const NO_TIER: Capability = Capability::No(Reason::TierLimit);

    /// Every session condition on.
    const ALL_ON: &str = r#"{"noweb":{"store":{"enabled":true}},"webjs":{"tagsEventsOn":true}}"#;
    /// Every session condition off.
    const ALL_OFF: &str = r#"{"noweb":{"store":{"enabled":false}},"webjs":{"tagsEventsOn":false}}"#;

    /// Spec R4 (and spec M2-02, R3 and R5): each gated action, one build
    /// below its minimum, and the minimum.
    const GATES: [(Action, &str, &str); 15] = [
        (Action::Merge, "2026.3.0", "2026.3.1"),
        (Action::PregeneratedMessageId, "2026.4.2", "2026.4.3"),
        (Action::PasskeyPairing, "2026.7.0", "2026.7.1"),
        (Action::ReachoutTimelock, "2026.7.0", "2026.7.1"),
        (Action::MessageCapping, "2026.8.0", "2026.8.1"),
        (Action::GroupJoinRequests, "2026.8.1", "2026.8.2"),
        (Action::SendSticker, "2026.8.1", "2026.8.2"),
        (Action::MemberTags, "2026.10.0", "2026.10.1"),
        (Action::ScopedApiKeys, "2026.4.2", "2026.4.3"),
        (Action::RestartSession, "2024.9.0", "2024.9.1"),
        (Action::LogoutSession, "2024.9.0", "2024.9.1"),
        (Action::LogoutPurgeApps, "2026.8.1", "2026.8.2"),
        (Action::DeleteSession, "2024.9.0", "2024.9.1"),
        (Action::LifecycleRoutes, "2024.9.0", "2024.9.1"),
        (Action::ReadMessages, "2025.4.1", "2025.4.2"),
    ];

    fn version(text: &str) -> WahaVersion {
        WahaVersion::parse(text).unwrap_or_else(|e| panic!("{text} should parse: {e}"))
    }

    fn server_id() -> ServerId {
        "00000000000000000000000001".parse().expect("a valid ULID")
    }

    fn server(engine: Engine, version_text: Option<&str>, tier: Tier) -> ServerFacts {
        ServerFacts {
            id: server_id(),
            engine,
            version: version_text.map(version),
            tier,
        }
    }

    /// A current server: 2026.10.1, tier CORE, so no gate applies.
    fn current(engine: Engine) -> ServerFacts {
        server(engine, Some("2026.10.1"), Tier::Core)
    }

    fn session(config_json: &str) -> SessionFacts {
        SessionFacts::from_config_json(Some(config_json))
    }

    fn too_old(min: &str) -> Capability {
        Capability::No(Reason::VersionTooOld { min: version(min) })
    }

    /// `action` on WEBJS, WPP, NOWEB and GOWS, on a current server, with a
    /// session whose config is `config_json`.
    fn row_with(action: Action, config_json: &str) -> [Capability; 4] {
        let caps = Caps::new();
        let session = session(config_json);
        ENGINES.map(|engine| caps.can(&current(engine), Some(&session), action))
    }

    /// `action` on each engine, with every session condition on.
    fn row(action: Action) -> [Capability; 4] {
        row_with(action, ALL_ON)
    }

    // ---- R1, R2: the table's shape ------------------------------------

    #[test]
    fn every_action_has_exactly_one_rule() {
        for action in Action::ALL {
            let rules = TABLE.iter().filter(|rule| rule.action == action).count();
            assert_eq!(rules, 1, "{action:?}");
        }
        assert_eq!(TABLE.len(), Action::ALL.len());
        let order: Vec<Action> = TABLE.iter().map(|rule| rule.action).collect();
        assert_eq!(order, Action::ALL, "the table follows Plan §7 row order");
    }

    // ---- AC1: one test per Plan §7 row, all four engines ---------------

    /// Plan §7 row "Chats/messages/contacts APIs": ✓ ✓ store only ✓.
    #[test]
    fn chats_api_row_needs_the_store_on_noweb() {
        assert_eq!(row(Action::ChatsApi), [YES, YES, YES, YES]);
        assert_eq!(
            row_with(Action::ChatsApi, ALL_OFF),
            [YES, YES, NO_CONFIG, YES]
        );
    }

    /// Plan §7 row "`merge` (@lid + @c.us)": ✓ ✓ ✓ ✓, 2026.3.1.
    #[test]
    fn merge_row_is_yes_on_every_engine() {
        assert_eq!(row(Action::Merge), [YES, YES, YES, YES]);
    }

    /// Plan §7 row "Gap-fill `chats/all/messages`": – – ✓ ✓.
    #[test]
    fn gap_fill_row_is_noweb_and_gows_only() {
        assert_eq!(
            row(Action::GapFillAllMessages),
            [NO_ENGINE, NO_ENGINE, YES, YES]
        );
    }

    /// Plan §7 row "Pre-generated message id": ✓ ✓ ✓ ✓, 2026.4.3. The
    /// spec allows a research override only for delete chat, so WEBJS and
    /// WPP follow Plan §7 even though research sending §4 says "not stated".
    #[test]
    fn pregenerated_message_id_row_is_yes_on_every_engine() {
        assert_eq!(row(Action::PregeneratedMessageId), [YES, YES, YES, YES]);
    }

    /// Plan §7 row "`message.ack` / `presence.update`": tagsEventsOn ✓ ✓ ✓.
    #[test]
    fn ack_presence_events_row_needs_tags_events_on_webjs() {
        assert_eq!(row(Action::AckPresenceEvents), [YES, YES, YES, YES]);
        assert_eq!(
            row_with(Action::AckPresenceEvents, ALL_OFF),
            [NO_CONFIG, YES, YES, YES]
        );
    }

    /// Plan §7 row "Archive / unarchive / delete chat": ✓ ✓ ✓ –. Delete
    /// follows research receiving §5.1 and §8 instead: ✓ ✓ – –.
    #[test]
    fn archive_and_delete_chat_row_is_split_with_delete_on_webjs_and_wpp_only() {
        assert_eq!(row(Action::ArchiveChat), [YES, YES, YES, NO_ENGINE]);
        assert_eq!(row(Action::DeleteChat), [YES, YES, NO_ENGINE, NO_ENGINE]);
    }

    /// Plan §7 row "`chat.archive` event": ✓ – – –.
    #[test]
    fn chat_archive_event_row_is_webjs_only() {
        assert_eq!(
            row(Action::ChatArchiveEvent),
            [YES, NO_ENGINE, NO_ENGINE, NO_ENGINE]
        );
    }

    /// Plan §7 row "Star message": ✓ ✓ ✓ –.
    #[test]
    fn star_message_row_is_no_on_gows() {
        assert_eq!(row(Action::StarMessage), [YES, YES, YES, NO_ENGINE]);
    }

    /// Plan §7 row "Pin message": ✓ – ✓ –.
    #[test]
    fn pin_message_row_is_yes_on_webjs_and_noweb_only() {
        assert_eq!(row(Action::PinMessage), [YES, NO_ENGINE, YES, NO_ENGINE]);
    }

    /// Plan §7 row "Forward": ✓ ✓ ✓ ?.
    #[test]
    fn forward_row_is_unknown_on_gows() {
        assert_eq!(row(Action::Forward), [YES, YES, YES, UNKNOWN]);
    }

    /// Plan §7 row "Contact About / block": ✓ ✓ – –.
    #[test]
    fn contact_about_and_block_row_is_webjs_and_wpp_only() {
        for action in [Action::ContactAbout, Action::BlockContact] {
            assert_eq!(row(action), [YES, YES, NO_ENGINE, NO_ENGINE], "{action:?}");
        }
    }

    /// Plan §7 row "Label events `upsert/deleted`": – – ✓ ✓.
    #[test]
    fn label_events_row_is_noweb_and_gows_only() {
        assert_eq!(row(Action::LabelEvents), [NO_ENGINE, NO_ENGINE, YES, YES]);
    }

    /// Plan §7 row "Passkey pairing": – – – ✓, 2026.7.
    #[test]
    fn passkey_pairing_row_is_gows_only() {
        assert_eq!(
            row(Action::PasskeyPairing),
            [NO_ENGINE, NO_ENGINE, NO_ENGINE, YES]
        );
    }

    /// Plan §7 row "Reach-out timelock": ✓ ? ✓ ✓, 2026.7.
    #[test]
    fn reachout_timelock_row_is_unknown_on_wpp() {
        assert_eq!(row(Action::ReachoutTimelock), [YES, UNKNOWN, YES, YES]);
    }

    /// Plan §7 row "Message capping": ? ? ? ✓, 2026.8.
    #[test]
    fn message_capping_row_is_unknown_except_on_gows() {
        assert_eq!(
            row(Action::MessageCapping),
            [UNKNOWN, UNKNOWN, UNKNOWN, YES]
        );
    }

    /// Plan §7 row "Group join requests": ✓ ✓ ✓ ✓, 2026.8.
    #[test]
    fn group_join_requests_row_is_yes_on_every_engine() {
        assert_eq!(row(Action::GroupJoinRequests), [YES, YES, YES, YES]);
    }

    /// Plan §7 row "Stickers (send)": ✓ ✓ ✓ ✓, 2026.8.
    #[test]
    fn send_sticker_row_is_yes_on_every_engine() {
        assert_eq!(row(Action::SendSticker), [YES, YES, YES, YES]);
    }

    /// Plan §7 row "Member tags": ✓ – ✓ ✓, 2026.10.
    #[test]
    fn member_tags_row_is_no_on_wpp() {
        assert_eq!(row(Action::MemberTags), [YES, NO_ENGINE, YES, YES]);
    }

    /// Plan §7 row "Follow / mute channel": – ✓ – ✓.
    #[test]
    fn follow_mute_channel_row_is_wpp_and_gows_only() {
        assert_eq!(
            row(Action::FollowMuteChannel),
            [NO_ENGINE, YES, NO_ENGINE, YES]
        );
    }

    /// Plan §7 row "Create channel": – ✓ ✓ ✓.
    #[test]
    fn create_channel_row_is_no_on_webjs() {
        assert_eq!(row(Action::CreateChannel), [NO_ENGINE, YES, YES, YES]);
    }

    /// Plan §7 row "Status audience list / delete status": – – ✓ ✓, NOWEB
    /// needs the store.
    #[test]
    fn status_audience_row_is_gows_and_noweb_with_store() {
        assert_eq!(
            row(Action::StatusAudience),
            [NO_ENGINE, NO_ENGINE, YES, YES]
        );
        assert_eq!(
            row_with(Action::StatusAudience, ALL_OFF),
            [NO_ENGINE, NO_ENGINE, NO_CONFIG, YES]
        );
    }

    /// Plan §7 row "Event messages (RSVP)": – – – ✓.
    #[test]
    fn event_messages_row_is_gows_only() {
        assert_eq!(
            row(Action::EventMessages),
            [NO_ENGINE, NO_ENGINE, NO_ENGINE, YES]
        );
    }

    /// Plan §7 row "Session screenshot": ✓ ✓ – –.
    #[test]
    fn session_screenshot_row_is_webjs_and_wpp_only() {
        assert_eq!(
            row(Action::SessionScreenshot),
            [YES, YES, NO_ENGINE, NO_ENGINE]
        );
    }

    /// Plan §7 row "Scoped API keys": all, 2026.4.
    #[test]
    fn scoped_api_keys_row_is_yes_on_every_engine() {
        assert_eq!(row(Action::ScopedApiKeys), [YES, YES, YES, YES]);
    }

    /// Plan §7 row "Multiple sessions / media sending": all, CORE limits
    /// before 2026.6.
    #[test]
    fn multiple_sessions_and_media_row_is_yes_on_every_engine() {
        for action in [Action::MultipleSessions, Action::SendMedia] {
            assert_eq!(row(action), [YES, YES, YES, YES], "{action:?}");
        }
    }

    /// Spec M3-12: received media downloads on every engine; CORE servers
    /// before 2026.6.1 have a tier limit, like sending media.
    #[test]
    fn download_media_is_yes_on_every_engine_but_core_before_2026_6_1() {
        assert_eq!(row(Action::DownloadMedia), [YES, YES, YES, YES]);
        let caps = Caps::new();
        for engine in ENGINES {
            for old in ["2026.5.3", "2026.6.0", "2025.1.1"] {
                let core = server(engine, Some(old), Tier::Core);
                assert_eq!(
                    caps.can(&core, None, Action::DownloadMedia),
                    NO_TIER,
                    "{engine:?} {old}"
                );
            }
            let plus = server(engine, Some("2026.5.3"), Tier::Plus);
            assert_eq!(caps.can(&plus, None, Action::DownloadMedia), YES);
            let core = server(engine, Some("2026.6.1"), Tier::Core);
            assert_eq!(caps.can(&core, None, Action::DownloadMedia), YES);
            let unknown = server(engine, None, Tier::Core);
            assert_eq!(caps.can(&unknown, None, Action::DownloadMedia), YES);
        }
        assert_eq!(Action::DownloadMedia.as_str(), "download_media");
    }

    /// Spec M3-18, R5: `messages/read` on every engine, NOWEB with its
    /// store (research receiving §5.1: ✔ ✔ ✔ⁿ ✔), from 2025.4.2 (research
    /// apps §8.3, "Read messages API").
    #[test]
    fn read_messages_needs_the_store_on_noweb() {
        assert_eq!(row(Action::ReadMessages), [YES, YES, YES, YES]);
        assert_eq!(
            row_with(Action::ReadMessages, ALL_OFF),
            [YES, YES, NO_CONFIG, YES]
        );
        assert_eq!(Action::ReadMessages.as_str(), "read_messages");
    }

    /// Spec M2-02: research sessions §2.3 and §3.1 give every engine each
    /// lifecycle action.
    #[test]
    fn session_lifecycle_rows_are_yes_on_every_engine() {
        for action in [
            Action::StartSession,
            Action::StopSession,
            Action::RestartSession,
            Action::LogoutSession,
            Action::LogoutPurgeApps,
            Action::DeleteSession,
            Action::LifecycleRoutes,
        ] {
            assert_eq!(row(action), [YES, YES, YES, YES], "{action:?}");
        }
    }

    /// Spec M2-02, R3: a server before 2024.9.1 starts and stops through
    /// the deprecated routes, and can't restart, log out or delete.
    #[test]
    fn before_2024_9_1_only_start_and_stop_are_there() {
        let caps = Caps::new();
        let old = server(Engine::Gows, Some("2024.8.0"), Tier::Plus);
        for action in [Action::StartSession, Action::StopSession] {
            assert_eq!(caps.can(&old, None, action), YES, "{action:?}");
        }
        for action in [
            Action::RestartSession,
            Action::LogoutSession,
            Action::DeleteSession,
            Action::LifecycleRoutes,
        ] {
            assert_eq!(
                caps.can(&old, None, action),
                too_old("2024.9.1"),
                "{action:?}"
            );
        }
        assert_eq!(
            caps.can(&old, None, Action::LogoutPurgeApps),
            too_old("2026.8.2")
        );
    }

    // ---- AC2: minimum versions (R4) ------------------------------------

    #[test]
    fn minimum_versions_match_the_spec_table() {
        let mut gated: Vec<(Action, &str)> = TABLE
            .iter()
            .filter_map(|rule| Some((rule.action, rule.min_version.as_ref()?.as_str())))
            .collect();
        gated.sort();
        let mut expected: Vec<(Action, &str)> = GATES
            .iter()
            .map(|(action, _, min)| (*action, *min))
            .collect();
        expected.sort();
        assert_eq!(gated, expected);
    }

    #[test]
    fn one_build_below_each_minimum_is_too_old_and_the_minimum_is_yes() {
        let caps = Caps::new();
        for (action, below, min) in GATES {
            // GOWS has ✓ in every gated row.
            let old = server(Engine::Gows, Some(below), Tier::Core);
            assert_eq!(caps.can(&old, None, action), too_old(min), "{action:?}");
            let at_min = server(Engine::Gows, Some(min), Tier::Core);
            assert_eq!(caps.can(&at_min, None, action), YES, "{action:?}");
            let newer = server(Engine::Gows, Some("2027.1.1"), Tier::Core);
            assert_eq!(caps.can(&newer, None, action), YES, "{action:?}");
        }
    }

    #[test]
    fn an_unknown_version_is_unknown_only_where_a_minimum_applies() {
        let caps = Caps::new();
        let unversioned = server(Engine::Gows, None, Tier::Plus);
        let session = session(ALL_ON);
        for action in Action::ALL {
            let gated = GATES.iter().any(|(gated, _, _)| *gated == action);
            let expected = if gated {
                UNKNOWN
            } else {
                caps.can(&current(Engine::Gows), Some(&session), action)
            };
            assert_eq!(
                caps.can(&unversioned, Some(&session), action),
                expected,
                "{action:?}"
            );
        }
        // A positive control: an ungated ✓ cell stays Yes.
        assert_eq!(caps.can(&unversioned, None, Action::ChatsApi), YES);
    }

    // ---- AC3: session conditions ----------------------------------------

    #[test]
    fn noweb_store_off_is_session_config_on_is_yes_missing_is_unknown() {
        let caps = Caps::new();
        let noweb = current(Engine::Noweb);
        let off = session(r#"{"noweb":{"store":{"enabled":false}}}"#);
        let on = session(r#"{"noweb":{"store":{"enabled":true}}}"#);
        let no_config = SessionFacts::from_config_json(None);
        for action in [Action::ChatsApi, Action::StatusAudience] {
            assert_eq!(
                caps.can(&noweb, Some(&off), action),
                NO_CONFIG,
                "{action:?}"
            );
            assert_eq!(caps.can(&noweb, Some(&on), action), YES, "{action:?}");
            assert_eq!(
                caps.can(&noweb, Some(&no_config), action),
                UNKNOWN,
                "{action:?}"
            );
            assert_eq!(caps.can(&noweb, None, action), UNKNOWN, "{action:?}");
        }
    }

    #[test]
    fn webjs_tags_events_off_is_session_config_on_is_yes_missing_is_unknown() {
        let caps = Caps::new();
        let webjs = current(Engine::Webjs);
        let off = session(r#"{"webjs":{"tagsEventsOn":false}}"#);
        let on = session(r#"{"webjs":{"tagsEventsOn":true}}"#);
        let no_config = SessionFacts::from_config_json(None);
        let action = Action::AckPresenceEvents;
        assert_eq!(caps.can(&webjs, Some(&off), action), NO_CONFIG);
        assert_eq!(caps.can(&webjs, Some(&on), action), YES);
        assert_eq!(caps.can(&webjs, Some(&no_config), action), UNKNOWN);
        assert_eq!(caps.can(&webjs, None, action), UNKNOWN);
    }

    #[test]
    fn session_conditions_apply_only_to_their_engine() {
        let caps = Caps::new();
        let off = session(ALL_OFF);
        for (engine, action) in [
            (Engine::Webjs, Action::ChatsApi),
            (Engine::Wpp, Action::ChatsApi),
            (Engine::Gows, Action::ChatsApi),
            (Engine::Gows, Action::StatusAudience),
            (Engine::Wpp, Action::AckPresenceEvents),
            (Engine::Noweb, Action::AckPresenceEvents),
            (Engine::Gows, Action::AckPresenceEvents),
        ] {
            let facts = current(engine);
            assert_eq!(
                caps.can(&facts, Some(&off), action),
                YES,
                "{engine:?} {action:?}"
            );
            assert_eq!(caps.can(&facts, None, action), YES, "{engine:?} {action:?}");
        }
    }

    // ---- AC4 and R3: the tier gate ---------------------------------------

    #[test]
    fn send_media_and_multiple_sessions_on_core_before_2026_6_1_are_a_tier_limit() {
        let caps = Caps::new();
        for action in [Action::SendMedia, Action::MultipleSessions] {
            for engine in ENGINES {
                for old in ["2026.5.3", "2026.6.0", "2025.1.1"] {
                    let core = server(engine, Some(old), Tier::Core);
                    assert_eq!(
                        caps.can(&core, None, action),
                        NO_TIER,
                        "{action:?} {engine:?} {old}"
                    );
                }
            }
        }
    }

    #[test]
    fn send_media_on_plus_2026_5_and_on_core_2026_6_1_is_yes() {
        let caps = Caps::new();
        for engine in ENGINES {
            let plus = server(engine, Some("2026.5.3"), Tier::Plus);
            assert_eq!(caps.can(&plus, None, Action::SendMedia), YES, "{engine:?}");
            let core = server(engine, Some("2026.6.1"), Tier::Core);
            assert_eq!(caps.can(&core, None, Action::SendMedia), YES, "{engine:?}");
        }
    }

    /// R3 names the tier limit only for a known CORE version below
    /// 2026.6.1, and these rules have no minimum version, so any other
    /// tier or an unknown version gives Yes.
    #[test]
    fn the_tier_gate_needs_core_and_a_known_old_version() {
        let caps = Caps::new();
        let cases = [
            (Tier::Core, Some("2026.5.1"), NO_TIER),
            (Tier::Core, None, YES),
            (Tier::Unknown, Some("2026.5.1"), YES),
            (Tier::Unknown, None, YES),
            (Tier::Plus, None, YES),
        ];
        for (tier, version_text, expected) in cases {
            let facts = server(Engine::Gows, version_text, tier);
            for action in [Action::SendMedia, Action::MultipleSessions] {
                assert_eq!(
                    caps.can(&facts, None, action),
                    expected,
                    "{tier:?} {version_text:?} {action:?}"
                );
            }
        }
    }

    // ---- R3: unknown engines and precedence ------------------------------

    #[test]
    fn an_unknown_engine_gives_unknown() {
        let caps = Caps::new();
        let unknown_engine = current(Engine::Unknown);
        let session = session(ALL_ON);
        for action in Action::ALL {
            assert_eq!(
                caps.can(&unknown_engine, Some(&session), action),
                UNKNOWN,
                "{action:?}"
            );
        }
        // A known old version or tier still gives its definite No.
        let old = server(Engine::Unknown, Some("2026.3.0"), Tier::Core);
        assert_eq!(caps.can(&old, None, Action::Merge), too_old("2026.3.1"));
        assert_eq!(caps.can(&old, None, Action::SendMedia), NO_TIER);
    }

    #[test]
    fn a_definite_no_beats_an_unknown() {
        let caps = Caps::new();
        // A `?` cell and a known old version: too old.
        let wpp_old = server(Engine::Wpp, Some("2026.7.0"), Tier::Plus);
        assert_eq!(
            caps.can(&wpp_old, None, Action::ReachoutTimelock),
            too_old("2026.7.1")
        );
        let webjs_old = server(Engine::Webjs, Some("2026.8.0"), Tier::Plus);
        assert_eq!(
            caps.can(&webjs_old, None, Action::MessageCapping),
            too_old("2026.8.1")
        );
        // A `?` cell and an unknown version: still unknown.
        let webjs_unversioned = server(Engine::Webjs, None, Tier::Plus);
        assert_eq!(
            caps.can(&webjs_unversioned, None, Action::MessageCapping),
            UNKNOWN
        );
        // A `–` cell beats an unknown or old version.
        let webjs_old_for_passkey = server(Engine::Webjs, Some("2026.6.0"), Tier::Plus);
        assert_eq!(
            caps.can(&webjs_unversioned, None, Action::PasskeyPairing),
            NO_ENGINE
        );
        assert_eq!(
            caps.can(&webjs_old_for_passkey, None, Action::PasskeyPairing),
            NO_ENGINE
        );
    }
}
