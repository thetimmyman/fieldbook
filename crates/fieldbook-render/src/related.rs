//! The page lists that close an article: Related pages and What links here.
//!
//! Computes and renders the two lists as `wk-cat` sections with the title, plain type name and
//! first sentence of each page, eight rows first and the rest folded. A list with no page is not
//! drawn. Does not render `At a glance` or `On this page`.

use std::collections::{BTreeMap, BTreeSet};

use fieldbook_core::check::PageEntry;
use fieldbook_core::check::markdown::body_links;
use fieldbook_core::egress::LabelledView;

use crate::inline::{find_page, first_sentence_of_purpose, parse_md_link_target};
use crate::links::{escape_html, render_page_link};
use crate::page::plain_type_name;
use crate::site::PlannedPaths;

/// Inbound link index mapping target page IDs to sorted inbound page IDs.
#[derive(Debug, Clone, Default)]
pub struct LinkIndex {
    inbound: BTreeMap<String, Vec<String>>,
}

impl LinkIndex {
    /// Build an index of inbound page links across all pages in `view`.
    #[must_use]
    pub fn new(view: &LabelledView) -> Self {
        let mut raw: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for page in view.pages() {
            let source_id = page.id.as_str();

            for target_pid in &page.meta.links {
                let target_id = target_pid.as_str();
                if target_id != source_id && find_page(view, target_id).is_some() {
                    raw.entry(target_id.to_owned())
                        .or_default()
                        .insert(source_id.to_owned());
                }
            }

            for bl in body_links(&page.body, 1) {
                if let Some((target_stem, _frag)) = parse_md_link_target(&bl.target)
                    && target_stem != source_id
                    && find_page(view, target_stem).is_some()
                {
                    raw.entry(target_stem.to_owned())
                        .or_default()
                        .insert(source_id.to_owned());
                }
            }
        }

        let mut inbound = BTreeMap::new();
        for (target_id, sources) in raw {
            let mut list: Vec<String> = sources.into_iter().collect();
            list.sort_by_cached_key(|id| {
                let title_lower =
                    find_page(view, id).map_or_else(String::new, |p| p.meta.title.to_lowercase());
                (title_lower, id.clone())
            });
            inbound.insert(target_id, list);
        }

        Self { inbound }
    }

    /// Return the slice of inbound page IDs linking to `page_id`.
    #[must_use]
    pub fn linked_from(&self, page_id: &str) -> &[String] {
        self.inbound.get(page_id).map_or(&[], Vec::as_slice)
    }
}

/// Rows each list shows before the rest fold under "Show the other N pages".
const LIST_CAP: usize = 8;

/// The two page lists that close an article. An empty list is an empty string: no group is drawn
/// without a page to put in it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArticleLists {
    /// The `Related pages` section: the pages this page's front matter links to.
    pub related_html: String,
    /// The `What links here` section: the pages that link to this page.
    pub linked_from_html: String,
}

/// One page of a list as a row: its title as the link, its plain type name as a tag and the
/// first sentence of its purpose under it.
fn render_row(
    id: &str,
    from_path: &str,
    view: &LabelledView,
    planned: &PlannedPaths,
) -> Option<String> {
    let target = find_page(view, id)?;
    let title = &target.meta.title;
    let summary = first_sentence_of_purpose(target);
    let link = render_page_link(
        from_path,
        id,
        None,
        &escape_html(title),
        Some(title.as_str()),
        Some(summary.as_str()),
        planned,
    );
    let tag = escape_html(plain_type_name(target.meta.r#type));
    let summary_html = if summary.is_empty() {
        String::new()
    } else {
        format!("<span>{}</span>", escape_html(&summary))
    };
    Some(format!(
        "<li>{link}<span class=\"wk-tag\">{tag}</span>{summary_html}</li>"
    ))
}

/// A title-only row of the folded part of a list.
fn render_title_row(
    id: &str,
    from_path: &str,
    view: &LabelledView,
    planned: &PlannedPaths,
) -> Option<String> {
    let target = find_page(view, id)?;
    let title = &target.meta.title;
    let link = render_page_link(
        from_path,
        id,
        None,
        &escape_html(title),
        Some(title.as_str()),
        None,
        planned,
    );
    Some(format!("<li>{link}</li>"))
}

fn render_list<S: AsRef<str>>(
    heading: &str,
    anchor: &str,
    ids: &[S],
    from_path: &str,
    view: &LabelledView,
    planned: &PlannedPaths,
) -> String {
    let (first, rest) = ids.split_at(ids.len().min(LIST_CAP));
    let rows: String = first
        .iter()
        .filter_map(|id| render_row(id.as_ref(), from_path, view, planned))
        .collect();
    if rows.is_empty() {
        return String::new();
    }
    let folded: String = rest
        .iter()
        .filter_map(|id| render_title_row(id.as_ref(), from_path, view, planned))
        .collect();
    let fold = if folded.is_empty() {
        String::new()
    } else {
        format!(
            "<details class=\"wk-more\"><summary>Show the other {} pages</summary><ul class=\"wk-titles\">{folded}</ul></details>",
            rest.len()
        )
    };
    format!(
        "<section class=\"wk-cat\" id=\"{anchor}\"><h2>{heading}</h2><ul class=\"wk-list\">{rows}</ul>{fold}</section>"
    )
}

/// Render `Related pages` and `What links here` for `page`.
#[must_use]
pub fn render_article_lists(
    page: &PageEntry,
    view: &LabelledView,
    planned: &PlannedPaths,
    links: &LinkIndex,
) -> ArticleLists {
    let from_path = format!("p/{}.html", page.id);

    let mut seen = BTreeSet::new();
    let mut related_ids = Vec::new();
    for pid in &page.meta.links {
        let id = pid.as_str();
        if find_page(view, id).is_some() && seen.insert(id) {
            related_ids.push(id);
        }
    }

    ArticleLists {
        related_html: render_list(
            RELATED_HEADING,
            RELATED_ANCHOR,
            &related_ids,
            &from_path,
            view,
            planned,
        ),
        linked_from_html: render_list(
            LINKED_HEADING,
            LINKED_ANCHOR,
            links.linked_from(page.id.as_str()),
            &from_path,
            view,
            planned,
        ),
    }
}

/// Heading and anchor of the `Related pages` section.
pub const RELATED_HEADING: &str = "Related pages";
/// Anchor of the `Related pages` section.
pub const RELATED_ANCHOR: &str = "related-pages";
/// Heading of the `What links here` section.
pub const LINKED_HEADING: &str = "What links here";
/// Anchor of the `What links here` section.
pub const LINKED_ANCHOR: &str = "what-links-here";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_index_default_empty() {
        let idx = LinkIndex::default();
        assert!(idx.linked_from("any-page").is_empty());
    }
}
