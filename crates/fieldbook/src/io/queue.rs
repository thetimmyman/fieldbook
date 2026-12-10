//! Queue folder, staging folder, acceptance-intent, and confirmed-snapshot persistence
//! (`review-queue` steps 3, 18, 21, 23, 26).
//!
//! **Responsibility.** Single I/O owner for `<state>/queue/`, `<state>/queue/done/`,
//! `<state>/queue/acceptance.toml`, `<state>/queue/confirmed/<id>.toml`, and
//! `<state>/staging/<sha256>/`. Also applies a `Vec<PlannedWrite>` in order through
//! `world.write_file`.

#![expect(
    clippy::disallowed_methods,
    reason = "io::queue lists queue directories inside the state folder"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use fieldbook_core::CivilDate;
use fieldbook_core::audit::kind::{AdapterId, ProposalId, QueueAdapters};
use fieldbook_core::audit::{
    CorpusPath, LabelId, LabelSet, RecordRef, Sha256, StoreId, Verb, WriteFile,
};
use fieldbook_core::extraction::{
    Extraction, ExtractionToml, PageText, TableMeta, Unit, build_record, methods, page_stem,
};
use fieldbook_core::ids::SourceId;
use fieldbook_core::labels::dependencies::ItemRef;
use fieldbook_core::pipeline::admit::{Edits, PlannedWrite, WriteSource};
use fieldbook_core::pipeline::candidate::{SuggestField, VerifiedExtraction};
use fieldbook_core::pipeline::proposal::{Proposal, ProposalState, SourceChoice};
use fieldbook_core::pipeline::queue::{Header, count_waiting, parse_header};

use crate::World;
use crate::io::{Audited, Disk, Error, WorldError};

/// Logical State-relative path of the text-free acceptance intent file.
pub const ACCEPTANCE_INTENT_REL: &str = "queue/acceptance.toml";

/// Logical State-relative folder prefix for confirmed acceptance snapshots.
pub const CONFIRMED_DIR_REL: &str = "queue/confirmed";

/// Phases persisted in [`AcceptanceIntent`] so interrupted acceptances resume without
/// repeating completed steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AcceptancePhase {
    /// Confirmed snapshot and acceptance intent persisted; content write not yet completed.
    Confirmed,
    /// Content `write.end` completed (or empty-plan ready); `queue.accept` not yet appended.
    WriteEnded,
    /// `queue.accept` appended; `after_accept` cleanup and `done` move remain.
    Accepted,
    /// `after_accept` completed; `done` move and retirement remain.
    CleanedUp,
    /// Proposal moved to `queue/done/`; retiring confirmed snapshot and intent remains.
    MovedDone,
}

impl AcceptancePhase {
    /// Canonical lowercase TOML word.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::WriteEnded => "write_ended",
            Self::Accepted => "accepted",
            Self::CleanedUp => "cleaned_up",
            Self::MovedDone => "moved_done",
        }
    }

    /// Parses one of the five closed phase words.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "confirmed" => Some(Self::Confirmed),
            "write_ended" => Some(Self::WriteEnded),
            "accepted" => Some(Self::Accepted),
            "cleaned_up" => Some(Self::CleanedUp),
            "moved_done" => Some(Self::MovedDone),
            _ => None,
        }
    }
}

/// Text-free recovery intent persisted at `<state>/queue/acceptance.toml` (`schema = 1`).
///
/// Holds no proposal prose, field values, or outside paths—only typed identifiers, digests,
/// dates, labels, adapter ids, canonical corpus paths, and phase state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcceptanceIntent {
    /// Schema version (`1`).
    pub schema: u32,
    /// Proposal identifier (`P-nnnn`).
    pub proposal: ProposalId,
    /// Effective selected proposal kind word (`new_source`, `new_version`, ...).
    pub proposal_kind: String,
    /// Destination store (`corpus` or `overlay`).
    pub store: StoreId,
    /// Operation verb (`queue accept`).
    pub verb: Verb,
    /// Subject digest of the operation key.
    pub subject_sha256: Sha256,
    /// Normalized request digest binding all behavior-changing inputs.
    pub request_sha256: Sha256,
    /// Digest of the planned write set (paths, hashes, labels, affected).
    pub planned_hash: Sha256,
    /// Sorted, distinct allocated/affected record references.
    pub allocated_ids: Vec<RecordRef>,
    /// Civil date on which the acceptance was originally planned.
    pub planned_on: CivilDate,
    /// Exact SHA-256 of `<state>/queue/confirmed/<proposal>.toml` bytes.
    pub confirmed_sha256: Sha256,
    /// Effective handling labels of the accepted content and queue event.
    pub labels: LabelSet,
    /// Number of human edits (including a changed source choice).
    pub edited_count: u64,
    /// Optional candidate file SHA-256 (present for file-backed kinds, absent otherwise).
    pub candidate_sha256: Option<Sha256>,
    /// Versioned adapter identifiers by pipeline role.
    pub adapters: QueueAdapters,
    /// Current durable completion phase.
    pub phase: AcceptancePhase,
    /// Planned files in write order (canonical corpus path + expected after-bytes SHA-256).
    pub files: Vec<WriteFile>,
}

impl AcceptanceIntent {
    /// Serializes this intent to canonical text-free TOML.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "schema = {}", self.schema);
        let _ = writeln!(out, "proposal = \"{}\"", self.proposal);
        let _ = writeln!(out, "proposal_kind = \"{}\"", self.proposal_kind);
        let _ = writeln!(out, "store = \"{}\"", self.store.as_str());
        let _ = writeln!(out, "verb = \"{}\"", self.verb);
        let _ = writeln!(out, "subject_sha256 = \"{}\"", self.subject_sha256);
        let _ = writeln!(out, "request_sha256 = \"{}\"", self.request_sha256);
        let _ = writeln!(out, "planned_hash = \"{}\"", self.planned_hash);
        let alloc: Vec<String> = self
            .allocated_ids
            .iter()
            .map(|r| format!("\"{r}\""))
            .collect();
        let _ = writeln!(out, "allocated_ids = [{}]", alloc.join(", "));
        let _ = writeln!(out, "planned_on = \"{}\"", self.planned_on);
        let _ = writeln!(out, "confirmed_sha256 = \"{}\"", self.confirmed_sha256);
        let labels: Vec<String> = self
            .labels
            .ids()
            .iter()
            .map(|l| format!("\"{}\"", l.as_str()))
            .collect();
        let _ = writeln!(out, "labels = [{}]", labels.join(", "));
        let _ = writeln!(out, "edited_count = {}", self.edited_count);
        if let Some(sha) = &self.candidate_sha256 {
            let _ = writeln!(out, "candidate_sha256 = \"{sha}\"");
        }
        let _ = writeln!(out, "phase = \"{}\"", self.phase.as_str());

        out.push_str("\n[adapters]\n");
        if let Some(id) = &self.adapters.extractor {
            let _ = writeln!(out, "extractor = \"{id}\"");
        }
        if let Some(id) = &self.adapters.classifier {
            let _ = writeln!(out, "classifier = \"{id}\"");
        }
        if let Some(id) = &self.adapters.correlator {
            let _ = writeln!(out, "correlator = \"{id}\"");
        }
        if let Some(id) = &self.adapters.admit {
            let _ = writeln!(out, "admit = \"{id}\"");
        }
        if let Some(id) = &self.adapters.decide {
            let _ = writeln!(out, "decide = \"{id}\"");
        }

        for file in &self.files {
            out.push_str("\n[[file]]\n");
            let _ = writeln!(out, "path = \"{}\"", file.path);
            let _ = writeln!(out, "sha256 = \"{}\"", file.sha256);
        }
        out
    }

    /// Parses and strictly validates an [`AcceptanceIntent`] from TOML text.
    ///
    /// # Errors
    ///
    /// Returns a descriptive message when `text` is malformed, uses an unknown key, or violates
    /// any text-free typed invariant.
    pub fn parse_toml(text: &str) -> Result<Self, String> {
        let tbl: toml::Table = toml::from_str(text).map_err(|e| format!("invalid TOML: {e}"))?;
        for k in tbl.keys() {
            if !matches!(
                k.as_str(),
                "schema"
                    | "proposal"
                    | "proposal_kind"
                    | "store"
                    | "verb"
                    | "subject_sha256"
                    | "request_sha256"
                    | "planned_hash"
                    | "allocated_ids"
                    | "planned_on"
                    | "confirmed_sha256"
                    | "labels"
                    | "edited_count"
                    | "candidate_sha256"
                    | "phase"
                    | "adapters"
                    | "file"
            ) {
                return Err(format!("unknown key `{k}` in acceptance intent"));
            }
        }

        let schema = req_u32(&tbl, "schema")?;
        if schema != 1 {
            return Err(format!("unsupported acceptance intent schema `{schema}`"));
        }
        let proposal = ProposalId::parse(req_str(&tbl, "proposal")?).map_err(|e| e.to_string())?;
        let proposal_kind_raw = req_str(&tbl, "proposal_kind")?;
        if !fieldbook_core::audit::vocab::PROPOSAL_KIND_WORDS.contains(&proposal_kind_raw) {
            return Err(format!("unknown proposal_kind `{proposal_kind_raw}`"));
        }
        let store_raw = req_str(&tbl, "store")?;
        let store = StoreId::from_root_name(store_raw)
            .ok_or_else(|| format!("unknown store `{store_raw}`"))?;
        let verb = Verb::parse(req_str(&tbl, "verb")?).map_err(|e| e.to_string())?;
        let subject_sha256 = req_sha(&tbl, "subject_sha256")?;
        let request_sha256 = req_sha(&tbl, "request_sha256")?;
        let planned_hash = req_sha(&tbl, "planned_hash")?;

        let alloc_arr = tbl
            .get("allocated_ids")
            .and_then(toml::Value::as_array)
            .ok_or_else(|| "missing `allocated_ids`".to_owned())?;
        let mut allocated_ids = Vec::with_capacity(alloc_arr.len());
        for v in alloc_arr {
            let s = v
                .as_str()
                .ok_or_else(|| "allocated_ids must be strings".to_owned())?;
            allocated_ids.push(RecordRef::parse(s).map_err(|e| e.to_string())?);
        }
        for pair in allocated_ids.windows(2) {
            if pair[0] >= pair[1] {
                return Err("allocated_ids must be sorted and distinct".to_owned());
            }
        }

        let planned_on = CivilDate::parse(req_str(&tbl, "planned_on")?)
            .map_err(|_| "invalid `planned_on` date".to_owned())?;
        let confirmed_sha256 = req_sha(&tbl, "confirmed_sha256")?;
        let labels = req_label_set(&tbl, "labels")?;
        let edited_count = req_u64(&tbl, "edited_count")?;
        let candidate_sha256 = match tbl.get("candidate_sha256") {
            Some(v) => {
                let s = v
                    .as_str()
                    .ok_or_else(|| "`candidate_sha256` must be a string".to_owned())?;
                Some(Sha256::parse(s).map_err(|e| e.to_string())?)
            }
            None => None,
        };
        let phase_raw = req_str(&tbl, "phase")?;
        let phase = AcceptancePhase::parse(phase_raw)
            .ok_or_else(|| format!("unknown phase `{phase_raw}`"))?;

        let adapters = parse_adapters_table(&tbl)?;

        let mut files = Vec::new();
        if let Some(arr) = tbl.get("file") {
            let arr = arr
                .as_array()
                .ok_or_else(|| "`file` must be an array".to_owned())?;
            for item in arr {
                let f = item
                    .as_table()
                    .ok_or_else(|| "`file` entry must be a table".to_owned())?;
                for k in f.keys() {
                    if !matches!(k.as_str(), "path" | "sha256") {
                        return Err(format!("unknown key `{k}` in `[[file]]`"));
                    }
                }
                let path = CorpusPath::parse(req_str(f, "path")?).map_err(|e| e.to_string())?;
                let sha = req_sha(f, "sha256")?;
                files.push(WriteFile::new(path.as_str(), sha.as_str()));
            }
        }

        Ok(Self {
            schema,
            proposal,
            proposal_kind: proposal_kind_raw.to_owned(),
            store,
            verb,
            subject_sha256,
            request_sha256,
            planned_hash,
            allocated_ids,
            planned_on,
            confirmed_sha256,
            labels,
            edited_count,
            candidate_sha256,
            adapters,
            phase,
            files,
        })
    }
}

/// Labelled confirmed acceptance snapshot persisted at `<state>/queue/confirmed/<id>.toml`
/// (`review-queue` step 26).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmedSnapshot {
    /// Schema version (`1`).
    pub schema: u32,
    /// Proposal identifier (`P-nnnn`).
    pub proposal: ProposalId,
    /// Exact SHA-256 of the waiting proposal bytes confirmed by the person.
    pub proposal_sha256: Sha256,
    /// Normalized request digest matching [`AcceptanceIntent::request_sha256`].
    pub request_sha256: Sha256,
    /// Effective labels of the confirmed content (including markings found in edited fields).
    pub labels: LabelSet,
    /// Retained input references for backup label propagation.
    pub inputs: Vec<ItemRef>,
    /// Final human edits and source choice confirmed at the prompt.
    pub edits: Edits,
}

impl ConfirmedSnapshot {
    /// Serializes this snapshot to canonical TOML bytes.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "schema = {}", self.schema);
        let _ = writeln!(out, "proposal = \"{}\"", self.proposal);
        let _ = writeln!(out, "proposal_sha256 = \"{}\"", self.proposal_sha256);
        let _ = writeln!(out, "request_sha256 = \"{}\"", self.request_sha256);
        let labels: Vec<String> = self
            .labels
            .ids()
            .iter()
            .map(|l| format!("\"{}\"", l.as_str()))
            .collect();
        let _ = writeln!(out, "labels = [{}]", labels.join(", "));
        if !self.inputs.is_empty() {
            let items: Vec<String> = self
                .inputs
                .iter()
                .map(|item| {
                    format!(
                        "{{ store = \"{}\", id = {} }}",
                        item.store.as_str(),
                        toml::Value::String(item.id.clone())
                    )
                })
                .collect();
            let _ = writeln!(out, "inputs = [{}]", items.join(", "));
        }
        if let Some(choice) = &self.edits.source_choice {
            out.push_str("\n[source_choice]\n");
            let _ = writeln!(out, "kind = \"{}\"", choice.as_kind_str());
            if let SourceChoice::Existing(id) = choice {
                let _ = writeln!(out, "id = \"{}\"", id.as_str());
            }
        }
        if !self.edits.fields.is_empty() {
            out.push_str("\n[edits]\n");
            for (field, val) in &self.edits.fields {
                let _ = writeln!(
                    out,
                    "{} = {}",
                    field.as_str(),
                    toml::Value::String(val.clone())
                );
            }
        }
        out
    }

    /// Parses and strictly validates a [`ConfirmedSnapshot`] from TOML text.
    ///
    /// # Errors
    ///
    /// Returns a descriptive error string on malformed TOML, unknown keys, or invalid values.
    pub fn parse_toml(text: &str) -> Result<Self, String> {
        let tbl: toml::Table = toml::from_str(text).map_err(|e| format!("invalid TOML: {e}"))?;
        for k in tbl.keys() {
            if !matches!(
                k.as_str(),
                "schema"
                    | "proposal"
                    | "proposal_sha256"
                    | "request_sha256"
                    | "labels"
                    | "inputs"
                    | "source_choice"
                    | "edits"
            ) {
                return Err(format!("unknown key `{k}` in confirmed snapshot"));
            }
        }
        let schema = req_u32(&tbl, "schema")?;
        if schema != 1 {
            return Err(format!("unsupported confirmed snapshot schema `{schema}`"));
        }
        let proposal = ProposalId::parse(req_str(&tbl, "proposal")?).map_err(|e| e.to_string())?;
        let proposal_sha256 = req_sha(&tbl, "proposal_sha256")?;
        let request_sha256 = req_sha(&tbl, "request_sha256")?;
        let labels = req_label_set(&tbl, "labels")?;

        let mut inputs = Vec::new();
        if let Some(val) = tbl.get("inputs") {
            let arr = val
                .as_array()
                .ok_or_else(|| "`inputs` must be an array".to_owned())?;
            for item in arr {
                let it = item
                    .as_table()
                    .ok_or_else(|| "input entry must be a table".to_owned())?;
                for k in it.keys() {
                    if !matches!(k.as_str(), "store" | "id") {
                        return Err(format!("unknown key `{k}` in confirmed input"));
                    }
                }
                let store_raw = req_str(it, "store")?;
                let store = StoreId::from_root_name(store_raw)
                    .ok_or_else(|| format!("unknown input store `{store_raw}`"))?;
                let id = req_str(it, "id")?;
                if id.is_empty() {
                    return Err("input id must not be empty".to_owned());
                }
                inputs.push(ItemRef::new(store, id));
            }
        }

        let source_choice = if let Some(val) = tbl.get("source_choice") {
            let sc = val
                .as_table()
                .ok_or_else(|| "`source_choice` must be a table".to_owned())?;
            for k in sc.keys() {
                if !matches!(k.as_str(), "kind" | "id") {
                    return Err(format!("unknown key `{k}` in `source_choice`"));
                }
            }
            match req_str(sc, "kind")? {
                "unresolved" => {
                    if sc.contains_key("id") {
                        return Err("`source_choice.id` forbidden for unresolved".to_owned());
                    }
                    Some(SourceChoice::Unresolved)
                }
                "new" => {
                    if sc.contains_key("id") {
                        return Err("`source_choice.id` forbidden for new".to_owned());
                    }
                    Some(SourceChoice::New)
                }
                "existing" => {
                    let id = SourceId::parse(req_str(sc, "id")?)
                        .map_err(|e| format!("invalid source_choice.id: {e}"))?;
                    Some(SourceChoice::Existing(id))
                }
                other => return Err(format!("unknown source_choice kind `{other}`")),
            }
        } else {
            None
        };

        let mut fields = BTreeMap::new();
        if let Some(val) = tbl.get("edits") {
            let ed = val
                .as_table()
                .ok_or_else(|| "`edits` must be a table".to_owned())?;
            for (k, v) in ed {
                let field =
                    SuggestField::parse(k).ok_or_else(|| format!("unknown edit field `{k}`"))?;
                let s = v
                    .as_str()
                    .ok_or_else(|| format!("edit `{k}` must be a string"))?;
                fields.insert(field, s.to_owned());
            }
        }

        Ok(Self {
            schema,
            proposal,
            proposal_sha256,
            request_sha256,
            labels,
            inputs,
            edits: Edits {
                fields,
                source_choice,
            },
        })
    }
}

/// Path to `<state>/queue/<id>.toml`.
#[must_use]
pub fn waiting_path(state_dir: &Path, id: &str) -> PathBuf {
    state_dir.join("queue").join(format!("{id}.toml"))
}

/// Path to `<state>/queue/done/<id>.toml`.
#[must_use]
pub fn done_path(state_dir: &Path, id: &str) -> PathBuf {
    state_dir
        .join("queue")
        .join("done")
        .join(format!("{id}.toml"))
}

/// Path to `<state>/queue/acceptance.toml`.
#[must_use]
pub fn acceptance_intent_path(state_dir: &Path) -> PathBuf {
    state_dir.join(ACCEPTANCE_INTENT_REL)
}

/// Path to `<state>/queue/confirmed/<id>.toml`.
#[must_use]
pub fn confirmed_snapshot_path(state_dir: &Path, id: &str) -> PathBuf {
    state_dir.join(CONFIRMED_DIR_REL).join(format!("{id}.toml"))
}

/// Path to `<state>/staging/<sha256>`.
#[must_use]
pub fn staging_dir(state_dir: &Path, sha256: &str) -> PathBuf {
    state_dir.join("staging").join(sha256)
}

fn list_proposal_ids_in(dir: &Path) -> Result<Vec<String>, WorldError> {
    let entries = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(WorldError::new(dir, err.to_string())),
    };
    let mut ids = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|err| WorldError::new(dir, err.to_string()))?;
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|err| WorldError::new(&path, err.to_string()))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if let Some(stem) = name.strip_suffix(".toml")
            && ProposalId::parse(stem).is_ok()
        {
            ids.push(stem.to_owned());
        }
    }
    ids.sort();
    Ok(ids)
}

/// Lists sorted proposal ids (`P-nnnn`) in `queue/` (waiting) and `queue/done/` (completed).
///
/// # Errors
///
/// Returns [`WorldError`] if either directory exists and cannot be read.
pub fn list_proposal_ids(state_dir: &Path) -> Result<(Vec<String>, Vec<String>), WorldError> {
    let waiting = list_proposal_ids_in(&state_dir.join("queue"))?;
    let done = list_proposal_ids_in(&state_dir.join("queue/done"))?;
    Ok((waiting, done))
}

/// Returns every proposal id found in `queue/` and `queue/done/` for `next_id`.
///
/// # Errors
///
/// Returns [`WorldError`] if reading the queue directories fails.
pub fn all_proposal_ids(state_dir: &Path) -> Result<Vec<String>, WorldError> {
    let (mut waiting, done) = list_proposal_ids(state_dir)?;
    waiting.extend(done);
    waiting.sort();
    waiting.dedup();
    Ok(waiting)
}

/// Reads proposal headers from `queue/` (and `queue/done/` when `include_done` is `true`) using
/// [`parse_header`], never parsing proposal bodies.
///
/// # Errors
///
/// Returns [`WorldError`] if a directory cannot be listed or a proposal file cannot be read or
/// fails header parsing.
pub fn read_headers(state_dir: &Path, include_done: bool) -> Result<Vec<Header>, WorldError> {
    let (waiting, done) = list_proposal_ids(state_dir)?;
    let mut headers = Vec::new();
    for id in waiting {
        let path = waiting_path(state_dir, &id);
        let text = std::fs::read_to_string(&path)
            .map_err(|err| WorldError::new(&path, err.to_string()))?;
        let header =
            parse_header(&id, &text).map_err(|err| WorldError::new(&path, err.to_string()))?;
        headers.push(header);
    }
    if include_done {
        for id in done {
            let path = done_path(state_dir, &id);
            let text = std::fs::read_to_string(&path)
                .map_err(|err| WorldError::new(&path, err.to_string()))?;
            let header =
                parse_header(&id, &text).map_err(|err| WorldError::new(&path, err.to_string()))?;
            headers.push(header);
        }
    }
    Ok(headers)
}

/// Best-effort count of waiting (`proposed`) proposals for `status` (`read_state_summary`).
///
/// Absent or unreadable files add nothing and never return an error.
#[must_use]
pub fn read_waiting_count(state_dir: &Path) -> usize {
    let Ok(ids) = list_proposal_ids_in(&state_dir.join("queue")) else {
        return 0;
    };
    let mut headers = Vec::new();
    for id in ids {
        let path = waiting_path(state_dir, &id);
        if let Ok(text) = std::fs::read_to_string(&path)
            && let Ok(header) = parse_header(&id, &text)
        {
            headers.push(header);
        }
    }
    count_waiting(&headers)
}

/// Reads a single proposal by `id` from `queue/<id>.toml` or `queue/done/<id>.toml` through
/// `world.read_file`.
///
/// Validates `id` with [`ProposalId::parse`] up front before constructing any filesystem path.
/// Returns `Ok(Some((proposal, raw_bytes, is_done)))`, or `Ok(None)` when absent in both folders.
///
/// # Errors
///
/// Returns [`WorldError`] on invalid proposal id, I/O failure, invalid UTF-8, or strict proposal
/// parse failure.
pub fn read_proposal(
    world: &dyn World,
    id: &str,
) -> Result<Option<(Proposal, Vec<u8>, bool)>, WorldError> {
    let parsed_id = ProposalId::parse(id).map_err(|err| {
        WorldError::new(
            world.state_dir().join("queue"),
            format!("invalid proposal id `{id}`: {err}"),
        )
    })?;
    let id = parsed_id.as_str();
    let w_path = waiting_path(world.state_dir(), id);
    if let Some(bytes) = world.read_file(&w_path)? {
        let text = String::from_utf8(bytes.clone())
            .map_err(|err| WorldError::new(&w_path, format!("invalid UTF-8: {err}")))?;
        let proposal =
            Proposal::parse(id, &text).map_err(|err| WorldError::new(&w_path, err.to_string()))?;
        return Ok(Some((proposal, bytes, false)));
    }
    let d_path = done_path(world.state_dir(), id);
    if let Some(bytes) = world.read_file(&d_path)? {
        let text = String::from_utf8(bytes.clone())
            .map_err(|err| WorldError::new(&d_path, format!("invalid UTF-8: {err}")))?;
        let proposal =
            Proposal::parse(id, &text).map_err(|err| WorldError::new(&d_path, err.to_string()))?;
        return Ok(Some((proposal, bytes, true)));
    }
    Ok(None)
}

/// Checks whether a proposal with candidate `sha256` already exists in `queue/` (waiting) or as
/// `rejected` in `queue/done/`.
///
/// # Errors
///
/// Returns [`WorldError`] if queue headers cannot be read.
pub fn find_existing_for_hash(
    state_dir: &Path,
    sha256: &str,
) -> Result<Option<(String, ProposalState)>, WorldError> {
    let (waiting, done) = list_proposal_ids(state_dir)?;
    for id in waiting {
        let path = waiting_path(state_dir, &id);
        let text = std::fs::read_to_string(&path)
            .map_err(|err| WorldError::new(&path, err.to_string()))?;
        let header =
            parse_header(&id, &text).map_err(|err| WorldError::new(&path, err.to_string()))?;
        if header.sha256.as_deref() == Some(sha256) {
            return Ok(Some((header.id, header.state)));
        }
    }
    for id in done {
        let path = done_path(state_dir, &id);
        let text = std::fs::read_to_string(&path)
            .map_err(|err| WorldError::new(&path, err.to_string()))?;
        let header =
            parse_header(&id, &text).map_err(|err| WorldError::new(&path, err.to_string()))?;
        if header.sha256.as_deref() == Some(sha256) && header.state == ProposalState::Rejected {
            return Ok(Some((header.id, ProposalState::Rejected)));
        }
    }
    Ok(None)
}

/// Atomically writes `proposal` to `<state>/queue/<id>.toml` under `audited`.
///
/// # Errors
///
/// Returns [`WorldError`] if the write fails.
pub fn write_proposal(
    world: &dyn World,
    audited: &Audited,
    proposal: &Proposal,
) -> Result<Sha256, WorldError> {
    let parsed_id = ProposalId::parse(&proposal.id).map_err(|err| {
        WorldError::new(
            world.state_dir().join("queue"),
            format!("invalid proposal id `{}`: {err}", proposal.id),
        )
    })?;
    let path = waiting_path(world.state_dir(), parsed_id.as_str());
    let rendered = proposal.render();
    world.write_file(audited, &path, rendered.as_bytes())
}

/// Writes `ext` into `<state>/staging/<sha256>/` (`pNNNN.txt` files and `extraction.toml`)
/// atomically under `audited`.
///
/// # Errors
///
/// Returns [`WorldError`] if writing any file fails.
pub fn write_staging(
    world: &dyn World,
    audited: &Audited,
    sha256: &str,
    adapter_id: &str,
    ext: &Extraction,
) -> Result<(), WorldError> {
    let (tool, tool_ver) = adapter_id.split_once('@').unwrap_or((ext.method, "1"));
    let record = build_record(ext, tool, tool_ver, sha256, &BTreeMap::new());
    let dir = staging_dir(world.state_dir(), sha256);
    for page in &ext.pages {
        let stem = page_stem(page.number);
        let path = dir.join(format!("{stem}.txt"));
        world.write_file(audited, &path, page.text.as_bytes())?;
    }
    let toml_path = dir.join("extraction.toml");
    let toml_text = record.render();
    world.write_file(audited, &toml_path, toml_text.as_bytes())?;
    Ok(())
}

/// Returns `true` when `<state>/staging/<sha256>/extraction.toml` exists.
#[must_use]
pub fn has_staging(world: &dyn World, sha256: &str) -> bool {
    world.exists(&staging_dir(world.state_dir(), sha256).join("extraction.toml"))
}

/// Reads and strictly verifies `<state>/staging/<sha256>/` through `world.read_file` and
/// [`VerifiedExtraction::verify`].
///
/// Never silently falls back on missing or malformed staged files.
///
/// # Errors
///
/// Returns [`WorldError`] if `extraction.toml` or any page file is missing, unreadable, or
/// fails [`VerifiedExtraction::verify`].
pub fn read_verified_extraction(
    world: &dyn World,
    sha256: &str,
) -> Result<VerifiedExtraction, WorldError> {
    let dir = staging_dir(world.state_dir(), sha256);
    let toml_path = dir.join("extraction.toml");
    let toml_bytes = world
        .read_file(&toml_path)?
        .ok_or_else(|| WorldError::new(&toml_path, "missing staged extraction.toml"))?;
    let toml_text = std::str::from_utf8(&toml_bytes)
        .map_err(|err| WorldError::new(&toml_path, format!("invalid UTF-8: {err}")))?;
    let record = ExtractionToml::parse(toml_text)
        .map_err(|err| WorldError::new(&toml_path, format!("invalid extraction.toml: {err}")))?;

    let mut page_files = BTreeMap::new();
    for num in 1..=record.page_count {
        let stem = page_stem(num);
        let page_path = dir.join(format!("{stem}.txt"));
        let bytes = world.read_file(&page_path)?.ok_or_else(|| {
            WorldError::new(&page_path, format!("missing staged page `{stem}.txt`"))
        })?;
        page_files.insert(stem, bytes);
    }

    VerifiedExtraction::verify(sha256, &toml_bytes, page_files)
        .map_err(|err| WorldError::new(&toml_path, format!("staging verification failed: {err}")))
}

/// Converts a verified staged extraction back into an [`Extraction`] for `staged@1` replay
/// through classification and correlation.
///
/// # Errors
///
/// Returns [`WorldError`] if any page file is not valid UTF-8.
pub fn extraction_from_verified(
    verified: &VerifiedExtraction,
    state_dir: &Path,
) -> Result<Extraction, WorldError> {
    let rec = verified.record();
    let dir = staging_dir(state_dir, verified.original_sha256());
    let mut pages = Vec::with_capacity(usize::try_from(rec.page_count).unwrap_or(0));
    for num in 1..=rec.page_count {
        let stem = page_stem(num);
        let bytes = verified
            .page_bytes()
            .get(&stem)
            .ok_or_else(|| WorldError::new(dir.join(format!("{stem}.txt")), "missing page"))?;
        let text = String::from_utf8(bytes.clone()).map_err(|err| {
            WorldError::new(
                dir.join(format!("{stem}.txt")),
                format!("invalid UTF-8: {err}"),
            )
        })?;
        pages.push(PageText { number: num, text });
    }
    let method: &'static str = match rec.method.name() {
        methods::HTML_STRIP => methods::HTML_STRIP,
        methods::CSV_ROWS => methods::CSV_ROWS,
        methods::XLSX_SHEETS => methods::XLSX_SHEETS,
        methods::PDFTOTEXT_LAYOUT => methods::PDFTOTEXT_LAYOUT,
        methods::SUPPLIED => methods::SUPPLIED,
        _ => methods::PLAIN,
    };
    let table = if rec.unit == Unit::Window {
        Some(TableMeta {
            window_rows: rec.window_rows.unwrap_or(0),
            row_count: rec.row_count.unwrap_or(0),
            values_only: rec.values_only,
            values: rec.values.unwrap_or_default(),
            flags: rec.flags.clone(),
            sheets: rec.sheets.values().cloned().collect(),
        })
    } else {
        None
    };
    Ok(Extraction {
        method,
        pages,
        table,
    })
}

/// Moves a finished proposal (`accepted` or `rejected`) from `queue/` to `queue/done/` without
/// mutating `queue/<id>.toml` in place.
///
/// Writes `finished.render()` to a staged sibling temp file inside `queue/done/`, atomically
/// renames that staged file into `queue/done/<id>.toml` via `world.rename`, and only after the
/// done copy is durable removes the original waiting `queue/<id>.toml`.
///
/// Idempotent during crash recovery: if `queue/done/<id>.toml` already exists with matching
/// bytes, retires any leftover waiting copy and staged temp file and succeeds without error.
///
/// # Errors
///
/// Returns [`WorldError`] if the proposal id is invalid, writing or renaming fails, the waiting
/// proposal is missing when `queue/done/<id>.toml` is absent, or an unrelated file already stands
/// at `queue/done/<id>.toml`.
pub fn move_to_done(
    world: &dyn World,
    audited: &Audited,
    finished: &Proposal,
) -> Result<(), WorldError> {
    let parsed_id = ProposalId::parse(&finished.id).map_err(|err| {
        WorldError::new(
            world.state_dir().join("queue"),
            format!("invalid proposal id `{}`: {err}", finished.id),
        )
    })?;
    let id = parsed_id.as_str();
    let from = waiting_path(world.state_dir(), id);
    let to = done_path(world.state_dir(), id);
    let staged_name = format!(".{id}.done.tmp");
    let staged = world
        .state_dir()
        .join("queue")
        .join("done")
        .join(&staged_name);
    let rendered = finished.render();
    let disk = Disk::with_state(world.tree_root(), world.state_dir());
    let from_rel = Path::new("queue").join(format!("{id}.toml"));
    let staged_rel = Path::new("queue").join("done").join(&staged_name);

    if let Some(existing) = world.read_file(&to)? {
        if existing == rendered.as_bytes() {
            crate::io::dirs::remove_state_file(audited, &disk.roots().state, &from_rel)?;
            crate::io::dirs::remove_state_file(audited, &disk.roots().state, &staged_rel)?;
            return Ok(());
        }
        return Err(Error::OutOfScope(to));
    }

    if !world.exists(&from) {
        return Err(WorldError::new(&from, "waiting proposal file is missing"));
    }

    world.write_file(audited, &staged, rendered.as_bytes())?;
    if let Err(err) = world.rename(audited, &staged, &to) {
        let _ = crate::io::dirs::remove_state_file(audited, &disk.roots().state, &staged_rel);
        return Err(err);
    }
    crate::io::dirs::remove_state_file(audited, &disk.roots().state, &from_rel)
}

/// Removes `<state>/staging/<sha256>/` under `audited` (no-op if already absent).
///
/// # Errors
///
/// Returns [`WorldError`] if the removal fails or the path escapes the state root.
pub fn remove_staging_dir(
    world: &dyn World,
    audited: &Audited,
    sha256: &str,
) -> Result<(), WorldError> {
    let disk = Disk::with_state(world.tree_root(), world.state_dir());
    let rel = Path::new("staging").join(sha256);
    crate::io::dirs::remove_state_dir(audited, &disk.roots().state, &rel)
}

/// Applies `writes` in exact list order under `audited` through `world.write_file`
/// (`review-queue` step 3).
///
/// Re-hashes `Inbox` and `Staging` bytes against each entry's expected `sha256` before writing.
///
/// # Errors
///
/// Returns [`WorldError`] if a byte source is missing, fails hash verification, or cannot be
/// written.
pub fn apply_planned_writes(
    world: &dyn World,
    audited: &Audited,
    candidate_path: Option<&Path>,
    candidate_sha256: Option<&str>,
    writes: &[PlannedWrite],
) -> Result<(), WorldError> {
    for pw in writes {
        let bytes: Vec<u8> = match &pw.source {
            WriteSource::Inbox => {
                let path = candidate_path.ok_or_else(|| {
                    WorldError::new(
                        Path::new(&pw.file.path),
                        "planned Inbox write missing candidate file path",
                    )
                })?;
                let data = world
                    .read_file(path)?
                    .ok_or_else(|| WorldError::new(path, "inbox file disappeared before write"))?;
                let actual = Sha256::digest(&data);
                if actual.as_str() != pw.file.sha256
                    || candidate_sha256.is_some_and(|exp| actual.as_str() != exp)
                {
                    return Err(WorldError::new(
                        path,
                        format!(
                            "inbox file hash changed before write (expected {}, got {actual})",
                            pw.file.sha256
                        ),
                    ));
                }
                data
            }
            WriteSource::Staging(rel) => {
                let sha = candidate_sha256.ok_or_else(|| {
                    WorldError::new(
                        Path::new(&pw.file.path),
                        "planned Staging write missing candidate sha256",
                    )
                })?;
                let path = staging_dir(world.state_dir(), sha).join(rel);
                let data = world
                    .read_file(&path)?
                    .ok_or_else(|| WorldError::new(&path, "staged file missing before write"))?;
                let actual = Sha256::digest(&data);
                if actual.as_str() != pw.file.sha256 {
                    return Err(WorldError::new(
                        &path,
                        format!(
                            "staged file hash changed before write (expected {}, got {actual})",
                            pw.file.sha256
                        ),
                    ));
                }
                data
            }
            WriteSource::Rendered(data) => {
                let actual = Sha256::digest(data);
                if actual.as_str() != pw.file.sha256 {
                    return Err(WorldError::new(
                        Path::new(&pw.file.path),
                        format!(
                            "rendered bytes hash mismatch (expected {}, got {actual})",
                            pw.file.sha256
                        ),
                    ));
                }
                data.clone()
            }
        };

        let target = world.tree_root().join(&pw.file.path);
        world.write_file(audited, &target, &bytes)?;
    }
    Ok(())
}

/// Reads `<state>/queue/acceptance.toml` when present.
///
/// # Errors
///
/// Returns [`WorldError`] if the file exists and cannot be read or fails strict parsing.
pub fn read_acceptance_intent(world: &dyn World) -> Result<Option<AcceptanceIntent>, WorldError> {
    let path = acceptance_intent_path(world.state_dir());
    let Some(bytes) = world.read_file(&path)? else {
        return Ok(None);
    };
    let text = String::from_utf8(bytes)
        .map_err(|err| WorldError::new(&path, format!("invalid UTF-8: {err}")))?;
    let intent = AcceptanceIntent::parse_toml(&text).map_err(|err| WorldError::new(&path, err))?;
    Ok(Some(intent))
}

/// Atomically writes `intent` to `<state>/queue/acceptance.toml` under `audited`.
///
/// # Errors
///
/// Returns [`WorldError`] if writing fails.
pub fn write_acceptance_intent(
    world: &dyn World,
    audited: &Audited,
    intent: &AcceptanceIntent,
) -> Result<Sha256, WorldError> {
    let path = acceptance_intent_path(world.state_dir());
    let toml_text = intent.to_toml();
    world.write_file(audited, &path, toml_text.as_bytes())
}

/// Removes `<state>/queue/acceptance.toml` under `audited` (no-op if already absent).
///
/// # Errors
///
/// Returns [`WorldError`] if removal fails.
pub fn remove_acceptance_intent(world: &dyn World, audited: &Audited) -> Result<(), WorldError> {
    let disk = Disk::with_state(world.tree_root(), world.state_dir());
    crate::io::dirs::remove_state_file(
        audited,
        &disk.roots().state,
        Path::new(ACCEPTANCE_INTENT_REL),
    )
}

/// Atomically writes `snapshot` to `<state>/queue/confirmed/<id>.toml` under `audited`, returning
/// the exact SHA-256 of the written bytes.
///
/// # Errors
///
/// Returns [`WorldError`] if writing fails.
pub fn write_confirmed_snapshot(
    world: &dyn World,
    audited: &Audited,
    snapshot: &ConfirmedSnapshot,
) -> Result<Sha256, WorldError> {
    let path = confirmed_snapshot_path(world.state_dir(), snapshot.proposal.as_str());
    let toml_text = snapshot.to_toml();
    world.write_file(audited, &path, toml_text.as_bytes())
}

/// Reads and verifies `<state>/queue/confirmed/<id>.toml` when present, returning the parsed
/// [`ConfirmedSnapshot`] along with the exact SHA-256 of its raw bytes.
///
/// # Errors
///
/// Returns [`WorldError`] if the file exists and cannot be read or parsed.
pub fn read_confirmed_snapshot(
    world: &dyn World,
    id: &str,
) -> Result<Option<(ConfirmedSnapshot, Sha256)>, WorldError> {
    let parsed_id = ProposalId::parse(id).map_err(|err| {
        WorldError::new(
            world.state_dir().join(CONFIRMED_DIR_REL),
            format!("invalid proposal id `{id}`: {err}"),
        )
    })?;
    let path = confirmed_snapshot_path(world.state_dir(), parsed_id.as_str());
    let Some(bytes) = world.read_file(&path)? else {
        return Ok(None);
    };
    let sha = Sha256::digest(&bytes);
    let text = String::from_utf8(bytes)
        .map_err(|err| WorldError::new(&path, format!("invalid UTF-8: {err}")))?;
    let snapshot =
        ConfirmedSnapshot::parse_toml(&text).map_err(|err| WorldError::new(&path, err))?;
    Ok(Some((snapshot, sha)))
}

/// Removes `<state>/queue/confirmed/<id>.toml` under `audited` (no-op if already absent).
///
/// # Errors
///
/// Returns [`WorldError`] if removal fails.
pub fn remove_confirmed_snapshot(
    world: &dyn World,
    audited: &Audited,
    id: &str,
) -> Result<(), WorldError> {
    let parsed_id = ProposalId::parse(id).map_err(|err| {
        WorldError::new(
            world.state_dir().join(CONFIRMED_DIR_REL),
            format!("invalid proposal id `{id}`: {err}"),
        )
    })?;
    let disk = Disk::with_state(world.tree_root(), world.state_dir());
    let rel = Path::new(CONFIRMED_DIR_REL).join(format!("{}.toml", parsed_id.as_str()));
    crate::io::dirs::remove_state_file(audited, &disk.roots().state, &rel)
}

fn req_str<'a>(tbl: &'a toml::Table, key: &str) -> Result<&'a str, String> {
    tbl.get(key)
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("missing or non-string `{key}`"))
}

fn req_u64(tbl: &toml::Table, key: &str) -> Result<u64, String> {
    let v = tbl
        .get(key)
        .and_then(toml::Value::as_integer)
        .ok_or_else(|| format!("missing or non-integer `{key}`"))?;
    u64::try_from(v).map_err(|_| format!("negative `{key}`"))
}

fn req_u32(tbl: &toml::Table, key: &str) -> Result<u32, String> {
    let v = req_u64(tbl, key)?;
    u32::try_from(v).map_err(|_| format!("out-of-range `{key}`"))
}

fn req_sha(tbl: &toml::Table, key: &str) -> Result<Sha256, String> {
    let s = req_str(tbl, key)?;
    Sha256::parse(s).map_err(|e| format!("invalid `{key}`: {e}"))
}

fn req_label_set(tbl: &toml::Table, key: &str) -> Result<LabelSet, String> {
    let arr = tbl
        .get(key)
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("missing `{key}` array"))?;
    if arr.is_empty() {
        return Err(format!("`{key}` must not be empty"));
    }
    let mut ids = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| format!("`{key}` entries must be strings"))?;
        let id = LabelId::parse(s).map_err(|e| format!("invalid label `{s}`: {e}"))?;
        ids.push(id);
    }
    Ok(LabelSet::from_ids(ids))
}

fn parse_adapters_table(tbl: &toml::Table) -> Result<QueueAdapters, String> {
    let Some(val) = tbl.get("adapters") else {
        return Err("missing `[adapters]` table".to_owned());
    };
    let at = val
        .as_table()
        .ok_or_else(|| "`adapters` must be a table".to_owned())?;
    let mut out = QueueAdapters::default();
    for (k, v) in at {
        let s = v
            .as_str()
            .ok_or_else(|| format!("adapter `{k}` must be a string"))?;
        let id = AdapterId::parse(s).map_err(|e| e.to_string())?;
        match k.as_str() {
            "extractor" => out.extractor = Some(id),
            "classifier" => out.classifier = Some(id),
            "correlator" => out.correlator = Some(id),
            "admit" => out.admit = Some(id),
            "decide" => out.decide = Some(id),
            _ => return Err(format!("unknown adapter role `{k}`")),
        }
    }
    Ok(out)
}
