//! `switchloft-sys`: OS integration: logging, keychain secrets, the updater, the SSH tunnel and TLS helpers.
//!
//! Part of Switchloft, the desktop client for WAHA. See `docs/IMPLEMENTATION_PLAN.md` §3 and §4.

pub mod logging;

/// API key storage: the OS keychain, with an encrypted-file fallback on Linux
/// (spec M1-12). Secrets never cross the bridge (Plan §2, principle 2).
pub mod secrets;

/// The crate's package name, used by the workspace smoke tests.
pub fn crate_name() -> &'static str {
    env!("CARGO_PKG_NAME")
}

#[cfg(test)]
mod tests {
    #[test]
    fn crate_name_matches_package() {
        assert_eq!(super::crate_name(), "switchloft-sys");
    }
}
