//! The order in which [`Changes`] tells the UI, on a real `store.db`.
//!
//! A write's caller is held up while the channel is full, as the UI's is
//! under load. The channel here holds one event, and the test reads it one
//! event at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use switchloft_store::repo::aliases;
use switchloft_store::repo::chats::Chat;
use switchloft_store::repo::servers;
use switchloft_store::repo::sessions::{self, Session};
use tokio::sync::oneshot;
use tokio::time::timeout;
use waha_types::{Engine, ServerId, Tier};

use super::*;
use crate::normalize::{AliasSource, MergeOutcome, Normalizer};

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
            "switchloft-core-events-{}-{}",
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

fn session_key() -> SessionKey {
    SessionKey {
        server: ServerId::new(),
        name: "default".to_owned(),
    }
}

/// The session as a write that read it while it was `status` tells it.
fn upsert(key: &SessionKey, status: SessionStatus) -> UiEvent {
    UiEvent::SessionUpsert {
        session: SessionView::of(&session_row(key, status), UnreadTotals::default()),
    }
}

/// The session's row, without an account.
fn session_row(key: &SessionKey, status: SessionStatus) -> Session {
    Session {
        key: key.clone(),
        status,
        status_data_json: None,
        status_at: None,
        me_id: None,
        me_lid: None,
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

fn status(key: &SessionKey, status: SessionStatus) -> UiEvent {
    UiEvent::SessionStatus {
        session: key.clone(),
        status,
        data: StatusData::None,
        status_at: None,
    }
}

/// The session's events in `events`, without the rest.
fn of_the_session(events: &[UiEvent]) -> Vec<UiEvent> {
    let session = events.iter().filter(|event| {
        matches!(
            event,
            UiEvent::SessionUpsert { .. } | UiEvent::SessionStatus { .. }
        )
    });
    session.cloned().collect()
}

/// Two writers, as ingest and a session's socket are: the first write read
/// the session while it was `WORKING` and tells it last, after its chats;
/// the second one, which ran after it, stored `STOPPED`. The first one's
/// caller is held up by the full channel while the second one's is ready
/// to tell. The UI still hears `STOPPED` last: what it shows is the newest.
#[tokio::test]
async fn the_events_of_two_writes_go_out_in_the_order_the_writes_ran() {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).await.expect("opens");
    let (sender, mut events) = mpsc::channel(1);
    let changes = Changes::new(store.clone(), sender);
    let key = session_key();

    let earlier = vec![
        UiEvent::MessagesUpsert {
            messages: Vec::new(),
        },
        UiEvent::ChatsUpsert { chats: Vec::new() },
        UiEvent::ChatsUpsert { chats: Vec::new() },
        upsert(&key, SessionStatus::Working),
    ];
    let first = tokio::spawn({
        let changes = changes.clone();
        let earlier = earlier.clone();
        async move { changes.write(move |_| Ok(((), earlier))).await }
    });
    let mut told = vec![
        within("the first event", events.recv())
            .await
            .expect("an event"),
    ];

    // The second write runs once the first one is committed and telling.
    let (ran, has_run) = oneshot::channel();
    let later = status(&key, SessionStatus::Stopped);
    let second = tokio::spawn({
        let changes = changes.clone();
        let later = later.clone();
        async move {
            let op = move |_: &WriteConn<'_>| {
                let _ = ran.send(());
                Ok(((), vec![later]))
            };
            changes.write(op).await
        }
    });
    within("the second write", has_run).await.expect("it ran");
    // Its batch is committed once a write queued after it is.
    let committed = store.write(|_| Ok(()));
    within("the second write's batch", committed)
        .await
        .expect("commits");
    // Its caller was woken before this test was: let it try to tell.
    tokio::task::yield_now().await;

    while told.len() < 5 {
        let event = within("the other events", events.recv()).await;
        told.push(event.expect("an event"));
    }
    within("the first write", first)
        .await
        .expect("joins")
        .expect("writes");
    within("the second write", second)
        .await
        .expect("joins")
        .expect("writes");
    assert_eq!(
        of_the_session(&told),
        [upsert(&key, SessionStatus::Working), later],
        "{told:?}"
    );
    let mut expected = earlier;
    expected.push(status(&key, SessionStatus::Stopped));
    assert_eq!(told, expected, "each write's events, in order");
}

/// A write that fails, or whose operation panics, still has its turn: the
/// writes that ran after it tell theirs.
#[tokio::test]
async fn a_write_that_failed_does_not_hold_up_the_ones_after_it() {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).await.expect("opens");
    let (sender, mut events) = mpsc::channel(4);
    let changes = Changes::new(store, sender);
    let key = session_key();

    // Joined, so they run in this order.
    let failed = changes.write(|_| Err::<((), Vec<UiEvent>), _>(StoreError::TaskFailed));
    let panicked = changes
        .write(|_| -> Result<((), Vec<UiEvent>), StoreError> { panic!("the operation panics") });
    let event = status(&key, SessionStatus::Working);
    let after = changes.write({
        let event = event.clone();
        move |_| Ok(((), vec![event]))
    });
    let (failed, panicked, after) = within("the writes", async {
        tokio::join!(failed, panicked, after)
    })
    .await;

    assert!(matches!(failed, Err(StoreError::TaskFailed)), "{failed:?}");
    assert!(
        matches!(panicked, Err(StoreError::OpPanicked)),
        "{panicked:?}"
    );
    after.expect("writes");
    assert_eq!(within("the event", events.recv()).await, Some(event));
}

/// A merge of a person's two threads (#66) tells in its place too: after the
/// events of a write that ran before it, though its caller is ready first.
#[tokio::test]
async fn a_merge_tells_after_the_events_of_a_write_that_ran_before_it() {
    let dir = TempDir::new();
    let store = Store::open(&dir.0).await.expect("opens");
    let key = session_key();
    let lid = ChatId::parse("100000000000022@lid").expect("a chat id");
    let pn = ChatId::parse("22222222222@c.us").expect("a chat id");
    let server = Server {
        id: key.server,
        name: "Test".to_owned(),
        base_url: "http://localhost:3000".to_owned(),
        engine: Engine::Gows,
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
    let session = session_row(&key, SessionStatus::Working);
    // The person's thread under their `@lid`, which the merge moves.
    let thread = Chat {
        session: key.clone(),
        chat_id: lid.clone(),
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
    };
    store
        .write(move |conn| {
            servers::insert(conn, &server)?;
            sessions::upsert(conn, &session)?;
            chats::upsert(conn, &thread)
        })
        .await
        .expect("stores the session and the thread");
    let (sender, mut events) = mpsc::channel(1);
    let changes = Changes::new(store.clone(), sender);
    let normalizer = Normalizer::with_changes(changes.clone());

    let earlier = vec![
        UiEvent::MessagesUpsert {
            messages: Vec::new(),
        },
        UiEvent::ChatsUpsert { chats: Vec::new() },
        UiEvent::ChatsUpsert { chats: Vec::new() },
        upsert(&key, SessionStatus::Working),
    ];
    let first = tokio::spawn({
        let changes = changes.clone();
        let earlier = earlier.clone();
        async move { changes.write(move |_| Ok(((), earlier))).await }
    });
    let mut told = vec![
        within("the first event", events.recv())
            .await
            .expect("an event"),
    ];

    // The merge runs once the first write is committed and telling.
    let merge = tokio::spawn({
        let (key, lid, pn) = (key.clone(), lid.clone(), pn.clone());
        async move {
            normalizer
                .learn_alias(&key, lid, pn, AliasSource::Payload)
                .await
        }
    });
    let learned = async {
        loop {
            let (key, lid) = (key.clone(), lid.clone());
            let canonical = store
                .read(move |conn| aliases::canonical(conn, &key, &lid))
                .await
                .expect("reads");
            if canonical == pn {
                return;
            }
            tokio::task::yield_now().await;
        }
    };
    within("the merge", learned).await;
    // Its caller is woken before the caller of a write queued after it.
    let committed = store.write(|_| Ok(()));
    within("a later batch", committed).await.expect("commits");
    tokio::task::yield_now().await;

    while told.len() < 6 {
        let event = within("the other events", events.recv()).await;
        told.push(event.expect("an event"));
    }
    within("the first write", first)
        .await
        .expect("joins")
        .expect("writes");
    let merged = within("the merge", merge).await.expect("joins");
    assert!(
        matches!(
            merged.expect("merges"),
            Some(MergeOutcome::ChatMerged { .. })
        ),
        "the thread moved"
    );
    assert_eq!(told[..4], earlier, "the first write's events come first");
    assert!(
        matches!(&told[4], UiEvent::ChatRemoved { chat, .. } if chat.chat_id == lid),
        "then the merge's: {told:?}"
    );
}
