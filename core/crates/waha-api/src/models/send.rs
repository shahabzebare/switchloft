//! Models of the send endpoints and message actions (spec M1-06; research
//! sending §2 and §5).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use waha_types::{ChatId, MessageId};

/// A media file to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileInput {
    /// The MIME type.
    pub mimetype: String,
    /// The file name.
    pub filename: Option<String>,
    /// Where the bytes come from.
    pub source: FileSource,
}

impl Serialize for FileInput {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}

/// A video file to send: a [`FileInput`] whose name is required.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFile {
    /// The MIME type.
    pub mimetype: String,
    /// The file name.
    pub filename: String,
    /// Where the bytes come from.
    pub source: FileSource,
}

impl Serialize for VideoFile {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_unit()
    }
}

/// Where the bytes of a file come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileSource {
    /// A link the WAHA server downloads.
    Url(String),
    /// The file itself, as base64.
    Data(String),
}

/// Who a message mentions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mention {
    /// Everyone in the group.
    All,
    /// One user.
    User(ChatId),
}

/// A text message to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendTextRequest {
    /// The chat to send to.
    pub chat: ChatId,
    /// The text.
    pub text: String,
    /// The message to quote.
    pub reply_to: Option<MessageId>,
    /// Who the text mentions.
    pub mentions: Vec<Mention>,
    /// Whether to add a link preview.
    pub link_preview: bool,
    /// Whether to upload a large preview image.
    pub link_preview_high_quality: bool,
    /// A pre-generated message id.
    pub id: Option<String>,
}

impl SendTextRequest {
    /// A plain text message.
    pub fn new(chat: ChatId, text: impl Into<String>) -> Self {
        Self {
            chat,
            text: text.into(),
            reply_to: None,
            mentions: Vec::new(),
            link_preview: false,
            link_preview_high_quality: false,
            id: None,
        }
    }
}

/// An image or a document to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendFileRequest {
    /// The chat to send to.
    pub chat: ChatId,
    /// The file.
    pub file: FileInput,
    /// The caption.
    pub caption: Option<String>,
    /// The message to quote.
    pub reply_to: Option<MessageId>,
    /// Who the caption mentions.
    pub mentions: Vec<Mention>,
}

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

/// A video to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendVideoRequest {
    /// The chat to send to.
    pub chat: ChatId,
    /// The video.
    pub file: VideoFile,
    /// Whether the server converts the file first.
    pub convert: bool,
    /// Whether to send a round video note.
    pub as_note: bool,
    /// The caption.
    pub caption: Option<String>,
    /// The message to quote.
    pub reply_to: Option<MessageId>,
    /// Who the caption mentions.
    pub mentions: Vec<Mention>,
}

impl SendVideoRequest {
    /// A video without a caption.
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

/// A voice note to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendVoiceRequest {
    /// The chat to send to.
    pub chat: ChatId,
    /// The recording.
    pub file: FileInput,
    /// Whether the server converts the file first.
    pub convert: bool,
    /// The message to quote.
    pub reply_to: Option<MessageId>,
}

impl SendVoiceRequest {
    /// A voice note.
    pub fn new(chat: ChatId, file: FileInput, convert: bool) -> Self {
        Self {
            chat,
            file,
            convert,
            reply_to: None,
        }
    }
}

/// The new text of a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditMessageRequest {
    /// The new text or caption.
    pub text: String,
    /// Who the text mentions.
    pub mentions: Vec<Mention>,
    /// Whether to add a link preview.
    pub link_preview: bool,
    /// Whether to upload a large preview image.
    pub link_preview_high_quality: bool,
}

impl EditMessageRequest {
    /// A plain new text.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            mentions: Vec::new(),
            link_preview: false,
            link_preview_high_quality: false,
        }
    }
}

/// What WAHA answers to a media send.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SendResult {
    /// The message id.
    #[serde(skip)]
    pub id: Option<String>,
    /// The whole body.
    #[serde(skip)]
    pub raw: Option<Value>,
}

/// A pre-generated message id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewMessageId {
    /// The bare id.
    pub id: String,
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
