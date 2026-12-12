//! Global page frame (`AppShell`, `TopBar`, `Sidebar`, `CrumbsRow`, `Banner`, `Toast`, `StoreContext`):
//! a sidebar of the areas, a top bar of search, Ask and theme, and the page column.

use askama::Template;
use fieldbook_core::audit::LabelSet;
use fieldbook_core::strings;

use crate::about;
use crate::csp::CSP_STATIC;
use crate::edition::{self, EditionInfo};
use crate::nav::Navigation;
use crate::site::PlannedPaths;

/// Product name rendered in the brand header and default page `<title>`.
pub const PRODUCT_TITLE: &str = "Fieldbook";

/// Explicit store context and effective-label presentation input (`build-frame` step 9).
///
/// Never inferred from an item label; the public edition passes [`Self::Public`], and the
/// later company overlay build passes [`Self::Company`] with its effective label snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreContext {
    /// Public edition (`Public data only. Company data is not connected.`).
    Public,
    /// Company storage view with its effective handling label snapshot.
    Company {
        /// Effective handling labels governing this local view.
        effective_labels: LabelSet,
    },
}

impl StoreContext {
    fn formatted_labels(labels: &LabelSet) -> String {
        labels
            .ids()
            .iter()
            .map(fieldbook_core::audit::LabelId::as_str)
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn presentation(&self) -> StorePresentation {
        match self {
            Self::Public => StorePresentation {
                foot: None,
                banner: None,
            },
            Self::Company { effective_labels } => {
                let joined = Self::formatted_labels(effective_labels);
                StorePresentation {
                    foot: Some(format!("Company storage. Handling: {joined}.")),
                    banner: Some(StoreBannerView {
                        lead: format!("Handling: {joined}."),
                        body: "Company storage. Local view; no outward permission is implied."
                            .to_owned(),
                    }),
                }
            }
        }
    }
}

/// What a store context adds to the frame: nothing on a public edition.
struct StorePresentation {
    foot: Option<String>,
    banner: Option<StoreBannerView>,
}

struct StoreBannerView {
    lead: String,
    body: String,
}

/// One breadcrumb item in `CrumbsRow`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Crumb {
    /// Visible breadcrumb text.
    pub label: String,
    /// Relative destination from the edition root if built, or `None` for the current/unbuilt item.
    pub href: Option<String>,
}

impl Crumb {
    /// Creates a breadcrumb that links to `href` only when `href` is in `planned`.
    #[must_use]
    pub fn linked(
        label: impl Into<String>,
        href: impl Into<String>,
        planned: &PlannedPaths,
    ) -> Self {
        let raw_href = href.into();
        let file_part = raw_href.split('#').next().unwrap_or(&raw_href);
        let resolved = (!file_part.is_empty() && planned.contains(file_part)).then_some(raw_href);
        Self {
            label: label.into(),
            href: resolved,
        }
    }

    /// Creates the terminal (current-page) breadcrumb with no link.
    #[must_use]
    pub fn current(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            href: None,
        }
    }
}

/// Computes the relative prefix (`""`, `"../"`, `"../../"`, ...) from `output_path` back to the edition root.
#[must_use]
pub fn root_prefix_for_path(output_path: &str) -> String {
    let clean = output_path
        .split('#')
        .next()
        .unwrap_or(output_path)
        .trim_matches('/');
    let depth = clean.bytes().filter(|&b| b == b'/').count();
    "../".repeat(depth)
}

/// The bare page id of a reader route (`p/<id>.html`), or `None` for every other route.
///
/// A reader page's print footer shows its page id, as the binder footer does; a route that names
/// no page id (the home page, an area, a register, the ids index, a source, about or search)
/// prints the route instead.
#[must_use]
fn page_id_of(output_path: &str) -> Option<&str> {
    let id = output_path.strip_prefix("p/")?.strip_suffix(".html")?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

/// Where the reader is, for the sidebar: the area code, and the view page stem when the page is
/// the page of a view over a subarea.
fn current_area(input: &FrameInput<'_>) -> (Option<String>, Option<String>) {
    let clean = input.output_path.split('#').next().unwrap_or("");
    if let Some(stem) = clean
        .strip_prefix("a/")
        .and_then(|rest| rest.strip_suffix(".html"))
    {
        let stem = stem.to_ascii_lowercase();
        for area in &input.nav.wiki.areas {
            if area.code == stem {
                return (Some(stem), None);
            }
            if area
                .subareas
                .iter()
                .any(|sub| sub.view_stem.as_deref() == Some(&format!("a/{stem}.html")))
            {
                return (Some(area.code.clone()), Some(format!("a/{stem}.html")));
            }
        }
        return (None, None);
    }
    (input.page_area.map(str::to_ascii_lowercase), None)
}

/// Inputs required to render one HTML page inside the global frame.
#[derive(Debug, Clone)]
pub struct FrameInput<'a> {
    /// Relative output path of this page from the edition root (e.g. `"index.html"`, `"p/fnd-0001.html"`).
    pub output_path: &'a str,
    /// Document `<title>`.
    pub title: &'a str,
    /// Optional explicit area code for `p/<page-id>.html` routes.
    pub page_area: Option<&'a str>,
    /// Edition metadata; its number and build date fill the build-date element of the header.
    pub edition: &'a EditionInfo,
    /// Public vs. company store context.
    pub store: &'a StoreContext,
    /// Breadcrumb trail; rendered only when `crumbs.len() >= 2`.
    pub crumbs: &'a [Crumb],
    /// Pre-rendered HTML placed inside `<main id="fb:main">`.
    pub main_html: &'a str,
    /// Navigation model built from [`LabelledView`] and [`PlannedPaths`].
    pub nav: &'a Navigation,
}

struct SubView<'a> {
    label: &'a str,
    href: &'a str,
    count: usize,
    is_current: bool,
}

struct AreaView<'a> {
    label: &'a str,
    href: &'a str,
    count: usize,
    icon_svg: &'static str,
    /// `page` for the area's own page, `true` for a page inside it, else none.
    current: Option<&'static str>,
    subs: Vec<SubView<'a>>,
}

#[derive(Template)]
#[template(path = "base.html")]
struct BaseTemplate<'a> {
    csp: &'a str,
    product: &'a str,
    subtitle: &'a str,
    brand_logo: Option<&'a str>,
    brand_logo_alt: &'a str,
    brand_logo_replaces_title: bool,
    title: &'a str,
    output_path: &'a str,
    page_id: Option<&'a str>,
    root_prefix: &'a str,
    edition_text: String,
    home_current: bool,
    ask_href: &'a str,
    about_href: Option<&'a str>,
    about_current: bool,
    review: Option<(&'a str, usize)>,
    review_current: bool,
    areas: Vec<AreaView<'a>>,
    store_foot: Option<String>,
    store_banner: Option<StoreBannerView>,
    crumbs: &'a [Crumb],
    main_html: &'a str,
}

/// Renders one HTML document wrapped in the global frame (`base.html`).
#[must_use]
pub fn render_page(input: &FrameInput<'_>) -> String {
    let root_prefix = root_prefix_for_path(input.output_path);
    let store_pres = input.store.presentation();
    let (area_code, view_href) = current_area(input);
    let route = input.output_path.split('#').next().unwrap_or("");

    let areas = input
        .nav
        .wiki
        .areas
        .iter()
        .map(|area| {
            let inside = area_code.as_deref() == Some(area.code.as_str());
            let own_page = route == area.href;
            AreaView {
                label: &area.label,
                href: &area.href,
                count: area.count,
                icon_svg: crate::svg::area_icon_paths(&area.code),
                current: if own_page {
                    Some("page")
                } else if inside {
                    Some("true")
                } else {
                    None
                },
                subs: if inside {
                    area.subareas
                        .iter()
                        .map(|sub| SubView {
                            label: &sub.label,
                            href: &sub.href,
                            count: sub.count,
                            is_current: view_href.as_deref() == sub.view_stem.as_deref()
                                && sub.view_stem.is_some(),
                        })
                        .collect()
                } else {
                    Vec::new()
                },
            }
        })
        .collect();

    let edition_text = edition::built_date(input.edition).map_or_else(
        || strings::unreleased_build().to_owned(),
        |_| edition::header_label(input.edition),
    );

    let brand = &input.nav.wiki.brand;
    let tpl = BaseTemplate {
        csp: CSP_STATIC,
        product: &brand.name,
        subtitle: &brand.subtitle,
        brand_logo: brand.logo_path.as_deref(),
        brand_logo_alt: &brand.logo_alt,
        brand_logo_replaces_title: brand.logo_replaces_title,
        title: input.title,
        output_path: input.output_path,
        page_id: page_id_of(input.output_path),
        root_prefix: &root_prefix,
        edition_text,
        home_current: route == "index.html",
        ask_href: &input.nav.wiki.ask_href,
        about_href: input.nav.wiki.about_href.as_deref(),
        about_current: route == about::OUTPUT_PATH,
        review: input
            .nav
            .wiki
            .review
            .as_ref()
            .map(|(h, n)| (h.as_str(), *n)),
        review_current: route == crate::review::OUTPUT_PATH || route.starts_with("r/"),
        areas,
        store_foot: store_pres.foot,
        store_banner: store_pres.banner,
        crumbs: input.crumbs,
        main_html: input.main_html,
    };

    tpl.render()
        .unwrap_or_else(|err| unreachable!("infallible base.html template rendering: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_id_of_reads_reader_routes() {
        assert_eq!(
            page_id_of("p/est-rate-window-brief.html"),
            Some("est-rate-window-brief")
        );
    }

    #[test]
    fn page_id_of_refuses_other_routes() {
        for other in [
            "index.html",
            fieldbook_core::strings::paths()[3],
            "ids/claims-CMP-1.html",
            "p/a/b.html",
            "p/.html",
            "s/x.html",
        ] {
            assert_eq!(page_id_of(other), None, "`{other}` is not a reader route");
        }
    }
}
