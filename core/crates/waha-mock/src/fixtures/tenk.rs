//! The 10k chat: one group chat with 10,000 `WAMessage`s, oldest first,
//! generated from a seed (R4, R5, R8).

use std::path::Path;

use serde_json::Value;

/// The seed `just fixtures` and `waha-mock --seed tenk` use.
pub const DEFAULT_SEED: u64 = 0x5317_C410_F700_0010;

/// How many messages the chat has.
pub const MESSAGE_COUNT: usize = 10_000;

/// The chat's id: a group, in the docs' id style.
pub const CHAT_ID: &str = "120363000000000002@g.us";

/// A generated chat.
#[derive(Debug, Clone)]
pub struct TenK {
    /// `WAMessage` objects, oldest first.
    pub messages: Vec<Value>,
    /// The chat's `ChatSummary`.
    pub chat: Value,
}

impl TenK {
    /// `messages.jsonl`: one message per line, each ending with `\n`.
    pub fn messages_jsonl(&self) -> String {
        String::new()
    }

    /// The lowercase hex sha256 of [`TenK::messages_jsonl`].
    pub fn sha256(&self) -> String {
        String::new()
    }
}

/// Generates the chat. The same seed always gives the same bytes.
pub fn generate(_seed: u64) -> TenK {
    TenK {
        messages: Vec::new(),
        chat: Value::Null,
    }
}

/// What [`write`] did.
#[derive(Debug, Clone)]
pub struct WriteReport {
    /// The contents of `manifest.json`.
    pub manifest: Value,
    /// Images rendered by this run; the rest already existed.
    pub images_written: usize,
}

/// Writes `messages.jsonl`, `chat.json`, `manifest.json` and the images
/// (`media/*.jpg`) to `dir`. Images whose file already exists are reused.
///
/// # Errors
///
/// Fails if a file can't be written.
pub fn write(_dir: &Path, _seed: u64) -> std::io::Result<WriteReport> {
    Err(std::io::Error::other("not implemented"))
}
