//! Four-stage intake pipeline orchestrator (`review-queue` step 4, AD-01).
//!
//! **Responsibility.** Own the stage adapter instances ([`Stages`]) and sequence classification,
//! correlation, suggestion validation, origin-precedence filtering, and proposal assembly in
//! [`run_pipeline`].
//!
//! **Rules.** Never names a model transport, HTTP client, or AI gate.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use fieldbook_core::check::{Code, Model};
use fieldbook_core::extraction::{self, Extractor, thin_page_numbers};
use fieldbook_core::ids::{QuestionId, SourceId, VersionId};
use fieldbook_core::pipeline::admit::{Admit, CorpusAdd};
use fieldbook_core::pipeline::bm25_index::Bm25Index;
use fieldbook_core::pipeline::candidate::{Candidate, SuggestField, Vocab};
use fieldbook_core::pipeline::correlate::ExactIdsBm25;
use fieldbook_core::pipeline::proposal::{
    CandidateMeta, ExtractionMeta, Judged, Links, Proposal, ProposalBody, ProposalHint,
    ProposalState, RelatedLink, SourceChoice,
};
use fieldbook_core::pipeline::rules::{Rules, RulesFile};
use fieldbook_core::pipeline::suggest::{
    By, Classifier, Correlator, LinkKind, StageError, Support, validate,
};
use fieldbook_core::pipeline::view::CorpusView;
use fieldbook_core::ports::HandoffTicket;
use fieldbook_core::ports::index::IndexPort;
use fieldbook_core::quote;

/// Function pointer type of [`extraction::select`].
pub type ExtractorChooser = fn(&str, &[u8]) -> Option<&'static dyn Extractor>;

/// Owned adapters for one run of the intake pipeline.
///
/// `staged@1` is intentionally not part of [`Stages`]: `propose.rs` replays staged output when
/// `<state>/staging/<sha256>/extraction.toml` already exists and calls `stages.extractors`
/// otherwise.
pub struct Stages {
    /// Core extractor selector (`extraction::select` by default).
    pub extractors: ExtractorChooser,
    /// Metadata field classifier (`rules@1` by default).
    pub classifier: Box<dyn Classifier>,
    /// Corpus correlator (`exact-ids+bm25@1` by default).
    pub correlator: Box<dyn Correlator>,
    /// Read-only search index passed to every `correlate` call (`bm25f@1` by default).
    pub index: Box<dyn IndexPort>,
    /// Store admission planner (`corpus-add@1` by default).
    pub admit: Box<dyn Admit>,
}

impl Stages {
    /// Builds the default Day-1 pipeline stages for `model`:
    /// core extractors, `rules@1` (loaded from `corpus/pipeline/rules.toml` when present),
    /// `exact-ids+bm25@1`, `Bm25Index::public(model)` (`bm25f@1`), and `corpus-add@1`.
    #[must_use]
    pub fn defaults(model: &Model) -> Self {
        let rules_file = model
            .tree()
            .get_bytes("corpus/pipeline/rules.toml")
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .and_then(|text| RulesFile::parse(text, &Vocab::from_schema()).ok())
            .unwrap_or_default();
        Self {
            extractors: extraction::select,
            classifier: Box::new(Rules::new(rules_file)),
            correlator: Box::new(ExactIdsBm25),
            index: Box::new(Bm25Index::public(model)),
            admit: Box::new(CorpusAdd),
        }
    }
}

/// Result of running [`run_pipeline`] over one [`Candidate`].
#[expect(
    clippy::large_enum_variant,
    reason = "Outcome is returned once per candidate by value per review-queue step 4"
)]
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// The candidate's SHA-256 already exists in `sources.csv`.
    Present(VersionId),
    /// A validated proposal ready for queue persistence, with the count of dropped suggestions.
    Proposed {
        /// Assembled proposal (callers assign its final `id` and `extraction.adapter` if staged).
        proposal: Proposal,
        /// Number of suggestions or hints dropped by validation or `by = origin` precedence.
        dropped: usize,
    },
}

/// Typed stage error returned by [`run_pipeline`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    /// A stage failed with diagnostic `code` (`stage` is `"classify"` or `"correlate"`).
    Failed(Code, &'static str),
    /// A stage deferred execution to a Handoff ticket.
    Deferred(HandoffTicket),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Failed(code, stage) => write!(f, "{stage} failed ({code})"),
            Self::Deferred(ticket) => write!(f, "deferred ({})", ticket.id),
        }
    }
}

impl std::error::Error for RunError {}

/// Sequences hash check, classification, correlation, validation, `by = origin` precedence,
/// `Answers -> purpose` derivation, and [`Proposal`] assembly (`review-queue` step 4).
///
/// # Errors
///
/// Returns [`RunError::Failed`] when a stage returns [`StageError::Failed`], or
/// [`RunError::Deferred`] when a stage returns [`StageError::Deferred`].
pub fn run_pipeline(
    stages: &Stages,
    view: &CorpusView,
    candidate: &Candidate,
) -> Result<Outcome, RunError> {
    if let Some(existing) = view.has_hash(&candidate.sha256) {
        return Ok(Outcome::Present(existing));
    }

    let vocab = Vocab::from_schema();

    let suggestions = stages
        .classifier
        .classify(candidate, &vocab)
        .map_err(|err| match err {
            StageError::Failed(code) => RunError::Failed(code, "classify"),
            StageError::Deferred(ticket) => RunError::Deferred(ticket),
        })?;

    let links = stages
        .correlator
        .correlate(candidate, view, stages.index.as_ref())
        .map_err(|err| match err {
            StageError::Failed(code) => RunError::Failed(code, "correlate"),
            StageError::Deferred(ticket) => RunError::Deferred(ticket),
        })?;

    if let Some(present_link) = links.iter().find(|l| l.kind == LinkKind::Present)
        && let Ok(vid) = VersionId::parse(&present_link.target)
    {
        return Ok(Outcome::Present(vid));
    }

    let mut dropped = 0usize;
    let mut row: BTreeMap<SuggestField, Judged> = BTreeMap::new();
    let mut origin_fields: BTreeSet<SuggestField> = BTreeSet::new();

    // First pass: validate and keep `by = origin` declarations so owner declarations beat guesses.
    for suggestion in &suggestions.fields {
        if suggestion.by != By::Origin {
            continue;
        }
        if validate(suggestion, candidate, &vocab).is_err() {
            dropped += 1;
            continue;
        }
        if origin_fields.insert(suggestion.field) {
            row.insert(
                suggestion.field,
                Judged {
                    value: suggestion.value.clone(),
                    by: suggestion.by.clone(),
                    because: format_support_list(&suggestion.support),
                    rule: suggestion.rule.clone(),
                },
            );
        }
    }

    // Second pass: validate every remaining suggestion; drop failures and fields set by `origin`.
    for suggestion in &suggestions.fields {
        if suggestion.by == By::Origin {
            continue;
        }
        if validate(suggestion, candidate, &vocab).is_err() {
            dropped += 1;
            continue;
        }
        if origin_fields.contains(&suggestion.field) {
            dropped += 1;
            continue;
        }
        row.entry(suggestion.field).or_insert_with(|| Judged {
            value: suggestion.value.clone(),
            by: suggestion.by.clone(),
            because: format_support_list(&suggestion.support),
            rule: suggestion.rule.clone(),
        });
    }

    // Validate hints (non-builtin label with valid support on candidate).
    let mut hints = Vec::new();
    for hint in &suggestions.hints {
        if hint.label.is_builtin() || !support_holds(&hint.support, candidate, &hint.by) {
            dropped += 1;
            continue;
        }
        hints.push(ProposalHint {
            label: hint.label.clone(),
            by: hint.by.clone(),
            because: hint.support.as_text(),
        });
    }

    // Assemble correlation links, preserving all `version_of` alternatives.
    let source_choice = SourceChoice::from_links(&links);
    let kind = source_choice.effective_kind();

    let mut proposal_links = Links::default();
    let mut seen_version_of = BTreeSet::new();
    let mut seen_answers = BTreeSet::new();
    let mut purpose_from_answers: Option<Judged> = None;

    for link in &links {
        match link.kind {
            LinkKind::Present => {}
            LinkKind::VersionOf => {
                if let Ok(sid) = SourceId::parse(&link.target)
                    && seen_version_of.insert(sid.clone())
                {
                    proposal_links.version_of.push(sid);
                }
            }
            LinkKind::Related => {
                let score = link.support.iter().find_map(|s| match s {
                    Support::Id { score, .. } if *score > 0 => Some(*score),
                    _ => None,
                });
                proposal_links.related.push(RelatedLink {
                    target: link.target.clone(),
                    score,
                });
            }
            LinkKind::Answers => {
                if seen_answers.insert(link.target.clone()) {
                    proposal_links.answers.push(link.target.clone());
                }
                if purpose_from_answers.is_none()
                    && let Ok(qid) = QuestionId::parse(&link.target)
                    && let Some(q_row) = view.question(&qid)
                {
                    purpose_from_answers = Some(Judged {
                        value: q_row.question.clone(),
                        by: link.by.clone(),
                        because: format_support_list(&link.support),
                        rule: None,
                    });
                }
            }
        }
    }

    if let Some(purpose_judged) = purpose_from_answers {
        if origin_fields.contains(&SuggestField::Purpose) {
            dropped += 1;
        } else {
            row.entry(SuggestField::Purpose).or_insert(purpose_judged);
        }
    }

    let extraction = candidate.extraction.as_ref().map(|ext| {
        let pages = u32::try_from(ext.pages.len()).unwrap_or(u32::MAX);
        let thin_pages = if ext.table.is_some() {
            Vec::new()
        } else {
            thin_page_numbers(&ext.pages)
        };
        ExtractionMeta {
            adapter: format!("{}@1", ext.method),
            method: ext.method.to_owned(),
            pages,
            thin_pages,
        }
    });

    let proposal = Proposal {
        id: "P-0001".to_owned(),
        state: ProposalState::Proposed,
        kind,
        labels: candidate.labels.clone(),
        writer: 0,
        origin: candidate.origin.clone(),
        candidate: Some(CandidateMeta {
            file: candidate.file.clone(),
            sha256: candidate.sha256.clone(),
            bytes: candidate.bytes,
        }),
        extraction,
        source_choice: Some(source_choice),
        body: ProposalBody::Row(row),
        hints,
        links: proposal_links,
        ai: None,
    };

    Ok(Outcome::Proposed { proposal, dropped })
}

fn format_support_list(supports: &[Support]) -> String {
    supports
        .iter()
        .map(Support::as_text)
        .collect::<Vec<_>>()
        .join("; ")
}

fn support_holds(support: &Support, candidate: &Candidate, by: &By) -> bool {
    match support {
        Support::Quote { page, quote: text } => {
            if *page == 0 {
                return false;
            }
            let Some(ext) = candidate.extraction.as_ref() else {
                return false;
            };
            let Some(page_entry) = ext.pages.iter().find(|p| p.number == *page) else {
                return false;
            };
            quote::find(text, &[page_entry.text.as_str()], 1..=1).is_some()
        }
        Support::Id { id, .. } => !id.is_empty(),
        Support::Origin { system, stream } => {
            *by == By::Origin
                && candidate
                    .origin
                    .as_ref()
                    .is_some_and(|o| o.system == *system && o.stream == *stream)
        }
    }
}
