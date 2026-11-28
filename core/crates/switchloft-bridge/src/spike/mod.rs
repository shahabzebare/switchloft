//! **Spike code (P0-10, #11).** Loads the generated fixture chat for
//! `api::spike` and pages through it. #73 removes this module.

mod ogg;

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use crate::api::spike::{SpikeChatInfo, SpikeError, SpikeMessageDto};

/// The most messages one page returns.
pub(crate) const MAX_PAGE: u32 = 500;

/// The fixture chat, loaded once. Messages are in file order, so the message
/// at index `i` has pk `i + 1`.
#[derive(Debug)]
pub(crate) struct SpikeChat {
    info: SpikeChatInfo,
    messages: Vec<SpikeMessageDto>,
}

impl SpikeChat {
    /// Reads `messages.jsonl` and `chat.json` in `dir`.
    pub(crate) fn open(_dir: &Path) -> Result<Self, SpikeError> {
        Err(SpikeError::FixtureMissing)
    }

    pub(crate) fn info(&self) -> SpikeChatInfo {
        self.info.clone()
    }

    /// Up to `limit` (at most [`MAX_PAGE`]) messages with a pk below
    /// `before_pk`, newest first.
    pub(crate) fn page(&self, _before_pk: Option<i64>, _limit: u32) -> Vec<SpikeMessageDto> {
        let _ = &self.messages;
        Vec::new()
    }
}

/// The chat `api::spike_page` serves. Opening another chat replaces it.
pub(crate) struct SpikeSlot(Mutex<Option<Arc<SpikeChat>>>);

pub(crate) static SLOT: SpikeSlot = SpikeSlot::new();

impl SpikeSlot {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new(None))
    }

    pub(crate) fn set(&self, chat: SpikeChat) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(chat));
    }

    pub(crate) fn page(
        &self,
        _before_pk: Option<i64>,
        _limit: u32,
    ) -> Result<Vec<SpikeMessageDto>, SpikeError> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::api::spike::{SpikeMessageKind, SpikeReplyDto};

    static FOLDERS: AtomicUsize = AtomicUsize::new(0);

    /// A fixtures tree like `tools/fixtures/`: returns `<root>/generated/tenk`.
    /// Each call gets its own folder (tests run as threads of one process).
    fn fixture_dir() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "switchloft-spike-{}-{}",
            std::process::id(),
            FOLDERS.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("generated/tenk");
        std::fs::create_dir_all(dir.join("media")).expect("media folder");
        std::fs::create_dir_all(root.join("voice")).expect("voice folder");
        dir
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
    fn five() -> (PathBuf, SpikeChat) {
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
                sender: "b@c.us".into(),
                body: "Coming?".into(),
                has_media: false,
            })
        );
        assert_eq!(
            page[0].reply,
            Some(SpikeReplyDto {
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
