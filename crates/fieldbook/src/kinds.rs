//! Const registry of built proposal kinds for `fieldbook queue accept` (`review-queue` step 9).
//!
//! **Responsibility.** Map each built proposal kind (`new_source`, `new_version`) to its
//! source-freshness check (`check_source`), admission adapter factory (`admit`), post-commit
//! cleanup hook (`after_accept`), and optional custom table renderer (`describe`).
//!
//! Later cards that build `regression_case`, `gap_question`, `note`, `decision`, or `reclassify`
//! add their row here following `docs/cards/README.md#adding-a-proposal-kind`.

use fieldbook_core::audit::Sha256;
use fieldbook_core::check::{Code, Model};
use fieldbook_core::pipeline::admit::{Admit, AdmitError};
use fieldbook_core::pipeline::proposal::Proposal;
use fieldbook_core::policy::EffectivePolicy;

use crate::World;
use crate::adapters::pipeline::Stages;
use crate::ctx::Ctx;
use crate::io::StoreLease;

/// Catalogue diagnostic code returned by a kind's `check_source` pre-check.
pub type Fb = Code;

/// One-line forwarding wrapper around `&dyn Admit` so owned `Stages.admit` can be returned as
/// `Box<dyn Admit + 'a>` from [`KindRow::admit`].
pub struct BorrowedAdmit<'a>(pub &'a dyn Admit);

impl Admit for BorrowedAdmit<'_> {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn plan(
        &self,
        proposal: &Proposal,
        edits: &fieldbook_core::pipeline::Edits,
        view: &fieldbook_core::pipeline::CorpusView,
        extraction: Option<&fieldbook_core::pipeline::VerifiedExtraction>,
    ) -> Result<fieldbook_core::pipeline::AdmitOutcome, AdmitError> {
        self.0.plan(proposal, edits, view, extraction)
    }
}

/// Environment passed to [`KindRow::admit`] when constructing a kind's admission adapter.
pub struct AdmitEnv<'a> {
    /// Process/filesystem boundary seam.
    pub world: &'a dyn World,
    /// Loaded Corpus model.
    pub model: &'a Model,
    /// Effective policy in force.
    pub policy: &'a EffectivePolicy,
    /// Pipeline stages owning the default admission adapter.
    pub stages: &'a Stages,
}

/// One built proposal kind registered for `queue show`, `queue review`, and `queue accept`.
pub struct KindRow {
    /// Proposal kind keyword (`"new_source"`, `"new_version"`, ...).
    pub name: &'static str,
    /// Verifies that the candidate source named by the proposal still matches what was proposed.
    pub check_source: fn(&Ctx, &Proposal) -> Result<(), Fb>,
    /// Builds the [`Admit`] adapter for this proposal kind.
    #[expect(
        clippy::type_complexity,
        reason = "exact KindRow.admit signature specified by review-queue step 9"
    )]
    pub admit: for<'a> fn(&'a AdmitEnv<'a>, &Proposal) -> Result<Box<dyn Admit + 'a>, AdmitError>,
    /// Idempotent cleanup executed after `queue.accept` under the borrowed exclusive store lease.
    pub after_accept: fn(&Ctx, &Proposal, &StoreLease) -> Result<(), String>,
    /// Optional custom renderer for a kind's own body table on `queue show` / `queue accept`.
    pub describe: Option<fn(&Proposal) -> Vec<String>>,
}

/// Built proposal kinds supported by this binary (`new_source` and `new_version`).
pub const KINDS: &[KindRow] = &[
    KindRow {
        name: "new_source",
        check_source: check_inbox_source,
        admit: admit_source,
        after_accept: after_accept_source,
        describe: None,
    },
    KindRow {
        name: "new_version",
        check_source: check_inbox_source,
        admit: admit_source,
        after_accept: after_accept_source,
        describe: None,
    },
];

/// Looks up a built kind in [`KINDS`] by its lowercase keyword.
#[must_use]
pub fn find_kind(name: &str) -> Option<&'static KindRow> {
    KINDS.iter().find(|row| row.name == name)
}

/// Looks up a kind in an explicit `table` slice (used by tests injecting custom rows).
#[must_use]
pub fn find_kind_in<'a>(table: &'a [KindRow], name: &str) -> Option<&'a KindRow> {
    table.iter().find(|row| row.name == name)
}

fn check_inbox_source(ctx: &Ctx, proposal: &Proposal) -> Result<(), Fb> {
    let Some(cand) = proposal.candidate.as_ref() else {
        return Err(Code::Fb0820);
    };
    let path = ctx.io.state_dir().join("inbox").join(&cand.file);
    let Ok(Some(bytes)) = ctx.io.read_file(&path) else {
        return Err(Code::Fb0820);
    };
    let actual = Sha256::digest(&bytes);
    if actual.as_str() != cand.sha256 {
        return Err(Code::Fb0820);
    }
    Ok(())
}

fn admit_source<'a>(
    env: &'a AdmitEnv<'a>,
    _proposal: &Proposal,
) -> Result<Box<dyn Admit + 'a>, AdmitError> {
    Ok(Box::new(BorrowedAdmit(env.stages.admit.as_ref())))
}

fn after_accept_source(ctx: &Ctx, proposal: &Proposal, lease: &StoreLease) -> Result<(), String> {
    let Some(cand) = proposal.candidate.as_ref() else {
        return Ok(());
    };
    let state_audited = ctx
        .journal
        .state_scope(lease)
        .map_err(|err| format!("staging cleanup could not acquire state scope: {err}"))?;
    crate::io::queue::remove_staging_dir(ctx.io, &state_audited, &cand.sha256)
        .map_err(|err| format!("could not remove staging/{}: {err}", cand.sha256))
}
