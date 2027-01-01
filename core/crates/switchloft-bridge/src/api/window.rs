//! The window's focus and the user's input, for the presence policy, which
//! keeps the user's phone notifying while Switchloft is open but not in use
//! (spec M3-19, R1).
//!
//! Both calls are synchronous: each only hands its news to the policy
//! without waiting. An async call runs on a worker of its own, so a blur
//! and the focus right after it could reach the policy in the opposite
//! order. A synchronous one runs in the order Dart makes the calls.

use crate::bridge::BRIDGE;
use crate::dto::BridgeError;

/// Says that the window got (`true`) or lost (`false`) the keyboard focus.
/// Call it on every focus and blur, and once at start with the window's
/// focus then.
///
/// # Errors
/// `NotInitialized` before `init` has finished.
#[flutter_rust_bridge::frb(sync)]
pub fn set_window_focus(focused: bool) -> Result<(), BridgeError> {
    BRIDGE.core()?.set_window_focus(focused);
    Ok(())
}

/// Says that the user typed, clicked or scrolled in the window. Call it at
/// most once every 5 s while they do.
///
/// # Errors
/// `NotInitialized` before `init` has finished.
#[flutter_rust_bridge::frb(sync)]
pub fn note_user_input() -> Result<(), BridgeError> {
    BRIDGE.core()?.note_user_input();
    Ok(())
}
