//! The functions Dart calls. flutter_rust_bridge scans only this module and
//! [`crate::dto`] (`rust_input`). Rules (Plan §4.10): plain data, nothing
//! secret, everything paged.
//!
//! Every function but `init` fails with `NotInitialized` before `init` has
//! finished. `ui_events` says it in its stream.

pub mod avatars;
pub mod caps;
pub mod diagnostics;
pub mod inbox;
pub mod lifecycle;
pub mod media;
pub mod servers;
pub mod sessions;
pub mod settings;
pub mod storage;
pub mod thread;

use std::sync::LazyLock;

use crate::runtime::BridgeHandler;

/// What flutter_rust_bridge runs every call with, found by this name. Its own
/// default would start a second Tokio runtime for the async functions (Plan
/// §2, Threading).
pub static FLUTTER_RUST_BRIDGE_HANDLER: LazyLock<BridgeHandler> =
    LazyLock::new(crate::runtime::handler);
