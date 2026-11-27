//! `waha-types`: IDs, enums and DTOs shared by every crate: server and session keys, chat and message IDs, acks, engines, versions and session status.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

/// THROWAWAY (P0-06 AC4): `clone` on a `Copy` type is a clippy warning.
pub fn ci_throwaway() -> u32 {
    let x: u32 = 1;
    x.clone()
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "waha-types");
    }
}
