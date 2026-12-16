//! Models of the send endpoints and message actions (spec M1-06; research
//! sending §2 and §5).
//!
//! Optional fields that aren't set are left out of the JSON. Chat and message
//! ids are written in their canonical form, so `@s.whatsapp.net` is never sent
//! (research sending §2.2).
//!
//! **Privacy:** every request and [`SendResult`] hold phone numbers or message
//! text, and `Debug` prints them. Never log them at `info` or above.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use waha_types::{ChatId, Field, MessageId, Model, Shape, WireType, wire_leaf, wire_model};

/// A media file to send: WAHA's `file` object (research sending §2.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileInput {
    /// The MIME type, for example `image/jpeg`.
    pub mimetype: String,
    /// The file name. WAHA's schema requires one for a voice note sent as
    /// [`FileSource::Data`], and has none for a voice note sent as
    /// [`FileSource::Url`]. For images and documents it is optional.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
    /// Where the bytes come from.
    #[serde(flatten)]
    pub source: FileSource,
}

impl WireType for FileInput {
    fn shape() -> Shape {
        file_shape("FileInput", Field::new::<Option<String>>("filename"))
    }
}

/// A video file to send: WAHA's `file` object with the file name that
/// `/api/sendVideo` requires (research sending §2.4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VideoFile {
    /// The MIME type, for example `video/mp4`.
    pub mimetype: String,
    /// The file name.
    pub filename: String,
    /// Where the bytes come from.
    #[serde(flatten)]
    pub source: FileSource,
}

impl WireType for VideoFile {
    fn shape() -> Shape {
        file_shape("VideoFile", Field::new::<String>("filename"))
    }
}

/// A file has one of the two [`FileSource`]s.
fn file_shape(name: &'static str, filename: Field) -> Shape {
    let from = |source| Model {
        name,
        fields: vec![
            Field::new::<String>("mimetype"),
            filename.clone(),
            Field::new::<String>(source),
        ],
        decoded: None,
    };
    Shape::OneOf(vec![from("url"), from("data")])
}

/// Where the bytes of a file come from.
///
/// `Debug` prints only the length: the bytes are message content, and a link
/// can carry a signature.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FileSource {
    /// A link. The WAHA **server** downloads it, so it must be reachable from
    /// there; a local file has to go as [`FileSource::Data`].
    Url(String),
    /// The whole file as base64, about a third larger than the file. #92 adds
    /// a streaming encoder with progress.
    Data(String),
}

impl fmt::Debug for FileSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (name, text) = match self {
            FileSource::Url(url) => ("Url", url),
            FileSource::Data(data) => ("Data", data),
        };
        write!(f, "{name}(<{} bytes>)", text.len())
    }
}

/// Who a message mentions (research sending §5.1). The text must also hold
/// `@<number>` for each mentioned user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mention {
    /// `all`: everyone in the group.
    All,
    /// One user, by `@c.us` or `@lid` id.
    User(ChatId),
}

impl Serialize for Mention {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Mention::All => serializer.serialize_str("all"),
            Mention::User(user) => serializer.collect_str(user),
        }
    }
}

wire_leaf!(Mention);

/// A text message for [`WahaClient::send_text`](crate::WahaClient::send_text).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendTextRequest {
    /// The chat to send to.
    #[serde(rename = "chatId", serialize_with = "chat_id")]
    pub chat: ChatId,
    /// The text.
    pub text: String,
    /// The message to quote.
    #[serde(
        rename = "reply_to",
        skip_serializing_if = "Option::is_none",
        serialize_with = "message_id"
    )]
    pub reply_to: Option<MessageId>,
    /// Who the text mentions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
    /// Whether the server adds a link preview.
    pub link_preview: bool,
    /// Whether the preview image is uploaded in high quality, which takes the
    /// server an extra upload.
    pub link_preview_high_quality: bool,
    /// A pre-generated id from
    /// [`WahaClient::new_message_id`](crate::WahaClient::new_message_id), for
    /// servers from 2026.4.3 on. Media requests have no such field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

wire_model!(request SendTextRequest {
    chat = "chatId", text, reply_to = "reply_to", link_preview, link_preview_high_quality, id,
} sometimes { mentions });

impl SendTextRequest {
    /// A text message with WAHA's defaults: a link preview, not in high
    /// quality.
    pub fn new(chat: ChatId, text: impl Into<String>) -> Self {
        Self {
            chat,
            text: text.into(),
            reply_to: None,
            mentions: Vec::new(),
            link_preview: true,
            link_preview_high_quality: false,
            id: None,
        }
    }
}

/// An image for [`WahaClient::send_image`](crate::WahaClient::send_image), or
/// a document for [`WahaClient::send_file`](crate::WahaClient::send_file).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendFileRequest {
    /// The chat to send to.
    #[serde(rename = "chatId", serialize_with = "chat_id")]
    pub chat: ChatId,
    /// The file. WAHA never converts images; JPEG works best (research
    /// sending §6).
    pub file: FileInput,
    /// The caption.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// The message to quote.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "message_id")]
    pub reply_to: Option<MessageId>,
    /// Who the caption mentions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
}

wire_model!(request SendFileRequest {
    chat = "chatId", file, caption, reply_to = "reply_to",
} sometimes { mentions });

impl SendFileRequest {
    /// A file without a caption.
    pub fn new(chat: ChatId, file: FileInput) -> Self {
        Self {
            chat,
            file,
            caption: None,
            reply_to: None,
            mentions: Vec::new(),
        }
    }
}

/// A video for [`WahaClient::send_video`](crate::WahaClient::send_video).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendVideoRequest {
    /// The chat to send to.
    #[serde(rename = "chatId", serialize_with = "chat_id")]
    pub chat: ChatId,
    /// The video.
    pub file: VideoFile,
    /// Whether the server converts the file to MP4 (libx264) first.
    pub convert: bool,
    /// Whether to send it as a round video note.
    #[serde(rename = "asNote", skip_serializing_if = "std::ops::Not::not")]
    pub as_note: bool,
    /// The caption.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
    /// The message to quote.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "message_id")]
    pub reply_to: Option<MessageId>,
    /// Who the caption mentions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
}

wire_model!(request SendVideoRequest {
    chat = "chatId", file, convert, caption, reply_to = "reply_to",
} sometimes { as_note, mentions });

impl SendVideoRequest {
    /// A normal video without a caption.
    pub fn new(chat: ChatId, file: VideoFile, convert: bool) -> Self {
        Self {
            chat,
            file,
            convert,
            as_note: false,
            caption: None,
            reply_to: None,
            mentions: Vec::new(),
        }
    }
}

/// A voice note for [`WahaClient::send_voice`](crate::WahaClient::send_voice).
/// It can't mention anyone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SendVoiceRequest {
    /// The chat to send to.
    #[serde(rename = "chatId", serialize_with = "chat_id")]
    pub chat: ChatId,
    /// The recording. See [`FileInput::filename`] for when it needs a name.
    pub file: FileInput,
    /// Whether the server converts the file to Opus in Ogg first.
    pub convert: bool,
    /// The message to quote.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "message_id")]
    pub reply_to: Option<MessageId>,
}

wire_model!(request SendVoiceRequest { chat = "chatId", file, convert, reply_to = "reply_to" });

impl SendVoiceRequest {
    /// A voice note that quotes nothing.
    pub fn new(chat: ChatId, file: FileInput, convert: bool) -> Self {
        Self {
            chat,
            file,
            convert,
            reply_to: None,
        }
    }
}

/// The new text for [`WahaClient::edit_message`](crate::WahaClient::edit_message).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditMessageRequest {
    /// The new text, or the new caption of a media message.
    pub text: String,
    /// Who the text mentions.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<Mention>,
    /// Whether the server adds a link preview.
    pub link_preview: bool,
    /// Whether the preview image is uploaded in high quality.
    pub link_preview_high_quality: bool,
}

wire_model!(request EditMessageRequest {
    text, link_preview, link_preview_high_quality,
} sometimes { mentions });

impl EditMessageRequest {
    /// A new text with WAHA's defaults: a link preview, not in high quality.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            mentions: Vec::new(),
            link_preview: true,
            link_preview_high_quality: false,
        }
    }
}

/// Which messages [`WahaClient::send_seen`](crate::WahaClient::send_seen)
/// marks as read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeenMessages<'a> {
    /// The chat's unread messages, which WAHA picks itself, within limits its
    /// docs leave unclear (research sending §11, item 13).
    AllUnread,
    /// Only these messages. With an empty list nothing is marked.
    Only(&'a [MessageId]),
}

/// What WAHA answers to a media send. The body has no documented shape and is
/// empty on some endpoints (research sending §3.1), so a success may carry no
/// id: the `message.any` event then tells which message was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendResult {
    /// The body's `id`, when it is a string.
    pub id: Option<String>,
    /// The whole body. `None` when it is empty or `null`.
    pub raw: Option<Value>,
}

wire_leaf!(SendResult);

impl<'de> Deserialize<'de> for SendResult {
    /// Any JSON decodes: the message is already sent, so an odd body must not
    /// look like a failure.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = Option::<Value>::deserialize(deserializer)?;
        let id = raw
            .as_ref()
            .and_then(|body| body.get("id"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        Ok(Self { id, raw })
    }
}

/// A pre-generated message id, for [`SendTextRequest::id`].
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewMessageId {
    /// The bare id, without a chat.
    pub id: String,
}

wire_model!(response NewMessageId { id });

/// Writes a chat id in its wire form.
pub(crate) fn chat_id<S: Serializer>(chat: &ChatId, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_str(chat)
}

/// Writes a message id in its canonical form.
fn message_id<S: Serializer>(id: &Option<MessageId>, serializer: S) -> Result<S::Ok, S::Error> {
    id.as_ref()
        .map(MessageId::canonical_string)
        .serialize(serializer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file(source: FileSource) -> FileInput {
        FileInput {
            mimetype: "image/jpeg".to_owned(),
            filename: Some("photo.jpg".to_owned()),
            source,
        }
    }

    /// R3, with the two examples of research sending §2.4.
    #[test]
    fn file_input_serializes_to_url_or_data() {
        let url = file(FileSource::Url("https://example.com/photo.jpg".to_owned()));
        assert_eq!(
            serde_json::to_value(url).expect("serializes"),
            json!({
                "mimetype": "image/jpeg",
                "filename": "photo.jpg",
                "url": "https://example.com/photo.jpg"
            })
        );
        let data = file(FileSource::Data("/9j/4AAQ".to_owned()));
        assert_eq!(
            serde_json::to_value(data).expect("serializes"),
            json!({ "mimetype": "image/jpeg", "filename": "photo.jpg", "data": "/9j/4AAQ" })
        );
    }

    /// A voice file sent by URL has no `filename` in WAHA's schema (research
    /// sending §2.4), so a missing name must not become `null`.
    #[test]
    fn file_input_without_a_name_omits_the_field() {
        let voice = FileInput {
            mimetype: "audio/ogg; codecs=opus".to_owned(),
            filename: None,
            source: FileSource::Url("https://example.com/x.opus".to_owned()),
        };
        assert_eq!(
            serde_json::to_value(voice).expect("serializes"),
            json!({ "mimetype": "audio/ogg; codecs=opus", "url": "https://example.com/x.opus" })
        );
    }

    /// The file's bytes are message content, and a link can carry a
    /// signature: neither may reach a log through `Debug`.
    #[test]
    fn file_debug_shows_only_the_length_of_the_source() {
        let data = format!("{:?}", file(FileSource::Data("c2VjcmV0".to_owned())));
        assert!(!data.contains("c2VjcmV0"), "{data}");
        assert!(data.contains("Data(<8 bytes>)"), "{data}");
        let link = "https://bucket.example.com/a.jpg?X-Amz-Signature=abc";
        let url = format!("{:?}", file(FileSource::Url(link.to_owned())));
        assert!(!url.contains("X-Amz-Signature"), "{url}");
        assert!(url.contains("Url(<52 bytes>)"), "{url}");
    }

    /// R1: WAHA previews links unless told not to, in low quality (research
    /// sending §3.1 and §3.2).
    #[test]
    fn new_text_and_edit_requests_use_wahas_preview_defaults() {
        let chat = ChatId::parse("123@c.us").expect("chat id parses");
        let text = SendTextRequest::new(chat, "hi");
        assert!(text.link_preview && !text.link_preview_high_quality);
        let edit = EditMessageRequest::new("hi");
        assert!(edit.link_preview && !edit.link_preview_high_quality);
    }

    fn result(body: Value) -> SendResult {
        serde_json::from_value(body.clone())
            .unwrap_or_else(|err| panic!("{body} should decode: {err}"))
    }

    /// R2: the body is untyped (research sending §3.1, §11.11), so `id` is
    /// read only when it is a string and everything else stays in `raw`.
    #[test]
    fn send_result_decodes_any_json_body() {
        let with_id = json!({ "id": "true_1@c.us_AAAA", "_data": { "x": 1 } });
        assert_eq!(
            result(with_id.clone()),
            SendResult {
                id: Some("true_1@c.us_AAAA".to_owned()),
                raw: Some(with_id),
            }
        );
        for body in [
            json!({}),
            json!({ "id": null }),
            json!({ "id": { "_serialized": "true_1@c.us_AAAA" } }),
            json!({ "key": { "id": "AAAA" } }),
            json!([]),
            json!(true),
        ] {
            assert_eq!(
                result(body.clone()),
                SendResult {
                    id: None,
                    raw: Some(body),
                }
            );
        }
        // The client reads an empty body as `null`.
        assert_eq!(
            result(Value::Null),
            SendResult {
                id: None,
                raw: None
            }
        );
    }
}
