//! The presence policy, "Keep phone notifications" (spec M3-19; Plan §4.9
//! `presence`, §14).

#[cfg(test)]
mod tests;

use std::time::Duration;

use tokio::time::Instant;

/// How long the window may be blurred, or go without input, before the app
/// is not in use (R2).
pub const IDLE: Duration = Duration::from_secs(60);

/// How long a failed presence call waits for its one retry (R6).
pub const RETRY_AFTER: Duration = Duration::from_secs(5);

/// The setting that keeps the phone notifying: a JSON bool, `true` when it
/// was never stored (R2).
pub const KEEP_PHONE_NOTIFICATIONS: &str = "privacy.keep_phone_notifications";

/// The setting that shows the account online while the window is used: a
/// JSON bool, `false` when it was never stored (R4).
pub const ONLINE_ON_FOCUS: &str = "privacy.online_on_focus";

/// What the window has done, as the policy sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Window {
    focused: bool,
    used: Instant,
    blurred: Option<Instant>,
}

impl Window {
    fn new(now: Instant) -> Self {
        Self {
            focused: true,
            used: now,
            blurred: None,
        }
    }

    fn focus(&mut self, _focused: bool, _now: Instant) {}

    fn input(&mut self, _now: Instant) -> bool {
        false
    }

    fn idle_at(&self) -> Instant {
        self.used + IDLE
    }
}

/// The running policy. When it is dropped, it stops.
pub(crate) struct PresencePolicy;

impl PresencePolicy {
    pub(crate) fn start() -> Self {
        Self
    }

    /// The window got or lost the focus (R1).
    pub(crate) fn focus(&self, _focused: bool) {}

    /// The user typed, clicked or scrolled (R1).
    pub(crate) fn input(&self) {}

    /// Whether it is deciding something, or a call of its own is on its way.
    #[cfg(test)]
    pub(crate) fn is_busy(&self) -> bool {
        false
    }
}
