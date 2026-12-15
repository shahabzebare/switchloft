//! The wall clock behind `gap_since` (spec R6), swappable in tests.

use std::time::{SystemTime, UNIX_EPOCH};

/// Local wall-clock time in Unix milliseconds.
pub(crate) trait WallClock: Send + Sync + 'static {
    fn now_ms(&self) -> i64;
}

/// The system clock. A clock before 1970 reads as 0.
pub(crate) struct SystemClock;

impl WallClock for SystemClock {
    fn now_ms(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| {
                i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_system_clock_is_after_2026() {
        assert!(SystemClock.now_ms() > 1_767_225_600_000);
    }
}
