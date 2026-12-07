//! Part 7 (`Sources`) model builder (`sources_block.rs`).
//!
//! **Responsibility.** Build one numbered `Sources` row per distinct cited target
//! (`1..=K`) in order of first citation, handling both claim citations (`[@CL-...]`)
//! and direct source-version citations (`[@S-nnnn-v<k> ...]`) with back-references to
//! markers in reading order, without inventing claims, verification statuses, or quotes
//! on direct source rows.

use std::collections::BTreeMap;

use fieldbook_core::egress::LabelledView;
use fieldbook_core::ids::ClaimId;
use fieldbook_core::schema::{ClaimKind, Lifecycle, SourceRow, Verification};

use crate::cite::{OriginalAvailability, located_original_href};
use crate::inline::{CitationMarker, CitationTarget, find_claim, find_source};
use crate::links::{
    claim_href, escape_html, render_citation_chip_with, render_claim_mark, version_href,
};
use crate::site::PlannedPaths;

/// 12×12 stroke check icon (`HANDOFF.md` §7).
pub const ICON_CHECK: &str = "<svg class=\"ic\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path d=\"M3.5 8.5 6.5 11.5 12.5 4.5\"/></svg>";

/// 12×12 stroke clock icon (`HANDOFF.md` §7).
pub const ICON_CLOCK: &str = "<svg class=\"ic\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><circle cx=\"8\" cy=\"8\" r=\"5.5\"/><path d=\"M8 5v3.5l2.5 1.5\"/></svg>";

/// 12×12 stroke alert triangle icon (`HANDOFF.md` §7).
pub const ICON_ALERT: &str = "<svg class=\"ic\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path d=\"M8 2.5 14 13H2L8 2.5Z\"/><path d=\"M8 6.5v3\"/><circle cx=\"8\" cy=\"11.2\" r=\"0.6\"/></svg>";

/// 12×12 stroke cross icon (`HANDOFF.md` §7).
pub const ICON_X: &str = "<svg class=\"ic\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><path d=\"M4.5 4.5 11.5 11.5M11.5 4.5 4.5 11.5\"/></svg>";

/// 12×12 stroke pin icon (`HANDOFF.md` §7).
pub const ICON_PIN: &str = "<svg class=\"ic\" viewBox=\"0 0 16 16\" aria-hidden=\"true\"><circle cx=\"8\" cy=\"6\" r=\"2.5\"/><path d=\"M8 8.5v5\"/></svg>";

/// Return `(variant_class, display_label, icon_svg)` for a claim's [`Verification`] state
/// as specified in `HANDOFF.md` §7.
#[must_use]
pub const fn verification_presentation(
    ver: Verification,
) -> (&'static str, &'static str, &'static str) {
    match ver {
        Verification::PrimarySourceSupported => ("ok", "Primary-source supported", ICON_CHECK),
        Verification::Unchecked => ("warn", "Unchecked", ICON_CLOCK),
        Verification::Stale => ("warn", "Stale", ICON_CLOCK),
        Verification::Unresolved => ("warn", "Unresolved", ICON_ALERT),
        Verification::Contradicted => ("bad", "Contradicted", ICON_X),
    }
}

/// Render a verification `StatusChip` (plus `Assumption` chip when `kind == ClaimKind::Assumption`).
#[must_use]
pub fn render_verification_chips(ver: Verification, kind: ClaimKind) -> String {
    let (variant, label, icon) = verification_presentation(ver);
    let mut out = format!(
        "<span class=\"chip {variant}\">{icon}<span>{}</span></span>",
        escape_html(label)
    );
    if kind == ClaimKind::Assumption {
        out.push_str(&format!(
            " <span class=\"chip info\">{ICON_PIN}<span>Assumption</span></span>"
        ));
    }
    out
}

/// The register's own word for a claim's status, as the quiet `Status:` line of a Reference
/// says it: no colour, icon or certification beyond what the register records.
#[must_use]
pub const fn status_word(ver: Verification) -> &'static str {
    match ver {
        Verification::PrimarySourceSupported => "Supported",
        Verification::Unchecked => "Unchecked",
        Verification::Stale => "Stale",
        Verification::Unresolved => "Unresolved",
        Verification::Contradicted => "Contradicted",
    }
}

/// The source a Reference names: its title, the cited place, the effective date and the
/// version id that the quiet line prints. Built from the same link rules as the citation chip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceSource {
    /// Version identifier (`S-nnnn-v<k>`), printed only on the Reference's quiet line.
    pub version_id: String,
    /// Source identifier (`S-nnnn`), used to count the distinct sources of a page.
    pub source_id: String,
    /// Source title from `sources.csv`; the version id when the version is not in the view.
    pub title: String,
    /// The cited place (`§ 15.403-4`, `p. 23`) when the citation names one.
    pub locator: Option<String>,
    /// "effective 2025-01-01", or "as of 2025-01-01" when the source has no effective date.
    pub date_text: Option<String>,
    /// Where the title links: the shipped original at the cited page, or the source's page.
    pub href: Option<String>,
    /// `Metadata only` or `Held: <reason>` when the version has no readable original.
    pub note: Option<String>,
}

/// Builds the [`ReferenceSource`] of `version_id` cited at `locator`.
fn reference_source(
    from_path: &str,
    version_id: &str,
    locator: Option<&str>,
    source: Option<&SourceRow>,
    planned: &PlannedPaths,
    availability: &OriginalAvailability,
) -> ReferenceSource {
    let held = source.is_some_and(|s| s.lifecycle == Lifecycle::Quarantined);
    let metadata_only = source.is_some_and(|s| s.location.starts_with("metadata-only:"));
    let note = if held {
        let reason = source
            .and_then(|s| s.note.as_deref())
            .filter(|n| !n.is_empty())
            .unwrap_or("held");
        Some(format!("Held: {reason}"))
    } else if metadata_only {
        Some("Metadata only".to_owned())
    } else {
        None
    };
    let href = if held {
        None
    } else {
        located_original_href(from_path, version_id, locator, availability)
            .or_else(|| version_href(from_path, version_id, false, planned))
    };
    let date_text = source.map(|s| match s.effective_from {
        Some(date) => format!("effective {date}"),
        None => format!("as of {}", s.as_of),
    });
    ReferenceSource {
        version_id: version_id.to_owned(),
        source_id: version_id
            .rsplit_once("-v")
            .map_or(version_id, |(sid, _)| sid)
            .to_owned(),
        title: source.map_or_else(|| version_id.to_owned(), |s| s.title.clone()),
        locator: locator.filter(|l| !l.is_empty()).map(str::to_owned),
        date_text,
        href,
        note,
    }
}

/// A rendered claim row inside Part 7 (`Sources`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimSourceRow {
    /// The register's status word for the claim (`Supported`, `Unchecked`, ...).
    pub status_word: &'static str,
    /// The cited source, or `None` when the claim names none yet.
    pub reference: Option<ReferenceSource>,
    /// Claim identifier (`CL-...`).
    pub claim_id: String,
    /// Link of the claim in the claims register, when that page is built.
    pub claim_href: Option<String>,
    /// Rendered `ClaimMark` HTML (`<a>` if the claim's part page `claims/<AREA>-<part>.html` is planned, `<span>` otherwise).
    pub claim_mark_html: String,
    /// Rendered verification `StatusChip` HTML.
    pub status_chip_html: String,
    /// Rendered `CitationChip` HTML (source version + locator, or `No source yet`).
    pub citation_chip_html: String,
    /// Claim statement text.
    pub statement: String,
    /// Optional verbatim quote from the claim row.
    pub quote: Option<String>,
    /// Optional verified date (`YYYY-MM-DD`).
    pub verified_on: Option<String>,
    /// Optional role that verified the claim (`owner`, `lead`).
    pub verified_by_role: Option<String>,
}

/// A rendered direct source-version row inside Part 7 (`Sources`).
///
/// Carries the `CitationChip` and available source metadata from `LabelledView::sources`,
/// without inventing a claim, verification status, or quote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectVersionSourceRow {
    /// The cited source version.
    pub reference: ReferenceSource,
    /// Rendered `CitationChip` HTML (`S-nnnn-v<k>` and optional locator).
    pub citation_chip_html: String,
    /// Source title from `sources.csv` when present in the view.
    pub title: Option<String>,
    /// Source publisher from `sources.csv` when present in the view.
    pub publisher: Option<String>,
    /// Source `as_of` date from `sources.csv` when present in the view.
    pub as_of: Option<String>,
    /// Source `published` date from `sources.csv` when present in the view.
    pub published: Option<String>,
}

/// Variant of a numbered row in Part 7 (`Sources`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceRowKind {
    /// Row backed by a claim citation (`[@CL-...]`).
    Claim(ClaimSourceRow),
    /// Row backed by a direct source-version citation (`[@S-nnnn-v<k> ...]`).
    Version(DirectVersionSourceRow),
}

/// Format 1-based index `k` as bijective base-26 lowercase letters (`a..z`, `aa..ab`, etc.).
fn cite_letter(mut k: usize) -> String {
    let mut chars = Vec::new();
    while k > 0 {
        let rem: u8 = u8::try_from((k - 1) % 26).unwrap_or_default();
        let ch = char::from(b'a' + rem);
        chars.push(ch);
        k = (k - 1) / 26;
    }
    chars.reverse();
    chars.into_iter().collect()
}

/// A back-reference link from a Sources row to a citation marker in the text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackRef {
    /// Anchor link target (`#cite-ref-{n}-{k}`).
    pub href: String,
    /// Short letter label (`a`..`z`, `aa`, `ab`, ...) representing 1-based marker position `k`.
    pub letter: String,
    /// Accessible name for the link (`aria-label`).
    pub label: String,
}

/// One numbered `<li id="cite-{number}">` entry in Part 7 (`Sources`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NumberedSourceRow {
    /// 1-based marker number matching `<a class="cite-n" href="#cite-{number}">`.
    pub number: usize,
    /// Claim or direct source-version row payload.
    pub kind: SourceRowKind,
    /// Back-references to markers citing this row in reading order.
    pub back_refs: Vec<BackRef>,
}

/// Build the ordered list of [`NumberedSourceRow`]s for Part 7 (`Sources`) from `markers`.
///
/// Distinct targets are assigned one row per number in number order, each with
/// back-references to its citation markers in reading order.
/// `availability` says which source versions have a shipped original, so a `p.` or `pp.`
/// citation of a PDF links to the original at its first page.
#[must_use]
pub fn build_sources_rows(
    from_path: &str,
    markers: &[CitationMarker],
    view: &LabelledView,
    planned: &PlannedPaths,
    availability: &OriginalAvailability,
) -> Vec<NumberedSourceRow> {
    let mut grouped: BTreeMap<usize, Vec<&CitationMarker>> = BTreeMap::new();
    for marker in markers {
        grouped.entry(marker.number).or_default().push(marker);
    }

    let mut rows = Vec::with_capacity(grouped.len());
    for (number, row_markers) in grouped {
        let Some(&first_marker) = row_markers.first() else {
            continue;
        };

        let count = row_markers.len();
        let back_refs = row_markers
            .iter()
            .map(|m| {
                let letter = cite_letter(m.position);
                let label = if count == 1 {
                    "Back to the citation in the text".to_owned()
                } else {
                    format!("Back to citation {letter} of {count} in the text")
                };
                BackRef {
                    href: format!("#cite-ref-{number}-{}", m.position),
                    letter,
                    label,
                }
            })
            .collect();

        let kind = match &first_marker.target {
            CitationTarget::Claim(claim_id) => SourceRowKind::Claim(build_claim_row(
                from_path,
                claim_id,
                view,
                planned,
                availability,
            )),
            CitationTarget::Version {
                version_id,
                locator,
            } => {
                let source_row = find_source(view, &version_id.source(), version_id.version());
                let citation_chip_html = render_citation_chip_with(
                    from_path,
                    version_id.as_str(),
                    locator.as_deref(),
                    source_row,
                    planned,
                    availability,
                );
                let reference = reference_source(
                    from_path,
                    version_id.as_str(),
                    locator.as_deref(),
                    source_row,
                    planned,
                    availability,
                );
                SourceRowKind::Version(DirectVersionSourceRow {
                    reference,
                    citation_chip_html,
                    title: source_row.map(|s| s.title.clone()),
                    publisher: source_row.map(|s| s.publisher.clone()),
                    as_of: source_row.map(|s| s.as_of.to_string()),
                    published: source_row
                        .and_then(|s| s.published.as_ref().map(ToString::to_string)),
                })
            }
        };
        rows.push(NumberedSourceRow {
            number,
            kind,
            back_refs,
        });
    }
    rows
}

/// Builds the citation chip of a claim row from the claim's own source version and locator.
pub(crate) fn claim_citation_chip(
    from_path: &str,
    claim: Option<&fieldbook_core::schema::ClaimRow>,
    view: &LabelledView,
    planned: &PlannedPaths,
    availability: &OriginalAvailability,
) -> String {
    match claim.and_then(|c| c.source_id.as_ref().zip(c.version)) {
        Some((sid, ver_num)) => {
            let vid = format!("{sid}-v{ver_num}");
            let source_row = find_source(view, sid, ver_num);
            render_citation_chip_with(
                from_path,
                &vid,
                claim.and_then(|c| c.locator.as_deref()),
                source_row,
                planned,
                availability,
            )
        }
        None => "<span class=\"cite neutral\">No source yet</span>".to_owned(),
    }
}

fn build_claim_row(
    from_path: &str,
    claim_id: &ClaimId,
    view: &LabelledView,
    planned: &PlannedPaths,
    availability: &OriginalAvailability,
) -> ClaimSourceRow {
    let claim = find_claim(view, claim_id);

    let ver = claim.map_or(Verification::Unchecked, |c| c.verification);
    let claim_kind = claim.map_or(ClaimKind::Fact, |c| c.kind);
    let (variant, ver_label, icon_svg) = verification_presentation(ver);
    let claim_mark_html =
        render_claim_mark(from_path, claim_id, variant, ver_label, icon_svg, planned);
    let status_chip_html = render_verification_chips(ver, claim_kind);

    let citation_chip_html = claim_citation_chip(from_path, claim, view, planned, availability);
    let reference = claim
        .and_then(|c| {
            c.source_id
                .as_ref()
                .zip(c.version)
                .map(|zipped| (c, zipped))
        })
        .map(|(c, (sid, ver_num))| {
            reference_source(
                from_path,
                &format!("{sid}-v{ver_num}"),
                c.locator.as_deref(),
                find_source(view, sid, ver_num),
                planned,
                availability,
            )
        });

    ClaimSourceRow {
        status_word: status_word(ver),
        reference,
        claim_id: claim_id.to_string(),
        claim_href: claim_href(from_path, claim_id, planned),
        claim_mark_html,
        status_chip_html,
        citation_chip_html,
        statement: claim.map_or_else(String::new, |c| c.statement.clone()),
        quote: claim.and_then(|c| c.quote.clone()),
        verified_on: claim.and_then(|c| c.verified_on.map(|d| d.to_string())),
        verified_by_role: claim.and_then(|c| c.verified_by_role.map(|r| r.as_str().to_owned())),
    }
}
