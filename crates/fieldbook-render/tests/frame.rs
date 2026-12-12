//! Integration tests for `fieldbook_render::frame` and `fieldbook_render::nav` (`build-frame`).

#![expect(clippy::unwrap_used, reason = "integration test helpers")]

mod frame {
    use std::collections::BTreeSet;

    use fieldbook_core::audit::{LabelId, LabelSet, Now};
    use fieldbook_core::authz::ReadableStores;
    use fieldbook_core::check::{Host, Model, Options, Tree, load};
    use fieldbook_core::date::CivilDate;
    use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
    use fieldbook_core::policy::EffectivePolicy;
    use fieldbook_core::schema::Register;
    use fieldbook_render::edition::{EditionCounts, EditionIds, EditionInfo};
    use fieldbook_render::frame::{Crumb, FrameInput, PRODUCT_TITLE, StoreContext, render_page};
    use fieldbook_render::meta::{BuildInfo, BuildProfile};
    use fieldbook_render::nav::{self, NavTarget};
    use fieldbook_render::site::{self, PlannedPaths};

    const APP_JS: &str = include_str!("../assets/app.js");
    const MINI_CORPUS_TOML: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/corpus.toml");
    const SOURCES_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/sources.csv");
    const CLAIMS_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/claims.csv");
    const S_0002_V2_TXT: &[u8] =
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0002-v2.txt");
    const S_0001_V1_TXT: &[u8] =
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0001-v1.txt");

    fn edition_info(built: &str, number: u32) -> EditionInfo {
        EditionInfo {
            edition: "unreleased".to_owned(),
            number,
            built: built.to_owned(),
            tool_version: "0.1.0".to_owned(),
            min_tool_version: "0.1.0".to_owned(),
            schema_version: 1,
            commit: String::new(),
            fingerprint: String::new(),
            counts: EditionCounts::default(),
            ids: EditionIds::default(),
        }
    }

    fn insert_register_headers(tree: &mut Tree) {
        tree.insert_dir("corpus/registers");
        for reg in Register::ALL {
            let mut header = String::new();
            for (idx, col) in reg.columns().iter().enumerate() {
                if idx > 0 {
                    header.push(',');
                }
                header.push_str(col.name);
            }
            header.push('\n');
            tree.insert_bytes(
                format!("corpus/registers/{}", reg.file_name()),
                header.into_bytes(),
            );
        }
    }

    fn base_tree() -> Tree {
        let mut tree = Tree::new();
        tree.insert_dir("corpus");
        tree.insert_dir("corpus/pages");
        tree.insert_dir("corpus/pages/compliance");
        tree.insert_dir("corpus/pages/compliance/business-systems");
        tree.insert_dir("corpus/pages/estimating");
        tree.insert_dir("corpus/pages/estimating/pricing");
        tree.insert_dir("corpus/sources");
        tree.insert_dir("corpus/sources/public");
        tree.insert_bytes("corpus/corpus.toml", MINI_CORPUS_TOML.as_bytes());
        tree.insert_bytes("corpus/ASSISTANT.md", b"rules_version = 1\n");
        tree.insert_bytes(
            "corpus/changes.md",
            b"# Changes\n\n## edition-001\n\n- Added: initial.\n",
        );
        tree.insert_bytes("corpus/eval/regression.toml", b"case = []\n");
        insert_register_headers(&mut tree);
        tree
    }

    fn sample_page_md(id: &str, title: &str, area: &str, subarea: &str, handling: &str) -> String {
        format!(
            "+++\nid = \"{id}\"\ntitle = \"{title}\"\narea = \"{area}\"\nsubarea = \"{subarea}\"\ntype = \"concept\"\nstage = 1\nreadiness = \"SYNTHETIC-NOW\"\nstatus = \"draft\"\nas_of = 2026-03-01\nhandling = [{handling}]\nterms = []\nquestions = []\nconflicts = []\nvolatility = \"V2\"\n+++\n\n## Purpose\n\nSynthetic purpose.\n\n## The rule\n\nSynthetic rule.\n\n## How it works\n\nSynthetic body.\n\n## Worked example\n\nSynthetic example.\n\n## Never confuse\n\nSynthetic distinction.\n\n## Company calibration\n\nSynthetic calibration.\n\n## Sources\n\n## Change note\n\n- NEW_KNOWLEDGE, 2026-03-01: Added synthetic page.\n"
        )
    }

    fn build_public_view_from_tree(tree: Tree) -> (Model, LabelledView) {
        let today = CivilDate::parse("2026-03-01").unwrap();
        let (model, _report) = load(&Host::new(tree, today), &Options::new(false));
        let eff = EffectivePolicy::floor(false);
        let now = Now::new(today, 0).unwrap();
        let Decision::Allowed(allowed) =
            check(&eff, &Dest::Edition, None, None, now, Shipped::Never)
        else {
            panic!("edition selection must succeed");
        };
        let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());
        (model, view)
    }

    fn build_public_view() -> (Model, LabelledView) {
        build_public_view_from_tree(base_tree())
    }

    fn make_claim_row(id: &str, drafted_by: &str, verification: &str) -> String {
        let template = if verification == "primary_source_supported" {
            CLAIMS_CSV.lines().nth(1).unwrap()
        } else {
            CLAIMS_CSV.lines().nth(2).unwrap()
        };
        let mut cols: Vec<&str> = template.split(',').collect();
        cols[0] = id;
        cols[11] = drafted_by;
        cols[12] = verification;
        if verification == "unchecked" {
            cols[28] = "";
            cols[29] = "";
        } else if verification == "primary_source_supported" {
            cols[28] = "2026-02-10";
            cols[29] = "owner";
        }
        cols[33] = "";
        cols.join(",")
    }

    fn build_public_view_with_claims(claim_rows: &[String]) -> (Model, LabelledView) {
        let mut tree = base_tree();
        tree.insert_bytes(
            "corpus/changes.md",
            b"# Changes\n\nSynthetic changes log.\n\n## edition-001\n\n- Added: initial.\n",
        );
        tree.insert_bytes("corpus/registers/sources.csv", SOURCES_CSV.as_bytes());
        tree.insert_bytes("corpus/sources/public/S-0002-v2.txt", S_0002_V2_TXT);
        tree.insert_bytes("corpus/sources/public/S-0001-v1.txt", S_0001_V1_TXT);

        let claims_header = CLAIMS_CSV.lines().next().unwrap();
        let mut claims_content = format!("{claims_header}\n");
        for row in claim_rows {
            claims_content.push_str(row);
            claims_content.push('\n');
        }
        tree.insert_bytes("corpus/registers/claims.csv", claims_content.into_bytes());

        let today = CivilDate::parse("2026-03-01").unwrap();
        let (model, report) = load(&Host::new(tree, today), &Options::new(false));
        assert_eq!(
            report.errors(),
            0,
            "tree must load cleanly:\n{}",
            report.render_text()
        );
        let eff = EffectivePolicy::floor(false);
        let now = Now::new(today, 0).unwrap();
        let Decision::Allowed(allowed) =
            check(&eff, &Dest::Edition, None, None, now, Shipped::Never)
        else {
            panic!("edition selection must succeed");
        };
        let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());
        assert_eq!(
            view.claims().len(),
            claim_rows.len(),
            "view claims count must match fixture rows"
        );
        (model, view)
    }

    fn extract_anchor_hrefs(html: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = html;
        while let Some(a_idx) = rest.find("<a ") {
            let after_a = &rest[a_idx + 3..];
            let Some(close_idx) = after_a.find('>') else {
                break;
            };
            let tag = &after_a[..close_idx];
            if let Some(h_idx) = tag.find("href=\"") {
                let after_h = &tag[h_idx + 6..];
                if let Some(end_q) = after_h.find('"') {
                    out.push(after_h[..end_q].to_owned());
                }
            }
            rest = &after_a[close_idx + 1..];
        }
        out
    }

    /// The opening `<a ...>` tag that carries `marker`, if the marker sits inside an anchor.
    /// The opening `<div class="app" ...>` tag of a rendered page.
    fn frame_tag(html: &str) -> &str {
        let start = html
            .find("<div class=\"app\"")
            .unwrap_or_else(|| panic!("frame div.app in page"));
        let end = html[start..]
            .find('>')
            .unwrap_or_else(|| panic!("closing > of div.app in page"))
            + start;
        &html[start..=end]
    }

    #[test]
    fn planned_paths_equal_the_site_keys() {
        let (_model, view) = build_public_view();
        let info = BuildInfo::new(None, None, BuildProfile::Silent, None);
        let rendered = site::render(&view, &info).unwrap();
        let planned = site::planned_paths(&view);

        for key in rendered.files().keys() {
            assert!(
                planned.contains(key),
                "site key `{key}` is missing from site::planned_paths"
            );
        }
        for path in planned.iter() {
            assert!(
                rendered.files().contains_key(path),
                "planned path `{path}` is not a key in rendered Site"
            );
        }
    }

    #[test]
    fn links_only_to_built_paths() {
        let (_model, view) = build_public_view();
        let planned = site::planned_paths(&view);
        let navigation = nav::build(&view, &planned);
        let html = render_page(&FrameInput {
            output_path: "index.html",
            title: PRODUCT_TITLE,
            page_area: None,
            edition: &edition_info("", 0),
            store: &StoreContext::Public,
            crumbs: &[
                Crumb::linked("Today", "index.html", &planned),
                Crumb::linked(
                    "Unbuilt assistant",
                    fieldbook_core::strings::paths()[4],
                    &planned,
                ),
                Crumb::current("Current"),
            ],
            main_html: "",
            nav: &navigation,
        });

        for href in extract_anchor_hrefs(&html) {
            if href.starts_with('#') {
                continue;
            }
            let target = href.split('#').next().unwrap_or(&href);
            assert!(
                planned.contains(target),
                "rendered link href `{href}` points to unbuilt path `{target}` not in PlannedPaths"
            );
        }
    }

    #[test]
    fn relative_paths_at_each_depth() {
        let (_model, view) = build_public_view();
        let planned = PlannedPaths::of(&["index.html", "a/cmp.html"]);
        let navigation = nav::build(&view, &planned);

        for (path, expected_prefix) in [
            ("index.html", ""),
            ("a/cmp.html", "../"),
            ("p/sub/deep.html", "../../"),
        ] {
            let html = render_page(&FrameInput {
                output_path: path,
                title: PRODUCT_TITLE,
                page_area: Some("cmp"),
                edition: &edition_info("", 0),
                store: &StoreContext::Public,
                crumbs: &[
                    Crumb::linked("Today", "index.html", &planned),
                    Crumb::current("Here"),
                ],
                main_html: "",
                nav: &navigation,
            });
            assert!(
                html.contains(&format!("href=\"{expected_prefix}assets/app.css\"")),
                "missing relative app.css link at `{path}`"
            );
            assert!(
                html.contains(&format!("src=\"{expected_prefix}assets/strings.js\"")),
                "missing relative strings.js link at `{path}`"
            );
            assert!(
                html.contains(&format!("src=\"{expected_prefix}assets/app.js\"")),
                "missing relative app.js link at `{path}`"
            );
            assert!(
                html.contains(&format!("href=\"{expected_prefix}index.html\"")),
                "missing relative index.html link at `{path}`"
            );
        }
    }

    #[test]
    fn frame_has_page_id_only_on_reader_pages() {
        let (_model, view) = build_public_view();
        let planned = PlannedPaths::of(&["index.html", "p/x.html"]);
        let navigation = nav::build(&view, &planned);

        let reader_html = render_page(&FrameInput {
            output_path: "p/x.html",
            title: PRODUCT_TITLE,
            page_area: None,
            edition: &edition_info("", 0),
            store: &StoreContext::Public,
            crumbs: &[],
            main_html: "",
            nav: &navigation,
        });
        let index_html = render_page(&FrameInput {
            output_path: "index.html",
            title: PRODUCT_TITLE,
            page_area: None,
            edition: &edition_info("", 0),
            store: &StoreContext::Public,
            crumbs: &[],
            main_html: "",
            nav: &navigation,
        });

        let reader_tag = frame_tag(&reader_html);
        assert!(
            reader_tag.contains("data-page-id=\"x\""),
            "reader page frame must carry its page id: {reader_tag}"
        );
        assert!(
            reader_tag.contains("data-route=\"p/x.html\""),
            "reader page frame must keep its route: {reader_tag}"
        );

        let index_tag = frame_tag(&index_html);
        assert!(
            !index_tag.contains("data-page-id"),
            "home page frame must carry no page id: {index_tag}"
        );
        assert!(
            index_tag.contains("data-route=\"index.html\""),
            "home page frame must keep its route: {index_tag}"
        );
        assert_ne!(reader_tag, index_tag);
    }

    #[test]
    fn no_inline_handler_or_style_attribute() {
        let (_model, view) = build_public_view();
        let info = BuildInfo::new(None, None, BuildProfile::Silent, None);
        let site = site::render(&view, &info).unwrap();

        for (path, bytes) in site.files() {
            if !path.ends_with(".html") {
                continue;
            }
            let text = std::str::from_utf8(bytes).unwrap();
            assert!(
                !text.contains("style=\""),
                "{path} must not contain inline style attribute"
            );
            let lower = text.to_ascii_lowercase();
            for attr in [
                " onclick=",
                " onload=",
                " onchange=",
                " oninput=",
                " onsubmit=",
                " onkeydown=",
                " onkeyup=",
                " onfocus=",
                " onblur=",
            ] {
                assert!(
                    !lower.contains(attr),
                    "{path} must not contain inline handler `{attr}`"
                );
            }
        }
    }

    #[test]
    fn storage_only_inside_try() {
        let mut search_from = 0usize;
        let mut count = 0usize;
        while let Some(rel) = APP_JS[search_from..].find("localStorage") {
            let idx = search_from + rel;
            count += 1;

            // Walk backwards from `idx` to verify `localStorage` is enclosed in an active `try { ... }` block.
            let prefix = &APP_JS[..idx];
            let mut open_braces = Vec::new();
            let tokens: Vec<&str> = prefix
                .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ';'))
                .filter(|t| !t.is_empty())
                .collect();
            let mut prev_try = false;
            for ch in prefix.chars() {
                if ch == '{' {
                    open_braces.push(prev_try);
                    prev_try = false;
                } else if ch == '}' {
                    open_braces.pop();
                    prev_try = false;
                }
                // Track `try` keyword immediately preceding `{`.
                let _ = &tokens;
            }

            // Precise lexical scan of `prefix` for `try { ... }` containment.
            let mut in_try_stack = Vec::new();
            let bytes = prefix.as_bytes();
            let mut i = 0usize;
            let mut pending_try = false;
            while i < bytes.len() {
                if bytes[i..].starts_with(b"try")
                    && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric())
                    && (i + 3 >= bytes.len() || !bytes[i + 3].is_ascii_alphanumeric())
                {
                    pending_try = true;
                    i += 3;
                    continue;
                }
                if bytes[i] == b'{' {
                    in_try_stack.push(pending_try);
                    pending_try = false;
                } else if bytes[i] == b'}' {
                    in_try_stack.pop();
                    pending_try = false;
                } else if !bytes[i].is_ascii_whitespace() {
                    pending_try = false;
                }
                i += 1;
            }

            assert!(
                in_try_stack.iter().any(|&is_try| is_try),
                "localStorage at byte offset {idx} in app.js must sit inside a `try` block"
            );
            search_from = idx + "localStorage".len();
        }
        assert!(
            count >= 2,
            "expected at least 2 localStorage references in app.js (getItem and setItem), found {count}"
        );
    }

    #[test]
    fn search_forms_go_by_navigation_because_the_csp_forbids_form_submission() {
        assert!(fieldbook_render::csp::CSP_STATIC.contains("form-action 'none'"));
        assert!(APP_JS.contains("addEventListener('submit'"));
        assert!(APP_JS.contains("ev.preventDefault();\n      location.href = to + "));
        let (_model, view) = build_public_view();
        let site = site::render(&view, &BuildInfo::default()).unwrap();
        for (path, bytes) in site.files() {
            let html = std::str::from_utf8(bytes).unwrap_or("");
            if path.ends_with(".html") && html.contains("class=\"wk-find\"") {
                let depth = path.matches('/').count();
                let action = format!("action=\"{}search.html\"", "../".repeat(depth));
                assert!(
                    html.contains(&action),
                    "{path}: the search form's action is relative to the page"
                );
            }
        }
    }

    #[test]
    fn built_pages_hold_no_day_chip_and_no_start_date() {
        let (_model, view) = build_public_view();
        let site = site::render(&view, &BuildInfo::default()).unwrap();
        for (path, bytes) in site.files() {
            if path.ends_with(".html") {
                let html = std::str::from_utf8(bytes).unwrap();
                assert!(
                    !html.contains("fb:dayBtn"),
                    "{path}: the chip is added by script"
                );
                assert!(
                    !html.contains("tl-now"),
                    "{path}: the line is added by script"
                );
                assert!(
                    !html.contains("fieldbook.start"),
                    "{path}: a build injects no start date"
                );
            }
        }
    }

    #[test]
    fn navigation_counts_use_the_filtered_view() {
        // 1. Permitted-only tree with known public pages and register rows.
        let mut permitted_tree = base_tree();
        permitted_tree.insert_bytes(
            "corpus/pages/compliance/business-systems/cmp-public-one.md",
            sample_page_md(
                "cmp-public-one",
                "Public compliance concept",
                "cmp",
                "business-systems",
                "\"public\"",
            )
            .into_bytes(),
        );
        permitted_tree.insert_bytes(
            "corpus/pages/estimating/pricing/est-public-one.md",
            sample_page_md(
                "est-public-one",
                "Public pricing concept",
                "est",
                "pricing",
                "\"public\"",
            )
            .into_bytes(),
        );
        permitted_tree.insert_bytes(
            "corpus/registers/questions.csv",
            include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/questions.csv")
                .to_vec(),
        );

        let (_model_perm, view_perm) = build_public_view_from_tree(permitted_tree.clone());
        let planned_perm = site::planned_paths(&view_perm);
        let nav_perm = nav::build(&view_perm, &planned_perm);

        assert_eq!(nav_perm.entry("area-cmp").unwrap().count, Some(1));
        assert_eq!(nav_perm.entry("area-est").unwrap().count, Some(1));
        assert_eq!(nav_perm.entry("view-prc").unwrap().count, Some(1));
        assert_eq!(nav_perm.entry("questions").unwrap().count, Some(2));
        assert_eq!(nav_perm.entry("claims").unwrap().count, Some(0));

        // 2. Add forbidden (`np-0007`) pages and relabelled records to the unrestricted model.
        let mut mixed_tree = permitted_tree;
        mixed_tree.insert_bytes(
            "corpus/pages/estimating/pricing/est-secret-two.md",
            sample_page_md(
                "est-secret-two",
                "Forbidden pricing concept",
                "est",
                "pricing",
                "\"public\", \"np-0007\"",
            )
            .into_bytes(),
        );
        mixed_tree.insert_bytes(
            "corpus/pages/compliance/business-systems/cmp-secret-two.md",
            sample_page_md(
                "cmp-secret-two",
                "Forbidden compliance concept",
                "cmp",
                "business-systems",
                "\"public\", \"np-0007\"",
            )
            .into_bytes(),
        );

        let (model_mixed, view_mixed) = build_public_view_from_tree(mixed_tree);
        assert_eq!(
            model_mixed.pages().len(),
            4,
            "unrestricted model must hold all 4 pages"
        );
        assert_eq!(
            view_mixed.pages().len(),
            2,
            "filtered view must retain only the 2 public pages"
        );
        assert!(view_mixed.left_out() >= 2);

        let planned_mixed = site::planned_paths(&view_mixed);
        let nav_mixed = nav::build(&view_mixed, &planned_mixed);

        // Forbidden pages change neither counts nor available destinations.
        assert_eq!(nav_mixed, nav_perm);
        let built_dests_perm: BTreeSet<String> = nav_perm
            .groups
            .iter()
            .flat_map(|g| &g.entries)
            .filter_map(|e| match &e.target {
                NavTarget::Built { href } => Some(href.clone()),
                NavTarget::Unbuilt { .. } => None,
            })
            .collect();
        let built_dests_mixed: BTreeSet<String> = nav_mixed
            .groups
            .iter()
            .flat_map(|g| &g.entries)
            .filter_map(|e| match &e.target {
                NavTarget::Built { href } => Some(href.clone()),
                NavTarget::Unbuilt { .. } => None,
            })
            .collect();
        assert_eq!(built_dests_mixed, built_dests_perm);
    }

    fn render_at(
        view: &LabelledView,
        planned: &PlannedPaths,
        output_path: &str,
        page_area: Option<&str>,
        store: &StoreContext,
        edition: &EditionInfo,
        crumbs: &[Crumb],
    ) -> String {
        let navigation = nav::build(view, planned);
        render_page(&FrameInput {
            output_path,
            title: PRODUCT_TITLE,
            page_area,
            edition,
            store,
            crumbs,
            main_html: "",
            nav: &navigation,
        })
    }

    fn built_site_paths(view: &LabelledView) -> PlannedPaths {
        site::planned_paths(view)
    }

    /// The mini corpus with two public pages in estimating, in the subarea a view filters.
    fn view_with_pricing_pages() -> (Model, LabelledView) {
        let mut tree = base_tree();
        for id in ["est-one", "est-two"] {
            tree.insert_bytes(
                format!("corpus/pages/estimating/pricing/{id}.md"),
                sample_page_md(id, "A pricing page", "est", "pricing", "\"public\"").into_bytes(),
            );
        }
        build_public_view_from_tree(tree)
    }

    #[test]
    fn sidebar_lists_the_areas_with_counts_and_expands_only_the_current_one() {
        let (_model, view) = view_with_pricing_pages();
        let planned = built_site_paths(&view);
        let navigation = nav::build(&view, &planned);
        let areas = &navigation.wiki.areas;
        assert!(!areas.is_empty());
        let home = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        for area in areas {
            let href_attr = format!("href=\"{}\"", area.href);
            let pos = home
                .find(&href_attr)
                .unwrap_or_else(|| panic!("sidebar lacks `{href_attr}`"));
            let end = home[pos..].find("</a>").map_or(home.len(), |off| pos + off);
            let entry = &home[pos..end];
            assert!(
                entry.contains(&area.label) && entry.contains(&format!("<em>{}</em>", area.count)),
                "sidebar entry `{}` lacks label `{}` or count `{}`: {entry}",
                area.href,
                area.label,
                area.count
            );
        }
        assert!(
            !home.contains("class=\"wk-subs\""),
            "no area is current on home"
        );
        assert!(
            home.contains("<a href=\"index.html\" aria-current=\"page\">")
                && home.contains("Home</span></a>")
        );

        let est = areas.iter().find(|a| a.code == "est").unwrap();
        assert!(!est.subareas.is_empty());
        let on_area = render_at(
            &view,
            &planned,
            &est.href,
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        assert!(on_area.contains(&format!(
            "<a href=\"../{}\" aria-current=\"page\">",
            est.href
        )));
        assert!(on_area.contains(&format!("{}</span> <em>{}</em></a>", est.label, est.count)));
        assert_eq!(on_area.matches("class=\"wk-subs\"").count(), 1);
        for sub in &est.subareas {
            assert!(on_area.contains(&format!("{} <em>{}</em>", sub.label, sub.count)));
        }
        let on_page = render_at(
            &view,
            &planned,
            "p/x.html",
            Some("est"),
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        assert!(on_page.contains(&format!(
            "<a href=\"../{}\" aria-current=\"true\">",
            est.href
        )));
        assert_eq!(on_page.matches("class=\"wk-subs\"").count(), 1);
    }

    #[test]
    fn a_view_page_marks_its_subarea_current() {
        let (_model, view) = view_with_pricing_pages();
        let planned = built_site_paths(&view);
        let navigation = nav::build(&view, &planned);
        let (area, sub) = navigation
            .wiki
            .areas
            .iter()
            .find_map(|a| {
                a.subareas
                    .iter()
                    .find(|s| s.view_stem.is_some())
                    .map(|s| (a, s))
            })
            .expect("the mini corpus has a view over a subarea");
        let html = render_at(
            &view,
            &planned,
            sub.view_stem.as_deref().unwrap(),
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        assert!(html.contains(&format!(
            "<a href=\"../{}\" aria-current=\"page\">{} <em>{}</em></a>",
            sub.href, sub.label, sub.count
        )));
        assert!(html.contains(&format!(
            "<a href=\"../{}\" aria-current=\"true\">",
            area.href
        )));
    }

    #[test]
    fn subarea_labels_come_from_the_slug() {
        assert_eq!(nav::subarea_label("pricing"), "Pricing");
        assert_eq!(
            nav::subarea_label("cost-accounting-standards"),
            "Cost accounting standards"
        );
        assert_eq!(nav::subarea_label(""), "");
    }

    #[test]
    fn top_bar_is_search_ask_and_theme_with_no_tabs() {
        let (_model, view) = build_public_view();
        let planned = built_site_paths(&view);
        let html = render_at(
            &view,
            &planned,
            "a/est.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        let top = &html[html.find("<header class=\"wk-top\">").unwrap()..];
        let top = &top[..top.find("</header>").unwrap()];
        assert!(top.contains(
            "<form class=\"wk-find\" role=\"search\" action=\"../search.html\" method=\"get\">"
        ));
        assert!(top.contains("name=\"q\""));
        assert!(top.contains("class=\"wk-btn primary\" href=\"../index.html#ask\""));
        assert!(top.contains("id=\"fb:themeBtn\""));
        for gone in [
            "<nav",
            "build-chip",
            "build-date-link",
            "fb:searchBtn",
            "fb:menuBtn",
            "fb:keysBtn",
            "searchbox",
        ] {
            assert!(!html.contains(gone), "the frame still holds `{gone}`");
        }
        assert!(!html.contains("sec-switch"));
        assert!(!html.contains("data-section"));
    }

    #[test]
    fn the_ask_link_goes_to_the_assistant_page_when_it_is_built() {
        let (_model, view) = build_public_view();
        let mut built: Vec<&str> = vec!["index.html", fieldbook_core::strings::paths()[4]];
        built.extend(["a/est.html"]);
        let planned = PlannedPaths::of(&built);
        let navigation = nav::build(&view, &planned);
        assert_eq!(
            navigation.wiki.ask_href,
            fieldbook_core::strings::paths()[4]
        );
        let without = nav::build(&view, &PlannedPaths::of(&["index.html"]));
        assert_eq!(without.wiki.ask_href, "index.html#ask");
    }

    /// Escape closes the drawer and puts focus on the checkbox: the `.wk-menu` label has no
    /// `tabindex`, so focusing it does nothing and the focused link would be left hidden.
    #[test]
    fn escape_returns_focus_to_the_navigation_checkbox() {
        let handler = APP_JS
            .find("ev.key === 'Escape' && nav.checked")
            .expect("the drawer Escape handler");
        let body = &APP_JS[handler..APP_JS.len().min(handler + 400)];
        assert!(body.contains("nav.checked = false;"));
        assert!(body.contains("nav.focus();"), "focus goes to the checkbox");
        assert!(
            !body.contains(".wk-menu"),
            "the menu label cannot take focus"
        );
    }

    #[test]
    fn the_drawer_is_a_checkbox_a_label_and_a_scrim_with_no_script() {
        let (_model, view) = build_public_view();
        let planned = built_site_paths(&view);
        let html = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        let toggle = html
            .find("<input class=\"wk-nav-toggle\" type=\"checkbox\" id=\"fb:nav\"")
            .expect("the checkbox");
        let side = html.find("<aside class=\"wk-side\"").unwrap();
        let scrim = html
            .find("<label class=\"wk-scrim\" for=\"fb:nav\"></label>")
            .expect("the scrim");
        let menu = html
            .find("<label class=\"wk-menu\" for=\"fb:nav\"")
            .expect("the menu label");
        assert!(toggle < side && side < scrim && scrim < menu);
        assert!(!html.contains("fb:scrim"));
    }

    #[test]
    fn a_public_edition_has_no_banner_foot_or_chip() {
        let (_model, view) = build_public_view();
        let planned = built_site_paths(&view);
        for edition in [edition_info("", 0), edition_info("2026-03-01", 1)] {
            let html = render_at(
                &view,
                &planned,
                "index.html",
                None,
                &StoreContext::Public,
                &edition,
                &[],
            );
            for gone in [
                "wk-banners",
                "wk-foot",
                "Public data only",
                "Build status",
                "build-status",
                "This is an unreleased build",
                "A personal working tool",
            ] {
                assert!(!html.contains(gone), "a public page holds `{gone}`");
            }
        }
    }

    #[test]
    fn edition_rides_on_the_frame_for_the_print_footer() {
        let (_model, view) = build_public_view();
        let planned = built_site_paths(&view);
        let released = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &StoreContext::Public,
            &edition_info("2026-03-01", 7),
            &[],
        );
        assert!(frame_tag(&released).contains("data-edition=\"edition 007\""));
        let unreleased = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        assert!(frame_tag(&unreleased).contains(&format!(
            "data-edition=\"{}\"",
            fieldbook_core::strings::unreleased_build()
        )));
    }

    #[test]
    fn a_company_view_keeps_the_handling_notice_and_names_its_labels_in_the_foot() {
        let (_model, view) = build_public_view();
        let planned = built_site_paths(&view);
        let store = StoreContext::Company {
            effective_labels: LabelSet::from_ids([
                LabelId::parse("bid-0003").unwrap(),
                LabelId::parse("np-0007").unwrap(),
            ]),
        };
        let html = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &store,
            &edition_info("", 0),
            &[],
        );
        assert!(html.contains("aria-label=\"Handling notice\""));
        assert!(
            html.contains("<p class=\"wk-foot\">Company storage. Handling: bid-0003, np-0007.</p>")
        );
        let banner = html.find("aria-label=\"Handling notice\"").unwrap();
        let main = html.find("<main id=\"fb:main\"").unwrap();
        assert!(banner < main);
    }

    #[test]
    fn crumbs_only_with_two_levels() {
        let (_model, view) = build_public_view();
        let planned = PlannedPaths::of(&["index.html", "a/cmp.html"]);
        let zero = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[],
        );
        assert!(!zero.contains("aria-label=\"Breadcrumb\""));
        let one = render_at(
            &view,
            &planned,
            "index.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[Crumb::current("Home")],
        );
        assert!(!one.contains("aria-label=\"Breadcrumb\""));
        let two = render_at(
            &view,
            &planned,
            "a/cmp.html",
            None,
            &StoreContext::Public,
            &edition_info("", 0),
            &[
                Crumb::linked("Home", "index.html", &planned),
                Crumb::current("Compliance"),
            ],
        );
        assert!(
            two.contains("<nav class=\"wk-crumbs\" id=\"fb:crumbs\" aria-label=\"Breadcrumb\">")
        );
        assert!(two.contains("<li><a href=\"../index.html\">Home</a></li>"));
        assert!(two.contains("<li><span aria-current=\"page\">Compliance</span></li>"));
    }

    #[test]
    fn released_build_does_not_render_build_status_banner() {
        // 5. a released build (edition_info with a built date) via render_page
        // => the html does NOT contain `Build status`, `build-status` or "This is an unreleased build".
        let rows = vec![make_claim_row("CL-CMP-0001", "codex", "unchecked")];
        let (_model, view) = build_public_view_with_claims(&rows);
        assert_eq!(view.claims().len(), 1);

        let planned = PlannedPaths::of(&["index.html", "claims.html"]);
        let nav = nav::build(&view, &planned);
        let released = edition_info("2026-03-01", 1);
        let html = render_page(&FrameInput {
            output_path: "index.html",
            title: PRODUCT_TITLE,
            page_area: None,
            edition: &released,
            store: &StoreContext::Public,
            crumbs: &[],
            main_html: "",
            nav: &nav,
        });

        assert!(!html.contains("Build status"));
        assert!(!html.contains("build-status"));
        assert!(!html.contains("This is an unreleased build"));
    }
}
