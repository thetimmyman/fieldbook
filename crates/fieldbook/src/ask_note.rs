//! `ask --note`: file a verified answer into the review queue as a `note` proposal
//! (`model-handoff-ask` step 10).
//!
//! **Responsibility.** Builds a `proposal_version = 1` `note` proposal carrying the answer's
//! saved `request_labels`, sorted store-qualified `provenance` (`ItemRef`s), all eight `[note]`
//! keys, and `[ai]` call provenance (`seq`, `adapter`, `template = "ask@1"`, `output_sha256`),
//! appends `queue.propose` before writing `queue/P-nnnn.toml`, and refuses to write when any
//! citation fails or nothing verifies.
//!
//! **Rules.** Never infers labels or provenance from the reply text; always carries the saved
//! request labels and input `ItemRef`s so company-derived notes wait until an authorized target
//! accepts them. Never writes under `corpus/`.

use std::collections::BTreeSet;
use std::path::PathBuf;

use fieldbook_core::assist::CiteReport;
use fieldbook_core::audit::kind::{ProposalId, QueueAdapters, QueuePayload};
use fieldbook_core::audit::vocab::PROPOSAL_KIND_WORDS;
use fieldbook_core::audit::{EventPayload, Sha256, Via, Word};
use fieldbook_core::labels::{ItemRef, LabelId, LabelSet};
use fieldbook_core::pipeline::proposal::{
    AiCall, AiRecord, Links, Proposal, ProposalBody, ProposalKind, ProposalState,
};
use fieldbook_core::pipeline::queue::next_id;

use crate::World;

/// Maximum Unicode scalar count for the display-only `[note].title`.
pub const NOTE_TITLE_MAX_CHARS: usize = 80;

/// Inputs needed to file a `note` proposal from a verified answer.
///
/// Carries only saved request metadata and answer provenance — never inferred from `body`.
#[derive(Debug, Clone)]
pub struct NoteInput<'a> {
    /// Target area code (from `--scope area:<code>`, the scoped page's area, or the ask sidecar).
    pub area: &'a str,
    /// Original question text (retained in memory for endpoint answers, or read from sidecar).
    pub question: &'a str,
    /// Answer body text.
    pub body: &'a str,
    /// Saved request labels from `ModelAnswer::request_labels()`.
    pub request_labels: &'a LabelSet,
    /// Saved input references from `ModelAnswer::input_refs()`.
    pub provenance: &'a [ItemRef],
    /// Context unit identifiers from the request or ticket.
    pub context_ids: &'a [String],
    /// Adapter identifier (`handoff@1` or endpoint adapter id).
    pub adapter: &'a str,
    /// Journal sequence number of the `ai.paste` or `ai.call` event.
    pub call_seq: u64,
    /// Citation check report over `body`.
    pub report: &'a CiteReport,
}

/// Outcome of attempting to file a `note` proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteOutcome {
    /// Proposal written to `queue/P-nnnn.toml` and `queue.propose` appended.
    Written {
        /// Allocated proposal identifier (`P-nnnn`).
        id: String,
        /// Full path to the written proposal file.
        path: PathBuf,
    },
    /// Answer did not pass citation verification; nothing was written.
    Refused(String),
}

/// Files `input` as a waiting `note` proposal in `queue/P-nnnn.toml` when its citation report has
/// zero unresolved citations and at least one verified citation (or abstention where
/// `!report.nothing_verifies()`).
///
/// # Errors
///
/// Returns an I/O or journal error string when queue allocation, `queue.propose` append, or
/// atomic proposal writing fails.
pub fn write_note(world: &dyn World, input: &NoteInput<'_>) -> Result<NoteOutcome, String> {
    if input.report.unresolved > 0 {
        return Ok(NoteOutcome::Refused(format!(
            "note not written: {} of {} citations do not resolve",
            input.report.unresolved, input.report.total
        )));
    }
    if input.report.nothing_verifies() {
        return Ok(NoteOutcome::Refused(format!(
            "note not written: 0 of {} citations resolve",
            input.report.total
        )));
    }

    let lease = world.write_lease().map_err(|err| err.to_string())?;
    let journal = crate::io::state::open(world, world.state_dir(), Via::Cli)
        .map_err(|err| err.to_string())?;

    let used_ids =
        crate::io::queue::all_proposal_ids(world.state_dir()).map_err(|err| err.to_string())?;
    let new_id = next_id(&used_ids).map_err(|err| err.to_string())?;

    let sorted_provenance: Vec<ItemRef> = input
        .provenance
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let sorted_context: Vec<String> = input
        .context_ids
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let label_strings: Vec<toml::Value> = input
        .request_labels
        .ids()
        .iter()
        .map(LabelId::as_str)
        .map(|s| toml::Value::String(s.to_owned()))
        .collect();

    let provenance_values: Vec<toml::Value> = sorted_provenance
        .iter()
        .map(|item| {
            let mut tbl = toml::Table::new();
            tbl.insert(
                "store".to_owned(),
                toml::Value::String(item.store.as_str().to_owned()),
            );
            tbl.insert("id".to_owned(), toml::Value::String(item.id.clone()));
            toml::Value::Table(tbl)
        })
        .collect();

    let title: String = input.question.chars().take(NOTE_TITLE_MAX_CHARS).collect();

    let mut note_table = toml::Table::new();
    note_table.insert(
        "area".to_owned(),
        toml::Value::String(input.area.to_owned()),
    );
    note_table.insert("title".to_owned(), toml::Value::String(title));
    note_table.insert(
        "question".to_owned(),
        toml::Value::String(input.question.to_owned()),
    );
    note_table.insert(
        "context".to_owned(),
        toml::Value::Array(
            sorted_context
                .into_iter()
                .map(toml::Value::String)
                .collect(),
        ),
    );
    note_table.insert(
        "body".to_owned(),
        toml::Value::String(input.body.to_owned()),
    );
    note_table.insert(
        "origin".to_owned(),
        toml::Value::String("ai_drafted".to_owned()),
    );
    note_table.insert(
        "request_labels".to_owned(),
        toml::Value::Array(label_strings),
    );
    note_table.insert(
        "provenance".to_owned(),
        toml::Value::Array(provenance_values),
    );

    let output_sha256 = Sha256::digest(input.body.as_bytes()).as_str().to_owned();
    let ai = AiRecord {
        request_labels: input.request_labels.clone(),
        inputs: sorted_provenance,
        calls: vec![AiCall {
            seq: input.call_seq,
            adapter: input.adapter.to_owned(),
            template: "ask@1".to_owned(),
            output_sha256,
        }],
        dropped: 0,
    };

    let proposal = Proposal {
        id: new_id.clone(),
        state: ProposalState::Proposed,
        kind: ProposalKind::Note,
        labels: input.request_labels.clone(),
        writer: journal.writer(),
        origin: None,
        candidate: None,
        extraction: None,
        source_choice: None,
        body: ProposalBody::Opaque(note_table),
        hints: Vec::new(),
        links: Links::default(),
        ai: Some(ai),
    };

    let proposal_id = ProposalId::parse(&new_id).map_err(|err| err.to_string())?;
    let proposal_kind = Word::from_closed(ProposalKind::Note.as_str(), PROPOSAL_KIND_WORDS)
        .map_err(|err| err.to_string())?;
    let queue_payload = QueuePayload {
        labels: proposal.labels.clone(),
        proposal: proposal_id,
        proposal_kind,
        sha256: None,
        adapters: QueueAdapters::default(),
    };

    // Append `queue.propose` BEFORE writing `queue/P-nnnn.toml`.
    journal
        .append_payload(EventPayload::QueuePropose {
            queue: queue_payload,
        })
        .map_err(|err| err.to_string())?;

    let state_audited = journal.state_scope(&lease).map_err(|err| err.to_string())?;
    crate::io::queue::write_proposal(world, &state_audited, &proposal)
        .map_err(|err| err.to_string())?;

    let path = world.state_dir().join(format!("queue/{new_id}.toml"));
    Ok(NoteOutcome::Written { id: new_id, path })
}
