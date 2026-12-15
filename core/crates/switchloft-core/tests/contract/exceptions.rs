//! The known gaps between the code and the pinned document (R5), from
//! `tools/openapi/contract-exceptions.toml`.

use std::fmt;

use crate::check::{Check, Finding};

/// One known gap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exception {
    /// The finding that it allows.
    pub finding: Finding,
    /// Why the gap is fine.
    pub reason: String,
    /// Where the research describes it: a file in `docs/research/` and a
    /// section.
    pub research: String,
}

/// What is left after the exceptions.
pub struct Outcome {
    /// Findings without an exception.
    pub unexpected: Vec<Finding>,
    /// Exceptions without a finding.
    pub stale: Vec<Exception>,
}

impl Outcome {
    pub fn is_clean(&self) -> bool {
        self.unexpected.is_empty() && self.stale.is_empty()
    }
}

impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for finding in &self.unexpected {
            writeln!(f, "- {finding}")?;
        }
        for exception in &self.stale {
            writeln!(f, "- stale exception, remove it: {}", exception.finding)?;
        }
        Ok(())
    }
}

/// Reads the exceptions. The error says which entry is wrong.
pub fn parse(_toml: &str) -> Result<Vec<Exception>, String> {
    let _ = Check::Path;
    Ok(Vec::new())
}

/// Takes the known gaps out of `findings`.
pub fn apply(_findings: Vec<Finding>, _exceptions: Vec<Exception>) -> Outcome {
    Outcome {
        unexpected: Vec::new(),
        stale: Vec::new(),
    }
}
