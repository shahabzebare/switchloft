//! `switchloft-media`: Media cache: content-addressed files, downloads and uploads, thumbnails and QR matrices.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.
//!
//! What received media needs (spec M3-12; Plan §4.6), without the network:
//!
//! - [`url_rules`]: which URL a media link is fetched from, and whether
//!   that is the server's own origin (R5).
//! - [`cache`]: files named by the SHA-256 of their bytes, written to a
//!   temp file first, with their thumbnail and preview next to them (R1).
//! - [`thumbs`]: those variants, and an image's size (R9).
//! - [`download`]: what is fetched as soon as it comes, and up to what size
//!   (R3).
//!
//! The fetch itself is `waha-api`'s, which keeps the API key, and the core
//! puts the parts together.

pub mod cache;
pub mod download;
pub mod thumbs;
pub mod url_rules;

/// The URL type of [`url_rules`], the one `waha-api` re-exports too.
pub use url::Url;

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
        assert_eq!(super::crate_name(), "switchloft-media");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(super::internal_dependencies(), ["waha-types"]);
    }
}
