//! The home page `index.html` (`build-home-and-areas`).
//!
//! **Responsibility.** The wiki home: title, one-line description, the search form, the Ask box
//! (`id="ask"`) with up to three starter questions, one card per area with its page count, "Start
//! here" (the briefs) and, on an unreleased build only, the colophon line. A part with nothing to
//! show is not drawn. Every count, link and line comes from the permitted [`LabelledView`].

use askama::Template;
use fieldbook_core::egress::LabelledView;
use fieldbook_core::schema::vocab::PageType;
use fieldbook_core::strings;

use crate::frame::{FrameInput, PRODUCT_TITLE, StoreContext, render_page as render_frame_page};
use crate::inline::first_sentence_of_purpose;
use crate::links::{escape_html, href_if_planned, render_page_link};
use crate::meta::{RenderContext, format_comma_separated};
use crate::nav::Navigation;
use crate::site::PlannedPaths;

/// Site-relative output path of the home page.
pub const OUTPUT_PATH: &str = "index.html";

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
    /// What the Ask box does on a build with no Assistant page; empty when it asks the assistant.
    ask_note: Option<&'static str>,
    ask_button: &'static str,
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
                    n => format!("{} pages", format_comma_separated(n)),
                },
            }
        })
        .collect()
}

/// Renders the inner `<main>` content of `index.html`; `unreleased` adds the colophon line.
#[must_use]
pub fn render_main(view: &LabelledView, planned: &PlannedPaths, unreleased: bool) -> String {
    let action = ask_action(planned);
    HomeTemplate {
        title: PRODUCT_TITLE,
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
