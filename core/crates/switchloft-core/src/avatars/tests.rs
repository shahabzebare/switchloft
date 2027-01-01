//! The avatars in the running core, against `waha-mock`, a real `store.db`,
//! a cache in a temp folder and a fake clock (spec M3-17, AC1 to AC3).
//! Nothing sleeps: the tests wait for how each fetch ended, and for events.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use switchloft_store::repo::{aliases, avatars as stored, chats};
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;
use waha_mock::seed::{ARABIC_CHAT, ENGLISH_CHAT, GROUP_CHAT, SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer};
use waha_types::ChatId;

use super::*;
use crate::app::{App, Keys};
use crate::inbox::InboxQuery;
use crate::media::CACHE_MAX_BYTES;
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
            "switchloft-core-avatars-{}-{}",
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
    outcomes: broadcast::Receiver<(ChatRef, Outcome)>,
    mock: MockHandle,
    session: SessionKey,
    _dir: TempDir,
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
        let outcomes = app.avatars().outcomes();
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
            outcomes,
            mock,
            session,
            _dir: dir,
        }
    }

    fn chat(&self, id: &str) -> ChatRef {
        ChatRef {
            session: self.session.clone(),
            chat_id: ChatId::parse(id).expect("an id"),
        }
    }

    /// How the next fetch of each of `chats` ends, in any order.
    async fn ended(&mut self, chats: &[ChatRef]) -> Vec<Outcome> {
        self.ended_within(chats, WAIT).await
    }

    /// [`Harness::ended`], waiting at most `bound`.
    async fn ended_within(&mut self, chats: &[ChatRef], bound: Duration) -> Vec<Outcome> {
        let mut found = vec![None; chats.len()];
        let outcomes = &mut self.outcomes;
        let waited = timeout(bound, async {
            while found.iter().any(Option::is_none) {
                let (chat, outcome) = outcomes.recv().await.expect("the avatars run");
                if let Some(at) = chats
                    .iter()
                    .zip(&found)
                    .position(|(wanted, slot)| *wanted == chat && slot.is_none())
                {
                    found[at] = Some(outcome);
                }
            }
        })
        .await;
        assert!(waited.is_ok(), "timed out: the fetches");
        found.into_iter().flatten().collect()
    }

    /// The picture requests the mock got for `id`'s chat, group or contact:
    /// each one's `refresh` value.
    fn picture_asks(&self, id: &str) -> Vec<String> {
        self.mock
            .requests()
            .into_iter()
            .filter(|request| {
                // Ids are percent-encoded in paths: `@` is `%40`.
                let path = request.path.replace("%40", "@");
                (path.ends_with("/picture") && path.contains(id))
                    || (request.path.ends_with("/profile-picture")
                        && request
                            .query
                            .iter()
                            .any(|(key, value)| key == "contactId" && value == id))
            })
            .map(|request| {
                request
                    .query
                    .iter()
                    .find(|(key, _)| key == "refresh")
                    .map_or_else(String::new, |(_, value)| value.clone())
            })
            .collect()
    }

    /// The chat's stored avatar.
    async fn avatar(&self, chat: &ChatRef) -> Option<stored::Avatar> {
        let (session, id) = (chat.session.clone(), chat.chat_id.clone());
        self.app
            .store()
            .read(move |conn| stored::chat(conn, &session, &id))
            .await
            .expect("reads")
    }

    /// The inbox row's avatar file.
    async fn avatar_path(&self, chat: &ChatRef) -> Option<String> {
        let query = InboxQuery {
            limit: 50,
            ..InboxQuery::default()
        };
        let rows = self
            .app
            .chat_rows(query, vec![chat.clone()])
            .await
            .expect("reads the row");
        rows.into_iter()
            .next()
            .expect("the chat is listed")
            .avatar_path
    }

    /// Waits for a `ChatsUpsert` with `chat` in it, and returns its row.
    async fn upserted(&mut self, chat: &ChatRef) -> chats::StoredChat {
        let events = &mut self.events;
        within("the chat's upsert", async {
            loop {
                let event = events.recv().await.expect("the core runs");
                if let UiEvent::ChatsUpsert { chats } = event
                    && let Some(found) = chats.into_iter().find(|stored| {
                        stored.chat.session == chat.session && stored.chat.chat_id == chat.chat_id
                    })
                {
                    return found;
                }
            }
        })
        .await
    }

    /// Stores the chat's overview picture link, as sync does.
    async fn set_overview_picture(&self, chat: &ChatRef, link: &str) {
        let (session, id) = (chat.session.clone(), chat.chat_id.clone());
        let raw = json!({ "lastMessage": null, "picture": link }).to_string();
        self.app
            .store()
            .write(move |conn| {
                let stored = chats::get(conn, &session, &id)?.expect("the chat is stored");
                let chat = chats::Chat {
                    raw_json: Some(raw),
                    ..stored.chat
                };
                chats::upsert(conn, &chat).map(|_| ())
            })
            .await
            .expect("stores the link");
    }
}

// ---- AC1 (R1, R3, R4, R5) ---------------------------------------------------

/// AC1 (R1, R3, R4): a chat's avatar is fetched once a day. The first
/// request asks WAHA and stores the picture in the cache; the UI gets the
/// chat with it, and its inbox row has the file. A second request within
/// 24 h asks nothing; after 24 h the core asks again.
#[tokio::test]
async fn an_avatar_is_fetched_once_a_day() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);

    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"]);
    let told = h.upserted(&english).await;
    let hash = told.chat.avatar_media.clone().expect("a picture");
    let avatar = h.avatar(&english).await.expect("stored");
    assert_eq!(avatar.media.as_deref(), Some(hash.as_str()));
    let path = h.avatar_path(&english).await.expect("the row has the file");
    assert!(Path::new(&path).is_file(), "{path}");
    assert!(path.contains(&hash), "{path}");

    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Fresh]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"], "no second call");

    h.clock.move_by(AVATAR_TTL + Duration::from_secs(1));
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false", "false"]);
}

/// AC1 (R5): a chat without a picture is stored as "no picture" for 24 h:
/// no second call within them, one after.
#[tokio::test]
async fn no_picture_is_kept_for_a_day_too() {
    let mut h = Harness::start().await;
    let arabic = h.chat(ARABIC_CHAT);

    h.app.ensure_avatars(vec![arabic.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&arabic)).await,
        [Outcome::NoPicture]
    );
    let avatar = h.avatar(&arabic).await.expect("stored");
    assert_eq!(avatar.media, None);
    assert!(avatar.fetched_at.is_some());
    assert_eq!(h.avatar_path(&arabic).await, None);

    h.app.ensure_avatars(vec![arabic.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&arabic)).await,
        [Outcome::Fresh]
    );
    assert_eq!(h.picture_asks(ARABIC_CHAT), ["false"]);

    h.clock.move_by(AVATAR_TTL + Duration::from_secs(1));
    h.app.ensure_avatars(vec![arabic.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&arabic)).await,
        [Outcome::NoPicture]
    );
    assert_eq!(h.picture_asks(ARABIC_CHAT), ["false", "false"]);
}

/// R3, R4: the overview's picture link comes first. It is on a foreign
/// host, which gets no key, and WAHA isn't asked.
#[tokio::test]
async fn the_overview_picture_comes_first_without_the_key() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let foreign = h.mock.start_foreign_origin().await.expect("starts");
    let link = format!("{}/pictures/22222222222.jpg", foreign.base_url());
    h.set_overview_picture(&english, &link).await;

    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );

    assert_eq!(h.picture_asks(ENGLISH_CHAT), Vec::<String>::new());
    assert_eq!(foreign.request_count(), 1);
    assert!(!foreign.saw_api_key(), "the key went to a foreign host");
    assert!(h.avatar_path(&english).await.is_some());
}

/// R3: an overview link that fails, as one that expired, falls back to
/// WAHA's endpoint.
#[tokio::test]
async fn a_dead_overview_link_falls_back_to_the_endpoint() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let dead = format!("{}/api/files/{SESSION}/gone.jpg", h.mock.base_url());
    h.set_overview_picture(&english, &dead).await;

    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );

    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"]);
    assert!(h.avatar_path(&english).await.is_some());
}

/// R3: a group's picture comes from the group endpoint, and someone without
/// a chat row's from the contact endpoint, stored with the contact.
#[tokio::test]
async fn groups_and_contacts_have_their_own_endpoints() {
    let mut h = Harness::start().await;
    let group = h.chat(GROUP_CHAT);
    let member = h.chat("15550009999@c.us");

    h.app.ensure_avatars(vec![group.clone(), member.clone()]);
    assert_eq!(
        h.ended(&[group.clone(), member.clone()]).await,
        [Outcome::Picture, Outcome::NoPicture]
    );

    let group_asks: Vec<_> = h
        .mock
        .requests()
        .into_iter()
        .filter(|request| request.path.contains("/groups/") && request.path.ends_with("/picture"))
        .collect();
    assert_eq!(group_asks.len(), 1);
    assert_eq!(h.picture_asks("15550009999@c.us"), ["false"]);
    let (session, id) = (member.session.clone(), member.chat_id.clone());
    let contact = h
        .app
        .store()
        .read(move |conn| stored::contact(conn, &session, &id))
        .await
        .expect("reads")
        .expect("the contact is stored");
    assert_eq!(contact.media, None);
    assert!(contact.fetched_at.is_some());
}

/// Spec M3-22, D7: a picture stored for someone without a chat row, as a
/// group's member, is told as `ContactAvatars` with the id the store files
/// them under; their fetch that finds the same picture again tells nothing.
#[tokio::test]
async fn a_contacts_new_picture_is_told_by_its_id() {
    let mut h = Harness::start().await;
    let member = h.chat("15550009999@c.us");
    h.mock
        .add_pictures(SESSION, &["15550009999@c.us"])
        .expect("adds a picture");

    h.app.ensure_avatars(vec![member.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&member)).await,
        [Outcome::Picture]
    );
    let told = within("the contact's event", async {
        loop {
            let event = h.events.recv().await.expect("the core runs");
            if let UiEvent::ContactAvatars { session, ids } = event {
                return (session, ids);
            }
        }
    })
    .await;
    assert_eq!(told, (h.session.clone(), vec![member.chat_id.clone()]));

    h.clock.move_by(AVATAR_TTL);
    h.app.ensure_avatars(vec![member.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&member)).await,
        [Outcome::Picture]
    );
    while let Ok(event) = h.events.try_recv() {
        assert!(
            !matches!(event, UiEvent::ContactAvatars { .. }),
            "the same picture again: {event:?}"
        );
    }
}

// ---- AC2 (R6) ---------------------------------------------------------------

/// The 100 chats of AC2, stored in the session.
async fn hundred_chats(h: &Harness) -> Vec<ChatRef> {
    let ids: Vec<ChatRef> = (0..100)
        .map(|n| h.chat(&format!("1555{n:07}@c.us")))
        .collect();
    let rows = ids.clone();
    h.app
        .store()
        .write(move |conn| {
            for chat in &rows {
                chats::upsert(
                    conn,
                    &chats::Chat {
                        session: chat.session.clone(),
                        chat_id: chat.chat_id.clone(),
                        name: None,
                        avatar_media: None,
                        last_msg_pk: None,
                        last_ts: 1,
                        unread: 0,
                        unread_mentions: 0,
                        archived: false,
                        pinned: false,
                        muted_until: None,
                        draft: None,
                        raw_json: None,
                    },
                )?;
            }
            Ok(())
        })
        .await
        .expect("stores the chats");
    ids
}

/// AC2 (R6): with 100 chats of one session shown, the mock never sees more
/// than 2 picture requests at once. It lets the first 10 through in pairs,
/// so fewer at once would never finish; the rest run as they come.
///
/// The core's clients send as many requests as they like here (see
/// `App::start_with_clock`): with `waha-api`'s default of 5 a second, 100
/// requests take 20 s (review M7).
#[tokio::test]
async fn a_session_fetches_two_avatars_at_a_time() {
    let mut h = Harness::start().await;
    let shown = hundred_chats(&h).await;
    h.mock
        .fault(
            "/api/{session}/chats/{chat_id}/picture",
            Fault::barrier(2).times(10),
        )
        .expect("the fault applies");

    h.app.ensure_avatars(shown.clone());
    let outcomes = h.ended(&shown).await;

    assert!(
        outcomes
            .iter()
            .all(|outcome| *outcome == Outcome::NoPicture),
        "{outcomes:?}"
    );
    assert_eq!(h.mock.max_in_flight("/api/default/chats/1555"), 2);
    assert_eq!(h.app.avatars().peak_in_flight(&h.session), 2);
}

/// R6: a chat still waiting for its session's turn when the next call no
/// longer shows it is dropped, and nothing is asked for it.
#[tokio::test]
async fn a_chat_that_scrolled_away_is_dropped() {
    let mut h = Harness::start().await;
    let shown = hundred_chats(&h).await;
    let (first, later) = (shown[..10].to_vec(), shown[10].clone());
    let held = h.app.avatars().hold_turns(&h.session).await;

    h.app.ensure_avatars(first.clone());
    h.app.ensure_avatars(vec![later.clone()]);
    drop(held);

    let outcomes = h.ended(&first).await;
    assert!(
        outcomes.iter().all(|outcome| *outcome == Outcome::Dropped),
        "{outcomes:?}"
    );
    assert_eq!(
        h.ended(std::slice::from_ref(&later)).await,
        [Outcome::NoPicture]
    );
    let asked: Vec<_> = h
        .mock
        .requests()
        .into_iter()
        .filter(|request| request.path.starts_with("/api/default/chats/1555"))
        .collect();
    assert_eq!(asked.len(), 1, "only the chat shown last");
}

// ---- AC3 (R7) ---------------------------------------------------------------

/// AC3 (R7): fetches never send `refresh=true`; `refresh_avatar` does, once
/// in 10 minutes per chat, and a second call within them is a `Cooldown`
/// that asks nothing.
#[tokio::test]
async fn only_a_refresh_sends_refresh_true_once_in_ten_minutes() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"]);

    within("the refresh", h.app.refresh_avatar(english.clone()))
        .await
        .expect("refreshes");
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false", "true"]);

    h.clock.move_by(Duration::from_secs(60));
    let again = h.app.refresh_avatar(english.clone()).await;
    match again {
        Err(AvatarError::Cooldown { retry_after }) => {
            assert_eq!(retry_after, REFRESH_COOLDOWN - Duration::from_secs(60));
        }
        other => panic!("not a cooldown: {other:?}"),
    }
    assert_eq!(
        h.picture_asks(ENGLISH_CHAT),
        ["false", "true"],
        "nothing asked"
    );

    h.clock.move_by(REFRESH_COOLDOWN);
    within("the refresh", h.app.refresh_avatar(english.clone()))
        .await
        .expect("refreshes again");
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false", "true", "true"]);

    // A day later, a fetch still asks without refresh.
    h.clock.move_by(AVATAR_TTL);
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    let asks = h.picture_asks(ENGLISH_CHAT);
    assert_eq!(asks.last().map(String::as_str), Some("false"));
}

/// R7: a chat that has no avatar, as the status chat, is no refresh.
#[tokio::test]
async fn the_status_chat_has_no_avatar() {
    let h = Harness::start().await;
    let status = h.chat("status@broadcast");
    assert!(matches!(
        h.app.refresh_avatar(status).await,
        Err(AvatarError::NoAvatar)
    ));
}

// ---- Review fixes -----------------------------------------------------------

/// Review H1 (spec M3-13, R6): after the media cache is cleared, an avatar
/// loads again at once, not a day later.
#[tokio::test]
async fn after_the_cache_is_cleared_an_avatar_loads_again() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );

    h.app.clear_media_cache().await.expect("clears");
    h.app.ensure_avatars(vec![english.clone()]);

    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false", "false"]);
    assert!(h.avatar_path(&english).await.is_some());
}

/// Review M1: an avatar whose file the cache evicted is fetched again at
/// once, and the UI hears of it, also when the picture is the same.
#[tokio::test]
async fn an_evicted_avatar_is_fetched_again_and_told() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    let first = h.upserted(&english).await.chat.avatar_media;
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(1))
        .await
        .expect("evicts");
    assert_eq!(h.avatar_path(&english).await, None, "its file went");
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(1_000_000))
        .await
        .expect("stores");

    h.app.ensure_avatars(vec![english.clone()]);

    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    let again = h.upserted(&english).await.chat.avatar_media;
    assert_eq!(again, first, "the same picture, told again");
    assert!(h.avatar_path(&english).await.is_some());
}

/// Review H2: a chat asked for by its `@lid` alias is the person's chat:
/// its avatar is the chat's, fetched from the chat's endpoint, and no
/// contact is added.
#[tokio::test]
async fn an_alias_fetches_its_chats_avatar() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let alias = h.chat("100000000000099@lid");
    let (session, lid, chat) = (
        h.session.clone(),
        alias.chat_id.clone(),
        english.chat_id.clone(),
    );
    h.app
        .store()
        .write(move |conn| aliases::upsert(conn, &session, &lid, &chat))
        .await
        .expect("stores the alias");

    h.app.ensure_avatars(vec![alias.clone()]);

    assert_eq!(
        h.ended(std::slice::from_ref(&alias)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"]);
    assert_eq!(h.picture_asks("100000000000099@lid"), Vec::<String>::new());
    assert!(h.avatar(&english).await.and_then(|a| a.media).is_some());
    let (session, lid) = (alias.session.clone(), alias.chat_id.clone());
    let contact = h
        .app
        .store()
        .read(move |conn| stored::contact(conn, &session, &lid))
        .await
        .expect("reads");
    assert_eq!(contact, None, "no contact was added");
}

/// Review M2: a refresh that asked nothing, as one for a chat the store
/// doesn't have yet, starts no cooldown.
#[tokio::test]
async fn a_refresh_that_asked_nothing_starts_no_cooldown() {
    let h = Harness::start().await;
    let group = h.chat("120363000000000099@g.us");
    assert!(matches!(
        h.app.refresh_avatar(group.clone()).await,
        Err(AvatarError::NoAvatar)
    ));
    let (session, id) = (group.session.clone(), group.chat_id.clone());
    h.app
        .store()
        .write(move |conn| {
            chats::upsert(
                conn,
                &chats::Chat {
                    session,
                    chat_id: id,
                    name: None,
                    avatar_media: None,
                    last_msg_pk: None,
                    last_ts: 1,
                    unread: 0,
                    unread_mentions: 0,
                    archived: false,
                    pinned: false,
                    muted_until: None,
                    draft: None,
                    raw_json: None,
                },
            )
            .map(|_| ())
        })
        .await
        .expect("stores the group");

    within("the refresh", h.app.refresh_avatar(group.clone()))
        .await
        .expect("asks now");
    assert_eq!(h.picture_asks("120363000000000099@g.us"), ["true"]);
}

/// Review M4: a fetch that failed isn't asked for again at the next scroll
/// stop: it waits [`FAILURE_BACKOFF`] first.
#[tokio::test]
async fn a_failed_fetch_waits_before_it_asks_again() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    h.mock
        .fault("/api/{session}/chats/{chat_id}/picture", Fault::status(404))
        .expect("the fault applies");
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Failed]
    );

    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::BackedOff]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"], "nothing asked");

    h.clock.move_by(FAILURE_BACKOFF + Duration::from_secs(1));
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false", "false"]);
}

/// Review M5 (R6): avatars share the server's download turns: while every
/// one of them is held, no picture is asked for.
#[tokio::test]
async fn avatars_wait_for_the_servers_download_turns() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let held = h.app.media().hold_turns(h.session.server).await;
    let mut waiting = h.app.avatars().waiting_for_turns();

    h.app.ensure_avatars(vec![english.clone()]);
    within(
        "the fetch waits for a turn",
        waiting.wait_for(|count| *count > 0),
    )
    .await
    .expect("the avatars run");
    assert_eq!(h.picture_asks(ENGLISH_CHAT), Vec::<String>::new());

    drop(held);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["false"]);
}

/// Review N1: a fetch that no server answered, as for a server that isn't
/// connected (at start, before its link is up), isn't a failure that waits:
/// the next scroll stop asks again.
#[tokio::test]
async fn a_server_that_isnt_connected_makes_nothing_wait() {
    use switchloft_store::repo::servers;
    use waha_types::{Engine, ServerId, Tier};

    let mut h = Harness::start().await;
    let offline = ChatRef {
        session: SessionKey {
            server: ServerId::new(),
            name: SESSION.to_owned(),
        },
        chat_id: ChatId::parse(ENGLISH_CHAT).expect("an id"),
    };
    let chat = offline.clone();
    h.app
        .store()
        .write(move |conn| {
            servers::insert(
                conn,
                &servers::Server {
                    id: chat.session.server,
                    name: "Offline".to_owned(),
                    base_url: "http://127.0.0.1:9".to_owned(),
                    engine: Engine::Unknown,
                    version: None,
                    tier: Tier::Unknown,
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
                &chats::Chat {
                    session: chat.session.clone(),
                    chat_id: chat.chat_id.clone(),
                    name: None,
                    avatar_media: None,
                    last_msg_pk: None,
                    last_ts: 1,
                    unread: 0,
                    unread_mentions: 0,
                    archived: false,
                    pinned: false,
                    muted_until: None,
                    draft: None,
                    raw_json: None,
                },
            )
            .map(|_| ())
        })
        .await
        .expect("stores the server and its chat");

    h.app.ensure_avatars(vec![offline.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&offline)).await,
        [Outcome::Failed]
    );
    h.app.ensure_avatars(vec![offline.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&offline)).await,
        [Outcome::Failed],
        "it asks again, without waiting"
    );
}

/// Review N3: an avatar whose file was deleted behind the cache's back, as
/// an OS purge of cache folders does, is fetched again at once.
#[tokio::test]
async fn an_avatar_deleted_behind_the_caches_back_is_fetched_again() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    h.app.ensure_avatars(vec![english.clone()]);
    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    let path = h.avatar_path(&english).await.expect("a file");
    std::fs::remove_file(&path).expect("deletes");

    h.app.ensure_avatars(vec![english.clone()]);

    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert!(Path::new(&path).exists(), "it came back");
}

/// PR #251 review (Copilot): the cooldown runs from when WAHA was asked,
/// not from when the refresh was called: one that waited for its turn
/// doesn't let the next one ask again sooner. While it waits, another
/// refresh of the chat is a cooldown too.
#[tokio::test]
async fn the_cooldown_runs_from_when_the_refresh_asked() {
    let h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let held = h.app.avatars().hold_turns(&h.session).await;
    let waiting = {
        let app = &h.app;
        let english = english.clone();
        async move { app.refresh_avatar(english).await }
    };
    let during = async {
        while !h.app.avatars().is_refreshing(&english) {
            tokio::task::yield_now().await;
        }
        assert!(matches!(
            h.app.refresh_avatar(english.clone()).await,
            Err(AvatarError::Cooldown { .. })
        ));
        h.clock.move_by(Duration::from_secs(9 * 60));
        drop(held);
    };
    let (first, ()) = within("the refresh", async { tokio::join!(waiting, during) }).await;
    first.expect("refreshes");
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["true"]);

    h.clock.move_by(Duration::from_secs(2 * 60));
    match h.app.refresh_avatar(english.clone()).await {
        Err(AvatarError::Cooldown { retry_after }) => {
            assert_eq!(retry_after, Duration::from_secs(8 * 60));
        }
        other => panic!("not a cooldown: {other:?}"),
    }
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["true"], "nothing asked");
}

/// PR #251 review (Copilot): a contact's avatar that comes after its session
/// was deleted isn't stored: the contact isn't added again.
#[tokio::test]
async fn a_deleted_sessions_contact_isnt_added_again() {
    use switchloft_store::repo::sessions;

    let mut h = Harness::start().await;
    let member = h.chat("15550009999@c.us");
    let session = h.session.clone();
    h.app
        .store()
        .write(move |conn| sessions::mark_deleted(conn, &session, 1))
        .await
        .expect("marks the session deleted");

    h.app.ensure_avatars(vec![member.clone()]);

    assert_eq!(
        h.ended(std::slice::from_ref(&member)).await,
        [Outcome::Failed]
    );
    let (session, id) = (member.session.clone(), member.chat_id.clone());
    let contact = h
        .app
        .store()
        .read(move |conn| stored::contact(conn, &session, &id))
        .await
        .expect("reads");
    assert_eq!(contact, None);
}

/// PR #251 review (Copilot): an overview link that answers something that
/// isn't a picture, as an HTML page, isn't the avatar: the endpoint's is.
#[tokio::test]
async fn a_link_that_isnt_a_picture_falls_back_to_the_endpoint() {
    let mut h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let foreign = h.mock.start_foreign_origin().await.expect("starts");
    let page = format!("{}/pictures/22222222222.html", foreign.base_url());
    h.set_overview_picture(&english, &page).await;

    h.app.ensure_avatars(vec![english.clone()]);

    assert_eq!(
        h.ended(std::slice::from_ref(&english)).await,
        [Outcome::Picture]
    );
    assert_eq!(
        h.picture_asks(ENGLISH_CHAT),
        ["false"],
        "the endpoint was asked"
    );
    let path = h.avatar_path(&english).await.expect("a file");
    let bytes = std::fs::read(&path).expect("reads");
    assert_eq!(bytes.get(..2), Some(&[0xFF, 0xD8][..]), "a JPEG");
}

/// PR #251 review: a refresh cancelled while it waits for its turns asked
/// nothing: it leaves no reservation and no cooldown behind.
#[tokio::test]
async fn a_cancelled_refresh_leaves_no_cooldown() {
    let h = Harness::start().await;
    let english = h.chat(ENGLISH_CHAT);
    let held = h.app.avatars().hold_turns(&h.session).await;
    {
        let refresh = h.app.refresh_avatar(english.clone());
        tokio::pin!(refresh);
        within("the reservation", async {
            while !h.app.avatars().is_refreshing(&english) {
                tokio::select! {
                    biased;
                    ended = &mut refresh => panic!("it ended: {ended:?}"),
                    () = tokio::task::yield_now() => {}
                }
            }
        })
        .await;
    }
    assert!(!h.app.avatars().is_refreshing(&english), "cancelled");
    drop(held);

    within("the refresh", h.app.refresh_avatar(english.clone()))
        .await
        .expect("asks now");
    assert_eq!(h.picture_asks(ENGLISH_CHAT), ["true"]);
}

/// Review N1 and PR #251: only a failure that a server answered makes a
/// chat wait. A picture that isn't one is; a server that isn't connected,
/// or a chat without an avatar, isn't.
#[test]
fn only_a_servers_failure_makes_a_chat_wait() {
    for error in [
        MediaError::NotAPicture,
        MediaError::BadLink,
        MediaError::TooLarge,
        MediaError::Failed,
    ] {
        assert!(server_failed(&AvatarError::Media(error)));
    }
    for error in [
        AvatarError::Media(MediaError::NotConnected),
        AvatarError::Media(MediaError::NotCached),
        AvatarError::NoAvatar,
    ] {
        assert!(!server_failed(&error), "{error:?}");
    }
}
