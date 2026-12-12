//! Integration tests for the view pages `a/<code>.html` of `fieldbook_render::area`
//! (`views-and-day-n`). Every page and view added here is synthetic.

#![expect(clippy::unwrap_used, reason = "integration test helpers")]
#![expect(
    clippy::disallowed_methods,
    reason = "tests read the corpus-mini fixture"
)]

mod views {
    use std::path::Path;

    use fieldbook_core::audit::Now;
    use fieldbook_core::authz::ReadableStores;
    use fieldbook_core::check::{Host, Options, Tree, load};
    use fieldbook_core::date::CivilDate;
    use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
    use fieldbook_core::policy::EffectivePolicy;
    use fieldbook_render::csp::CSP_STATIC;
    use fieldbook_render::meta::BuildInfo;
    use fieldbook_render::site::{Site, render};

    /// A synthetic markets area with the three views of the design over it.
    const MKT: &str = "\n[[area]]\ncode = \"mkt\"\nslug = \"markets\"\nname = \"Markets\"\nsummary = \"Synthetic markets area for fixture tests\"\nsubareas = [\"company\", \"peers\", \"programs\"]\n\n[[view]]\ncode = \"CPY\"\nname = \"Company profile\"\nfilter = { area = \"mkt\", subarea = \"company\" }\n\n[[view]]\ncode = \"CPT\"\nname = \"Competitors\"\nfilter = { area = \"mkt\", subarea = \"peers\" }\n\n[[view]]\ncode = \"PGM\"\nname = \"Programs\"\nfilter = { area = \"mkt\", subarea = \"programs\" }\n";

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

    /// The `corpus-mini` fixture, with `edit` applied to `corpus.toml`.
    fn tree_with(edit: impl Fn(&str) -> String) -> Tree {
        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini/corpus");
        let toml = edit(&std::fs::read_to_string(corpus.join("corpus.toml")).unwrap());
        let mut tree = Tree::new();
        insert_all(&mut tree, &corpus, "corpus");
        tree.insert_bytes("corpus/corpus.toml", toml.into_bytes());
        tree
    }

    /// A synthetic page of `kind` in `area`/`subarea` whose rule holds `rule`.
    fn synthetic_page(
        id: &str,
        title: &str,
        area: &str,
        subarea: &str,
        kind: &str,
        stage: &str,
        rule: &str,
    ) -> String {
        format!(
            "+++\nid = \"{id}\"\ntitle = \"{title}\"\narea = \"{area}\"\nsubarea = \"{subarea}\"\ntype = \"{kind}\"\nstage = {stage}\nreadiness = \"SYNTHETIC-NOW\"\nstatus = \"draft\"\nas_of = 2026-03-01\nhandling = [\"public\"]\nterms = []\nquestions = []\nconflicts = []\nvolatility = \"V2\"\n+++\n\n## Purpose\n\nSynthetic purpose of {id}.\n\n## The rule\n\n{rule}\n\n## How it works\n\nSynthetic body.\n\n## Worked example\n\nSynthetic example.\n\n## Never confuse\n\nSynthetic distinction.\n\n## Company calibration\n\nSynthetic calibration.\n\n## Sources\n\n## Change note\n\n- NEW_KNOWLEDGE, 2026-03-01: Added synthetic page.\n"
        )
    }

    fn insert_page(tree: &mut Tree, folder: &str, id: &str, text: String) {
        tree.insert_dir(folder);
        tree.insert_bytes(format!("{folder}/{id}.md"), text.into_bytes());
    }

    /// The fixture with the synthetic markets area, its three views and four synthetic pages.
    fn mkt_tree() -> Tree {
        let mut tree = tree_with(|toml| format!("{toml}{MKT}"));
        tree.insert_dir("corpus/pages/markets");
        for [subarea, id, kind, stage, rule] in [
            [
                "peers",
                "mkt-peer-alpha",
                "reference",
                "2",
                "Synthetic peer rule [@CL-EST-0003].",
            ],
            [
                "peers",
                "mkt-peer-moves",
                "case",
                "4",
                "Synthetic case rule.",
            ],
            [
                "programs",
                "mkt-program-one",
                "concept",
                "1",
                "Synthetic program rule.",
            ],
            [
                "company",
                "mkt-company-one",
                "concept",
                "1",
                "Synthetic company rule.",
            ],
        ] {
            let title = format!("Synthetic page {id}");
            let text = synthetic_page(id, &title, "mkt", subarea, kind, stage, rule);
            insert_page(
                &mut tree,
                &format!("corpus/pages/markets/{subarea}"),
                id,
                text,
            );
        }
        tree
    }

    fn built(tree: Tree) -> Site {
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

    fn a_pages(site: &Site) -> Vec<&str> {
        site.files()
            .keys()
            .filter(|key| key.starts_with("a/"))
            .map(String::as_str)
            .collect()
    }

    #[test]
    fn one_page_per_view() {
        let site = built(tree_with(str::to_owned));
        assert_eq!(a_pages(&site), ["a/cmp.html", "a/est.html", "a/prc.html"]);
        let main = page(&site, "a/prc.html");
        assert!(main_of(&main).contains("<h1 class=\"wk-h1\">Pricing</h1>"));

        let site = built(mkt_tree());
        assert_eq!(
            a_pages(&site),
            [
                "a/cmp.html",
                "a/cpt.html",
                "a/cpy.html",
                "a/est.html",
                "a/mkt.html",
                "a/pgm.html",
                "a/prc.html"
            ]
        );
        for (path, name) in [
            ("a/cpy.html", "Company profile"),
            ("a/cpt.html", "Competitors"),
            ("a/pgm.html", "Programs"),
        ] {
            let html = page(&site, path);
            assert!(
                main_of(&html).contains(&format!("<h1 class=\"wk-h1\">{name}</h1>")),
                "{path}"
            );
            assert!(
                html.contains(&format!("<span aria-current=\"page\">{name}</span>")),
                "{path} crumbs end at the view name"
            );
        }
    }

    /// The page ids listed in the `wk-list` rows and the fold of a category page, in order.
    fn listed(main: &str) -> Vec<&str> {
        main.split("href=\"../p/")
            .skip(1)
            .map(|chunk| chunk.split(".html").next().unwrap())
            .collect()
    }

    #[test]
    fn a_view_lists_only_its_own_pages_and_the_area_lists_them_all() {
        let mut tree = tree_with(|toml| {
            toml.replace(
                "subareas = [\"pricing\"]",
                "subareas = [\"pricing\", \"other\"]",
            )
        });
        insert_page(
            &mut tree,
            "corpus/pages/estimating/other",
            "est-other-one",
            synthetic_page(
                "est-other-one",
                "Synthetic page of another subarea",
                "est",
                "other",
                "concept",
                "1",
                "Synthetic rule.",
            ),
        );
        let site = built(tree);
        let est = page(&site, "a/est.html");
        assert!(
            listed(main_of(&est)).contains(&"est-other-one"),
            "the area page lists the page of the other subarea"
        );
        let html = page(&site, "a/prc.html");
        assert!(
            !main_of(&html).contains("est-other-one"),
            "a/prc.html shows a page outside subarea pricing"
        );
        let mut ids = listed(main_of(&html));
        ids.sort_unstable();
        assert_eq!(
            ids,
            [
                "est-baseline-template",
                "est-calc-01",
                "est-rate-reference",
                "est-rate-window-brief"
            ]
        );
    }

    #[test]
    fn each_market_view_lists_the_pages_of_its_subarea() {
        let site = built(mkt_tree());
        for (path, name, present, absent) in [
            (
                "a/cpt.html",
                "Competitors",
                ["mkt-peer-alpha", "mkt-peer-moves"],
                "mkt-company-one",
            ),
            (
                "a/pgm.html",
                "Programs",
                ["mkt-program-one", "mkt-program-one"],
                "mkt-peer-alpha",
            ),
            (
                "a/cpy.html",
                "Company profile",
                ["mkt-company-one", "mkt-company-one"],
                "mkt-peer-alpha",
            ),
        ] {
            let html = page(&site, path);
            let main = main_of(&html);
            assert!(
                main.contains(&format!("<h1 class=\"wk-h1\">{name}</h1>")),
                "{path}"
            );
            for id in present {
                assert!(main.contains(&format!("{id}.html")), "{path} lists {id}");
            }
            assert!(!main.contains(absent), "{path} lists {absent}");
            assert!(
                html.contains(&format!("<span aria-current=\"page\">{name}</span>")),
                "{path} crumbs end at the view name"
            );
        }
    }

    #[test]
    fn sidebar_view_entry_links_and_is_current() {
        let site = built(tree_with(str::to_owned));
        let prc = page(&site, "a/prc.html");
        assert!(
            prc.contains("<a href=\"../a/prc.html\" aria-current=\"page\">Pricing <em>"),
            "the view entry links to its page and is current on it"
        );
        assert!(!prc.contains("data-section"));
        assert!(!prc.contains("Pricing is not available until"));

        let est = page(&site, "a/est.html");
        assert!(
            est.contains("<a href=\"../a/prc.html\">Pricing <em>"),
            "the view entry links from an area page and is not current there"
        );
        assert!(est.contains("<a href=\"../a/est.html\" aria-current=\"page\">"));
    }

    #[test]
    fn view_page_has_the_csp_meta_and_no_style_attribute() {
        let site = built(mkt_tree());
        for path in ["a/prc.html", "a/cpy.html", "a/cpt.html", "a/pgm.html"] {
            let html = page(&site, path);
            assert!(
                html.contains(&format!(
                    "http-equiv=\"Content-Security-Policy\" content=\"{CSP_STATIC}\""
                )),
                "{path} must carry the static CSP"
            );
            assert!(!html.contains("style=\""), "{path} must have no style attr");
            assert!(
                !html.contains("<script>"),
                "{path} must have no inline script"
            );
        }
    }

    #[test]
    fn filtered_views_scope_claims_and_questions_to_their_pages_and_show_actual_verification() {
        // Add a cited claim and linked open question to `mkt-program-one` (PGM view), while
        // `mkt-peer-alpha` (CPT view) cites `CL-EST-0003` and `mkt-company-one` (CPY view)
        // cites nothing and links no question.
        let mut tree = mkt_tree();
        let pgm_page = synthetic_page(
            "mkt-program-one",
            "Synthetic page mkt-program-one",
            "mkt",
            "programs",
            "concept",
            "1",
            "Synthetic program rule [@CL-EST-0001; @CL-EST-0003].",
        )
        .replace("questions = []", "questions = [\"Q-001\"]");
        insert_page(
            &mut tree,
            "corpus/pages/markets/programs",
            "mkt-program-one",
            pgm_page,
        );

        let site = built(tree);

        // PGM view over MKT: eyebrow names the view over MKT; counts its 2 cited unchecked claims
        // and 1 linked open question instead of comparing "PGM" against register `area`.
        let pgm = page(&site, "a/pgm.html");
        let pgm_main = main_of(&pgm);
        assert!(
            pgm_main.contains("<div class=\"wk-eyebrow\">PGM · VIEW OVER MKT</div>"),
            "filtered view eyebrow must name its target area: {pgm_main}"
        );
        assert!(
            !pgm_main.contains("Primary-source backed"),
            "filtered view with 0 supported claims must not claim Primary-source backed: {pgm_main}"
        );
        assert!(
            pgm_main.contains("<span class=\"wk-kpi-lbl\">Cited claims</span>")
                && pgm_main.contains("<strong class=\"wk-kpi-val\">2</strong>")
                && pgm_main.contains("<span class=\"wk-kpi-sub\">0 supported · 2 unchecked</span>"),
            "PGM must report its 2 cited unchecked claims: {pgm_main}"
        );
        assert!(
            pgm_main.contains("<span>Claims cited in this view</span>"),
            "PGM coverage footer must explicitly scope coverage to the view: {pgm_main}"
        );
        assert!(
            pgm_main.contains("<span class=\"wk-kpi-lbl\">Linked questions</span>")
                && pgm_main.contains("<strong class=\"wk-kpi-val\">1</strong>")
                && pgm_main.contains("<span class=\"wk-kpi-sub\">Linked in this view</span>"),
            "PGM must report its 1 linked open question: {pgm_main}"
        );

        // CPT view over MKT cites 1 unchecked claim (`CL-EST-0003`) and 0 questions.
        let cpt = page(&site, "a/cpt.html");
        let cpt_main = main_of(&cpt);
        assert!(
            cpt_main.contains("<div class=\"wk-eyebrow\">CPT · VIEW OVER MKT</div>"),
            "{cpt_main}"
        );
        assert!(
            cpt_main.contains("<span class=\"wk-kpi-sub\">0 supported · 1 unchecked</span>"),
            "CPT must report its 1 cited unchecked claim: {cpt_main}"
        );

        // CPY view over MKT cites 0 claims and links 0 questions: must state so plainly without
        // claiming "Primary-source backed" and without rendering an empty coverage bar.
        let cpy = page(&site, "a/cpy.html");
        let cpy_main = main_of(&cpy);
        assert!(!cpy_main.contains("Primary-source backed"), "{cpy_main}");
        assert!(
            cpy_main.contains("<span class=\"wk-kpi-sub\">No claims cited in view</span>"),
            "{cpy_main}"
        );
        assert!(
            !cpy_main.contains("wk-viz-foot"),
            "view with 0 cited claims must omit coverage footer: {cpy_main}"
        );

        // Home and subject-area pages report register counts honestly as "Registered claims"
        // (not "Cited claims"), while filtered views keep "Cited claims".
        let home = page(&site, "index.html");
        assert!(
            home.contains("<span class=\"wk-kpi-lbl\">Registered claims</span>")
                && !home.contains("<span class=\"wk-kpi-lbl\">Cited claims</span>"),
            "home KPI must label register counts as Registered claims: {home}"
        );
        let est = page(&site, "a/est.html");
        assert!(
            est.contains("<span class=\"wk-kpi-lbl\">Registered claims</span>")
                && !est.contains("<span class=\"wk-kpi-lbl\">Cited claims</span>"),
            "area KPI must label area register counts as Registered claims: {est}"
        );
    }

    #[test]
    fn home_primary_sources_kpi_counts_primary_evidence_only() {
        let mut tree = mkt_tree();
        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini/corpus");
        let orig = std::fs::read_to_string(corpus.join("registers/sources.csv"))
            .expect("read fixture sources.csv");
        let mut lines = orig.lines();
        let header = lines.next().expect("header");
        let first_row = lines.next().expect("first source row");
        // Keep one primary_evidence row and add one accepted_interpretation row.
        let non_primary = first_row.replacen("S-0001", "S-9001", 1).replacen(
            "primary_evidence",
            "accepted_interpretation",
            1,
        );
        let updated = format!("{header}\n{first_row}\n{non_primary}\n");
        tree.insert_bytes("corpus/registers/sources.csv", updated.into_bytes());

        let site = built(tree);
        let home = page(&site, "index.html");
        assert!(
            home.contains("<span class=\"wk-kpi-lbl\">Primary sources</span>")
                && home.contains("<strong class=\"wk-kpi-val\">1</strong>")
                && home.contains("<span class=\"wk-kpi-sub\">Plus 1 non-primary source</span>"),
            "home Primary sources KPI must count primary_evidence rows only and note non-primary sources: {home}"
        );
    }
}
