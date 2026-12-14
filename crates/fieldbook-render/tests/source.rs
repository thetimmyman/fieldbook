//! Integration tests for `fieldbook_render::source` and `fieldbook_render::cite` (`build-source-pages`).

#![expect(clippy::unwrap_used, reason = "integration test helpers")]

mod source {
    use std::collections::BTreeSet;

    use fieldbook_core::audit::{Now, Sha256};
    use fieldbook_core::authz::ReadableStores;
    use fieldbook_core::check::{Code, Host, Model, Options, Tree, load};
    use fieldbook_core::date::CivilDate;
    use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
    use fieldbook_core::ids::VersionId;
    use fieldbook_core::policy::EffectivePolicy;
    use fieldbook_render::cite::{OriginalAvailability, first_pdf_page, located_original_href};
    use fieldbook_render::csp::CSP_STATIC;
    use fieldbook_render::links::{render_version_chip, source_version_href};
    use fieldbook_render::lint::{OriginalNames, lint};
    use fieldbook_render::meta::BuildInfo;
    use fieldbook_render::site::{self, PlannedPaths, Site};
    use fieldbook_render::source::{
        held_versions, original_names, page_path, page_versions, shipped_name, shipped_originals,
    };

    const CORPUS_TOML: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/corpus.toml");
    const ASSISTANT_MD: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/ASSISTANT.md");
    const CHANGES_MD: &str = include_str!("../../../tests/fixtures/corpus-mini/corpus/changes.md");
    const SOURCES_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/sources.csv");
    const CLAIMS_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/claims.csv");
    const QUESTIONS_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/questions.csv");
    const CONFLICTS_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/conflicts.csv");
    const GLOSSARY_CSV: &str =
        include_str!("../../../tests/fixtures/corpus-mini/corpus/registers/glossary.csv");
    const S_0002_V2_TXT: &[u8] =
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0002-v2.txt");
    const S_0001_V1_TXT: &[u8] =
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0001-v1.txt");
    const S_0001_V1_EXTRACTION_TOML: &str = include_str!(
        "../../../tests/fixtures/corpus-mini/corpus/sources/text/S-0001-v1/extraction.toml"
    );
    const S_0001_V1_P0001_TXT: &[u8] = include_bytes!(
        "../../../tests/fixtures/corpus-mini/corpus/sources/text/S-0001-v1/p0001.txt"
    );
    const CMP_SYSTEM_REVIEW_MD: &str = include_str!(
        "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-system-review.md"
    );

    const PDF_BYTES: &[u8] = b"%PDF-1.4\nsynthetic original, made up for tests\n";
    const HTML_BYTES: &[u8] = b"<html><body>synthetic original, made up for tests</body></html>\n";

    /// One synthetic source-version row of the sources register (28 columns).
    fn row(
        id: &str,
        version: u32,
        location: &str,
        sha256: &str,
        lifecycle: &str,
        supersedes: &str,
        note: &str,
    ) -> String {
        format!(
            "S-{id},{version},synthetic-{id},\"Synthetic Source {id} v{version}, made up for tests\",Synthetic Board,primary_law,primary_evidence,A,\"Synthetic, no restrictions\",,,{location},{sha256},2026-01-01,,2026-02-01,2026-02-01,{lifecycle},{supersedes},V2,public,{note},Synthetic test,,,,,\n"
        )
    }

    fn sha(bytes: &[u8]) -> String {
        Sha256::digest(bytes).as_str().to_owned()
    }

    /// The fixture tree with `extra_rows` appended to the sources register and `extra_files`
    /// stored under `corpus/sources/public/`.
    fn tree_with(extra_rows: &str, extra_files: &[(&str, &[u8])]) -> Tree {
        tree_full(extra_rows, extra_files, CLAIMS_CSV, CMP_SYSTEM_REVIEW_MD)
    }

    fn tree_with_extraction(
        extra_rows: &str,
        extra_files: &[(&str, &[u8])],
        extraction_toml: &str,
        p0001_bytes: &[u8],
    ) -> Tree {
        let mut tree = tree_with(extra_rows, extra_files);
        for dir in ["corpus/sources/text", "corpus/sources/text/S-0001-v1"] {
            tree.insert_dir(dir);
        }
        tree.insert_bytes(
            "corpus/sources/text/S-0001-v1/extraction.toml",
            extraction_toml.as_bytes(),
        );
        tree.insert_bytes("corpus/sources/text/S-0001-v1/p0001.txt", p0001_bytes);
        tree
    }

    /// Like [`tree_with`], with the claims register and the one reader page replaced.
    fn tree_full(
        extra_rows: &str,
        extra_files: &[(&str, &[u8])],
        claims_csv: &str,
        page_md: &str,
    ) -> Tree {
        let mut tree = Tree::new();
        for dir in [
            "corpus",
            "corpus/eval",
            "corpus/registers",
            "corpus/sources",
            "corpus/sources/public",
            "corpus/pages",
            "corpus/pages/compliance",
            "corpus/pages/compliance/business-systems",
        ] {
            tree.insert_dir(dir);
        }
        tree.insert_bytes("corpus/corpus.toml", CORPUS_TOML.as_bytes());
        tree.insert_bytes("corpus/ASSISTANT.md", ASSISTANT_MD.as_bytes());
        tree.insert_bytes("corpus/changes.md", CHANGES_MD.as_bytes());
        tree.insert_bytes(
            "corpus/registers/sources.csv",
            format!("{SOURCES_CSV}{extra_rows}").as_bytes(),
        );
        tree.insert_bytes("corpus/registers/claims.csv", claims_csv.as_bytes());
        tree.insert_bytes("corpus/registers/questions.csv", QUESTIONS_CSV.as_bytes());
        tree.insert_bytes("corpus/registers/conflicts.csv", CONFLICTS_CSV.as_bytes());
        tree.insert_bytes("corpus/registers/glossary.csv", GLOSSARY_CSV.as_bytes());
        tree.insert_bytes("corpus/sources/public/S-0002-v2.txt", S_0002_V2_TXT);
        tree.insert_bytes("corpus/sources/public/S-0001-v1.txt", S_0001_V1_TXT);
        tree.insert_bytes(
            "corpus/pages/compliance/business-systems/cmp-system-review.md",
            page_md.as_bytes(),
        );
        for (name, bytes) in extra_files {
            tree.insert_bytes(format!("corpus/sources/public/{name}"), *bytes);
        }
        tree
    }

    fn load_view(tree: Tree) -> (Model, LabelledView) {
        let today = CivilDate::parse("2026-03-01").unwrap();
        let (model, report) = load(&Host::new(tree, today), &Options::new(false));
        assert!(
            report.is_ok(),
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
        (model, view)
    }

    fn render_site(view: &LabelledView) -> Site {
        site::render(view, &BuildInfo::default()).unwrap()
    }

    fn page_text(site: &Site, vid: &str) -> String {
        let bytes = site
            .files()
            .get(&page_path(vid))
            .unwrap_or_else(|| panic!("no page for {vid}"));
        String::from_utf8(bytes.clone()).unwrap()
    }

    fn s_pages(site: &Site) -> Vec<String> {
        site.files()
            .keys()
            .filter(|k| k.starts_with("s/"))
            .cloned()
            .collect()
    }

    #[test]
    fn one_page_per_version() {
        let (_model, view) = load_view(tree_with("", &[]));
        let site = render_site(&view);
        let mut expected: Vec<String> = view
            .sources()
            .iter()
            .map(|s| format!("s/{}-v{}.html", s.value.source_id, s.value.version))
            .collect();
        expected.sort();
        assert_eq!(expected.len(), 4, "the fixture has four version rows");
        assert_eq!(s_pages(&site), expected);
        let planned = site::planned_paths(&view);
        for path in &expected {
            assert!(planned.contains(path), "{path} must be planned");
        }
    }

    #[test]
    fn renderable_original_ships_as_txt() {
        for ext in [
            "html",
            "htm",
            "svg",
            "xhtml",
            "HTML",
            "Svg",
            "x.html",
            "foo.bar.svg",
            "tar.XHTML",
        ] {
            assert_eq!(
                shipped_name("S-0042-v2", ext),
                format!("S-0042-v2.{ext}.txt"),
                "the .{ext} case must gain .txt"
            );
        }
        for ext in ["pdf", "txt", "csv", "xlsx", "tar.gz", "html.bak", "x.pdf"] {
            assert_eq!(
                shipped_name("S-0042-v2", ext),
                format!("S-0042-v2.{ext}"),
                "the .{ext} case must keep its name"
            );
        }

        let rows = row(
            "0004",
            1,
            "S-0004-v1.html",
            &sha(HTML_BYTES),
            "active",
            "",
            "",
        ) + &row(
            "0005",
            1,
            "S-0005-v1.pdf",
            &sha(PDF_BYTES),
            "active",
            "",
            "",
        );
        let (_model, view) = load_view(tree_with(
            &rows,
            &[("S-0004-v1.html", HTML_BYTES), ("S-0005-v1.pdf", PDF_BYTES)],
        ));
        let names = original_names(&view);
        assert!(names.0.contains("S-0004-v1.html.txt"));
        assert!(names.0.contains("S-0005-v1.pdf"));
        assert!(names.0.contains("S-0002-v2.txt"));
        assert!(names.0.contains("S-0001-v1.txt"));
        assert_eq!(names.0.len(), 4);

        let site = render_site(&view);
        assert!(page_text(&site, "S-0004-v1").contains("../../originals/S-0004-v1.html.txt"));
        assert!(page_text(&site, "S-0005-v1").contains("../../originals/S-0005-v1.pdf"));
        let diags = lint(&site, &names);
        assert!(diags.is_empty(), "no lint finding expected: {diags:?}");
    }

    #[test]
    fn metadata_only_has_no_link() {
        let (_model, view) = load_view(tree_with("", &[]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0003-v1");
        assert!(
            !html.contains("originals/"),
            "a metadata-only page must not link an original"
        );
        assert!(html.contains("Metadata only"), "the lock chip must show");
        assert!(html.contains("class=\"ic\""), "the lock icon must show");
        assert!(
            shipped_originals(&view)
                .iter()
                .all(|o| o.version_id() != "S-0003-v1"),
            "a metadata-only version ships no original"
        );
    }

    #[test]
    fn superseded_version_links_forward() {
        let (_model, view) = load_view(tree_with("", &[]));
        let site = render_site(&view);
        let old = page_text(&site, "S-0002-v1");
        assert!(old.contains("class=\"banner warn\""));
        assert!(
            old.contains("href=\"S-0002-v2.html\""),
            "the stale page must link to the version that supersedes it:\n{old}"
        );
        let current = page_text(&site, "S-0002-v2");
        assert!(
            !current.contains("class=\"banner warn\""),
            "the current version carries no stale banner"
        );
    }

    #[test]
    fn missing_parts_leave_no_placeholder() {
        let (_model, view) = load_view(tree_with("", &[]));
        let site = render_site(&view);
        for vid in ["S-0002-v2", "S-0002-v1", "S-0003-v1", "S-0001-v1"] {
            let html = page_text(&site, vid);
            assert!(!html.contains("class=\"unavailable\""), "{vid}");
            assert!(!html.contains("not available"), "{vid}");
        }
        // A metadata-only version stores no bytes, so nothing can be extracted: its banner
        // stands in for the excerpt and the locator view (HANDOFF sections 5 and 11).
        for vid in ["S-0002-v1", "S-0003-v1"] {
            assert!(page_text(&site, vid).contains("Metadata only."), "{vid}");
        }
    }
    #[test]
    fn every_page_has_the_csp_meta_and_no_style_attribute() {
        let (_model, view) = load_view(tree_with("", &[]));
        let site = render_site(&view);
        let pages = s_pages(&site);
        assert!(!pages.is_empty());
        for path in pages {
            let html = String::from_utf8(site.files()[&path].clone()).unwrap();
            assert_eq!(
                html.matches("http-equiv=\"Content-Security-Policy\"")
                    .count(),
                1,
                "{path} must have one CSP meta"
            );
            assert!(html.contains(CSP_STATIC), "{path}");
            assert!(
                !html.contains("style=\""),
                "{path} must have no style attribute"
            );
        }
    }

    #[test]
    fn held_version_has_no_page() {
        // A source with an active version 1 and a held version 2 that supersedes it, and a
        // source whose only version is held.
        let rows = row(
            "0004",
            1,
            "metadata-only: made up for tests",
            &sha(b"a"),
            "active",
            "",
            "",
        ) + &row(
            "0004",
            2,
            "metadata-only: made up for tests",
            &sha(b"b"),
            "quarantined",
            "S-0004-v1",
            "Held for test.",
        ) + &row(
            "0005",
            1,
            "metadata-only: made up for tests",
            &sha(b"c"),
            "quarantined",
            "",
            "Wholly held for test.",
        );
        let (_model, view) = load_view(tree_with(&rows, &[]));
        let held: Vec<String> = held_versions(&view)
            .iter()
            .map(|v| v.as_str().to_owned())
            .collect();
        assert_eq!(held, ["S-0004-v2", "S-0005-v1"]);
        let pages: Vec<String> = page_versions(&view)
            .iter()
            .map(|v| v.as_str().to_owned())
            .collect();
        assert!(pages.contains(&"S-0004-v1".to_owned()));
        assert!(!pages.contains(&"S-0004-v2".to_owned()));
        assert!(!pages.contains(&"S-0005-v1".to_owned()));

        let planned = site::planned_paths(&view);
        assert!(planned.contains("s/S-0004-v1.html"));
        assert!(!planned.contains("s/S-0004-v2.html"));
        assert!(!planned.contains("s/S-0005-v1.html"));

        let site = render_site(&view);
        assert!(site.files().contains_key("s/S-0004-v1.html"));
        assert!(!site.files().contains_key("s/S-0004-v2.html"));
        assert!(!site.files().contains_key("s/S-0005-v1.html"));
        for path in s_pages(&site) {
            let html = String::from_utf8(site.files()[&path].clone()).unwrap();
            assert!(
                !html.contains("S-0004-v2.html") && !html.contains("S-0005-v1.html"),
                "{path} must not link a held version"
            );
        }
        let active = page_text(&site, "S-0004-v1");
        assert!(
            !active.contains("href=\"S-0004-v2.html\""),
            "the active version must not link forward to the held one"
        );
        let diags = lint(&site, &original_names(&view));
        assert!(diags.is_empty(), "no link may dangle: {diags:?}");
        assert!(diags.iter().all(|d| d.code != Code::Fb0603));
    }

    #[test]
    fn version_links_point_at_s_pages_once_planned() {
        let (_model, view) = load_view(tree_with("", &[]));
        let vid = VersionId::parse("S-0002-v2").unwrap();
        let row = view
            .sources()
            .iter()
            .find(|s| s.value.source_id.as_str() == "S-0002" && s.value.version == 2)
            .map(|s| &s.value);
        assert!(row.is_some());

        let with_page = PlannedPaths::of(&["sources.html", "s/S-0002-v2.html"]);
        assert_eq!(
            source_version_href("claims.html", &vid, row, &with_page),
            Some("s/S-0002-v2.html".to_owned())
        );
        assert_eq!(
            source_version_href("s/S-0001-v1.html", &vid, row, &with_page),
            Some("S-0002-v2.html".to_owned())
        );
        let chip = render_version_chip("claims.html", &vid, row, &with_page);
        assert!(chip.contains("href=\"s/S-0002-v2.html\""), "{chip}");

        let without_page = PlannedPaths::of(&["sources.html"]);
        assert_eq!(
            source_version_href("claims.html", &vid, row, &without_page),
            Some("sources.html#S-0002-v2".to_owned())
        );
        let chip = render_version_chip("claims.html", &vid, row, &without_page);
        assert!(chip.contains("href=\"sources.html#S-0002-v2\""), "{chip}");
    }

    fn site_with_original_link(target: &str) -> Site {
        let mut site = Site::new();
        site.insert(
            "s/S-0001-v1.html",
            format!(
                "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"{CSP_STATIC}\">\n<title>Fieldbook</title>\n<link rel=\"stylesheet\" href=\"../assets/app.css\">\n</head>\n<body>\n<main><a href=\"{target}\">Original</a></main>\n</body>\n</html>\n"
            )
            .into_bytes(),
        );
        site.insert("assets/app.css", b"body { color: var(--ink); }\n".to_vec());
        site
    }

    #[test]
    fn a_renderable_original_link_resolves_to_its_txt_name() {
        let site = site_with_original_link("../../originals/S-0001-v1.html.txt");
        let shipped = OriginalNames(BTreeSet::from([shipped_name("S-0001-v1", "html")]));
        let diags = lint(&site, &shipped);
        assert!(diags.is_empty(), "the .txt name resolves: {diags:?}");

        let unrenamed = OriginalNames(BTreeSet::from(["S-0001-v1.html".to_owned()]));
        let diags = lint(&site, &unrenamed);
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].code, Code::Fb0603);
    }

    #[test]
    fn a_page_range_or_page_of_a_shipped_pdf_links_to_its_first_page() {
        let avail = OriginalAvailability::empty()
            .with("S-0005-v1", "S-0005-v1.pdf")
            .with("S-0006-v1", "S-0006-v1.html.txt");
        assert_eq!(first_pdf_page("p. 14"), Some(14));
        assert_eq!(first_pdf_page("pp. 14-15"), Some(14));
        assert_eq!(first_pdf_page("sec. 1"), None);
        assert_eq!(first_pdf_page("sheet Rates!B2:D9"), None);
        assert_eq!(first_pdf_page("rec 48213"), None);

        assert_eq!(
            located_original_href("p/x.html", "S-0005-v1", Some("p. 14"), &avail),
            Some("../../originals/S-0005-v1.pdf#page=14".to_owned())
        );
        assert_eq!(
            located_original_href("s/S-0001-v1.html", "S-0005-v1", Some("pp. 14-15"), &avail),
            Some("../../originals/S-0005-v1.pdf#page=14".to_owned())
        );
        assert_eq!(
            located_original_href("p/x.html", "S-0005-v1", Some("sec. 1"), &avail),
            None
        );
        assert_eq!(
            located_original_href("p/x.html", "S-0005-v1", None, &avail),
            None
        );
        assert_eq!(
            located_original_href("p/x.html", "S-0006-v1", Some("p. 14"), &avail),
            None,
            "only a PDF original takes a page anchor"
        );
        assert_eq!(
            located_original_href("p/x.html", "S-0007-v1", Some("p. 14"), &avail),
            None,
            "a version with no shipped original keeps its source page"
        );
    }

    #[test]
    fn shipped_availability_follows_the_selection() {
        let rows = row(
            "0004",
            1,
            "S-0004-v1.pdf",
            &sha(PDF_BYTES),
            "active",
            "",
            "",
        ) + &row(
            "0005",
            1,
            "S-0005-v1.pdf",
            &sha(PDF_BYTES),
            "quarantined",
            "",
            "Held for test.",
        );
        let (_model, view) = load_view(tree_with(
            &rows,
            &[("S-0004-v1.pdf", PDF_BYTES), ("S-0005-v1.pdf", PDF_BYTES)],
        ));
        let avail = OriginalAvailability::from_view(&view);
        assert_eq!(avail.shipped_name("S-0004-v1"), Some("S-0004-v1.pdf"));
        assert_eq!(
            avail.shipped_name("S-0005-v1"),
            None,
            "a held original ships nothing"
        );
        assert_eq!(
            avail.shipped_name("S-0003-v1"),
            None,
            "metadata-only ships nothing"
        );
        assert!(!avail.is_empty());
        assert!(OriginalAvailability::empty().is_empty());
    }

    #[test]
    fn a_double_extension_original_still_ships_as_text() {
        let bytes: &[u8] = b"<!doctype html><script>alert(1)</script> synthetic\n";
        let rows = row(
            "0004",
            1,
            "S-0004-v1.foo.html",
            &sha(bytes),
            "active",
            "",
            "",
        );
        let (_model, view) = load_view(tree_with(&rows, &[("S-0004-v1.foo.html", bytes)]));
        let names = original_names(&view);
        assert!(
            names.0.contains("S-0004-v1.foo.html.txt"),
            "the last extension decides: {names:?}"
        );
        assert!(!names.0.contains("S-0004-v1.foo.html"));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(html.contains("../../originals/S-0004-v1.foo.html.txt"));
        assert!(!html.contains("originals/S-0004-v1.foo.html\""));
        assert!(lint(&site, &names).is_empty());
    }

    #[test]
    fn a_list_in_supersedes_uses_the_register_separator() {
        let rows = row(
            "0004",
            1,
            "metadata-only: made up for tests",
            &sha(b"a"),
            "active",
            "S-0001-v1|S-0003-v1",
            "",
        );
        let (_model, view) = load_view(tree_with(&rows, &[]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(html.contains("<dt>supersedes</dt>"), "{html}");
        assert!(html.contains("href=\"S-0001-v1.html\""));
        assert!(html.contains("href=\"S-0003-v1.html\""));
    }

    #[test]
    fn the_original_panel_names_the_locators_that_cite_it() {
        let rows = row(
            "0005",
            1,
            "S-0005-v1.pdf",
            &sha(PDF_BYTES),
            "active",
            "",
            "",
        );
        let page = CMP_SYSTEM_REVIEW_MD.replace(
            "[@CL-CMP-0001]",
            "[@CL-CMP-0001] [@S-0005-v1, p. 14] [@S-0005-v1, sec. 2]",
        );
        let (_model, view) = load_view(tree_full(
            &rows,
            &[("S-0005-v1.pdf", PDF_BYTES)],
            CLAIMS_CSV,
            &page,
        ));
        let site = render_site(&view);
        let html = page_text(&site, "S-0005-v1");
        let panel_start = html.find("src-original-line").unwrap();
        let panel = &html[panel_start..panel_start + 600];
        assert!(
            panel.contains("href=\"../../originals/S-0005-v1.pdf\""),
            "{panel}"
        );
        assert!(
            panel.contains(
                "<a class=\"loc\" href=\"../../originals/S-0005-v1.pdf#page=14\">p. 14</a>"
            ),
            "{panel}"
        );
        assert!(
            panel.contains("<span class=\"loc\">sec. 2</span>"),
            "{panel}"
        );

        // The citing page row repeats the locator beside its page chip.
        let pages = &html[html.find("src-pages").unwrap()..];
        assert!(pages.contains("p. 14"), "{pages}");
        assert!(pages.contains("sec. 2"), "{pages}");

        // The source of S-0002-v2 shows the locators of the claims that cite it.
        let v2 = page_text(&site, "S-0002-v2");
        let v2_panel = &v2[v2.find("src-original-line").unwrap()..];
        assert!(v2_panel.contains("sec. 3") && v2_panel.contains("sec. 4"));
    }

    #[test]
    fn a_cited_claim_row_carries_the_answer_metadata() {
        let claims: String = CLAIMS_CSV
            .lines()
            .map(|line| {
                if line.starts_with("CL-EST-0003,") {
                    let mut cells: Vec<&str> = line.split(',').collect();
                    cells[12] = "primary_source_supported";
                    cells[19] = "2026-01-15";
                    cells[28] = "2026-02-02";
                    cells[29] = "owner";
                    cells.join(",")
                } else {
                    line.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        let (_model, view) = load_view(tree_full("", &[], &claims, CMP_SYSTEM_REVIEW_MD));
        let site = render_site(&view);
        let html = page_text(&site, "S-0002-v2");
        let meta = |claim: &str| -> String {
            let at = html
                .find(&format!("#{claim}"))
                .unwrap_or_else(|| panic!("{claim}"));
            let rest = &html[at..];
            let start = rest.find("class=\"ans-meta\"").unwrap();
            let end = rest[start..].find("</div>").unwrap();
            rest[start..start + end].to_owned()
        };
        let verified = meta("CL-EST-0003");
        assert!(verified.contains("S-0002-v2"), "citation chip: {verified}");
        assert!(verified.contains("sec. 4"), "{verified}");
        assert!(verified.contains("Effective 2026-01-15"), "{verified}");
        assert!(
            verified.contains("Verified <time datetime=\"2026-02-02\">2026-02-02</time> · owner"),
            "the date alone is the datetime, the role stays outside it: {verified}"
        );
        let unverified = meta("CL-EST-0002");
        assert!(unverified.contains("No effective date"), "{unverified}");
        assert!(unverified.contains("Unchecked"), "{unverified}");
        assert!(!unverified.contains("Never verified"), "{unverified}");

        let css = include_str!("../assets/app.css");
        assert!(css.contains(".ans-meta {"), "the row class needs a rule");
    }

    #[test]
    fn anchors_and_marks_on_s_page() {
        let tree = tree_with_extraction("", &[], S_0001_V1_EXTRACTION_TOML, S_0001_V1_P0001_TXT);
        let (_model, view) = load_view(tree);
        let site = render_site(&view);

        let html = page_text(&site, "S-0001-v1");
        assert!(html.contains("id=\"sec-1\""), "must contain id=sec-1");
        assert!(html.contains("id=\"sec-2\""), "must contain id=sec-2");
        assert!(
            html.contains("<mark>Synthetic compliance reviews occur every 30 days.</mark>"),
            "must contain marked passage"
        );
        assert!(
            html.contains("<blockquote class=\"excerpt\">"),
            "must contain excerpt blockquote"
        );
        assert!(
            html.contains("<blockquote class=\"excerpt\"><mark>Synthetic compliance reviews occur every 30 days.</mark></blockquote>"),
            "must contain excerpt with passage"
        );
        assert!(!html.contains("style=\""), "must not contain style=");
        assert!(
            html.contains("class=\"locator-view\""),
            "must contain class=locator-view"
        );

        let s0002_html = page_text(&site, "S-0002-v2");
        assert!(!s0002_html.contains("not available"), "no placeholder");

        // Second tree: page text containing markup is escaped
        let script_p0001 = b"Section 1: <script>x</script> Synthetic compliance reviews occur every 30 days.\nSection 2: Synthetic withholding threshold is 5 percent.\n";
        let script_sha = fieldbook_core::hash::sha256_hex(script_p0001);
        let script_toml = S_0001_V1_EXTRACTION_TOML.replace(
            "p0001 = \"0fba4a465337f7383e693c1348ff428c4ce68dbfc6f6a3b5b64014d35d0eb73d\"",
            &format!("p0001 = \"{script_sha}\""),
        );
        let tree2 = tree_with_extraction("", &[], &script_toml, script_p0001);
        let (_model2, view2) = load_view(tree2);
        let site2 = render_site(&view2);
        let html2 = page_text(&site2, "S-0001-v1");
        assert!(html2.contains("&lt;script&gt;"), "must escape script tag");
        assert!(
            !html2.contains("<script>x"),
            "must not contain raw script tag"
        );
    }

    #[test]
    fn ecfr_location_is_a_link() {
        let loc_url = "https://www.ecfr.gov/api/renderer/v1/content/enhanced/2026-10-27/title-48?chapter=1&part=31";
        let rows = row("0004", 1, loc_url, &sha(HTML_BYTES), "active", "", "");
        let (_model, view) = load_view(tree_with(&rows, &[("S-0004-v1.html", HTML_BYTES)]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        let escaped_url = "https://www.ecfr.gov/api/renderer/v1/content/enhanced/2026-10-27/title-48?chapter=1&amp;part=31";
        // The template escapes the attribute value itself (`&` becomes `&#38;`).
        let href_url = "https://www.ecfr.gov/api/renderer/v1/content/enhanced/2026-10-27/title-48?chapter=1&#38;part=31";
        assert!(
            html.contains(&format!(
                "<dt>location</dt>\n        <dd class=\"mono\"><a class=\"ext-link\" href=\"{href_url}\" target=\"_blank\" rel=\"noopener noreferrer\">{escaped_url}<span class=\"sr-only\">, official publisher, opens in a new tab</span><svg class=\"ic\""
            )),
            "eCFR location must render as an ext-link in the register row:\n{html}"
        );
        let diags = lint(&site, &original_names(&view));
        assert!(
            diags.is_empty(),
            "listed publisher link on s/ must pass lint: {diags:?}"
        );
    }

    #[test]
    fn ecfr_section_locator_links_to_its_section() {
        let loc_url = "https://www.ecfr.gov/api/renderer/v1/content/enhanced/2026-10-27/title-48?chapter=1&part=31";
        let rows = row("0004", 1, loc_url, &sha(PDF_BYTES), "active", "", "");
        let page = CMP_SYSTEM_REVIEW_MD.replace(
            "[@CL-CMP-0001]",
            "[@CL-CMP-0001] [@S-0004-v1, § 31.205-1] [@S-0004-v1, sec. 31.205-6] [@S-0004-v1, p. 14]",
        );
        let (_model, view) = load_view(tree_full(
            &rows,
            &[("S-0004-v1.pdf", PDF_BYTES)],
            CLAIMS_CSV,
            &page,
        ));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        let panel_start = html.find("src-original-line").unwrap();
        let panel_end = html[panel_start..].find("</p>").unwrap() + panel_start;
        let panel = &html[panel_start..panel_end];
        assert!(
            panel.contains(
                "<span class=\"loc\">§ 31.205-1</span> <a class=\"ext-link\" href=\"https://www.ecfr.gov/on/2026-10-27/title-48/section-31.205-1\" target=\"_blank\" rel=\"noopener noreferrer\">ecfr.gov<span class=\"sr-only\">, § 31.205-1 at the official publisher, opens in a new tab</span><svg class=\"ic\""
            ),
            "§ locator must keep its span and have an ecfr.gov section link beside it:\n{panel}"
        );
        assert!(
            panel.contains(
                "<span class=\"loc\">sec. 31.205-6</span> <a class=\"ext-link\" href=\"https://www.ecfr.gov/on/2026-10-27/title-48/section-31.205-6\" target=\"_blank\" rel=\"noopener noreferrer\">ecfr.gov<span class=\"sr-only\">, sec. 31.205-6 at the official publisher, opens in a new tab</span><svg class=\"ic\""
            ),
            "sec. locator must keep its span and have an ecfr.gov section link beside it:\n{panel}"
        );
        assert!(
            panel.contains(
                "<a class=\"loc\" href=\"../../originals/S-0004-v1.pdf#page=14\">p. 14</a>"
            ),
            "page locator must link to the shipped PDF page only:\n{panel}"
        );
        assert!(
            !panel.contains("p. 14 at the official publisher"),
            "page locator must not get a publisher link:\n{panel}"
        );
        let diags = lint(&site, &original_names(&view));
        assert!(
            diags.is_empty(),
            "section links on s/ must pass lint: {diags:?}"
        );
    }

    #[test]
    fn ecfr_section_link_follows_the_location_shape() {
        let cases = [
            (
                "https://www.ecfr.gov/current/title-48/chapter-1/part-31",
                Some("https://www.ecfr.gov/current/title-48/section-31.205-1"),
            ),
            (
                "https://www.ecfr.gov/api/versioner/v1/full/2026-10-27/title-48.xml?part=31",
                None,
            ),
        ];
        for (loc_url, expected) in cases {
            let rows = row("0004", 1, loc_url, &sha(PDF_BYTES), "active", "", "");
            let page = CMP_SYSTEM_REVIEW_MD
                .replace("[@CL-CMP-0001]", "[@CL-CMP-0001] [@S-0004-v1, § 31.205-1]");
            let (_model, view) = load_view(tree_full(
                &rows,
                &[("S-0004-v1.pdf", PDF_BYTES)],
                CLAIMS_CSV,
                &page,
            ));
            let site = render_site(&view);
            let html = page_text(&site, "S-0004-v1");
            let panel_start = html.find("src-original-line").unwrap();
            let panel_end = html[panel_start..].find("</p>").unwrap() + panel_start;
            let panel = &html[panel_start..panel_end];
            match expected {
                Some(href) => assert!(
                    panel.contains(&format!("<a class=\"ext-link\" href=\"{href}\"")),
                    "`{loc_url}` must link to `{href}`:\n{panel}"
                ),
                None => assert!(
                    !panel.contains("class=\"ext-link\""),
                    "`{loc_url}` must give no section link:\n{panel}"
                ),
            }
        }
    }

    #[test]
    fn publisher_url_refuses_userinfo_port_and_uppercase_scheme() {
        assert!(fieldbook_render::source::is_listed_publisher_url(
            "https://www.ecfr.gov/current/title-48"
        ));
        for url in [
            "https://user@www.ecfr.gov/current/title-48",
            "https://user:pw@www.ecfr.gov/current/title-48",
            "https://www.ecfr.gov:8443/current/title-48",
            "HTTPS://www.ecfr.gov/current/title-48",
            "http://www.ecfr.gov/current/title-48",
        ] {
            assert!(
                !fieldbook_render::source::is_listed_publisher_url(url),
                "`{url}` must not count as a listed publisher link"
            );
        }
    }

    #[test]
    fn http_location_stays_text() {
        let loc_url = "http://www.ecfr.gov/current/title-48/part-31";
        let rows = row("0004", 1, loc_url, &sha(HTML_BYTES), "active", "", "");
        let (_model, view) = load_view(tree_with(&rows, &[("S-0004-v1.html", HTML_BYTES)]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(
            html.contains(&format!(
                "<dt>location</dt>\n        <dd class=\"mono\">{loc_url}</dd>"
            )),
            "http: location must stay plain text:\n{html}"
        );
        assert!(!html.contains("class=\"ext-link\""));
    }

    #[test]
    fn unlisted_host_stays_text() {
        let loc_url = "https://unlisted.example.org/rules/part-31";
        let rows = row("0004", 1, loc_url, &sha(HTML_BYTES), "active", "", "");
        let page = CMP_SYSTEM_REVIEW_MD
            .replace("[@CL-CMP-0001]", "[@CL-CMP-0001] [@S-0004-v1, § 31.205-1]");
        let (_model, view) = load_view(tree_full(
            &rows,
            &[("S-0004-v1.html", HTML_BYTES)],
            CLAIMS_CSV,
            &page,
        ));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(
            html.contains(&format!(
                "<dt>location</dt>\n        <dd class=\"mono\">{loc_url}</dd>"
            )),
            "unlisted host location must stay plain text:\n{html}"
        );
        assert!(
            !html.contains("class=\"ext-link\""),
            "unlisted host must render no ext-link:\n{html}"
        );
        assert!(
            html.contains("<span class=\"loc\">§ 31.205-1</span>"),
            "locator text must still appear:\n{html}"
        );
        let diags = lint(&site, &original_names(&view));
        assert!(
            diags.is_empty(),
            "unlisted host page must pass lint: {diags:?}"
        );
    }

    #[test]
    fn metadata_only_location_stays_text() {
        let loc_val = "metadata-only: https://www.ecfr.gov/current/title-48/part-31";
        let rows = row("0004", 1, loc_val, &sha(b"meta"), "active", "", "");
        let (_model, view) = load_view(tree_with(&rows, &[]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(
            html.contains(&format!(
                "<dt>location</dt>\n        <dd class=\"mono\">{loc_val}</dd>"
            )),
            "metadata-only location must stay plain text even if it mentions a listed host:\n{html}"
        );
        assert!(
            !html.contains("class=\"ext-link\""),
            "metadata-only page must render no ext-link:\n{html}"
        );
        let s3 = page_text(&site, "S-0003-v1");
        assert!(
            !s3.contains("class=\"ext-link\""),
            "S-0003-v1 metadata-only page must render no ext-link:\n{s3}"
        );
    }

    fn tree_with_csv_window_extraction(values_only: bool, header_only: bool) -> Tree {
        use fieldbook_core::extraction::Extractor;
        let orig_bytes: &[u8] = if header_only {
            b"sku,item,unit_price\n"
        } else {
            b"sku,item,unit_price\nITEM-001,Bolt,12.50\nITEM-002,Nut,3.25\nITEM-003,Washer,1.10\n"
        };
        let orig_sha = sha(orig_bytes);
        let rows = row("0004", 1, "S-0004-v1.csv", &orig_sha, "active", "", "");
        let extractor = fieldbook_core::extraction::csv_rows::CsvRows::new(2);
        let mut extraction = extractor.extract(orig_bytes, "csv").unwrap();
        if let Some(ref mut meta) = extraction.table {
            meta.values_only = values_only;
        }
        let record = fieldbook_core::extraction::build_record(
            &extraction,
            "csv-rows",
            "1",
            &orig_sha,
            &std::collections::BTreeMap::new(),
        );
        let claims = if header_only {
            CLAIMS_CSV.to_owned()
        } else {
            format!(
                "{CLAIMS_CSV}CL-EST-0099,est,fact,Synthetic bolt price is 12.50.,2026-02-01,S-0004,1,record_key,rec 1,Bolt,false,codex,unchecked,general_reference,proposed,observed,V2,,,,,,,,,,,,,,,,,,Synthetic test.\n"
            )
        };
        let mut tree = tree_full(
            &rows,
            &[("S-0004-v1.csv", orig_bytes)],
            &claims,
            CMP_SYSTEM_REVIEW_MD,
        );
        for dir in ["corpus/sources/text", "corpus/sources/text/S-0004-v1"] {
            tree.insert_dir(dir);
        }
        tree.insert_bytes(
            "corpus/sources/text/S-0004-v1/extraction.toml",
            record.render().as_bytes(),
        );
        for page in &extraction.pages {
            let fname = fieldbook_core::extraction::page_file_name(page.number);
            tree.insert_bytes(
                format!("corpus/sources/text/S-0004-v1/{fname}"),
                page.text.as_bytes(),
            );
        }
        tree
    }

    #[test]
    fn window_extraction_is_labelled_by_rows() {
        let (_model, view) = load_view(tree_with_csv_window_extraction(false, false));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(
            html.contains("<div class=\"loc-pageno mono\">rows 1 to 2</div>"),
            "window 1 label missing:\n{html}"
        );
        assert!(
            html.contains("<div class=\"loc-pageno mono\">rows 3 to 3</div>"),
            "window 2 label missing:\n{html}"
        );
        assert!(
            html.contains("<mark>ITEM-001\tBolt\t12.50</mark>"),
            "cited row line must be marked:\n{html}"
        );

        let (_model_h, view_h) = load_view(tree_with_csv_window_extraction(false, true));
        let site_h = render_site(&view_h);
        let html_h = page_text(&site_h, "S-0004-v1");
        assert!(
            html_h.contains("<div class=\"loc-pageno mono\">header only</div>"),
            "header-only window label missing:\n{html_h}"
        );
    }

    #[test]
    fn a_values_only_window_label_carries_the_note() {
        let (_model, view) = load_view(tree_with_csv_window_extraction(true, false));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(
            html.contains(
                "<div class=\"loc-pageno mono\">rows 1 to 2; values only (saved from a workbook)</div>"
            ),
            "values_only note missing from window label:\n{html}"
        );
    }

    #[test]
    fn a_window_label_without_the_key_has_no_note() {
        let (_model, view) = load_view(tree_with_csv_window_extraction(false, false));
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");
        assert!(
            !html.contains("values only (saved from a workbook)"),
            "window without values_only must not carry the note:\n{html}"
        );
    }

    fn tree_with_workbook_extraction(
        extra_flags: &[fieldbook_core::extraction::WorkbookFlag],
    ) -> Tree {
        let orig_bytes =
            include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/original.xlsx");
        let orig_sha = fieldbook_core::hash::sha256_hex(orig_bytes);
        let rows = format!(
            "S-0005,1,rates-xlsx,Synthetic Workbook,Synthetic Board,primary_law,primary_evidence,A,\"Synthetic, no restrictions\",,,S-0005-v1.xlsx,{orig_sha},2026-01-01,,2026-02-01,2026-02-01,active,,V2,public,,Synthetic workbook,,,,,\n"
        );
        let toml_text =
            include_str!("../../../tests/fixtures/extract/xlsx-sheets/expected/extraction.toml");
        let mut record = fieldbook_core::extraction::ExtractionToml::parse(toml_text)
            .unwrap_or_else(|e| panic!("parse toml: {e}"));
        for &f in extra_flags {
            if !record.flags.contains(&f) {
                record.flags.push(f);
            }
        }
        let claims = format!(
            "{CLAIMS_CSV}CL-EST-0098,est,fact,Synthetic rate is 41.2.,2026-02-01,S-0005,1,sheet_cells,sheet Rates!C2,41.2,false,codex,unchecked,general_reference,proposed,observed,V2,,,,,,,,,,,,,,,,,,Synthetic test.\n"
        );
        let mut tree = tree_full(
            &rows,
            &[("S-0005-v1.xlsx", orig_bytes)],
            &claims,
            CMP_SYSTEM_REVIEW_MD,
        );
        for dir in ["corpus/sources/text", "corpus/sources/text/S-0005-v1"] {
            tree.insert_dir(dir);
        }
        tree.insert_bytes(
            "corpus/sources/text/S-0005-v1/extraction.toml",
            record.render().as_bytes(),
        );
        tree.insert_bytes(
            "corpus/sources/text/S-0005-v1/p0001.txt",
            include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0001.txt"),
        );
        tree.insert_bytes(
            "corpus/sources/text/S-0005-v1/p0002.txt",
            include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0002.txt"),
        );
        tree.insert_bytes(
            "corpus/sources/text/S-0005-v1/p0003.txt",
            include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0003.txt"),
        );
        tree.insert_bytes(
            "corpus/sources/text/S-0005-v1/p0004.txt",
            include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0004.txt"),
        );
        tree.insert_bytes(
            "corpus/sources/text/S-0005-v1/p0005.txt",
            include_bytes!("../../../tests/fixtures/extract/xlsx-sheets/expected/p0005.txt"),
        );
        tree
    }

    #[test]
    fn a_workbook_window_is_labelled_by_sheet_and_rows() {
        let (_model, view) = load_view(tree_with_workbook_extraction(&[]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0005-v1");
        assert!(
            html.contains(
                "<div class=\"loc-pageno mono\">Rates, rows 1 to 50; formula cells show the result last saved</div>"
            ),
            "Rates window 1 label missing:\n{html}"
        );
        assert!(
            html.contains(
                "<div class=\"loc-pageno mono\">Blank, header only; formula cells show the result last saved</div>"
            ),
            "Blank header-only label missing:\n{html}"
        );
        assert!(
            html.contains("<mark>ITEM-001\tHR\t41.2\t2023-07-16\t412\tFirst row with break</mark>"),
            "cited cell row must be marked:\n{html}"
        );
    }

    #[test]
    fn a_manual_calculation_label_carries_the_note() {
        let (_model, view) = load_view(tree_with_workbook_extraction(&[
            fieldbook_core::extraction::WorkbookFlag::CalcManual,
        ]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0005-v1");
        assert!(
            html.contains("calculation was manual when saved; formula results may be stale"),
            "manual calc note missing:\n{html}"
        );
    }

    #[test]
    fn a_hidden_sheet_label_says_so() {
        let (_model, view) = load_view(tree_with_workbook_extraction(&[]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0005-v1");
        assert!(
            html.contains("Notes (hidden sheet), rows 1 to 3"),
            "hidden sheet label missing:\n{html}"
        );
    }

    #[test]
    fn a_formula_workbook_label_says_results_are_as_last_saved() {
        let (_model, view) = load_view(tree_with_workbook_extraction(&[]));
        let site = render_site(&view);
        let html = page_text(&site, "S-0005-v1");
        assert!(
            html.contains("formula cells show the result last saved"),
            "formula note missing:\n{html}"
        );
    }

    #[test]
    fn csv_and_page_labels_are_unchanged() {
        let (_model_c, view_c) = load_view(tree_with_csv_window_extraction(false, false));
        let site_c = render_site(&view_c);
        let html_c = page_text(&site_c, "S-0004-v1");
        assert!(html_c.contains("<div class=\"loc-pageno mono\">rows 1 to 2</div>"));

        let (_model_p, view_p) = load_view(tree_with_csv_window_extraction(false, true));
        let site_p = render_site(&view_p);
        let html_p = page_text(&site_p, "S-0004-v1");
        assert!(html_p.contains("<div class=\"loc-pageno mono\">header only</div>"));

        let p1 = include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/sources/text/S-0001-v1/p0001.txt"
        );
        let toml_text = include_str!(
            "../../../tests/fixtures/corpus-mini/corpus/sources/text/S-0001-v1/extraction.toml"
        );
        let (_model_pg, view_pg) = load_view(tree_with_extraction("", &[], toml_text, p1));
        let site_pg = render_site(&view_pg);
        let html_pg = page_text(&site_pg, "S-0001-v1");
        assert!(html_pg.contains("<div class=\"loc-pageno mono\">p. 1</div>"));
    }

    #[test]
    fn bare_codified_headings_attach_section_anchors_to_their_own_lines() {
        let p1_text = "Title 48 — Federal Acquisition Regulations\n\
                       Introductory note on administration.\n\
                       42.302 Contract administration functions.\n\
                       The cognizant contract administration office performs these functions.\n\
                       52.245-1 Government Property.\n\
                       As prescribed in 45.107(a), insert the following clause.\n\
                       31.106 [Reserved]\n";
        let orig_bytes = p1_text.as_bytes();
        let orig_sha = sha(orig_bytes);
        let extraction = fieldbook_core::extraction::Extraction {
            method: fieldbook_core::extraction::methods::HTML_ENTITIES,
            pages: vec![fieldbook_core::extraction::PageText {
                number: 1,
                text: p1_text.to_owned(),
            }],
            table: None,
        };
        let record = fieldbook_core::extraction::build_record(
            &extraction,
            "fieldbook-core",
            "0.1.0",
            &orig_sha,
            &std::collections::BTreeMap::new(),
        );
        assert!(record.locators.contains_key("42.302"));
        assert!(record.locators.contains_key("52.245-1"));
        assert!(record.locators.contains_key("31.106"));

        let rows = row("0004", 1, "S-0004-v1.html", &orig_sha, "active", "", "");
        let mut tree = tree_with(&rows, &[("S-0004-v1.html", orig_bytes)]);
        for dir in ["corpus/sources/text", "corpus/sources/text/S-0004-v1"] {
            tree.insert_dir(dir);
        }
        tree.insert_bytes(
            "corpus/sources/text/S-0004-v1/extraction.toml",
            record.render().as_bytes(),
        );
        tree.insert_bytes("corpus/sources/text/S-0004-v1/p0001.txt", orig_bytes);

        let (_model, view) = load_view(tree);
        let site = render_site(&view);
        let html = page_text(&site, "S-0004-v1");

        // Line 1 must NOT carry the bare heading anchors.
        let line1 = html
            .lines()
            .find(|l| l.contains("Title 48"))
            .expect("line 1 present");
        assert!(
            !line1.contains("id=\"sec-42-302\"")
                && !line1.contains("id=\"sec-52-245-1\"")
                && !line1.contains("id=\"sec-31-106\""),
            "line 1 must not receive fallback anchors:\n{line1}"
        );
        // Each bare heading anchor must appear on its own heading line.
        let line_42 = html
            .lines()
            .find(|l| l.contains("42.302 Contract administration functions."))
            .expect("42.302 line present");
        assert!(
            line_42.contains("id=\"sec-42-302\""),
            "42.302 anchor must attach to line 3:\n{line_42}"
        );
        let line_52 = html
            .lines()
            .find(|l| l.contains("52.245-1 Government Property."))
            .expect("52.245-1 line present");
        assert!(
            line_52.contains("id=\"sec-52-245-1\""),
            "52.245-1 anchor must attach to line 5:\n{line_52}"
        );
        let line_31 = html
            .lines()
            .find(|l| l.contains("31.106 [Reserved]"))
            .expect("31.106 line present");
        assert!(
            line_31.contains("id=\"sec-31-106\""),
            "31.106 anchor must attach to line 7:\n{line_31}"
        );
    }
}
