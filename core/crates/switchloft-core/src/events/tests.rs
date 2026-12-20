//! The order in which [`Changes`] tells the UI, on a real `store.db`.
//!
//! A write's caller is held up while the channel is full, as the UI's is
//! under load. The channel here holds one event, and the test reads it one
//! event at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use switchloft_store::repo::sessions::Session;
use tokio::sync::oneshot;
use tokio::time::timeout;
use waha_types::ServerId;

use super::*;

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
    let row = Session {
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
    };
    UiEvent::SessionUpsert {
        session: SessionView::of(&row, UnreadTotals::default()),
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
    let mut told = vec![within("the first event", events.recv()).await.expect("an event")];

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
    let panicked = changes.write(|_| -> Result<((), Vec<UiEvent>), StoreError> {
        panic!("the operation panics")
    });
    let event = status(&key, SessionStatus::Working);
    let after = changes.write({
        let event = event.clone();
        move |_| Ok(((), vec![event]))
    });
    let (failed, panicked, after) =
        within("the writes", async { tokio::join!(failed, panicked, after) }).await;

    assert!(matches!(failed, Err(StoreError::TaskFailed)), "{failed:?}");
    assert!(matches!(panicked, Err(StoreError::OpPanicked)), "{panicked:?}");
    after.expect("writes");
    assert_eq!(within("the event", events.recv()).await, Some(event));
}
