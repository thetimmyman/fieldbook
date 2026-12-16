//! Offline comparison seam for the public regulatory watch described in ADR 0001.
//!
//! A changed snapshot is evidence for review, not a finding or permission to
//! publish. There is deliberately no fetching, persistence, or acceptance here.
//! The queue integration is test-only: no production caller is wired. A future
//! `Pull` adapter must preserve reviewed authoritative originals and verify
//! their locators and date/scope metadata before treating inputs as trusted.
//! A generated review packet is not an authoritative original, and neither a
//! normalized match nor a textual difference establishes legal equivalence.

use crate::{audit::Sha256, date::CivilDate};

/// A retrieved, single-provision extract and its stated rule metadata.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot<'a> {
    /// Stable provision identifier, including a subsection when relevant.
    pub provision: &'a str,
    /// Exact locator for this version of the source.
    pub locator: &'a str,
    /// Source publication date; not the date the rule becomes applicable.
    pub published: CivilDate,
    /// Stated effective date, independent of the scope description.
    pub effective: CivilDate,
    /// Stated scope, including any applicability timing and exceptions.
    pub scope: &'a str,
    /// Verbatim provision extract supplied by the caller.
    pub text: &'a str,
}

/// Distinguishes retrieval failure from a retrieved and comparable document.
#[derive(Debug, Clone, Copy)]
pub enum Observation<'a> {
    /// The caller has retrieved evidence.
    Retrieved(Snapshot<'a>),
    /// Retrieval or extraction failed; there is no evidence of no change.
    Unavailable,
}

/// An input condition that cannot be classified as changed or unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchError {
    /// A valid prior snapshot must be supplied explicitly.
    MissingBaseline,
    /// Current retrieval or extraction failed.
    Unavailable,
    /// A snapshot is missing required evidence.
    Incomplete,
    /// The snapshots do not represent the same provision.
    ProvisionMismatch,
}

/// Paired evidence for the proposal writer, without review or claim status.
#[derive(Debug)]
pub struct Revision<'a> {
    baseline: Snapshot<'a>,
    revised: Snapshot<'a>,
}

impl Revision<'_> {
    /// Render deterministic review evidence for the existing file intake path.
    #[must_use]
    pub fn review_packet(&self) -> String {
        format!(
            "Regulatory watch evidence: {}\nReview required; no claim has been verified.\n\n{}\n{}",
            self.baseline.provision,
            evidence("Baseline", self.baseline),
            evidence("Candidate", self.revised),
        )
    }
}

fn evidence(label: &str, snapshot: Snapshot<'_>) -> String {
    format!(
        "{label}\nLocator: {}\nPublished: {}\nEffective: {}\nScope: {}\nExtract SHA-256: {}\n\n{}\n",
        snapshot.locator,
        snapshot.published,
        snapshot.effective,
        snapshot.scope,
        Sha256::digest(snapshot.text.as_bytes()).as_str(),
        snapshot.text,
    )
}

fn incomplete(s: Snapshot<'_>) -> bool {
    [s.provision, s.locator, s.scope, s.text]
        .iter()
        .any(|value| value.trim().is_empty())
}

// Collapse horizontal ASCII layout whitespace without joining paragraphs,
// changing punctuation or case, or ignoring a moved/changed subsection.
fn normalized(text: &str) -> Vec<Vec<&str>> {
    text.lines()
        .map(|line| {
            line.split([' ', '\t'])
                .filter(|word| !word.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Detect textual, scope, or effective-date changes; this is not a legal
/// equivalence test. Publication or locator changes alone are not amendments.
///
/// # Errors
///
/// Returns an error for missing baseline, failed retrieval, incomplete
/// snapshots, or a provision mismatch. Callers must not advance a baseline on
/// any error, and should never equate successful comparison with acceptance.
pub fn compare<'a>(
    baseline: Option<Snapshot<'a>>,
    observation: Observation<'a>,
) -> Result<Option<Revision<'a>>, WatchError> {
    let baseline = baseline.ok_or(WatchError::MissingBaseline)?;
    let Observation::Retrieved(revised) = observation else {
        return Err(WatchError::Unavailable);
    };
    if incomplete(baseline) || incomplete(revised) {
        return Err(WatchError::Incomplete);
    }
    if baseline.provision != revised.provision {
        return Err(WatchError::ProvisionMismatch);
    }
    let changed = baseline.effective != revised.effective
        || normalized(baseline.scope) != normalized(revised.scope)
        || normalized(baseline.text) != normalized(revised.text);
    Ok(changed.then_some(Revision { baseline, revised }))
}
