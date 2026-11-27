//! `switchloft-bridge`: The only crate scanned by flutter_rust_bridge: the API surface the Flutter app sees. Plain DTOs, nothing secret.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// The internal crates this crate depends on, in the direction Plan §2 allows.
/// Checked by `just check-deps`; the list grows only by editing that table first.
pub fn internal_dependencies() -> [&'static str; 2] {
    [waha_types::crate_name(), switchloft_core::crate_name()]
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "switchloft-bridge");
    }

    #[test]
    fn internal_dependencies_are_wired() {
        assert_eq!(
            super::internal_dependencies(),
            ["waha-types", "switchloft-core"]
        );
    }
}
