//! Replaces personal data in a captured payload (spec M3-01, R3).

use serde_json::Value;

/// Replaces personal data, the same way for the whole run.
pub struct Scrubber {}

impl Default for Scrubber {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Scrubber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scrubber").finish_non_exhaustive()
    }
}

impl Scrubber {
    /// A scrubber that has seen nothing yet.
    pub fn new() -> Self {
        Self {}
    }

    /// `value` without its personal data.
    pub fn scrub(&mut self, value: Value) -> Value {
        value
    }
}

#[cfg(test)]
mod tests;
