//! Pure citation-checking engine (`assist::cite_check`, `assist::cite_facts`,
//! `assist::check_facts`, `docs/reference/citation-check.md`).
//!
//! **Rules.** Pure: no I/O, no clock, no environment, no panics on any UTF-8 input.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::check::Code;
use crate::check::quotes::{read_extraction, read_pages};
use crate::cite::{KeyKind, Mode, lex};
use crate::egress::LabelledView;
use crate::ids::VersionId;
use crate::quote;
use crate::schema::{AuthorityTier, Locator, Verification};
use crate::strings;

use super::context::ContextIds;
use super::sentences;

/// Maximum Unicode scalar characters kept in a verified citation excerpt.
pub const EXCERPT_MAX_CHARS: usize = 200;

/// Minimum word count for a quotation directly before a citation to be checked.
pub const MIN_QUOTE_WORDS: usize = 6;

/// Citation-check status in precedence order (`AD-18`, `docs/reference/citation-check.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CiteStatus {
    /// Identifier is unreadable or absent from the view (`FB0701`).
    Broken,
    /// Locator does not resolve against known extraction facts (`FB0702`).
    BrokenLocator,
    /// Identifier exists in the view but is outside the supplied [`ContextIds`].
    OutsideContext,
    /// Source version or claim has been superseded (`FB0703`).
    Superseded,
    /// Tier D source, AI note, or unverified/unresolved/contradicted claim (`FB0704`).
    Weak,
    /// Locator cannot be checked because extraction or table facts are unavailable.
    UncheckedLocator,
    /// Applicable quotation cannot be checked because source text is unavailable.
    UncheckedQuote,
    /// Applicable quotation was checked against source text and did not match.
    QuoteMismatch,
    /// Every applicable fact (source, locator, quotation) was checked and matched.
    Verified,
}

impl CiteStatus {
    /// Display wording from [`strings::CITE_STATUSES`].
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Broken => strings::CITE_STATUSES[0],
            Self::BrokenLocator => strings::CITE_STATUSES[1],
            Self::OutsideContext => strings::CITE_STATUSES[2],
            Self::Superseded => strings::CITE_STATUSES[3],
            Self::Weak => strings::CITE_STATUSES[4],
            Self::UncheckedLocator => strings::CITE_STATUSES[5],
            Self::UncheckedQuote => strings::CITE_STATUSES[6],
            Self::QuoteMismatch => strings::CITE_STATUSES[7],
            Self::Verified => strings::CITE_STATUSES[8],
        }
    }

    /// Primary diagnostic code of this status (`FB0701`–`FB0704`), or `None`.
    #[must_use]
    pub const fn primary_code(self) -> Option<Code> {
        match self {
            Self::Broken => Some(Code::Fb0701),
            Self::BrokenLocator => Some(Code::Fb0702),
            Self::Superseded => Some(Code::Fb0703),
            Self::Weak => Some(Code::Fb0704),
            Self::OutsideContext
            | Self::UncheckedLocator
            | Self::UncheckedQuote
            | Self::QuoteMismatch
            | Self::Verified => None,
        }
    }
}

/// Independent check verdict for a locator or quotation fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactVerdict {
    /// Fact does not apply to this citation.
    NotApplicable,
    /// Fact was checked against known evidence and matched.
    Verified,
    /// Fact applies but required metadata or text was unavailable.
    Unchecked,
    /// Fact was checked against known evidence and failed to match.
    Mismatch,
}

impl FactVerdict {
    const fn is_unresolved(self) -> bool {
        matches!(self, Self::Unchecked | Self::Mismatch)
    }
}

/// Verdict for a single non-neutral citation (`assist::cite_check`, `ports::chat`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiteVerdict {
    /// Citation text inside `[...]` as written in the answer.
    pub reference: String,
    /// Precedence display status.
    pub status: CiteStatus,
    /// Whether the cited identifier exists in the view.
    pub source_exists: bool,
    /// Independent locator check verdict.
    pub locator: FactVerdict,
    /// Independent quotation check verdict.
    pub quote: FactVerdict,
}

/// One checked citation line in a [`CiteReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteLine {
    /// Structured verdict for this citation.
    pub verdict: CiteVerdict,
    /// Primary diagnostic code (`FB0701`–`FB0704`), if any.
    pub code: Option<Code>,
    /// Verified excerpt from [`EvidenceText`] cut to [`EXCERPT_MAX_CHARS`] scalar chars.
    pub excerpt: Option<String>,
    /// Whether the citation used a tolerant non-canonical form (`FB0706`).
    pub non_canonical: bool,
}

/// Complete report returned by [`cite_check`] and [`check_facts`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiteReport {
    /// Checked non-neutral citations in reading order.
    pub lines: Vec<CiteLine>,
    /// Neutral references (questions and conflicts) in reading order.
    pub neutral: Vec<String>,
    /// Sentences with no citation and no abstention phrase (`FB0705`).
    pub uncited: Vec<String>,
    /// Count of sentences containing the abstention phrase.
    pub abstentions: usize,
    /// Count of citations counted once as unresolved.
    pub unresolved: usize,
    /// Total non-neutral citations.
    pub total: usize,
    /// Private classification: `true` iff the answer consists solely of abstention sentences.
    only_abstentions: bool,
}

impl CiteReport {
    /// Returns `true` when the answer has no `verified` citation and is not made only of
    /// abstentions (`FB0707`, refusal line from [`strings::refusal`]).
    #[must_use]
    pub fn nothing_verifies(&self) -> bool {
        let has_verified = self
            .lines
            .iter()
            .any(|l| l.verdict.status == CiteStatus::Verified);
        !has_verified && !self.only_abstentions
    }

    /// Exit code: `1` when `unresolved > 0` or [`Self::nothing_verifies`] is `true`, else `0`.
    #[must_use]
    pub fn exit_code(&self) -> u8 {
        if self.unresolved > 0 || self.nothing_verifies() {
            1
        } else {
            0
        }
    }

    /// Closed JSON report verdict string (`"refused"`, `"unresolved"`, or `"ok"`).
    #[must_use]
    pub fn verdict_str(&self) -> &'static str {
        if self.nothing_verifies() {
            "refused"
        } else if self.unresolved > 0 {
            "unresolved"
        } else {
            "ok"
        }
    }

    /// Summary line (`"N of M citations do not resolve"`) when `unresolved > 0`.
    #[must_use]
    pub fn unresolved_summary(&self) -> Option<String> {
        if self.unresolved > 0 {
            Some(format!(
                "{} of {} citations do not resolve",
                self.unresolved, self.total
            ))
        } else {
            None
        }
    }
}

/// Table bounds extracted from `csv-rows` or `xlsx-sheets` metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableFact {
    /// `None` for CSV tables; `Some(sheet_name)` for workbook worksheets.
    pub sheet: Option<String>,
    /// Data row count (excluding header row 1).
    pub rows: u32,
    /// Column count (for workbooks), or `None` for CSV tables.
    pub columns: Option<u32>,
}

/// Extraction locator bounds for one source version (metadata only, no source text).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocatorFacts {
    /// `false` when extraction metadata is absent.
    pub available: bool,
    /// Page count when `available` is `true`.
    pub pages: u32,
    /// Sorted section/heading locator keys from `[locators]`.
    pub labels: Vec<String>,
    /// Table bounds from `csv-rows` or `xlsx-sheets` extractions.
    pub tables: Vec<TableFact>,
}

/// Reference from a claim to its underlying source version and locator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvidenceRef {
    /// Source version identifier (`S-nnnn-vN`).
    pub source_id: String,
    /// Locator text in that source version.
    pub locator: String,
}

/// Metadata-only fact row for one resolvable identifier in a [`LabelledView`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiteFact {
    /// Canonical identifier (`S-0001-v1`, `CL-CMP-0001`, `Q-001`, `XC-01`, `cmp-note-001`).
    pub id: String,
    /// Identifier kind.
    pub kind: KeyKind,
    /// Whether this version or claim is superseded.
    pub superseded: bool,
    /// Whether this unit is weak (Tier D, AI note, or non-verified claim).
    pub weak: bool,
    /// Locator bounds (populated for source versions; empty for other kinds).
    pub locators: LocatorFacts,
    /// Underlying source evidence reference (populated for claims that cite a source).
    pub evidence: Option<EvidenceRef>,
}

/// Pure provider of complete, permitted source text at `(source_id, locator)`.
pub trait EvidenceText {
    /// Returns the complete permitted text at `(source_id, locator)`, or `None` when absent,
    /// inaccessible, or incomplete.
    fn text(&self, source_id: &str, locator: &str) -> Option<&str>;
}

/// Pure [`EvidenceText`] provider backed by a filtered [`LabelledView`].
#[derive(Debug, Clone, Default)]
pub struct ViewEvidence {
    /// Single-page texts indexed by `(version_id, page_number_1based)`.
    pages: BTreeMap<(String, u32), String>,
    /// Multi-page or whole-source joined texts indexed by `(version_id, canonical_locator)`.
    joined: BTreeMap<(String, String), String>,
    /// Section label (NFC) -> page range `(first, last)` per version.
    label_ranges: BTreeMap<(String, String), (u32, u32)>,
    /// Page counts per version (for `pp.` ranges and whole-document lookups).
    page_counts: BTreeMap<String, u32>,
}

impl ViewEvidence {
    /// Builds a pure [`ViewEvidence`] provider from the permitted files of `view`.
    #[must_use]
    pub fn new(view: &LabelledView) -> Self {
        let mut out = Self::default();
        let tree = view.tree();

        for src in view.sources() {
            let vid_str = format!("{}-v{}", src.value.source_id, src.value.version);
            let Ok(vid) = VersionId::parse(&vid_str) else {
                continue;
            };
            let Some(ext) = read_extraction(tree, &vid) else {
                continue;
            };
            if ext.page_count == 0 {
                continue;
            }
            out.page_counts.insert(vid_str.clone(), ext.page_count);

            let Some(all_pages) = read_pages(tree, &vid, 1..=ext.page_count) else {
                continue;
            };
            for (idx, text) in all_pages.iter().enumerate() {
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "page_count is u32 so idx + 1 fits in u32"
                )]
                let pnum = (idx + 1) as u32;
                out.pages
                    .insert((vid_str.clone(), pnum), (*text).to_owned());
            }
            // Store whole-document text for locator-less citations with quotes.
            if ext.page_count > 1 {
                out.joined
                    .insert((vid_str.clone(), String::new()), all_pages.join("\n"));
            }

            // Precompute every section locator range.
            for (label, range) in &ext.locators {
                let norm_label: String = label.nfc().collect();
                out.label_ranges.insert(
                    (vid_str.clone(), norm_label.clone()),
                    (range.first, range.last),
                );
                if range.first < range.last && range.first >= 1 && range.last <= ext.page_count {
                    let start_idx = (range.first - 1) as usize;
                    let end_idx = range.last as usize;
                    let text = all_pages[start_idx..end_idx].join("\n");
                    out.joined.insert(
                        (
                            vid_str.clone(),
                            format!("range:{}-{}", range.first, range.last),
                        ),
                        text,
                    );
                }
            }
        }

        out
    }
}

impl EvidenceText for ViewEvidence {
    fn text(&self, source_id: &str, locator: &str) -> Option<&str> {
        let trimmed = locator.trim();
        if trimmed.is_empty() {
            let count = *self.page_counts.get(source_id)?;
            if count == 1 {
                return self
                    .pages
                    .get(&(source_id.to_owned(), 1))
                    .map(String::as_str);
            }
            return self
                .joined
                .get(&(source_id.to_owned(), String::new()))
                .map(String::as_str);
        }

        let parsed = Locator::parse(trimmed).ok()?;
        match parsed {
            Locator::Page(p) => self
                .pages
                .get(&(source_id.to_owned(), p))
                .map(String::as_str),
            Locator::PageRange { start, end } => {
                if start == end {
                    self.pages
                        .get(&(source_id.to_owned(), start))
                        .map(String::as_str)
                } else {
                    self.joined
                        .get(&(source_id.to_owned(), format!("range:{start}-{end}")))
                        .map(String::as_str)
                }
            }
            Locator::Section(text) => {
                let label = strip_section_prefix(&text);
                let norm_label: String = label.nfc().collect();
                let &(first, last) = self.label_ranges.get(&(source_id.to_owned(), norm_label))?;
                if first == last {
                    self.pages
                        .get(&(source_id.to_owned(), first))
                        .map(String::as_str)
                } else {
                    self.joined
                        .get(&(source_id.to_owned(), format!("range:{first}-{last}")))
                        .map(String::as_str)
                }
            }
            Locator::Sheet(_)
            | Locator::Record(_)
            | Locator::Field(_)
            | Locator::Extension { .. } => None,
        }
    }
}

/// Builds the sorted, metadata-only [`CiteFact`] table for `view` (no source text).
#[must_use]
pub fn cite_facts(view: &LabelledView) -> Vec<CiteFact> {
    let mut facts = Vec::new();
    let tree = view.tree();

    // Collect every version superseded by another source row in the view.
    let mut superseded_versions: BTreeSet<String> = BTreeSet::new();
    let mut source_tiers: BTreeMap<String, Option<AuthorityTier>> = BTreeMap::new();
    for src in view.sources() {
        let vid_str = format!("{}-v{}", src.value.source_id, src.value.version);
        source_tiers.insert(vid_str, src.value.authority_tier);
        for sup in &src.value.supersedes {
            superseded_versions.insert(sup.to_string());
        }
    }

    for src in view.sources() {
        let vid_str = format!("{}-v{}", src.value.source_id, src.value.version);
        let locators = match VersionId::parse(&vid_str)
            .ok()
            .and_then(|vid| read_extraction(tree, &vid))
        {
            Some(ext) => {
                let tables = if ext.method.name() == crate::extraction::methods::CSV_ROWS
                    && let Some(rows) = ext.row_count
                {
                    vec![TableFact {
                        sheet: None,
                        rows,
                        columns: None,
                    }]
                } else if ext.method.name() == crate::extraction::methods::XLSX_SHEETS {
                    ext.sheets
                        .values()
                        .map(|s| TableFact {
                            sheet: Some(s.name.clone()),
                            rows: s.rows,
                            columns: Some(s.columns),
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                LocatorFacts {
                    available: true,
                    pages: ext.page_count,
                    labels: ext.locators.keys().cloned().collect(),
                    tables,
                }
            }
            None => LocatorFacts::default(),
        };
        facts.push(CiteFact {
            id: vid_str.clone(),
            kind: KeyKind::Version,
            superseded: superseded_versions.contains(&vid_str),
            weak: src.value.authority_tier == Some(AuthorityTier::D),
            locators,
            evidence: None,
        });
    }

    // Collect every claim superseded by another claim in the view.
    let mut superseded_claims: BTreeSet<String> = BTreeSet::new();
    for cl in view.claims() {
        if !cl.value.superseded_by.is_empty() {
            superseded_claims.insert(cl.value.claim_id.to_string());
        }
        for sup in &cl.value.supersedes {
            superseded_claims.insert(sup.to_string());
        }
    }

    for cl in view.claims() {
        let cid = cl.value.claim_id.to_string();
        let evidence = match (&cl.value.source_id, cl.value.version) {
            (Some(sid), Some(ver)) => Some(EvidenceRef {
                source_id: format!("{sid}-v{ver}"),
                locator: cl.value.locator.clone().unwrap_or_default(),
            }),
            _ => None,
        };
        let source_is_tier_d = evidence
            .as_ref()
            .and_then(|ev| source_tiers.get(&ev.source_id))
            .is_some_and(|t| *t == Some(AuthorityTier::D));
        let claim_weak = matches!(
            cl.value.verification,
            Verification::Unchecked | Verification::Unresolved | Verification::Contradicted
        );
        facts.push(CiteFact {
            id: cid.clone(),
            kind: KeyKind::Claim,
            superseded: superseded_claims.contains(&cid),
            weak: claim_weak || source_is_tier_d,
            locators: LocatorFacts::default(),
            evidence,
        });
    }

    for q in view.questions() {
        facts.push(CiteFact {
            id: q.value.question_id.to_string(),
            kind: KeyKind::Question,
            superseded: false,
            weak: false,
            locators: LocatorFacts::default(),
            evidence: None,
        });
    }

    for x in view.conflicts() {
        facts.push(CiteFact {
            id: x.value.conflict_id.to_string(),
            kind: KeyKind::Conflict,
            superseded: false,
            weak: false,
            locators: LocatorFacts::default(),
            evidence: None,
        });
    }

    for page in view.pages() {
        let pid = page.id.as_str();
        if is_answer_note_id(pid) {
            facts.push(CiteFact {
                id: pid.to_owned(),
                kind: KeyKind::Note,
                superseded: false,
                weak: true,
                locators: LocatorFacts::default(),
                evidence: None,
            });
        }
    }

    facts.sort_by(|a, b| a.id.cmp(&b.id));
    facts
}

fn is_answer_note_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 12
        && bytes[0..3].iter().all(u8::is_ascii_lowercase)
        && &bytes[3..9] == b"-note-"
        && bytes[9..12].iter().all(u8::is_ascii_digit)
}

/// Checks `answer` against `view` and an optional [`ContextIds`] set.
#[must_use]
pub fn cite_check(view: &LabelledView, answer: &str, context: Option<&ContextIds>) -> CiteReport {
    let facts = cite_facts(view);
    let evidence = ViewEvidence::new(view);
    check_facts(&facts, &evidence, answer, context)
}

/// Checks `answer` against precomputed [`CiteFact`] metadata and an [`EvidenceText`] provider.
#[must_use]
pub fn check_facts(
    facts: &[CiteFact],
    evidence: &dyn EvidenceText,
    answer: &str,
    context: Option<&ContextIds>,
) -> CiteReport {
    let fact_map: BTreeMap<&str, &CiteFact> = facts.iter().map(|f| (f.id.as_str(), f)).collect();

    let lexed = lex(answer, Mode::Tolerant);

    // Collect all citation spans (both parsed citations and unreadable lex findings) for
    // reading-order evaluation and sentence coverage.
    #[derive(Clone)]
    enum RawItem<'a> {
        Parsed(&'a crate::cite::Citation),
        BrokenFinding,
    }

    let mut items: Vec<(usize, usize, RawItem<'_>)> = Vec::new();
    for c in &lexed.citations {
        items.push((c.span.start, c.span.end, RawItem::Parsed(c)));
    }
    for f in &lexed.findings {
        items.push((f.span.start, f.span.end, RawItem::BrokenFinding));
    }
    items.sort_by_key(|(s, e, _)| (*s, *e));

    let mut lines: Vec<CiteLine> = Vec::new();
    let mut neutral: Vec<String> = Vec::new();
    let mut unresolved: usize = 0;

    for &(span_start, span_end, ref item) in &items {
        let reference = raw_reference_slice(answer, span_start, span_end);
        match item {
            RawItem::BrokenFinding => {
                unresolved += 1;
                lines.push(CiteLine {
                    verdict: CiteVerdict {
                        reference,
                        status: CiteStatus::Broken,
                        source_exists: false,
                        locator: FactVerdict::NotApplicable,
                        quote: FactVerdict::NotApplicable,
                    },
                    code: Some(Code::Fb0701),
                    excerpt: None,
                    non_canonical: false,
                });
            }
            RawItem::Parsed(cit) => {
                // Neutral question/conflict references.
                if matches!(cit.key_kind, KeyKind::Question | KeyKind::Conflict) {
                    if fact_map.contains_key(cit.key.as_str()) {
                        neutral.push(reference);
                        continue;
                    }
                    // Absent question/conflict is broken.
                    unresolved += 1;
                    lines.push(CiteLine {
                        verdict: CiteVerdict {
                            reference,
                            status: CiteStatus::Broken,
                            source_exists: false,
                            locator: FactVerdict::NotApplicable,
                            quote: FactVerdict::NotApplicable,
                        },
                        code: Some(Code::Fb0701),
                        excerpt: None,
                        non_canonical: cit.non_canonical,
                    });
                    continue;
                }

                // Answer-only note reference (`[@<area>-note-<nnn>]`).
                if cit.key_kind == KeyKind::Note {
                    let Some(fact) = fact_map.get(cit.key.as_str()).copied() else {
                        unresolved += 1;
                        lines.push(CiteLine {
                            verdict: CiteVerdict {
                                reference,
                                status: CiteStatus::Broken,
                                source_exists: false,
                                locator: FactVerdict::NotApplicable,
                                quote: FactVerdict::NotApplicable,
                            },
                            code: Some(Code::Fb0701),
                            excerpt: None,
                            non_canonical: cit.non_canonical,
                        });
                        continue;
                    };
                    let outside = context.is_some_and(|ctx| !ctx.contains(&fact.id));
                    let status = if outside {
                        CiteStatus::OutsideContext
                    } else {
                        CiteStatus::Weak
                    };
                    lines.push(CiteLine {
                        verdict: CiteVerdict {
                            reference,
                            status,
                            source_exists: true,
                            locator: FactVerdict::NotApplicable,
                            quote: FactVerdict::NotApplicable,
                        },
                        code: status.primary_code(),
                        excerpt: None,
                        non_canonical: cit.non_canonical,
                    });
                    continue;
                }

                // Version or Claim citation.
                let Some(fact) = fact_map.get(cit.key.as_str()).copied() else {
                    unresolved += 1;
                    lines.push(CiteLine {
                        verdict: CiteVerdict {
                            reference,
                            status: CiteStatus::Broken,
                            source_exists: false,
                            locator: FactVerdict::NotApplicable,
                            quote: FactVerdict::NotApplicable,
                        },
                        code: Some(Code::Fb0701),
                        excerpt: None,
                        non_canonical: cit.non_canonical,
                    });
                    continue;
                };

                // Resolve target source + locator for locator and quotation checks.
                let (ev_source_id, ev_locator, locator_verdict) =
                    check_citation_locator(cit, fact, &fact_map);

                let quoted_text = extract_adjacent_quote(answer, span_start);
                let (quote_verdict, evidence_text_opt) = match (&ev_source_id, &ev_locator) {
                    (Some(sid), Some(loc)) => {
                        let ev_txt = evidence.text(sid, loc);
                        let qv = match quoted_text.as_deref() {
                            None => FactVerdict::NotApplicable,
                            Some(q) => match ev_txt {
                                None => FactVerdict::Unchecked,
                                Some(src_text) => {
                                    if quote::find(q, &[src_text], 1..=1).is_some() {
                                        FactVerdict::Verified
                                    } else {
                                        FactVerdict::Mismatch
                                    }
                                }
                            },
                        };
                        (qv, ev_txt)
                    }
                    _ => {
                        let qv = if quoted_text.is_some() {
                            FactVerdict::Unchecked
                        } else {
                            FactVerdict::NotApplicable
                        };
                        (qv, None)
                    }
                };

                let outside = context.is_some_and(|ctx| !ctx.contains(&fact.id));
                let status = if locator_verdict == FactVerdict::Mismatch {
                    CiteStatus::BrokenLocator
                } else if outside {
                    CiteStatus::OutsideContext
                } else if fact.superseded {
                    CiteStatus::Superseded
                } else if fact.weak {
                    CiteStatus::Weak
                } else if locator_verdict == FactVerdict::Unchecked {
                    CiteStatus::UncheckedLocator
                } else if quote_verdict == FactVerdict::Unchecked {
                    CiteStatus::UncheckedQuote
                } else if quote_verdict == FactVerdict::Mismatch {
                    CiteStatus::QuoteMismatch
                } else {
                    CiteStatus::Verified
                };

                if locator_verdict.is_unresolved() || quote_verdict.is_unresolved() {
                    unresolved += 1;
                }

                let excerpt = if status == CiteStatus::Verified {
                    evidence_text_opt.map(truncate_excerpt)
                } else {
                    None
                };

                lines.push(CiteLine {
                    verdict: CiteVerdict {
                        reference,
                        status,
                        source_exists: true,
                        locator: locator_verdict,
                        quote: quote_verdict,
                    },
                    code: status.primary_code(),
                    excerpt,
                    non_canonical: cit.non_canonical,
                });
            }
        }
    }

    // Sentence classification: uncited sentences & abstentions.
    let sents = sentences::split(answer);
    let mut uncited: Vec<String> = Vec::new();
    let mut abstentions: usize = 0;

    for s in &sents {
        let has_citation = items
            .iter()
            .any(|&(c_start, c_end, _)| c_start < s.end && c_end > s.start);
        if has_citation {
            continue;
        }
        if sentences::is_abstention(&s.text) {
            abstentions += 1;
        } else {
            uncited.push(s.text.clone());
        }
    }

    let total = lines.len();
    let only_abstentions =
        abstentions > 0 && lines.is_empty() && neutral.is_empty() && uncited.is_empty();

    CiteReport {
        lines,
        neutral,
        uncited,
        abstentions,
        unresolved,
        total,
        only_abstentions,
    }
}

fn raw_reference_slice(answer: &str, start: usize, end: usize) -> String {
    let raw = answer.get(start..end).unwrap_or("");
    let inner = raw
        .strip_prefix('[')
        .unwrap_or(raw)
        .strip_suffix(']')
        .unwrap_or(raw);
    inner.trim().to_owned()
}

fn truncate_excerpt(text: &str) -> String {
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(EXCERPT_MAX_CHARS).collect()
}

fn check_citation_locator(
    cit: &crate::cite::Citation,
    fact: &CiteFact,
    fact_map: &BTreeMap<&str, &CiteFact>,
) -> (Option<String>, Option<String>, FactVerdict) {
    match fact.kind {
        KeyKind::Version => match &cit.locator {
            None => (
                Some(fact.id.clone()),
                Some(String::new()),
                FactVerdict::NotApplicable,
            ),
            Some(loc) => {
                let v = check_locator_against_facts(&loc.parsed, &fact.locators);
                (Some(fact.id.clone()), Some(loc.text.clone()), v)
            }
        },
        KeyKind::Claim => {
            let Some(ev) = &fact.evidence else {
                return (None, None, FactVerdict::NotApplicable);
            };
            if ev.locator.trim().is_empty() {
                return (
                    Some(ev.source_id.clone()),
                    Some(String::new()),
                    FactVerdict::NotApplicable,
                );
            }
            let Some(src_fact) = fact_map.get(ev.source_id.as_str()).copied() else {
                return (
                    Some(ev.source_id.clone()),
                    Some(ev.locator.clone()),
                    FactVerdict::Unchecked,
                );
            };
            let v = match Locator::parse(&ev.locator) {
                Ok(parsed) => check_locator_against_facts(&parsed, &src_fact.locators),
                Err(_) => FactVerdict::Unchecked,
            };
            (Some(ev.source_id.clone()), Some(ev.locator.clone()), v)
        }
        _ => (None, None, FactVerdict::NotApplicable),
    }
}

fn check_locator_against_facts(locator: &Locator, facts: &LocatorFacts) -> FactVerdict {
    if !facts.available {
        return FactVerdict::Unchecked;
    }
    match locator {
        Locator::Page(p) => {
            if *p >= 1 && *p <= facts.pages {
                FactVerdict::Verified
            } else {
                FactVerdict::Mismatch
            }
        }
        Locator::PageRange { start, end } => {
            if *start >= 1 && *start <= *end && *end <= facts.pages {
                FactVerdict::Verified
            } else {
                FactVerdict::Mismatch
            }
        }
        Locator::Section(text) => {
            let label = strip_section_prefix(text);
            let norm_label: String = label.nfc().collect();
            let found = facts
                .labels
                .iter()
                .any(|k| k.nfc().collect::<String>() == norm_label);
            if found {
                FactVerdict::Verified
            } else {
                FactVerdict::Mismatch
            }
        }
        Locator::Record(text) => check_rec_locator(text, &facts.tables),
        Locator::Sheet(text) => check_sheet_locator(text, &facts.tables),
        Locator::Field(_) | Locator::Extension { .. } => FactVerdict::Unchecked,
    }
}

fn strip_section_prefix(text: &str) -> &str {
    if let Some(rest) = text.strip_prefix("sec. ") {
        rest
    } else if let Some(rest) = text.strip_prefix("§ ") {
        rest
    } else if let Some(rest) = text.strip_prefix("para. ") {
        rest
    } else {
        text
    }
}

fn unescape_sheet_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            match &raw[i..i + 3] {
                "%25" => {
                    out.push('%');
                    i += 3;
                    continue;
                }
                "%3B" => {
                    out.push(';');
                    i += 3;
                    continue;
                }
                "%5D" => {
                    out.push(']');
                    i += 3;
                    continue;
                }
                _ => {}
            }
        }
        if let Some(ch) = raw[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out.nfc().collect()
}

fn check_rec_locator(text: &str, tables: &[TableFact]) -> FactVerdict {
    if tables.is_empty() {
        return FactVerdict::Unchecked;
    }
    let rest = text.strip_prefix("rec ").unwrap_or(text).trim();
    if let Some(bang) = rest.rfind('!') {
        let sheet_name = unescape_sheet_name(&rest[..bang]);
        let row_str = &rest[bang + 1..];
        let Ok(row_num) = row_str.parse::<u32>() else {
            return FactVerdict::Mismatch;
        };
        let Some(table) = tables.iter().find(|t| {
            t.sheet.as_deref().map(|s| s.nfc().collect::<String>()) == Some(sheet_name.clone())
        }) else {
            return FactVerdict::Mismatch;
        };
        if row_num >= 1 && row_num <= table.rows {
            FactVerdict::Verified
        } else {
            FactVerdict::Mismatch
        }
    } else {
        let Ok(row_num) = rest.parse::<u32>() else {
            return FactVerdict::Mismatch;
        };
        let Some(table) = tables.iter().find(|t| t.sheet.is_none()) else {
            return FactVerdict::Mismatch;
        };
        if row_num >= 1 && row_num <= table.rows {
            FactVerdict::Verified
        } else {
            FactVerdict::Mismatch
        }
    }
}

fn check_sheet_locator(text: &str, tables: &[TableFact]) -> FactVerdict {
    if tables.is_empty() {
        return FactVerdict::Unchecked;
    }
    let rest = text.strip_prefix("sheet ").unwrap_or(text).trim();
    let Some(bang) = rest.rfind('!') else {
        return FactVerdict::Mismatch;
    };
    let sheet_name = unescape_sheet_name(&rest[..bang]);
    let range_str = &rest[bang + 1..];

    let Some(table) = tables.iter().find(|t| {
        t.sheet.as_deref().map(|s| s.nfc().collect::<String>()) == Some(sheet_name.clone())
    }) else {
        return FactVerdict::Mismatch;
    };

    let Some((col1, row1, col2, row2)) = parse_cell_or_range(range_str) else {
        return FactVerdict::Mismatch;
    };
    if row1 < 1 || row2 < row1 || col1 < 1 || col2 < col1 {
        return FactVerdict::Mismatch;
    }
    let max_row = table.rows.saturating_add(1);
    if row2 > max_row {
        return FactVerdict::Mismatch;
    }
    if let Some(max_col) = table.columns
        && col2 > max_col
    {
        return FactVerdict::Mismatch;
    }
    FactVerdict::Verified
}

fn parse_cell_or_range(s: &str) -> Option<(u32, u32, u32, u32)> {
    if let Some((a, b)) = s.split_once(':') {
        let (c1, r1) = parse_cell(a)?;
        let (c2, r2) = parse_cell(b)?;
        Some((c1, r1, c2, r2))
    } else {
        let (c, r) = parse_cell(s)?;
        Some((c, r, c, r))
    }
}

fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut col: u32 = 0;
    while i < bytes.len() && bytes[i].is_ascii_uppercase() {
        col = col
            .checked_mul(26)?
            .checked_add(u32::from(bytes[i] - b'A' + 1))?;
        i += 1;
    }
    if col == 0 || i >= bytes.len() {
        return None;
    }
    let row = s[i..].parse::<u32>().ok()?;
    Some((col, row))
}

/// Extracts a quotation of at least [`MIN_QUOTE_WORDS`] words directly before `cite_start`
/// (with only whitespace between the closing quote mark and the citation bracket).
fn extract_adjacent_quote(answer: &str, cite_start: usize) -> Option<String> {
    let before = answer.get(..cite_start)?;
    let trimmed = before.trim_end();
    let (without_close, open_char) = if let Some(rest) = trimmed.strip_suffix('"') {
        (rest, '"')
    } else {
        let rest = trimmed.strip_suffix('\u{201D}')?;
        (rest, '\u{201C}')
    };

    let open_idx = without_close.rfind(open_char)?;
    let quoted = &without_close[open_idx + open_char.len_utf8()..];
    let norm = quote::normalise(quoted);
    let words = norm.split_whitespace().count();
    if words >= MIN_QUOTE_WORDS {
        Some(quoted.to_owned())
    } else {
        None
    }
}
