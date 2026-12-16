//! The known gaps between the code and the pinned document (R5), from
//! `tools/openapi/contract-exceptions.toml`.

use std::fmt;

use serde::Deserialize;

use crate::check::{Check, Finding, Subject};

/// One known gap, for one field.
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

/// The file as it is written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default, rename = "exception")]
    exceptions: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    endpoint: Option<String>,
    event: Option<String>,
    check: Check,
    /// The fields or query params. Left out when the check is about the
    /// endpoint or event itself.
    fields: Option<Vec<String>>,
    reason: String,
    research: String,
}

/// Reads the exceptions, one for each field. The error says which entry is
/// wrong.
pub fn parse(toml: &str) -> Result<Vec<Exception>, String> {
    let file: File = toml::from_str(toml).map_err(|err| err.to_string())?;
    let mut exceptions = Vec::new();
    for (entry, number) in file.exceptions.into_iter().zip(1..) {
        let wrong = |what: &str| Err(format!("exception {number}: {what}"));
        let subject = match (entry.endpoint, entry.event) {
            (Some(endpoint), None) => Subject::Endpoint(endpoint),
            (None, Some(event)) => Subject::Event(event),
            _ => return wrong("needs either `endpoint` or `event`"),
        };
        if entry.reason.trim().is_empty() || entry.research.trim().is_empty() {
            return wrong("needs a reason and a research reference");
        }
        let fields = entry.fields.unwrap_or_else(|| vec![String::new()]);
        if fields.is_empty() {
            return wrong("names no field");
        }
        exceptions.extend(fields.into_iter().map(|field| Exception {
            finding: Finding {
                subject: subject.clone(),
                check: entry.check,
                field,
            },
            reason: entry.reason.clone(),
            research: entry.research.clone(),
        }));
    }
    Ok(exceptions)
}

/// Takes the known gaps out of `findings`.
pub fn apply(findings: Vec<Finding>, exceptions: Vec<Exception>) -> Outcome {
    let (_, stale) = exceptions
        .iter()
        .cloned()
        .partition(|exception| findings.contains(&exception.finding));
    let (_, unexpected) = findings.into_iter().partition(|finding| {
        let mut known = exceptions.iter().map(|exception| &exception.finding);
        known.any(|known| known == finding)
    });
    Outcome { unexpected, stale }
}
