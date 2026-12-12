//! Integration tests for the area pages `a/<area>.html` of `fieldbook_render::area` (`wiki-area`):
//! a category page with the overview articles first and one group per subarea. Every area, page and
//! view added here is synthetic.

#![expect(clippy::unwrap_used, reason = "integration test helpers")]
#![expect(
    clippy::disallowed_methods,
    reason = "tests read the corpus-mini fixture"
)]

mod area {
    use std::path::Path;

    use fieldbook_core::audit::Now;
    use fieldbook_core::authz::ReadableStores;
    use fieldbook_core::check::{Host, Options, Tree, load};
    use fieldbook_core::date::CivilDate;
    use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
    use fieldbook_core::policy::EffectivePolicy;
    use fieldbook_render::meta::BuildInfo;
    use fieldbook_render::site::{Site, render};

    /// A synthetic area of three subareas with pages (`alpha`: eleven, `beta`: two, `solo`: one)
    /// and a fourth, `empty`, with none; one view over `beta`.
    const TST: &str = "\n[[area]]\ncode = \"mna\"\nslug = \"mergers\"\nname = \"M&A\"\nsummary = \"Synthetic empty area for fixture tests\"\nsubareas = [\"deals\"]\n\n[[area]]\ncode = \"tst\"\nslug = \"testing\"\nname = \"Testing\"\nsummary = \"Synthetic area for fixture tests\"\nsubareas = [\"alpha\", \"beta\", \"solo\", \"empty\"]\n\n[[view]]\ncode = \"BET\"\nname = \"Beta view\"\nfilter = { area = \"tst\", subarea = \"beta\" }\n";

    fn insert_all(tree: &mut Tree, dir: &Path, rel: &str) {
        tree.insert_dir(rel);
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            let child = format!("{rel}/{name}");
            if entry.file_type().unwrap().is_dir() {
                insert_all(tree, &entry.path(), &child);
            } else {
                tree.insert_bytes(child, std::fs::read(entry.path()).unwrap());
            }
        }
    }

    fn synthetic_page(id: &str, subarea: &str, kind: &str, stage: u8) -> String {
        format!(
            "+++\nid = \"{id}\"\ntitle = \"Synthetic page {id}\"\narea = \"tst\"\nsubarea = \"{subarea}\"\ntype = \"{kind}\"\nstage = {stage}\nreadiness = \"SYNTHETIC-NOW\"\nstatus = \"draft\"\nas_of = 2026-03-01\nhandling = [\"public\"]\nterms = []\nquestions = []\nconflicts = []\nvolatility = \"V2\"\n+++\n\n## Purpose\n\nSynthetic purpose of {id}. A second sentence.\n\n## The rule\n\nSynthetic rule.\n\n## How it works\n\nSynthetic body.\n\n## Worked example\n\nSynthetic example.\n\n## Never confuse\n\nSynthetic distinction.\n\n## Company calibration\n\nSynthetic calibration.\n\n## Sources\n\n## Change note\n\n- NEW_KNOWLEDGE, 2026-03-01: Added synthetic page.\n"
        )
    }

    /// The `corpus-mini` fixture with the synthetic area and its pages.
    fn tree() -> Tree {
        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini/corpus");
        let toml = std::fs::read_to_string(corpus.join("corpus.toml")).unwrap();
        let mut tree = Tree::new();
        insert_all(&mut tree, &corpus, "corpus");
        tree.insert_bytes("corpus/corpus.toml", format!("{toml}{TST}").into_bytes());
        tree.insert_dir("corpus/pages/testing");
        let mut pages: Vec<(String, &str, &str, u8)> = Vec::new();
        for n in 1..=11 {
            let kind = if n <= 2 { "concept" } else { "reference" };
            pages.push((format!("tst-alpha-{n:02}"), "alpha", kind, 2));
        }
        pages.push(("tst-beta-01".to_owned(), "beta", "brief", 1));
        pages.push(("tst-beta-02".to_owned(), "beta", "checklist", 2));
        pages.push(("tst-solo-01".to_owned(), "solo", "template", 1));
        for (id, subarea, kind, stage) in pages {
            let folder = format!("corpus/pages/testing/{subarea}");
            tree.insert_dir(&folder);
            tree.insert_bytes(
                format!("{folder}/{id}.md"),
                synthetic_page(&id, subarea, kind, stage).into_bytes(),
            );
        }
        tree
    }

    fn built() -> Site {
        let today = CivilDate::parse("2026-03-01").unwrap();
        let (model, _report) = load(&Host::new(tree(), today), &Options::new(false));
        let eff = EffectivePolicy::floor(false);
        let now = Now::new(today, 0).unwrap();
        let Decision::Allowed(allowed) =
            check(&eff, &Dest::Edition, None, None, now, Shipped::Never)
        else {
            panic!("edition selection must succeed");
        };
        let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());
        render(&view, &BuildInfo::default()).unwrap()
    }

    fn page(site: &Site, path: &str) -> String {
        String::from_utf8(
            site.files()
                .get(path)
                .unwrap_or_else(|| panic!("{path} must be built"))
                .clone(),
        )
        .unwrap()
    }

    fn main_of(html: &str) -> &str {
        let start = html.find("<main").unwrap();
        let end = html.rfind("</main>").unwrap();
        &html[start..end]
    }

    /// The text of the `<section class="wk-cat" id="id">` group, up to the next group.
    fn group<'a>(main: &'a str, id: &str) -> &'a str {
        let marker = format!("<section class=\"wk-cat\" id=\"{id}\">");
        let start = main
            .find(&marker)
            .unwrap_or_else(|| panic!("group {id} must exist"));
        let rest = &main[start + marker.len()..];
        rest.find("<section class=\"wk-cat\"")
            .map_or(rest, |end| &rest[..end])
    }

    fn group_ids(main: &str) -> Vec<&str> {
        main.split("<section class=\"wk-cat\" id=\"")
            .skip(1)
            .map(|chunk| chunk.split('"').next().unwrap())
            .collect()
    }

    #[test]
    fn an_area_page_is_a_category_with_a_lead_a_jump_box_and_the_overview_first() {
        let site = built();
        let html = page(&site, "a/tst.html");
        let main = main_of(&html);
        assert!(
            main.contains("<div class=\"wk-area\" data-area=\"TST\">"),
            "{main}"
        );
        assert!(main.contains("<h1 class=\"wk-h1\">Testing</h1>"), "{main}");
        assert!(
            main.contains(
                "<p class=\"wk-lead\">Synthetic area for fixture tests. 14 pages in 3 subareas. Start with the overview articles, then open the detailed pages.</p>"
            ),
            "{main}"
        );
        let jump = &main[main.find("<nav class=\"wk-jump\"").unwrap()..];
        let jump = &jump[..jump.find("</nav>").unwrap()];
        for link in [
            "<a href=\"#wk-overview\">Overview articles</a> <span class=\"wk-meta\">2</span>",
            "<a href=\"#wk-alpha\">Alpha</a> <span class=\"wk-meta\">11</span>",
            "<a href=\"#wk-beta\">Beta view</a> <span class=\"wk-meta\">2</span>",
            "<a href=\"#wk-solo\">Solo</a> <span class=\"wk-meta\">1</span>",
        ] {
            assert!(jump.contains(link), "{link} in {jump}");
        }
        assert_eq!(
            group_ids(main),
            ["wk-overview", "wk-alpha", "wk-beta", "wk-solo"],
            "overview first, then the subareas largest first"
        );
        let overview = group(main, "wk-overview");
        assert_eq!(
            overview
                .matches("<span class=\"wk-tag\">Overview</span>")
                .count(),
            2
        );
        assert!(
            overview.contains("Synthetic purpose of tst-alpha-01."),
            "{overview}"
        );
        assert!(
            !overview.contains("A second sentence."),
            "a row carries the first sentence only"
        );
    }

    #[test]
    fn a_group_shows_eight_rows_and_folds_the_rest_to_titles() {
        let site = built();
        let html = page(&site, "a/tst.html");
        let alpha = group(main_of(&html), "wk-alpha");
        assert!(
            alpha.contains("<span class=\"wk-meta\">11 pages</span>"),
            "{alpha}"
        );
        let (rows, fold) = alpha.split_once("<details class=\"wk-more\">").unwrap();
        assert_eq!(rows.matches("<li>").count(), 8, "{rows}");
        assert!(
            fold.contains("<summary>Show the other 3 pages</summary>"),
            "{fold}"
        );
        assert_eq!(fold.matches("<li>").count(), 3, "{fold}");
        assert!(
            !fold.contains("wk-tag") && !fold.contains("Synthetic purpose"),
            "a folded page is a title only"
        );
        let beta = group(main_of(&html), "wk-beta");
        assert!(
            !beta.contains("<details"),
            "a group of two folds nothing: {beta}"
        );
        assert_eq!(beta.matches("<li>").count(), 2);
    }

    #[test]
    fn a_page_type_is_named_in_plain_words() {
        let site = built();
        let html = page(&site, "a/tst.html");
        let main = main_of(&html);
        assert!(group(main, "wk-beta").contains("<span class=\"wk-tag\">Decision brief</span>"));
        assert!(group(main, "wk-beta").contains("<span class=\"wk-tag\">Checklist</span>"));
        assert!(group(main, "wk-solo").contains("<span class=\"wk-tag\">Template</span>"));
    }

    #[test]
    fn a_subarea_with_no_page_has_no_group_and_a_single_page_reads_in_the_singular() {
        let site = built();
        let html = page(&site, "a/tst.html");
        let main = main_of(&html);
        assert!(
            !main.contains("wk-empty") && !main.contains("Empty"),
            "{main}"
        );
        assert!(group(main, "wk-solo").contains("<span class=\"wk-meta\">1 page</span>"));
    }

    #[test]
    fn the_page_draws_no_unbuilt_section_and_no_placeholder() {
        let site = built();
        for path in ["a/tst.html", "a/bet.html", "a/est.html"] {
            let html = page(&site, path);
            let main = main_of(&html);
            for gone in [
                "ws-section",
                "ws-unbuilt",
                "not-built",
                "Not built yet",
                "not available",
                "<details class=\"fold\"",
                "class=\"tabs\"",
            ] {
                assert!(!main.contains(gone), "{path} still has {gone}");
            }
        }
    }

    #[test]
    fn sidebar_subarea_links_carry_the_group_anchor_and_the_group_exists() {
        let site = built();
        let html = page(&site, "a/tst.html");
        // The subarea with a view links to the view's page; the others to their group.
        assert!(html.contains("href=\"../a/tst.html#wk-alpha\""), "{html}");
        assert!(html.contains("href=\"../a/tst.html#wk-solo\""), "{html}");
        assert!(html.contains("href=\"../a/bet.html\""), "{html}");
        let main = main_of(&html);
        for id in ["wk-alpha", "wk-solo"] {
            assert!(main.contains(&format!("<section class=\"wk-cat\" id=\"{id}\">")));
        }
    }

    #[test]
    fn a_view_page_is_the_same_category_over_its_one_subarea() {
        let site = built();
        let html = page(&site, "a/bet.html");
        let main = main_of(&html);
        assert!(
            main.contains("<h1 class=\"wk-h1\">Beta view</h1>"),
            "{main}"
        );
        assert!(main.contains("2 pages in 1 subarea."), "{main}");
        assert_eq!(group_ids(main), ["wk-beta"]);
        assert!(!main.contains("wk-jump"), "one group needs no jump box");
        let crumbs = &html[html.find("id=\"fb:crumbs\"").unwrap()..];
        let crumbs = &crumbs[..crumbs.find("</nav>").unwrap()];
        assert!(
            crumbs.contains(">Home</a>") && crumbs.contains(">Testing</a>"),
            "{crumbs}"
        );
        assert!(
            crumbs.contains("<span aria-current=\"page\">Beta view</span>"),
            "{crumbs}"
        );
    }

    #[test]
    fn a_scope_with_no_page_says_what_it_covers_and_nothing_more() {
        let site = built();
        let html = page(&site, "a/mna.html");
        let main = main_of(&html);
        assert!(
            main.contains("<p class=\"wk-lead\">Synthetic empty area for fixture tests.</p>"),
            "{main}"
        );
        assert!(
            !main.contains("wk-cat") && !main.contains("wk-jump"),
            "{main}"
        );
        assert!(!main.contains("No pages"), "{main}");
    }

    #[test]
    fn the_area_page_has_home_and_the_area_as_crumbs() {
        let site = built();
        let html = page(&site, "a/tst.html");
        let crumbs = &html[html.find("id=\"fb:crumbs\"").unwrap()..];
        let crumbs = &crumbs[..crumbs.find("</nav>").unwrap()];
        assert!(
            crumbs.contains("<a href=\"../index.html\">Home</a>"),
            "{crumbs}"
        );
        assert!(
            crumbs.contains("<span aria-current=\"page\">Testing</span>"),
            "{crumbs}"
        );
        assert!(!crumbs.contains("Areas"), "{crumbs}");
    }

    #[test]
    fn area_claim_kpi_shows_actual_verification_state_and_never_misstates_zero_supported() {
        let site = built();

        // `est` has 3 unchecked claims and 0 supported claims in corpus-mini.
        let est = page(&site, "a/est.html");
        let est_main = main_of(&est);
        assert!(
            !est_main.contains("Primary-source backed"),
            "area with 0 supported claims must not display Primary-source backed: {est_main}"
        );
        assert!(
            est_main.contains("<span class=\"wk-kpi-sub\">0 supported · 3 unchecked</span>"),
            "expected actual verification state in est KPI: {est_main}"
        );

        // `cmp` has 1 supported and 1 unchecked claim in corpus-mini.
        let cmp = page(&site, "a/cmp.html");
        let cmp_main = main_of(&cmp);
        assert!(
            cmp_main.contains("<span class=\"wk-kpi-sub\">1 supported · 1 unchecked</span>"),
            "expected mixed verification state in cmp KPI: {cmp_main}"
        );

        // `tst` has 0 claims.
        let tst = page(&site, "a/tst.html");
        let tst_main = main_of(&tst);
        assert!(
            !tst_main.contains("Primary-source backed"),
            "area with 0 claims must not display Primary-source backed: {tst_main}"
        );
        assert!(
            tst_main.contains("<span class=\"wk-kpi-sub\">No claims</span>"),
            "expected No claims in tst KPI: {tst_main}"
        );
    }
}
