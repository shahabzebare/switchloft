//! The groups in the running core, against `waha-mock`, a real `store.db`
//! and a fake clock (spec M3-22, AC1 to AC3, R6, R9). Nothing sleeps: the
//! tests wait for each refresh to end, and for events.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use switchloft_store::repo::groups::{self as stored, ROLE_SUPERADMIN};
use switchloft_store::repo::{aliases, sessions as stored_sessions};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;
use waha_mock::seed::{
    ENGLISH_CHAT, GROUP_CHAT, LID_CHAT, ME, ME_LID, MEMBER, MEMBER_LID, SESSION, UNKNOWN_LID,
};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer};

use super::*;
use crate::app::{App, Keys};
use crate::servers::{AddServer, ServerState};
use crate::sleep::tests::FakeClock;
use crate::sync::SyncPhase;

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-groups-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("creates the temp folder");
        Self(dir)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The core on a fake clock, with the mock's server added, its socket open
/// and its first sync done.
struct Harness {
    app: App,
    clock: Arc<FakeClock>,
    events: mpsc::UnboundedReceiver<UiEvent>,
    refreshed: broadcast::Receiver<(ChatRef, Result<(), GroupsUnavailable>)>,
    mock: MockHandle,
    session: SessionKey,
    dir: TempDir,
}

impl Harness {
    async fn start() -> Self {
        let dir = TempDir::new();
        let (clock, _hands) = FakeClock::new();
        let (app, mut core_events) = within(
            "the core starts",
            App::start_with_clock(
                &dir.0.join("data"),
                &dir.0.join("cache"),
                Keys::in_memory(),
                clock.clone(),
            ),
        )
        .await
        .expect("opens the store");
        let refreshed = app.groups().refreshed();
        let mock = MockServer::start(MockConfig::default())
            .await
            .expect("the mock starts");
        let add = AddServer::new(
            "req-1".to_owned(),
            None,
            mock.base_url().to_owned(),
            DEFAULT_API_KEY.to_owned(),
            None,
        );
        let added = within("the add", app.servers().add(add, |_, _| {}))
            .await
            .expect("adds");
        let session = SessionKey {
            server: added.id,
            name: SESSION.to_owned(),
        };
        let (mut connected, mut live) = (false, false);
        within("the socket and the first sync", async {
            while !(connected && live) {
                let event = core_events.recv().await.expect("the core runs");
                connected |= matches!(&event, UiEvent::ServerChanged { server }
                    if server.state == Some(ServerState::Connected));
                live |= matches!(&event, UiEvent::SyncProgress {
                    session: synced, chat: None, phase: SyncPhase::Live, ..
                } if *synced == session);
            }
        })
        .await;
        within("the sync's tasks", app.sync().settle()).await;
        let (sender, events) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(event) = core_events.recv().await {
                if sender.send(event).is_err() {
                    return;
                }
            }
        });
        Self {
            app,
            clock,
            events,
            refreshed,
            mock,
            session,
            dir,
        }
    }

    fn chat(&self, id: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: ChatId::parse(id).expect("an id"),
        }
    }

    fn group(&self) -> ChatRef {
        self.chat(GROUP_CHAT)
    }

    /// How the next refresh of the group ends.
    async fn refresh_ended(&mut self) -> Result<(), GroupsUnavailable> {
        let group = self.group();
        let refreshed = &mut self.refreshed;
        within("the refresh", async {
            loop {
                let (chat, result) = refreshed.recv().await.expect("the groups run");
                if chat == group {
                    return result;
                }
            }
        })
        .await
    }

    /// Waits for a `ChatsUpsert` with the group's chat in it.
    async fn group_upserted(&mut self) {
        let group = self.group();
        let events = &mut self.events;
        within("the group's upsert", async {
            loop {
                let event = events.recv().await.expect("the core runs");
                if let UiEvent::ChatsUpsert { chats } = event
                    && chats.iter().any(|stored| {
                        stored.chat.session == group.session && stored.chat.chat_id == group.chat_id
                    })
                {
                    return;
                }
            }
        })
        .await;
    }

    /// Opens the drawer and waits for the refresh it starts.
    async fn opened(&mut self) -> GroupInfoView {
        self.app.group_info(self.group()).await.expect("reads");
        self.refresh_ended().await.expect("refreshes");
        self.app.group_info(self.group()).await.expect("reads")
    }

    /// The requests the mock got for the group, and for its members.
    fn asks(&self) -> (usize, usize) {
        let requests = self.mock.requests();
        let paths: Vec<String> = requests
            .iter()
            .map(|request| request.path.replace("%40", "@"))
            .collect();
        let info = format!("/api/{SESSION}/groups/{GROUP_CHAT}");
        let members = format!("{info}/participants/v2");
        (
            paths.iter().filter(|path| **path == info).count(),
            paths.iter().filter(|path| **path == members).count(),
        )
    }

    async fn members(&self, query: &str, cursor: Option<u32>, limit: u32) -> MemberPage {
        self.app
            .group_participants(self.group(), query.to_owned(), cursor, limit)
            .await
            .expect("reads")
    }

    async fn canonical(&self, id: &str) -> ChatId {
        let (session, id) = (self.session.clone(), ChatId::parse(id).expect("an id"));
        self.app
            .store()
            .read(move |conn| aliases::canonical(conn, &session, &id))
            .await
            .expect("reads")
    }
}

// ---- R2, R3 (AC1 against the default engine) ------------------------------------

/// R2, R3: a group opens with nothing cached and a refresh under way; once it
/// ends, the drawer reads the mock's group, its members are stored, the
/// `pn` pairs are learned, and the UI heard the group's chat.
#[tokio::test]
async fn a_group_opens_at_once_and_fills_in_the_background() {
    let mut harness = Harness::start().await;
    assert_eq!(harness.canonical(MEMBER_LID).await.to_string(), MEMBER_LID);

    let first = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        first,
        GroupInfoView {
            is_member: true,
            loading: true,
            ..GroupInfoView::default()
        },
        "nothing is cached yet"
    );
    harness.refresh_ended().await.expect("refreshes");
    harness.group_upserted().await;

    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.fields.subject.as_deref(), Some("Switchloft Team"));
    assert_eq!(
        view.fields.description.as_deref(),
        Some("Planning and updates for the team.")
    );
    assert_eq!(
        view.fields.invite.as_deref(),
        Some("https://chat.whatsapp.com/MOCKINVITE0001")
    );
    assert_eq!(view.fields.settings.members_can_send_messages, Some(true));
    assert_eq!(view.fields.settings.members_can_add_new_member, Some(false));
    assert_eq!(
        view.fields.settings.new_members_approval_required,
        Some(false)
    );
    assert_eq!(view.member_count, 4);
    assert!(view.is_member && view.me_is_admin && !view.loading);
    assert_eq!(view.unavailable, None);

    assert_eq!(harness.canonical(MEMBER_LID).await.to_string(), MEMBER);
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    let members = harness
        .app
        .store()
        .read(move |conn| stored::participants(conn, &session, &id))
        .await
        .expect("reads");
    let ids: Vec<_> = members.iter().map(|member| member.id.as_str()).collect();
    assert_eq!(ids, [ME_LID, LID_CHAT, MEMBER_LID, UNKNOWN_LID]);
    assert_eq!(members[0].role.as_deref(), Some(ROLE_SUPERADMIN));
}

// ---- AC3 (R2) ---------------------------------------------------------------------

/// AC3: two opens within the hour make one pair of requests; an open after
/// it makes a second pair.
#[tokio::test]
async fn opens_within_an_hour_make_one_pair_of_requests() {
    let mut harness = Harness::start().await;
    assert_eq!(harness.asks(), (0, 0));
    harness.opened().await;
    assert_eq!(harness.asks(), (1, 1));

    harness.clock.move_by(GROUP_TTL - Duration::from_secs(1));
    let again = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!again.loading, "fresh: nothing runs");
    assert_eq!(harness.asks(), (1, 1));

    harness.clock.move_by(Duration::from_secs(2));
    let stale = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(stale.loading, "an hour later it refreshes");
    assert_eq!(
        stale.fields.subject.as_deref(),
        Some("Switchloft Team"),
        "from the cache meanwhile"
    );
    harness.refresh_ended().await.expect("refreshes");
    assert_eq!(harness.asks(), (2, 2));
}

/// AC3: two opens at once start one refresh.
#[tokio::test]
async fn two_opens_at_once_make_one_pair_of_requests() {
    let mut harness = Harness::start().await;
    let (one, two) = tokio::join!(
        harness.app.group_info(harness.group()),
        harness.app.group_info(harness.group())
    );
    assert!(one.expect("reads").loading && two.expect("reads").loading);
    harness.refresh_ended().await.expect("refreshes");
    let third = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!third.loading);
    assert_eq!(harness.asks(), (1, 1));
}

// ---- R9 -----------------------------------------------------------------------------

/// R9: a refresh that fails with nothing cached says why, and the drawer
/// hears it; one that fails with a cache keeps it and says nothing. A
/// success forgets the failure.
#[tokio::test]
async fn a_failed_refresh_says_why_only_without_a_cache() {
    let mut harness = Harness::start().await;
    let info = "/api/{session}/groups/{group_id}";
    harness
        .mock
        .fault(info, Fault::status(501))
        .expect("faults");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    harness.group_upserted().await;
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.unavailable, Some(GroupsUnavailable::NotSupported));
    assert!(!view.loading, "it waits before it asks again (review H1)");
    harness.clock.move_by(GROUP_TTL);
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(view.loading, "never fetched: an hour later it tries again");
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.unavailable, None);
    assert_eq!(view.fields.subject.as_deref(), Some("Switchloft Team"));

    harness.clock.move_by(GROUP_TTL);
    harness
        .mock
        .fault(info, Fault::status(400))
        .expect("faults");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::Server { status: Some(400) })
    );
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.unavailable, None, "the cache shows");
    assert_eq!(view.fields.subject.as_deref(), Some("Switchloft Team"));
    assert_eq!(view.member_count, 4);
}

/// Review H1: a failure that lasts doesn't loop. The UI reads again when a
/// refresh ends, also a failed one; that read starts no refresh until the
/// failure's wait is over: an hour when the server doesn't support it, a
/// minute when it failed or couldn't be reached.
#[tokio::test]
async fn a_lasting_failure_waits_before_it_is_asked_again() {
    let mut harness = Harness::start().await;
    let info = "/api/{session}/groups/{group_id}";
    // Both refreshes below get it, and nothing else.
    harness
        .mock
        .fault(info, Fault::status(501).times(2))
        .expect("faults");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    for _ in 0..3 {
        let view = harness
            .app
            .group_info(harness.group())
            .await
            .expect("reads");
        assert!(!view.loading);
        assert_eq!(view.unavailable, Some(GroupsUnavailable::NotSupported));
    }
    assert_eq!(harness.asks(), (1, 0), "asked once");
    harness.clock.move_by(GROUP_TTL - Duration::from_secs(1));
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(harness.asks(), (1, 0));
    harness.clock.move_by(Duration::from_secs(1));
    assert!(
        harness
            .app
            .group_info(harness.group())
            .await
            .expect("reads")
            .loading
    );
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    assert_eq!(harness.asks(), (2, 0));

    harness
        .mock
        .fault(info, Fault::status(400).times(10))
        .expect("faults");
    harness.clock.move_by(GROUP_TTL);
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::Server { status: Some(400) })
    );
    harness.clock.move_by(FAILURE_WAIT - Duration::from_secs(1));
    assert!(
        !harness
            .app
            .group_info(harness.group())
            .await
            .expect("reads")
            .loading
    );
    harness.clock.move_by(Duration::from_secs(1));
    assert!(
        harness
            .app
            .group_info(harness.group())
            .await
            .expect("reads")
            .loading
    );
}

/// Review L6: a row that only an event made, such as the account's leave,
/// is no cache of the details: a failed refresh still says why.
#[tokio::test]
async fn a_row_only_an_event_made_still_says_why_nothing_shows() {
    let mut harness = Harness::start().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    harness
        .app
        .store()
        .write(move |conn| stored::set_left(conn, &session, &id, Some(1)))
        .await
        .expect("leaves");
    harness
        .mock
        .fault("/api/{session}/groups/{group_id}", Fault::status(404))
        .expect("faults");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.unavailable, Some(GroupsUnavailable::NotSupported));
    assert!(!view.is_member && !view.me_is_admin);
}

/// Review M-1 (of the fixes): a row that only a member event made, as a
/// join of someone into a group whose drawer never opened, is no cache of
/// the details either.
#[tokio::test]
async fn a_row_only_a_member_event_made_still_says_why_nothing_shows() {
    let mut harness = Harness::start().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    let joined = stored::Participant {
        id: MEMBER_LID.to_owned(),
        pn: None,
        role: None,
    };
    harness
        .app
        .store()
        .write(move |conn| {
            stored::apply_participants(
                conn,
                &session,
                &id,
                stored::ParticipantChange::Join,
                &[joined],
            )
        })
        .await
        .expect("joins");
    harness
        .mock
        .fault("/api/{session}/groups/{group_id}", Fault::status(404))
        .expect("faults");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.member_count, 1);
    assert_eq!(view.unavailable, Some(GroupsUnavailable::NotSupported));
}

/// R9: a 404, as GOWS answers with its group storage off, isn't supported.
#[tokio::test]
async fn a_missing_group_is_not_supported() {
    let mut harness = Harness::start().await;
    let members = "/api/{session}/groups/{group_id}/participants/v2";
    harness
        .mock
        .fault(members, Fault::status(404))
        .expect("faults");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
}

/// Only a group has details.
#[tokio::test]
async fn a_chat_that_is_not_a_group_is_refused() {
    let harness = Harness::start().await;
    let direct = harness.chat(ENGLISH_CHAT);
    assert!(matches!(
        harness.app.group_info(direct.clone()).await,
        Err(GroupsError::NotAGroup)
    ));
    assert!(matches!(
        harness
            .app
            .group_participants(direct, String::new(), None, 10)
            .await,
        Err(GroupsError::NotAGroup)
    ));
}

// ---- R6, R7 -----------------------------------------------------------------------

/// R6, R7: the account first (superadmin), then the admin, then the rest by
/// name; "You" by `me`; the phone from `pn`; the direct chat where one is
/// stored; and a member without a phone number.
#[tokio::test]
async fn members_sort_admins_first_and_know_the_account_and_their_chats() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    let page = harness.members("", None, 50).await;
    assert_eq!((page.total, page.total_matching, page.next), (4, 4, None));
    let ids: Vec<_> = page.items.iter().map(|member| member.id.as_str()).collect();
    assert_eq!(ids, [ME_LID, LID_CHAT, MEMBER_LID, UNKNOWN_LID]);
    let me = &page.items[0];
    assert!(me.is_me);
    assert_eq!(me.role, MemberRole::SuperAdmin);
    assert_eq!(me.pn.as_deref(), Some(ME));
    let admin = &page.items[1];
    assert!(!admin.is_me);
    assert_eq!(admin.role, MemberRole::Admin);
    assert_eq!(admin.pn.as_deref(), Some(ENGLISH_CHAT));
    assert_eq!(
        admin.direct_chat,
        Some(harness.chat(ENGLISH_CHAT)),
        "the chat the store files them under"
    );
    assert!(admin.name.is_some(), "their chat's name");
    let member = &page.items[2];
    assert_eq!(member.role, MemberRole::Participant);
    assert_eq!(member.pn.as_deref(), Some(MEMBER));
    assert_eq!(member.direct_chat, None, "no chat with them");
    let unknown = &page.items[3];
    assert_eq!(
        (unknown.pn.as_deref(), unknown.name.as_deref()),
        (None, None)
    );
}

/// R6: the search matches a name in any case, or the digits of a phone
/// number; paging goes on from the cursor.
#[tokio::test]
async fn members_filter_and_page() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    let all = harness.members("", None, 50).await;
    let admin_name = all.items[1].name.clone().expect("a name");

    let by_name = harness.members(&admin_name.to_uppercase(), None, 50).await;
    assert_eq!(by_name.total, 4);
    assert_eq!(by_name.total_matching, 1);
    assert_eq!(by_name.items[0].id, LID_CHAT);

    let by_phone = harness.members("+44 444", None, 50).await;
    let ids: Vec<_> = by_phone.items.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [MEMBER_LID]);

    let first = harness.members("", None, 3).await;
    assert_eq!(first.items.len(), 3);
    assert_eq!(first.next, Some(3));
    let rest = harness.members("", first.next, 3).await;
    let ids: Vec<_> = rest.items.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, [UNKNOWN_LID]);
    assert_eq!(rest.next, None);
}

/// R6, AC5: "You" shows for the account's own entry known only by its
/// `@lid`, which `me.lid` matches.
#[tokio::test]
async fn the_account_known_only_by_its_lid_is_you() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    let write = harness.app.store().write(move |conn| {
        let row = stored_sessions::get(conn, &session)?.expect("the session");
        assert_eq!(
            row.me_lid.map(|lid| lid.to_string()).as_deref(),
            Some(ME_LID)
        );
        let only_lid = stored::Participant {
            id: ME_LID.to_owned(),
            pn: None,
            role: Some("admin".to_owned()),
        };
        stored::replace_participants(conn, &session, &id, &[only_lid])
    });
    write.await.expect("writes");
    let page = harness.members("", None, 50).await;
    assert!(page.items[0].is_me);
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(view.me_is_admin);

    // Review L2: once it left, the account is no admin of the group.
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    harness
        .app
        .store()
        .write(move |conn| stored::set_left(conn, &session, &id, Some(1)))
        .await
        .expect("leaves");
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!view.is_member && !view.me_is_admin);
}

/// Review M2: a member stored by `@lid` alone shows the phone number the
/// store knows for them, the id `ContactAvatars` names them by.
#[tokio::test]
async fn a_member_known_by_lid_alone_has_the_phone_the_store_knows() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    assert_eq!(harness.canonical(MEMBER_LID).await.to_string(), MEMBER);
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    let write = harness.app.store().write(move |conn| {
        let only_lid = stored::Participant {
            id: MEMBER_LID.to_owned(),
            pn: None,
            role: None,
        };
        // Dropped first: a member stored again keeps a known `pn`.
        stored::replace_participants(conn, &session, &id, &[])?;
        stored::replace_participants(conn, &session, &id, &[only_lid])
    });
    write.await.expect("writes");
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    let stored = harness
        .app
        .store()
        .read(move |conn| stored::participants(conn, &session, &id))
        .await
        .expect("reads");
    assert_eq!(stored[0].pn, None, "stored without its phone id");
    let page = harness.members("", None, 50).await;
    assert_eq!(page.items[0].pn.as_deref(), Some(MEMBER));
}

// ---- Fix round 2 -------------------------------------------------------------------

impl Harness {
    /// The mock's group as it answers `GET /groups/{id}` now, with `change`
    /// made to its JSON.
    fn change_group(&self, change: impl FnOnce(&mut serde_json::Map<String, Value>)) {
        let mut info = json!({
            "id": GROUP_CHAT,
            "subject": "Switchloft Team",
            "description": "Planning and updates for the team.",
            "invite": "https://chat.whatsapp.com/MOCKINVITE0001",
            "membersCanAddNewMember": false,
            "membersCanSendMessages": true,
            "newMembersApprovalRequired": false,
            "participants": [
                { "id": ME_LID, "pn": ME, "role": "superadmin" },
                { "id": LID_CHAT, "pn": ENGLISH_CHAT, "role": "admin" },
                { "id": MEMBER_LID, "pn": MEMBER, "role": "participant" },
                { "id": UNKNOWN_LID, "role": "participant" },
            ],
        });
        change(info.as_object_mut().expect("an object"));
        self.mock.set_group(SESSION, info).expect("sets the group");
    }

    async fn stored_group(&self) -> Option<stored::StoredGroup> {
        let (session, id) = (self.session.clone(), self.group().chat_id);
        self.app
            .store()
            .read(move |conn| stored::get(conn, &session, &id))
            .await
            .expect("reads")
    }
}

/// Fix round 2, M1: an answer in a shape the adapter doesn't know (no
/// `subject` string) is no refresh of the details: nothing of it is
/// stored, no fetch time, and the drawer says why. The members still come
/// from `participants/v2`, with their pairs.
#[tokio::test]
async fn an_answer_in_a_foreign_shape_is_not_supported() {
    let mut harness = Harness::start().await;
    harness.change_group(|info| {
        for (from, to) in [("subject", "Subject"), ("description", "Desc")] {
            let value = info.remove(from).expect("a field");
            info.insert(to.to_owned(), value);
        }
    });
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.fields, GroupFields::default());
    assert_eq!(view.unavailable, Some(GroupsUnavailable::NotSupported));
    assert!(!view.loading, "it waits");
    let stored = harness.stored_group().await.expect("the members' row");
    assert_eq!(stored.fetched_at, None);
    assert_eq!(view.member_count, 4, "the members came");
    assert_eq!(harness.canonical(MEMBER_LID).await.to_string(), MEMBER);
}

/// Fix round 2, M2: a refresh replaces what the group no longer has.
#[tokio::test]
async fn a_refresh_clears_what_the_group_no_longer_has() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    harness.change_group(|info| {
        info.remove("description");
        info.remove("invite");
    });
    harness.clock.move_by(GROUP_TTL);
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.fields.subject.as_deref(), Some("Switchloft Team"));
    assert_eq!(view.fields.description, None);
    assert_eq!(view.fields.invite, None);
}

/// Fix round 2, M3: a refresh whose members include the account says it
/// is a member again, as after being added back while the app was closed.
#[tokio::test]
async fn a_refresh_with_the_account_among_the_members_clears_left() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    harness
        .app
        .store()
        .write(move |conn| stored::set_left(conn, &session, &id, Some(1)))
        .await
        .expect("leaves");
    assert!(
        !harness
            .app
            .group_info(harness.group())
            .await
            .expect("reads")
            .is_member
    );
    harness.clock.move_by(GROUP_TTL);
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(view.is_member);
    assert!(view.me_is_admin, "the account is the superadmin");
}

/// Review of fix round 2, Medium 1: a refresh that lists the account as
/// `left` doesn't make it a member again.
#[tokio::test]
async fn a_refresh_listing_the_account_as_left_keeps_it_out() {
    let mut harness = Harness::start().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    harness
        .app
        .store()
        .write(move |conn| stored::set_left(conn, &session, &id, Some(1)))
        .await
        .expect("leaves");
    harness.change_group(|info| {
        info["participants"][0]["role"] = json!("left");
    });
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!view.is_member);
    assert_eq!(view.member_count, 3, "the left entry isn't stored");
    let left_at = harness.stored_group().await.expect("stored").left_at;
    assert_eq!(left_at, Some(1), "the first leave's time stays");
}

/// Fix round 3, M1: a refresh that lists the account as `left`, with no
/// leave stored before, records one: it isn't a member, and no admin.
#[tokio::test]
async fn a_refresh_listing_the_account_as_left_marks_it_out() {
    let mut harness = Harness::start().await;
    harness.change_group(|info| {
        info["participants"][0]["role"] = json!("left");
    });
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!view.is_member);
    assert!(!view.me_is_admin);
    assert_eq!(view.member_count, 3, "the account's entry isn't stored");
    let now = unix_ms(harness.clock.now()) / 1000;
    let left_at = harness.stored_group().await.expect("stored").left_at;
    assert_eq!(left_at, Some(now));
}

impl Harness {
    /// Breaks the group's stored settings, through a second connection.
    fn break_settings(&self) {
        let path = self
            .dir
            .0
            .join("data")
            .join(switchloft_store::STORE_FILE_NAME);
        let db = rusqlite::Connection::open(path).expect("opens");
        db.busy_timeout(WAIT).expect("sets the timeout");
        db.execute("UPDATE groups SET settings_json = 'nope'", [])
            .expect("breaks it");
    }
}

/// Review of fix round 3, M-1: a row whose settings don't decode still
/// keeps a stored leave: the drawer says so, as the thread does (R8).
#[tokio::test]
async fn a_group_whose_settings_do_not_decode_keeps_its_leave() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    harness
        .app
        .store()
        .write(move |conn| stored::set_left(conn, &session, &id, Some(1)))
        .await
        .expect("leaves");
    harness.break_settings();
    let broken = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(broken.loading, "it refreshes");
    assert!(!broken.is_member && !broken.me_is_admin);
}

/// Review of fix round 3, L-1: a refresh whose members don't list the
/// account says nothing about it: a stored leave stays as it was.
#[tokio::test]
async fn a_refresh_without_the_account_keeps_its_leave() {
    let mut harness = Harness::start().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    harness
        .app
        .store()
        .write(move |conn| stored::set_left(conn, &session, &id, Some(1)))
        .await
        .expect("leaves");
    harness.change_group(|info| {
        let participants = info["participants"].as_array_mut().expect("a list");
        participants.remove(0);
    });
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!view.is_member);
    assert_eq!(view.member_count, 3);
    let left_at = harness.stored_group().await.expect("stored").left_at;
    assert_eq!(left_at, Some(1));
}

/// Fix round 3, L1: settings that don't decode don't stop the drawer: the
/// group reads as not cached, and the refresh that heals it starts.
#[tokio::test]
async fn a_group_whose_settings_do_not_decode_refreshes_and_heals() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    harness.break_settings();
    let broken = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(broken.loading, "it refreshes");
    assert_eq!(broken.fields, GroupFields::default());
    assert_eq!(harness.refresh_ended().await, Ok(()));
    let healed = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(healed.fields.subject.as_deref(), Some("Switchloft Team"));
    assert_eq!(healed.fields.settings.members_can_send_messages, Some(true));
}

/// Review of fix round 2, Low 6: an answer in a foreign shape leaves the
/// details that are known as they were, and their fetch time.
#[tokio::test]
async fn a_foreign_answer_keeps_what_is_known() {
    let mut harness = Harness::start().await;
    let known = harness.opened().await;
    let fetched = harness.stored_group().await.expect("stored").fetched_at;
    harness.change_group(|info| {
        let subject = info.remove("subject").expect("a subject");
        info.insert("Subject".to_owned(), subject);
        info.remove("description");
    });
    harness.clock.move_by(GROUP_TTL);
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(view.fields, known.fields);
    assert_eq!(view.unavailable, None, "the cache shows");
    assert_eq!(
        harness.stored_group().await.expect("stored").fetched_at,
        fetched
    );
}

/// Fix round 2, L2: a refresh that panics ends all the same: it counts as
/// failed, and the group isn't left loading.
#[tokio::test]
async fn a_refresh_that_panics_still_ends() {
    let mut harness = Harness::start().await;
    harness.app.groups().panic_next_refresh();
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::Server { status: None })
    );
    let view = harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert!(!view.loading);
    assert_eq!(
        view.unavailable,
        Some(GroupsUnavailable::Server { status: None })
    );
}

/// Fix round 2, L3: a session deleted while its refresh ran stores
/// nothing, and the refresh counts as failed.
#[tokio::test]
async fn a_refresh_of_a_deleted_session_fails() {
    let mut harness = Harness::start().await;
    let key = harness.session.clone();
    harness
        .app
        .store()
        .write(move |conn| crate::sessions::forget_session(conn, key, 1).map(|_| ()))
        .await
        .expect("deletes the session");
    harness
        .app
        .group_info(harness.group())
        .await
        .expect("reads");
    assert_eq!(
        harness.refresh_ended().await,
        Err(GroupsUnavailable::NotSupported)
    );
    assert_eq!(harness.stored_group().await, None);
}

/// Fix round 2, L14: a member known by `@lid` with a phone id, whose pair
/// the alias table doesn't have, opens the chat filed under the phone id.
#[tokio::test]
async fn a_member_with_a_phone_id_but_no_pair_opens_the_phone_chat() {
    let mut harness = Harness::start().await;
    harness.opened().await;
    let (session, id) = (harness.session.clone(), harness.group().chat_id);
    let write = harness.app.store().write(move |conn| {
        let stranger = stored::Participant {
            id: "100000000000077@lid".to_owned(),
            pn: Some(ENGLISH_CHAT.to_owned()),
            role: None,
        };
        stored::replace_participants(conn, &session, &id, &[stranger])
    });
    write.await.expect("writes");
    assert_eq!(
        harness.canonical("100000000000077@lid").await.to_string(),
        "100000000000077@lid",
        "no pair"
    );
    let page = harness.members("", None, 50).await;
    assert_eq!(page.items[0].direct_chat, Some(harness.chat(ENGLISH_CHAT)));
}

// ---- Pure rules (R6) ---------------------------------------------------------------

fn view(id: &str, name: Option<&str>, pushname: Option<&str>, pn: Option<&str>) -> MemberView {
    MemberView {
        id: id.to_owned(),
        pn: pn.map(str::to_owned),
        name: name.map(str::to_owned),
        pushname: pushname.map(str::to_owned),
        role: MemberRole::Participant,
        is_me: false,
        direct_chat: None,
        avatar_path: None,
    }
}

/// R6: within a role, saved names come first in any case, then
/// pushnames, then phone numbers, then LIDs; a tie goes by id.
#[test]
fn members_sort_by_the_name_the_drawer_shows() {
    let mut members = [
        view("9@lid", None, None, None),
        view("5@c.us", None, None, Some("5@c.us")),
        view("3@lid", None, Some("bob"), None),
        view("2@lid", Some("zed"), None, None),
        view("1@lid", Some("Adam"), None, None),
        view("0@lid", Some("adam"), None, None),
        MemberView {
            role: MemberRole::Admin,
            ..view("8@lid", None, None, None)
        },
    ];
    members.sort_by_cached_key(sort_key);
    let ids: Vec<_> = members.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "8@lid", "0@lid", "1@lid", "2@lid", "3@lid", "5@c.us", "9@lid"
        ]
    );
}

/// R6: the search matches names and pushnames in any case, and digits of
/// the phone number or the id; a query that doesn't look like a number
/// never matches by number.
#[test]
fn the_search_matches_names_and_digits() {
    let sara = view(
        "100@lid",
        Some("Sara Ali"),
        Some("S"),
        Some("15550001@c.us"),
    );
    for query in ["", "  ", "sara", "ALI", "s", "+1 555", "0001", "100"] {
        assert!(Filter::new(query).matches(&sara), "{query:?}");
    }
    for query in ["bob", "999", "-", "bob 1"] {
        assert!(!Filter::new(query).matches(&sara), "{query:?}");
    }
    let bob = view("7@lid", Some("bob 1"), None, None);
    assert!(Filter::new("bob 1").matches(&bob), "by name");
}
