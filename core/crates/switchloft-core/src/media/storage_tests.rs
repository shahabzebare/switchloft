//! Settings › Storage in the running core (spec M3-13, AC1 to AC3), with the
//! media service's harness: `waha-mock`, a real `store.db` and a cache in a
//! temp folder. Nothing sleeps: the tests wait for events.

use std::path::{Path, PathBuf};

use serde_json::json;
use switchloft_store::repo::{chats as chats_repo, messages, settings};
use waha_mock::seed::ENGLISH_CHAT;
use waha_types::ChatId;

use super::tests::{Harness, ready_of, within};
use super::{CACHE_MAX_BYTES, DEFAULT_CACHE_MAX_BYTES, MediaVariant, Outcome};
use crate::events::{ChatRef, UiEvent};
use crate::inbox::MediaState;
use crate::storage::Cleared;

/// Each of the mock's documents has 49 bytes.
const DOC_BYTES: u64 = 49;

/// The English chat, as the inbox names it.
fn english(h: &Harness) -> ChatRef {
    ChatRef {
        session: h.session.clone(),
        chat_id: ChatId::parse(ENGLISH_CHAT).expect("an id"),
    }
}

/// Downloads `bare`, a document from the socket, and returns its path.
async fn document(h: &mut Harness, bare: &str) -> String {
    h.emit(bare, "application/pdf", "pdf");
    let path = ready_of(&h.ready(bare, MediaVariant::Original).await).0;
    assert_eq!(h.outcome(bare).await, Outcome::Ready);
    path
}

/// Waits for the first event from now on that `wanted` matches.
async fn heard(h: &mut Harness, what: &str, wanted: impl Fn(&UiEvent) -> bool) -> UiEvent {
    let events = &mut h.events;
    within(what, async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if wanted(&event) {
                return event;
            }
        }
    })
    .await
}

/// Waits until the UI hears that `chat`'s thread changed.
async fn thread_changed(h: &mut Harness, chat: &ChatRef) {
    heard(
        h,
        "the thread changed",
        |event| matches!(event, UiEvent::ThreadChanged { chat: changed } if changed == chat),
    )
    .await;
}

/// How many messages are stored.
async fn message_count(h: &Harness) -> usize {
    let session = h.session.clone();
    let chat = english(h).chat_id;
    h.app
        .store()
        .read(move |conn| {
            Ok(messages::page(
                conn,
                &session,
                &chat,
                None,
                switchloft_store::repo::Direction::Older,
                500,
            )?
            .items
            .len())
        })
        .await
        .expect("reads")
}

/// The English chat's avatar file.
async fn chat_avatar(h: &Harness) -> Option<String> {
    let (session, chat) = (h.session.clone(), english(h).chat_id);
    h.app
        .store()
        .read(move |conn| chats_repo::get(conn, &session, &chat))
        .await
        .expect("reads")
        .expect("the chat is stored")
        .chat
        .avatar_media
}

/// Makes `hash` the English chat's avatar, as the avatar cache (#80) will
/// store it.
async fn set_chat_avatar(h: &Harness, hash: &str) {
    let (session, chat, hash) = (h.session.clone(), english(h).chat_id, hash.to_owned());
    h.app
        .store()
        .write(move |conn| {
            let stored = chats_repo::get(conn, &session, &chat)?.expect("the chat is stored");
            let chat = chats_repo::Chat {
                avatar_media: Some(hash),
                ..stored.chat
            };
            chats_repo::upsert(conn, &chat).map(|_| ())
        })
        .await
        .expect("stores the avatar");
}

/// The folder a cached file is in.
fn folder(path: &str) -> PathBuf {
    Path::new(path).parent().expect("a folder").to_path_buf()
}

/// Keeps the OS from deleting a cached file while it lives, as a viewer on
/// Windows does: there, the file is open without delete sharing; elsewhere,
/// its folder may not change.
struct Busy {
    #[cfg(windows)]
    _open: std::fs::File,
    #[cfg(unix)]
    folder: PathBuf,
}

impl Busy {
    fn on(path: &str) -> Self {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let open = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(path)
                .expect("opens");
            Self { _open: open }
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let folder = folder(path);
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o555))
                .expect("makes the folder read-only");
            Self { folder }
        }
    }
}

#[cfg(unix)]
impl Drop for Busy {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.folder, std::fs::Permissions::from_mode(0o755));
    }
}

// ---- R1 ---------------------------------------------------------------------

/// R1: the usage counts the cache by its rows and the database by its file,
/// and the limit is the default until one is stored.
#[tokio::test]
async fn the_usage_counts_the_cache_the_database_and_the_limit() {
    let mut h = Harness::start().await;
    // Read first: `store.db` only grows, so the usage read after has at
    // least this (review L9).
    let db = std::fs::metadata(h.dir.0.join("data").join("store.db"))
        .expect("store.db is there")
        .len();
    let empty = h.app.storage_usage().await.expect("reads");
    assert_eq!(
        (empty.media_files, empty.media_bytes, empty.cap_bytes),
        (0, 0, DEFAULT_CACHE_MAX_BYTES)
    );
    assert!(db > 0);
    assert!(empty.db_bytes >= db, "{} < {db}", empty.db_bytes);

    document(&mut h, "3EB0USG001").await;
    document(&mut h, "3EB0USG002").await;
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(1_000_000))
        .await
        .expect("stores");
    let used = h.app.storage_usage().await.expect("reads");
    assert_eq!(
        (used.media_files, used.media_bytes, used.cap_bytes),
        (2, 2 * DOC_BYTES, 1_000_000)
    );
}

// ---- AC1 (R1, R4) -----------------------------------------------------------

/// AC1 (R1, R4): a limit lowered below what the cache holds evicts at once,
/// before the call returns, the least recently used files first, down to
/// the limit, and the usage says so. The chat whose messages lost their
/// files hears that its thread changed, and they read as not downloaded.
#[tokio::test]
async fn a_lower_limit_evicts_at_once_the_least_recently_used_first() {
    let mut h = Harness::start().await;
    let docs = ["3EB0CAP001", "3EB0CAP002", "3EB0CAP003", "3EB0CAP004"];
    let mut paths = Vec::new();
    for bare in docs {
        paths.push(document(&mut h, bare).await);
    }
    // The first is the most recently used now.
    within(
        "ensure_media",
        h.app.ensure_media(h.msg(docs[0]), MediaVariant::Original),
    )
    .await
    .expect("it is here");
    let full = h.app.storage_usage().await.expect("reads");
    assert_eq!((full.media_files, full.media_bytes), (4, 4 * DOC_BYTES));

    within(
        "the new limit",
        h.app.set_setting(CACHE_MAX_BYTES.to_owned(), json!(100)),
    )
    .await
    .expect("stores");

    let trimmed = h.app.storage_usage().await.expect("reads");
    assert_eq!(
        (trimmed.media_files, trimmed.media_bytes, trimmed.cap_bytes),
        (2, 2 * DOC_BYTES, 100)
    );
    for gone in [&paths[1], &paths[2]] {
        assert!(!Path::new(gone).exists(), "the least recently used went");
    }
    for kept in [&paths[0], &paths[3]] {
        assert!(Path::new(kept).exists(), "the most recently used stay");
    }
    assert_eq!(
        h.info(docs[1]).await.map(|info| info.state),
        Some(MediaState::NotDownloaded)
    );
    assert_eq!(
        h.info(docs[0]).await.map(|info| info.state),
        Some(MediaState::Ready)
    );
    let chat = english(&h);
    thread_changed(&mut h, &chat).await;
}

/// R4: a file that `ensure_media` uses while a lowered limit's eviction has
/// picked it stays: it is the most recently used now, and the next least
/// recently used goes instead.
#[tokio::test]
async fn a_file_used_while_a_lower_limit_evicts_stays() {
    let mut h = Harness::start().await;
    let docs = ["3EB0TRM001", "3EB0TRM002", "3EB0TRM003"];
    let mut paths = Vec::new();
    for bare in docs {
        paths.push(document(&mut h, bare).await);
    }
    let (held, release) = h.app.media().hold_next_eviction();
    let limit = {
        let app = &h.app;
        async move {
            app.set_setting(CACHE_MAX_BYTES.to_owned(), json!(100))
                .await
        }
    };
    let used = async {
        within("the eviction picks", held).await.expect("held");
        let used = within(
            "ensure_media",
            h.app.ensure_media(h.msg(docs[0]), MediaVariant::Original),
        )
        .await
        .expect("the file is here");
        drop(release);
        used
    };
    let (stored, used) = within("the new limit", async { tokio::join!(limit, used) }).await;
    stored.expect("stores");
    assert_eq!(used.path, paths[0]);
    assert!(Path::new(&paths[0]).exists(), "the used file stays");
    assert!(!Path::new(&paths[1]).exists(), "the next goes");
    assert!(Path::new(&paths[2]).exists(), "the newest stays");
}

/// R4, R7 (review M2): a lower limit skips a file the OS won't delete now,
/// which stays with its row, and evicts the next least recently used
/// instead, down to the limit.
#[tokio::test]
async fn a_lower_limit_skips_a_file_the_os_wont_delete() {
    let mut h = Harness::start().await;
    let docs = ["3EB0TBY001", "3EB0TBY002", "3EB0TBY003"];
    let mut paths = Vec::new();
    for bare in docs {
        paths.push(document(&mut h, bare).await);
    }
    for other in &paths[1..] {
        assert_ne!(folder(&paths[0]), folder(other), "a folder of its own");
    }

    let busy = Busy::on(&paths[0]);
    let stored = within(
        "the new limit",
        h.app.set_setting(CACHE_MAX_BYTES.to_owned(), json!(100)),
    )
    .await;
    drop(busy);
    stored.expect("stores");

    assert!(Path::new(&paths[0]).exists(), "the busy file stays");
    assert!(!Path::new(&paths[1]).exists(), "the next goes instead");
    assert!(Path::new(&paths[2]).exists(), "the newest stays");
    let trimmed = h.app.storage_usage().await.expect("reads");
    assert_eq!(
        (trimmed.media_files, trimmed.media_bytes),
        (2, 2 * DOC_BYTES)
    );
    assert_eq!(
        h.info(docs[0]).await.map(|info| info.state),
        Some(MediaState::Ready),
        "its row stays"
    );
}

// ---- AC2 (R6, R8) -----------------------------------------------------------

/// AC2 (R6, R8): clearing the cache deletes every file, thumbnails too, with
/// its row, and says how much it freed. Messages stay, with their hash, and
/// read as not downloaded; an avatar whose file went is forgotten; settings
/// stay. The UI hears that the chat's thread changed, and gets the chat
/// without its avatar. A message's file then downloads again from the
/// server.
#[tokio::test]
async fn clearing_the_cache_deletes_every_file_and_keeps_the_messages() {
    let mut h = Harness::start().await;
    h.emit("3EB0CLR001", "image/jpeg", "jpeg");
    ready_of(&h.ready("3EB0CLR001", MediaVariant::Original).await);
    assert_eq!(h.outcome("3EB0CLR001").await, Outcome::Ready);
    let doc = document(&mut h, "3EB0CLR002").await;
    within(
        "a thumb",
        h.app.ensure_media(h.msg("3EB0CLR001"), MediaVariant::Thumb),
    )
    .await
    .expect("made");
    assert_eq!(h.cache_files().len(), 3, "two files and a thumb");
    let image = h
        .stored("3EB0CLR001")
        .await
        .message
        .media_hash
        .expect("a hash");
    set_chat_avatar(&h, &image).await;
    h.app
        .set_setting("appearance.theme".to_owned(), json!("dark"))
        .await
        .expect("stores");
    let full = h.app.storage_usage().await.expect("reads");
    let before = message_count(&h).await;

    let cleared = within("the clear", h.app.clear_media_cache())
        .await
        .expect("clears");

    assert_eq!(
        cleared,
        Cleared {
            freed_bytes: full.media_bytes,
            skipped_files: 0
        }
    );
    assert_eq!(h.cache_files(), Vec::<PathBuf>::new());
    assert_eq!(h.rows().await, []);
    let empty = h.app.storage_usage().await.expect("reads");
    assert_eq!((empty.media_files, empty.media_bytes), (0, 0));
    assert_eq!(message_count(&h).await, before, "the messages stay");
    assert_eq!(
        h.stored("3EB0CLR001").await.message.media_hash.as_deref(),
        Some(image.as_str())
    );
    for bare in ["3EB0CLR001", "3EB0CLR002"] {
        assert_eq!(
            h.info(bare).await.map(|info| info.state),
            Some(MediaState::NotDownloaded),
            "{bare}"
        );
    }
    assert_eq!(chat_avatar(&h).await, None, "the avatar loads again");
    let theme = h
        .app
        .store()
        .read(|conn| settings::get(conn, "appearance.theme"))
        .await
        .expect("reads");
    assert_eq!(theme, Some(json!("dark")), "settings stay");

    let chat = english(&h);
    thread_changed(&mut h, &chat).await;
    let upsert = heard(&mut h, "the chat without its avatar", |event| {
        matches!(event, UiEvent::ChatsUpsert { .. })
    })
    .await;
    let UiEvent::ChatsUpsert { chats } = upsert else {
        unreachable!("matched")
    };
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].chat.chat_id, chat.chat_id);
    assert_eq!(chats[0].chat.avatar_media, None);

    let asked = h.asked_for("3EB0CLR002").len();
    let back = within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0CLR002"), MediaVariant::Original),
    )
    .await
    .expect("it downloads again");
    assert_eq!(back.path, doc);
    assert!(Path::new(&doc).exists());
    assert!(h.asked_for("3EB0CLR002").len() > asked, "from the server");
}

// ---- AC3 (R7) ---------------------------------------------------------------

/// AC3 (R7): a file the OS won't delete now, as one open in a viewer on
/// Windows, stays with its row and is counted as skipped; the others go.
/// Once it can go, the next clear deletes it.
#[tokio::test]
async fn a_file_the_os_wont_delete_is_skipped_and_counted() {
    let mut h = Harness::start().await;
    let kept = document(&mut h, "3EB0SKP001").await;
    let gone = document(&mut h, "3EB0SKP002").await;
    assert_ne!(folder(&kept), folder(&gone), "each in a folder of its own");

    let busy = Busy::on(&kept);
    let cleared = within("the clear", h.app.clear_media_cache()).await;
    drop(busy);
    assert_eq!(
        cleared.expect("clears"),
        Cleared {
            freed_bytes: DOC_BYTES,
            skipped_files: 1
        }
    );
    assert!(Path::new(&kept).exists(), "the busy file stays");
    assert!(!Path::new(&gone).exists(), "the other goes");
    let left = h.app.storage_usage().await.expect("reads");
    assert_eq!((left.media_files, left.media_bytes), (1, DOC_BYTES));
    assert_eq!(
        h.info("3EB0SKP001").await.map(|info| info.state),
        Some(MediaState::Ready)
    );

    let again = within("the clear", h.app.clear_media_cache())
        .await
        .expect("clears");
    assert_eq!(
        again,
        Cleared {
            freed_bytes: DOC_BYTES,
            skipped_files: 0
        }
    );
    assert!(!Path::new(&kept).exists());
}
