//! What kind of message a WAHA message is (spec M3-04, R3).
//!
//! WAHA's messages have no `type` field (research receiving §4.2). [`infer`]
//! reads the kind from the message's shape, in this order:
//!
//! 1. `hasMedia` with `media.mimetype`: `image/*`, `video/*`, `audio/ogg`
//!    with Opus for a voice note, any other `audio/*`, and a document for
//!    every other type;
//! 2. `location`;
//! 3. `vCards`;
//! 4. the engine's `_data`.
//!
//! What is left is text when it has a body, and [`MessageKind::Unknown`]
//! otherwise. Nothing here fails.
//!
//! **`_data`.** It is engine-specific and unstable. Only markers that
//! `docs/research/` documents are read, and it documents none for kinds yet.
//! Stickers, system messages and mentioned ids need real captures (#207), so
//! their markers come with #210. Until then a received sticker is whatever its
//! mimetype says.

use serde_json::Value;
use waha_types::{ChatId, Engine, WaMedia, WaMessage};

/// What a message is. Stored in `messages.kind` as [`MessageKind::as_str`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageKind {
    /// Text without media.
    Text,
    /// An image: `image/*`.
    Image,
    /// A video: `video/*`.
    Video,
    /// A voice note: `audio/ogg` with Opus.
    Voice,
    /// Any other audio.
    Audio,
    /// A file of any other type.
    Document,
    /// A sticker. Nothing infers it yet: see the module docs.
    Sticker,
    /// A shared location, kept as sent in `extra_json`.
    Location,
    /// Shared contacts, kept as sent in `extra_json`.
    VCard,
    /// A poll. Detected by #79.
    Poll,
    /// A line the app writes itself, such as a member who joined a group.
    System,
    /// A shape this build doesn't know.
    Unknown,
}

impl MessageKind {
    /// Every kind.
    pub const ALL: [Self; 12] = [
        Self::Text,
        Self::Image,
        Self::Video,
        Self::Voice,
        Self::Audio,
        Self::Document,
        Self::Sticker,
        Self::Location,
        Self::VCard,
        Self::Poll,
        Self::System,
        Self::Unknown,
    ];

    /// The stored text.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Image => "image",
            Self::Video => "video",
            Self::Voice => "voice",
            Self::Audio => "audio",
            Self::Document => "document",
            Self::Sticker => "sticker",
            Self::Location => "location",
            Self::VCard => "vcard",
            Self::Poll => "poll",
            Self::System => "system",
            Self::Unknown => "unknown",
        }
    }

    /// The kind for stored text. Text this build doesn't know gives
    /// [`MessageKind::Unknown`].
    pub fn from_stored(text: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == text)
            .unwrap_or(Self::Unknown)
    }
}

/// The kind of `message`, which `engine` sent. See the module docs.
pub fn infer(engine: Engine, message: &WaMessage) -> MessageKind {
    if message.has_media
        && let Some(kind) = message.media.as_ref().and_then(media_kind)
    {
        return kind;
    }
    if message.location.is_some() {
        return MessageKind::Location;
    }
    if message
        .v_cards
        .as_ref()
        .is_some_and(|cards| !cards.is_empty())
    {
        return MessageKind::VCard;
    }
    if let Some(kind) = engine_kind(engine, &message.data) {
        return kind;
    }
    let has_text = message.body.as_ref().is_some_and(|body| !body.is_empty());
    if has_text && !message.has_media {
        MessageKind::Text
    } else {
        MessageKind::Unknown
    }
}

/// The kind a media's mimetype names: its type, before any parameter, in any
/// case. `None` without a `type/subtype`.
pub(crate) fn media_kind(media: &WaMedia) -> Option<MessageKind> {
    let mut parts = media.mimetype.as_deref()?.split(';');
    let essence = parts.next()?.trim().to_ascii_lowercase();
    let (top, _) = essence.split_once('/')?;
    Some(match top {
        "image" => MessageKind::Image,
        "video" => MessageKind::Video,
        "audio" if essence == "audio/ogg" && is_opus(parts) => MessageKind::Voice,
        "audio" => MessageKind::Audio,
        "" => return None,
        _ => MessageKind::Document,
    })
}

/// Whether the mimetype's parameters name the Opus codec:
/// `codecs=opus`, quoted or not, in any case.
fn is_opus<'a>(mut parameters: impl Iterator<Item = &'a str>) -> bool {
    parameters.any(|parameter| {
        parameter.split_once('=').is_some_and(|(name, value)| {
            name.trim().eq_ignore_ascii_case("codecs")
                && value
                    .trim()
                    .trim_matches('"')
                    .split(',')
                    .any(|codec| codec.trim().eq_ignore_ascii_case("opus"))
        })
    })
}

/// The kind an engine's `_data` marks. None is read yet: see the module
/// docs. #210 adds one adapter per engine here, for the markers the real
/// captures show.
fn engine_kind(_engine: Engine, _data: &Value) -> Option<MessageKind> {
    None
}

/// The ids a message of `engine` mentions, as its `_data` lists them, for
/// unread mentions (spec M3-07, R4). WAHA's message has no `mentionedIds`
/// of its own (research receiving §4.2), and neither `docs/research/` nor
/// the #64 fixtures show where any engine puts them in `_data`: none is
/// read yet, and the body's `@number` is all there is. #210 adds one adapter
/// per engine here, for the path the real captures show.
pub fn mentioned_ids(_engine: Engine, _data: &Value) -> Vec<ChatId> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ENGINES: [Engine; 5] = [
        Engine::Webjs,
        Engine::Wpp,
        Engine::Noweb,
        Engine::Gows,
        Engine::Unknown,
    ];

    fn message(fields: Value) -> WaMessage {
        let mut message = json!({ "id": "false_1@c.us_AAAA", "timestamp": 1, "_data": {} });
        let object = message.as_object_mut().expect("an object");
        for (name, value) in fields.as_object().expect("an object") {
            object.insert(name.clone(), value.clone());
        }
        serde_json::from_value(message).expect("decodes")
    }

    fn kind_of(fields: Value) -> MessageKind {
        let message = message(fields);
        let kinds: Vec<_> = ENGINES
            .into_iter()
            .map(|engine| infer(engine, &message))
            .collect();
        assert!(
            kinds.windows(2).all(|pair| pair[0] == pair[1]),
            "every engine reads documented fields the same way: {kinds:?}"
        );
        kinds[0]
    }

    fn with_media(mimetype: Value) -> Value {
        json!({ "hasMedia": true, "media": { "url": null, "mimetype": mimetype } })
    }

    /// R3: `hasMedia` with `media.mimetype` comes first, by the type before
    /// any parameter, in any case. A voice note is `audio/ogg` with Opus
    /// (design notes); other audio is audio.
    #[test]
    fn media_kinds_come_from_the_mimetype() {
        for (mimetype, expected) in [
            ("image/jpeg", MessageKind::Image),
            ("image/webp", MessageKind::Image),
            ("IMAGE/PNG", MessageKind::Image),
            ("video/mp4", MessageKind::Video),
            ("audio/ogg; codecs=opus", MessageKind::Voice),
            ("audio/ogg;codecs=\"opus\"", MessageKind::Voice),
            ("Audio/OGG; Codecs=OPUS", MessageKind::Voice),
            ("audio/ogg", MessageKind::Audio),
            ("audio/ogg; codecs=vorbis", MessageKind::Audio),
            ("audio/mpeg", MessageKind::Audio),
            ("audio/mp4; codecs=opus", MessageKind::Audio),
            ("application/pdf", MessageKind::Document),
            ("text/plain", MessageKind::Document),
        ] {
            assert_eq!(kind_of(with_media(json!(mimetype))), expected, "{mimetype}");
        }
    }

    /// R3: media whose type isn't known is no kind of media: not even a
    /// caption makes it text.
    #[test]
    fn media_without_a_usable_mimetype_is_unknown() {
        for media in [
            json!({ "hasMedia": true, "media": null, "body": "a caption" }),
            json!({ "hasMedia": true, "body": "a caption" }),
            json!({ "hasMedia": true, "media": { "url": "u", "mimetype": null } }),
            json!({ "hasMedia": true, "media": { "url": "u", "mimetype": "" } }),
            json!({ "hasMedia": true, "media": { "url": "u", "mimetype": "jpeg" } }),
            json!({ "hasMedia": true, "media": { "url": 5 }, "body": "the media didn't decode" }),
        ] {
            assert_eq!(kind_of(media.clone()), MessageKind::Unknown, "{media}");
        }
    }

    /// R3: `media` counts only with `hasMedia`.
    #[test]
    fn media_without_has_media_is_read_as_the_rest() {
        let fields = json!({
            "hasMedia": false, "body": "Hi",
            "media": { "url": "u", "mimetype": "image/jpeg" },
        });
        assert_eq!(kind_of(fields), MessageKind::Text);
    }

    /// R3: the order is media, location, vCards. Location and vCards stay as
    /// sent, for #79.
    #[test]
    fn location_and_vcards_come_after_media_in_that_order() {
        let location = json!({ "latitude": "1.5", "longitude": "2.5" });
        let cards = json!(["BEGIN:VCARD\nEND:VCARD"]);
        let mut both = with_media(json!("image/jpeg"));
        both["location"] = location.clone();
        both["vCards"] = cards.clone();
        assert_eq!(kind_of(both), MessageKind::Image);
        let no_media = json!({ "location": location, "vCards": cards });
        assert_eq!(kind_of(no_media), MessageKind::Location);
        assert_eq!(kind_of(json!({ "vCards": cards })), MessageKind::VCard);
        assert_eq!(
            kind_of(json!({ "vCards": [], "body": "Hi" })),
            MessageKind::Text,
            "an empty list holds no contact"
        );
    }

    /// R3: text needs a body. Anything else is unknown, never an error.
    #[test]
    fn what_is_left_is_text_with_a_body_and_unknown_without() {
        assert_eq!(kind_of(json!({ "body": "Hi there!" })), MessageKind::Text);
        assert_eq!(
            kind_of(json!({ "body": "*bold* _italic_" })),
            MessageKind::Text
        );
        for fields in [
            json!({ "body": "" }),
            json!({ "body": null }),
            json!({}),
            json!({ "location": "not an object" }),
        ] {
            assert_eq!(kind_of(fields.clone()), MessageKind::Unknown, "{fields}");
        }
    }

    /// R3: no `_data` marker is documented, so none is read. A guess would
    /// file a message under the wrong kind for good.
    #[test]
    fn undocumented_data_markers_are_not_read() {
        for data in [
            json!({ "type": "sticker" }),
            json!({ "type": "poll_creation" }),
            json!({ "Info": { "Type": "media", "MediaType": "sticker" } }),
            json!({ "message": { "stickerMessage": {} } }),
            json!({ "isSticker": true, "subtype": "group_join" }),
        ] {
            assert_eq!(
                kind_of(json!({ "_data": data.clone() })),
                MessageKind::Unknown,
                "{data}"
            );
        }
    }

    /// Spec M3-07, R4: no engine's `_data` path for mentioned ids is
    /// documented, so none is read: a guess would count mentions that aren't
    /// there, or read another field's ids. The body's `@number` still
    /// counts (see `unread`).
    #[test]
    fn undocumented_mentioned_ids_are_not_read() {
        let me = "11111111111@c.us";
        for data in [
            json!({ "mentionedIds": [me] }),
            json!({ "mentionedJidList": [me] }),
            json!({ "Message": { "extendedTextMessage": { "contextInfo": { "mentionedJID": [me] } } } }),
            json!({ "message": { "extendedTextMessage": { "contextInfo": { "mentionedJid": [me] } } } }),
        ] {
            for engine in ENGINES {
                assert_eq!(mentioned_ids(engine, &data), [], "{engine:?}: {data}");
            }
        }
    }

    #[test]
    fn every_kind_round_trips_its_stored_text() {
        for kind in MessageKind::ALL {
            assert_eq!(MessageKind::from_stored(kind.as_str()), kind);
        }
        assert_eq!(MessageKind::from_stored("hologram"), MessageKind::Unknown);
        assert_eq!(MessageKind::from_stored("Text"), MessageKind::Unknown);
    }
}
