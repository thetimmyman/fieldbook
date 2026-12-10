//! Area pages `a/<area>.html`, one per `[[area]]` of `corpus.toml` (`wiki-area`).
//!
//! **Responsibility.** An area page is a wiki category page: a lead that says what the area covers
//! and how many pages it holds, a jump box, the Overview articles (the area's `concept` pages)
//! first, then one group per subarea, largest first. Each group shows its first eight pages with
//! the type, and folds the rest to titles in one native disclosure. A subarea with no page has no
//! group, and the page draws no "not built" section and no placeholder. Every group has the id
//! `wk-<subarea>` so the sidebar's subarea links can carry that fragment. Every count, link and
//! line comes from the permitted [`LabelledView`].
//!
//! A view page `a/<code>.html`, one per `[[view]]` (`views-and-day-n`), is the same page over the
//! one subarea its filter names: the same lead, jump box and groups, with the view's own name.

use askama::Template;

use fieldbook_core::check::PageEntry;
use fieldbook_core::egress::LabelledView;
use fieldbook_core::schema::corpus_toml::{AreaDef, ViewDef};
use fieldbook_core::schema::vocab::PageType;
use fieldbook_core::strings;

use crate::charts;
use crate::frame::{Crumb, FrameInput, StoreContext, render_page as render_frame_page};
use crate::inline::first_sentence_of_purpose;
use crate::links::{escape_html, render_page_link};
use crate::meta::{RenderContext, format_comma_separated};
use crate::nav::{Navigation, subarea_label};
use crate::site::PlannedPaths;
use crate::svg::{
    CoverageCounts, area_icon_paths, area_tone, coverage_bar, coverage_legend, donut_svg,
    horizontal_bar_svg,
};

/// The output path of the area with `code`.
#[must_use]
pub fn page_path(code: &str) -> String {
    format!("a/{}.html", code.to_ascii_lowercase())
}

/// The output paths of every area page, in `corpus.toml` order.
#[must_use]
pub fn page_paths(view: &LabelledView) -> Vec<String> {
    view.corpus().map_or_else(Vec::new, |corpus| {
        corpus.area.iter().map(|a| page_path(&a.code)).collect()
    })
}

/// Whether any page of `view` is in the area and subarea that `def` filters. A view over no page
/// is not built, so no link leads to a page with only a title.
#[must_use]
pub fn view_has_pages(view: &LabelledView, def: &ViewDef) -> bool {
    view.pages().iter().any(|p| {
        p.meta.area.as_str().eq_ignore_ascii_case(&def.filter.area)
            && p.meta.subarea.eq_ignore_ascii_case(&def.filter.subarea)
    })
}

/// The output paths of every view page that has pages, in `corpus.toml` order.
#[must_use]
pub fn view_page_paths(view: &LabelledView) -> Vec<String> {
    view.corpus().map_or_else(Vec::new, |corpus| {
        corpus
            .view
            .iter()
            .filter(|v| view_has_pages(view, v))
            .map(|v| page_path(&v.code))
            .collect()
    })
}

/// Pages a group lists in full before it folds the rest to titles.
const SHOWN: usize = 8;

/// The anchor of the Overview articles group.
const OVERVIEW_ID: &str = "wk-overview";

/// The fragment of the group for a subarea (`wk-pricing`), the one the sidebar links to.
#[must_use]
pub fn subarea_anchor(slug: &str) -> String {
    format!("wk-{}", slug.to_ascii_lowercase())
}

/// One listed page: its link, the kind of page it is and its first sentence.
struct Row {
    link_html: String,
    kind: &'static str,
    why: String,
}

/// One category group: a heading, the first pages with a line each, and the rest as titles.
struct Group {
    id: String,
    label: String,
    count: usize,
    /// "179 pages" or "1 page".
    count_text: String,
    rows: Vec<Row>,
    /// The fold's summary line, empty when nothing folds.
    fold_text: String,
    rest: Vec<String>,
}

/// One entry of the jump box.
struct Jump {
    id: String,
    label: String,
    count: usize,
}

struct AreaKpi {
    label: &'static str,
    value: String,
    sub: String,
    tone: &'static str,
}

struct SubareaBar {
    id: String,
    label: String,
    bar_svg: String,
    count_text: String,
}

struct AreaDonutItem {
    label: &'static str,
    count_text: String,
    pct_text: String,
    swatch_class: &'static str,
}

#[derive(Template)]
#[template(path = "area.html")]
struct AreaTemplate {
    code: String,
    name: String,
    lead: String,
    icon_svg: &'static str,
    tone: &'static str,
    kpis: Vec<AreaKpi>,
    subarea_bars: Vec<SubareaBar>,
    donut_svg: String,
    donut_total: String,
    donut_legend: Vec<AreaDonutItem>,
    coverage_bar_html: String,
    coverage_summary: String,
    coverage_legend_html: String,
    has_claims: bool,
    charts_html: String,
    jumps: Vec<Jump>,
    groups: Vec<Group>,
}

fn row(page: &PageEntry, from_path: &str, planned: &PlannedPaths) -> Row {
    let why = first_sentence_of_purpose(page);
    Row {
        link_html: render_page_link(
            from_path,
            page.id.as_str(),
            None,
            &escape_html(&page.meta.title),
            Some(&page.meta.title),
            Some(&why),
            planned,
        ),
        kind: strings::page_type_name(page.meta.r#type),
        why,
    }
}

fn title_link(page: &PageEntry, from_path: &str, planned: &PlannedPaths) -> String {
    render_page_link(
        from_path,
        page.id.as_str(),
        None,
        &escape_html(&page.meta.title),
        Some(&page.meta.title),
        None,
        planned,
    )
}

/// A group over `pages`, already in reading order: eight rows, then the rest folded.
fn group(
    id: String,
    label: String,
    pages: &[&PageEntry],
    from_path: &str,
    planned: &PlannedPaths,
) -> Group {
    let folded = pages.len().saturating_sub(SHOWN);
    Group {
        id,
        label,
        count: pages.len(),
        count_text: plural(pages.len(), "page", "pages"),
        fold_text: if folded == 0 {
            String::new()
        } else {
            format!("Show the other {}", plural(folded, "page", "pages"))
        },
        rows: pages
            .iter()
            .take(SHOWN)
            .map(|p| row(p, from_path, planned))
            .collect(),
        rest: pages
            .iter()
            .skip(SHOWN)
            .map(|p| title_link(p, from_path, planned))
            .collect(),
    }
}

/// Splits `pages` into the Overview articles and one group per subarea, largest first.
///
/// `label_of` names a subarea from its slug. A page with no subarea goes to a group named
/// "Other pages". Overview articles are also listed in their subarea, so a group's count is the
/// subarea's count in the sidebar.
fn groups_of(
    pages: &[&PageEntry],
    from_path: &str,
    planned: &PlannedPaths,
    label_of: &dyn Fn(&str) -> String,
) -> Vec<Group> {
    let mut sorted: Vec<&PageEntry> = pages.to_vec();
    sorted.sort_by_key(|p| (p.meta.stage, p.id.clone()));

    let mut out = Vec::new();
    let overview: Vec<&PageEntry> = sorted
        .iter()
        .copied()
        .filter(|p| p.meta.r#type == PageType::Concept)
        .collect();
    if !overview.is_empty() {
        out.push(group(
            OVERVIEW_ID.to_owned(),
            "Overview articles".to_owned(),
            &overview,
            from_path,
            planned,
        ));
    }

    let mut subareas: Vec<(String, Vec<&PageEntry>)> = Vec::new();
    for page in sorted {
        let slug = page.meta.subarea.to_ascii_lowercase();
        match subareas.iter_mut().find(|(s, _)| *s == slug) {
            Some((_, list)) => list.push(page),
            None => subareas.push((slug, vec![page])),
        }
    }
    subareas.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    for (slug, list) in subareas {
        let (id, label) = if slug.is_empty() {
            (subarea_anchor("other"), "Other pages".to_owned())
        } else {
            (subarea_anchor(&slug), label_of(&slug))
        };
        out.push(group(id, label, &list, from_path, planned));
    }
    out
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!(
        "{} {}",
        format_comma_separated(n),
        if n == 1 { one } else { many }
    )
}

/// The lead: what the scope covers, then how many pages it holds and where to start. A scope with
/// no page says only what it covers.
fn lead_of(summary: Option<&str>, pages: usize, subareas: usize, has_overview: bool) -> String {
    let mut lead = String::new();
    if let Some(text) = summary.map(str::trim).filter(|t| !t.is_empty()) {
        lead.push_str(text);
        if !text.ends_with(['.', '!', '?']) {
            lead.push('.');
        }
        lead.push(' ');
    }
    if pages == 0 {
        return lead.trim_end().to_owned();
    }
    lead.push_str(&format!(
        "{} in {}.",
        plural(pages, "page", "pages"),
        plural(subareas, "subarea", "subareas")
    ));
    if has_overview {
        lead.push_str(" Start with the overview articles, then open the detailed pages.");
    }
    lead
}

/// Builds the template over `pages`, the pages of one area or one view.
#[expect(
    clippy::too_many_arguments,
    reason = "renders the complete area template from the permitted view and filtered pages"
)]
fn category(
    code: &str,
    name: &str,
    summary: Option<&str>,
    pages: &[&PageEntry],
    view: &LabelledView,
    from_path: &str,
    planned: &PlannedPaths,
    label_of: &dyn Fn(&str) -> String,
) -> AreaTemplate {
    let groups = groups_of(pages, from_path, planned, label_of);
    let has_overview = groups.iter().any(|g| g.id == OVERVIEW_ID);
    let overview_count = groups
        .iter()
        .find(|g| g.id == OVERVIEW_ID)
        .map_or(0, |g| g.count);
    let subareas = groups.len() - usize::from(has_overview);
    let jumps = if groups.len() >= 2 {
        groups
            .iter()
            .map(|g| Jump {
                id: g.id.clone(),
                label: g.label.clone(),
                count: g.count,
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut coverage = CoverageCounts::default();
    for c in view.claims() {
        if c.value.area.as_str().eq_ignore_ascii_case(code) {
            coverage.add(c.value.verification);
        }
    }
    let has_claims = coverage.total() > 0;
    let tone = area_tone(code);

    let mut kpis = Vec::new();
    if !pages.is_empty() {
        kpis.push(AreaKpi {
            label: "Pages",
            value: format_comma_separated(pages.len()),
            sub: plural(subareas, "subarea", "subareas"),
            tone,
        });
        kpis.push(AreaKpi {
            label: "Overviews",
            value: format_comma_separated(overview_count),
            sub: "Start-here articles".to_owned(),
            tone: "tone-blue",
        });
        kpis.push(AreaKpi {
            label: "Cited claims",
            value: format_comma_separated(coverage.total()),
            sub: if coverage.supported > 0 {
                format!("{} supported", format_comma_separated(coverage.supported))
            } else {
                "Primary-source backed".to_owned()
            },
            tone: "tone-emerald",
        });
        let question_count = view
            .questions()
            .iter()
            .filter(|q| q.value.area.as_str().eq_ignore_ascii_case(code))
            .count();
        kpis.push(AreaKpi {
            label: "Open questions",
            value: format_comma_separated(question_count),
            sub: "Discovery items".to_owned(),
            tone: "tone-amber",
        });
    }

    let sub_groups: Vec<&Group> = groups.iter().filter(|g| g.id != OVERVIEW_ID).collect();
    let max_sub = sub_groups.iter().map(|g| g.count).max().unwrap_or(0);
    let subarea_bars: Vec<SubareaBar> = if sub_groups.len() >= 2 {
        sub_groups
            .into_iter()
            .take(8)
            .map(|g| SubareaBar {
                id: g.id.clone(),
                label: g.label.clone(),
                bar_svg: horizontal_bar_svg(g.count, max_sub, tone),
                count_text: format_comma_separated(g.count),
            })
            .collect()
    } else {
        Vec::new()
    };

    let types: [(PageType, &str); 6] = [
        (PageType::Concept, "c1"),
        (PageType::ClauseCard, "c2"),
        (PageType::Reference, "c3"),
        (PageType::Brief, "c4"),
        (PageType::Checklist, "c5"),
        (PageType::Case, "c6"),
    ];
    let mut raw_slices: Vec<(&'static str, usize, &'static str)> = types
        .iter()
        .map(|&(pt, cls)| {
            let count = pages.iter().filter(|p| p.meta.r#type == pt).count();
            (strings::page_type_name(pt), count, cls)
        })
        .filter(|(_, count, _)| *count > 0)
        .collect();
    raw_slices.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let donut_aria = format!(
        "Page types in {name}: {}",
        raw_slices
            .iter()
            .map(|(l, n, _)| format!("{n} {l}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let donut_svg_html = if pages.is_empty() {
        String::new()
    } else {
        donut_svg(&raw_slices, &donut_aria)
    };
    let donut_legend: Vec<AreaDonutItem> = raw_slices
        .iter()
        .map(|&(label, count, swatch_class)| {
            let pct = (count.saturating_mul(100) + pages.len() / 2)
                .checked_div(pages.len())
                .unwrap_or(0);
            AreaDonutItem {
                label,
                count_text: format_comma_separated(count),
                pct_text: format!("{pct}%"),
                swatch_class,
            }
        })
        .collect();

    AreaTemplate {
        code: code.to_ascii_uppercase(),
        name: name.to_owned(),
        lead: lead_of(summary, pages.len(), subareas, has_overview),
        icon_svg: area_icon_paths(code),
        tone,
        kpis,
        subarea_bars,
        donut_svg: donut_svg_html,
        donut_total: format_comma_separated(pages.len()),
        donut_legend,
        coverage_bar_html: coverage_bar(&coverage),
        coverage_summary: coverage.summary(),
        coverage_legend_html: coverage_legend(Some(&coverage)),
        has_claims,
        charts_html: charts::area_charts(code),
        jumps,
        groups,
    }
}

fn render_main(area: &AreaDef, view: &LabelledView, planned: &PlannedPaths) -> String {
    let from_path = page_path(&area.code);
    let pages: Vec<&PageEntry> = view
        .pages()
        .iter()
        .filter(|p| p.meta.area.as_str().eq_ignore_ascii_case(&area.code))
        .collect();
    let label_of = |slug: &str| subarea_name(view, planned, &area.code, slug);
    category(
        &area.code,
        &area.name,
        Some(&area.summary),
        &pages,
        view,
        &from_path,
        planned,
        &label_of,
    )
    .render()
    .unwrap_or_else(|e| unreachable!("area.html is infallible: {e}"))
}

/// The label the sidebar gives a subarea: the name of its built view, else the slug made readable.
fn subarea_name(view: &LabelledView, planned: &PlannedPaths, area: &str, slug: &str) -> String {
    view.corpus()
        .and_then(|corpus| {
            corpus.view.iter().find(|v| {
                v.filter.area.eq_ignore_ascii_case(area)
                    && v.filter.subarea.eq_ignore_ascii_case(slug)
                    && planned.contains(&page_path(&v.code))
            })
        })
        .map_or_else(|| subarea_label(slug), |v| v.name.clone())
}

/// The area a view filters, if `corpus.toml` holds it.
fn view_area<'a>(view: &'a LabelledView, def: &ViewDef) -> Option<&'a AreaDef> {
    view.corpus()?
        .area
        .iter()
        .find(|a| a.code.eq_ignore_ascii_case(&def.filter.area))
}

fn render_view_main(def: &ViewDef, view: &LabelledView, planned: &PlannedPaths) -> String {
    let from_path = page_path(&def.code);
    let pages: Vec<&PageEntry> = view
        .pages()
        .iter()
        .filter(|p| {
            p.meta.area.as_str().eq_ignore_ascii_case(&def.filter.area)
                && p.meta.subarea.eq_ignore_ascii_case(&def.filter.subarea)
        })
        .collect();
    let summary = view_area(view, def).map(|a| a.summary.as_str());
    let label_of = |slug: &str| subarea_label(slug);
    category(
        &def.code, &def.name, summary, &pages, view, &from_path, planned, &label_of,
    )
    .render()
    .unwrap_or_else(|e| unreachable!("area.html is infallible: {e}"))
}

/// Who a page is: its title, the area it belongs to and the crumb between Home and itself.
struct Who<'a> {
    name: &'a str,
    area_code: &'a str,
    middle: Option<Crumb>,
}

/// Wraps `main_html` in the global frame at `path`, with the crumbs `Home / <middle> / <name>`.
fn render_in_frame(
    path: &str,
    who: Who<'_>,
    main_html: &str,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let edition = ctx.edition_info();
    let store = match ctx {
        RenderContext::Public(_) => StoreContext::Public,
    };
    let mut crumbs = vec![Crumb::linked("Home", "index.html", planned)];
    crumbs.extend(who.middle);
    crumbs.push(Crumb::current(who.name));
    render_frame_page(&FrameInput {
        output_path: path,
        title: who.name,
        page_area: Some(who.area_code),
        edition,
        store: &store,
        crumbs: &crumbs,
        main_html,
        nav,
    })
}

/// Renders the complete `a/<area>.html` document of `area` in the global frame.
#[must_use]
pub fn render_page(
    area: &AreaDef,
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let main_html = render_main(area, view, planned);
    let path = page_path(&area.code);
    let who = Who {
        name: &area.name,
        area_code: &area.code,
        middle: None,
    };
    render_in_frame(&path, who, &main_html, ctx, nav, planned)
}

/// Renders the complete `a/<code>.html` document of the view `def` in the global frame.
#[must_use]
pub fn render_view_page(
    def: &ViewDef,
    view: &LabelledView,
    ctx: &RenderContext,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let main_html = render_view_main(def, view, planned);
    let path = page_path(&def.code);
    let middle = view_area(view, def).map(|a| Crumb::linked(&a.name, page_path(&a.code), planned));
    let who = Who {
        name: &def.name,
        area_code: &def.filter.area,
        middle,
    };
    render_in_frame(&path, who, &main_html, ctx, nav, planned)
}
