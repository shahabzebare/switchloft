//! The mock's deterministic clock and id counter (R5).
//!
//! Time starts at [`CLOCK_START_MS`] and moves only through [`Clock::advance`].
//! Every generated id comes from the clock and a counter that starts at the
//! configured seed, so two runs of a scenario produce the same bytes.

use std::time::Duration;

use ulid::Ulid;

/// The mock clock's start: 2026-01-01T00:00:00Z, in milliseconds.
pub const CLOCK_START_MS: i64 = 1_767_225_600_000;

pub(crate) struct Clock {
    now_ms: i64,
    counter: u64,
}

impl Clock {
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            now_ms: CLOCK_START_MS,
            counter: seed,
        }
    }

    pub(crate) fn now_ms(&self) -> i64 {
        self.now_ms
    }

    pub(crate) fn advance(&mut self, by: Duration) {
        let by = i64::try_from(by.as_millis()).unwrap_or(i64::MAX);
        self.now_ms = self.now_ms.saturating_add(by);
    }

    /// The next value of the seeded counter.
    pub(crate) fn next_counter(&mut self) -> u64 {
        let value = self.counter;
        self.counter = self.counter.wrapping_add(1);
        value
    }

    /// A lowercase ULID from the current time and the counter. Ids made later
    /// sort after earlier ones, as long as the clock doesn't go backwards.
    pub(crate) fn next_ulid(&mut self) -> String {
        // The clock starts in 2026 and only moves forward, so it is never negative.
        let millis = u64::try_from(self.now_ms).unwrap_or(0);
        let random = u128::from(self.next_counter());
        Ulid::from_parts(millis, random)
            .to_string()
            .to_ascii_lowercase()
    }

    /// An event envelope id: `evt_` plus a lowercase ULID (research §2).
    pub(crate) fn next_event_id(&mut self) -> String {
        format!("evt_{}", self.next_ulid())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_starts_on_2026_01_01_utc() {
        assert_eq!(Clock::new(0).now_ms(), 1_767_225_600_000);
    }

    #[test]
    fn only_advance_moves_the_clock() {
        let mut clock = Clock::new(0);
        clock.next_ulid();
        assert_eq!(
            clock.now_ms(),
            CLOCK_START_MS,
            "making ids doesn't move time"
        );
        clock.advance(Duration::from_millis(1500));
        assert_eq!(clock.now_ms(), CLOCK_START_MS + 1500);
    }

    #[test]
    fn ulids_are_lowercase_and_carry_the_clock_time() {
        let mut clock = Clock::new(0);
        let id = clock.next_ulid();
        assert_eq!(id.len(), 26);
        assert_eq!(id, id.to_ascii_lowercase());
        let parsed = Ulid::from_string(&id.to_ascii_uppercase()).expect("a valid ULID");
        assert_eq!(i64::try_from(parsed.timestamp_ms()), Ok(CLOCK_START_MS));
    }

    #[test]
    fn the_same_seed_gives_the_same_ids() {
        let (mut a, mut b) = (Clock::new(7), Clock::new(7));
        for _ in 0..3 {
            assert_eq!(a.next_event_id(), b.next_event_id());
        }
        assert_ne!(Clock::new(8).next_ulid(), Clock::new(7).next_ulid());
    }

    #[test]
    fn ids_increase_within_a_millisecond_and_across_time() {
        let mut clock = Clock::new(0);
        let first = clock.next_event_id();
        let second = clock.next_event_id();
        assert!(second > first);
        clock.advance(Duration::from_millis(1));
        let third = clock.next_event_id();
        assert!(third > second);
        assert!(first.starts_with("evt_"));
    }
}
