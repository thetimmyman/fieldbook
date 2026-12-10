//! The home page `index.html` (`build-home-and-areas`).
//!
//! **Responsibility.** The wiki home: executive hero with search and Ask box (`id="ask"`),
//! real-data KPI strip, inline-SVG library analytics (area distribution bars, page-type donut,
//! claim coverage bar), color-coded subject area cards with domain icons, "Start here" briefs,
//! and on an unreleased build only, the colophon line. Every count, link and line comes from
//! the permitted [`LabelledView`].

use askama::Template;
use fieldbook_core::egress::LabelledView;
use fieldbook_core::schema::Register;
use fieldbook_core::schema::vocab::PageType;
use fieldbook_core::strings;

use crate::frame::{FrameInput, PRODUCT_TITLE, StoreContext, render_page as render_frame_page};
use crate::inline::first_sentence_of_purpose;
use crate::links::{escape_html, href_if_planned, render_page_link};
use crate::meta::{RenderContext, format_comma_separated};
use crate::nav::Navigation;
use crate::register;
use crate::site::PlannedPaths;
use crate::svg::{
    CoverageCounts, area_icon_paths, area_tone, coverage_bar, coverage_legend, donut_svg,
    horizontal_bar_svg,
};

/// Site-relative output path of the home page.
pub const OUTPUT_PATH: &str = "index.html";

struct Starter {
    question: String,
    href: String,
}

struct KpiCard {
    label: &'static str,
    value: String,
    sub: String,
    tone: &'static str,
    icon_svg: &'static str,
    href: Option<String>,
}

struct AreaBar {
    name: String,
    href: Option<String>,
    icon_svg: &'static str,
    bar_svg: String,
    count_text: String,
}

struct DonutLegendItem {
    label: &'static str,
    count_text: String,
    pct_text: String,
    swatch_class: &'static str,
}

struct BriefRow {
    area_code: String,
    tone: &'static str,
    icon_svg: &'static str,
    link_html: String,
    why: String,
}

struct AreaTile {
    code: String,
    name: String,
    summary: String,
    href: Option<String>,
    pages_text: String,
    icon_svg: &'static str,
    tone: &'static str,
    bar_svg: String,
}

#[derive(Template)]
#[template(path = "index.html")]
struct HomeTemplate {
    title: String,
    description: &'static str,
    search_placeholder: String,
    ask_action: &'static str,
    starters: Vec<Starter>,
    /// What the Ask box does on a build with no Assistant page; empty when it asks the assistant.
    ask_note: Option<&'static str>,
    ask_button: &'static str,
    kpis: Vec<KpiCard>,
    area_bars: Vec<AreaBar>,
    donut_svg: String,
    donut_total: String,
    donut_legend: Vec<DonutLegendItem>,
    coverage_bar_html: String,
    coverage_summary: String,
    coverage_legend_html: String,
    has_claims: bool,
    briefs: Vec<BriefRow>,
    tiles: Vec<AreaTile>,
    colophon: Option<&'static str>,
}

/// The one-line description under the title.
const DESCRIPTION: &str = "A reference library for government-contract finance, written from public sources and cited line by line.";

/// The search page, where the Ask box and its starters go while no Assistant page is built.
const SEARCH_PATH: &str = "search.html";

/// The Ask box on a build with no Assistant page (`AdapterStatus`, No model here): it says so and
/// searches, rather than promise an answer.
const NO_MODEL_NOTE: &str =
    "No model is connected here, so a question searches the library's pages.";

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

/// Starter questions: ordinary finance questions a reader of the library would ask, each a link
/// that asks it (a search while no Assistant page is built). They are the design's examples of
/// the Ask box, not onboarding questions: the question register is for the company's own setup.
const STARTER_QUESTIONS: [&str; 3] = [
    "When is certified cost or pricing data required, and what are the exceptions?",
    "What do the Cost Accounting Standards govern, and when do they apply?",
    "How does a provisional billing rate get set?",
];

fn starter_rows(action: &str) -> Vec<Starter> {
    STARTER_QUESTIONS
        .iter()
        .take(STARTERS_SHOWN)
        .map(|question| Starter {
            href: if action == SEARCH_PATH {
                format!("{SEARCH_PATH}#q={}", query_escape(question))
            } else {
                action.to_owned()
            },
            question: (*question).to_owned(),
        })
        .collect()
}

fn kpi_cards(
    view: &LabelledView,
    planned: &PlannedPaths,
    coverage: &CoverageCounts,
) -> Vec<KpiCard> {
    let page_count = view.pages().len();
    let area_count = view.corpus().map_or(0, |c| c.area.len());
    let claim_count = coverage.total();
    let source_count = view.sources().len();
    let question_count = view.questions().len();

    let mut cards = Vec::with_capacity(4);
    cards.push(KpiCard {
        label: "Library pages",
        value: format_comma_separated(page_count),
        sub: format!(
            "Across {} subject areas",
            format_comma_separated(area_count)
        ),
        tone: "tone-blue",
        icon_svg: "<path d=\"M3 3h10v10H3z\"/><path d=\"M5.5 6h5M5.5 8.5h5M5.5 11h3\"/>",
        href: href_if_planned(OUTPUT_PATH, crate::ids::OUTPUT_PATH, planned),
    });
    cards.push(KpiCard {
        label: "Cited claims",
        value: format_comma_separated(claim_count),
        sub: if coverage.supported > 0 {
            format!("{} supported", format_comma_separated(coverage.supported))
        } else {
            "Linked to primary locators".to_owned()
        },
        tone: "tone-emerald",
        icon_svg: "<path d=\"M3 8.5 6.2 11.5 13 4.5\"/>",
        href: href_if_planned(
            OUTPUT_PATH,
            register::output_path(Register::Claims),
            planned,
        ),
    });
    cards.push(KpiCard {
        label: "Primary sources",
        value: format_comma_separated(source_count),
        sub: "Public regulations & guidance".to_owned(),
        tone: "tone-teal",
        icon_svg: "<path d=\"M8 2.5 13.5 5.5 8 8.5 2.5 5.5z\"/><path d=\"M2.5 8.5 8 11.5l5.5-3M2.5 11.2 8 14.2l5.5-3\"/>",
        href: href_if_planned(OUTPUT_PATH, register::output_path(Register::Sources), planned),
    });
    cards.push(KpiCard {
        label: "Discovery questions",
        value: format_comma_separated(question_count),
        sub: "Open items for Day 1+".to_owned(),
        tone: "tone-amber",
        icon_svg: "<circle cx=\"8\" cy=\"8\" r=\"5.5\"/><path d=\"M6.4 6.4a1.7 1.7 0 1 1 2.2 1.6c-.4.2-.6.5-.6 1M8 11.3h.01\"/>",
        href: href_if_planned(OUTPUT_PATH, register::output_path(Register::Questions), planned),
    });
    cards
}

fn page_type_donut(view: &LabelledView) -> (String, String, Vec<DonutLegendItem>) {
    let types: [(PageType, &str); 6] = [
        (PageType::Concept, "c1"),
        (PageType::ClauseCard, "c2"),
        (PageType::Reference, "c3"),
        (PageType::Brief, "c4"),
        (PageType::Checklist, "c5"),
        (PageType::Case, "c6"),
    ];
    let total = view.pages().len();
    let mut raw: Vec<(&'static str, usize, &'static str)> = types
        .iter()
        .map(|&(pt, cls)| {
            let count = view.pages().iter().filter(|p| p.meta.r#type == pt).count();
            (strings::page_type_name(pt), count, cls)
        })
        .filter(|(_, count, _)| *count > 0)
        .collect();
    raw.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));

    let aria = format!(
        "Library composition across {} pages: {}",
        format_comma_separated(total),
        raw.iter()
            .map(|(lbl, n, _)| format!("{n} {lbl}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let svg = donut_svg(&raw, &aria);
    let legend = raw
        .iter()
        .map(|&(label, count, swatch_class)| {
            let pct = (count.saturating_mul(100) + total / 2)
                .checked_div(total)
                .unwrap_or(0);
            DonutLegendItem {
                label,
                count_text: format_comma_separated(count),
                pct_text: format!("{pct}%"),
                swatch_class,
            }
        })
        .collect();
    (svg, format_comma_separated(total), legend)
}

fn brief_rows(view: &LabelledView, planned: &PlannedPaths) -> Vec<BriefRow> {
    view.pages()
        .iter()
        .filter(|p| p.meta.r#type == PageType::Brief)
        .map(|page| {
            let why = first_sentence_of_purpose(page);
            let code = page.meta.area.as_str().to_ascii_uppercase();
            BriefRow {
                tone: area_tone(&code),
                icon_svg: area_icon_paths(&code),
                area_code: code,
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

fn area_tiles_and_bars(
    view: &LabelledView,
    planned: &PlannedPaths,
) -> (Vec<AreaTile>, Vec<AreaBar>) {
    let Some(corpus) = view.corpus() else {
        return (Vec::new(), Vec::new());
    };
    let counts: Vec<(&fieldbook_core::schema::corpus_toml::AreaDef, usize)> = corpus
        .area
        .iter()
        .map(|area| {
            let pages = view
                .pages()
                .iter()
                .filter(|p| p.meta.area.as_str().eq_ignore_ascii_case(&area.code))
                .count();
            (area, pages)
        })
        .collect();
    let max_pages = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);

    let tiles = counts
        .iter()
        .map(|&(area, pages)| {
            let code = area.code.to_ascii_lowercase();
            let tone = area_tone(&code);
            AreaTile {
                code: area.code.to_ascii_uppercase(),
                name: area.name.clone(),
                summary: area.summary.clone(),
                href: href_if_planned(OUTPUT_PATH, &format!("a/{code}.html"), planned),
                pages_text: match pages {
                    0 => "No pages yet".to_owned(),
                    1 => "1 page".to_owned(),
                    n => format!("{} pages", format_comma_separated(n)),
                },
                icon_svg: area_icon_paths(&code),
                tone,
                bar_svg: horizontal_bar_svg(pages, max_pages, tone),
            }
        })
        .collect();

    let mut ranked: Vec<(&fieldbook_core::schema::corpus_toml::AreaDef, usize)> =
        counts.into_iter().filter(|(_, n)| *n > 0).collect();
    ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.name.cmp(&b.0.name)));

    let bars = ranked
        .into_iter()
        .take(8)
        .map(|(area, pages)| {
            let code = area.code.to_ascii_lowercase();
            let tone = area_tone(&code);
            AreaBar {
                name: area.name.clone(),
                href: href_if_planned(OUTPUT_PATH, &format!("a/{code}.html"), planned),
                icon_svg: area_icon_paths(&code),
                bar_svg: horizontal_bar_svg(pages, max_pages, tone),
                count_text: format_comma_separated(pages),
            }
        })
        .collect();

    (tiles, bars)
}

/// Renders the inner `<main>` content of `index.html`; `unreleased` adds the colophon line.
#[must_use]
pub fn render_main(view: &LabelledView, planned: &PlannedPaths, unreleased: bool) -> String {
    render_main_with_title(view, planned, unreleased, PRODUCT_TITLE)
}

/// Renders the inner `<main>` content of `index.html` with a custom brand title.
#[must_use]
pub fn render_main_with_title(
    view: &LabelledView,
    planned: &PlannedPaths,
    unreleased: bool,
    title: &str,
) -> String {
    let action = ask_action(planned);
    let mut coverage = CoverageCounts::default();
    for c in view.claims() {
        coverage.add(c.value.verification);
    }
    let (tiles, area_bars) = area_tiles_and_bars(view, planned);
    let (donut_svg, donut_total, donut_legend) = page_type_donut(view);
    let has_claims = coverage.total() > 0;

    HomeTemplate {
        title: title.to_owned(),
        description: DESCRIPTION,
        search_placeholder: format!(
            "Search {} pages and terms",
            format_comma_separated(view.pages().len())
        ),
        ask_action: action,
        starters: starter_rows(action),
        ask_note: (action == SEARCH_PATH).then_some(NO_MODEL_NOTE),
        ask_button: if action == SEARCH_PATH {
            "Search"
        } else {
            "Ask"
        },
        kpis: kpi_cards(view, planned, &coverage),
        area_bars,
        donut_svg,
        donut_total,
        donut_legend,
        coverage_bar_html: coverage_bar(&coverage),
        coverage_summary: coverage.summary(),
        coverage_legend_html: coverage_legend(Some(&coverage)),
        has_claims,
        briefs: brief_rows(view, planned),
        tiles,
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
    let title = &nav.wiki.brand.name;
    let main_html = render_main_with_title(
        view,
        planned,
        crate::edition::built_date(edition).is_none(),
        title,
    );
    let store = match ctx {
        RenderContext::Public(_) => StoreContext::Public,
    };
    render_frame_page(&FrameInput {
        output_path: OUTPUT_PATH,
        title,
        page_area: None,
        edition,
        store: &store,
        crumbs: &[],
        main_html: &main_html,
        nav,
    })
}
