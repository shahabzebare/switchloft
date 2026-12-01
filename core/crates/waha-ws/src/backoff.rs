//! Reconnect delays (spec R5): exponential from `initial` to `max`, with
//! ±20 % jitter kept inside `[initial, max]`, starting over once a
//! connection has stayed open for `reset_after`.
//!
//! Written here rather than with `backon` (Plan §4.1): backon 1.6.0 adds its
//! jitter on top of the capped delay, up to +100 %, so a 30 s cap could wait
//! 60 s, which R5 doesn't allow.

use std::hash::{BuildHasher, RandomState};
use std::time::Duration;

use tokio::time::Instant;

use crate::config::Backoff;

/// How far jitter moves a delay either way.
const JITTER: f64 = 0.2;

/// Where the jitter comes from, so tests can fix it.
pub(crate) trait Jitter: Send + 'static {
    /// A value in `[-1, 1]`.
    fn unit(&mut self) -> f64;
}

/// Jitter from the standard library's randomly keyed hasher, so no random
/// number crate is needed. Good enough to spread reconnects; not for
/// secrets.
pub(crate) struct StdJitter {
    state: RandomState,
    counter: u64,
}

impl StdJitter {
    pub(crate) fn new() -> Self {
        Self {
            state: RandomState::new(),
            counter: 0,
        }
    }
}

impl Jitter for StdJitter {
    fn unit(&mut self) -> f64 {
        self.counter = self.counter.wrapping_add(1);
        let bits = self.state.hash_one(self.counter);
        // The top 53 bits as a fraction in [0, 1), then mapped to [-1, 1).
        let fraction = (bits >> 11) as f64 / (1_u64 << 53) as f64;
        fraction * 2.0 - 1.0
    }
}

/// The delay before the next attempt, and when the open connection started.
pub(crate) struct BackoffState {
    config: Backoff,
    /// Failed attempts in a row since the last reset.
    attempt: u32,
    opened_at: Option<Instant>,
}

impl BackoffState {
    pub(crate) fn new(config: Backoff) -> Self {
        Self {
            config,
            attempt: 0,
            opened_at: None,
        }
    }

    /// A connection opened at `now`.
    pub(crate) fn on_open(&mut self, now: Instant) {
        self.opened_at = Some(now);
    }

    /// The open connection ended at `now`. If it stayed open for
    /// `reset_after`, the delay starts over at `initial`.
    pub(crate) fn on_close(&mut self, now: Instant) {
        if let Some(opened) = self.opened_at.take()
            && now.saturating_duration_since(opened) >= self.config.reset_after
        {
            self.attempt = 0;
        }
    }

    /// Starts over at `initial` (after `reconnect_now`).
    pub(crate) fn reset(&mut self) {
        self.attempt = 0;
    }

    /// The delay before the next attempt, with `unit_jitter` in `[-1, 1]`
    /// (out-of-range values are clamped, NaN counts as 0). Never panics.
    pub(crate) fn next_delay(&mut self, unit_jitter: f64) -> Duration {
        let base = base_delay(&self.config, self.attempt);
        self.attempt = self.attempt.saturating_add(1);
        let unit = if unit_jitter.is_nan() {
            0.0
        } else {
            unit_jitter.clamp(-1.0, 1.0)
        };
        // Parts per million of the base delay, in [-200 000, 200 000]: the
        // cast can't overflow, and integer maths keeps the result exact.
        let ppm = (unit * JITTER * 1e6).round() as i64;
        let nanos = base.as_nanos();
        let shift = nanos * u128::from(ppm.unsigned_abs()) / 1_000_000;
        let jittered = if ppm >= 0 {
            nanos + shift
        } else {
            nanos - shift
        };
        from_nanos(jittered)
            .max(self.config.initial)
            .min(self.config.max)
    }
}

/// `initial × 2^attempt`, saturating at `max`.
fn base_delay(config: &Backoff, attempt: u32) -> Duration {
    1_u32
        .checked_shl(attempt)
        .and_then(|factor| config.initial.checked_mul(factor))
        .map_or(config.max, |delay| delay.min(config.max))
}

/// A `Duration` of `nanos`, saturating at `Duration::MAX`.
fn from_nanos(nanos: u128) -> Duration {
    const NANOS_PER_SEC: u128 = 1_000_000_000;
    match u64::try_from(nanos / NANOS_PER_SEC) {
        // The remainder is below a second, so it fits and never carries.
        Ok(secs) => Duration::new(secs, (nanos % NANOS_PER_SEC) as u32),
        Err(_) => Duration::MAX,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn backoff_starts_at_one_second_and_doubles() {
        let mut state = BackoffState::new(Backoff::default());
        let delays: Vec<u64> = (0..8).map(|_| state.next_delay(0.0).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30, 30]);
        state.reset();
        assert_eq!(state.next_delay(0.0), S(1));
    }

    #[test]
    fn jitter_is_twenty_percent_inside_the_bounds() {
        let config = Backoff::default();
        assert_eq!(
            BackoffState::new(config).next_delay(-1.0),
            S(1),
            "never under initial"
        );
        assert_eq!(
            BackoffState::new(config).next_delay(1.0),
            Duration::from_millis(1200)
        );
        let mut state = BackoffState::new(config);
        for _ in 0..3 {
            state.next_delay(0.0);
        }
        assert_eq!(
            state.next_delay(-1.0),
            Duration::from_millis(6400),
            "8 s - 20 %"
        );
        let mut capped = BackoffState::new(config);
        for _ in 0..10 {
            capped.next_delay(0.0);
        }
        assert_eq!(capped.next_delay(1.0), S(30), "never over max");
        assert_eq!(capped.next_delay(-1.0), S(24));
        assert_eq!(capped.next_delay(f64::NAN), S(30));
        assert_eq!(capped.next_delay(f64::INFINITY), S(30));
    }

    #[tokio::test(start_paused = true)]
    async fn backoff_resets_after_a_connection_stays_open_thirty_seconds() {
        let mut state = BackoffState::new(Backoff::default());
        for _ in 0..3 {
            state.next_delay(0.0);
        }
        let opened = Instant::now();
        state.on_open(opened);
        state.on_close(opened + Duration::from_millis(29_900));
        assert_eq!(state.next_delay(0.0), S(8), "29.9 s keeps growing");
        state.on_open(opened);
        state.on_close(opened + S(30));
        assert_eq!(state.next_delay(0.0), S(1), "30 s starts over");
    }

    #[test]
    fn std_jitter_stays_in_range_and_varies() {
        let mut jitter = StdJitter::new();
        let values: Vec<f64> = (0..1_000).map(|_| jitter.unit()).collect();
        assert!(values.iter().all(|v| (-1.0..=1.0).contains(v)));
        assert!(values.iter().any(|v| *v < -0.5) && values.iter().any(|v| *v > 0.5));
    }

    fn arb_backoff() -> impl Strategy<Value = Backoff> {
        (1_u64..=u64::MAX / 4, 0_u64..=u64::MAX / 4, 1_u64..u64::MAX).prop_map(
            |(initial, extra, reset)| Backoff {
                initial: Duration::from_nanos(initial),
                max: Duration::from_nanos(initial.saturating_add(extra)),
                reset_after: Duration::from_nanos(reset),
            },
        )
    }

    proptest! {
        #[test]
        fn backoff_stays_between_initial_and_max_with_jitter(
            attempts in 0_u32..80,
            jitter in proptest::num::f64::ANY,
        ) {
            let config = Backoff::default();
            let mut state = BackoffState::new(config);
            let mut delay = Duration::ZERO;
            for _ in 0..=attempts {
                delay = state.next_delay(jitter);
            }
            prop_assert!(delay >= S(1) && delay <= S(30), "{delay:?}");
        }

        #[test]
        fn any_backoff_config_and_attempt_count_never_panics(
            config in arb_backoff(),
            attempt in any::<u32>(),
            jitter in -1.0_f64..=1.0,
        ) {
            let base = base_delay(&config, attempt);
            prop_assert!(base >= config.initial && base <= config.max);
            let mut state = BackoffState::new(config);
            state.attempt = attempt;
            let delay = state.next_delay(jitter);
            prop_assert!(delay >= config.initial && delay <= config.max, "{delay:?} for {config:?}");
            prop_assert_eq!(state.attempt, attempt.saturating_add(1));
        }
    }
}
