//! The home page `index.html`, and the `ThreeUp` panels it shares with the area pages
//! (`build-home-and-areas`).
//!
//! **Responsibility.** The wiki home: title, one-line description, the search form, the Ask box
//! (`id="ask"`) with up to three starter questions, one card per area with its page count, "Start
//! here" (the briefs) and, on an unreleased build only, the colophon line. A part with nothing to
//! show is not drawn. Every count, link and line comes from the permitted [`LabelledView`]. The
//! `ThreeUp` panels stay here for the area pages until `wiki-area` removes them.

use std::collections::BTreeSet;

use askama::Template;
use fieldbook_core::egress::LabelledView;
use fieldbook_core::ids::VersionId;
use fieldbook_core::schema::vocab::{PageType, QuestionStatus};
use fieldbook_core::schema::{ConflictStatus, SourceRow, Verification};
use fieldbook_core::strings;

use crate::frame::{FrameInput, PRODUCT_TITLE, StoreContext, render_page as render_frame_page};
use crate::inline::first_sentence_of_purpose;
use crate::links::{claim_href, conflict_href, escape_html, href_if_planned, render_page_link};
use crate::meta::{RenderContext, no_changes_line};
use crate::nav::{Navigation, format_not_available};
use crate::site::PlannedPaths;
use crate::source::{is_held, page_path};
use crate::svg::CoverageCounts;

/// Site-relative output path of the home page.
pub const OUTPUT_PATH: &str = "index.html";

/// Items a `ThreeUp` panel shows before the rest fold under "N more".
const THREE_UP_SHOWN: usize = 3;

/// The release that brings the overlay records of Continue working (section 2, AD-09).
const CONTINUE_UNTIL: &str = "the ORG overlay, Release 2 or later";

/// Counts each permitted claim of `area` once (all areas when `area` is `None`).
pub(crate) fn coverage_of(view: &LabelledView, area: Option<&str>) -> CoverageCounts {
    let mut seen = BTreeSet::new();
    let mut counts = CoverageCounts::default();
    for located in view.claims() {
        let claim = &located.value;
        if in_scope(claim.area.as_str(), area) && seen.insert(claim.claim_id.clone()) {
            counts.add(claim.verification);
        }
    }
    counts
}

fn in_scope(item_area: &str, area: Option<&str>) -> bool {
    area.is_none_or(|code| item_area.eq_ignore_ascii_case(code))
}

fn version_of(row: &SourceRow) -> Option<VersionId> {
    VersionId::parse(&format!("{}-v{}", row.source_id, row.version)).ok()
}

/// One `ReuseItem`: a link, why it can be reused, and its state chip.
fn reuse_items(
    from_path: &str,
    view: &LabelledView,
    planned: &PlannedPaths,
    area: Option<&str>,
) -> Vec<String> {
    view.pages()
        .iter()
        .filter(|p| p.meta.r#type == PageType::Template && in_scope(p.meta.area.as_str(), area))
        .map(|page| {
            let why = first_sentence_of_purpose(page);
            let link = render_page_link(
                from_path,
                page.id.as_str(),
                None,
                &escape_html(&page.meta.title),
                Some(&page.meta.title),
                Some(&why),
                planned,
            );
            format!(
                "<li class=\"tu-item\">{link}<span class=\"meta\">{}</span><span class=\"chips\"><span class=\"chip\">Template</span></span></li>",
                escape_html(&why)
            )
        })
        .collect()
}

/// One `ChangeItem`: the kind as a warn eyebrow, a linked title, and a small action to where it is
/// settled, whose name includes the item.
fn change_item(
    kind: &str,
    title: &str,
    meta: Option<&str>,
    action: &str,
    item: &str,
    href: Option<&str>,
) -> String {
    let title = escape_html(title);
    let title_html = href.map_or_else(
        || format!("<b>{title}</b>"),
        |h| format!("<a href=\"{}\"><b>{title}</b></a>", escape_html(h)),
    );
    let meta_html = meta
        .map(|m| format!("<span class=\"meta\">{}</span>", escape_html(m)))
        .unwrap_or_default();
    let button = href
        .map(|h| {
            format!(
                "<a class=\"btn sm\" href=\"{}\">{action}<span class=\"sr-only\"> {}</span></a>",
                escape_html(h),
                escape_html(item)
            )
        })
        .unwrap_or_default();
    format!(
        "<li class=\"tu-item chg\"><div><span class=\"k\">{kind}</span>{title_html}{meta_html}</div>{button}</li>"
    )
}

/// The source versions `area` depends on through a permitted claim (every version for `None`).
fn cited_in_area(view: &LabelledView, area: Option<&str>) -> Option<BTreeSet<String>> {
    area.map(|code| {
        view.claims()
            .iter()
            .filter(|c| c.value.area.as_str().eq_ignore_ascii_case(code))
            .filter_map(|c| {
                c.value
                    .source_id
                    .as_ref()
                    .zip(c.value.version)
                    .map(|(sid, ver)| format!("{sid}-v{ver}"))
            })
            .collect()
    })
}

/// Changes in review order: contradicted claims, stale claims, open conflicts, superseded source
/// versions; within claims, the consequential ones first.
fn change_items(
    from_path: &str,
    view: &LabelledView,
    planned: &PlannedPaths,
    area: Option<&str>,
) -> Vec<String> {
    let mut items = Vec::new();
    for (state, kind, action) in [
        (Verification::Contradicted, "Contradicted claim", "Review"),
        (Verification::Stale, "Stale claim", "Verify"),
    ] {
        let mut claims: Vec<_> = view
            .claims()
            .iter()
            .map(|c| &c.value)
            .filter(|c| c.verification == state && in_scope(c.area.as_str(), area))
            .collect();
        claims.sort_by_key(|c| !c.consequential);
        for claim in claims {
            let href = claim_href(from_path, &claim.claim_id, planned);
            items.push(change_item(
                kind,
                &claim.statement,
                Some(claim.claim_id.as_str()),
                action,
                claim.claim_id.as_str(),
                href.as_deref(),
            ));
        }
    }
    for located in view.conflicts() {
        let conflict = &located.value;
        if conflict.status == ConflictStatus::Unresolved && in_scope(conflict.area.as_str(), area) {
            let href = conflict_href(from_path, &conflict.conflict_id, planned);
            items.push(change_item(
                "Conflict",
                &conflict.topic,
                Some(conflict.conflict_id.as_str()),
                "Review",
                conflict.conflict_id.as_str(),
                href.as_deref(),
            ));
        }
    }
    let superseded: BTreeSet<&VersionId> = view
        .sources()
        .iter()
        .filter(|s| !is_held(&s.value))
        .flat_map(|s| s.value.supersedes.iter())
        .collect();
    let cited = cited_in_area(view, area);
    for located in view.sources() {
        let row = &located.value;
        let Some(vid) = version_of(row) else {
            continue;
        };
        let belongs = cited.as_ref().is_none_or(|c| c.contains(vid.as_str()));
        if is_held(row) || !belongs || !superseded.contains(&vid) {
            continue;
        }
        let href = href_if_planned(from_path, &page_path(vid.as_str()), planned);
        items.push(change_item(
            "Source update",
            &row.title,
            Some(&format!("{vid} · v{} superseded", row.version)),
            "Re-check",
            vid.as_str(),
            href.as_deref(),
        ));
    }
    items
}

pub(crate) fn panel(
    heading: &str,
    title: &str,
    count: Option<String>,
    items: &[String],
    empty: &str,
) -> String {
    let sub = count
        .map(|c| format!("<span class=\"panel-sub mono\">{c}</span>"))
        .unwrap_or_default();
    let body = if items.is_empty() {
        format!("<p class=\"muted\">{}</p>", escape_html(empty))
    } else {
        let (shown, folded) = items.split_at(items.len().min(THREE_UP_SHOWN));
        let fold = if folded.is_empty() {
            String::new()
        } else {
            format!(
                "<details class=\"fold\"><summary><b>{} more</b></summary><ul class=\"tu-list\">{}</ul></details>",
                folded.len(),
                folded.concat()
            )
        };
        format!("<ul class=\"tu-list\">{}</ul>{fold}", shown.concat())
    };
    let id = format!("tu-{}", title.to_ascii_lowercase().replace(' ', "-"));
    format!(
        "<section class=\"panel\" aria-labelledby=\"{id}\"><div class=\"panel-head\"><{heading} class=\"panel-title\" id=\"{id}\">{title}</{heading}>{sub}</div>{body}</section>"
    )
}

fn count_text(n: usize) -> String {
    if n == 0 {
        "None recorded".to_owned()
    } else {
        n.to_string()
    }
}

/// Renders the `ThreeUp` row: the whole library for `None`, or what belongs to one area. `heading`
/// is the panel heading element, `h2` or `h3`. An empty panel stays and says why in one line.
pub(crate) fn render_three_up(
    from_path: &str,
    view: &LabelledView,
    planned: &PlannedPaths,
    area: Option<&str>,
    heading: &str,
) -> String {
    let reuse = reuse_items(from_path, view, planned, area);
    let changes = change_items(from_path, view, planned, area);
    let claims = coverage_of(view, area);
    let continue_line = format_not_available("Continue working", CONTINUE_UNTIL);
    format!(
        "<div class=\"three-up\">{}{}{}</div>",
        panel(heading, "Continue working", None, &[], &continue_line),
        panel(
            heading,
            "Ready to reuse",
            Some(count_text(reuse.len())),
            &reuse,
            "Nothing approved or proven here yet."
        ),
        panel(
            heading,
            "Changes to review",
            Some(count_text(changes.len())),
            &changes,
            &no_changes_line(claims.total(), claims.unchecked)
        ),
    )
}

struct Starter {
    question: String,
    href: String,
}

struct BriefRow {
    link_html: String,
    why: String,
}

struct AreaTile {
    name: String,
    summary: String,
    href: Option<String>,
    pages_text: String,
}

#[derive(Template)]
#[template(path = "index.html")]
struct HomeTemplate {
    title: &'static str,
    description: &'static str,
    search_placeholder: String,
    ask_action: &'static str,
    starters: Vec<Starter>,
    briefs: Vec<BriefRow>,
    tiles: Vec<AreaTile>,
    colophon: Option<&'static str>,
}

/// The one-line description under the title.
const DESCRIPTION: &str = "A reference library for government-contract finance, written from public sources and cited line by line.";

/// The search page, where the Ask box and its starters go while no Assistant page is built.
const SEARCH_PATH: &str = "search.html";

/// How many starter questions the Ask box offers.
const STARTERS_SHOWN: usize = 3;

/// Percent-escapes `text` for a query value.
fn query_escape(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Where the Ask box goes: the Assistant page when it is built, otherwise the search page.
fn ask_action(planned: &PlannedPaths) -> &'static str {
    let assistant = strings::paths()[4];
    if planned.contains(assistant) {
        assistant
    } else {
        SEARCH_PATH
    }
}

/// Starter questions: the first open day-one questions of the library, each a link that asks it
/// (a search while no Assistant page is built).
fn starter_rows(view: &LabelledView, action: &str) -> Vec<Starter> {
    view.questions()
        .iter()
        .map(|q| &q.value)
        .filter(|q| q.day_one && q.status == QuestionStatus::Open)
        .take(STARTERS_SHOWN)
        .map(|q| Starter {
            href: if action == SEARCH_PATH {
                format!("{SEARCH_PATH}#q={}", query_escape(&q.question))
            } else {
                action.to_owned()
            },
            question: q.question.clone(),
        })
        .collect()
}

fn brief_rows(view: &LabelledView, planned: &PlannedPaths) -> Vec<BriefRow> {
    view.pages()
        .iter()
        .filter(|p| p.meta.r#type == PageType::Brief)
        .map(|page| {
            let why = first_sentence_of_purpose(page);
            BriefRow {
                link_html: render_page_link(
                    OUTPUT_PATH,
                    page.id.as_str(),
                    None,
                    &escape_html(&page.meta.title),
                    Some(&page.meta.title),
                    Some(&why),
                    planned,
                ),
                why,
            }
        })
        .collect()
}

fn area_tiles(view: &LabelledView, planned: &PlannedPaths) -> Vec<AreaTile> {
    let Some(corpus) = view.corpus() else {
        return Vec::new();
    };
    corpus
        .area
        .iter()
        .map(|area| {
            let code = area.code.to_ascii_lowercase();
            let pages = view
                .pages()
                .iter()
                .filter(|p| p.meta.area.as_str().eq_ignore_ascii_case(&area.code))
                .count();
            AreaTile {
                name: area.name.clone(),
                summary: area.summary.clone(),
                href: href_if_planned(OUTPUT_PATH, &format!("a/{code}.html"), planned),
                pages_text: match pages {
                    0 => "No pages yet".to_owned(),
                    1 => "1 page".to_owned(),
                    n => format!("{} pages", grouped(n)),
                },
            }
        })
        .collect()
}

/// `n` with a comma between thousands.
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Renders the inner `<main>` content of `index.html`; `unreleased` adds the colophon line.
#[must_use]
pub fn render_main(view: &LabelledView, planned: &PlannedPaths, unreleased: bool) -> String {
    let action = ask_action(planned);
    HomeTemplate {
        title: PRODUCT_TITLE,
        description: DESCRIPTION,
        search_placeholder: format!(
            "Search {} pages, rules and terms",
            grouped(view.pages().len())
        ),
        ask_action: action,
        starters: starter_rows(view, action),
        briefs: brief_rows(view, planned),
        tiles: area_tiles(view, planned),
        colophon: unreleased.then_some(strings::unreleased_build()),
    }
    .render()
    .unwrap_or_else(|e| unreachable!("index.html is infallible: {e}"))
}

/// Renders the complete `index.html` document in the global frame. Today is its canonical section.
#[must_use]
pub fn render_page(
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let edition = ctx.edition_info();
    let main_html = render_main(view, planned, crate::edition::built_date(edition).is_none());
    let store = match ctx {
        RenderContext::Public(_) => StoreContext::Public,
    };
    render_frame_page(&FrameInput {
        output_path: OUTPUT_PATH,
        title: PRODUCT_TITLE,
        page_area: None,
        edition,
        store: &store,
        crumbs: &[],
        main_html: &main_html,
        nav,
    })
}
