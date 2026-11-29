//! **Spike code (P0-10 #11, P0-11 #12).** Loads the generated fixture chat
//! for `api::spike`, pages through it in both directions and finds messages
//! to jump to. #73 removes this module.

mod ogg;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Deserialize;

use crate::api::spike::{
    SpikeChatInfo, SpikeError, SpikeMessageDto, SpikeMessageKind, SpikeReplyDto, SpikeWindow,
};

/// The most messages one page returns.
pub(crate) const MAX_PAGE: u32 = 500;

/// Media URLs in the fixture chat start with this (see `tools/fixtures/README.md`).
const MEDIA_URL_PREFIX: &str = "/api/files/default/tenk/";

/// The fixture chat, loaded once. Messages are in file order, so the message
/// at index `i` has pk `i + 1`. No `Debug`: it would print every message.
pub(crate) struct SpikeChat {
    info: SpikeChatInfo,
    messages: Vec<SpikeMessageDto>,
}

impl SpikeChat {
    /// Reads `messages.jsonl` and `chat.json` in `dir`, a `generated/tenk`
    /// folder laid out like `tools/fixtures/`. Images are in `dir/media/`
    /// and voice notes in `dir/../../voice/`. Blocking: run it off the async
    /// workers.
    pub(crate) fn open(dir: &Path) -> Result<Self, SpikeError> {
        let dir = std::fs::canonicalize(dir).map_err(|_| SpikeError::FixtureMissing)?;
        let chat: RawChat = serde_json::from_str(&read(&dir.join("chat.json"))?)
            .map_err(|_| SpikeError::FixtureInvalid)?;
        let mut media = MediaFiles::new(&dir);
        // Two passes, so that a quote can be found wherever its message is.
        let mut raws = Vec::new();
        let mut pks_by_id = HashMap::new();
        for line in read(&dir.join("messages.jsonl"))?.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let raw: RawMessage =
                serde_json::from_str(line).map_err(|_| SpikeError::FixtureInvalid)?;
            let pk = i64::try_from(raws.len() + 1).map_err(|_| SpikeError::FixtureInvalid)?;
            if let Some(id) = raw.id.as_deref().and_then(bare_id) {
                // IDs are unique in a chat; if one repeats, the first wins.
                pks_by_id.entry(id.to_owned()).or_insert(pk);
            }
            raws.push((pk, raw));
        }
        let messages: Vec<SpikeMessageDto> = raws
            .into_iter()
            .map(|(pk, raw)| raw.into_dto(pk, &mut media, &pks_by_id))
            .collect();
        let message_count =
            i64::try_from(messages.len()).map_err(|_| SpikeError::FixtureInvalid)?;
        Ok(Self {
            info: SpikeChatInfo {
                chat_id: chat.id.unwrap_or_default(),
                name: chat.name.unwrap_or_default(),
                message_count,
            },
            messages,
        })
    }

    pub(crate) fn info(&self) -> SpikeChatInfo {
        self.info.clone()
    }

    /// Up to `limit` (at most [`MAX_PAGE`]) messages with a pk below
    /// `before_pk`, newest first. With no `before_pk`, the newest messages.
    pub(crate) fn page(&self, before_pk: Option<i64>, limit: u32) -> Vec<SpikeMessageDto> {
        let len = self.messages.len();
        // pk p is at index p - 1, so "pk below p" is "index below p - 1".
        let end = match before_pk {
            None => len,
            Some(pk) => usize::try_from(pk.saturating_sub(1)).map_or(0, |end| end.min(len)),
        };
        let limit = usize::try_from(limit.min(MAX_PAGE)).unwrap_or(usize::MAX);
        let start = end.saturating_sub(limit);
        self.messages[start..end].iter().rev().cloned().collect()
    }

    /// The message with `pk` and up to `radius` (at most [`MAX_PAGE`])
    /// messages on each side.
    pub(crate) fn around(&self, pk: i64, radius: u32) -> Result<SpikeWindow, SpikeError> {
        let index = self.index_of(pk).ok_or(SpikeError::NoSuchMessage)?;
        let radius = usize::try_from(radius.min(MAX_PAGE)).unwrap_or(usize::MAX);
        let start = index.saturating_sub(radius);
        let end = index
            .saturating_add(radius)
            .saturating_add(1)
            .min(self.messages.len());
        Ok(SpikeWindow {
            target: self.messages[index].clone(),
            older: self.messages[start..index].iter().rev().cloned().collect(),
            newer: self.messages[index + 1..end].to_vec(),
            reached_oldest: start == 0,
            reached_newest: end == self.messages.len(),
        })
    }

    /// Up to `limit` (at most [`MAX_PAGE`]) messages with a pk above
    /// `after_pk`, oldest first.
    pub(crate) fn page_newer(&self, after_pk: i64, limit: u32) -> Vec<SpikeMessageDto> {
        let len = self.messages.len();
        // pk p is at index p - 1, so "pk above p" is "index p and up".
        let start = usize::try_from(after_pk.max(0)).map_or(len, |start| start.min(len));
        let limit = usize::try_from(limit.min(MAX_PAGE)).unwrap_or(usize::MAX);
        let end = start.saturating_add(limit).min(len);
        self.messages[start..end].to_vec()
    }

    /// The pk of the earliest message sent at or after `ts`.
    pub(crate) fn first_pk_on_or_after(&self, ts: i64) -> Option<i64> {
        // The earliest such message, and the lowest pk among equal times, as
        // an indexed `ORDER BY ts, pk LIMIT 1` would give in production
        // (#73). A scan is fast enough for the 10k fixture.
        self.messages
            .iter()
            .filter(|m| m.ts >= ts)
            .min_by_key(|m| (m.ts, m.pk))
            .map(|m| m.pk)
    }

    /// The index of the message with `pk`, if there is one.
    fn index_of(&self, pk: i64) -> Option<usize> {
        let index = usize::try_from(pk.checked_sub(1)?).ok()?;
        (index < self.messages.len()).then_some(index)
    }
}

/// The bare WhatsApp message ID inside a serialized one,
/// `{fromMe}_{chatId}_{id}[_{participant}]`. `replyTo.id` refers to the quoted
/// message by it (docs/research/receiving-chats-events.md §4.2).
fn bare_id(serialized: &str) -> Option<&str> {
    let rest = serialized
        .strip_prefix("true_")
        .or_else(|| serialized.strip_prefix("false_"))?;
    // Chat IDs (`…@c.us`, `…@g.us`, `…@lid`) have no underscore.
    let (_chat, rest) = rest.split_once('_')?;
    let id = rest.split_once('_').map_or(rest, |(id, _participant)| id);
    (!id.is_empty()).then_some(id)
}

/// A path as Dart should see it. On Windows, `canonicalize` returns verbatim
/// paths (`\\?\C:\...`); the prefix is stripped so they read as usual.
fn display_path(path: &str) -> String {
    if let Some(rest) = path.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{rest}");
    }
    match path.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => rest.to_owned(),
        _ => path.to_owned(),
    }
}

fn read(path: &Path) -> Result<String, SpikeError> {
    std::fs::read_to_string(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidData => SpikeError::FixtureInvalid,
        _ => SpikeError::FixtureMissing,
    })
}

/// Finds media files and reads their size or length, once per file.
struct MediaFiles {
    images: PathBuf,
    voice: Option<PathBuf>,
    sizes: HashMap<PathBuf, Option<(u32, u32)>>,
    lengths: HashMap<PathBuf, Option<u32>>,
}

impl MediaFiles {
    fn new(dir: &Path) -> Self {
        Self {
            voice: dir
                .parent()
                .and_then(Path::parent)
                .map(|root| root.join("voice")),
            images: dir.join("media"),
            sizes: HashMap::new(),
            lengths: HashMap::new(),
        }
    }

    /// The file a fixture media URL points at, when it exists. Only plain
    /// file names in the two fixture folders are accepted, so a URL can't
    /// reach anything else on disk.
    fn file(&self, url: &str, kind: SpikeMessageKind) -> Option<PathBuf> {
        let rest = url.strip_prefix(MEDIA_URL_PREFIX)?;
        let (folder, name) = match (kind, rest.split_once('/')) {
            (SpikeMessageKind::Image, None) => (&self.images, rest),
            (SpikeMessageKind::Voice, Some(("voice", name))) => (self.voice.as_ref()?, name),
            _ => return None,
        };
        let plain = !name.is_empty()
            && !name.starts_with('.')
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
        let path = folder.join(name);
        (plain && path.is_file()).then_some(path)
    }

    fn image_size(&mut self, path: &Path) -> Option<(u32, u32)> {
        *self
            .sizes
            .entry(path.to_path_buf())
            .or_insert_with(|| image::image_dimensions(path).ok())
    }

    fn voice_length(&mut self, path: &Path) -> Option<u32> {
        *self.lengths.entry(path.to_path_buf()).or_insert_with(|| {
            std::fs::read(path)
                .ok()
                .and_then(|bytes| ogg::opus_duration_ms(&bytes))
        })
    }
}

/// The fields of a WAHA message payload the spike shows. Everything else is
/// ignored, and missing or null fields get defaults.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawMessage {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    timestamp: Option<i64>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    from_me: Option<bool>,
    #[serde(default)]
    participant: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    has_media: Option<bool>,
    #[serde(default)]
    media: Option<RawMedia>,
    #[serde(default)]
    reply_to: Option<RawReply>,
}

#[derive(Deserialize)]
struct RawMedia {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    mimetype: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawReply {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    participant: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    has_media: Option<bool>,
}

#[derive(Deserialize)]
struct RawChat {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
}

impl RawMessage {
    fn into_dto(
        self,
        pk: i64,
        files: &mut MediaFiles,
        pks_by_id: &HashMap<String, i64>,
    ) -> SpikeMessageDto {
        let media = self.media.filter(|_| self.has_media.unwrap_or(false));
        let mimetype = media
            .as_ref()
            .and_then(|m| m.mimetype.as_deref())
            .unwrap_or("");
        let kind = if mimetype.starts_with("image/") {
            SpikeMessageKind::Image
        } else if mimetype.starts_with("audio/") {
            SpikeMessageKind::Voice
        } else {
            SpikeMessageKind::Text
        };
        let path = media
            .as_ref()
            .and_then(|m| m.url.as_deref())
            .and_then(|url| files.file(url, kind));
        let (mut width, mut height, mut duration_ms) = (None, None, None);
        if let Some(path) = &path {
            match kind {
                SpikeMessageKind::Image => {
                    if let Some((w, h)) = files.image_size(path) {
                        (width, height) = (Some(w), Some(h));
                    }
                }
                SpikeMessageKind::Voice => duration_ms = files.voice_length(path),
                SpikeMessageKind::Text => {}
            }
        }
        let from = self.from.unwrap_or_default();
        SpikeMessageDto {
            pk,
            sender: self.participant.unwrap_or(from),
            from_me: self.from_me.unwrap_or(false),
            ts: self.timestamp.unwrap_or(0),
            body: self.body.unwrap_or_default(),
            kind,
            reply: self.reply_to.map(|r| SpikeReplyDto {
                // WAHA sends the bare ID; a serialized one is found too.
                pk: r
                    .id
                    .as_deref()
                    .and_then(|id| pks_by_id.get(id).or_else(|| pks_by_id.get(bare_id(id)?)))
                    .copied(),
                sender: r.participant.unwrap_or_default(),
                body: r.body.unwrap_or_default(),
                has_media: r.has_media.unwrap_or(false),
            }),
            media_path: path
                .and_then(|p| p.into_os_string().into_string().ok())
                .map(|p| display_path(&p)),
            width,
            height,
            duration_ms,
        }
    }
}

/// The chat the `api::spike` reads use. Opening another chat replaces it.
pub(crate) struct SpikeSlot(Mutex<Option<Arc<SpikeChat>>>);

pub(crate) static SLOT: SpikeSlot = SpikeSlot::new();

impl SpikeSlot {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(crate) fn set(&self, chat: SpikeChat) {
        let old = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(Arc::new(chat));
        // Free the old chat (10k messages) after the lock is released.
        drop(old);
    }

    /// [`SpikeChat::page`] on the current chat.
    pub(crate) fn page(
        &self,
        before_pk: Option<i64>,
        limit: u32,
    ) -> Result<Vec<SpikeMessageDto>, SpikeError> {
        self.with_chat(|chat| chat.page(before_pk, limit))
    }

    /// Runs `read` on the current chat.
    pub(crate) fn with_chat<T>(&self, read: impl FnOnce(&SpikeChat) -> T) -> Result<T, SpikeError> {
        // Clone the Arc and let go of the lock before reading the chat.
        let chat = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .ok_or(SpikeError::NotOpened)?;
        Ok(read(&chat))
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::api::spike::{SpikeMessageKind, SpikeReplyDto};

    static FOLDERS: AtomicUsize = AtomicUsize::new(0);

    /// A `generated/tenk` folder in a temporary fixtures tree. Derefs to the
    /// folder, and deletes the whole tree when dropped.
    struct Fixture {
        root: PathBuf,
        dir: PathBuf,
    }

    impl std::ops::Deref for Fixture {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.dir
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    /// A fixtures tree like `tools/fixtures/`, with `<root>/generated/tenk`
    /// and `<root>/voice`. Each call gets its own folder (tests run as
    /// threads of one process).
    fn fixture_dir() -> Fixture {
        let root = std::env::temp_dir().join(format!(
            "switchloft-spike-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("generated/tenk");
        std::fs::create_dir_all(dir.join("media")).expect("media folder");
        std::fs::create_dir_all(root.join("voice")).expect("voice folder");
        Fixture { root, dir }
    }

    fn write_chat(dir: &Path, lines: &[String]) {
        std::fs::write(
            dir.join("chat.json"),
            r#"{"id":"120363000000000002@g.us","name":"Switchloft 10k","picture":null}"#,
        )
        .expect("chat.json");
        let mut text = lines.join("\n");
        text.push('\n');
        std::fs::write(dir.join("messages.jsonl"), text).expect("messages.jsonl");
    }

    fn text(ts: i64, participant: &str, body: &str) -> String {
        format!(
            r#"{{"id":"x{ts}","timestamp":{ts},"from":"120363000000000002@g.us","fromMe":false,"to":"11111111111@c.us","participant":"{participant}","body":"{body}","hasMedia":false,"media":null,"ack":2,"replyTo":null,"_data":{{}}}}"#
        )
    }

    fn media(ts: i64, url: &str, mimetype: &str) -> String {
        format!(
            r#"{{"id":"m{ts}","timestamp":{ts},"from":"120363000000000002@g.us","fromMe":false,"participant":"22222222201@c.us","body":"","hasMedia":true,"media":{{"url":"{url}","mimetype":"{mimetype}","filename":null,"error":null}},"replyTo":null,"_data":{{}}}}"#
        )
    }

    /// Five text messages, pks 1 to 5.
    fn five() -> (Fixture, SpikeChat) {
        let dir = fixture_dir();
        let lines: Vec<String> = (1..=5)
            .map(|i| text(1000 + i, "22222222201@c.us", &format!("message {i}")))
            .collect();
        write_chat(&dir, &lines);
        let chat = SpikeChat::open(&dir).expect("opens");
        (dir, chat)
    }

    fn pks(page: &[SpikeMessageDto]) -> Vec<i64> {
        page.iter().map(|m| m.pk).collect()
    }

    fn tone(seconds: u32) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tools/fixtures/voice")
            .join(format!("tone-{seconds}s.ogg"))
    }

    #[test]
    fn open_reads_every_line_and_the_chat_name() {
        let (_, chat) = five();
        assert_eq!(
            chat.info(),
            SpikeChatInfo {
                chat_id: "120363000000000002@g.us".into(),
                name: "Switchloft 10k".into(),
                message_count: 5,
            }
        );
    }

    #[test]
    fn first_page_is_the_newest_messages_newest_first() {
        let (_, chat) = five();
        assert_eq!(pks(&chat.page(None, 2)), [5, 4]);
        assert_eq!(chat.page(None, 2)[0].body, "message 5");
    }

    #[test]
    fn before_pk_returns_only_older_messages_and_stops_at_the_oldest() {
        let (_, chat) = five();
        assert_eq!(pks(&chat.page(Some(4), 2)), [3, 2]);
        assert_eq!(pks(&chat.page(Some(2), 50)), [1]);
        assert!(chat.page(Some(1), 50).is_empty());
    }

    #[test]
    fn odd_arguments_give_sensible_pages() {
        let (_, chat) = five();
        assert!(chat.page(None, 0).is_empty());
        assert!(chat.page(Some(-3), 10).is_empty());
        assert!(chat.page(Some(0), 10).is_empty());
        assert_eq!(pks(&chat.page(Some(999), 2)), [5, 4]);
    }

    #[test]
    fn limit_is_capped() {
        let dir = fixture_dir();
        let lines: Vec<String> = (0..600).map(|i| text(i, "a@c.us", "x")).collect();
        write_chat(&dir, &lines);
        let chat = SpikeChat::open(&dir).expect("opens");
        assert_eq!(chat.page(None, u32::MAX).len(), MAX_PAGE as usize);
        assert_eq!(chat.page(None, u32::MAX)[0].pk, 600);
    }

    #[test]
    fn text_message_fields_come_from_the_payload() {
        let (_, chat) = five();
        let m = &chat.page(Some(2), 1)[0];
        assert_eq!(
            *m,
            SpikeMessageDto {
                pk: 1,
                sender: "22222222201@c.us".into(),
                from_me: false,
                ts: 1001,
                body: "message 1".into(),
                kind: SpikeMessageKind::Text,
                reply: None,
                media_path: None,
                width: None,
                height: None,
                duration_ms: None,
            }
        );
    }

    #[test]
    fn own_message_uses_from_as_the_sender() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[r#"{"timestamp":7,"from":"11111111111@c.us","fromMe":true,"to":"120363000000000002@g.us","participant":null,"body":"mine","hasMedia":false,"media":null,"replyTo":null}"#.into()],
        );
        let m = &SpikeChat::open(&dir).expect("opens").page(None, 1)[0];
        assert!(m.from_me);
        assert_eq!(m.sender, "11111111111@c.us");
    }

    #[test]
    fn image_message_has_its_path_and_size_from_the_file() {
        let dir = fixture_dir();
        image::RgbImage::new(4, 2)
            .save(dir.join("media/4x2-0-abc.jpg"))
            .expect("jpeg");
        write_chat(
            &dir,
            &[media(
                1,
                "/api/files/default/tenk/4x2-0-abc.jpg",
                "image/jpeg",
            )],
        );
        let m = &SpikeChat::open(&dir).expect("opens").page(None, 1)[0];
        assert_eq!(m.kind, SpikeMessageKind::Image);
        assert_eq!((m.width, m.height), (Some(4), Some(2)));
        let path = PathBuf::from(m.media_path.as_deref().expect("a path"));
        assert!(path.is_absolute(), "{path:?}");
        assert!(path.is_file(), "{path:?}");
        assert!(path.ends_with("media/4x2-0-abc.jpg"), "{path:?}");
    }

    #[test]
    fn voice_message_has_its_path_and_length_from_the_ogg_file() {
        let dir = fixture_dir();
        let voice = dir.join("../../voice/tone-1s.ogg");
        std::fs::copy(tone(1), &voice).expect("copy tone");
        write_chat(
            &dir,
            &[media(
                1,
                "/api/files/default/tenk/voice/tone-1s.ogg",
                "audio/ogg; codecs=opus",
            )],
        );
        let m = &SpikeChat::open(&dir).expect("opens").page(None, 1)[0];
        assert_eq!(m.kind, SpikeMessageKind::Voice);
        assert_eq!(m.duration_ms, Some(1000));
        let path = PathBuf::from(m.media_path.as_deref().expect("a path"));
        assert!(path.is_absolute() && path.is_file(), "{path:?}");
        assert_eq!((m.width, m.height), (None, None));
    }

    #[test]
    fn missing_media_file_keeps_the_kind_but_no_path() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                media(1, "/api/files/default/tenk/gone.jpg", "image/jpeg"),
                media(2, "/api/files/default/tenk/voice/gone.ogg", "audio/ogg"),
            ],
        );
        let page = SpikeChat::open(&dir).expect("opens").page(None, 2);
        assert_eq!(page[0].kind, SpikeMessageKind::Voice);
        assert_eq!(page[1].kind, SpikeMessageKind::Image);
        for m in &page {
            assert_eq!(
                (&m.media_path, m.width, m.height, m.duration_ms),
                (&None, None, None, None)
            );
        }
    }

    #[test]
    fn media_urls_outside_the_fixture_folders_are_ignored() {
        let dir = fixture_dir();
        image::RgbImage::new(1, 1)
            .save(dir.join("media/real.jpg"))
            .expect("jpeg");
        write_chat(
            &dir,
            &[
                media(
                    1,
                    "/api/files/default/tenk/../tenk/media/real.jpg",
                    "image/jpeg",
                ),
                media(2, "/api/files/default/tenk/media/real.jpg", "image/jpeg"),
                media(3, "/api/files/default/other/real.jpg", "image/jpeg"),
                media(4, "https://example.com/real.jpg", "image/jpeg"),
                media(
                    5,
                    "/api/files/default/tenk/voice/../tenk/real.jpg",
                    "audio/ogg",
                ),
            ],
        );
        for m in SpikeChat::open(&dir).expect("opens").page(None, 5) {
            assert_eq!(m.media_path, None, "pk {}", m.pk);
        }
    }

    #[test]
    fn other_media_is_shown_as_text() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[media(
                1,
                "/api/files/default/tenk/doc.pdf",
                "application/pdf",
            )],
        );
        let m = &SpikeChat::open(&dir).expect("opens").page(None, 1)[0];
        assert_eq!(m.kind, SpikeMessageKind::Text);
    }

    #[test]
    fn reply_carries_the_quoted_sender_and_body() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                r#"{"timestamp":1,"from":"g@g.us","participant":"a@c.us","body":"yes","hasMedia":false,"replyTo":{"id":"X","participant":"b@c.us","body":"Coming?","_data":{}}}"#.into(),
                r#"{"timestamp":2,"from":"g@g.us","participant":"a@c.us","body":"nice","hasMedia":false,"replyTo":{"id":"Y","participant":"c@c.us","body":"","hasMedia":true,"media":null}}"#.into(),
            ],
        );
        let page = SpikeChat::open(&dir).expect("opens").page(None, 2);
        assert_eq!(
            page[1].reply,
            Some(SpikeReplyDto {
                pk: None,
                sender: "b@c.us".into(),
                body: "Coming?".into(),
                has_media: false,
            })
        );
        assert_eq!(
            page[0].reply,
            Some(SpikeReplyDto {
                pk: None,
                sender: "c@c.us".into(),
                body: String::new(),
                has_media: true,
            })
        );
    }

    #[test]
    fn null_or_missing_fields_get_defaults() {
        let dir = fixture_dir();
        write_chat(&dir, &[r#"{"body":null,"extra":{"new":"field"}}"#.into()]);
        let m = &SpikeChat::open(&dir).expect("opens").page(None, 1)[0];
        assert_eq!((m.ts, m.body.as_str(), m.from_me), (0, "", false));
        assert_eq!(m.kind, SpikeMessageKind::Text);
    }

    #[test]
    fn blank_lines_are_skipped() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                text(1, "a@c.us", "one"),
                String::new(),
                text(2, "a@c.us", "two"),
            ],
        );
        let chat = SpikeChat::open(&dir).expect("opens");
        assert_eq!(chat.info().message_count, 2);
        assert_eq!(pks(&chat.page(None, 5)), [2, 1]);
    }

    #[test]
    fn null_chat_fields_get_defaults() {
        let dir = fixture_dir();
        write_chat(&dir, &[text(1, "a@c.us", "x")]);
        std::fs::write(dir.join("chat.json"), r#"{"id":null,"name":null}"#).expect("chat.json");
        let info = SpikeChat::open(&dir).expect("opens").info();
        assert_eq!((info.chat_id.as_str(), info.name.as_str()), ("", ""));
    }

    #[test]
    fn text_that_is_not_utf8_is_fixture_invalid() {
        let dir = fixture_dir();
        write_chat(&dir, &[text(1, "a@c.us", "x")]);
        std::fs::write(dir.join("messages.jsonl"), b"{\"body\":\"\xff\xfe\"}\n").expect("bytes");
        assert_eq!(
            SpikeChat::open(&dir).err(),
            Some(SpikeError::FixtureInvalid)
        );
    }

    #[test]
    fn windows_verbatim_prefixes_are_stripped_from_paths() {
        assert_eq!(display_path(r"\\?\C:\fx\media\a.jpg"), r"C:\fx\media\a.jpg");
        assert_eq!(
            display_path(r"\\?\UNC\server\share\a.jpg"),
            r"\\server\share\a.jpg"
        );
        assert_eq!(
            display_path("/home/me/fx/media/a.jpg"),
            "/home/me/fx/media/a.jpg"
        );
        assert_eq!(display_path(r"C:\fx\a.jpg"), r"C:\fx\a.jpg");
    }

    #[test]
    fn missing_folder_or_files_are_fixture_missing() {
        let dir = fixture_dir();
        assert_eq!(
            SpikeChat::open(&dir.join("nope")).err(),
            Some(SpikeError::FixtureMissing)
        );
        assert_eq!(
            SpikeChat::open(&dir).err(),
            Some(SpikeError::FixtureMissing)
        );
        std::fs::write(dir.join("messages.jsonl"), "").expect("messages");
        assert_eq!(
            SpikeChat::open(&dir).err(),
            Some(SpikeError::FixtureMissing)
        );
    }

    #[test]
    fn bad_json_is_fixture_invalid() {
        let dir = fixture_dir();
        write_chat(&dir, &[text(1, "a@c.us", "ok"), "{not json".into()]);
        assert_eq!(
            SpikeChat::open(&dir).err(),
            Some(SpikeError::FixtureInvalid)
        );
        std::fs::write(dir.join("messages.jsonl"), "").expect("messages");
        std::fs::write(dir.join("chat.json"), "[1, 2]").expect("chat.json");
        assert_eq!(
            SpikeChat::open(&dir).err(),
            Some(SpikeError::FixtureInvalid)
        );
    }

    #[test]
    fn slot_pages_only_after_a_chat_is_set() {
        let slot = SpikeSlot::new();
        assert_eq!(slot.page(None, 5), Err(SpikeError::NotOpened));
        let (_, chat) = five();
        slot.set(chat);
        assert_eq!(pks(&slot.page(Some(3), 5).expect("a page")), [2, 1]);
    }

    #[test]
    fn opening_again_replaces_the_chat() {
        let slot = SpikeSlot::new();
        slot.set(five().1);
        let dir = fixture_dir();
        write_chat(&dir, &[text(1, "a@c.us", "only")]);
        slot.set(SpikeChat::open(&dir).expect("opens"));
        assert_eq!(pks(&slot.page(None, 50).expect("a page")), [1]);
    }

    // P0-11 (#12): jump-to and paging newer.

    /// `n` text messages, pks 1 to `n`, one a minute.
    fn many(n: i64) -> (Fixture, SpikeChat) {
        let dir = fixture_dir();
        let lines: Vec<String> = (1..=n)
            .map(|i| text(1000 + 60 * i, "a@c.us", "x"))
            .collect();
        write_chat(&dir, &lines);
        let chat = SpikeChat::open(&dir).expect("opens");
        (dir, chat)
    }

    #[test]
    fn around_returns_the_target_and_its_neighbours_nearest_first() {
        let (_, chat) = five();
        let window = chat.around(3, 1).expect("pk 3 exists");
        assert_eq!(window.target.pk, 3);
        assert_eq!(window.target.body, "message 3");
        assert_eq!(pks(&window.older), [2]);
        assert_eq!(pks(&window.newer), [4]);
        assert_eq!(
            (window.reached_oldest, window.reached_newest),
            (false, false)
        );

        let window = chat.around(3, 2).expect("pk 3 exists");
        assert_eq!(pks(&window.older), [2, 1]);
        assert_eq!(pks(&window.newer), [4, 5]);
        assert_eq!((window.reached_oldest, window.reached_newest), (true, true));
    }

    #[test]
    fn around_the_oldest_message_has_nothing_older() {
        let (_, chat) = five();
        let window = chat.around(1, 2).expect("pk 1 exists");
        assert_eq!(window.target.pk, 1);
        assert!(window.older.is_empty());
        assert_eq!(pks(&window.newer), [2, 3]);
        assert_eq!(
            (window.reached_oldest, window.reached_newest),
            (true, false)
        );
    }

    #[test]
    fn around_the_newest_message_has_nothing_newer() {
        let (_, chat) = five();
        let window = chat.around(5, 2).expect("pk 5 exists");
        assert_eq!(window.target.pk, 5);
        assert_eq!(pks(&window.older), [4, 3]);
        assert!(window.newer.is_empty());
        assert_eq!(
            (window.reached_oldest, window.reached_newest),
            (false, true)
        );
    }

    #[test]
    fn around_with_radius_zero_is_the_target_alone() {
        let (_, chat) = five();
        let window = chat.around(3, 0).expect("pk 3 exists");
        assert_eq!(window.target.pk, 3);
        assert!(window.older.is_empty() && window.newer.is_empty());
        assert_eq!(
            (window.reached_oldest, window.reached_newest),
            (false, false)
        );
        let window = chat.around(1, 0).expect("pk 1 exists");
        assert!(window.reached_oldest);
    }

    #[test]
    fn around_an_unknown_pk_is_no_such_message() {
        let (_, chat) = five();
        for pk in [0, -1, 6, i64::MAX, i64::MIN] {
            assert_eq!(
                chat.around(pk, 2),
                Err(SpikeError::NoSuchMessage),
                "pk {pk}"
            );
        }
    }

    #[test]
    fn around_caps_the_radius() {
        let (_, chat) = many(1200);
        let window = chat.around(600, u32::MAX).expect("pk 600 exists");
        assert_eq!(window.older.len(), MAX_PAGE as usize);
        assert_eq!(window.newer.len(), MAX_PAGE as usize);
        assert_eq!((window.older[0].pk, window.newer[0].pk), (599, 601));
    }

    #[test]
    fn page_newer_returns_only_newer_messages_oldest_first() {
        let (_, chat) = five();
        assert_eq!(pks(&chat.page_newer(2, 2)), [3, 4]);
        assert_eq!(pks(&chat.page_newer(4, 50)), [5]);
        assert!(chat.page_newer(5, 50).is_empty());
    }

    #[test]
    fn page_newer_gives_sensible_pages_for_odd_arguments() {
        let (_, chat) = five();
        assert_eq!(pks(&chat.page_newer(0, 2)), [1, 2]);
        assert_eq!(pks(&chat.page_newer(-3, 2)), [1, 2]);
        assert_eq!(pks(&chat.page_newer(i64::MIN, 1)), [1]);
        assert!(chat.page_newer(999, 2).is_empty());
        assert!(chat.page_newer(i64::MAX, 2).is_empty());
        assert!(chat.page_newer(2, 0).is_empty());
    }

    #[test]
    fn page_newer_caps_the_limit() {
        let (_, chat) = many(600);
        let page = chat.page_newer(0, u32::MAX);
        assert_eq!(page.len(), MAX_PAGE as usize);
        assert_eq!((page[0].pk, page[499].pk), (1, 500));
    }

    /// 2025-01-01 00:00 UTC.
    const DAY_1: i64 = 1_735_689_600;
    const DAY: i64 = 86_400;
    const HOUR: i64 = 3_600;

    /// Two messages on day 1, none on day 2, three on day 3 (two of them in
    /// the same second).
    fn three_days() -> (Fixture, SpikeChat) {
        let dir = fixture_dir();
        let times = [
            DAY_1 + 10 * HOUR,
            DAY_1 + 20 * HOUR,
            DAY_1 + 2 * DAY + 9 * HOUR,
            DAY_1 + 2 * DAY + 9 * HOUR,
            DAY_1 + 2 * DAY + 23 * HOUR,
        ];
        let lines: Vec<String> = times.iter().map(|&ts| text(ts, "a@c.us", "x")).collect();
        write_chat(&dir, &lines);
        let chat = SpikeChat::open(&dir).expect("opens");
        (dir, chat)
    }

    #[test]
    fn first_pk_on_the_first_day_is_the_first_message() {
        let (_, chat) = three_days();
        assert_eq!(chat.first_pk_on_or_after(DAY_1), Some(1));
        assert_eq!(chat.first_pk_on_or_after(DAY_1 - 365 * DAY), Some(1));
        assert_eq!(chat.first_pk_on_or_after(DAY_1 + 10 * HOUR), Some(1));
        assert_eq!(chat.first_pk_on_or_after(DAY_1 + 10 * HOUR + 1), Some(2));
    }

    #[test]
    fn first_pk_on_a_day_with_no_messages_is_the_next_days_first() {
        let (_, chat) = three_days();
        assert_eq!(chat.first_pk_on_or_after(DAY_1 + DAY), Some(3));
        assert_eq!(
            chat.first_pk_on_or_after(DAY_1 + 2 * DAY + 9 * HOUR),
            Some(3)
        );
    }

    #[test]
    fn first_pk_after_the_last_message_is_none() {
        let (_, chat) = three_days();
        assert_eq!(
            chat.first_pk_on_or_after(DAY_1 + 2 * DAY + 23 * HOUR),
            Some(5)
        );
        assert_eq!(
            chat.first_pk_on_or_after(DAY_1 + 2 * DAY + 23 * HOUR + 1),
            None
        );
        assert_eq!(chat.first_pk_on_or_after(DAY_1 + 3 * DAY), None);
        assert_eq!(chat.first_pk_on_or_after(i64::MAX), None);
    }

    #[test]
    fn bare_id_is_the_third_part_of_a_serialized_id() {
        assert_eq!(
            bare_id("false_120363000000000002@g.us_D4CF43B2B7FA0C04E7CE_22222222201@c.us"),
            Some("D4CF43B2B7FA0C04E7CE")
        );
        assert_eq!(bare_id("true_11111111111@c.us_4CC5"), Some("4CC5"));
        assert_eq!(bare_id("D4CF43B2B7FA0C04E7CE"), None);
        assert_eq!(bare_id("false_11111111111@c.us"), None);
        assert_eq!(bare_id("false_11111111111@c.us_"), None);
        assert_eq!(bare_id(""), None);
    }

    #[test]
    fn a_reply_points_at_the_quoted_message_by_its_bare_id() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                r#"{"id":"false_g@g.us_AAAA_b@c.us","timestamp":1,"from":"g@g.us","participant":"b@c.us","body":"Coming?"}"#.into(),
                r#"{"id":"true_g@g.us_BBBB","timestamp":2,"from":"me@c.us","fromMe":true,"body":"maybe"}"#.into(),
                r#"{"id":"false_g@g.us_CCCC_a@c.us","timestamp":3,"from":"g@g.us","participant":"a@c.us","body":"yes","replyTo":{"id":"AAAA","participant":"b@c.us","body":"Coming?"}}"#.into(),
                r#"{"id":"false_g@g.us_DDDD_a@c.us","timestamp":4,"from":"g@g.us","participant":"a@c.us","body":"ok","replyTo":{"id":"BBBB","body":"maybe"}}"#.into(),
                r#"{"id":"false_g@g.us_EEEE_a@c.us","timestamp":5,"from":"g@g.us","participant":"a@c.us","body":"?","replyTo":{"id":"ZZZZ","body":"gone"}}"#.into(),
                r#"{"id":"false_g@g.us_FFFF_a@c.us","timestamp":6,"from":"g@g.us","participant":"a@c.us","body":"?","replyTo":{"body":"no id"}}"#.into(),
            ],
        );
        let page = SpikeChat::open(&dir).expect("opens").page(None, 6);
        let quoted = |pk: i64| {
            page[usize::try_from(6 - pk).expect("pk")]
                .reply
                .as_ref()
                .map(|r| r.pk)
        };
        assert_eq!(quoted(3), Some(Some(1)));
        assert_eq!(quoted(4), Some(Some(2)));
        assert_eq!(quoted(5), Some(None), "not in this chat");
        assert_eq!(quoted(6), Some(None), "no id");
    }

    #[test]
    fn a_quote_can_point_at_a_later_line() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                r#"{"id":"false_g@g.us_AAAA_a@c.us","timestamp":1,"body":"see below","replyTo":{"id":"BBBB","body":"later"}}"#.into(),
                r#"{"id":"false_g@g.us_BBBB_b@c.us","timestamp":2,"body":"later"}"#.into(),
            ],
        );
        let page = SpikeChat::open(&dir).expect("opens").page(None, 2);
        assert_eq!(page[1].reply.as_ref().and_then(|r| r.pk), Some(2));
    }

    #[test]
    fn a_repeated_bare_id_points_at_its_first_message() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                r#"{"id":"false_g@g.us_AAAA_a@c.us","timestamp":1,"body":"first"}"#.into(),
                r#"{"id":"true_g@g.us_AAAA","timestamp":2,"body":"same id"}"#.into(),
                r#"{"id":"false_g@g.us_CCCC_a@c.us","timestamp":3,"body":"?","replyTo":{"id":"AAAA"}}"#.into(),
            ],
        );
        let page = SpikeChat::open(&dir).expect("opens").page(None, 1);
        assert_eq!(page[0].reply.as_ref().and_then(|r| r.pk), Some(1));
    }

    #[test]
    fn a_quote_with_a_serialized_id_is_found_too() {
        let dir = fixture_dir();
        write_chat(
            &dir,
            &[
                r#"{"id":"false_g@g.us_AAAA_a@c.us","timestamp":1,"body":"first"}"#.into(),
                r#"{"id":"false_g@g.us_CCCC_a@c.us","timestamp":2,"body":"?","replyTo":{"id":"false_g@g.us_AAAA_a@c.us"}}"#.into(),
            ],
        );
        let page = SpikeChat::open(&dir).expect("opens").page(None, 1);
        assert_eq!(page[0].reply.as_ref().and_then(|r| r.pk), Some(1));
    }

    #[test]
    fn first_pk_with_timestamps_out_of_order_is_the_earliest_on_or_after() {
        let dir = fixture_dir();
        let lines: Vec<String> = [DAY_1 + 5 * DAY, DAY_1 + HOUR, DAY_1 + 2 * HOUR]
            .iter()
            .map(|&ts| text(ts, "a@c.us", "x"))
            .collect();
        write_chat(&dir, &lines);
        let chat = SpikeChat::open(&dir).expect("opens");
        // pk 1 was sent days later than pk 2, which is on the chosen day.
        assert_eq!(chat.first_pk_on_or_after(DAY_1), Some(2));
        assert_eq!(chat.first_pk_on_or_after(DAY_1 + DAY), Some(1));
    }

    #[test]
    fn around_the_newest_message_with_radius_zero_reaches_the_newest() {
        let (_, chat) = five();
        let window = chat.around(5, 0).expect("pk 5 exists");
        assert_eq!(
            (window.reached_oldest, window.reached_newest),
            (false, true)
        );
    }

    #[test]
    fn an_empty_chat_has_nothing_to_jump_to() {
        let dir = fixture_dir();
        write_chat(&dir, &[]);
        let chat = SpikeChat::open(&dir).expect("opens");
        assert_eq!(chat.info().message_count, 0);
        assert_eq!(chat.around(1, 5), Err(SpikeError::NoSuchMessage));
        assert!(chat.page_newer(0, 5).is_empty());
        assert_eq!(chat.first_pk_on_or_after(0), None);
    }

    #[test]
    fn the_slot_jumps_only_after_a_chat_is_set() {
        let slot = SpikeSlot::new();
        assert_eq!(
            slot.with_chat(|chat| chat.page_newer(0, 1)).err(),
            Some(SpikeError::NotOpened)
        );
        slot.set(five().1);
        let window = slot
            .with_chat(|chat| chat.around(2, 1))
            .expect("opened")
            .expect("pk 2 exists");
        assert_eq!(window.target.pk, 2);
        assert_eq!(
            slot.with_chat(|chat| chat.first_pk_on_or_after(0)),
            Ok(Some(1))
        );
    }

    /// The real 10k chat from `just fixtures`. Ignored by default, because
    /// the generated folder is git-ignored and CI doesn't generate it:
    /// `cargo test -p switchloft-bridge -- --ignored real_tenk`.
    #[test]
    #[ignore = "needs `just fixtures` first"]
    fn real_tenk_fixture_loads_with_every_media_file() {
        let dir =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/fixtures/generated/tenk");
        let started = std::time::Instant::now();
        let chat = SpikeChat::open(&dir).expect("run `just fixtures` first");
        let took = started.elapsed();
        assert_eq!(chat.info().message_count, 10_000);
        let all = (1..=20)
            .scan(None, |before, _| {
                let page = chat.page(*before, MAX_PAGE);
                *before = page.last().map(|m| m.pk);
                Some(page)
            })
            .flatten()
            .collect::<Vec<_>>();
        assert_eq!(all.len(), 10_000);
        let images = all.iter().filter(|m| m.kind == SpikeMessageKind::Image);
        let voices = all.iter().filter(|m| m.kind == SpikeMessageKind::Voice);
        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.join("manifest.json")).expect("manifest.json"),
        )
        .expect("JSON");
        let count = |kind: &str| manifest["counts"][kind].as_u64().expect("a count");
        assert_eq!(images.clone().count() as u64, count("image"));
        assert_eq!(voices.clone().count() as u64, count("voice"));
        assert!(
            images
                .clone()
                .all(|m| m.media_path.is_some() && m.width.is_some())
        );
        assert!(
            voices
                .clone()
                .all(|m| m.media_path.is_some() && m.duration_ms.is_some())
        );
        // P0-11: every quote points at an earlier message, and jumps work
        // anywhere in the chat.
        let replies = all
            .iter()
            .filter_map(|m| Some((m.pk, m.reply.as_ref()?.pk)));
        assert_eq!(replies.clone().count() as u64, count("replies"));
        assert!(
            replies
                .clone()
                .all(|(pk, quoted)| quoted.is_some_and(|q| q < pk)),
            "every quote resolves to an earlier message"
        );
        let oldest = chat.around(1, 0).expect("pk 1 exists").target;
        assert_eq!(chat.first_pk_on_or_after(oldest.ts), Some(1));
        let started = std::time::Instant::now();
        let window = chat.around(5_000, 50).expect("pk 5000 exists");
        let jump = started.elapsed();
        assert_eq!((window.older.len(), window.newer.len()), (50, 50));
        let started = std::time::Instant::now();
        let day = chat.first_pk_on_or_after(oldest.ts + 200 * 86_400);
        let date = started.elapsed();
        assert!(day.is_some());
        eprintln!("opened 10k messages in {took:?}");
        eprintln!("a jump window of 101 messages in {jump:?}, a date in {date:?}");
    }

    mod api {
        use super::*;
        use crate::api::InitConfig;
        use crate::api::spike::open_chat_with;
        use crate::runtime::BridgeState;

        fn block_on<F: std::future::Future>(future: F) -> F::Output {
            tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a test runtime")
                .block_on(future)
        }

        fn initialized() -> BridgeState {
            let state = BridgeState::new();
            state
                .init(InitConfig {
                    data_dir: String::new(),
                    locale: "en".into(),
                })
                .expect("init");
            state
        }

        #[test]
        fn open_chat_before_init_is_not_initialized() {
            let (dir, _) = five();
            let result = block_on(open_chat_with(
                &BridgeState::new(),
                &SpikeSlot::new(),
                dir.to_string_lossy().into_owned(),
            ));
            assert_eq!(result, Err(SpikeError::NotInitialized));
        }

        #[test]
        fn open_chat_loads_into_the_slot() {
            let state = initialized();
            let slot = SpikeSlot::new();
            let (dir, _) = five();
            let info = block_on(open_chat_with(
                &state,
                &slot,
                dir.to_string_lossy().into_owned(),
            ))
            .expect("opens");
            assert_eq!(info.message_count, 5);
            assert_eq!(pks(&slot.page(None, 2).expect("a page")), [5, 4]);
        }

        #[test]
        fn a_failed_open_keeps_the_previous_chat() {
            let state = initialized();
            let slot = SpikeSlot::new();
            slot.set(five().1);
            let result = block_on(open_chat_with(&state, &slot, "/no/such/folder".into()));
            assert_eq!(result, Err(SpikeError::FixtureMissing));
            assert_eq!(pks(&slot.page(None, 1).expect("a page")), [5]);
        }
    }
}
