//! Pure planner for `fieldbook verify` over several claims.
//!
//! **Responsibility.** Resolves a selection (claim ids, and pages with their exceptions) to a
//! list of claims, applies the single-claim rules of [`crate::verify`] to each, and plans one
//! rewrite of `claims.csv` that records them all.
//!
//! **Rules.** Pure: no I/O, no clock. A selection is verified whole or not at all: one
//! ineligible claim refuses the plan and names every such claim. A page selects only its
//! claims that are still `unchecked`; an exception must name a claim a page selected, so a
//! mistyped exception never verifies the claim it meant to leave out.

use std::collections::BTreeSet;
use std::fmt;

use crate::audit::{Role, Sha256, request_sha256};
use crate::check::Model;
use crate::cite::lexer::KeyKind;
use crate::date::CivilDate;
use crate::ids::PageId;
use crate::schema::vocab::Verification;
use crate::verify::{CLAIMS_PATH, Refusal, Shown, after_bytes_of, eligible, evidence_sha256};

/// What the person named on the command line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection {
    /// Claim ids named one by one.
    pub claims: Vec<String>,
    /// Page ids whose unchecked claims are selected.
    pub pages: Vec<String>,
    /// Claim ids left out of the pages' claims.
    pub except: Vec<String>,
}

/// Why a selection cannot be planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManyRefusal {
    /// The selection names no claim and no page.
    Empty,
    /// `--except` was given without a page.
    ExceptWithoutPage,
    /// A page id that is not a page of the Corpus.
    UnknownPage(String),
    /// An exception that no named page selected.
    ExceptNotSelected(String),
    /// Every claim the pages cite is already checked or excepted.
    NothingToVerify,
    /// A refusal that concerns the whole request (role, registers, rewrite).
    Whole(Refusal),
    /// The claims that may not be verified, each with its reason.
    Claims(Vec<Refusal>),
}

impl fmt::Display for ManyRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("verify needs a claim id or `--page PAGE-ID`"),
            Self::ExceptWithoutPage => f.write_str("`--except` needs `--page PAGE-ID`"),
            Self::UnknownPage(id) => write!(f, "no page `{id}` in the Corpus"),
            Self::ExceptNotSelected(id) => write!(
                f,
                "`--except {id}` names a claim that no named page selects; nothing was written"
            ),
            Self::NothingToVerify => {
                f.write_str("nothing to verify: the selection holds no unchecked claim")
            }
            Self::Whole(refusal) => write!(f, "{refusal}"),
            Self::Claims(refusals) => {
                for refusal in refusals {
                    writeln!(f, "{refusal}")?;
                }
                write!(
                    f,
                    "{} claim(s) may not be verified; nothing was written. Leave them out with `--except`",
                    refusals.len()
                )
            }
        }
    }
}

impl std::error::Error for ManyRefusal {}

/// A planned verification of several claims, ready for one confirmation and one write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManyPlan {
    /// What the reviewer is shown, one entry per claim, in selection order.
    pub shown: Vec<Shown>,
    /// The verification date.
    pub on: CivilDate,
    /// The role verifying the claims.
    pub role: Role,
    /// Repository-relative path of the register being rewritten.
    pub path: String,
    /// Full replacement bytes for `claims.csv` in normal form.
    pub bytes: Vec<u8>,
    /// SHA-256 over the evidence digests of the claims, in selection order.
    pub evidence_sha256: Sha256,
}

impl ManyPlan {
    /// The claim ids, in selection order.
    #[must_use]
    pub fn ids(&self) -> Vec<&str> {
        self.shown.iter().map(|s| s.claim_id.as_str()).collect()
    }

    /// The list presented before the question: one line per claim.
    #[must_use]
    pub fn summary(&self) -> String {
        let mut out = String::new();
        for shown in &self.shown {
            let version = if shown.version.is_empty() {
                "-"
            } else {
                &shown.version
            };
            let locator = if shown.locator.is_empty() {
                "-"
            } else {
                &shown.locator
            };
            out.push_str(&format!(
                "{}  {version}  {locator}  {}\n",
                shown.claim_id, shown.statement
            ));
        }
        out
    }

    /// The one confirmation question.
    #[must_use]
    pub fn question(&self) -> String {
        format!(
            "Verified these {} claims at their locators on {}? Type yes",
            self.shown.len(),
            self.on
        )
    }

    /// SHA-256 over [`Self::summary`] and [`Self::question`].
    #[must_use]
    pub fn confirmation_sha256(&self) -> Sha256 {
        let mut bytes = self.summary().into_bytes();
        bytes.extend_from_slice(self.question().as_bytes());
        Sha256::digest(&bytes)
    }
}

/// Resolve a selection to claim ids: the named claims first, then each page's unchecked claims
/// in reading order, without the exceptions and without repeats.
///
/// # Errors
///
/// Returns [`ManyRefusal`] for an empty selection, an exception without a page, an unknown
/// page, an exception no page selected, or a selection that holds no claim.
pub fn resolve(model: &Model, selection: &Selection) -> Result<Vec<String>, ManyRefusal> {
    if selection.claims.is_empty() && selection.pages.is_empty() {
        return Err(ManyRefusal::Empty);
    }
    if selection.pages.is_empty() && !selection.except.is_empty() {
        return Err(ManyRefusal::ExceptWithoutPage);
    }

    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut ids: Vec<String> = Vec::new();
    for id in &selection.claims {
        if seen.insert(id.clone()) {
            ids.push(id.clone());
        }
    }

    let except: BTreeSet<&str> = selection.except.iter().map(String::as_str).collect();
    let mut excepted: BTreeSet<&str> = BTreeSet::new();
    for page in &selection.pages {
        let Some(page_id) = PageId::parse(page)
            .ok()
            .filter(|pid| model.pages().iter().any(|entry| entry.id == *pid))
        else {
            return Err(ManyRefusal::UnknownPage(page.clone()));
        };
        for citation in model.citations(&page_id) {
            if citation.key_kind != KeyKind::Claim {
                continue;
            }
            let unchecked = model.claims().iter().any(|c| {
                c.value.claim_id.to_string() == citation.key
                    && c.value.verification == Verification::Unchecked
            });
            if !unchecked {
                continue;
            }
            if let Some(hit) = except.get(citation.key.as_str()) {
                excepted.insert(hit);
                continue;
            }
            if seen.insert(citation.key.clone()) {
                ids.push(citation.key.clone());
            }
        }
    }

    if let Some(stray) = selection
        .except
        .iter()
        .find(|id| !excepted.contains(id.as_str()))
    {
        return Err(ManyRefusal::ExceptNotSelected(stray.clone()));
    }
    if ids.is_empty() {
        return Err(ManyRefusal::NothingToVerify);
    }
    Ok(ids)
}

/// Plan the verification of the given claims as one rewrite of `claims.csv`.
///
/// # Errors
///
/// Returns [`ManyRefusal::Claims`] naming every claim the single-claim rules refuse, or
/// [`ManyRefusal::Whole`] when the role, a register or the rewrite refuses the request.
pub fn plan(
    model: &Model,
    ids: &[String],
    on: CivilDate,
    role: Role,
) -> Result<ManyPlan, ManyRefusal> {
    if role == Role::Agent {
        return Err(ManyRefusal::Whole(Refusal::NoRole));
    }
    if ids.is_empty() {
        return Err(ManyRefusal::NothingToVerify);
    }

    let mut shown = Vec::with_capacity(ids.len());
    let mut refused = Vec::new();
    for id in ids {
        match eligible(model, id, on, role) {
            Ok((one, _)) => shown.push(one),
            Err(Refusal::MissingRegister) => {
                return Err(ManyRefusal::Whole(Refusal::MissingRegister));
            }
            Err(refusal) => refused.push(refusal),
        }
    }
    if !refused.is_empty() {
        return Err(ManyRefusal::Claims(refused));
    }

    let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    let bytes = after_bytes_of(model, &refs, on, role).map_err(ManyRefusal::Whole)?;
    let evidence = evidence_of(model, ids).map_err(ManyRefusal::Whole)?;

    Ok(ManyPlan {
        shown,
        on,
        role,
        path: CLAIMS_PATH.to_owned(),
        bytes,
        evidence_sha256: evidence,
    })
}

/// SHA-256 over the evidence digests of `ids`, in order; unchanged by the verification itself.
///
/// # Errors
///
/// As [`evidence_sha256`] for the first claim that fails.
pub fn evidence_of(model: &Model, ids: &[String]) -> Result<Sha256, Refusal> {
    let mut joined = String::new();
    for id in ids {
        let one = evidence_sha256(model, id)?;
        joined.push_str(id);
        joined.push('=');
        joined.push_str(one.as_str());
        joined.push('\n');
    }
    request_sha256(&[("evidence", joined.as_bytes())])
        .map_err(|e| Refusal::Unplannable(e.to_string()))
}
