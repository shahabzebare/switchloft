//! `switchloft-core`: Orchestration: servers, sessions, sync, outbox, capabilities and policies. Has no UI dependency.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.
//!
//! [`caps`] is the capability registry: it answers whether a server and
//! session support an action (Plan §4.9, §7).
//!
//! [`normalize`] keeps one thread per person when WAHA names them by two ids
//! (Plan §4.9), and [`events`] is what the core tells the UI.
//!
//! [`app`] is the running core, which the bridge starts and calls.
//!
//! [`servers`] adds, edits, removes and connects WAHA servers (Plan §4.9,
//! §6.2), and [`sessions`] keeps their sessions and acts on them.
//!
//! [`sync`] gets messages into the store: [`sync::ingest`] is the one way in
//! (Plan §6.4). [`unread`] counts each chat's unread messages and mentions as
//! they come (Plan §4.9). [`inbox`] reads the chats and their threads for the
//! UI (Plan §4.10). [`media`] downloads received media into the cache
//! and hands the UI its local files (Plan §4.6), and [`storage`] says how
//! much disk that and the database use (Plan §5.3). [`avatars`] fetches the
//! profile pictures the UI shows into the same cache (Plan §4.9).
//!
//! [`outbox`] sends messages optimistically: they show at once, and go out
//! when their session can send (Plan §4.9, §6.5).

pub mod app;
pub mod avatars;
pub mod caps;
pub mod events;
pub mod inbox;
pub mod media;
pub mod normalize;
pub mod outbox;
pub mod servers;
pub mod sessions;
pub mod sleep;
pub mod storage;
pub mod sync;
pub mod unread;

#[cfg(test)]
mod test_log;

// For the bridge, which depends on this crate only (Plan §2).
pub use switchloft_store::{SCHEMA_VERSION, StoreError};
pub use switchloft_sys::logging;

/// This crate's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// The internal crates this crate depends on, in the direction Plan §2 allows.
/// Checked by `just check-deps`; the list grows only by editing that table first.
pub fn internal_dependencies() -> [&'static str; 7] {
    [
        waha_types::crate_name(),
        waha_api::crate_name(),
        waha_ws::crate_name(),
        switchloft_store::crate_name(),
        switchloft_media::crate_name(),
        switchloft_voice::crate_name(),
        switchloft_sys::crate_name(),
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "switchloft-core");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(
            super::internal_dependencies(),
            [
                "waha-types",
                "waha-api",
                "waha-ws",
                "switchloft-store",
                "switchloft-media",
                "switchloft-voice",
                "switchloft-sys"
            ]
        );
    }
}
