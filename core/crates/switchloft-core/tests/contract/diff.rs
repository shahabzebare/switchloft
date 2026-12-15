//! What changed between two versions of WAHA's OpenAPI document, and which
//! endpoints and events of this app that touches (R7, R8).

use serde_json::Value;

/// An endpoint or event that this app uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Used {
    /// Such as `POST /api/sendText` or `message.any`.
    pub label: String,
    /// Where the document describes it, as the keys from the root.
    pub places: Vec<Vec<String>>,
}

impl Used {
    pub fn endpoint(method: &str, path: &str) -> Self {
        Self {
            label: format!("{method} {path}"),
            places: Vec::new(),
        }
    }

    pub fn event(name: &str) -> Self {
        Self {
            label: name.to_owned(),
            places: Vec::new(),
        }
    }
}

/// Every endpoint and event of `waha-api` and `waha-ws`.
pub fn used_by_the_app() -> Vec<Used> {
    Vec::new()
}

/// The differences between two documents.
pub struct Report;

impl Report {
    pub fn new(_old: &Value, _new: &Value, _used: &[Used]) -> Self {
        Self
    }

    /// The labels of the endpoints and events that changed in more than
    /// their texts.
    pub fn changed(&self) -> Vec<&str> {
        Vec::new()
    }

    /// The changes to what the app uses, as Markdown for a job summary.
    pub fn summary(&self) -> String {
        String::new()
    }

    /// Every change, one per line.
    pub fn full(&self) -> String {
        String::new()
    }
}
