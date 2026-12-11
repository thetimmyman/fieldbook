//! `ask --note`: file a verified answer into the review queue as a `note` proposal
//! (`model-handoff-ask` step 10).
//!
//! **Responsibility.** Builds a `proposal_version = 1` `note` proposal carrying the answer's
//! saved `request_labels`, sorted store-qualified `provenance` (`ItemRef`s), all eight `[note]`
//! keys, and `[ai]` call provenance (`seq`, `adapter`, `template = "ask@1"`, `output_sha256`),
//! appends `queue.propose` before writing `queue/P-nnnn.toml`, and refuses to write when any
//! citation fails or nothing verifies.
//!
//! **Rules.** Never loosens `request_labels` or infers provenance from the reply text; always
//! preserves the saved request labels and input `ItemRef`s in `[note]` and `[ai]` so
//! company-derived notes wait until an authorized target accepts them, while scanning the reply
//! body and question with `labels::markings_in` under the active policy to tighten top-level
//! `proposal.labels`, the `queue.propose` journal payload, and the `labels::git_guard` (`FB0415`)
//! check before appending `queue.propose` or writing `queue/P-nnnn.toml`. Never writes under
//! `corpus/`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use fieldbook_core::asked;
use fieldbook_core::assist::CiteReport;
use fieldbook_core::audit::kind::{ProposalId, QueueAdapters, QueuePayload};
use fieldbook_core::audit::vocab::PROPOSAL_KIND_WORDS;
use fieldbook_core::audit::{EventPayload, RefuseAbout, Sha256, Via, Word};
use fieldbook_core::check::{Code, Model};
use fieldbook_core::cite::KeyKind;
use fieldbook_core::labels::{
    self, ItemRef, LabelGraph, LabelId, LabelNode, LabelSet, Ledger, OWNER_SUPPLIED, StoreId,
};
use fieldbook_core::pipeline::proposal::{
    AiCall, AiRecord, Links, Proposal, ProposalBody, ProposalKind, ProposalState,
};
use fieldbook_core::pipeline::queue::next_id;
use fieldbook_core::policy::EffectivePolicy;
use fieldbook_core::schema::RefId;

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
    /// Proposal was refused by destination store admission (`FB0412`); nothing was written to `queue/`.
    StoreRefused(String),
    /// Proposal was refused at the Git boundary (`FB0415`); nothing was written to `queue/`.
    GitRefused(String),
}

/// Acyclic label dependency graph over a live [`Model`] shared by note admission and backup
/// classification of Ask/Handoff/queue/call artifacts.
///
/// Mirrors [`fieldbook_core::egress::LabelledView`]'s dependency hierarchy strictly downward
/// (`Fragment -> Page -> (Glossary | Conflict) -> Claim -> (Source | Question)`) so every
/// linked dependency (including conflict `claim_ids`, `evidence`, and `question_id`, glossary
/// `source_ref`, and page citations/terms/questions/conflicts) propagates its live effective
/// labels without introducing mutual-reference cycles.
pub(crate) struct ProvenanceLabelGraph<'a> {
    model: &'a Model,
    ledgers: BTreeMap<StoreId, Ledger>,
    empty: Ledger,
}

impl<'a> ProvenanceLabelGraph<'a> {
    pub(crate) fn new(model: &'a Model) -> Self {
        let mut ledgers = BTreeMap::new();
        for store in StoreId::ALL {
            let rel = format!("{}/labels.csv", store.as_str());
            let ledger = match model.tree().get_bytes(&rel) {
                Some(bytes) => match std::str::from_utf8(bytes) {
                    Ok(text) => Ledger::parse(text).unwrap_or_else(Ledger::broken),
                    Err(_) => Ledger::parse("\0").unwrap_or_else(Ledger::broken),
                },
                None => Ledger::empty(),
            };
            ledgers.insert(store, ledger);
        }
        Self {
            model,
            ledgers,
            empty: Ledger::default(),
        }
    }
}

fn parse_handling(items: &[String]) -> LabelSet {
    if items.is_empty() {
        return LabelSet::unlabelled();
    }
    let mut ids = Vec::with_capacity(items.len());
    for item in items {
        let Ok(id) = LabelId::parse(item) else {
            return LabelSet::unlabelled();
        };
        ids.push(id);
    }
    LabelSet::from_ids(ids)
}

fn push_ref_id(deps: &mut BTreeSet<ItemRef>, r: &RefId) {
    match r {
        RefId::Claim(cid) => {
            deps.insert(ItemRef::new(StoreId::Corpus, cid.as_str().to_owned()));
        }
        RefId::SourceVersion(vid) => {
            deps.insert(ItemRef::new(StoreId::Corpus, vid.as_str().to_owned()));
        }
    }
}

impl LabelGraph for ProvenanceLabelGraph<'_> {
    fn node(&self, item: &ItemRef) -> Option<LabelNode> {
        if item.store != StoreId::Corpus {
            return None;
        }
        if let Some((base, _)) = item.id.split_once('#') {
            let base = ItemRef::new(StoreId::Corpus, base.to_owned());
            self.node(&base)?;
            return Some(LabelNode::new(LabelSet::public(), vec![base]));
        }
        let id = item.id.as_str();
        let model = self.model;

        // 1. Sources and source versions (leaf).
        let versions: Vec<LabelSet> = model
            .sources()
            .iter()
            .filter(|s| {
                s.value.source_id.as_str() == id
                    || format!("{}-v{}", s.value.source_id, s.value.version) == id
            })
            .map(|s| parse_handling(&s.value.handling))
            .collect();
        if let Some(first) = versions.first() {
            let own = versions
                .iter()
                .fold(first.clone(), |acc, set| acc.union(set));
            return Some(LabelNode::new(own, Vec::new()));
        }

        // 2. Questions (leaf).
        if model
            .questions()
            .iter()
            .any(|q| q.value.question_id.as_str() == id)
        {
            return Some(LabelNode::new(LabelSet::public(), Vec::new()));
        }

        // 3. Claims -> source version / source + question.
        if let Some(claim) = model
            .claims()
            .iter()
            .find(|c| c.value.claim_id.as_str() == id)
        {
            let mut deps = BTreeSet::new();
            match (&claim.value.source_id, claim.value.version) {
                (Some(source), Some(version)) => {
                    deps.insert(ItemRef::new(
                        StoreId::Corpus,
                        format!("{source}-v{version}"),
                    ));
                }
                (Some(source), None) => {
                    deps.insert(ItemRef::new(StoreId::Corpus, source.as_str().to_owned()));
                }
                (None, _) => {}
            }
            if let Some(ref qid) = claim.value.question_id {
                deps.insert(ItemRef::new(StoreId::Corpus, qid.as_str().to_owned()));
            }
            return Some(LabelNode::new(
                LabelSet::public(),
                deps.into_iter().collect(),
            ));
        }

        // 4. Conflicts -> linked claim_ids, evidence (claims + source versions), and question_id.
        if let Some(conflict) = model
            .conflicts()
            .iter()
            .find(|c| c.value.conflict_id.as_str() == id)
        {
            let mut deps = BTreeSet::new();
            for cid in &conflict.value.claim_ids {
                deps.insert(ItemRef::new(StoreId::Corpus, cid.as_str().to_owned()));
            }
            for ev in &conflict.value.evidence {
                push_ref_id(&mut deps, ev);
            }
            if let Some(ref qid) = conflict.value.question_id {
                deps.insert(ItemRef::new(StoreId::Corpus, qid.as_str().to_owned()));
            }
            return Some(LabelNode::new(
                LabelSet::public(),
                deps.into_iter().collect(),
            ));
        }

        // 5. Glossary terms -> source_ref (claims + source versions).
        if let Some(term) = model
            .glossary()
            .iter()
            .find(|t| t.value.term_id.as_str() == id)
        {
            let mut deps = BTreeSet::new();
            for r in &term.value.source_ref {
                push_ref_id(&mut deps, r);
            }
            return Some(LabelNode::new(
                LabelSet::public(),
                deps.into_iter().collect(),
            ));
        }

        // 6. Pages -> own handling + terms, questions, conflicts, and inline citations.
        if let Some(page) = model.pages().iter().find(|p| p.id.as_str() == id) {
            let mut deps = BTreeSet::new();
            for tid in &page.meta.terms {
                deps.insert(ItemRef::new(StoreId::Corpus, tid.as_str().to_owned()));
            }
            for qid in &page.meta.questions {
                deps.insert(ItemRef::new(StoreId::Corpus, qid.as_str().to_owned()));
            }
            for xid in &page.meta.conflicts {
                deps.insert(ItemRef::new(StoreId::Corpus, xid.as_str().to_owned()));
            }
            for cite in model.citations(&page.id) {
                match cite.key_kind {
                    KeyKind::Version | KeyKind::Claim | KeyKind::Question | KeyKind::Conflict => {
                        deps.insert(ItemRef::new(StoreId::Corpus, cite.key.clone()));
                    }
                    KeyKind::Note => {}
                }
            }
            return Some(LabelNode::new(
                parse_handling(&page.meta.handling),
                deps.into_iter().collect(),
            ));
        }

        None
    }

    fn ledger(&self, store: StoreId) -> &Ledger {
        self.ledgers.get(&store).unwrap_or(&self.empty)
    }
}

/// Files `input` as a waiting `note` proposal in `queue/P-nnnn.toml` when its citation report has
/// zero unresolved citations, at least one verified citation (or abstention where
/// `!report.nothing_verifies()`), its effective labels (saved request labels united with current
/// provenance labels from `model`'s label graph and any markings in the reply or question) pass
/// ADR 0004 transit destination admission (`FB0412`), and the effective labels pass
/// `labels::git_guard` (`FB0415`).
///
/// # Errors
///
/// Returns an I/O or journal error string when queue allocation, Git-context resolution,
/// refusal/propose journaling, or atomic proposal writing fails.
pub fn write_note(
    world: &dyn World,
    model: &Model,
    effective: &EffectivePolicy,
    input: &NoteInput<'_>,
) -> Result<NoteOutcome, String> {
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

    // Never loosen saved `request_labels`: resolve every saved provenance input (including linked
    // conflict claims/evidence, glossary source refs, and page citations) against the current
    // label graph, adding `unlabelled` for any unresolved reference or corrupt ledger, and union
    // any markings found in the reply body or question under the active policy.
    let graph = ProvenanceLabelGraph::new(model);
    let marking_rules = effective.marking_rules();
    let mut effective_labels = asked::resolve(input.request_labels, input.provenance, &graph);
    if let Some(found) = labels::markings_in(input.body, &marking_rules) {
        effective_labels = effective_labels.union(&found);
    }
    if let Some(found) = labels::markings_in(input.question, &marking_rules) {
        effective_labels = effective_labels.union(&found);
    }

    let lease = world.write_lease().map_err(|err| err.to_string())?;
    let journal = crate::io::state::open(world, world.state_dir(), Via::Cli)
        .map_err(|err| err.to_string())?;

    let used_ids =
        crate::io::queue::all_proposal_ids(world.state_dir()).map_err(|err| err.to_string())?;
    let new_id = next_id(&used_ids).map_err(|err| err.to_string())?;
    let path = crate::io::queue::waiting_path(world.state_dir(), &new_id);

    let output_sha = Sha256::digest(input.body.as_bytes());

    // ADR 0004 §4 transit admission: `state/queue` is a transit store, so a proposal is admitted
    // only when at least one eligible destination content store (`corpus`, `working`, and `overlay`
    // when a company store is present) can hold its non-request labels. `owner-supplied` is
    // request-only and never appears in content-store `holds`.
    let non_request: Vec<LabelId> = effective_labels
        .ids()
        .iter()
        .filter(|id| **id != OWNER_SUPPLIED)
        .cloned()
        .collect();
    let content_labels = if non_request.is_empty() {
        LabelSet::public()
    } else {
        LabelSet::from_ids(non_request)
    };
    let mut eligible_stores = vec![StoreId::Corpus, StoreId::Working];
    if world.has_company_store() {
        eligible_stores.push(StoreId::Overlay);
    }
    let admitted_by_any = eligible_stores
        .iter()
        .any(|store| labels::admit(&content_labels, &effective.store_rule(store)).is_ok());
    if !admitted_by_any {
        let about = RefuseAbout {
            sha256: Some(output_sha),
            labels: Some(effective_labels.clone()),
            ..RefuseAbout::default()
        };
        journal
            .refuse(Some("ask"), Code::Fb0412, Word::new_static("store"), &about)
            .map_err(|err| err.to_string())?;
        return Ok(NoteOutcome::StoreRefused(format!(
            "error[{}]: note proposal refused by store admission (no eligible store holds {})",
            Code::Fb0412.id(),
            content_labels.to_cell()
        )));
    }

    let git_ctx = crate::io::root::git_context(world, &path).map_err(|err| err.to_string())?;
    if let Err(refusal) = labels::git_guard(&effective_labels, git_ctx) {
        let about = RefuseAbout {
            sha256: Some(output_sha),
            labels: Some(refusal.labels.clone()),
            ..RefuseAbout::default()
        };
        journal
            .refuse(Some("ask"), refusal.code, Word::new_static("git"), &about)
            .map_err(|err| err.to_string())?;
        return Ok(NoteOutcome::GitRefused(format!(
            "error[{}]: note proposal refused by Git boundary",
            refusal.code.id()
        )));
    }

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

    let output_sha256 = output_sha.as_str().to_owned();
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
        labels: effective_labels,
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

    Ok(NoteOutcome::Written { id: new_id, path })
}
