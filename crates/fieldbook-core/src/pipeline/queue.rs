//! Pure review-queue header parser, lifecycle helpers, and screen renderers (`review-queue`).
//!
//! **Responsibility.** Read proposal headers without parsing bodies, allocate monotonic
//! `P-nnnn` identifiers, validate rejection reasons, transition proposals on accept/reject,
//! list unfilled required `sources.csv` cells after acceptance, and render the `queue list`
//! and `queue show` / `queue review` screens.
//!
//! **Rules.** Pure: no filesystem, clock, or terminal access.

use std::fmt;
use std::fmt::Write as _;

use crate::check::Code;
use crate::labels::{LabelId, LabelSet};
use crate::schema::table::Row;
use crate::schema::vocab::SourceKind;
use crate::schema::{ColumnNeed, Register};

use super::admit::{Edits, apply_edits};
use super::candidate::{SuggestField, is_hex64};
use super::proposal::{
    PROPOSAL_VERSION, Proposal, ProposalBody, ProposalKind, ProposalParseError, ProposalState,
    SourceChoice,
};

/// Maximum `P-nnnn` proposal number (`P-9999`).
pub const MAX_PROPOSAL_NUMBER: u32 = 9_999;

/// Maximum Unicode scalar values shown for a field `because` quote in [`render_show`].
pub const MAX_SHOW_BECAUSE_CHARS: usize = 72;

/// The fixed `not suggested:` line shown on source-bearing proposals in [`render_show`].
pub const NOT_SUGGESTED_LINE: &str = "not suggested: source_role (stays unknown), source_family, family_basis, as_of, lifecycle, handling";

/// Lightweight summary read from a proposal's header sections without parsing its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// Proposal identifier (`P-nnnn`).
    pub id: String,
    /// Lifecycle state recorded in the file (or computed as `Stale` by callers).
    pub state: ProposalState,
    /// Proposal kind.
    pub kind: ProposalKind,
    /// Handling labels recorded at proposal creation.
    pub labels: LabelSet,
    /// Candidate file name (source-bearing kinds only).
    pub file: Option<String>,
    /// Candidate 64-hex SHA-256 (source-bearing kinds only).
    pub sha256: Option<String>,
    /// Extracted page/window count (source-bearing kinds with extraction only).
    pub pages: Option<u32>,
    /// Count of thin pages (source-bearing kinds with extraction only).
    pub thin_pages: Option<u32>,
    /// Optional title (populated for `note` proposals when present).
    pub title: Option<String>,
    /// Optional decision spec id (populated for `decision` proposals when present).
    pub spec: Option<String>,
}

/// Errors raised by queue helper operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    /// All `P-0001..=P-9999` proposal identifiers are used.
    IdsExhausted,
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IdsExhausted => f.write_str("proposal id space exhausted (P-9999 reached)"),
        }
    }
}

impl std::error::Error for QueueError {}

/// Closed rejection reason vocabulary for `fieldbook queue reject`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RejectReason {
    /// Duplicate of an existing or already-queued item (`duplicate`).
    Duplicate,
    /// Outside the corpus scope (`out_of_scope`).
    OutOfScope,
    /// Factually or structurally wrong (`wrong`).
    Wrong,
    /// Unsafe or policy-inappropriate content (`unsafe`).
    Unsafe,
    /// Another reason (`other`).
    Other,
}

impl RejectReason {
    /// Every [`RejectReason`] variant in canonical order.
    pub const ALL: [Self; 5] = [
        Self::Duplicate,
        Self::OutOfScope,
        Self::Wrong,
        Self::Unsafe,
        Self::Other,
    ];

    /// Parses one of the five closed rejection words.
    #[must_use]
    pub fn parse(input: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.word() == input)
    }

    /// Canonical lowercase word recorded in `queue.reject`.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Duplicate => "duplicate",
            Self::OutOfScope => "out_of_scope",
            Self::Wrong => "wrong",
            Self::Unsafe => "unsafe",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for RejectReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.word())
    }
}

/// Category of a queue pre-check finding (Step 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckKind {
    /// Candidate source existence/hash check (`FB0820`).
    Source,
    /// AI call provenance check against the audit journal (`FB0917`).
    Provenance,
    /// Missing extraction warning (`FB0825`).
    Extraction,
}

impl CheckKind {
    /// Lowercase wire name for JSON reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Source => "source",
            Self::Provenance => "provenance",
            Self::Extraction => "extraction",
        }
    }
}

/// Effective severity of a queue pre-check finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CheckSeverity {
    /// Blocks acceptance (`exit 1`).
    Error,
    /// Advisory warning (`exit 0`).
    Warning,
}

impl CheckSeverity {
    /// Lowercase wire name for JSON reports.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
        }
    }
}

/// One failed pre-check recorded in [`Checks`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckFinding {
    /// Pre-check category (`source`, `provenance`, or `extraction`).
    pub check: CheckKind,
    /// Catalogue code (`FB0820`, `FB0917`, or `FB0825`).
    pub code: Code,
    /// Severity (`error` or `warning`).
    pub severity: CheckSeverity,
    /// Offending audit sequence number for `FB0917`, absent for other checks.
    pub seq: Option<u64>,
    /// Human-readable single-line diagnostic message.
    pub message: String,
}

/// Results of running the pre-checks of Step 7 on one [`Proposal`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Checks {
    /// Failed pre-checks in step-7 order (`source`, `provenance`, `extraction`).
    pub findings: Vec<CheckFinding>,
    /// Verification boolean for each `[ai].calls` entry, aligned by index.
    pub verified_calls: Vec<bool>,
}

impl Checks {
    /// Returns `true` when any pre-check failed with error severity.
    #[must_use]
    pub fn has_error(&self) -> bool {
        self.findings
            .iter()
            .any(|f| f.severity == CheckSeverity::Error)
    }

    /// Returns `true` when the candidate source check raised `FB0820`.
    #[must_use]
    pub fn is_stale(&self) -> bool {
        self.findings.iter().any(|f| f.code == Code::Fb0820)
    }

    /// Returns `true` when any AI call failed provenance verification (`FB0917`).
    #[must_use]
    pub fn has_unverified_provenance(&self) -> bool {
        self.findings.iter().any(|f| f.code == Code::Fb0917)
    }

    /// Returns `true` when missing extraction raised `FB0825`.
    #[must_use]
    pub fn has_missing_extraction(&self) -> bool {
        self.findings.iter().any(|f| f.code == Code::Fb0825)
    }
}

/// Parses a proposal [`Header`] from the top-level keys and header tables (`[candidate]`,
/// `[extraction]`, plus single summary keys in `[note]`/`[decision.spec]`) without parsing
/// the proposal body (`[row.*]`, `[links]`, `[[hints]]`, `[ai]`).
///
/// Never panics on arbitrary or mutated input bytes.
///
/// # Errors
///
/// Returns [`ProposalParseError`] if `id` or any header key is missing, malformed, or unsupported.
pub fn parse_header(id: &str, text: &str) -> Result<Header, ProposalParseError> {
    if id.is_empty() || id.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ProposalParseError::InvalidId(id.to_owned()));
    }

    let snippet = extract_header_sections(text);
    let root: toml::Table =
        toml::from_str(&snippet.main).map_err(|e| ProposalParseError::Toml(e.to_string()))?;

    if root.contains_key("zone") && !root.contains_key("labels") {
        return Err(ProposalParseError::OldFormat);
    }

    let version = root
        .get("proposal_version")
        .ok_or(ProposalParseError::MissingKey("proposal_version"))?
        .as_integer()
        .ok_or_else(|| ProposalParseError::InvalidValue {
            key: "proposal_version".to_owned(),
            reason: "must be an integer".to_owned(),
        })?;
    if version != PROPOSAL_VERSION {
        return Err(ProposalParseError::UnsupportedVersion(version));
    }

    let state_raw = root
        .get("state")
        .ok_or(ProposalParseError::MissingKey("state"))?
        .as_str()
        .ok_or_else(|| ProposalParseError::InvalidValue {
            key: "state".to_owned(),
            reason: "must be a string".to_owned(),
        })?;
    let state =
        ProposalState::parse(state_raw).ok_or_else(|| ProposalParseError::InvalidValue {
            key: "state".to_owned(),
            reason: format!("unknown state `{state_raw}`"),
        })?;

    let kind_raw = root
        .get("kind")
        .ok_or(ProposalParseError::MissingKey("kind"))?
        .as_str()
        .ok_or_else(|| ProposalParseError::InvalidValue {
            key: "kind".to_owned(),
            reason: "must be a string".to_owned(),
        })?;
    let kind = ProposalKind::parse(kind_raw)?;

    let labels = parse_header_labels(&root)?;

    let (file, sha256, pages, thin_pages) = if kind.is_source_bearing() {
        let cand_tbl = root
            .get("candidate")
            .ok_or(ProposalParseError::MissingKey("candidate"))?
            .as_table()
            .ok_or_else(|| ProposalParseError::InvalidValue {
                key: "candidate".to_owned(),
                reason: "must be a table".to_owned(),
            })?;
        let file_raw = cand_tbl
            .get("file")
            .ok_or(ProposalParseError::MissingKey("candidate.file"))?
            .as_str()
            .ok_or_else(|| ProposalParseError::InvalidValue {
                key: "candidate.file".to_owned(),
                reason: "must be a string".to_owned(),
            })?;
        if file_raw.is_empty() || file_raw.chars().any(char::is_control) {
            return Err(ProposalParseError::InvalidValue {
                key: "candidate.file".to_owned(),
                reason: "must be non-empty without control characters".to_owned(),
            });
        }
        let sha_raw = cand_tbl
            .get("sha256")
            .ok_or(ProposalParseError::MissingKey("candidate.sha256"))?
            .as_str()
            .ok_or_else(|| ProposalParseError::InvalidValue {
                key: "candidate.sha256".to_owned(),
                reason: "must be a string".to_owned(),
            })?;
        if !is_hex64(sha_raw) {
            return Err(ProposalParseError::InvalidValue {
                key: "candidate.sha256".to_owned(),
                reason: "must be 64 lowercase hex characters".to_owned(),
            });
        }

        let (pages, thin_pages) = if let Some(ext_val) = root.get("extraction") {
            let ext_tbl = ext_val
                .as_table()
                .ok_or_else(|| ProposalParseError::InvalidValue {
                    key: "extraction".to_owned(),
                    reason: "must be a table".to_owned(),
                })?;
            let pages_i64 = ext_tbl
                .get("pages")
                .ok_or(ProposalParseError::MissingKey("extraction.pages"))?
                .as_integer()
                .ok_or_else(|| ProposalParseError::InvalidValue {
                    key: "extraction.pages".to_owned(),
                    reason: "must be an integer".to_owned(),
                })?;
            let pages_u32 =
                u32::try_from(pages_i64).map_err(|_| ProposalParseError::InvalidValue {
                    key: "extraction.pages".to_owned(),
                    reason: "must be a non-negative 32-bit integer".to_owned(),
                })?;
            let thin_count = match ext_tbl.get("thin_pages") {
                Some(v) => {
                    let arr = v
                        .as_array()
                        .ok_or_else(|| ProposalParseError::InvalidValue {
                            key: "extraction.thin_pages".to_owned(),
                            reason: "must be an array".to_owned(),
                        })?;
                    u32::try_from(arr.len()).map_err(|_| ProposalParseError::InvalidValue {
                        key: "extraction.thin_pages".to_owned(),
                        reason: "array too large".to_owned(),
                    })?
                }
                None => 0,
            };
            (Some(pages_u32), Some(thin_count))
        } else {
            (None, None)
        };

        (
            Some(file_raw.to_owned()),
            Some(sha_raw.to_owned()),
            pages,
            thin_pages,
        )
    } else {
        (None, None, None, None)
    };

    let title = if kind == ProposalKind::Note {
        snippet.note_title
    } else {
        None
    };
    let spec = if kind == ProposalKind::Decision {
        snippet.decision_spec
    } else {
        None
    };

    Ok(Header {
        id: id.to_owned(),
        state,
        kind,
        labels,
        file,
        sha256,
        pages,
        thin_pages,
        title,
        spec,
    })
}

/// Constructs a [`Header`] directly from an already-parsed [`Proposal`].
#[must_use]
pub fn header_from_proposal(proposal: &Proposal) -> Header {
    let (title, spec) = match (&proposal.kind, &proposal.body) {
        (ProposalKind::Note, ProposalBody::Opaque(tbl)) => (
            tbl.get("title")
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
            None,
        ),
        (ProposalKind::Decision, ProposalBody::Opaque(tbl)) => (
            None,
            tbl.get("spec")
                .and_then(toml::Value::as_table)
                .and_then(|s| s.get("id"))
                .and_then(toml::Value::as_str)
                .map(str::to_owned),
        ),
        _ => (None, None),
    };
    Header {
        id: proposal.id.clone(),
        state: proposal.state,
        kind: proposal.kind,
        labels: proposal.labels.clone(),
        file: proposal.candidate.as_ref().map(|c| c.file.clone()),
        sha256: proposal.candidate.as_ref().map(|c| c.sha256.clone()),
        pages: proposal.extraction.as_ref().map(|e| e.pages),
        thin_pages: proposal
            .extraction
            .as_ref()
            .and_then(|e| u32::try_from(e.thin_pages.len()).ok()),
        title,
        spec,
    }
}

struct HeaderSnippet {
    main: String,
    note_title: Option<String>,
    decision_spec: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderSection {
    Top,
    Candidate,
    Extraction,
    Note,
    DecisionSpec,
    Other,
}

fn extract_header_sections(text: &str) -> HeaderSnippet {
    let mut main = String::new();
    let mut note_title: Option<String> = None;
    let mut decision_spec: Option<String> = None;
    let mut section = HeaderSection::Top;

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') {
            let header = strip_toml_comment(trimmed).trim();
            section = match header {
                "[candidate]" => {
                    main.push_str("\n[candidate]\n");
                    HeaderSection::Candidate
                }
                "[extraction]" => {
                    main.push_str("\n[extraction]\n");
                    HeaderSection::Extraction
                }
                "[note]" => HeaderSection::Note,
                "[decision.spec]" => HeaderSection::DecisionSpec,
                _ => HeaderSection::Other,
            };
            continue;
        }
        match section {
            HeaderSection::Top | HeaderSection::Candidate | HeaderSection::Extraction => {
                main.push_str(raw_line);
                main.push('\n');
            }
            HeaderSection::Note => {
                if note_title.is_none()
                    && trimmed.starts_with("title")
                    && let Ok(tbl) = toml::from_str::<toml::Table>(raw_line)
                    && let Some(val) = tbl.get("title").and_then(toml::Value::as_str)
                {
                    note_title = Some(val.to_owned());
                }
            }
            HeaderSection::DecisionSpec => {
                if decision_spec.is_none()
                    && trimmed.starts_with("id")
                    && let Ok(tbl) = toml::from_str::<toml::Table>(raw_line)
                    && let Some(val) = tbl.get("id").and_then(toml::Value::as_str)
                {
                    decision_spec = Some(val.to_owned());
                }
            }
            HeaderSection::Other => {}
        }
    }

    HeaderSnippet {
        main,
        note_title,
        decision_spec,
    }
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_double = false;
    let mut in_single = false;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if in_double {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_double = false;
            }
        } else if in_single {
            if ch == '\'' {
                in_single = false;
            }
        } else if ch == '"' {
            in_double = true;
        } else if ch == '\'' {
            in_single = true;
        } else if ch == '#' {
            return &line[..idx];
        }
    }
    line
}

fn parse_header_labels(root: &toml::Table) -> Result<LabelSet, ProposalParseError> {
    let arr = root
        .get("labels")
        .ok_or(ProposalParseError::MissingKey("labels"))?
        .as_array()
        .ok_or_else(|| ProposalParseError::InvalidValue {
            key: "labels".to_owned(),
            reason: "must be an array of label ids".to_owned(),
        })?;
    if arr.is_empty() {
        return Err(ProposalParseError::InvalidValue {
            key: "labels".to_owned(),
            reason: "must not be empty".to_owned(),
        });
    }
    let mut ids = Vec::with_capacity(arr.len());
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| ProposalParseError::InvalidValue {
                key: "labels".to_owned(),
                reason: "entries must be strings".to_owned(),
            })?;
        let id = LabelId::parse(s).map_err(|e| ProposalParseError::InvalidValue {
            key: "labels".to_owned(),
            reason: e.to_string(),
        })?;
        ids.push(id);
    }
    Ok(LabelSet::from_ids(ids))
}

/// Allocates the next monotonic `P-nnnn` identifier above all names found in `queue/` and
/// `queue/done/`, so an identifier is never reused.
///
/// Accepts bare ids (`"P-0001"`) or filenames (`"P-0001.toml"`), ignoring unrelated names.
///
/// # Errors
///
/// Returns [`QueueError::IdsExhausted`] when `P-9999` is already present.
pub fn next_id<I, S>(names: I) -> Result<String, QueueError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut max_num = 0u32;
    for raw in names {
        let s = raw.as_ref();
        let base = s.rsplit(['/', '\\']).next().unwrap_or(s);
        let stem = base.strip_suffix(".toml").unwrap_or(base);
        if let Some(digits) = stem.strip_prefix("P-")
            && digits.len() == 4
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(n) = digits.parse::<u32>()
            && n > max_num
        {
            max_num = n;
        }
    }
    if max_num >= MAX_PROPOSAL_NUMBER {
        return Err(QueueError::IdsExhausted);
    }
    Ok(format!("P-{:04}", max_num + 1))
}

/// Counts headers whose state is [`ProposalState::Proposed`].
#[must_use]
pub fn count_waiting(headers: &[Header]) -> usize {
    headers
        .iter()
        .filter(|h| h.state == ProposalState::Proposed)
        .count()
}

/// Returns a copy of `proposal` with `edits` applied (`by = person`, empty `because`,
/// `rule = None`, updated `source_choice`/`kind`) and `state` set to [`ProposalState::Accepted`].
#[must_use]
pub fn finish_accept(proposal: &Proposal, edits: &Edits) -> Proposal {
    let mut out = proposal.clone();
    apply_edits(&mut out, edits);
    out.state = ProposalState::Accepted;
    out
}

/// Returns a copy of `proposal` with `state` set to [`ProposalState::Rejected`].
#[must_use]
pub fn finish_reject(proposal: &Proposal) -> Proposal {
    let mut out = proposal.clone();
    out.state = ProposalState::Rejected;
    out
}

/// Returns the required `sources.csv` column names left empty by `row`, in column order, and
/// always includes `"location"` (which holds the file name until replaced with the original URL
/// or location).
#[must_use]
pub fn remaining_cells(row: &Row) -> Vec<&'static str> {
    let source_kind = row.cells.get(5).and_then(|raw| SourceKind::parse(raw).ok());
    let needs_tier =
        source_kind.is_some_and(|sk| sk != SourceKind::SyntheticFixture && !sk.is_overlay());

    let mut out = Vec::new();
    for (idx, col) in Register::Sources.columns().iter().enumerate() {
        let cell = row.cells.get(idx).map_or("", String::as_str);
        if col.name == "location"
            || (col.need == ColumnNeed::Yes && cell.is_empty())
            || (col.name == "authority_tier" && needs_tier && cell.is_empty())
        {
            out.push(col.name);
        }
    }
    out
}

/// Renders the `queue show` and `queue review` screen for `proposal` and its pre-check `checks`.
#[must_use]
pub fn render_show(proposal: &Proposal, checks: &Checks) -> String {
    render_show_with_describe(proposal, checks, None)
}

/// Renders the `queue show` / `queue review` screen, optionally calling `describe` for a kind's
/// custom table.
#[must_use]
pub fn render_show_with_describe(
    proposal: &Proposal,
    checks: &Checks,
    describe: Option<fn(&Proposal) -> Vec<String>>,
) -> String {
    let mut out = String::new();

    for finding in &checks.findings {
        let prefix = match finding.severity {
            CheckSeverity::Error => "error",
            CheckSeverity::Warning => "warning",
        };
        let _ = writeln!(out, "{prefix}[{}]: {}", finding.code.id(), finding.message);
    }

    let labels_joined: Vec<&str> = proposal.labels.ids().iter().map(LabelId::as_str).collect();
    let _ = write!(
        out,
        "Proposal {}  {}  labels {}",
        proposal.id,
        proposal.kind.as_str(),
        labels_joined.join(",")
    );
    if let Some(cand) = &proposal.candidate {
        let _ = write!(out, "  {}", cand.file);
        if let Some(ext) = &proposal.extraction {
            let pages_word = if ext.pages == 1 { "page" } else { "pages" };
            let _ = write!(
                out,
                "  {} {pages_word}, {} thin",
                ext.pages,
                ext.thin_pages.len()
            );
        } else {
            out.push_str("  no extraction");
        }
    }
    out.push('\n');

    match &proposal.body {
        ProposalBody::Row(row) => {
            for field in SuggestField::CORPUS_FIELDS {
                if let Some(judged) = row.get(&field) {
                    if judged.because.is_empty() {
                        let _ = writeln!(
                            out,
                            "  {:<14}  {}  [{}]",
                            field.as_str(),
                            judged.value,
                            judged.by.format()
                        );
                    } else {
                        let _ = writeln!(
                            out,
                            "  {:<14}  {}  [{}]  {}",
                            field.as_str(),
                            judged.value,
                            judged.by.format(),
                            cut_chars(&judged.because, MAX_SHOW_BECAUSE_CHARS)
                        );
                    }
                }
            }
            if let Some(judged) = row.get(&SuggestField::DocKind) {
                if judged.because.is_empty() {
                    let _ = writeln!(
                        out,
                        "  {:<14}  {}  [{}]",
                        SuggestField::DocKind.as_str(),
                        judged.value,
                        judged.by.format()
                    );
                } else {
                    let _ = writeln!(
                        out,
                        "  {:<14}  {}  [{}]  {}",
                        SuggestField::DocKind.as_str(),
                        judged.value,
                        judged.by.format(),
                        cut_chars(&judged.because, MAX_SHOW_BECAUSE_CHARS)
                    );
                }
            }
        }
        ProposalBody::Reclassify {
            source_version,
            doc_kind,
            series,
        } => {
            let _ = writeln!(out, "  {:<14}  {source_version}", "source_version");
            if let Some(dk) = doc_kind {
                let _ = writeln!(out, "  {:<14}  {}", "doc_kind", dk.as_str());
            }
            if let Some(s) = series {
                let _ = writeln!(out, "  {:<14}  {s}", "series");
            }
        }
        ProposalBody::Opaque(table) => {
            if let Some(func) = describe {
                for line in func(proposal) {
                    let _ = writeln!(out, "  {line}");
                }
            } else {
                render_opaque_lines(&mut out, "", table);
            }
        }
    }

    for sid in &proposal.links.version_of {
        let selected = match &proposal.source_choice {
            Some(SourceChoice::Existing(chosen)) => chosen == sid,
            Some(SourceChoice::New | SourceChoice::Unresolved) => false,
            None => proposal.kind == ProposalKind::NewVersion,
        };
        if selected {
            let _ = writeln!(out, "version_of  {sid} (new version)");
        } else {
            let _ = writeln!(out, "version_of  {sid}");
        }
    }
    if let Some(choice) = &proposal.source_choice {
        match choice {
            SourceChoice::Unresolved => {
                out.push_str("source_choice  unresolved (choose new or one existing source id)\n");
            }
            SourceChoice::New if !proposal.links.version_of.is_empty() => {
                out.push_str("source_choice  new\n");
            }
            SourceChoice::New | SourceChoice::Existing(_) => {}
        }
    }
    for rel in &proposal.links.related {
        if let Some(score) = rel.score {
            let _ = writeln!(out, "related  {} (score {score})", rel.target);
        } else {
            let _ = writeln!(out, "related  {}", rel.target);
        }
    }
    for q in &proposal.links.answers {
        let _ = writeln!(out, "answers  {q}");
    }

    if let Some(ai) = &proposal.ai {
        let calls_word = if ai.calls.len() == 1 { "call" } else { "calls" };
        let call_parts: Vec<String> = ai
            .calls
            .iter()
            .enumerate()
            .map(|(idx, call)| {
                let verified = checks.verified_calls.get(idx).copied().unwrap_or(false);
                if verified {
                    format!(
                        "seq {} {}/{} verified",
                        call.seq, call.adapter, call.template
                    )
                } else {
                    format!(
                        "seq {} {}/{} unverified",
                        call.seq, call.adapter, call.template
                    )
                }
            })
            .collect();
        let _ = writeln!(
            out,
            "ai  {} {calls_word} ({}), {} dropped",
            ai.calls.len(),
            call_parts.join("; "),
            ai.dropped
        );
    }

    for hint in &proposal.hints {
        let _ = writeln!(
            out,
            "hint  {}  {}",
            hint.label.as_str(),
            cut_chars(&hint.because, MAX_SHOW_BECAUSE_CHARS)
        );
    }

    if matches!(proposal.body, ProposalBody::Row(_)) {
        out.push_str(NOT_SUGGESTED_LINE);
        out.push('\n');
    }

    out
}

/// Renders the `queue list` screen from proposal headers.
///
/// When `all` is `false`, only `proposed` and `stale` headers are shown; when `true`, `accepted`
/// and `rejected` headers from `queue/done/` are included as well.
#[must_use]
pub fn render_list(headers: &[Header], all: bool) -> String {
    let mut out = String::new();
    let mut shown = 0usize;
    for h in headers {
        if !all && !matches!(h.state, ProposalState::Proposed | ProposalState::Stale) {
            continue;
        }
        shown += 1;
        let subject = h
            .file
            .as_deref()
            .or(h.title.as_deref())
            .or(h.spec.as_deref())
            .unwrap_or("-");
        let pages_col = if h.kind.is_source_bearing() {
            match h.pages {
                Some(1) => "1 page".to_owned(),
                Some(n) => format!("{n} pages"),
                None => "no extraction".to_owned(),
            }
        } else {
            "-".to_owned()
        };
        let _ = writeln!(
            out,
            "{}  {:<8}  {:<15}  {subject}  {pages_col}",
            h.id,
            h.state.as_str(),
            h.kind.as_str()
        );
    }
    if shown == 0 {
        if all {
            out.push_str("no proposals\n");
        } else {
            out.push_str("no proposals waiting\n");
        }
    }
    out
}

fn cut_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_owned();
    }
    let keep = max_chars.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

fn render_opaque_lines(out: &mut String, prefix: &str, table: &toml::Table) {
    for (k, v) in table {
        let full_key = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{prefix}.{k}")
        };
        match v {
            toml::Value::Table(sub) => render_opaque_lines(out, &full_key, sub),
            toml::Value::String(s) => {
                let _ = writeln!(
                    out,
                    "  {full_key}  {}",
                    cut_chars(s, MAX_SHOW_BECAUSE_CHARS)
                );
            }
            other => {
                let _ = writeln!(out, "  {full_key}  {other}");
            }
        }
    }
}
