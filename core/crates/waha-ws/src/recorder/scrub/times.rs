//! Times move back (spec M3-01; a deviation from R3, which keeps them as they
//! are). The read path orders messages by their times, so a capture keeps
//! them. But the captures are public, and exact times next to a public
//! group's activity could hint at who sent what. So one run moves every time
//! it keeps back by the same [`TimeShift`]: their order and the gaps between
//! them stay, the real date and time of day don't.
//!
//! The shift is drawn from the operating system's randomness when the run
//! starts and is only ever in memory. No file, log line or error holds it, so
//! nobody can undo it, not even whoever recorded.

/// Seconds in a day.
const DAY: u32 = 86_400;

/// The fewest whole days a run moves its times back: more than a year, so a
/// moved date never falls in the real one's year and season, and is plainly
/// earlier than the WAHA version in the manifest.
pub(in crate::recorder) const MIN_DAYS: u32 = 400;

/// One more than the most whole days a run moves its times back: almost 11
/// years. The real date is already known to within weeks (after the WAHA
/// version's release, before the commit), and a range this much wider makes
/// every day in those weeks about as likely. A wider one would also turn
/// more old times into 0: a time that the shift moves before 2009 is not
/// kept, and this keeps everything since the end of 2019.
pub(in crate::recorder) const MAX_DAYS: u32 = 4_000;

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

    /// The shift in seconds, for the tests to compare with.
    #[cfg(test)]
    pub(crate) fn seconds(self) -> i64 {
        i64::from(self.seconds)
    }
}
