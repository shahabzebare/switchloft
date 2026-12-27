//! `waha-api`: Typed REST client for one WAHA server (reqwest + rustls): endpoints, errors, retries and rate limiting.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.
//!
//! There is one [`WahaClient`] per server (Plan §4.3). It keeps the base
//! URL's subpath, sends the API key only in a sensitive `X-Api-Key` header
//! (never in a URL, and not on `GET /ping`), verifies TLS with rustls against
//! the OS trust store, retries only `GET`s, and rate-limits requests per
//! session. Every failure is one [`ApiError`]. API keys print as `***`, and
//! no error or log line from this crate contains one.
//!
//! The endpoint modules (#24, #25, #26) declare each endpoint once, as an
//! [`EndpointSpec`], and build every request from it. [`ENDPOINTS`] lists them
//! all, and the contract test compares the list with WAHA's OpenAPI document.
//! Every dynamic path segment is escaped, so that `@` becomes `%40`.
//!
//! Each entry says whether its requests make WAHA talk to WhatsApp
//! ([`ReachesWhatsApp`]), which shows the account online for 90 s. A
//! [`WhatsAppTap`] hears each such request, so the core's presence policy can
//! act on it without the callers knowing (spec M3-19).
//!
//! Media files come through [`WahaClient::get_file`] (spec M3-12): the key
//! goes only to the server's own origin, also across redirects, which it
//! follows by hand.

#![warn(missing_docs)]

// Modules are private: every public item has one path, at the crate root.
mod chats;
mod client;
mod compat;
mod error;
mod files;
mod models;
mod pairing;
mod path;
mod people;
mod presence;
mod ratelimit;
mod retry;
mod send;
mod server;
mod sessions;

pub use chats::{MEDIA_MESSAGE_TIMEOUT, merge_param};
pub use client::endpoint::{ENDPOINTS, EndpointSpec, ReachesWhatsApp};
pub use client::{ApiKey, ClientConfig, Scope, Timeouts, WahaClient, WhatsAppTap};
pub use error::{ApiError, ConfigError, NetworkKind};
pub use files::{
    FILE_BACKSTOP_TIMEOUT, FILE_HEADERS_TIMEOUT, FILE_IDLE_TIMEOUT, FileBody, MAX_REDIRECTS,
};
pub use models::chat::{ChatSummary, MessagesQuery, MessagesSortBy, ReadMessages, SortOrder};
pub use models::people::{ContactPicture, ContactsSortBy, LidPair, NumberStatus, Picture};
pub use models::send::{
    EditMessageRequest, FileInput, FileSource, Mention, NewMessageId, SeenMessages,
    SendFileRequest, SendResult, SendTextRequest, SendVideoRequest, SendVoiceRequest, VideoFile,
};
pub use models::session::{
    App, ClientDeviceConfig, ConfigField, GowsConfig, GowsStorageConfig, IgnoreConfig, NowebConfig,
    NowebStoreConfig, ProxyConfig, SessionConfig, SessionCreateRequest, SessionDto, SessionInfo,
    SessionTimestamps, SessionUpdateRequest, WebhookConfig, WebhookHeader, WebhookHmac,
    WebhookRetries, WebjsConfig,
};
pub use pairing::{CodeMethod, PairingCode, PasskeyConfirmation, QrCode};
pub use presence::Presence;
pub use ratelimit::RateLimit;
/// The method type of [`EndpointSpec::method`], re-exported from reqwest.
pub use reqwest::Method;
/// The URL type of [`ClientConfig::base_url`], re-exported from reqwest.
pub use reqwest::Url;
pub use retry::RetryPolicy;
pub use server::{HealthReport, ServerEnvironment, ServerStatus};

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// The internal crates this crate depends on, in the direction Plan §2 allows.
/// Checked by `just check-deps`; the list grows only by editing that table first.
pub fn internal_dependencies() -> [&'static str; 1] {
    [waha_types::crate_name()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "waha-api");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(super::internal_dependencies(), ["waha-types"]);
    }
}
