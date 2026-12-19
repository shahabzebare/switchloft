//! Times move back (spec M3-01; a deviation from R3's "deterministically" and
//! AC1's "the same input maps to the same output", which held for times
//! too). The read path orders messages by their times, so a capture keeps
//! them. But the captures are public, and exact times next to a public
//! group's activity could hint at who sent what. So one run moves every time
//! it keeps back by the same [`TimeShift`]: their order and the gaps between
//! them stay, the real date and time of day don't.
//!
//! The shift is drawn from the operating system's randomness when the run
//! starts and is only ever in memory: no file, log line or error holds it.
//! But it is one shift for the whole run, so whoever knows the real time of
//! any one captured event (the owner, their helper, a group member) can work
//! it out, and with it every real time.

use std::ops::RangeInclusive;

use serde_json::Number;

/// Unix seconds a time may have: 2009, when WhatsApp started, to 2033. In
/// seconds or milliseconds that is 10 or 13 digits starting with 1. No phone
/// number with its country code is like that: after +1 come ten more digits.
/// A time stays one after it moved, or it isn't kept.
const TIME_RANGE: RangeInclusive<f64> = 1.230_768e9..=2.0e9;

/// The most decimals a time keeps: `just check-fixtures` accepts no more.
const TIME_DECIMALS: usize = 6;

/// Seconds in a day.
const DAY: u32 = 86_400;

/// The fewest whole days a run moves its times back: more than a year, so a
/// moved date never falls in the real one's year and season, and is plainly
/// earlier than the WAHA version in the manifest.
pub(super) const MIN_DAYS: u32 = 400;

/// One more than the most whole days a run moves its times back: almost 11
/// years. The real date is already known to within weeks (after the WAHA
/// version's release, before the commit), and a range this much wider makes
/// every day in those weeks about as likely. A wider one would also turn
/// more old times into 0: a time that the shift moves before 2009 is not
/// kept, and this keeps everything since the end of 2019.
pub(super) const MAX_DAYS: u32 = 4_000;

/// The shortest shift, in seconds.
const MIN_SECONDS: u32 = MIN_DAYS * DAY;

/// How many shifts there are, one per second.
const SPAN: u32 = (MAX_DAYS - MIN_DAYS) * DAY;

/// How far one run moves the times it keeps back: a whole number of days
/// from [`MIN_DAYS`] up to [`MAX_DAYS`], plus up to a day of seconds. `Debug`
/// prints `***`: the shift is never shown.
#[derive(Clone, Copy)]
pub(crate) struct TimeShift {
    seconds: u32,
}

impl std::fmt::Debug for TimeShift {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TimeShift(***)")
    }
}

/// The operating system had no randomness to give for the time shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the operating system gave no randomness to move the times with, so nothing was recorded")]
pub struct NoRandomness;

impl TimeShift {
    /// A shift from the operating system's randomness.
    pub(super) fn random() -> Result<Self, NoRandomness> {
        getrandom::u64()
            .map(Self::from_draw)
            .map_err(|_| NoRandomness)
    }

    /// The shift for a random `draw`, any `u64`. Every shift in the range is
    /// as likely as every other, to within one part in 5·10^10.
    pub(crate) fn from_draw(draw: u64) -> Self {
        let within = u32::try_from(draw % u64::from(SPAN)).expect("less than SPAN, a u32");
        Self {
            seconds: MIN_SECONDS + within,
        }
    }

    /// `number` moved back, if it is a Unix time in seconds or milliseconds
    /// and still one after the move. `None` otherwise: the scrubber writes 0.
    /// A whole number stays whole; a fraction keeps up to [`TIME_DECIMALS`].
    pub(super) fn time(self, number: &Number) -> Option<Number> {
        let per_second = units_per_second(number.as_f64()?)?;
        let moved = if let Some(n) = number.as_i64() {
            Number::from(n.checked_sub(i64::from(self.seconds) * i64::from(per_second))?)
        } else if number.is_f64() {
            // Exact: before and after are in one binade of `TIME_RANGE`,
            // where a whole number of seconds is a whole number of steps.
            let by = f64::from(self.seconds) * f64::from(per_second);
            rounded(number.as_f64()? - by)?
        } else {
            // A `u64` above `i64::MAX` is no time.
            return None;
        };
        (units_per_second(moved.as_f64()?) == Some(per_second)).then_some(moved)
    }

    /// `ms`, a Unix time in milliseconds, moved back like [`Self::time`]
    /// moves one, or `None` if it isn't one before or after.
    pub(super) fn millis(self, ms: i64) -> Option<i64> {
        self.time(&Number::from(ms))
            .filter(|_| units_per_second(ms as f64) == Some(1000))?
            .as_i64()
    }

    /// The shift in seconds, for the tests to compare with.
    #[cfg(test)]
    pub(crate) fn seconds(self) -> i64 {
        i64::from(self.seconds)
    }
}

/// 1 if `n` is a Unix time in seconds, 1000 if it is one in milliseconds.
fn units_per_second(n: f64) -> Option<u32> {
    if TIME_RANGE.contains(&n) {
        Some(1)
    } else if TIME_RANGE.contains(&(n / 1000.0)) {
        Some(1000)
    } else {
        None
    }
}

/// `n` with at most [`TIME_DECIMALS`] decimals, rounded from the exact value.
/// A step of 1e-6 is wider than an f64's at these sizes, so the result is
/// written with 6 decimals at most.
fn rounded(n: f64) -> Option<Number> {
    let number = Number::from_f64(n)?;
    let decimals = number
        .to_string()
        .split_once('.')
        .map_or(0, |(_, fraction)| fraction.len());
    if decimals <= TIME_DECIMALS {
        return Some(number);
    }
    Number::from_f64(format!("{n:.TIME_DECIMALS$}").parse().ok()?)
}
