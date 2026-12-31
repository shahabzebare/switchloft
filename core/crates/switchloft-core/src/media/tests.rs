//! The media service in the running core, against `waha-mock`, a real
//! `store.db` and a cache in a temp folder, with keys in memory (spec M3-12,
//! AC1 to AC6). Nothing sleeps: the tests wait for events, for how each
//! download that nobody asked for ended, and for the mock's clock.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};
use switchloft_store::repo::media as media_repo;
use switchloft_store::repo::messages;
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;
use waha_mock::seed::{ENGLISH_CHAT, ME, SESSION};
use waha_mock::{DEFAULT_API_KEY, Fault, MockConfig, MockHandle, MockServer};
use waha_types::{ChatId, MessageId, ServerId};

use super::*;
use crate::app::{App, Keys};
use crate::events::{ChatRef, StoredMessage};
use crate::inbox::{Direction, MediaInfo, MediaState};
use crate::servers::{AddServer, ServerState};
use crate::sync::SyncPhase;
use crate::test_log::{capture_log, captured_log};

/// Upper bound for one wait, so a bug fails the test instead of hanging it.
const WAIT: Duration = Duration::from_secs(10);

pub(super) async fn within<T>(what: &str, future: impl Future<Output = T>) -> T {
    timeout(WAIT, future)
        .await
        .unwrap_or_else(|_| panic!("timed out: {what}"))
}

static FOLDERS: AtomicUsize = AtomicUsize::new(0);

/// A fresh folder under the system temp folder, removed on drop.
pub(super) struct TempDir(pub(super) PathBuf);

impl TempDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "switchloft-core-media-{}-{}",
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

/// The mock's 64 × 64 JPEG starts so.
const JPEG: [u8; 2] = [0xFF, 0xD8];

/// The core with the mock's server added, its socket open and its first
/// sync done, so what comes from now on comes from the socket.
pub(super) struct Harness {
    pub(super) app: App,
    pub(super) events: mpsc::UnboundedReceiver<UiEvent>,
    outcomes: broadcast::Receiver<(MessageRef, Outcome)>,
    /// The outcomes read while waiting for another one.
    seen: Vec<(MessageRef, Outcome)>,
    pub(super) mock: MockHandle,
    server: ServerId,
    pub(super) session: SessionKey,
    pub(super) dir: TempDir,
}

impl Harness {
    pub(super) async fn start() -> Self {
        Self::start_with(MockConfig::default()).await
    }

    async fn start_with(config: MockConfig) -> Self {
        Self::start_ending(config, SyncPhase::Live).await
    }

    /// [`Harness::start_with`], for a session whose first sync ends in
    /// `end`, as `Unavailable` for one that can't read messages.
    async fn start_ending(config: MockConfig, end: SyncPhase) -> Self {
        let dir = TempDir::new();
        let (app, mut core_events) = within(
            "the core starts",
            App::start_with(&dir.0.join("data"), &dir.0.join("cache"), Keys::in_memory()),
        )
        .await
        .expect("opens the store");
        let outcomes = app.media().outcomes();
        let mock = MockServer::start(config).await.expect("the mock starts");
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
        // Wait for the socket and the first sync, then hand every event to
        // a channel without a limit: a full one would hold the socket up.
        let (mut connected, mut live) = (false, false);
        within("the socket and the first sync", async {
            while !(connected && live) {
                let event = core_events.recv().await.expect("the core runs");
                connected |= matches!(&event, UiEvent::ServerChanged { server }
                    if server.state == Some(ServerState::Connected));
                live |= matches!(&event, UiEvent::SyncProgress {
                    session: synced, chat: None, phase, ..
                } if *synced == session && *phase == end);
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
            events,
            outcomes,
            seen: Vec::new(),
            mock,
            server: added.id,
            session,
            dir,
        }
    }

    /// The full id of `bare` in the English chat.
    fn id(&self, bare: &str) -> MessageId {
        MessageId::parse(&format!("false_{ENGLISH_CHAT}_{bare}")).expect("an id")
    }

    pub(super) fn msg(&self, bare: &str) -> MessageRef {
        MessageRef {
            session: self.session.clone(),
            id: self.id(bare),
        }
    }

    /// A `message.any` with media in the English chat.
    fn payload(&self, bare: &str, media: Value) -> Value {
        json!({
            "id": format!("false_{ENGLISH_CHAT}_{bare}"),
            "timestamp": self.mock.now_ms() / 1000,
            "from": ENGLISH_CHAT, "fromMe": false, "to": ME,
            "body": null, "hasMedia": true, "media": media, "_data": {},
        })
    }

    /// The URL the mock gives a file called `name` in the session.
    fn file_url(&self, name: &str) -> String {
        format!("{}/api/files/{SESSION}/{name}", self.mock.base_url())
    }

    /// Sends `message.any` for `bare`, with a link to the mock's file
    /// `{bare}.{extension}` of type `mime`, which the event creates.
    pub(super) fn emit(&self, bare: &str, mime: &str, extension: &str) {
        let url = self.file_url(&format!("{bare}.{extension}"));
        let media = json!({ "url": url, "mimetype": mime, "filename": null, "error": null });
        self.emit_payload(self.payload(bare, media));
    }

    fn emit_payload(&self, payload: Value) {
        self.mock
            .emit(SESSION, "message.any", payload)
            .expect("emits");
    }

    /// How the download of `bare` that nobody asked for ended. Downloads
    /// end in any order: the others' outcomes are kept for later.
    pub(super) async fn outcome(&mut self, bare: &str) -> Outcome {
        let wanted = self.msg(bare);
        if let Some(at) = self.seen.iter().position(|(msg, _)| *msg == wanted) {
            return self.seen.remove(at).1;
        }
        let (outcomes, seen) = (&mut self.outcomes, &mut self.seen);
        within(&format!("the outcome of {bare}"), async {
            loop {
                match outcomes.recv().await {
                    Ok((msg, outcome)) if msg == wanted => return outcome,
                    Ok(other) => seen.push(other),
                    Err(error) => panic!("the outcomes: {error}"),
                }
            }
        })
        .await
    }

    /// Every event up to the `MediaReady` of `bare`'s `variant`, which is
    /// last.
    pub(super) async fn ready(&mut self, bare: &str, variant: MediaVariant) -> Vec<UiEvent> {
        let wanted = self.msg(bare);
        let events = &mut self.events;
        let mut seen = Vec::new();
        within(&format!("{bare} is ready"), async {
            loop {
                let event = events.recv().await.expect("the core runs");
                let done = matches!(&event, UiEvent::MediaReady { msg, variant: v, .. }
                    if *msg == wanted && *v == variant);
                seen.push(event);
                if done {
                    return;
                }
            }
        })
        .await;
        seen
    }

    /// The stored message `bare`.
    pub(super) async fn stored(&self, bare: &str) -> StoredMessage {
        let (session, id) = (self.session.clone(), self.id(bare));
        self.app
            .store()
            .read(move |conn| messages::get(conn, &session, &id))
            .await
            .expect("reads")
            .expect("the message is stored")
    }

    async fn row(&self, hash: &str) -> Option<media_repo::MediaRow> {
        let hash = hash.to_owned();
        self.app
            .store()
            .read(move |conn| media_repo::get(conn, &hash))
            .await
            .expect("reads")
    }

    pub(super) async fn rows(&self) -> Vec<media_repo::MediaRow> {
        self.app
            .store()
            .read(|conn| media_repo::oldest(conn, 100))
            .await
            .expect("reads")
    }

    /// The media of `bare` as the thread shows it.
    pub(super) async fn info(&self, bare: &str) -> Option<MediaInfo> {
        let chat = ChatRef {
            session: self.session.clone(),
            chat_id: ChatId::parse(ENGLISH_CHAT).expect("an id"),
        };
        let page = within(
            "a page",
            self.app.messages(chat, None, Direction::Older, 500),
        )
        .await
        .expect("a page");
        let id = self.id(bare);
        page.items
            .into_iter()
            .find(|view| view.id == id)
            .expect("the message is on the newest page")
            .media
    }

    /// The requests the mock got whose path names `bare`: method, path,
    /// query and status.
    pub(super) fn asked_for(&self, bare: &str) -> Vec<Asked> {
        self.mock
            .requests()
            .into_iter()
            .filter(|request| request.path.contains(bare))
            .map(|request| (request.method, request.path, request.query, request.status))
            .collect()
    }

    pub(super) fn cache_files(&self) -> Vec<PathBuf> {
        fn walk(dir: &std::path::Path, found: &mut Vec<PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for entry in entries {
                let path = entry.expect("an entry").path();
                if path.is_dir() {
                    walk(&path, found);
                } else {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.dir.0.join("cache").join("media"), &mut found);
        found.sort();
        found
    }
}

/// A request: method, path, query and status.
pub(super) type Asked = (String, String, Vec<(String, String)>, Option<u16>);

/// The `MediaReady` in `events`: path, width and height.
pub(super) fn ready_of(events: &[UiEvent]) -> (String, Option<u32>, Option<u32>) {
    events
        .iter()
        .rev()
        .find_map(|event| match event {
            UiEvent::MediaReady {
                path,
                width,
                height,
                ..
            } => Some((path.clone(), *width, *height)),
            _ => None,
        })
        .expect("a MediaReady")
}

// ---- AC1 (R3, R6) ------------------------------------------------------------

/// AC1 (R1, R3, R10): an image from the socket downloads at once. The file
/// is in the cache under its hash, its row has its size in pixels, the
/// message links it, the UI hears `MediaReady` and the message's patch, and
/// the thread shows it ready.
#[tokio::test]
async fn an_image_from_the_socket_downloads_at_once() {
    let mut h = Harness::start().await;
    h.emit("3EB0IMG001", "image/jpeg", "jpeg");
    let events = h.ready("3EB0IMG001", MediaVariant::Original).await;
    let (path, width, height) = ready_of(&events);
    assert_eq!((width, height), (Some(64), Some(64)));
    let bytes = std::fs::read(&path).expect("the file is there");
    assert!(bytes.starts_with(&JPEG));
    let id = h.id("3EB0IMG001");
    assert!(
        events.iter().any(|event| matches!(event,
            UiEvent::MessagePatch { message, .. }
                if message.message.id == id && message.message.media_hash.is_some())),
        "a patch with the hash"
    );
    assert_eq!(h.outcome("3EB0IMG001").await, Outcome::Ready);

    let stored = h.stored("3EB0IMG001").await;
    let hash = stored
        .message
        .media_hash
        .expect("the message links its file");
    assert!(path.ends_with(&hash), "{path}");
    let row = h.row(&hash).await.expect("the file has a row");
    assert_eq!(row.mime.as_deref(), Some("image/jpeg"));
    assert_eq!(row.bytes, Some(i64::try_from(bytes.len()).expect("fits")));
    assert_eq!(row.path.as_deref(), Some(path.as_str()));
    assert_eq!((row.width, row.height), (Some(64), Some(64)));
    assert!(row.source_url.is_some() && row.last_access_at.is_some());

    let info = h.info("3EB0IMG001").await.expect("media");
    assert_eq!(info.state, MediaState::Ready);
    assert_eq!(info.path.as_deref(), Some(path.as_str()));
    assert_eq!(info.size, row.bytes);
    assert_eq!((info.width, info.height), (Some(64), Some(64)));
}

/// AC1 (R6): a video waits; once its link expired on the mock's clock,
/// `ensure_media` still loads it, through `GET …/messages/{id}` with
/// `downloadMedia=true`, and the UI hears `MediaReady`.
#[tokio::test]
async fn an_expired_link_loads_through_the_fallback() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID001", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID001").await, Outcome::Skipped);
    h.mock.advance_clock(Duration::from_secs(181));

    let file = within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0VID001"), MediaVariant::Original),
    )
    .await
    .expect("the media loads");
    let bytes = std::fs::read(&file.path).expect("the file is there");
    assert!(bytes.starts_with(b"waha-mock placeholder"));
    assert_eq!(file.bytes, i64::try_from(bytes.len()).expect("fits"));
    assert_eq!(file.mime.as_deref(), Some("video/mp4"));
    let events = h.ready("3EB0VID001", MediaVariant::Original).await;
    assert_eq!(ready_of(&events).0, file.path);

    let asked = h.asked_for("3EB0VID001");
    let file_path = format!("/api/files/{SESSION}/3EB0VID001.mp4");
    let fallback = asked
        .iter()
        .position(|(method, path, query, _)| {
            method == "GET"
                && path.contains("/messages/")
                && query.contains(&("downloadMedia".to_owned(), "true".to_owned()))
        })
        .expect("the fallback asked for the message with its media");
    let expired = asked
        .iter()
        .position(|(_, path, _, status)| *path == file_path && *status == Some(404))
        .expect("the expired link was tried first");
    let fetched = asked
        .iter()
        .rposition(|(_, path, _, status)| *path == file_path && *status == Some(200))
        .expect("the new link was fetched");
    assert!(expired < fallback && fallback < fetched, "{asked:?}");
}

// ---- AC2 (R5, R11) -------------------------------------------------------------

/// AC2 (R5, R11): a link on another origin downloads without the key,
/// directly and through the server's redirect. No event and no log line
/// has the link, its signature or the key.
#[tokio::test]
async fn a_link_on_another_origin_downloads_without_the_key() {
    capture_log();
    let mut h = Harness::start().await;
    let foreign = h.mock.start_foreign_origin().await.expect("it starts");
    let direct = format!(
        "{}/bucket/{SESSION}/3EB0S3A001.jpg?X-Amz-Signature=s3cr3t",
        foreign.base_url()
    );
    let redirected = format!(
        "{}/_mock/redirect/bucket/{SESSION}/3EB0S3B001.jpg?X-Amz-Signature=s3cr3t",
        h.mock.base_url()
    );
    let mut events = Vec::new();
    for (bare, url) in [("3EB0S3A001", direct), ("3EB0S3B001", redirected)] {
        let media = json!({ "url": url, "mimetype": "image/jpeg", "error": null });
        h.emit_payload(h.payload(bare, media));
        events.extend(h.ready(bare, MediaVariant::Original).await);
        assert_eq!(h.outcome(bare).await, Outcome::Ready);
    }
    assert_eq!(foreign.request_count(), 2);
    assert!(!foreign.saw_api_key(), "the key never left the server");
    let redirect = h
        .mock
        .requests()
        .into_iter()
        .find(|request| request.path.starts_with("/_mock/redirect/"))
        .expect("the redirect was asked");
    assert!(redirect.key_present, "the server's own hop has the key");

    let shown: Vec<String> = events
        .iter()
        .filter(|event| matches!(event, UiEvent::MediaReady { .. }))
        .map(|event| format!("{event:?}"))
        .collect();
    assert_eq!(shown.len(), 2);
    for text in shown
        .iter()
        .map(String::as_str)
        .chain([captured_log().as_str()])
    {
        for secret in [
            "s3cr3t",
            "X-Amz",
            "/bucket/",
            DEFAULT_API_KEY,
            foreign.base_url(),
        ] {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }
}

// ---- AC3 (R1, R2) --------------------------------------------------------------

/// AC3 (R1): identical bytes are stored once: one file, one row, and both
/// messages link it.
#[tokio::test]
async fn identical_bytes_are_stored_once() {
    let mut h = Harness::start().await;
    h.emit("3EB0SAME01", "image/jpeg", "jpeg");
    let first = ready_of(&h.ready("3EB0SAME01", MediaVariant::Original).await).0;
    assert_eq!(h.outcome("3EB0SAME01").await, Outcome::Ready);
    h.emit("3EB0SAME02", "image/jpeg", "jpeg");
    let second = ready_of(&h.ready("3EB0SAME02", MediaVariant::Original).await).0;
    assert_eq!(h.outcome("3EB0SAME02").await, Outcome::Ready);
    assert_eq!(first, second);
    let one = h.stored("3EB0SAME01").await.message.media_hash;
    let two = h.stored("3EB0SAME02").await.message.media_hash;
    assert!(one.is_some());
    assert_eq!(one, two);
    assert_eq!(h.rows().await.len(), 1);
    assert_eq!(h.cache_files(), [PathBuf::from(first)]);
}

/// AC3 (R2): under a small cap the least recently used file goes, with its
/// row; its message keeps the hash, reads as not downloaded, and
/// `ensure_media` brings it back.
#[tokio::test]
async fn the_least_recently_used_file_goes_under_a_small_cap() {
    let mut h = Harness::start().await;
    // Each document is 49 bytes: two fit, three don't.
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(100))
        .await
        .expect("stores");
    let docs = ["3EB0LRU001", "3EB0LRU002", "3EB0LRU003"];
    let mut paths = Vec::new();
    for bare in docs {
        h.emit(bare, "application/pdf", "pdf");
        let path = ready_of(&h.ready(bare, MediaVariant::Original).await).0;
        assert_eq!(std::fs::metadata(&path).expect("there").len(), 49);
        paths.push(path);
        assert_eq!(h.outcome(bare).await, Outcome::Ready);
    }
    // The third download evicted the first.
    let left: Vec<String> = h.rows().await.into_iter().map(|row| row.hash).collect();
    let mut hashes = Vec::new();
    for bare in docs {
        hashes.push(h.stored(bare).await.message.media_hash.expect("a hash"));
    }
    let [one, two, three] = <[String; 3]>::try_from(hashes).expect("three");
    assert_eq!(left, [two.clone(), three.clone()]);
    assert!(
        !std::path::Path::new(&paths[0]).exists(),
        "its file is gone"
    );
    assert_eq!(
        h.info(docs[0]).await.map(|info| info.state),
        Some(MediaState::NotDownloaded)
    );

    let back = within(
        "ensure_media",
        h.app.ensure_media(h.msg(docs[0]), MediaVariant::Original),
    )
    .await
    .expect("it comes back");
    assert_eq!(back.path, paths[0]);
    // Now the second is the least recently used.
    let left: Vec<String> = h.rows().await.into_iter().map(|row| row.hash).collect();
    assert_eq!(left, [three, one]);
    assert_eq!(h.cache_files().len(), 2);
}

// ---- AC4 (R4) ------------------------------------------------------------------

/// AC4 (R4): 20 downloads of one server run 4 at a time. The mock lets the
/// files through in groups of 4, so fewer at once would never finish, and
/// the peaks say there were never more.
#[tokio::test]
async fn twenty_downloads_of_one_server_run_four_at_a_time() {
    let mut h = Harness::start().await;
    h.mock
        .fault("/api/files/{*path}", Fault::barrier(4).times(20))
        .expect("the fault applies");
    let bares: Vec<String> = (1..=20).map(|n| format!("3EB0PAR{n:03}")).collect();
    for bare in &bares {
        h.emit(bare, "image/jpeg", "jpeg");
    }
    for bare in &bares {
        assert_eq!(h.outcome(bare).await, Outcome::Ready, "{bare}");
    }
    assert_eq!(h.app.media().peak_in_flight(h.server), DOWNLOADS_PER_SERVER);
    assert_eq!(h.mock.max_in_flight("/api/files/"), 4);
}

// ---- AC5 (R3, R8, R9) ----------------------------------------------------------

/// AC5 (R3, R8): a 6 MB document and a video don't download at once, and
/// `ensure_media` downloads them, the document without the 5 MiB limit.
#[tokio::test]
async fn a_large_document_and_a_video_wait_until_they_are_asked_for() {
    let mut h = Harness::start().await;
    let size = 6 * 1024 * 1024;
    h.mock
        .set_file_size(&format!("{SESSION}/3EB0BIG001.pdf"), size);
    h.emit("3EB0BIG001", "application/pdf", "pdf");
    h.emit("3EB0VID002", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0BIG001").await, Outcome::TooLarge);
    assert_eq!(h.outcome("3EB0VID002").await, Outcome::Skipped);
    for bare in ["3EB0BIG001", "3EB0VID002"] {
        assert_eq!(h.stored(bare).await.message.media_hash, None, "{bare}");
        let info = h.info(bare).await.expect("media");
        assert_eq!(info.state, MediaState::NotDownloaded, "{bare}");
    }
    assert!(
        !h.asked_for("3EB0VID002")
            .iter()
            .any(|(_, path, _, _)| path.starts_with("/api/files/")),
        "the video's file wasn't fetched"
    );
    assert!(h.rows().await.is_empty());
    assert!(h.cache_files().is_empty(), "no temp file is left");

    let doc = within(
        "the document",
        h.app
            .ensure_media(h.msg("3EB0BIG001"), MediaVariant::Original),
    )
    .await
    .expect("downloads");
    assert_eq!(doc.bytes, i64::try_from(size).expect("fits"));
    assert_eq!(
        std::fs::metadata(&doc.path).expect("there").len(),
        size as u64
    );
    let video = within(
        "the video",
        h.app
            .ensure_media(h.msg("3EB0VID002"), MediaVariant::Original),
    )
    .await
    .expect("downloads");
    assert!(std::path::Path::new(&video.path).exists());
    for bare in ["3EB0BIG001", "3EB0VID002"] {
        let info = h.info(bare).await.expect("media");
        assert_eq!(info.state, MediaState::Ready, "{bare}");
    }
}

/// AC5 (R9, R10): an image has a thumb and a preview, made on demand, with
/// the original's stored size; each comes with its `MediaReady`. A
/// document has neither.
#[tokio::test]
async fn an_image_has_a_thumb_a_preview_and_its_stored_size() {
    let mut h = Harness::start().await;
    h.emit("3EB0THM001", "image/jpeg", "jpeg");
    let original = ready_of(&h.ready("3EB0THM001", MediaVariant::Original).await).0;
    for (variant, suffix) in [
        (MediaVariant::Thumb, "-thumb"),
        (MediaVariant::Preview, "-preview"),
    ] {
        let file = within(
            "a variant",
            h.app.ensure_media(h.msg("3EB0THM001"), variant),
        )
        .await
        .expect("made");
        assert_eq!(file.path, format!("{original}{suffix}"));
        assert_eq!((file.width, file.height), (Some(64), Some(64)));
        assert_eq!(file.mime.as_deref(), Some("image/jpeg"));
        let bytes = std::fs::read(&file.path).expect("the file is there");
        assert!(bytes.starts_with(&JPEG));
        assert_eq!(file.bytes, i64::try_from(bytes.len()).expect("fits"));
        let events = h.ready("3EB0THM001", variant).await;
        assert_eq!(ready_of(&events), (file.path.clone(), Some(64), Some(64)));
    }
    let hash = h
        .stored("3EB0THM001")
        .await
        .message
        .media_hash
        .expect("a hash");
    let row = h.row(&hash).await.expect("a row");
    assert_eq!((row.width, row.height), (Some(64), Some(64)));
    let info = h.info("3EB0THM001").await.expect("media");
    assert_eq!(info.thumb_path, Some(format!("{original}-thumb")));

    h.emit("3EB0DOC001", "application/pdf", "pdf");
    assert_eq!(h.outcome("3EB0DOC001").await, Outcome::Ready);
    let error = h
        .app
        .ensure_media(h.msg("3EB0DOC001"), MediaVariant::Thumb)
        .await
        .expect_err("a document has no thumb");
    assert!(matches!(error, MediaError::NoVariant), "{error:?}");
}

// ---- AC6 (R7, R10) -------------------------------------------------------------

/// AC6 (R7, R10): a payload with `media.error` is `Failed`, and nothing is
/// fetched. Once the server has the file, `ensure_media` tries again
/// through the fallback, the file comes, and the UI hears `MediaReady`.
#[tokio::test]
async fn media_error_is_failed_and_a_retry_succeeds() {
    let mut h = Harness::start().await;
    let failed = json!({ "url": null, "mimetype": "image/jpeg",
                         "error": { "message": "the phone didn't send it" } });
    h.emit_payload(h.payload("3EB0ERR001", failed));
    assert_eq!(h.outcome("3EB0ERR001").await, Outcome::Failed);
    let info = h.info("3EB0ERR001").await.expect("media");
    assert_eq!(info.state, MediaState::Failed);
    assert!(h.asked_for("3EB0ERR001").is_empty(), "nothing was fetched");

    // The server has the file now.
    let url = h.file_url("3EB0ERR001.jpeg");
    let fixed = json!({ "url": url, "mimetype": "image/jpeg", "error": null });
    h.mock
        .store_messages(SESSION, vec![h.payload("3EB0ERR001", fixed)])
        .expect("stores");
    let file = within(
        "the retry",
        h.app
            .ensure_media(h.msg("3EB0ERR001"), MediaVariant::Original),
    )
    .await
    .expect("the retry succeeds");
    assert!(std::fs::read(&file.path).expect("there").starts_with(&JPEG));
    let events = h.ready("3EB0ERR001", MediaVariant::Original).await;
    assert_eq!(ready_of(&events).0, file.path);
    assert!(
        h.asked_for("3EB0ERR001").iter().any(|(_, path, query, _)| {
            path.contains("/messages/")
                && query.contains(&("downloadMedia".to_owned(), "true".to_owned()))
        }),
        "through the fallback"
    );
    assert_eq!(
        h.info("3EB0ERR001").await.map(|i| i.state),
        Some(MediaState::Ready)
    );
}

/// R7: a download that fails, here a fallback that the server rejects
/// (400, which isn't retried), makes the media `Failed` with a patch, until
/// a retry succeeds.
#[tokio::test]
async fn a_download_that_fails_is_failed_until_a_retry_succeeds() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID003", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID003").await, Outcome::Skipped);
    h.mock.advance_clock(Duration::from_secs(181));
    h.mock
        .fault(
            "/api/{session}/chats/{chat}/messages/{id}",
            Fault::status(400),
        )
        .expect("the fault applies");
    let error = within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0VID003"), MediaVariant::Original),
    )
    .await
    .expect_err("the fallback fails");
    assert!(matches!(error, MediaError::Api(_)), "{error:?}");
    let id = h.id("3EB0VID003");
    let events = &mut h.events;
    within("a patch", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if matches!(&event, UiEvent::MessagePatch { message, .. } if message.message.id == id) {
                return;
            }
        }
    })
    .await;
    assert_eq!(
        h.info("3EB0VID003").await.map(|i| i.state),
        Some(MediaState::Failed)
    );

    within(
        "the retry",
        h.app
            .ensure_media(h.msg("3EB0VID003"), MediaVariant::Original),
    )
    .await
    .expect("the retry succeeds");
    assert_eq!(
        h.info("3EB0VID003").await.map(|i| i.state),
        Some(MediaState::Ready)
    );
}

// ---- Unavailable, and what isn't there ---------------------------------------

/// A CORE server before 2026.6.1 can't download media: it is `Unavailable`,
/// nothing is fetched, and `ensure_media` says why.
#[tokio::test]
async fn on_a_core_server_before_2026_6_1_media_is_unavailable() {
    let mut h = Harness::start_with(MockConfig {
        version: "2026.5.0".to_owned(),
        ..MockConfig::default()
    })
    .await;
    h.emit("3EB0OLD001", "image/jpeg", "jpeg");
    assert_eq!(h.outcome("3EB0OLD001").await, Outcome::Unavailable);
    let info = h.info("3EB0OLD001").await.expect("media");
    assert_eq!(info.state, MediaState::Unavailable);
    let error = h
        .app
        .ensure_media(h.msg("3EB0OLD001"), MediaVariant::Original)
        .await
        .expect_err("unavailable");
    assert!(
        matches!(error, MediaError::Unavailable(Reason::TierLimit)),
        "{error:?}"
    );
    assert!(
        !h.asked_for("3EB0OLD001")
            .iter()
            .any(|(_, path, _, _)| path.starts_with("/api/files/")),
        "nothing was fetched"
    );
}

/// A message that isn't stored, or has no media, has no file.
#[tokio::test]
async fn a_message_that_isnt_stored_or_has_no_media_has_no_file() {
    let h = Harness::start().await;
    let error = h
        .app
        .ensure_media(h.msg("3EB0NONE01"), MediaVariant::Original)
        .await
        .expect_err("not stored");
    assert!(matches!(error, MediaError::NotCached), "{error:?}");
}

// ---- What the review found (Rust review of #75) -----------------------------------

/// A text message from the socket.
fn text(h: &Harness, bare: &str) -> Value {
    json!({
        "id": format!("false_{ENGLISH_CHAT}_{bare}"),
        "timestamp": h.mock.now_ms() / 1000,
        "from": ENGLISH_CHAT, "fromMe": false, "to": ME,
        "body": "no media here", "hasMedia": false, "_data": {},
    })
}

/// Every file under the cache whose name ends in `.part`, wherever it is.
fn parts(h: &Harness) -> Vec<PathBuf> {
    h.cache_files()
        .into_iter()
        .filter(|path| path.to_string_lossy().ends_with(".part"))
        .collect()
}

/// Review M1: two messages with the same bytes share one file, so their
/// thumbnail and preview are one file each, made once even when both ask at
/// once. Both calls get the same whole file, and no half-written file is
/// left next to the originals.
#[tokio::test]
async fn messages_with_the_same_bytes_share_one_thumb_made_once() {
    let mut h = Harness::start().await;
    for bare in ["3EB0TWIN01", "3EB0TWIN02"] {
        h.emit(bare, "image/jpeg", "jpeg");
        assert_eq!(h.outcome(bare).await, Outcome::Ready);
    }
    let (one, two, three, four) = tokio::join!(
        h.app.ensure_media(h.msg("3EB0TWIN01"), MediaVariant::Thumb),
        h.app.ensure_media(h.msg("3EB0TWIN02"), MediaVariant::Thumb),
        h.app
            .ensure_media(h.msg("3EB0TWIN01"), MediaVariant::Preview),
        h.app
            .ensure_media(h.msg("3EB0TWIN02"), MediaVariant::Preview),
    );
    let (one, two) = (one.expect("a thumb"), two.expect("a thumb"));
    let (three, four) = (three.expect("a preview"), four.expect("a preview"));
    assert_eq!(one, two);
    assert_eq!(three, four);
    for file in [&one, &three] {
        let len = std::fs::metadata(&file.path).expect("there").len();
        assert_eq!(file.bytes, i64::try_from(len).expect("fits"));
    }
    assert_eq!(parts(&h), Vec::<PathBuf>::new());
    assert_eq!(
        h.cache_files().len(),
        3,
        "the original, its thumb and preview"
    );
    assert_eq!(h.app.media().variants_made(), 2, "each was made once");
}

/// Review M2: a file that `ensure_media` uses while an eviction has picked
/// it isn't evicted after all: it is the newest used now. The next least
/// recently used goes instead.
#[tokio::test]
async fn a_file_used_while_an_eviction_waits_stays() {
    let mut h = Harness::start().await;
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(100))
        .await
        .expect("stores");
    let docs = ["3EB0USE001", "3EB0USE002", "3EB0USE003"];
    let mut paths = Vec::new();
    for bare in &docs[..2] {
        h.emit(bare, "application/pdf", "pdf");
        paths.push(ready_of(&h.ready(bare, MediaVariant::Original).await).0);
        assert_eq!(h.outcome(bare).await, Outcome::Ready);
    }
    let (held, release) = h.app.media().hold_next_eviction();
    h.emit(docs[2], "application/pdf", "pdf");
    within("the eviction picks", held).await.expect("held");
    let used = within(
        "ensure_media",
        h.app.ensure_media(h.msg(docs[0]), MediaVariant::Original),
    )
    .await
    .expect("the file is here");
    assert_eq!(used.path, paths[0]);
    drop(release);
    assert_eq!(h.outcome(docs[2]).await, Outcome::Ready);
    assert!(
        std::path::Path::new(&paths[0]).exists(),
        "the used file stays"
    );
    assert!(!std::path::Path::new(&paths[1]).exists(), "the next goes");
    let one = h.stored(docs[0]).await.message.media_hash.expect("a hash");
    assert!(h.row(&one).await.is_some(), "its row stays");
}

/// Review M3 (R7): a retry of a failed download asks for the message again,
/// for a new link: the old one can be dead for good, as an S3 link that
/// expired answers 403.
#[tokio::test]
async fn a_retry_of_a_failed_download_asks_for_a_new_link() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID004", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID004").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(403))
        .expect("the fault applies");
    let error = h
        .app
        .ensure_media(h.msg("3EB0VID004"), MediaVariant::Original)
        .await
        .expect_err("forbidden");
    assert!(matches!(error, MediaError::Api(_)), "{error:?}");
    assert_eq!(
        h.info("3EB0VID004").await.map(|i| i.state),
        Some(MediaState::Failed)
    );
    let before = h.asked_for("3EB0VID004").len();
    within(
        "the retry",
        h.app
            .ensure_media(h.msg("3EB0VID004"), MediaVariant::Original),
    )
    .await
    .expect("the retry succeeds");
    let retry = &h.asked_for("3EB0VID004")[before..];
    let first = retry.first().expect("the retry asked");
    assert!(
        first.1.contains("/messages/")
            && first
                .2
                .contains(&("downloadMedia".to_owned(), "true".to_owned())),
        "the retry asks for a new link first: {retry:?}"
    );
}

/// Review M5: a file deleted behind the cache's back, as an OS purge of
/// cache folders does, reads as not downloaded, and `ensure_media` brings
/// it back.
#[tokio::test]
async fn a_file_deleted_behind_the_caches_back_reads_as_not_downloaded() {
    let mut h = Harness::start().await;
    h.emit("3EB0GONE01", "image/jpeg", "jpeg");
    let path = ready_of(&h.ready("3EB0GONE01", MediaVariant::Original).await).0;
    assert_eq!(h.outcome("3EB0GONE01").await, Outcome::Ready);
    std::fs::remove_file(&path).expect("deletes");
    let info = h.info("3EB0GONE01").await.expect("media");
    assert_eq!((info.state, info.path), (MediaState::NotDownloaded, None));
    let back = within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0GONE01"), MediaVariant::Original),
    )
    .await
    .expect("it comes back");
    assert_eq!(back.path, path);
    assert!(std::path::Path::new(&path).exists());
    assert_eq!(
        h.info("3EB0GONE01").await.map(|i| i.state),
        Some(MediaState::Ready)
    );
}

/// Review M6: messages without a file to fetch start no download task: a
/// gap-fill can bring thousands of them.
#[tokio::test]
async fn messages_without_a_file_to_fetch_start_no_task() {
    let mut h = Harness::start().await;
    for n in 0..10 {
        h.emit_payload(text(&h, &format!("3EB0TEXT{n:02}")));
    }
    h.emit("3EB0ONE001", "image/jpeg", "jpeg");
    assert_eq!(h.outcome("3EB0ONE001").await, Outcome::Ready);
    for n in 0..10 {
        assert_eq!(
            h.outcome(&format!("3EB0TEXT{n:02}")).await,
            Outcome::Skipped
        );
    }
    assert_eq!(h.app.media().eager_tasks(), 1);
}

/// Review M7 (R4, D3): a download that nobody asked for and `ensure_media`
/// for the same message fetch it once, and the message's lock goes after.
/// The mock holds the file's request until a second request comes, which
/// the test sends itself.
#[tokio::test]
async fn a_message_is_fetched_once_by_both_kinds_of_download() {
    let mut h = Harness::start().await;
    h.mock
        .fault("/api/files/{*path}", Fault::barrier(2))
        .expect("the fault applies");
    h.emit("3EB0ONCE01", "image/jpeg", "jpeg");
    let id = h.id("3EB0ONCE01");
    let events = &mut h.events;
    within("the message is stored", async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if matches!(&event, UiEvent::MessagesUpsert { messages }
                if messages.iter().any(|row| row.message.id == id))
            {
                return;
            }
        }
    })
    .await;
    let other = format!(
        "{}/api/files/{SESSION}/not-the-message.jpeg",
        h.mock.base_url()
    );
    let filler = async {
        filler_get(&other).await;
    };
    let (ensured, ()) = tokio::join!(
        h.app
            .ensure_media(h.msg("3EB0ONCE01"), MediaVariant::Original),
        filler
    );
    let ensured = ensured.expect("the file comes");
    assert_eq!(h.outcome("3EB0ONCE01").await, Outcome::Ready);
    let file = format!("/api/files/{SESSION}/3EB0ONCE01.jpeg");
    let gets = h
        .asked_for("3EB0ONCE01")
        .into_iter()
        .filter(|(_, path, _, _)| *path == file)
        .count();
    assert_eq!(gets, 1, "one fetch");
    assert!(std::path::Path::new(&ensured.path).exists());
    assert_eq!(h.app.media().messages_locked(), 0);
}

/// A GET of `url` on the mock with its key, through a client of its own,
/// whatever it answers.
async fn filler_get(url: &str) {
    let base = Url::parse(url).expect("a URL");
    let mut config = waha_api::ClientConfig::new(base.join("/").expect("the origin"));
    config.api_key = Some(waha_api::ApiKey::new(DEFAULT_API_KEY));
    let client = WahaClient::new(config).expect("a client");
    let _ = within("the filler", client.get_file(base)).await;
}

/// Review L7: a message without media has no file.
#[tokio::test]
async fn a_message_without_media_has_no_file() {
    let mut h = Harness::start().await;
    h.emit_payload(text(&h, "3EB0TEXT99"));
    assert_eq!(h.outcome("3EB0TEXT99").await, Outcome::Skipped);
    let error = h
        .app
        .ensure_media(h.msg("3EB0TEXT99"), MediaVariant::Original)
        .await
        .expect_err("no media");
    assert!(matches!(error, MediaError::NoMedia), "{error:?}");
}

/// Review L12: the stored link never keeps an API key in its query, in any
/// letter case.
#[test]
fn the_stored_link_keeps_no_key() {
    let url = Url::parse(
        "http://127.0.0.1:3000/api/files/default/A.jpg?x-api-key=k1&a=1&X-API-KEY=k2&b=2",
    )
    .expect("a URL");
    let stored = stored_link(&url);
    assert!(
        !stored.to_ascii_lowercase().contains("x-api-key"),
        "{stored}"
    );
    assert!(stored.contains("a=1") && stored.contains("b=2"), "{stored}");
    let plain = Url::parse("https://s3.example.com/a.jpg").expect("a URL");
    assert_eq!(stored_link(&plain), "https://s3.example.com/a.jpg");
}

// ---- The third review: the fallback and caps, and the 410 -------------------------

/// Whether the mock was asked for the message `bare` itself, as the
/// fallback asks: `GET …/messages/{id}`.
fn fallback_asked(h: &Harness, bare: &str) -> bool {
    h.asked_for(bare)
        .iter()
        .any(|(method, path, _, _)| method == "GET" && path.contains("/messages/"))
}

/// A mock on NOWEB, whose session has no store: it can't read messages
/// (`Action::ChatsApi` is a definite no).
async fn without_a_message_store() -> Harness {
    let h = Harness::start_ending(
        MockConfig {
            engine: waha_mock::Engine::Noweb,
            ..MockConfig::default()
        },
        SyncPhase::Unavailable(crate::sync::engine::Unavailable::NowebStore),
    )
    .await;
    let (server, session) = h
        .app
        .servers()
        .facts(h.session.clone())
        .await
        .expect("reads")
        .expect("stored");
    assert_eq!(
        h.app
            .servers()
            .caps()
            .can(&server, Some(&session), crate::caps::Action::ChatsApi),
        crate::caps::Capability::No(Reason::SessionConfig),
        "the store is off"
    );
    h
}

/// Review 3, M3 (a): on a session that can't read messages, a retry of a
/// failed download uses the payload's link, and never asks for the message.
#[tokio::test]
async fn without_a_message_store_a_retry_uses_the_payloads_link() {
    let mut h = without_a_message_store().await;
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    h.emit("3EB0NOWEB1", "image/jpeg", "jpeg");
    assert_eq!(h.outcome("3EB0NOWEB1").await, Outcome::Failed);
    let file = within(
        "the retry",
        h.app
            .ensure_media(h.msg("3EB0NOWEB1"), MediaVariant::Original),
    )
    .await
    .expect("through the payload's link");
    assert!(std::fs::read(&file.path).expect("there").starts_with(&JPEG));
    assert!(
        !fallback_asked(&h, "3EB0NOWEB1"),
        "{:?}",
        h.asked_for("3EB0NOWEB1")
    );
}

/// Review 3, M3 (b): on a session that can't read messages, a message
/// without a link is `Unavailable`, and nothing asks for it.
#[tokio::test]
async fn without_a_message_store_a_message_without_a_link_is_unavailable() {
    let mut h = without_a_message_store().await;
    let media = json!({ "url": null, "mimetype": "image/jpeg", "error": null });
    h.emit_payload(h.payload("3EB0NOWEB2", media));
    assert_eq!(h.outcome("3EB0NOWEB2").await, Outcome::Skipped);
    let info = h.info("3EB0NOWEB2").await.expect("media");
    assert_eq!(info.state, MediaState::Unavailable);
    let error = h
        .app
        .ensure_media(h.msg("3EB0NOWEB2"), MediaVariant::Original)
        .await
        .expect_err("unavailable");
    assert!(
        matches!(error, MediaError::Unavailable(Reason::SessionConfig)),
        "{error:?}"
    );
    assert!(
        !fallback_asked(&h, "3EB0NOWEB2"),
        "{:?}",
        h.asked_for("3EB0NOWEB2")
    );
}

/// Review 3, M3 (c): a retry whose fallback fails still tries the
/// payload's link, which works.
#[tokio::test]
async fn a_retry_whose_fallback_fails_uses_the_payloads_link() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID005", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID005").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    h.app
        .ensure_media(h.msg("3EB0VID005"), MediaVariant::Original)
        .await
        .expect_err("the server failed");
    h.mock
        .fault(
            "/api/{session}/chats/{chat}/messages/{id}",
            Fault::status(400),
        )
        .expect("the fault applies");
    let file = within(
        "the retry",
        h.app
            .ensure_media(h.msg("3EB0VID005"), MediaVariant::Original),
    )
    .await
    .expect("through the payload's link");
    assert!(std::path::Path::new(&file.path).exists());
    let asked = h.asked_for("3EB0VID005");
    let fallback = asked
        .iter()
        .position(|(_, path, _, status)| path.contains("/messages/") && *status == Some(400))
        .expect("the fallback was asked and failed");
    let fetched = asked
        .iter()
        .rposition(|(_, path, _, status)| path.starts_with("/api/files/") && *status == Some(200))
        .expect("the link was fetched");
    assert!(fallback < fetched, "{asked:?}");
}

/// Review 3, L6 (R6): a 410 from the file asks for the message again, and
/// the new link loads.
#[tokio::test]
async fn a_410_asks_for_a_new_link() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID006", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID006").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(410))
        .expect("the fault applies");
    within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0VID006"), MediaVariant::Original),
    )
    .await
    .expect("through the fallback");
    let asked = h.asked_for("3EB0VID006");
    let gone = asked
        .iter()
        .position(|(_, path, _, status)| path.starts_with("/api/files/") && *status == Some(410))
        .expect("the 410");
    let fallback = asked
        .iter()
        .position(|(_, path, query, _)| {
            path.contains("/messages/")
                && query.contains(&("downloadMedia".to_owned(), "true".to_owned()))
        })
        .expect("the fallback");
    assert!(gone < fallback, "{asked:?}");
}

/// Review 3, L6 (R6): a message whose link is null, without `media.error`,
/// loads through the fallback and is ready.
#[tokio::test]
async fn a_message_without_a_link_loads_through_the_fallback() {
    let mut h = Harness::start().await;
    let media = json!({ "url": null, "mimetype": "image/jpeg", "error": null });
    h.emit_payload(h.payload("3EB0NULL01", media));
    assert_eq!(h.outcome("3EB0NULL01").await, Outcome::Skipped);
    assert_eq!(
        h.info("3EB0NULL01").await.map(|info| info.state),
        Some(MediaState::NotDownloaded)
    );
    // The server has the file when it is asked for it with its media.
    let url = h.file_url("3EB0NULL01.jpeg");
    let linked = json!({ "url": url, "mimetype": "image/jpeg", "error": null });
    h.mock
        .store_messages(SESSION, vec![h.payload("3EB0NULL01", linked)])
        .expect("stores");
    within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0NULL01"), MediaVariant::Original),
    )
    .await
    .expect("through the fallback");
    assert!(fallback_asked(&h, "3EB0NULL01"));
    assert_eq!(
        h.info("3EB0NULL01").await.map(|info| info.state),
        Some(MediaState::Ready)
    );
}

// ---- The fourth review: one predicate with sync, and dead links ----------------------

/// Sets the session's stored config, as a refresh of the session list would.
async fn set_session_config(h: &Harness, config: Value) {
    use switchloft_store::repo::sessions as sessions_repo;

    let key = h.session.clone();
    h.app
        .store()
        .write(move |conn| {
            let mut row = sessions_repo::get(conn, &key)?.expect("stored");
            row.config_json = Some(config.to_string());
            sessions_repo::upsert(conn, &row)
        })
        .await
        .expect("stores");
}

/// Review 4, M1: media agrees with sync on what can't read messages. A GOWS
/// session with `config.gows.storage.messages` off can't, which caps alone
/// doesn't say: a message without a link is `Unavailable`, in the inbox and
/// from `ensure_media`, and nothing asks for it.
#[tokio::test]
async fn with_gows_message_storage_off_a_message_without_a_link_is_unavailable() {
    let mut h = Harness::start().await;
    set_session_config(&h, json!({ "gows": { "storage": { "messages": false } } })).await;
    let media = json!({ "url": null, "mimetype": "image/jpeg", "error": null });
    h.emit_payload(h.payload("3EB0GOWS01", media));
    assert_eq!(h.outcome("3EB0GOWS01").await, Outcome::Skipped);
    let info = h.info("3EB0GOWS01").await.expect("media");
    assert_eq!(info.state, MediaState::Unavailable);
    let error = h
        .app
        .ensure_media(h.msg("3EB0GOWS01"), MediaVariant::Original)
        .await
        .expect_err("unavailable");
    assert!(
        matches!(error, MediaError::Unavailable(Reason::SessionConfig)),
        "{error:?}"
    );
    assert!(
        !fallback_asked(&h, "3EB0GOWS01"),
        "{:?}",
        h.asked_for("3EB0GOWS01")
    );
}

/// Review 4, L3: an answer that isn't a definite no still asks for a new
/// link: a server whose engine isn't known has `ChatsApi` Unknown, and no
/// store setting says no.
#[tokio::test]
async fn an_unknown_answer_still_asks_for_a_new_link() {
    use switchloft_store::repo::servers as servers_repo;

    let mut h = Harness::start().await;
    let media = json!({ "url": null, "mimetype": "image/jpeg", "error": null });
    h.emit_payload(h.payload("3EB0UNKN01", media));
    assert_eq!(h.outcome("3EB0UNKN01").await, Outcome::Skipped);
    // Only now: each event's envelope can store what the server runs, so
    // the engine is made unknown once the last event is in. Nothing the
    // test does from here sends one.
    let server = h.server;
    h.app
        .store()
        .write(move |conn| {
            let mut row = servers_repo::get(conn, server)?.expect("stored");
            row.engine = waha_types::Engine::Unknown;
            servers_repo::update(conn, &row)
        })
        .await
        .expect("stores");
    let (facts, session) = h
        .app
        .servers()
        .facts(h.session.clone())
        .await
        .expect("reads")
        .expect("stored");
    assert_eq!(
        h.app
            .servers()
            .caps()
            .can(&facts, Some(&session), crate::caps::Action::ChatsApi),
        crate::caps::Capability::Unknown
    );
    assert_eq!(
        h.info("3EB0UNKN01").await.map(|info| info.state),
        Some(MediaState::NotDownloaded)
    );
    let url = h.file_url("3EB0UNKN01.jpeg");
    let linked = json!({ "url": url, "mimetype": "image/jpeg", "error": null });
    h.mock
        .store_messages(SESSION, vec![h.payload("3EB0UNKN01", linked)])
        .expect("stores");
    within(
        "ensure_media",
        h.app
            .ensure_media(h.msg("3EB0UNKN01"), MediaVariant::Original),
    )
    .await
    .expect("through the fallback");
    assert!(fallback_asked(&h, "3EB0UNKN01"));
    // Review 5, L4: nothing put the engine back meanwhile, so the answer
    // really was Unknown.
    let stored = h
        .app
        .store()
        .read(move |conn| servers_repo::get(conn, server))
        .await
        .expect("reads")
        .expect("stored");
    assert_eq!(stored.engine, waha_types::Engine::Unknown);
    let (facts, session) = h
        .app
        .servers()
        .facts(h.session.clone())
        .await
        .expect("reads")
        .expect("stored");
    assert_eq!(
        h.app
            .servers()
            .caps()
            .can(&facts, Some(&session), crate::caps::Action::ChatsApi),
        crate::caps::Capability::Unknown
    );
}

/// Review 4, L3: on a session without a message store, a message with a
/// link can still be downloaded: it isn't `Unavailable`.
#[tokio::test]
async fn without_a_message_store_a_message_with_a_link_is_not_downloaded() {
    let mut h = without_a_message_store().await;
    h.emit("3EB0NOWEB3", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0NOWEB3").await, Outcome::Skipped);
    let info = h.info("3EB0NOWEB3").await.expect("media");
    assert_eq!(info.state, MediaState::NotDownloaded);
}

/// Review 4, L5: on a session without a message store, a link that expired
/// (404) is `Unavailable`, not `Failed`: there is no way to ask for a new
/// one.
#[tokio::test]
async fn without_a_message_store_an_expired_link_is_unavailable() {
    let mut h = without_a_message_store().await;
    h.emit("3EB0NOWEB4", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0NOWEB4").await, Outcome::Skipped);
    h.mock.advance_clock(Duration::from_secs(181));
    let error = h
        .app
        .ensure_media(h.msg("3EB0NOWEB4"), MediaVariant::Original)
        .await
        .expect_err("the link expired");
    assert!(
        matches!(error, MediaError::Unavailable(Reason::SessionConfig)),
        "{error:?}"
    );
    // Review 5, M: the inbox agrees, and the UI heard it.
    patched(&mut h, "3EB0NOWEB4").await;
    assert_eq!(
        h.info("3EB0NOWEB4").await.map(|info| info.state),
        Some(MediaState::Unavailable)
    );
    assert!(!fallback_asked(&h, "3EB0NOWEB4"));
}

/// Waits for a `MessagePatch` of `bare`.
async fn patched(h: &mut Harness, bare: &str) {
    let id = h.id(bare);
    let events = &mut h.events;
    within(&format!("a patch of {bare}"), async {
        loop {
            let event = events.recv().await.expect("the core runs");
            if matches!(&event, UiEvent::MessagePatch { message, .. } if message.message.id == id) {
                return;
            }
        }
    })
    .await;
}

/// Review 5, M (scenario A): on a session without a message store, a
/// download that failed and whose link then expired is `Unavailable`, not
/// `Failed` with a retry for ever, and nothing asks for a new link.
#[tokio::test]
async fn without_a_message_store_a_failed_link_that_dies_is_unavailable() {
    let mut h = without_a_message_store().await;
    h.emit("3EB0NOWEB5", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0NOWEB5").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    h.app
        .ensure_media(h.msg("3EB0NOWEB5"), MediaVariant::Original)
        .await
        .expect_err("the server failed");
    assert_eq!(
        h.info("3EB0NOWEB5").await.map(|info| info.state),
        Some(MediaState::Failed)
    );
    h.mock.advance_clock(Duration::from_secs(181));
    let error = h
        .app
        .ensure_media(h.msg("3EB0NOWEB5"), MediaVariant::Original)
        .await
        .expect_err("the link expired");
    assert!(
        matches!(error, MediaError::Unavailable(Reason::SessionConfig)),
        "{error:?}"
    );
    assert_eq!(
        h.info("3EB0NOWEB5").await.map(|info| info.state),
        Some(MediaState::Unavailable)
    );
    assert!(!fallback_asked(&h, "3EB0NOWEB5"));
}

/// Review 5, L6: on a session without a message store, a link already dead
/// when the message comes is `Unavailable` at once.
#[tokio::test]
async fn without_a_message_store_a_dead_link_on_arrival_is_unavailable() {
    let mut h = without_a_message_store().await;
    h.mock
        .fault("/api/files/{*path}", Fault::status(404))
        .expect("the fault applies");
    h.emit("3EB0NOWEB6", "image/jpeg", "jpeg");
    assert_eq!(h.outcome("3EB0NOWEB6").await, Outcome::Unavailable);
    assert_eq!(
        h.info("3EB0NOWEB6").await.map(|info| info.state),
        Some(MediaState::Unavailable)
    );
    assert!(!fallback_asked(&h, "3EB0NOWEB6"));
}

/// Review 5, L1: a retry whose new link is the old one fetches it once:
/// when that download fails, the old link isn't tried again.
#[tokio::test]
async fn a_retry_fetches_the_same_link_once() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID008", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID008").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    h.app
        .ensure_media(h.msg("3EB0VID008"), MediaVariant::Original)
        .await
        .expect_err("the server failed");
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    let before = h.asked_for("3EB0VID008").len();
    let error = h
        .app
        .ensure_media(h.msg("3EB0VID008"), MediaVariant::Original)
        .await
        .expect_err("the new link failed");
    assert!(matches!(error, MediaError::Api(_)), "{error:?}");
    let asked = h.asked_for("3EB0VID008")[before..].to_vec();
    let files = asked
        .iter()
        .filter(|(_, path, _, _)| path.starts_with("/api/files/"))
        .count();
    assert_eq!(files, 1, "one GET of the file: {asked:?}");
    assert!(fallback_asked(&h, "3EB0VID008"));
}

/// Review 5, L2: when asking for a new link fails and the old link's own
/// download fails too, but not on the server's side, the old link's error
/// is what comes back: here, a file too large for the cache.
#[tokio::test]
async fn a_retry_reports_the_old_links_own_error() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID009", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID009").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    h.app
        .ensure_media(h.msg("3EB0VID009"), MediaVariant::Original)
        .await
        .expect_err("the server failed");
    h.mock
        .fault(
            "/api/{session}/chats/{chat}/messages/{id}",
            Fault::status(400),
        )
        .expect("the fault applies");
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(10))
        .await
        .expect("stores");
    let error = h
        .app
        .ensure_media(h.msg("3EB0VID009"), MediaVariant::Original)
        .await
        .expect_err("too large");
    assert!(matches!(error, MediaError::TooLarge), "{error:?}");
}

/// Review 4, L4: a retry tries the payload's link again only after the
/// fallback failed on the server's side: not after a file too large for the
/// cache.
#[tokio::test]
async fn a_retry_tries_the_old_link_only_after_a_failure() {
    let mut h = Harness::start().await;
    h.emit("3EB0VID007", "video/mp4", "mp4");
    assert_eq!(h.outcome("3EB0VID007").await, Outcome::Skipped);
    h.mock
        .fault("/api/files/{*path}", Fault::status(500))
        .expect("the fault applies");
    h.app
        .ensure_media(h.msg("3EB0VID007"), MediaVariant::Original)
        .await
        .expect_err("the server failed");
    // Too small a cache for the file.
    h.app
        .set_setting(CACHE_MAX_BYTES.to_owned(), json!(10))
        .await
        .expect("stores");
    let before = h.asked_for("3EB0VID007").len();
    let error = h
        .app
        .ensure_media(h.msg("3EB0VID007"), MediaVariant::Original)
        .await
        .expect_err("too large");
    assert!(matches!(error, MediaError::TooLarge), "{error:?}");
    let files: Vec<_> = h.asked_for("3EB0VID007")[before..]
        .iter()
        .filter(|(_, path, _, _)| path.starts_with("/api/files/"))
        .cloned()
        .collect();
    assert_eq!(files.len(), 1, "the new link only: {files:?}");
}
