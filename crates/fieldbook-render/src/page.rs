//! Reader page renderer (`p/<page-id>.html`) in the frozen part order (`build-page`).
//!
//! **Responsibility.** Render a [`PageEntry`] and [`LabelledView`] into `templates/page.html`
//! (and wrap it in the global frame via [`crate::frame::wrap`]), keeping the eight parts in
//! the order of [`fieldbook_core::strings::parts`], computing `review_by` through
//! [`fieldbook_core::review::page_review_by`], building Part 7 (`Sources`) strictly from
//! resolved citations via [`crate::sources_block`], and rendering Part 8 (`Change note`),
//! `ConflictBox`es, and `EvidenceCard`s.

use std::collections::BTreeSet;

use askama::Template;
use fieldbook_core::CivilDate;
use fieldbook_core::assist::PackSource;
use fieldbook_core::check::PageEntry;
use fieldbook_core::cite::KeyKind;
use fieldbook_core::date::{PartialDate, review_by};
use fieldbook_core::egress::{Dest, LabelledView};
use fieldbook_core::ids::{ClaimId, ConflictId};
use fieldbook_core::review::{newest_change_note_date, page_review_by};
use fieldbook_core::schema::{
    ChangeClass, ClaimRow, ConflictStatus, PageStatus, PageType, Readiness, Verification,
};
use fieldbook_core::strings;
use pulldown_cmark::{Options, Parser};

use crate::chip;
use crate::cite::OriginalAvailability;
use crate::frame::{Crumb, FrameInput, StoreContext, render_page as render_frame_page};
use crate::inline::{
    CitationTarget, InlineRenderer, find_claim, find_conflict, find_page, first_sentence_of_purpose,
};
use crate::links::{area_href, escape_html, render_claim_chip, render_page_link};
use crate::meta::RenderContext;
use crate::nav::{Navigation, subarea_label};
use crate::site::PlannedPaths;
use crate::sources_block::{
    ICON_ALERT, ICON_CHECK, ICON_CLOCK, NumberedSourceRow, SourceRowKind, build_sources_rows,
};

/// Metadata row (`parts/meta_row.html`) below the page `h1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaRowView {
    /// Page identifier (`<area>-<slug>`).
    pub page_id: String,
    /// Page `as_of` date (`YYYY-MM-DD`).
    pub as_of: String,
    /// Computed `review_by` date (`YYYY-MM-DD`).
    pub review_by: String,
    /// Number of distinct cited claims with `Verification::PrimarySourceSupported`.
    pub supported_claims: usize,
    /// Total number of distinct cited claims on the page.
    pub total_claims: usize,
    /// Latest `verified_on` date across cited claims (`YYYY-MM-DD`), or `None` when none is verified.
    pub last_verified: Option<String>,
    /// Canonical `readiness` string (`PUBLIC-NOW`, `SYNTHETIC-NOW`, ...).
    pub readiness: String,
    /// Hidden per-claim rows of the overdue banner, one per computed review date, with the `verify`
    /// chip or, until that command lands, one landing line for the fold.
    pub due_claims_html: String,
    /// True when the page writes the hidden review-overdue banner, false on an unreleased build,
    /// where the build status banner says each page shows its review date.
    pub overdue_banner: bool,
}

/// A part that the reader shows as a closed fold under its heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartFold {
    /// Distinct questions the part lists, shown in the fold's summary; none shows no count.
    pub question_count: usize,
}

/// One rendered part section (`<h2>` + body or empty-part line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedPart {
    /// Frozen part heading text.
    pub heading: String,
    /// Heading `id` anchor from `PageEntry::parts`.
    pub anchor: String,
    /// `true` when the part has no prose content.
    pub is_empty: bool,
    /// Rendered HTML of the part body.
    pub body_html: String,
    /// `Some` when the part is shown as a closed fold (Company calibration with no company overlay).
    pub fold: Option<PartFold>,
}

/// One item in the right-rail "On this page" table of contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TocItem {
    /// Part heading text.
    pub heading: String,
    /// Target anchor `id` (without leading `#`).
    pub anchor: String,
}

/// One parsed line of Part 8 (`parts/change_note.html`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangeNoteLine {
    /// A structured `- CLASS, YYYY-MM-DD: sentence.` item.
    Structured {
        /// Validated [`ChangeClass`] string (`NEW_KNOWLEDGE`, ...).
        class_name: String,
        /// Validated [`CivilDate`] string (`YYYY-MM-DD`).
        date: String,
        /// Change sentence following `: `.
        sentence: String,
    },
    /// Any other non-empty line in the change note part, rendered as plain text.
    Plain(String),
}

impl ChangeNoteLine {
    /// The change class in plain words (`NEW_KNOWLEDGE` reads `New knowledge`); empty for a plain line.
    #[must_use]
    pub fn class_label(&self) -> String {
        match self {
            Self::Structured { class_name, .. } => {
                let lower = class_name.replace('_', " ").to_ascii_lowercase();
                let mut chars = lower.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_ascii_uppercase().to_string() + chars.as_str()
                })
            }
            Self::Plain(_) => String::new(),
        }
    }
}

/// One `ConflictBox` rendered under `Never confuse` (`parts/conflict_box.html`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictBoxView {
    /// Conflict identifier (`XC-nn`).
    pub conflict_id: String,
    /// `true` when `status == ConflictStatus::Resolved`.
    pub is_resolved: bool,
    /// Status chip HTML (`Resolved` or `Unresolved`).
    pub status_chip_html: String,
    /// Conflict topic.
    pub topic: String,
    /// Competing position strings.
    pub positions: Vec<String>,
    /// Resolution text when resolved.
    pub resolution: Option<String>,
    /// Rationale text when resolved.
    pub rationale: Option<String>,
    /// Resolution date (`YYYY-MM-DD`) when resolved.
    pub resolved_on: Option<String>,
}

/// Renders the page status chip HTML (`Stable`, `Reviewed`, or `Draft`).
pub(crate) fn render_page_status_chip(status: PageStatus) -> String {
    match status {
        PageStatus::Stable => {
            format!("<span class=\"chip ok\">{ICON_CHECK}<span>Stable</span></span>")
        }
        PageStatus::Reviewed => {
            format!("<span class=\"chip accent\">{ICON_CHECK}<span>Reviewed</span></span>")
        }
        PageStatus::Draft => {
            format!("<span class=\"chip\">{ICON_CLOCK}<span>Draft</span></span>")
        }
    }
}

fn parse_change_note_line(trimmed: &str) -> ChangeNoteLine {
    if let Some(after_bullet) = trimmed.strip_prefix("- ")
        && let Some((class_part, rest)) = after_bullet.split_once(", ")
        && ChangeClass::parse(class_part).is_ok()
        && let Some((date_part, sentence_part)) = rest.split_once(": ")
        && CivilDate::parse(date_part).is_ok()
        && !sentence_part.trim().is_empty()
    {
        return ChangeNoteLine::Structured {
            class_name: class_part.to_owned(),
            date: date_part.to_owned(),
            sentence: sentence_part.trim().to_owned(),
        };
    }
    ChangeNoteLine::Plain(trimmed.to_owned())
}

pub(crate) fn parse_change_note(body: &str, page: &PageEntry) -> Vec<ChangeNoteLine> {
    let change_heading = strings::parts()[7];
    let Some(part_span) = page.parts().get(change_heading) else {
        return Vec::new();
    };
    if part_span.event_range.is_empty() {
        return Vec::new();
    }
    let body_start_line = page.parts().body_start_line();
    let mut entries = Vec::new();
    for (idx, line) in body.lines().enumerate() {
        let line_num = body_start_line + idx;
        if line_num <= part_span.line || line_num > part_span.end_line {
            continue;
        }
        let trimmed = line.trim();
        if !trimmed.is_empty() {
            entries.push(parse_change_note_line(trimmed));
        }
    }
    entries
}

pub(crate) fn build_part_by_name(
    heading: &str,
    fallback_anchor: &str,
    render_prose: bool,
    page: &PageEntry,
    inline: &mut InlineRenderer<'_>,
) -> RenderedPart {
    let part_span = page.parts().get(heading);
    let anchor = part_span
        .and_then(|ps| page.parts().heading_anchor(ps.heading_event))
        .unwrap_or(fallback_anchor)
        .to_owned();
    let body_html = match (render_prose, part_span) {
        (true, Some(ps)) if !ps.event_range.is_empty() => {
            inline.render_part(ps.event_range.clone())
        }
        _ => String::new(),
    };
    let empty_para = format!("<p>{}</p>", escape_html(strings::empty_part()));
    let empty_li = format!(
        "<ul>\n<li>{}</li>\n</ul>",
        escape_html(strings::empty_part())
    );
    let trimmed_body = body_html.trim();
    let is_empty = part_span.is_none_or(|ps| ps.event_range.is_empty())
        || trimmed_body == empty_para
        || trimmed_body == empty_li;
    RenderedPart {
        heading: heading.to_owned(),
        anchor,
        is_empty,
        body_html,
        fold: None,
    }
}

/// Distinct question ids cited in the `Company calibration` part's text.
fn questions_in_part(page: &PageEntry, view: &LabelledView) -> BTreeSet<String> {
    let mut distinct = BTreeSet::new();
    let Some(part_name) = strings::parts().get(5) else {
        return distinct;
    };
    let Some(ps) = page.parts().get(part_name) else {
        return distinct;
    };
    if ps.event_range.is_empty() {
        return distinct;
    }

    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_TASKLISTS);
    let events: Vec<(_, std::ops::Range<usize>)> = Parser::new_ext(&page.body, opts)
        .into_offset_iter()
        .collect();

    let start_idx = ps.event_range.start.min(events.len());
    let end_idx = ps.event_range.end.min(events.len());
    if start_idx >= end_idx {
        return distinct;
    }

    let Some(start_ev) = events.get(start_idx) else {
        return distinct;
    };
    let Some(end_ev) = events.get(end_idx - 1) else {
        return distinct;
    };
    let r_start = start_ev.1.start;
    let r_end = end_ev.1.end;
    if r_start >= r_end {
        return distinct;
    }

    for cite in view.citations(&page.id) {
        if cite.key_kind == KeyKind::Question
            && cite.span.start >= r_start
            && cite.span.end <= r_end
        {
            distinct.insert(cite.key.clone());
        }
    }
    distinct
}

/// Collects distinct cited claim IDs on a page from rendered markers and citations.
pub(crate) fn collect_distinct_cited_claims(
    page: &PageEntry,
    view: &LabelledView,
    inline: &InlineRenderer<'_>,
) -> Vec<ClaimId> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for marker in inline.markers() {
        if let CitationTarget::Claim(ref cid) = marker.target
            && seen.insert(cid.clone())
        {
            ordered.push(cid.clone());
        }
    }
    for c in view.citations(&page.id) {
        if c.key_kind == KeyKind::Claim
            && let Ok(cid) = ClaimId::parse(&c.key)
            && seen.insert(cid.clone())
        {
            ordered.push(cid);
        }
    }
    ordered
}

/// A claim's `review_by`: the later known of `as_of` and `verified_on` plus its volatility
/// interval (`corpus-format.md#dates`); unknown when both are absent, so it is never overdue.
fn claim_review_by(claim: &ClaimRow) -> Option<CivilDate> {
    let as_of = claim.as_of.map(PartialDate::first_day);
    let base = match (as_of, claim.verified_on) {
        (Some(a), Some(v)) => a.max(v),
        (Some(a), None) => a,
        (None, Some(v)) => v,
        (None, None) => return None,
    };
    Some(review_by(base, claim.volatility))
}

/// The per-claim part of the overdue banner, a fold so that the rows never push the page down.
/// Every row is written hidden with its computed date; `app.js` reveals a row by the viewer's own
/// date and writes how many are due in the summary, so the build reads no clock.
///
/// `verify_landed` is [`chip::VERIFY_LANDED`] on every page; it is a parameter so that both
/// branches stay tested.
#[must_use]
pub fn render_due_claims(
    from_path: &str,
    claim_ids: &[ClaimId],
    view: &LabelledView,
    planned: &PlannedPaths,
    verify_landed: bool,
) -> String {
    let mut rows = String::new();
    for cid in claim_ids {
        let Some(claim) = find_claim(view, cid) else {
            continue;
        };
        let Some(date) = claim_review_by(claim) else {
            continue;
        };
        let action = if verify_landed {
            let Ok(command) = chip::quote(chip::KEY_VERIFY, &[("claim-id", cid.as_str())]) else {
                continue;
            };
            chip::render(&command)
        } else {
            String::new()
        };
        rows.push_str(&format!(
            "<li class=\"due-claim\" data-claim-review-by=\"{date}\" hidden>{} <span class=\"meta\">Review date <time datetime=\"{date}\">{date}</time></span>{}</li>",
            render_claim_chip(from_path, cid, planned),
            action,
        ));
    }
    if rows.is_empty() {
        return String::new();
    }
    let how = if verify_landed {
        "<p>Read the cited original, then run the command with the date you checked it in place of YYYY-MM-DD.</p>"
            .to_owned()
    } else {
        chip::render_or_landing(None, chip::VERIFY_THING, chip::VERIFY_UNTIL)
    };
    format!(
        "<div class=\"due-claims\" hidden><details class=\"fold\"><summary><b>Claims due for a check</b> <span class=\"due-count mono\"></span></summary>{how}<ul>{rows}</ul></details></div>"
    )
}

/// Collects distinct conflict IDs on a page from front matter and citations.
pub(crate) fn collect_distinct_conflicts(page: &PageEntry, view: &LabelledView) -> Vec<ConflictId> {
    let mut seen = BTreeSet::new();
    let mut ordered = Vec::new();
    for cid in &page.meta.conflicts {
        if seen.insert(cid.clone()) {
            ordered.push(cid.clone());
        }
    }
    for c in view.citations(&page.id) {
        if c.key_kind == KeyKind::Conflict
            && let Ok(cid) = ConflictId::parse(&c.key)
            && seen.insert(cid.clone())
        {
            ordered.push(cid);
        }
    }
    ordered
}

/// Builds conflict box views for the given conflict IDs.
pub(crate) fn build_conflict_boxes(
    conflict_ids: &[ConflictId],
    view: &LabelledView,
) -> Vec<ConflictBoxView> {
    let mut out = Vec::new();
    for cid in conflict_ids {
        let Some(row) = find_conflict(view, cid) else {
            continue;
        };
        let is_resolved = row.status == ConflictStatus::Resolved;
        let status_chip_html = if is_resolved {
            format!("<span class=\"chip ok\">{ICON_CHECK}<span>Resolved</span></span>")
        } else {
            format!("<span class=\"chip warn\">{ICON_ALERT}<span>Unresolved</span></span>")
        };
        out.push(ConflictBoxView {
            conflict_id: cid.to_string(),
            is_resolved,
            status_chip_html,
            topic: row.topic.clone(),
            positions: row.positions.clone(),
            resolution: row.resolution.clone(),
            rationale: row.rationale.clone(),
            resolved_on: row.resolved_on.map(|d| d.to_string()),
        });
    }
    out
}

/// Builds the [`MetaRowView`] for `page` from its cited claims and overdue banner settings.
#[must_use]
pub(crate) fn build_meta_row(
    page: &PageEntry,
    view: &LabelledView,
    distinct_claims: &[ClaimId],
    due_claims_html: String,
    overdue_banner: bool,
) -> MetaRowView {
    let cited_claim_rows: Vec<&ClaimRow> = distinct_claims
        .iter()
        .filter_map(|cid| find_claim(view, cid))
        .collect();
    let review_by_date = page_review_by(
        &page.meta,
        newest_change_note_date(&page.body),
        cited_claim_rows.iter().copied(),
    );

    let mut supported_claims = 0usize;
    let mut latest_verified: Option<CivilDate> = None;
    for crow in &cited_claim_rows {
        if crow.verification == Verification::PrimarySourceSupported {
            supported_claims += 1;
        }
        if let Some(vdate) = crow.verified_on {
            latest_verified = Some(match latest_verified {
                Some(prev) if prev >= vdate => prev,
                _ => vdate,
            });
        }
    }

    MetaRowView {
        page_id: page.id.to_string(),
        as_of: page.meta.as_of.to_string(),
        review_by: review_by_date.to_string(),
        supported_claims,
        total_claims: distinct_claims.len(),
        last_verified: latest_verified.map(|d| d.to_string()),
        readiness: page.meta.readiness.as_str().to_owned(),
        due_claims_html,
        overdue_banner,
    }
}

/// Renders the comma-separated superseded-by links HTML for `page`.
#[must_use]
pub(crate) fn render_superseded_by(
    from_path: &str,
    page: &PageEntry,
    view: &LabelledView,
    planned: &PlannedPaths,
) -> String {
    page.meta
        .superseded_by
        .iter()
        .map(|pid| {
            let target_page = find_page(view, pid.as_str());
            let pv_title = target_page.map(|p| p.meta.title.as_str());
            let pv_body = target_page.map(first_sentence_of_purpose);
            render_page_link(
                from_path,
                pid.as_str(),
                None,
                &escape_html(pid.as_str()),
                pv_title,
                pv_body.as_deref(),
                planned,
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Template)]
#[template(path = "parts/meta_row.html")]
struct MetaRowTemplate<'a> {
    meta_row: &'a MetaRowView,
}

/// Renders the metadata row HTML from a [`MetaRowView`].
#[must_use]
pub(crate) fn render_meta_row(meta_row: &MetaRowView) -> String {
    MetaRowTemplate { meta_row }
        .render()
        .unwrap_or_else(|e| unreachable!("parts/meta_row.html is infallible: {e}"))
}

#[derive(Template)]
#[template(path = "parts/conflict_box.html")]
struct ConflictBoxTemplate {
    conflict_boxes: Vec<ConflictBoxView>,
}

/// Renders conflict boxes HTML from a list of [`ConflictBoxView`]s.
#[must_use]
pub(crate) fn render_conflict_boxes(conflict_boxes: Vec<ConflictBoxView>) -> String {
    ConflictBoxTemplate { conflict_boxes }
        .render()
        .unwrap_or_else(|e| unreachable!("parts/conflict_box.html is infallible: {e}"))
}

#[derive(Template)]
#[template(path = "parts/change_note.html")]
struct ChangeNoteTemplate<'a> {
    change_entries: &'a [ChangeNoteLine],
    empty_part_text: &'a str,
}

/// Renders change note section HTML for `page`.
#[must_use]
pub(crate) fn render_change_note(body: &str, page: &PageEntry) -> String {
    let change_entries = parse_change_note(body, page);
    ChangeNoteTemplate {
        change_entries: &change_entries,
        empty_part_text: strings::empty_part(),
    }
    .render()
    .unwrap_or_else(|e| unreachable!("parts/change_note.html is infallible: {e}"))
}

/// Default character budget for context packs when unspecified in corpus settings (`HG-02`).
const DEFAULT_PACK_BUDGET_CHARS: usize = 12_000;

/// The plain name the reader shows for a page type (design revision 29, change 5).
///
/// This is the table of HANDOFF section 2; the `wiki-page-type-names` card moves it into the
/// shared `fieldbook-core::strings` group, and this function then reads that group.
#[must_use]
pub(crate) const fn plain_type_name(page_type: PageType) -> &'static str {
    match page_type {
        PageType::Concept => "Overview",
        PageType::ClauseCard => "Rule summary",
        PageType::Calc => "Worked calculation",
        PageType::Procedure => "Procedure",
        PageType::Checklist => "Checklist",
        PageType::Reference => "Reference",
        PageType::Case => "Case study",
        PageType::Brief => "Decision brief",
        PageType::Template => "Template",
    }
}

/// One row of the `At a glance` box.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlanceRow {
    /// Row label (`Area`, `Subarea`, `Type`, `As of`, `Sources`, `Claims`).
    pub label: &'static str,
    /// Row text.
    pub text: String,
    /// Link of the text, when the row names a built page.
    pub href: Option<String>,
}

/// What the article shows around its parts, the same for every page type: the title, the lead,
/// `At a glance`, `On this page`, `References`, the two page lists and `Page history`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArticleView {
    /// Page title (the `h1`).
    pub title: String,
    /// Page identifier, printed only in `Page history`.
    pub page_id: String,
    /// The rows of `At a glance`.
    pub glance: Vec<GlanceRow>,
    /// Links to the pages that replace this one; empty when none does.
    pub superseded_by_html: String,
    /// `true` when the page's figures are synthetic examples to replace with company records.
    pub synthetic_figures: bool,
    /// The Purpose part, rendered with no heading; empty when the part says nothing.
    pub lead_html: String,
    /// Anchor of the Purpose heading, kept on the lead so earlier links still land.
    pub lead_anchor: String,
    /// `true` when some part holds a `Precise` block, so the page offers the wording switch.
    pub has_precise: bool,
    /// `On this page`: the `h2` sections in reading order.
    pub toc_items: Vec<TocItem>,
    /// Anchor of `References`.
    pub sources_anchor: String,
    /// The numbered Reference rows, in order of first citation.
    pub sources_rows: Vec<NumberedSourceRow>,
    /// `ConflictBox`es under `Never confuse`.
    pub conflict_boxes: Vec<ConflictBoxView>,
    /// The page's change note entries, shown under `Page history`.
    pub change_entries: Vec<ChangeNoteLine>,
    /// Anchor of `Page history`.
    pub history_anchor: String,
    /// The `Related pages` section, or an empty string.
    pub related_html: String,
    /// The `What links here` section, or an empty string.
    pub linked_from_html: String,
    /// Serialized context pack plain text for the page.
    pub context_pack: String,
    /// Frozen empty-part text (`strings::empty_part()`).
    pub empty_part_text: &'static str,
}

/// Render the inner `<main>` content (`templates/page.html`) for `page`.
#[must_use]
pub fn render_main(page: &PageEntry, view: &LabelledView, planned: &PlannedPaths) -> String {
    render_main_in(page, view, &StoreContext::Public, planned)
}

/// Render the inner `<main>` content for `page` in the given store context; with no company overlay (`StoreContext::Public`) the Company calibration part is a closed fold, in a company view it is open.
#[must_use]
pub fn render_main_in(
    page: &PageEntry,
    view: &LabelledView,
    store: &StoreContext,
    planned: &PlannedPaths,
) -> String {
    let packs = PackSource::new(view);
    let links = crate::related::LinkIndex::new(view);
    render_main_with_packs(page, view, store, planned, &packs, &links)
}

/// The `Area`, `Subarea`, `Type`, `As of`, `Sources` and `Claims` rows of `At a glance`; a count
/// of zero is not a row.
fn build_glance(
    from_path: &str,
    page: &PageEntry,
    view: &LabelledView,
    planned: &PlannedPaths,
    sources_rows: &[NumberedSourceRow],
    claim_count: usize,
) -> Vec<GlanceRow> {
    let area_name = area_name(view, page.meta.area.as_str());
    let area_page = area_href(from_path, &page.meta.area, planned);
    let source_count = sources_rows
        .iter()
        .filter_map(|row| match &row.kind {
            SourceRowKind::Claim(c) => c.reference.as_ref().map(|r| r.source_id.as_str()),
            SourceRowKind::Version(v) => Some(v.reference.source_id.as_str()),
        })
        .collect::<BTreeSet<_>>()
        .len();
    let mut rows = vec![
        GlanceRow {
            label: "Area",
            text: area_name,
            href: area_page.clone(),
        },
        GlanceRow {
            label: "Subarea",
            text: subarea_label(&page.meta.subarea),
            href: area_page,
        },
        GlanceRow {
            label: "Type",
            text: plain_type_name(page.meta.r#type).to_owned(),
            href: None,
        },
        GlanceRow {
            label: "As of",
            text: page.meta.as_of.to_string(),
            href: None,
        },
    ];
    if source_count > 0 {
        rows.push(GlanceRow {
            label: "Sources",
            text: source_count.to_string(),
            href: None,
        });
    }
    if claim_count > 0 {
        rows.push(GlanceRow {
            label: "Claims",
            text: format!("{claim_count} cited"),
            href: None,
        });
    }
    rows
}

/// The plain name of the area with `code`, or its upper-case code when the Corpus names none.
fn area_name(view: &LabelledView, code: &str) -> String {
    view.corpus()
        .and_then(|ct| ct.area.iter().find(|a| a.code.eq_ignore_ascii_case(code)))
        .map_or_else(|| code.to_ascii_uppercase(), |a| a.name.clone())
}

/// Render the inner `<main>` content (`templates/page.html`) for `page` in the given store context, reusing pre-built context packs.
#[must_use]
pub fn render_main_with_packs(
    page: &PageEntry,
    view: &LabelledView,
    store: &StoreContext,
    planned: &PlannedPaths,
    packs: &PackSource<'_>,
    links: &crate::related::LinkIndex,
) -> String {
    let from_path = format!("p/{}.html", page.id);
    let mut inline = InlineRenderer::new(&from_path, page, view, planned);
    let part_names = strings::parts();
    let is_brief = page.meta.r#type == PageType::Brief;

    let mut brief_parts = Vec::new();
    let mut case_split = crate::types::CaseSplitView::default();
    let absent = |name: &str, slug: &str| RenderedPart {
        heading: name.to_owned(),
        anchor: slug.to_owned(),
        is_empty: true,
        body_html: String::new(),
        fold: None,
    };
    let (
        purpose,
        the_rule,
        how_it_works,
        worked_example,
        never_confuse,
        mut company_calibration,
        sources_part,
        change_note_part,
    ) = if is_brief {
        for &bname in strings::brief_parts() {
            let fallback = bname.to_ascii_lowercase().replace(' ', "-");
            brief_parts.push(build_part_by_name(
                bname,
                &fallback,
                true,
                page,
                &mut inline,
            ));
        }
        (
            absent(part_names[0], "purpose"),
            absent(part_names[1], "the-rule"),
            absent(part_names[2], "how-it-works"),
            absent(part_names[3], "worked-example"),
            absent(part_names[4], "never-confuse"),
            absent(part_names[5], "company-calibration"),
            absent(part_names[6], "sources"),
            absent(part_names[7], "change-note"),
        )
    } else {
        let p0 = build_part_by_name(part_names[0], "purpose", true, page, &mut inline);
        let p1 = if page.meta.r#type == PageType::Reference {
            crate::types::render_reference_the_rule(page, view, &mut inline)
        } else {
            build_part_by_name(part_names[1], "the-rule", true, page, &mut inline)
        };
        let p2 = if page.meta.r#type == PageType::Case {
            case_split = crate::types::build_case_split(page, &mut inline);
            if case_split.has_sections {
                build_part_by_name(part_names[2], "how-it-works", false, page, &mut inline)
            } else {
                build_part_by_name(part_names[2], "how-it-works", true, page, &mut inline)
            }
        } else {
            build_part_by_name(part_names[2], "how-it-works", true, page, &mut inline)
        };
        let p3 = build_part_by_name(part_names[3], "worked-example", true, page, &mut inline);
        let p4 = build_part_by_name(part_names[4], "never-confuse", true, page, &mut inline);
        let p5 = build_part_by_name(
            part_names[5],
            "company-calibration",
            true,
            page,
            &mut inline,
        );
        let p6 = build_part_by_name(part_names[6], "sources", false, page, &mut inline);
        let p7 = build_part_by_name(part_names[7], "change-note", false, page, &mut inline);
        (p0, p1, p2, p3, p4, p5, p6, p7)
    };

    if !is_brief && matches!(store, StoreContext::Public) {
        let mut questions = questions_in_part(page, view);
        if page.meta.r#type == PageType::ClauseCard {
            // A clause card also lists its front-matter questions as chips in this part.
            questions.extend(page.meta.questions.iter().map(|q| q.as_str().to_owned()));
        }
        company_calibration.fold = Some(PartFold {
            question_count: questions.len(),
        });
    }

    let distinct_claims = collect_distinct_cited_claims(page, view, &inline);
    let markers = inline.into_markers();
    let availability = OriginalAvailability::from_view(view);
    let sources_rows = build_sources_rows(&from_path, &markers, view, planned, &availability);
    let conflict_ids = collect_distinct_conflicts(page, view);
    let conflict_boxes = build_conflict_boxes(&conflict_ids, view);
    let change_entries = parse_change_note(&page.body, page);
    let lists = crate::related::render_article_lists(page, view, planned, links);

    let mut toc_items: Vec<TocItem> = Vec::new();
    let mut push_toc = |part: &RenderedPart| {
        toc_items.push(TocItem {
            heading: part.heading.clone(),
            anchor: part.anchor.clone(),
        });
    };
    if is_brief {
        brief_parts.iter().for_each(&mut push_toc);
    } else {
        [&the_rule, &how_it_works, &worked_example, &never_confuse]
            .into_iter()
            .for_each(&mut push_toc);
        if company_calibration.fold.is_none() {
            push_toc(&company_calibration);
        }
    }
    toc_items.push(TocItem {
        heading: REFERENCES_HEADING.to_owned(),
        anchor: sources_part.anchor.clone(),
    });
    if !lists.related_html.is_empty() {
        toc_items.push(TocItem {
            heading: crate::related::RELATED_HEADING.to_owned(),
            anchor: crate::related::RELATED_ANCHOR.to_owned(),
        });
    }
    if !lists.linked_from_html.is_empty() {
        toc_items.push(TocItem {
            heading: crate::related::LINKED_HEADING.to_owned(),
            anchor: crate::related::LINKED_ANCHOR.to_owned(),
        });
    }

    let has_precise = brief_parts
        .iter()
        .chain([&the_rule, &how_it_works, &worked_example, &never_confuse])
        .any(|part| part.body_html.contains("class=\"precise\""));
    let budget = view
        .corpus()
        .and_then(|c| usize::try_from(c.assistant.pack_budget_chars).ok())
        .unwrap_or(DEFAULT_PACK_BUDGET_CHARS);
    let context_pack = packs.page_pack(&Dest::Edition, &page.id, budget).to_text();

    let article = ArticleView {
        title: page.meta.title.clone(),
        page_id: page.id.to_string(),
        glance: build_glance(
            &from_path,
            page,
            view,
            planned,
            &sources_rows,
            distinct_claims.len(),
        ),
        superseded_by_html: render_superseded_by(&from_path, page, view, planned),
        synthetic_figures: page.meta.readiness == Readiness::SyntheticNow,
        lead_html: if purpose.is_empty {
            String::new()
        } else {
            purpose.body_html
        },
        lead_anchor: purpose.anchor,
        has_precise,
        toc_items,
        sources_anchor: sources_part.anchor,
        sources_rows,
        conflict_boxes,
        change_entries,
        history_anchor: change_note_part.anchor,
        related_html: lists.related_html,
        linked_from_html: lists.linked_from_html,
        context_pack,
        empty_part_text: strings::empty_part(),
    };
    let common = crate::types::TypedPageCommon {
        article,
        the_rule,
        how_it_works,
        worked_example,
        never_confuse,
        company_calibration,
    };

    if is_brief {
        return crate::types::render_brief(common, brief_parts);
    }
    match crate::types::render_typed_eight_part(page, view, planned, Box::new(common), case_split) {
        Ok(typed_html) => typed_html,
        Err(common) => crate::types::render_standard(*common),
    }
}

/// Render a complete `p/<page-id>.html` document wrapped in the global site frame.
#[must_use]
pub fn render_page(
    page: &PageEntry,
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let packs = PackSource::new(view);
    let links = crate::related::LinkIndex::new(view);
    render_page_with_packs(page, view, ctx, nav, planned, &packs, &links)
}

/// Render a complete `p/<page-id>.html` document wrapped in the global site frame, reusing pre-built context packs.
#[must_use]
pub fn render_page_with_packs(
    page: &PageEntry,
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
    packs: &PackSource<'_>,
    links: &crate::related::LinkIndex,
) -> String {
    let page_path = format!("p/{}.html", page.id);
    let store = match ctx {
        RenderContext::Public(_) => StoreContext::Public,
    };
    let edition = ctx.edition_info();
    let main_html = render_main_with_packs(page, view, &store, planned, packs, links);
    let area_code = page.meta.area.as_str();
    let area_page = format!("a/{}.html", area_code.to_ascii_lowercase());
    let crumbs = [
        Crumb::linked("Home", "index.html", planned),
        Crumb::linked(area_name(view, area_code), area_page.clone(), planned),
        Crumb::linked(subarea_label(&page.meta.subarea), area_page, planned),
        Crumb::current(page.meta.title.clone()),
    ];
    render_frame_page(&FrameInput {
        output_path: &page_path,
        title: &page.meta.title,
        page_area: Some(area_code),
        edition,
        store: &store,
        crumbs: &crumbs,
        main_html: &main_html,
        nav,
    })
}

/// The heading of the Sources part as the reader shows it (design revision 29, change 4).
pub(crate) const REFERENCES_HEADING: &str = "References";
/// The heading of the Change note part as the reader shows it.
pub(crate) const HISTORY_HEADING: &str = "Page history";
