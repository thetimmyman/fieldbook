//! Claim review pages (`review.html` and `r/<page-id>.html`; `HANDOFF.md` revision 28).
//!
//! **Responsibility.** For each page that cites a claim, group its claims by the source place
//! they cite (one source version and one locator is one passage), show the stored text of that
//! place with each claim's quote marked, and print the command that records the review. The
//! Review index lists those pages in review order.
//!
//! **Rules.** Pure: reads no files, environment, or clock. A page writes nothing: recording is
//! the terminal's, through `fieldbook verify`. The quote-found chip is the build's own fact
//! ([`fieldbook_core::quote_found`]) and is counted apart from a person's check. Text from a
//! source is escaped and never becomes markup or part of a command.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;

use fieldbook_core::check::PageEntry;
use fieldbook_core::check::quotes::{read_extraction, read_pages};
use fieldbook_core::cite::KeyKind;
use fieldbook_core::egress::LabelledView;
use fieldbook_core::extraction::ExtractionToml;
use fieldbook_core::ids::{ClaimId, VersionId};
use fieldbook_core::quote;
use fieldbook_core::quote_found::{self, QuoteFound};
use fieldbook_core::schema::{ClaimRow, PageType, Verification};
use fieldbook_core::search::units::natural_id_cmp;

use crate::chip;
use crate::cite::OriginalAvailability;
use crate::frame::{
    Crumb, FrameInput, PRODUCT_TITLE, StoreContext, render_page as render_frame_page,
};
use crate::inline::{find_claim, find_source};
use crate::links::{
    escape_html, href_if_planned, is_version_eligible, render_area_chip, render_citation_chip_with,
};
use crate::meta::RenderContext;
use crate::nav::{Navigation, SectionId};
use crate::site::PlannedPaths;
use crate::status_chip::{ICON_CHECK, render_quote_found_chip, render_verification_chip};

/// Site-relative output path of the Review index.
pub const OUTPUT_PATH: &str = "review.html";

/// Page title of the Review index.
pub const PAGE_TITLE: &str = "Review";

/// The stored text of a place is shown whole up to this many characters; a longer place shows
/// the parts around its claims' quotes.
pub const PASSAGE_WHOLE: usize = 2_400;

/// Characters of context kept on each side of a quote in a long place, and shown from the start
/// of a long place in which no quote was found.
pub const PASSAGE_CONTEXT: usize = 500;

/// Site-relative output path of the review page of `page_id`.
#[must_use]
pub fn page_path(page_id: &str) -> String {
    format!("r/{page_id}.html")
}

/// The distinct claims `page` cites, in the order the page first cites them.
#[must_use]
pub fn cited_claims<'v>(view: &'v LabelledView, page: &PageEntry) -> Vec<&'v ClaimRow> {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    view.citations(&page.id)
        .iter()
        .filter(|c| c.key_kind == KeyKind::Claim && seen.insert(c.key.as_str()))
        .filter_map(|c| ClaimId::parse(&c.key).ok())
        .filter_map(|id| find_claim(view, &id))
        .collect()
}

/// Whether a claim still waits for a person's check.
#[must_use]
pub fn is_open(claim: &ClaimRow) -> bool {
    claim.verification == Verification::Unchecked
}

/// The site paths of every review page: one per page that cites a claim.
#[must_use]
pub fn page_paths(view: &LabelledView) -> Vec<String> {
    view.pages()
        .iter()
        .filter(|p| !cited_claims(view, p).is_empty())
        .map(|p| page_path(p.id.as_str()))
        .collect()
}

/// The number of pages that still hold an unchecked claim (the sidebar count).
#[must_use]
pub fn open_page_count(view: &LabelledView) -> usize {
    view.pages()
        .iter()
        .filter(|p| cited_claims(view, p).iter().any(|c| is_open(c)))
        .count()
}

/// One source place a page cites, with the claims drawn from it.
#[derive(Debug, Clone)]
pub struct Passage<'v> {
    /// The cited source version (`S-nnnn-v<k>`), or `None` for claims with no source.
    pub version: Option<String>,
    /// The locator within that version, when the claims carry one.
    pub locator: Option<&'v str>,
    /// The claims drawn from this place, in the page's citing order.
    pub claims: Vec<&'v ClaimRow>,
}

/// One page of the Review index.
#[derive(Debug, Clone)]
pub struct Entry<'v> {
    /// The reviewed page.
    pub page: &'v PageEntry,
    /// Its passages, in the order the page first cites them.
    pub passages: Vec<Passage<'v>>,
    /// Distinct claims the page cites.
    pub total: usize,
    /// Claims a person has checked (any status but `unchecked`).
    pub checked: usize,
    /// Claims whose quote the build found at the cited place.
    pub found: usize,
}

impl Entry<'_> {
    /// Whether the page still holds an unchecked claim.
    #[must_use]
    pub fn has_open(&self) -> bool {
        self.checked < self.total
    }
}

/// Every review entry of a view, in review order, with the quote-found fact of each claim.
#[derive(Debug, Clone)]
pub struct Review<'v> {
    /// The pages that cite a claim, in review order.
    pub entries: Vec<Entry<'v>>,
    found: BTreeMap<ClaimId, Option<QuoteFound>>,
    extractions: BTreeMap<VersionId, Option<ExtractionToml>>,
    pages: quote::PageCache,
}

fn claim_version(claim: &ClaimRow) -> Option<VersionId> {
    let (sid, ver) = claim.source_id.as_ref().zip(claim.version)?;
    VersionId::parse(&format!("{sid}-v{ver}")).ok()
}

/// Briefs first, then checklists, procedures and concept pages, then the other page types, then
/// clause cards.
const fn type_rank(page_type: PageType) -> u8 {
    match page_type {
        PageType::Brief => 0,
        PageType::Checklist | PageType::Procedure | PageType::Concept => 1,
        PageType::ClauseCard => 3,
        _ => 2,
    }
}

impl<'v> Review<'v> {
    /// Builds the review entries of `view`.
    #[must_use]
    pub fn build(view: &'v LabelledView) -> Self {
        let area_rank: BTreeMap<String, usize> = view
            .corpus()
            .map(|c| {
                c.area
                    .iter()
                    .enumerate()
                    .map(|(i, a)| (a.code.to_ascii_lowercase(), i))
                    .collect()
            })
            .unwrap_or_default();
        let mut found: BTreeMap<ClaimId, Option<QuoteFound>> = BTreeMap::new();
        let mut extractions: BTreeMap<VersionId, Option<ExtractionToml>> = BTreeMap::new();
        let mut pages = quote::PageCache::new();
        let mut entries: Vec<Entry<'v>> = Vec::new();
        for page in view.pages() {
            let claims = cited_claims(view, page);
            if claims.is_empty() {
                continue;
            }
            let mut passages: Vec<Passage<'v>> = Vec::new();
            let mut found_count = 0usize;
            for &claim in &claims {
                let fact = *found.entry(claim.claim_id.clone()).or_insert_with(|| {
                    let record = claim_version(claim).and_then(|vid| {
                        extractions
                            .entry(vid.clone())
                            .or_insert_with(|| read_extraction(view.tree(), &vid))
                            .as_ref()
                    });
                    quote_found::of_with_cache(view.tree(), claim, record, &mut pages)
                });
                if fact == Some(QuoteFound::Found) {
                    found_count += 1;
                }
                let version = claim
                    .source_id
                    .as_ref()
                    .zip(claim.version)
                    .map(|(sid, ver)| format!("{sid}-v{ver}"));
                let locator = claim.locator.as_deref().filter(|l| !l.is_empty());
                match passages
                    .iter_mut()
                    .find(|p| p.version == version && p.locator == locator)
                {
                    Some(passage) => passage.claims.push(claim),
                    None => passages.push(Passage {
                        version,
                        locator,
                        claims: vec![claim],
                    }),
                }
            }
            entries.push(Entry {
                page,
                passages,
                total: claims.len(),
                checked: claims.iter().filter(|c| !is_open(c)).count(),
                found: found_count,
            });
        }
        entries.sort_by(|a, b| {
            let key = |e: &Entry<'_>| {
                (
                    type_rank(e.page.meta.r#type),
                    area_rank
                        .get(e.page.meta.area.as_str())
                        .copied()
                        .unwrap_or(usize::MAX),
                )
            };
            key(a)
                .cmp(&key(b))
                .then_with(|| natural_id_cmp(a.page.id.as_str(), b.page.id.as_str()))
        });
        Self {
            entries,
            found,
            extractions,
            pages,
        }
    }

    /// The quote-found fact of `claim`, or `None` when it has no quote.
    #[must_use]
    pub fn found(&self, claim: &ClaimId) -> Option<QuoteFound> {
        self.found.get(claim).copied().flatten()
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Collapses every run of white space in `text` to one space and escapes it.
fn flat(text: &str) -> String {
    escape_html(&text.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Moves `at` to the nearest character boundary of `text` at or below it.
fn floor_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// Moves `at` to the nearest character boundary of `text` at or above it.
fn ceil_boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// Renders the part `window` of `text` as one paragraph, with each of `marks` inside it as a
/// `<mark>` and an ellipsis where the window does not reach an end of the text.
fn render_window(text: &str, window: &Range<usize>, marks: &[Range<usize>]) -> String {
    let mut out = String::from("<p>");
    if window.start > 0 {
        out.push_str("… ");
    }
    let mut at = window.start;
    for mark in marks {
        let start = mark.start.max(window.start);
        let end = mark.end.min(window.end);
        if start >= end || start < at {
            continue;
        }
        if let (Some(before), Some(marked)) = (text.get(at..start), text.get(start..end)) {
            out.push_str(&flat(before));
            if !before.is_empty() && before.ends_with(char::is_whitespace) {
                out.push(' ');
            }
            out.push_str("<mark>");
            out.push_str(&flat(marked));
            out.push_str("</mark>");
            at = end;
            if text
                .get(at..)
                .is_some_and(|rest| rest.starts_with(char::is_whitespace))
            {
                out.push(' ');
            }
        }
    }
    if let Some(rest) = text.get(at..window.end) {
        out.push_str(&flat(rest));
    }
    if window.end < text.len() {
        out.push_str(" …");
    }
    out.push_str("</p>");
    out
}

/// Merges overlapping or touching ranges; the input need not be sorted.
fn merged(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_by_key(|r| (r.start, r.end));
    let mut out: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        match out.last_mut() {
            Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
            _ => out.push(range),
        }
    }
    out
}

/// The stored text of the place a passage cites as HTML paragraphs with its claims' quotes
/// marked, or `None` when the text of the place is not held.
fn passage_text_html(
    view: &LabelledView,
    passage: &Passage<'_>,
    extractions: &BTreeMap<VersionId, Option<ExtractionToml>>,
    page_cache: &quote::PageCache,
) -> Option<String> {
    let vid = VersionId::parse(passage.version.as_deref()?).ok()?;
    let locator = passage.locator?;
    // The text of a held (quarantined) version is never shown, as on its source page.
    if !is_version_eligible(find_source(view, &vid.source(), vid.version())) {
        return None;
    }
    let extraction = extractions.get(&vid)?.as_ref()?;
    let range = quote::locator_resolves(extraction, locator).ok()??;
    if range.clone().all(|p| extraction.thin_pages.contains(&p)) {
        return None;
    }
    let pages = read_pages(view.tree(), &vid, range.clone())?;
    let mut marks: BTreeMap<u32, Vec<Range<usize>>> = BTreeMap::new();
    for claim in &passage.claims {
        if let Some(quote_str) = claim.quote.as_deref().filter(|q| !q.is_empty())
            && let Some(span) = page_cache.find_prepared(&vid, quote_str, &pages, range.clone())
        {
            marks
                .entry(span.page)
                .or_default()
                .push(span.start..span.end);
        }
    }
    let total: usize = range
        .clone()
        .filter_map(|p| pages.get(usize::try_from(p).ok()?.checked_sub(1)?))
        .map(|t| t.chars().count())
        .sum();
    let mut out = String::new();
    for page_no in range {
        let Some(text) = usize::try_from(page_no)
            .ok()
            .and_then(|p| p.checked_sub(1))
            .and_then(|i| pages.get(i))
            .copied()
        else {
            continue;
        };
        let page_marks = merged(marks.remove(&page_no).unwrap_or_default());
        if total <= PASSAGE_WHOLE {
            if !text.trim().is_empty() {
                out.push_str(&render_window(text, &(0..text.len()), &page_marks));
            }
            continue;
        }
        let windows = merged(
            page_marks
                .iter()
                .map(|m| {
                    floor_boundary(text, m.start.saturating_sub(PASSAGE_CONTEXT))
                        ..ceil_boundary(text, m.end.saturating_add(PASSAGE_CONTEXT))
                })
                .collect(),
        );
        for window in &windows {
            out.push_str(&render_window(text, window, &page_marks));
        }
    }
    if out.is_empty() {
        // A long place in which no quote was found: its opening, so the reader sees where it starts.
        let first = pages
            .iter()
            .copied()
            .find(|t| !t.trim().is_empty())
            .unwrap_or("");
        let end = ceil_boundary(first, PASSAGE_CONTEXT.saturating_mul(2));
        out.push_str(&render_window(first, &(0..end), &[]));
    }
    Some(out)
}

fn render_claim(claim: &ClaimRow, fact: Option<QuoteFound>) -> String {
    let mut out = String::from("<div class=\"rv-claim\"><div class=\"chips\">");
    out.push_str(&format!(
        "<span class=\"mono rv-id\">{}</span>",
        escape_html(claim.claim_id.as_str())
    ));
    out.push_str(&render_verification_chip(claim.verification));
    if let Some(fact) = fact {
        out.push_str(&render_quote_found_chip(fact));
    }
    if let Some(on) = claim.verified_on {
        let role = claim
            .verified_by_role
            .map(|r| format!(" · {}", escape_html(r.as_str())))
            .unwrap_or_default();
        out.push_str(&format!(
            "<span class=\"muted rv-id\">Verified <time datetime=\"{on}\">{on}</time>{role}</span>"
        ));
    }
    out.push_str("</div>");
    out.push_str(&format!("<p>{}</p>", escape_html(&claim.statement)));
    if let Some(quote_str) = claim.quote.as_deref().filter(|q| !q.trim().is_empty()) {
        out.push_str(&format!(
            "<blockquote class=\"excerpt\">{}</blockquote>",
            escape_html(quote_str)
        ));
    }
    if is_open(claim) {
        let id = escape_html(claim.claim_id.as_str());
        let default_supported = fact == Some(QuoteFound::Found);
        let default_choice = if default_supported {
            "supported"
        } else {
            "leave"
        };
        let sup_pressed = if default_supported { "true" } else { "false" };
        let leave_pressed = if default_supported { "false" } else { "true" };
        out.push_str(&format!(
            "<div class=\"seg rv-call\" role=\"group\" aria-label=\"Your call on {id}\" \
             data-rv-claim=\"{id}\" data-rv-default=\"{default_choice}\" hidden>\
             <button type=\"button\" data-rv-choice=\"supported\" aria-pressed=\"{sup_pressed}\">Supported</button>\
             <button type=\"button\" data-rv-choice=\"leave\" aria-pressed=\"{leave_pressed}\">Leave unchecked</button>\
             <button type=\"button\" data-rv-choice=\"contradicted\" aria-pressed=\"false\">Contradicted</button>\
             </div>"
        ));
    }
    out.push_str("</div>");
    out
}

fn render_bar(entry: &Entry<'_>) -> String {
    if !entry.has_open() {
        return "<div class=\"rv-bar\"><b>Every claim on this page has been checked.</b> \
                <span class=\"muted\">Nothing to record.</span></div>"
            .to_owned();
    }
    let open = entry.total - entry.checked;
    let page_id = escape_html(entry.page.id.as_str());
    let chip_html = chip::quote(
        chip::KEY_VERIFY_PAGE,
        &[("page-id", entry.page.id.as_str())],
    )
    .map(|c| chip::render(&c))
    .unwrap_or_default();
    format!(
        "<div class=\"rv-bar\" data-rv-bar=\"{page_id}\" role=\"region\" aria-label=\"Record this review\">\
         <b>Record this review.</b> <span class=\"muted\" data-rv-status>{open} unchecked. Run this once every \
         one of them is supported by its passage. The terminal lists the claims and asks once; \
         this page writes nothing.</span><div class=\"rv-cmds\" data-rv-cmds>{chip_html}</div></div>"
    )
}

/// Renders the review page of `entry` inside the global frame.
#[must_use]
pub fn render_page(
    review: &Review<'_>,
    index: usize,
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
    availability: &OriginalAvailability,
) -> String {
    let Some(entry) = review.entries.get(index) else {
        return String::new();
    };
    let page = entry.page;
    let from_path = page_path(page.id.as_str());
    let area_title = view.corpus().and_then(|c| {
        c.area
            .iter()
            .find(|a| a.code.eq_ignore_ascii_case(page.meta.area.as_str()))
            .map(|a| a.name.as_str())
    });
    let next = review
        .entries
        .iter()
        .skip(index + 1)
        .find(|e| e.has_open())
        .and_then(|e| href_if_planned(&from_path, &page_path(e.page.id.as_str()), planned));
    let all_pages = href_if_planned(&from_path, OUTPUT_PATH, planned);

    let mut main = String::from("<div class=\"review-view page-w\"><header class=\"page-head\">");
    main.push_str("<div class=\"chips\">");
    main.push_str(&render_area_chip(
        &from_path,
        &page.meta.area,
        area_title,
        planned,
    ));
    main.push_str(&format!(
        "<span class=\"chip\">{}</span></div>",
        escape_html(page.meta.r#type.as_str())
    ));
    main.push_str(&format!(
        "<h1>Review: {}</h1><p class=\"muted\">Read each source passage once, then say whether it \
         supports the claims drawn from it. {} of {} claims checked.</p><p class=\"rv-links\">",
        escape_html(&page.meta.title),
        entry.checked,
        entry.total
    ));
    if let Some(href) = &all_pages {
        main.push_str(&format!(
            "<a class=\"btn\" href=\"{}\">All pages</a> ",
            escape_html(href)
        ));
    }
    if let Some(href) = href_if_planned(&from_path, &format!("p/{}.html", page.id), planned) {
        main.push_str(&format!(
            "<a class=\"btn\" href=\"{}\">Read the page</a> ",
            escape_html(&href)
        ));
    }
    if let Some(href) = &next {
        main.push_str(&format!(
            "<a class=\"btn\" href=\"{}\">Next page</a>",
            escape_html(href)
        ));
    }
    main.push_str("</p></header><section class=\"panel\" aria-label=\"Passages\">");
    let count = entry.passages.len();
    for (n, passage) in entry.passages.iter().enumerate() {
        let citation = match passage.version.as_deref() {
            Some(vid) => {
                let source = passage
                    .claims
                    .first()
                    .and_then(|c| c.source_id.as_ref().zip(c.version))
                    .and_then(|(sid, ver)| find_source(view, sid, ver));
                render_citation_chip_with(
                    &from_path,
                    vid,
                    passage.locator,
                    source,
                    planned,
                    availability,
                )
            }
            None => "<span class=\"muted\">No source cited</span>".to_owned(),
        };
        main.push_str(&format!(
            "<div class=\"rv-passage\"><div class=\"rv-src\"><h2>Passage {} of {count} · \
             {citation}</h2>",
            n + 1
        ));
        match passage_text_html(view, passage, &review.extractions, &review.pages) {
            Some(text_html) => main.push_str(&format!("<blockquote>{text_html}</blockquote>")),
            None => main.push_str(
                "<p class=\"muted\">The text of this place is not held. Open the original and \
                 read it there.</p>",
            ),
        }
        main.push_str(&format!(
            "</div><div class=\"rv-claims\"><h2>{} from this passage</h2>",
            plural(passage.claims.len(), "claim", "claims")
        ));
        for claim in &passage.claims {
            main.push_str(&render_claim(claim, review.found(&claim.claim_id)));
        }
        main.push_str("</div></div>");
    }
    main.push_str("</section>");
    main.push_str(&render_bar(entry));
    main.push_str("</div>");

    let title = format!("Review: {}", page.meta.title);
    let doc_title = format!("{title} · {PRODUCT_TITLE}");
    let crumbs = [
        library_crumb(planned),
        Crumb::linked(PAGE_TITLE, OUTPUT_PATH, planned),
        Crumb::current(page.meta.title.clone()),
    ];
    frame(&from_path, &doc_title, &crumbs, &main, ctx, nav)
}

fn library_crumb(planned: &PlannedPaths) -> Crumb {
    match SectionId::Library.first_path() {
        Some(first) => Crumb::linked("Library", first, planned),
        None => Crumb::current("Library"),
    }
}

fn frame(
    output_path: &str,
    title: &str,
    crumbs: &[Crumb],
    main_html: &str,
    ctx: &RenderContext,
    nav: &Navigation,
) -> String {
    let store = match ctx {
        RenderContext::Public(_) => StoreContext::Public,
    };
    render_frame_page(&FrameInput {
        output_path,
        title,
        page_area: None,
        edition: ctx.edition_info(),
        store: &store,
        crumbs,
        main_html,
        nav,
    })
}

/// Renders the Review index (`review.html`) inside the global frame.
#[must_use]
pub fn render_index(
    review: &Review<'_>,
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let distinct: BTreeSet<&ClaimId> = review
        .entries
        .iter()
        .flat_map(|e| e.passages.iter())
        .flat_map(|p| p.claims.iter())
        .map(|c| &c.claim_id)
        .collect();
    let total = distinct.len();
    let checked = distinct
        .iter()
        .filter(|id| find_claim(view, id).is_some_and(|c| !is_open(c)))
        .count();
    let found = distinct
        .iter()
        .filter(|id| review.found(id) == Some(QuoteFound::Found))
        .count();

    let mut main = format!(
        "<div class=\"review-view page-w\"><header class=\"page-head\"><h1>{PAGE_TITLE}</h1>\
         <p class=\"muted\">Check the library against its sources, a page at a time. {checked} of \
         {total} claims have been checked by a person; the build found the quote of {found} of \
         {total} at its cited place.</p></header>"
    );
    if review.entries.is_empty() {
        main.push_str("<p class=\"muted\">No page cites a claim yet.</p></div>");
    } else {
        main.push_str(
            "<section class=\"panel\" aria-labelledby=\"rv-pages\"><div class=\"panel-head\">\
             <h2 class=\"panel-title\" id=\"rv-pages\">Pages to review</h2></div>\
             <p class=\"muted\">Briefs first, then checklists, procedures and concept pages, then \
             clause cards by area.</p><div class=\"table-wrap\"><table class=\"reg-table\">\
             <caption class=\"sr-only\">Pages to review</caption><thead><tr>\
             <th scope=\"col\" class=\"rv-pick-col\" hidden><span class=\"sr-only\">Select</span></th>\
             <th scope=\"col\">Page</th><th scope=\"col\">Type</th><th scope=\"col\">Area</th>\
             <th scope=\"col\" class=\"num\">Passages</th><th scope=\"col\" class=\"num\">Checked</th>\
             <th scope=\"col\" class=\"num\">Quote found</th></tr></thead><tbody>",
        );
        for entry in &review.entries {
            let page = entry.page;
            let page_id = escape_html(page.id.as_str());
            let title = escape_html(&page.meta.title);
            let link = match href_if_planned(OUTPUT_PATH, &page_path(page.id.as_str()), planned) {
                Some(href) => format!("<a href=\"{}\">{title}</a>", escape_html(&href)),
                None => title.clone(),
            };
            let (pick_cell, done_inline) = if entry.has_open() {
                (
                    format!(
                        "<td class=\"rv-pick-col\" hidden><input type=\"checkbox\" class=\"rv-pick\" \
                         data-rv-pick=\"{page_id}\" aria-label=\"Select {title}\"></td>"
                    ),
                    String::new(),
                )
            } else {
                (
                    format!(
                        "<td class=\"rv-pick-col\" hidden>{ICON_CHECK}<span class=\"sr-only\">All checked</span></td>"
                    ),
                    format!(
                        " <span class=\"rv-done-inline\">{ICON_CHECK}<span class=\"sr-only\">All checked</span></span>"
                    ),
                )
            };
            main.push_str(&format!(
                "<tr>{pick_cell}<td>{link}{done_inline}</td><td>{}</td><td>{}</td><td class=\"num\">{}</td>\
                 <td class=\"num\">{} of {}</td><td class=\"num\">{} of {}</td></tr>",
                escape_html(page.meta.r#type.as_str()),
                escape_html(&page.meta.area.as_str().to_ascii_uppercase()),
                entry.passages.len(),
                entry.checked,
                entry.total,
                entry.found,
                entry.total,
            ));
        }
        main.push_str(&format!(
            "</tbody></table></div>\
             <div class=\"rv-bar\" data-rv-index-bar role=\"region\" aria-label=\"Record the selected pages\" hidden>\
             <b data-rv-head>Record whole pages.</b> \
             <span class=\"muted\">Selecting a page records every unchecked claim on it as supported. \
             The terminal lists them and asks once.</span>\
             <span data-rv-copy-icon hidden>{}</span>\
             <div class=\"rv-cmds\" data-rv-cmds></div></div></section></div>",
            chip::ICON_COPY,
        ));
    }
    let doc_title = format!("{PAGE_TITLE} · {PRODUCT_TITLE}");
    let crumbs = [library_crumb(planned), Crumb::current(PAGE_TITLE)];
    frame(OUTPUT_PATH, &doc_title, &crumbs, &main, ctx, nav)
}
