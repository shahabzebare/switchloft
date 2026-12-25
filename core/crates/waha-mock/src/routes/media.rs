//! Media files (spec M3-02, R2): `downloadMedia=true` creates a file under
//! `/api/files/`, which expires after the files lifetime on the mock clock,
//! like WAHA's `WHATSAPP_FILES_LIFETIME`.
//!
//! The bytes are stand-ins: a small rendered JPEG for `image/jpeg`, and a
//! short text otherwise. The 10k chat's generated files aren't served from disk.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use axum::body::Bytes;
use axum::extract::{Request, State as Shared};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use tokio::sync::OnceCell;

use crate::fixtures::images::{ImageSpec, render};
use crate::state::State;

/// The `Content-Type` for bytes of unknown type.
pub(crate) const OCTET_STREAM: &str = "application/octet-stream";

/// The files `/api/files/{name}` serves: name → (mimetype, created at in ms).
pub(crate) struct FileRegistry {
    /// 0 means files never expire.
    lifetime_ms: i64,
    files: Mutex<HashMap<String, (String, i64)>>,
}

impl FileRegistry {
    pub(crate) fn new(lifetime_ms: i64) -> Self {
        Self {
            lifetime_ms,
            files: Mutex::new(HashMap::new()),
        }
    }

    /// Creates `name`, or re-creates it with a fresh lifetime.
    pub(crate) fn create(&self, name: &str, mimetype: &str, now_ms: i64) {
        self.files
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_owned(), (mimetype.to_owned(), now_ms));
    }

    /// The file's mimetype while it exists at `now_ms`.
    pub(crate) fn get(&self, name: &str, now_ms: i64) -> Option<String> {
        let files = self.files.lock().unwrap_or_else(PoisonError::into_inner);
        let (mimetype, created_ms) = files.get(name)?;
        let alive = self.lifetime_ms == 0 || now_ms.saturating_sub(*created_ms) < self.lifetime_ms;
        alive.then(|| mimetype.clone())
    }
}

/// The JPEG that image files and the foreign origin serve, rendered once on
/// a blocking thread and then shared, and the sizes tests gave some files.
pub(crate) struct Placeholder {
    jpeg: OnceCell<Bytes>,
    /// File name → its size in bytes ([`crate::MockHandle::set_file_size`]).
    sizes: Mutex<HashMap<String, usize>>,
}

impl Placeholder {
    pub(crate) fn new() -> Self {
        Self {
            jpeg: OnceCell::new(),
            sizes: Mutex::new(HashMap::new()),
        }
    }

    /// Gives the file `name` this many bytes from now on.
    pub(crate) fn set_size(&self, name: &str, bytes: usize) {
        self.sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_owned(), bytes);
    }

    /// `bytes` bytes of the name, repeated, when the file has a size set.
    fn sized(&self, name: &str) -> Option<Bytes> {
        let size = *self
            .sizes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(name)?;
        let pattern = name.as_bytes();
        let bytes = if pattern.is_empty() {
            vec![0; size]
        } else {
            pattern.iter().copied().cycle().take(size).collect()
        };
        Some(Bytes::from(bytes))
    }

    pub(crate) async fn jpeg(&self) -> Result<Bytes, String> {
        self.jpeg
            .get_or_try_init(|| async {
                let spec = ImageSpec {
                    width: 64,
                    height: 64,
                    variant: 0x3A6E_F11E,
                };
                match tokio::task::spawn_blocking(move || render(spec)).await {
                    Ok(Ok(bytes)) => Ok(Bytes::from(bytes)),
                    Ok(Err(error)) => Err(error.to_string()),
                    Err(error) => Err(error.to_string()),
                }
            })
            .await
            .cloned()
    }

    /// The bytes for a file called `name` of type `mimetype`: as many as
    /// [`Placeholder::set_size`] gave it, else a stand-in by its type.
    pub(crate) async fn bytes_for(&self, name: &str, mimetype: &str) -> Result<Bytes, String> {
        if let Some(bytes) = self.sized(name) {
            return Ok(bytes);
        }
        let lower = mimetype.to_ascii_lowercase();
        if lower.starts_with("image/jpeg") {
            self.jpeg().await
        } else {
            Ok(Bytes::from(format!("waha-mock placeholder for {name}\n")))
        }
    }
}

/// A 200 with `bytes` and the given `Content-Type`.
pub(crate) fn file_response(mimetype: &str, bytes: Bytes) -> Response {
    let content_type =
        HeaderValue::from_str(mimetype).unwrap_or(HeaderValue::from_static(OCTET_STREAM));
    ([(CONTENT_TYPE, content_type)], bytes).into_response()
}

/// A stored message as a client sees it, applying `downloadMedia`:
/// - `false`: `media.url` and `media.error` are null;
/// - a stored `error` (the download failed): `url` is null, `error` stays;
/// - a stored path: the media origin goes in front, and the file is created
///   (again) at `now_ms`;
/// - a full URL stays as it is, and creates the file if it's on this mock.
pub(crate) fn present(message: &Value, download: bool, state: &State, now_ms: i64) -> Value {
    let mut message = message.clone();
    let Some(media) = message.get_mut("media").filter(|media| media.is_object()) else {
        return message;
    };
    if !download {
        media["url"] = Value::Null;
        media["error"] = Value::Null;
        return message;
    }
    if !media.get("error").is_none_or(Value::is_null) {
        media["url"] = Value::Null;
        return message;
    }
    let Some(url) = media.get("url").and_then(Value::as_str).map(str::to_owned) else {
        return message;
    };
    if let Some(name) = state.file_name(&url) {
        let mimetype = media
            .get("mimetype")
            .and_then(Value::as_str)
            .unwrap_or(OCTET_STREAM);
        state.files.create(&name, mimetype, now_ms);
    }
    if url.starts_with('/') {
        media["url"] = json!(format!("{}{url}", state.media_origin));
    }
    message
}

/// `GET /api/files/{name}`: the file while it exists, else 404. The name is
/// looked up percent-decoded, like the names `State::file_name` stores. The
/// key check comes from the `/api` router.
pub(crate) async fn file(Shared(state): Shared<Arc<State>>, request: Request) -> Response {
    let path = request.uri().path();
    let name = crate::percent::decode(
        path.strip_prefix("/api/files/")
            .or_else(|| path.strip_prefix("/files/"))
            .unwrap_or_default(),
    );
    let Some(mimetype) = state.files.get(&name, state.now_ms()) else {
        return super::error(StatusCode::NOT_FOUND, "File not found");
    };
    match state.placeholder.bytes_for(&name, &mimetype).await {
        Ok(bytes) => file_response(&mimetype, bytes),
        Err(error) => super::error(StatusCode::INTERNAL_SERVER_ERROR, &error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MockConfig;

    #[test]
    fn a_file_expires_at_exactly_the_lifetime() {
        let files = FileRegistry::new(180_000);
        files.create("default/A.jpg", "image/jpeg", 1_000);
        assert_eq!(
            files.get("default/A.jpg", 1_000 + 179_999).as_deref(),
            Some("image/jpeg")
        );
        assert_eq!(files.get("default/A.jpg", 1_000 + 180_000), None);
        assert_eq!(files.get("default/B.jpg", 1_000), None, "never created");
    }

    #[test]
    fn creating_again_restarts_the_lifetime() {
        let files = FileRegistry::new(10);
        files.create("a", "image/jpeg", 0);
        assert_eq!(files.get("a", 10), None);
        files.create("a", "image/jpeg", 10);
        assert!(files.get("a", 19).is_some());
    }

    #[test]
    fn lifetime_zero_never_expires() {
        let files = FileRegistry::new(0);
        files.create("a", "application/pdf", 0);
        assert_eq!(files.get("a", i64::MAX).as_deref(), Some("application/pdf"));
    }

    fn state() -> State {
        State::new(
            &MockConfig::default(),
            "http://127.0.0.1:9".to_owned(),
            None,
        )
        .0
    }

    #[test]
    fn media_paths_get_the_media_origin_and_full_urls_stay() {
        let state = state();
        let stored =
            json!({ "media": { "url": "/api/files/default/A.jpg", "mimetype": "image/jpeg" } });
        let shown = present(&stored, true, &state, 0);
        assert_eq!(
            shown["media"]["url"],
            "http://127.0.0.1:9/api/files/default/A.jpg"
        );
        assert!(state.files.get("default/A.jpg", 0).is_some(), "created");
        let full = json!({ "media": { "url": "https://cdn.example/a.jpg" } });
        assert_eq!(
            present(&full, true, &state, 0)["media"]["url"],
            "https://cdn.example/a.jpg"
        );
    }

    #[test]
    fn without_download_media_the_url_and_error_are_null() {
        let state = state();
        let stored = json!({
            "hasMedia": true,
            "media": { "url": "/api/files/default/B.jpg", "mimetype": "image/jpeg", "error": { "message": "x" } }
        });
        let shown = present(&stored, false, &state, 0);
        assert_eq!(shown["media"]["url"], Value::Null);
        assert_eq!(shown["media"]["error"], Value::Null);
        assert_eq!(shown["media"]["mimetype"], "image/jpeg");
        assert_eq!(shown["hasMedia"], true);
        assert!(state.files.get("default/B.jpg", 0).is_none(), "not created");
    }

    #[test]
    fn a_failed_download_keeps_its_error_and_has_no_url() {
        let state = state();
        let stored =
            json!({ "media": { "url": "/api/files/default/C.mp4", "error": { "message": "x" } } });
        let shown = present(&stored, true, &state, 0);
        assert_eq!(shown["media"]["url"], Value::Null);
        assert_eq!(shown["media"]["error"]["message"], "x");
        assert!(state.files.get("default/C.mp4", 0).is_none());
    }

    #[test]
    fn messages_without_media_are_unchanged() {
        let stored = json!({ "hasMedia": false, "media": null });
        assert_eq!(present(&stored, true, &state(), 0), stored);
    }

    /// Spec M3-12, AC5: a file can have a given size, of its name repeated,
    /// whatever its type; others keep their stand-ins.
    #[tokio::test]
    async fn a_file_with_a_size_has_that_many_bytes() {
        let placeholder = Placeholder::new();
        placeholder.set_size("default/big.pdf", 6 * 1024 * 1024 + 3);
        placeholder.set_size("default/empty.jpg", 0);
        let big = placeholder
            .bytes_for("default/big.pdf", "application/pdf")
            .await
            .expect("bytes");
        assert_eq!(big.len(), 6 * 1024 * 1024 + 3);
        assert!(big.starts_with(b"default/big.pdfdefault/big.pdf"));
        let empty = placeholder
            .bytes_for("default/empty.jpg", "image/jpeg")
            .await
            .expect("bytes");
        assert!(empty.is_empty());
        let other = placeholder
            .bytes_for("default/small.pdf", "application/pdf")
            .await
            .expect("bytes");
        assert!(other.starts_with(b"waha-mock placeholder"));
    }

    #[tokio::test]
    async fn the_placeholder_jpeg_is_a_jpeg_and_other_types_get_text() {
        let placeholder = Placeholder::new();
        let jpeg = placeholder
            .bytes_for("a.jpg", "image/jpeg")
            .await
            .expect("renders");
        assert!(jpeg.starts_with(&[0xFF, 0xD8]));
        let again = placeholder.jpeg().await.expect("cached");
        assert_eq!(jpeg, again);
        let pdf = placeholder
            .bytes_for("a.pdf", "application/pdf")
            .await
            .expect("text");
        assert!(pdf.starts_with(b"waha-mock placeholder"));
    }
}
