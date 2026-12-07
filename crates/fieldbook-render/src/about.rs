//! About page (`about.html`, `build-about`): what this build is and what it holds.
//!
//! **Rules.** Every value comes from the permitted view, the [`RenderContext`] or the compiled
//! [`BuildProfile`]. The page never probes a setting, an adapter or a connection, and the AI
//! position is text with no button and no link.

use askama::Template;
use fieldbook_core::egress::LabelledView;
use fieldbook_core::schema::{Register, Verification};
use fieldbook_core::strings;

use crate::frame::{Crumb, FrameInput, StoreContext, render_page as render_frame_page};
use crate::links::{escape_html, href_if_planned};
use crate::meta::{BuildProfile, RenderContext, format_comma_separated};
use crate::nav::Navigation;
use crate::register;
use crate::site::PlannedPaths;
use crate::status_chip::verification_chip_spec;

/// Site-relative output path of the About page.
pub const OUTPUT_PATH: &str = "about.html";

/// Page title of `about.html`.
pub const PAGE_TITLE: &str = "About this book";

/// The Short form of the canonical network-posture sentence (`docs/cards/README.md`).
pub const NETWORK_POSTURE_SHORT: &str = "The silent build opens no socket, starts no process, contains no model and makes no outbound connection. The AI build adds an HTTPS client for configured endpoints and, built with `bridge`, one loopback listener while `fieldbook chat` runs (IT-27, IT-32).";

/// What a public edition says about the builds in it.
const ONLY_BUILD: &str = "The silent build is the only build in this edition.";

/// The AI position of a silent build (AD-24): what the AI build would add, as text only.
const AI_POSITION_SILENT: &str = "The AI build is not in this edition. The Later list (AD-24) names what it would add: read-only search, context and citation checks for an approved AI host, decision adapters, a local model reached on loopback, and semantic search through the Model port.";

/// The AI position of an AI build (AD-24): what is still Later, as text only.
const AI_POSITION_AI: &str = "This is the AI build. The Later list (AD-24) names what it does not add yet: read-only search, context and citation checks for an approved AI host, decision adapters, a local model reached on loopback, and semantic search through the Model port.";

/// What the library is, in one plain sentence.
const LEAD: &str = "Fieldbook is a cited finance library. Every consequential statement traces to a passage of a named public source, and each page carries its as-of date.";

/// How the records are kept, and the rule that this page certifies nothing.
const RECORDS_NOTE: &str = "Each cited statement is a record with a status. The registers hold the statuses and this page only counts them. No record is certified by this page, and a page never changes a status.";

struct Fact {
    label: String,
    value: String,
}

/// One status row: the label and its count as HTML, a link to the register when built.
struct StatusRow {
    label: String,
    value_html: String,
}

#[derive(Template)]
#[template(path = "about.html")]
struct AboutTemplate<'a> {
    title: &'a str,
    lead: &'a str,
    records_note: &'a str,
    status: Vec<StatusRow>,
    register_link_html: Option<String>,
    contents: Vec<Fact>,
    edition: Vec<Fact>,
    handling: &'a str,
    profile_name: &'a str,
    posture_html: String,
    only_build: Option<&'a str>,
    ai_position: &'a str,
}

/// The posture sentence as HTML: its Markdown code spans become `<code>`, so the constant can
/// quote the canonical sentence exactly and the reader sees no backticks.
fn posture_html(sentence: &str) -> String {
    sentence
        .split('`')
        .enumerate()
        .map(|(index, part)| {
            let part = escape_html(part);
            if index % 2 == 1 {
                format!("<code>{part}</code>")
            } else {
                part
            }
        })
        .collect()
}

/// Renders the `<main>` content of `about.html`.
#[must_use]
pub fn render_main(
    view: &LabelledView,
    ctx: &RenderContext,
    profile: BuildProfile,
    planned: &PlannedPaths,
) -> String {
    let edition = ctx.edition_info();
    let handling = match ctx {
        RenderContext::Public(_) => "This edition holds public only.",
    };
    let (profile_name, only_build, ai_position) = match profile {
        BuildProfile::Silent => ("silent build", Some(ONLY_BUILD), AI_POSITION_SILENT),
        BuildProfile::Ai => ("AI build", None, AI_POSITION_AI),
    };
    let mut edition_rows = vec![Fact {
        label: "Edition".to_owned(),
        value: if edition.built.is_empty() {
            strings::unreleased_build().to_owned()
        } else {
            edition.edition.clone()
        },
    }];
    for (label, value) in [("Built", &edition.built), ("Commit", &edition.commit)] {
        if !value.is_empty() {
            edition_rows.push(Fact {
                label: label.to_owned(),
                value: value.clone(),
            });
        }
    }
    edition_rows.push(Fact {
        label: "Tool version".to_owned(),
        value: edition.tool_version.clone(),
    });
    let counts = edition.counts;
    let fact = |label: &str, n: usize| Fact {
        label: label.to_owned(),
        value: format_comma_separated(n),
    };
    let contents = vec![
        fact("Pages", counts.pages),
        fact("Source versions", counts.source_versions),
        fact("Originals", counts.originals),
        fact("Claims", counts.claims),
        fact("Questions", counts.questions),
        fact("Conflicts", counts.conflicts),
        fact("Glossary terms", counts.terms),
    ];
    let register_href = href_if_planned(
        OUTPUT_PATH,
        register::output_path(Register::Claims),
        planned,
    );
    let status = [
        Verification::PrimarySourceSupported,
        Verification::Contradicted,
        Verification::Stale,
        Verification::Unresolved,
        Verification::Unchecked,
    ]
    .into_iter()
    .map(|verification| {
        let n = view
            .claims()
            .iter()
            .filter(|claim| claim.value.verification == verification)
            .count();
        let (_, word, _) = verification_chip_spec(verification);
        let value_html = match &register_href {
            Some(href) => format!(
                "<a href=\"{}\">{}</a>",
                escape_html(href),
                format_comma_separated(n)
            ),
            None => format_comma_separated(n),
        };
        StatusRow {
            label: word.to_owned(),
            value_html,
        }
    })
    .collect();
    let register_link_html = register_href.map(|href| {
        format!(
            "<a href=\"{}\">Open the claims register</a>",
            escape_html(&href)
        )
    });
    AboutTemplate {
        title: PAGE_TITLE,
        lead: LEAD,
        records_note: RECORDS_NOTE,
        status,
        register_link_html,
        contents,
        edition: edition_rows,
        handling,
        profile_name,
        posture_html: posture_html(NETWORK_POSTURE_SHORT),
        only_build,
        ai_position,
    }
    .render()
    .unwrap_or_else(|e| unreachable!("about.html is infallible: {e}"))
}

/// Renders the complete `about.html` document inside the global frame.
#[must_use]
pub fn render_page(
    view: &LabelledView,
    ctx: &RenderContext,
    profile: BuildProfile,
    nav: &Navigation,
    planned: &PlannedPaths,
) -> String {
    let main_html = render_main(view, ctx, profile, planned);
    let store = match ctx {
        RenderContext::Public(_) => StoreContext::Public,
    };
    let crumbs = [
        Crumb::linked("Home", "index.html", planned),
        Crumb::current(PAGE_TITLE),
    ];
    render_frame_page(&FrameInput {
        output_path: OUTPUT_PATH,
        title: PAGE_TITLE,
        page_area: None,
        edition: ctx.edition_info(),
        store: &store,
        crumbs: &crumbs,
        main_html: &main_html,
        nav,
    })
}
