//! What the build knows about itself, for the diagnostics report (spec
//! M5-05, R1, R4).

/// The git commit the app was built from: a 12-digit short hash,
/// `SWITCHLOFT_GIT_COMMIT` when the build was given one, or `unknown` when
/// it was built without git. Set by `build.rs`.
pub(crate) const GIT_COMMIT: &str = env!("SWITCHLOFT_BUILD_COMMIT");

/// flutter_rust_bridge's version: the one the bindings were generated with,
/// which the workspace pins for the runtime crate too.
pub(crate) const FRB_VERSION: &str = crate::frb_generated::FLUTTER_RUST_BRIDGE_CODEGEN_VERSION;
