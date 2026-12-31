//! Unread and mention counts on a real `store.db`, written by ingest as it
//! is in the app (spec M3-07, M3-07b). The window is a `watch` value the
//! tests set, as the bridge does. Nothing sleeps.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use switchloft_store::Store;
use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::{self, Chat, StoredChat};
use switchloft_store::repo::servers::{self, Server};
use switchloft_store::repo::sessions::{self, Session};
use switchloft_store::repo::sync_state::{self, SyncState};
use switchloft_store::repo::uncounted;
use tokio::sync::mpsc;
use tokio::time::timeout;
use waha_types::{Engine, MeInfo, ServerId, SessionStatus, Tier, WaMessage, WahaEnvironment};
use waha_ws::{Envelope, Event};

use super::*;
use crate::events::{SessionView, UiEvent};
use crate::normalize::{AliasSource, MergeOutcome, Normalizer};
use crate::sync::ingest::Ingest;

/// The account of both sessions: the ids of the #64 fixtures' `me`.
const ME: &str = "11111111111@c.us";
const ME_LID: &str = "100000000000001@lid";
/// People who write.
const CONTACT: &str = "22222222222@c.us";
const OTHER: &str = "33333333333@c.us";
/// [`CONTACT`]'s other id.
const CONTACT_LID: &str = "100000000000022@lid";
/// The fixtures' group.
const GROUP: &str = "120363000000000001@g.us";
/// Its member who writes in the fixtures.
const MEMBER_LID: &str = "100000000000099@lid";
/// The two sessions.
const DEFAULT: &str = "default";
const WORK: &str = "work";

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A folder under the system temp folder, removed on drop. Removal errors
/// are ignored: on Windows the store can hold the files for a moment after it
/// is dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-unread-{}-{}",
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

async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

fn chat_id(text: &str) -> ChatId {
    ChatId::parse(text).expect("a chat id")
}

fn totals(chats: u32, messages: u32, mentions: u32) -> UnreadTotals {
    UnreadTotals {
        chats,
        messages,
        mentions,
    }
}

/// A store with one server of `engine` and its sessions `default` and `work`,
/// both logged in as [`ME`], and ingest over it with the counters.
struct Harness {
    store: Store,
    server: ServerId,
    engine: Engine,
    window: watch::Sender<WindowState>,
    changes: Changes,
    /// The normalizer ingest uses, to learn pairs as a lookup would.
    normalizer: Normalizer,
    ingest: Ingest,
    events: mpsc::Receiver<UiEvent>,
    _dir: TempDir,
}

impl Harness {
    async fn new() -> Self {
        Self::of(Engine::Gows).await
    }

    async fn of(engine: Engine) -> Self {
        Self::reading(engine, kinds::mentioned_ids).await
    }

    /// The same, with counters that read the mentioned ids with
    /// `mentioned_ids` instead of the engines' adapters.
    async fn reading(engine: Engine, mentioned_ids: MentionedIds) -> Self {
        let dir = TempDir::new();
        let store = Store::open(&dir.0).await.expect("opens");
        let server = ServerId::new();
        let row = Server {
            id: server,
            name: "Test".to_owned(),
            base_url: "http://localhost:3000".to_owned(),
            engine,
            version: None,
            tier: Tier::Core,
            worker_id: None,
            key_ref: None,
            key_scope: None,
            tls_mode: None,
            insecure_http: false,
            ssh_profile_id: None,
            last_seen_at: None,
        };
        store
            .write(move |conn| {
                servers::insert(conn, &row)?;
                for name in [DEFAULT, WORK] {
                    sessions::upsert(conn, &session_row(server, name))?;
                }
                Ok(())
            })
            .await
            .expect("stores the server and its sessions");
        let (sender, events) = mpsc::channel(4096);
        let normalizer = Normalizer::new(store.clone(), sender.clone());
        let changes = Changes::new(store.clone(), sender);
        let window = watch::Sender::new(WindowState::default());
        let counters = ChatCounters::reading(window.subscribe(), mentioned_ids);
        let ingest = Ingest::start(
            changes.clone(),
            normalizer.clone(),
            vec![Arc::new(counters)],
        );
        Self {
            store,
            server,
            engine,
            window,
            changes,
            normalizer,
            ingest,
            events,
            _dir: dir,
        }
    }

    fn session(&self, name: &str) -> SessionKey {
        SessionKey {
            server: self.server,
            name: name.to_owned(),
        }
    }

    fn chat(&self, session: &str, chat: &str) -> ChatRef {
        ChatRef {
            session: self.session(session),
            chat_id: chat_id(chat),
        }
    }

    /// Says what the window shows, as the bridge does.
    fn show(&self, visible: bool, focused: Option<(&str, &str)>) {
        let focused_chat = focused.map(|(session, chat)| self.chat(session, chat));
        self.window.send_replace(WindowState {
            visible,
            focused_chat,
        });
    }

    /// Queues `message` from the socket of the session `name`.
    async fn live(&self, name: &str, message: WaMessage) {
        self.event(name, Event::MessageAny(Box::new(message))).await;
    }

    async fn event(&self, name: &str, payload: Event) {
        let envelope = Envelope {
            id: "evt_01kdvdpqwrhfh8nqntnn13rf99".to_owned(),
            timestamp: 1_767_225_600_000,
            event: payload.name().to_owned(),
            session: name.to_owned(),
            metadata: None,
            me: None,
            engine: Some(self.engine),
            environment: None,
            payload,
        };
        self.ingest.event(self.server, envelope).await;
    }

    async fn page(&self, name: &str, origin: Origin, messages: Vec<WaMessage>) {
        let page = self
            .ingest
            .page(self.session(name), self.engine, origin, messages);
        within("the page", page).await.expect("stores the page");
    }

    /// Ends the session's first sync as its last write does
    /// (`initial::finish_initial`, which queues it in ingest; these tests
    /// settle ingest first): its `sync_state` row says it is done, and
    /// the messages it stored without counting are forgotten. Until then, the
    /// session has no row: its first sync runs.
    async fn end_first_sync(&self, name: &str) {
        let session = self.session(name);
        self.store
            .write(move |conn| {
                let state = SyncState {
                    session: session.clone(),
                    last_event_ts: None,
                    last_overview_at: None,
                    gap_fill_cursor: None,
                };
                sync_state::upsert(conn, &state)?;
                uncounted::forget(conn, &session)?;
                Ok(())
            })
            .await
            .expect("ends the first sync");
    }

    /// Waits until everything queued so far is committed: an empty page goes
    /// after it.
    async fn settle(&self) {
        self.page(DEFAULT, Origin::History, Vec::new()).await;
    }

    /// The chat's unread messages and mentions; `(0, 0)` when it isn't
    /// stored.
    async fn counts(&self, session: &str, chat: &str) -> (u32, u32) {
        let (session, chat) = (self.session(session), chat_id(chat));
        let stored = self
            .store
            .read(move |conn| chats::get(conn, &session, &chat))
            .await
            .expect("reads");
        stored.map_or((0, 0), |row| (row.chat.unread, row.chat.unread_mentions))
    }

    async fn totals(&self, session: &str) -> UnreadTotals {
        let session = self.session(session);
        self.store
            .read(move |conn| chats::unread_totals(conn, &session))
            .await
            .expect("reads")
    }

    async fn summary(&self) -> UnreadSummary {
        self.store.read(summary).await.expect("reads")
    }

    /// Every event so far.
    fn events(&mut self) -> Vec<UiEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }
}

fn session_row(server: ServerId, name: &str) -> Session {
    Session {
        key: SessionKey {
            server,
            name: name.to_owned(),
        },
        status: SessionStatus::Working,
        status_data_json: None,
        status_at: None,
        me_id: Some(chat_id(ME)),
        me_lid: Some(chat_id(ME_LID)),
        me_pushname: None,
        metadata_json: None,
        config_json: None,
        config_hash: None,
        color: None,
        last_activity_at: None,
        me_jid: None,
        assigned_worker: None,
        me_restrictions_json: None,
    }
}

fn wa_message(fields: Value) -> WaMessage {
    let mut message = json!({
        "timestamp": 1_767_225_600, "fromMe": false, "to": ME, "body": "Hi",
        "hasMedia": false, "ack": 2, "ackName": "DEVICE", "_data": {},
    });
    let object = message.as_object_mut().expect("an object");
    for (name, value) in fields.as_object().expect("an object") {
        object.insert(name.clone(), value.clone());
    }
    serde_json::from_value(message).expect("a message")
}

/// An incoming text in the direct chat `chat`.
fn text(chat: &str, bare: &str, body: &str) -> WaMessage {
    wa_message(json!({ "id": format!("false_{chat}_{bare}"), "from": chat, "body": body }))
}

/// A text the account sent to `chat`.
fn own(chat: &str, bare: &str) -> WaMessage {
    wa_message(json!({
        "id": format!("true_{chat}_{bare}"), "from": ME, "fromMe": true, "to": chat,
        "source": "app",
    }))
}

/// The `SessionUpsert`s in `events`, as each session and its totals.
fn told_totals(events: &[UiEvent]) -> Vec<(String, UnreadTotals)> {
    events
        .iter()
        .filter_map(|event| match event {
            UiEvent::SessionUpsert { session } => Some((session.key.name.clone(), session.unread)),
            _ => None,
        })
        .collect()
}

/// The chat rows of the `ChatsUpsert`s in `events`, in order, as each
/// chat's id with its unread messages and mentions.
fn told_chats(events: &[UiEvent]) -> Vec<(String, u32, u32)> {
    events
        .iter()
        .filter_map(|event| match event {
            UiEvent::ChatsUpsert { chats } => Some(chats),
            _ => None,
        })
        .flatten()
        .map(|row| {
            (
                row.chat.chat_id.to_string(),
                row.chat.unread,
                row.chat.unread_mentions,
            )
        })
        .collect()
}

// ---- AC1 (R1, R2): the chat in view ------------------------------------------

/// AC1 (R1, R2): an incoming message counts while its chat isn't in view: the
/// window is hidden, with or without the chat, or shows another chat, or the
/// same chat of another session.
#[tokio::test]
async fn an_incoming_message_counts_while_its_chat_is_not_in_view() {
    for (case, visible, focused) in [
        ("visible, no chat", true, None),
        ("hidden, no chat", false, None),
        ("hidden, its chat", false, Some((DEFAULT, CONTACT))),
        ("visible, another chat", true, Some((DEFAULT, OTHER))),
        (
            "visible, its chat of another session",
            true,
            Some((WORK, CONTACT)),
        ),
    ] {
        let h = Harness::new().await;
        h.show(visible, focused);
        h.live(DEFAULT, text(CONTACT, "A1", "hi")).await;
        h.settle().await;
        assert_eq!(h.counts(DEFAULT, CONTACT).await, (1, 0), "{case}");
    }
}

/// AC1 (R2): a message for the chat in view of a visible window doesn't
/// count, also when the window names the chat by its other id (#66). Once
/// the window shows something else, the next one counts.
#[tokio::test]
async fn a_message_in_the_chat_in_view_does_not_count() {
    let h = Harness::new().await;
    h.show(true, Some((DEFAULT, CONTACT)));
    h.live(DEFAULT, text(CONTACT, "B1", "seen at once")).await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0));

    let session = h.session(DEFAULT);
    h.store
        .write(move |conn| {
            aliases::upsert(conn, &session, &chat_id(CONTACT_LID), &chat_id(CONTACT))
        })
        .await
        .expect("learns the pair");
    h.show(true, Some((DEFAULT, CONTACT_LID)));
    h.live(DEFAULT, text(CONTACT, "B2", "seen by the other id"))
        .await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0));

    h.show(true, Some((DEFAULT, OTHER)));
    h.live(DEFAULT, text(CONTACT, "B3", "not in view")).await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (1, 0));
}

// ---- AC2 (R3): what never counts ---------------------------------------------

/// What one case of [`what_is_not_new_and_incoming_leaves_the_counts_alone`]
/// feeds ingest, in order.
enum Feed {
    Page(Origin, Box<WaMessage>),
    Live(Box<Event>),
    /// The session's first sync ends ([`Harness::end_first_sync`]).
    FirstSyncEnds,
}

/// AC2 (R3): first syncs, older history, a duplicate, one's own message, a
/// system line and a status change no count. A gap-fill counts like the
/// socket (R1), and a message counted once never counts again.
///
/// A first sync's message whose socket copy comes while the first sync runs
/// counts once: M3-07b R1 replaces R3 for that case. After the first sync,
/// such a copy is a duplicate, and counts nothing.
#[tokio::test]
async fn what_is_not_new_and_incoming_leaves_the_counts_alone() {
    use waha_mock::builders::{self, Participant, ParticipantsChange, Role};

    const STATUS: &str = "status@broadcast";
    let member = Participant {
        id: MEMBER_LID.to_owned(),
        pn: None,
        role: Role::Participant,
    };
    let joined = builders::group_v2_participants(
        waha_mock::Engine::Gows,
        GROUP,
        ParticipantsChange::Join,
        std::slice::from_ref(&member),
        1_767_225_700,
    );
    let system =
        || Event::GroupParticipants(serde_json::from_value(joined.clone()).expect("an event"));
    let status = wa_message(json!({
        "id": format!("false_{STATUS}_S1_{CONTACT}"), "from": STATUS,
        "participant": CONTACT, "body": "a status",
    }));
    let any = |message: WaMessage| Event::MessageAny(Box::new(message));
    let first = text(CONTACT, "C1", "first");
    let cases: Vec<(&str, Vec<Feed>, u32)> = vec![
        (
            "initial",
            vec![Feed::Page(Origin::Initial, Box::new(first.clone()))],
            0,
        ),
        (
            "history",
            vec![Feed::Page(Origin::History, Box::new(first.clone()))],
            0,
        ),
        (
            "a duplicate of a first sync's, after it",
            vec![
                Feed::Page(Origin::Initial, Box::new(first.clone())),
                Feed::FirstSyncEnds,
                Feed::Live(Box::new(any(first.clone()))),
                Feed::Page(Origin::GapFill, Box::new(first.clone())),
            ],
            0,
        ),
        (
            "a first sync's page once the session has synced",
            vec![
                Feed::FirstSyncEnds,
                Feed::Page(Origin::Initial, Box::new(first.clone())),
                Feed::Live(Box::new(any(first.clone()))),
                Feed::Page(Origin::GapFill, Box::new(first.clone())),
            ],
            0,
        ),
        (
            "a duplicate of a first sync's, during it (M3-07b)",
            vec![
                Feed::Page(Origin::Initial, Box::new(first.clone())),
                Feed::Live(Box::new(any(first.clone()))),
                Feed::Page(Origin::GapFill, Box::new(first.clone())),
            ],
            1,
        ),
        (
            "from me",
            vec![
                Feed::Live(Box::new(any(own(CONTACT, "M1")))),
                Feed::Page(Origin::GapFill, Box::new(own(CONTACT, "M2"))),
            ],
            0,
        ),
        ("a system line", vec![Feed::Live(Box::new(system()))], 0),
        (
            "a status",
            vec![
                Feed::Live(Box::new(any(status.clone()))),
                Feed::Page(Origin::GapFill, Box::new(status.clone())),
            ],
            0,
        ),
        (
            "a gap-fill",
            vec![Feed::Page(Origin::GapFill, Box::new(first.clone()))],
            1,
        ),
        (
            "a duplicate of a counted one",
            vec![
                Feed::Live(Box::new(any(first.clone()))),
                Feed::Live(Box::new(any(first.clone()))),
                Feed::Page(Origin::GapFill, Box::new(first.clone())),
                Feed::Page(Origin::Initial, Box::new(first.clone())),
            ],
            1,
        ),
    ];
    for (case, feed, expected) in cases {
        let h = Harness::new().await;
        for item in feed {
            match item {
                Feed::Page(origin, message) => h.page(DEFAULT, origin, vec![*message]).await,
                Feed::Live(event) => {
                    h.event(DEFAULT, *event).await;
                    h.settle().await;
                }
                Feed::FirstSyncEnds => h.end_first_sync(DEFAULT).await,
            }
        }
        let counted = h.totals(DEFAULT).await;
        assert_eq!(counted, totals(expected, expected, 0), "{case}");
    }
}

// ---- M3-07b: a message that comes during the first sync ----------------------

/// M3-07b, AC1 (R1, R3): the session's first sync stores a message before
/// its socket copy is ingested, in batches of their own or in one. The page
/// counts nothing; the socket copy counts it once, and the UI hears the
/// chat with its count, as for a new message, and the session's totals
/// (M3-07 R6), also when the copy is the same as the row the page stored.
/// Another socket copy, or a gap-fill's, counts it no more.
#[tokio::test]
async fn a_first_syncs_message_counts_once_when_its_socket_copy_comes_during_it() {
    for together in [false, true] {
        let mut h = Harness::new().await;
        let message = text(CONTACT, "F1", "sent during the first sync");
        if together {
            let page = h.page(DEFAULT, Origin::Initial, vec![message.clone()]);
            tokio::join!(page, h.live(DEFAULT, message.clone()));
            h.settle().await;
        } else {
            h.page(DEFAULT, Origin::Initial, vec![message.clone()])
                .await;
            assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0), "the page");
            let _ = h.events();
            h.live(DEFAULT, message.clone()).await;
            h.settle().await;
        }
        assert_eq!(
            h.counts(DEFAULT, CONTACT).await,
            (1, 0),
            "its socket copy, together: {together}"
        );
        let events = h.events();
        // Together, the page and the copy can be one batch or two: the last
        // row the UI hears is the counted one either way.
        let told = told_chats(&events);
        assert_eq!(
            told.last(),
            Some(&(CONTACT.to_owned(), 1, 0)),
            "the chat told, together: {together}: {told:?}"
        );
        if !together {
            assert_eq!(told, [(CONTACT.to_owned(), 1, 0)], "the chat told once");
            let told = told_totals(&events);
            assert_eq!(told, [(DEFAULT.to_owned(), totals(1, 1, 0))], "told");
        }

        h.live(DEFAULT, message.clone()).await;
        h.page(DEFAULT, Origin::GapFill, vec![message]).await;
        assert_eq!(
            h.counts(DEFAULT, CONTACT).await,
            (1, 0),
            "more copies, together: {together}"
        );
    }
}

/// M3-07b, AC2 (R1, R3): the socket copy comes first and counts. The first
/// sync's page that stores the message again, in the same batch or a later
/// one, and a second socket copy after it count it no more.
#[tokio::test]
async fn a_socket_message_that_a_first_sync_page_stores_again_counts_once() {
    for together in [false, true] {
        let h = Harness::new().await;
        let message = text(CONTACT, "F2", "sent during the first sync");
        if together {
            let page = h.page(DEFAULT, Origin::Initial, vec![message.clone()]);
            tokio::join!(h.live(DEFAULT, message.clone()), page);
        } else {
            h.live(DEFAULT, message.clone()).await;
            h.settle().await;
            assert_eq!(h.counts(DEFAULT, CONTACT).await, (1, 0), "the socket");
            h.page(DEFAULT, Origin::Initial, vec![message.clone()])
                .await;
        }
        h.live(DEFAULT, message).await;
        h.settle().await;
        assert_eq!(
            h.counts(DEFAULT, CONTACT).await,
            (1, 0),
            "together: {together}"
        );
    }
}

/// M3-07b, AC3 (R2): what the first sync stores and the socket never
/// brings during it counts nothing, as before. Nor does a socket copy that
/// comes after the first sync ended: its end forgot what it held back. The
/// account's own messages and statuses never count, also when their socket
/// copies come during the first sync.
#[tokio::test]
async fn a_first_syncs_history_counts_nothing_without_its_socket_copy_during_it() {
    const STATUS: &str = "status@broadcast";
    let h = Harness::new().await;
    let history = text(CONTACT, "H1", "history");
    let mine = own(CONTACT, "H2");
    let status = wa_message(json!({
        "id": format!("false_{STATUS}_H3_{CONTACT}"), "from": STATUS,
        "participant": CONTACT, "body": "a status",
    }));
    let late = text(OTHER, "H4", "on the socket after the first sync");
    h.page(
        DEFAULT,
        Origin::Initial,
        vec![history, mine.clone(), status.clone(), late.clone()],
    )
    .await;
    h.live(DEFAULT, mine).await;
    h.live(DEFAULT, status).await;
    h.settle().await;
    assert_eq!(h.totals(DEFAULT).await, totals(0, 0, 0), "during it");

    h.end_first_sync(DEFAULT).await;
    h.live(DEFAULT, late).await;
    h.settle().await;
    assert_eq!(h.totals(DEFAULT).await, totals(0, 0, 0), "after it");
}

/// M3-07b (R1; M3-07 R2): the socket copy of a first sync's message that
/// comes while its chat is in view counts nothing, and uses up the message's
/// one count: a later copy, with the chat no longer in view, counts nothing
/// either.
#[tokio::test]
async fn a_first_syncs_message_whose_socket_copy_comes_in_view_counts_nothing() {
    let h = Harness::new().await;
    let message = text(CONTACT, "IV1", "seen at once");
    h.page(DEFAULT, Origin::Initial, vec![message.clone()])
        .await;
    h.show(true, Some((DEFAULT, CONTACT)));
    h.live(DEFAULT, message.clone()).await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0), "in view");

    h.show(true, Some((DEFAULT, OTHER)));
    h.live(DEFAULT, message).await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0), "seen already");
}

/// M3-07b, AC4 (M3-07 R4): mentions follow the same rule. A first sync's
/// message that mentions the account, by its text or by its mentioned ids,
/// counts its mention once, with its socket copy, whichever copy came first.
/// The UI hears each chat with its mention once the socket copy counts it.
#[tokio::test]
async fn a_first_syncs_mention_counts_once_with_its_socket_copy() {
    const THIRD: &str = "44444444444@c.us";
    let mut h = Harness::reading(Engine::Gows, stand_in).await;
    let by_text = text(CONTACT, "N1", "@11111111111 look");
    let by_ids = WaMessage {
        data: json!({ "standIn": { "Gows": [ME] } }),
        ..text(OTHER, "N2", "look")
    };
    for message in [&by_text, &by_ids] {
        h.page(DEFAULT, Origin::Initial, vec![message.clone()])
            .await;
    }
    assert_eq!(h.totals(DEFAULT).await, totals(0, 0, 0), "the pages");
    let _ = h.events();
    for message in [by_text, by_ids] {
        h.live(DEFAULT, message.clone()).await;
        h.live(DEFAULT, message).await;
    }
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (1, 1), "by its text");
    assert_eq!(h.counts(DEFAULT, OTHER).await, (1, 1), "by its ids");
    assert_eq!(
        told_chats(&h.events()),
        [(CONTACT.to_owned(), 1, 1), (OTHER.to_owned(), 1, 1)],
        "the chats told"
    );

    let socket_first = text(THIRD, "N3", "@100000000000001 look");
    h.live(DEFAULT, socket_first.clone()).await;
    h.page(DEFAULT, Origin::Initial, vec![socket_first.clone()])
        .await;
    h.live(DEFAULT, socket_first).await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, THIRD).await, (1, 1), "the socket first");
    assert_eq!(h.totals(DEFAULT).await, totals(3, 3, 3));
}

// ---- AC3 (R4): mentions ------------------------------------------------------

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/events")
}

/// An engine's `group-text` fixture of `message.any`: its envelope, with the
/// payload as a message to change.
fn group_fixture(engine: &str) -> (Envelope, WaMessage) {
    let path = fixtures_dir()
        .join(engine)
        .join("message.any")
        .join("group-text.json");
    let text = std::fs::read_to_string(&path).expect("reads the fixture");
    let json: Value = serde_json::from_str(&text).expect("JSON");
    let field = |name: &str| json[name].clone();
    let payload: WaMessage = serde_json::from_value(field("payload")).expect("a message");
    let envelope = Envelope {
        id: field("id").as_str().expect("an id").to_owned(),
        timestamp: field("timestamp").as_i64().expect("a time"),
        event: "message.any".to_owned(),
        session: field("session").as_str().expect("a session").to_owned(),
        metadata: None,
        me: serde_json::from_value::<MeInfo>(field("me")).ok(),
        engine: serde_json::from_value(field("engine")).ok(),
        environment: serde_json::from_value::<WahaEnvironment>(field("environment")).ok(),
        payload: Event::MessageAny(Box::new(payload.clone())),
    };
    (envelope, payload)
}

/// AC3 (R4): on each engine's group fixture, whose `me` is the session's
/// account, a body with `@` and the own `@c.us` or `@lid` number as a whole
/// token is a mention. Another number, one that starts with the own number,
/// or the number inside a word or without `@` is not. Each message counts as
/// unread either way.
#[tokio::test]
async fn a_body_mention_of_the_own_number_counts_on_every_engines_fixture() {
    let cases = [
        ("the own @c.us number", "@11111111111 look at this", true),
        ("the own @lid number", "look at this @100000000000001", true),
        ("between brackets, at the end", "look (@11111111111).", true),
        ("on a line of its own", "look\n@100000000000001\nhere", true),
        ("another number", "@22222222222 look at this", false),
        (
            "a number that starts with the own",
            "@111111111112 look",
            false,
        ),
        (
            "a number that ends with the own",
            "@911111111111 look",
            false,
        ),
        ("the own number in a word", "mail@11111111111 look", false),
        ("letters after the number", "@11111111111abc look", false),
        ("the own number without @", "11111111111 look", false),
    ];
    for (engine_name, engine) in [
        ("webjs", Engine::Webjs),
        ("noweb", Engine::Noweb),
        ("gows", Engine::Gows),
    ] {
        let h = Harness::of(engine).await;
        let (envelope, payload) = group_fixture(engine_name);
        let mut expected = (0, 0);
        for (n, (case, body, mention)) in cases.iter().enumerate() {
            let message = WaMessage {
                id: payload
                    .id
                    .replace("AAAAAAAAAAAAAAAAAAA6", &format!("MENTION{n:02}")),
                body: Some((*body).to_owned()),
                ..payload.clone()
            };
            let envelope = Envelope {
                payload: Event::MessageAny(Box::new(message)),
                ..envelope.clone()
            };
            h.ingest.event(h.server, envelope).await;
            h.settle().await;
            expected.0 += 1;
            expected.1 += u32::from(*mention);
            let counts = h.counts(DEFAULT, GROUP).await;
            assert_eq!(counts, expected, "{engine_name}: {case}");
        }
    }
}

/// AC3 (R4): among a message's mentioned ids, the own `@c.us` id, the own
/// `@lid` and an id that is an alias of either (#66) are a mention, also
/// with a device number. Another id, or one that starts with the own
/// number, is not. A session that names no account has no mentions.
#[tokio::test]
async fn mentioned_ids_match_the_own_ids_and_their_aliases() {
    const ALIAS: &str = "100000000000077@lid";
    let h = Harness::new().await;
    let (default, work) = (h.session(DEFAULT), h.session(WORK));
    let unknown = h.session("unknown");
    let only_the_phone_id = Session {
        me_lid: None,
        ..session_row(h.server, WORK)
    };
    let alias_of = default.clone();
    h.store
        .write(move |conn| {
            sessions::upsert(conn, &only_the_phone_id)?;
            aliases::upsert(conn, &alias_of, &chat_id(ALIAS), &chat_id(ME))
        })
        .await
        .expect("stores");
    for (session, ids, mention) in [
        (&default, vec![ME], true),
        (&default, vec![ME_LID], true),
        (&default, vec![CONTACT, ALIAS], true),
        (&default, vec!["11111111111:7@c.us"], true),
        (&default, vec![CONTACT, OTHER], false),
        (&default, vec!["111111111112@c.us"], false),
        (&default, vec![], false),
        (&work, vec![ME], true),
        (&work, vec![ME_LID], false),
        (&unknown, vec![ME], false),
    ] {
        let (key, listed) = (session.clone(), ids.clone());
        let found = h
            .store
            .read(move |conn| {
                let ids: Vec<ChatId> = listed.iter().map(|id| chat_id(id)).collect();
                mentions(conn, &key, None, &ids)
            })
            .await
            .expect("reads");
        assert_eq!(found, mention, "{}: {ids:?}", session.name);
    }
}

/// A stand-in for the engines' adapters, which read no mentioned ids yet
/// (#210): the ids listed under `_data.standIn`, by the engine's name.
fn stand_in(engine: Engine, data: &Value) -> Vec<ChatId> {
    let listed = data["standIn"][format!("{engine:?}")].as_array();
    let ids = listed.into_iter().flatten().filter_map(Value::as_str);
    ids.filter_map(|id| ChatId::parse(id).ok()).collect()
}

/// AC3 (R4), the id rule: on each engine's group fixture, ingest hands the
/// message's `_data` to the adapter of its server's engine, and the ids it
/// reads decide the mention. The own `@c.us` id, the own `@lid` or an alias
/// of either is a mention; another id is not, and neither is the own id
/// where another engine would have it. The body names no one, so only the
/// ids count.
///
/// The adapter here is a stand-in: no engine's `_data` path is documented,
/// and the real ones read none yet (#210).
#[tokio::test]
async fn the_mentioned_ids_of_the_servers_engine_count_on_every_engines_fixture() {
    const ALIAS: &str = "100000000000077@lid";
    for (engine_name, engine, elsewhere) in [
        ("webjs", Engine::Webjs, "Gows"),
        ("noweb", Engine::Noweb, "Webjs"),
        ("gows", Engine::Gows, "Noweb"),
    ] {
        let h = Harness::reading(engine, stand_in).await;
        let session = h.session(DEFAULT);
        h.store
            .write(move |conn| aliases::upsert(conn, &session, &chat_id(ALIAS), &chat_id(ME)))
            .await
            .expect("learns the pair");
        let (envelope, payload) = group_fixture(engine_name);
        let name = format!("{engine:?}");
        let cases = [
            (
                "the own @c.us id",
                json!({ name.as_str(): [CONTACT, ME] }),
                true,
            ),
            ("the own @lid", json!({ name.as_str(): [ME_LID] }), true),
            (
                "an alias of the own id",
                json!({ name.as_str(): [ALIAS] }),
                true,
            ),
            ("another id", json!({ name.as_str(): [CONTACT] }), false),
            (
                "another engine's",
                json!({ elsewhere: [ME, ME_LID] }),
                false,
            ),
            ("none", json!({}), false),
        ];
        let mut expected = (0, 0);
        for (n, (case, listed, mention)) in cases.into_iter().enumerate() {
            let message = WaMessage {
                id: payload
                    .id
                    .replace("AAAAAAAAAAAAAAAAAAA6", &format!("IDS{n:02}")),
                body: Some("look at this".to_owned()),
                data: json!({ "standIn": listed }),
                ..payload.clone()
            };
            let envelope = Envelope {
                payload: Event::MessageAny(Box::new(message)),
                ..envelope.clone()
            };
            h.ingest.event(h.server, envelope).await;
            h.settle().await;
            expected.0 += 1;
            expected.1 += u32::from(mention);
            let counts = h.counts(DEFAULT, GROUP).await;
            assert_eq!(counts, expected, "{engine_name}: {case}");
        }
    }
}

/// R4 on the row as ingest leaves it (#68): an edit that waited for its
/// message decides with its text, and a message deleted for everyone before
/// it was stored still counts, but mentions no one.
#[tokio::test]
async fn a_waiting_edit_or_revoke_decides_the_mention() {
    let h = Harness::new().await;
    let edit = Event::MessageEdited(Box::new(
        serde_json::from_value(json!({
            "id": format!("false_{CONTACT}_EDITACTION"), "timestamp": 1_767_225_650,
            "from": CONTACT, "fromMe": false, "to": ME, "body": "look @11111111111",
            "hasMedia": false, "editedMessageId": "E1", "_data": {},
        }))
        .expect("an edit"),
    ));
    h.event(DEFAULT, edit).await;
    h.live(DEFAULT, text(CONTACT, "E1", "look")).await;
    h.settle().await;
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (1, 1), "the edit's text");

    let revoke = Event::MessageRevoked(Box::new(
        serde_json::from_value(json!({
            "after": {
                "id": format!("false_{OTHER}_REVOKEACTION"), "timestamp": 1_767_225_650,
                "from": OTHER, "fromMe": false, "to": ME, "body": null, "hasMedia": false,
                "_data": {},
            },
            "before": null, "revokedMessageId": "R1", "_data": {},
        }))
        .expect("a revoke"),
    ));
    h.event(DEFAULT, revoke).await;
    h.live(DEFAULT, text(OTHER, "R1", "look @11111111111"))
        .await;
    h.settle().await;
    assert_eq!(
        h.counts(DEFAULT, OTHER).await,
        (1, 0),
        "deleted for everyone"
    );
}

// ---- AC4 (R5, R6, R7): totals and the reset ----------------------------------

/// AC4 (R5, R6, R7): three chats in two sessions. Each session's
/// `SessionUpsert` and the summary match the chats' counts; a reset sets a
/// chat to 0, tells the chat and its session's lower totals, and the summary
/// drops with it. A second reset changes and tells nothing.
#[tokio::test]
async fn the_totals_follow_the_counts_and_drop_after_a_reset() {
    let mut h = Harness::new().await;
    h.page(
        DEFAULT,
        Origin::GapFill,
        vec![
            text(CONTACT, "T1", "one"),
            text(CONTACT, "T2", "@11111111111 two"),
            text(OTHER, "T3", "three"),
        ],
    )
    .await;
    h.page(
        WORK,
        Origin::GapFill,
        vec![
            text(CONTACT, "W1", "a"),
            text(CONTACT, "W2", "b"),
            text(CONTACT, "W3", "c"),
        ],
    )
    .await;
    let (default, work) = (totals(2, 3, 1), totals(1, 3, 0));
    let told = told_totals(&h.events());
    assert_eq!(
        told,
        [(DEFAULT.to_owned(), default), (WORK.to_owned(), work)]
    );
    assert_eq!(
        h.summary().await,
        UnreadSummary {
            per_session: vec![(h.session(DEFAULT), default), (h.session(WORK), work)],
            total: totals(3, 6, 1),
        }
    );

    let reset_one = reset(&h.changes, h.chat(DEFAULT, CONTACT)).await;
    assert!(reset_one.expect("resets"), "it had unread messages");
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0));
    assert_eq!(h.counts(WORK, CONTACT).await, (3, 0), "another session's");
    let events = h.events();
    let chats: Vec<(ChatId, u32, u32)> = events
        .iter()
        .filter_map(|event| match event {
            UiEvent::ChatsUpsert { chats } => Some(chats),
            _ => None,
        })
        .flatten()
        .map(|row| {
            (
                row.chat.chat_id.clone(),
                row.chat.unread,
                row.chat.unread_mentions,
            )
        })
        .collect();
    assert_eq!(chats, [(chat_id(CONTACT), 0, 0)]);
    assert_eq!(
        told_totals(&events),
        [(DEFAULT.to_owned(), totals(1, 1, 0))]
    );
    assert_eq!(h.summary().await.total, totals(2, 4, 0));

    let again = reset(&h.changes, h.chat(DEFAULT, CONTACT)).await;
    assert!(!again.expect("resets"), "nothing to reset");
    let missing = reset(&h.changes, h.chat(DEFAULT, "44444444444@c.us")).await;
    assert!(!missing.expect("resets"), "no such chat");
    assert_eq!(h.events(), []);
}

/// R5: a reset by the chat's other id (#66) resets the chat it is filed
/// under.
#[tokio::test]
async fn a_reset_by_the_other_id_resets_the_chat() {
    let h = Harness::new().await;
    h.live(DEFAULT, text(CONTACT, "L1", "hi")).await;
    h.settle().await;
    let session = h.session(DEFAULT);
    h.store
        .write(move |conn| {
            aliases::upsert(conn, &session, &chat_id(CONTACT_LID), &chat_id(CONTACT))
        })
        .await
        .expect("learns the pair");
    let reset_by_lid = reset(&h.changes, h.chat(DEFAULT, CONTACT_LID)).await;
    assert!(reset_by_lid.expect("resets"));
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (0, 0));
}

/// R6 (design notes): a batch that counted something tells each session's
/// totals once, after its chats, however many messages it counted. One that
/// counted nothing tells none.
#[tokio::test]
async fn a_batch_tells_each_sessions_totals_once() {
    let mut h = Harness::new().await;
    let _ = h.events();
    h.page(
        DEFAULT,
        Origin::GapFill,
        vec![
            text(CONTACT, "O1", "a"),
            text(OTHER, "O2", "b"),
            text(CONTACT, "O3", "c"),
        ],
    )
    .await;
    let events = h.events();
    assert_eq!(
        told_totals(&events),
        [(DEFAULT.to_owned(), totals(2, 3, 0))]
    );
    let last = events.last().expect("events");
    assert!(
        matches!(last, UiEvent::SessionUpsert { .. }),
        "the totals come last: {last:?}"
    );

    h.show(true, Some((DEFAULT, CONTACT)));
    h.page(DEFAULT, Origin::GapFill, vec![text(CONTACT, "O4", "seen")])
        .await;
    h.page(DEFAULT, Origin::Initial, vec![text(OTHER, "O5", "old")])
        .await;
    assert_eq!(told_totals(&h.events()), []);
}

/// R6: every view of a session carries its totals, not only the counters'
/// own `SessionUpsert`: so a status change never shows zeros.
#[tokio::test]
async fn a_sessions_view_carries_its_totals() {
    let h = Harness::new().await;
    h.page(
        DEFAULT,
        Origin::GapFill,
        vec![
            text(CONTACT, "V1", "a"),
            text(CONTACT, "V2", "@11111111111"),
        ],
    )
    .await;
    let key = h.session(DEFAULT);
    let view = h
        .store
        .read(move |conn| {
            let row = sessions::get(conn, &key)?.expect("stored");
            SessionView::read(conn, &row)
        })
        .await
        .expect("reads");
    assert_eq!(view.unread, totals(1, 2, 1));
}

/// R6: when a person's two threads, by the phone id and by the `@lid`, both
/// had unread messages and #66 merges them, the session has one unread chat
/// less, and the UI hears its totals after the merge. A merge that leaves
/// the totals as they were tells none.
#[tokio::test]
async fn a_merge_of_two_unread_threads_tells_the_lower_totals() {
    const OTHER_LID: &str = "100000000000033@lid";
    let mut h = Harness::new().await;
    h.live(DEFAULT, text(CONTACT, "J1", "by the number")).await;
    h.live(DEFAULT, text(CONTACT_LID, "J2", "by the lid @11111111111"))
        .await;
    h.live(DEFAULT, text(OTHER_LID, "J3", "only by the lid"))
        .await;
    h.settle().await;
    assert_eq!(h.totals(DEFAULT).await, totals(3, 3, 1));
    let _ = h.events();

    let session = h.session(DEFAULT);
    let merged = h
        .normalizer
        .learn_alias(
            &session,
            chat_id(CONTACT_LID),
            chat_id(CONTACT),
            AliasSource::LidLookup,
        )
        .await
        .expect("learns");
    assert!(
        matches!(merged, Some(MergeOutcome::ChatMerged { .. })),
        "the threads were merged"
    );
    assert_eq!(h.counts(DEFAULT, CONTACT).await, (2, 1));
    let events = h.events();
    assert_eq!(
        told_totals(&events),
        [(DEFAULT.to_owned(), totals(2, 3, 1))]
    );
    let last = events.last().expect("events");
    assert!(
        matches!(last, UiEvent::SessionUpsert { .. }),
        "the totals come after the merge: {last:?}"
    );

    let merged = h
        .normalizer
        .learn_alias(
            &session,
            chat_id(OTHER_LID),
            chat_id(OTHER),
            AliasSource::LidLookup,
        )
        .await
        .expect("learns");
    assert!(
        matches!(merged, Some(MergeOutcome::ChatMerged { .. })),
        "the thread moved to the phone id"
    );
    assert_eq!(h.counts(DEFAULT, OTHER).await, (1, 0));
    assert_eq!(told_totals(&h.events()), [], "the same totals");
}

/// R5: the reset's `ChatsUpsert` holds the chat as stored, with only its
/// counts changed.
#[tokio::test]
async fn a_reset_tells_the_chat_as_it_is_stored() {
    let mut h = Harness::new().await;
    h.live(DEFAULT, text(CONTACT, "K1", "hi")).await;
    h.settle().await;
    let (session, id) = (h.session(DEFAULT), chat_id(CONTACT));
    let before: StoredChat = h
        .store
        .read(move |conn| chats::get(conn, &session, &id))
        .await
        .expect("reads")
        .expect("stored");
    let _ = h.events();
    assert!(
        reset(&h.changes, h.chat(DEFAULT, CONTACT))
            .await
            .expect("resets")
    );
    let expected = StoredChat {
        chat: Chat {
            unread: 0,
            unread_mentions: 0,
            ..before.chat
        },
        ..before
    };
    let told: Vec<StoredChat> = h
        .events()
        .into_iter()
        .filter_map(|event| match event {
            UiEvent::ChatsUpsert { chats } => Some(chats),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(told, [expected]);
}
