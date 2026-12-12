//! Integration tests for `fieldbook_render::{home, area, svg}` (`build-home-and-areas`).

#![expect(clippy::unwrap_used, reason = "integration test helpers")]
#![expect(
    clippy::disallowed_methods,
    reason = "tests read the corpus-mini fixture"
)]

mod home {
    use std::path::Path;

    use fieldbook_core::audit::Now;
    use fieldbook_core::authz::ReadableStores;
    use fieldbook_core::check::{Host, Model, Options, Tree, load};
    use fieldbook_core::date::CivilDate;
    use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
    use fieldbook_core::policy::EffectivePolicy;
    use fieldbook_render::csp::CSP_STATIC;
    use fieldbook_render::meta::BuildInfo;
    use fieldbook_render::site::{Site, render};
    use fieldbook_render::svg::{CoverageCounts, coverage_bar};

    const NEW_AREA: &str = "\n[[area]]\ncode = \"mna\"\nslug = \"mergers\"\nname = \"M&A\"\nsummary = \"Synthetic empty area for fixture tests\"\nsubareas = [\"deals\"]\n";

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

    /// The `corpus-mini` fixture, with `edit` applied to `(corpus.toml, claims.csv)`.
    fn tree_with(edit: impl Fn(&str, &str) -> (String, String)) -> Tree {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini");
        let corpus = root.join("corpus");
        let (toml, claims) = edit(
            &std::fs::read_to_string(corpus.join("corpus.toml")).unwrap(),
            &std::fs::read_to_string(corpus.join("registers/claims.csv")).unwrap(),
        );
        let mut tree = Tree::new();
        insert_all(&mut tree, &corpus, "corpus");
        tree.insert_bytes("corpus/corpus.toml", toml.into_bytes());
        tree.insert_bytes("corpus/registers/claims.csv", claims.into_bytes());
        tree
    }

    fn fixture_tree() -> Tree {
        tree_with(|toml, claims| (format!("{toml}{NEW_AREA}"), claims.to_owned()))
    }

    fn load_view(tree: Tree) -> (Model, LabelledView) {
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

    fn built(tree: Tree) -> Site {
        let (_model, view) = load_view(tree);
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

    /// Every `(class, x, width)` segment of a bar, in hundredths of a viewBox unit.
    fn segments(svg: &str) -> Vec<(String, u32, u32)> {
        svg.split("<rect class=\"seg ")
            .skip(1)
            .map(|chunk| {
                let class = chunk.split('"').next().unwrap().to_owned();
                (
                    class,
                    hundredths(attr(chunk, "x")),
                    hundredths(attr(chunk, "width")),
                )
            })
            .collect()
    }

    fn attr<'a>(chunk: &'a str, name: &str) -> &'a str {
        let marker = format!(" {name}=\"");
        let start = chunk.find(&marker).unwrap() + marker.len();
        chunk[start..].split('"').next().unwrap()
    }

    fn hundredths(value: &str) -> u32 {
        let (whole, frac) = value.split_once('.').unwrap();
        whole.parse::<u32>().unwrap() * 100 + frac.parse::<u32>().unwrap()
    }

    const fn counts(
        supported: usize,
        unchecked: usize,
        contradicted: usize,
        stale: usize,
        unresolved: usize,
    ) -> CoverageCounts {
        CoverageCounts {
            supported,
            unchecked,
            contradicted,
            stale,
            unresolved,
        }
    }

    #[test]
    fn one_area_page_per_area() {
        let (_model, view) = load_view(fixture_tree());
        let site = render(&view, &BuildInfo::default()).unwrap();
        let areas = &view.corpus().unwrap().area;
        assert_eq!(areas.len(), 3);
        let built: Vec<&str> = site
            .files()
            .keys()
            .filter(|key| key.starts_with("a/"))
            .map(String::as_str)
            .collect();
        assert_eq!(
            built,
            ["a/cmp.html", "a/est.html", "a/mna.html", "a/prc.html"]
        );
        for area in areas {
            let html = page(&site, &format!("a/{}.html", area.code));
            let main = main_of(&html);
            assert!(
                main.contains(&area.name.replace('&', "&#38;")),
                "{} name",
                area.code
            );
            assert!(main.contains(&area.summary), "{} summary", area.code);
        }
    }

    #[test]
    fn coverage_segments_sum_to_track() {
        for set in [
            counts(1, 1, 1, 1, 1),
            counts(3, 0, 0, 0, 0),
            counts(0, 0, 7, 0, 0),
            counts(0, 0, 0, 2, 0),
            counts(0, 0, 0, 0, 9),
            counts(1, 2, 3, 4, 5),
            counts(1, 0, 1, 0, 1),
            counts(999, 1, 0, 0, 1),
            counts(1, 1, 1, 0, 0),
            counts(7, 11, 13, 17, 19),
        ] {
            let svg = coverage_bar(&set);
            let segs = segments(&svg);
            let width: u32 = segs.iter().map(|s| s.2).sum();
            assert_eq!(width, 10_000, "the widths of {set:?} do not fill the track");
            let mut at = 0;
            for (class, x, seg_width) in &segs {
                assert_eq!(*x, at, "segment {class} of {set:?} leaves a gap");
                assert!(*seg_width > 0, "segment {class} of {set:?} is empty");
                at += seg_width;
            }
            let label = format!(
                "{} of {} supported: {} supported, {} unchecked, {} contradicted, {} stale, {} unresolved",
                set.supported,
                set.total(),
                set.supported,
                set.unchecked,
                set.contradicted,
                set.stale,
                set.unresolved
            );
            assert!(
                svg.contains(&format!("aria-label=\"{label}\"")),
                "{svg} must repeat all five counts of {set:?}"
            );
        }

        let empty = coverage_bar(&CoverageCounts::default());
        assert!(segments(&empty).is_empty(), "zero claims fill nothing");
        assert!(empty.contains("<rect class=\"track\""), "the track stays");
        assert!(empty.contains("aria-label=\"No claims\""));
    }

    #[test]
    fn coverage_svg_has_no_text_and_no_style() {
        for set in [counts(1, 2, 3, 4, 5), CoverageCounts::default()] {
            let svg = coverage_bar(&set);
            assert!(svg.starts_with("<svg class=\"cover\" viewBox=\"0 0 100 10\""));
            assert!(svg.contains("preserveAspectRatio=\"none\""));
            assert!(svg.contains("role=\"img\""));
            assert!(!svg.contains("style"), "{svg}");
            assert!(!svg.contains("<text"), "{svg}");
            assert!(!svg.contains("<title"), "{svg}");
            assert!(!svg.contains("fill="), "colour comes from classes: {svg}");
            let without_tags: String = svg
                .split('<')
                .filter_map(|part| part.split_once('>').map(|(_, text)| text))
                .collect();
            assert_eq!(without_tags, "", "no text inside the SVG");
        }
    }

    #[test]
    fn home_is_title_search_ask_areas_and_start_here() {
        let site = built(fixture_tree());
        let html = page(&site, "index.html");
        let main = main_of(&html);
        assert_eq!(main.matches("<h1").count(), 1);
        assert!(main.contains("<h1>Fieldbook</h1>"), "{main}");
        assert!(main.contains("class=\"wk-tagline\""), "the description");
        // Search: a GET form to the search page.
        assert!(
            main.contains(
                "<form class=\"wk-big\" role=\"search\" action=\"search.html\" method=\"get\">"
            ),
            "{main}"
        );
        assert!(main.contains("name=\"q\""));
        // The Ask box carries id="ask" and its starters are the day-one questions.
        assert_eq!(main.matches("id=\"ask\"").count(), 1, "{main}");
        let ask = &main[main.find("id=\"ask\"").unwrap()..];
        let ask = &ask[..ask.find("</form>").unwrap()];
        assert_eq!(ask.matches("class=\"wk-starter\"").count(), 3, "{ask}");
        for question in [
            "When is certified cost or pricing data required, and what are the exceptions?",
            "What do the Cost Accounting Standards govern, and when do they apply?",
            "How does a provisional billing rate get set?",
        ] {
            assert!(ask.contains(question), "{ask}");
        }
        assert!(
            ask.contains("href=\"search.html#q=How%20does%20a%20provisional%20billing%20rate%20get%20set%3F\""),
            "a starter searches its question: {ask}"
        );
        assert!(
            !ask.contains("Which synthetic") && !ask.contains("Q-0"),
            "a starter is an ordinary finance question, not a register row or an id"
        );
        // No Assistant page is built, so the box says it searches and its button says Search.
        assert!(
            ask.contains(
                "No model is connected here, so a question searches the library&#39;s pages."
            ) || ask.contains(
                "No model is connected here, so a question searches the library's pages."
            ),
            "{ask}"
        );
        assert!(ask.contains(">Search</button>"), "{ask}");
        assert!(!ask.contains(">Ask</button>"), "{ask}");
        // Area cards: one per area, each a link with its page count.
        assert!(main.contains("id=\"areas\""));
        assert_eq!(main.matches("class=\"wk-tile\"").count(), 3);
        for code in ["cmp", "est", "mna"] {
            assert!(main.contains(&format!("href=\"a/{code}.html\"")), "{code}");
        }
        assert!(
            main.contains("No pages yet"),
            "the empty area says so plainly"
        );
        // Start here lists the brief.
        assert!(main.contains("id=\"start-here\""));
        assert!(
            main.contains("p/est-rate-window-brief.html"),
            "the fixture's brief"
        );
        // Nothing of the earlier home remains.
        for gone in [
            "class=\"panel\"",
            "Continue working",
            "Ready to reuse",
            "Changes to review",
            "Day-one questions",
            "not available",
            "None recorded",
            "id=\"fb:startPrompt\"",
            "area-tile",
            "ADR 0001",
        ] {
            assert!(!main.contains(gone), "{gone}: {main}");
        }
    }

    #[test]
    fn colophon_names_the_build_only_when_unreleased() {
        let site = built(fixture_tree());
        let html = page(&site, "index.html");
        let main = main_of(&html);
        assert_eq!(
            main.matches("<p class=\"wk-meta wk-colophon\">unreleased build</p>")
                .count(),
            1,
            "{main}"
        );
        for path in ["a/cmp.html", "about.html"] {
            if let Some(other) = site.files().get(path) {
                let text = String::from_utf8_lossy(other);
                assert!(!text.contains("wk-colophon"), "{path}");
            }
        }
    }

    #[test]
    fn top_bar_ask_reaches_the_ask_box_when_there_is_no_assistant_page() {
        let site = built(fixture_tree());
        let html = page(&site, "index.html");
        assert!(html.contains("href=\"index.html#ask\""), "the top-bar Ask");
        assert!(
            html.contains("id=\"ask\" action=\"search.html\" method=\"get\">"),
            "the Ask box submits to search while no assistant page is built"
        );
    }

    #[test]
    fn a_rare_state_stays_visible_in_the_bar() {
        // One contradicted claim among thousands: the size of the real areas.
        let segs = segments(&coverage_bar(&counts(0, 9_484, 1, 0, 0)));
        let bad = segs.iter().find(|s| s.0 == "s-bad").unwrap();
        assert!(bad.2 >= 200, "a lone state is drawn too thin: {}", bad.2);
        assert_eq!(segs.iter().map(|s| s.2).sum::<u32>(), 10_000);
        // A larger state keeps a larger share.
        let segs = segments(&coverage_bar(&counts(1, 3, 0, 0, 0)));
        assert!(segs[0].2 < segs[1].2, "{segs:?}");
    }

    #[test]
    fn flags_are_by_exception() {
        let site = built(fixture_tree());
        for path in ["index.html", "a/cmp.html"] {
            let html = page(&site, path);
            let main = main_of(&html);
            assert!(!main.contains("Primary source supported"), "{path}");
            assert!(!main.contains("chip ok"), "{path}");
        }
    }

    #[test]
    fn every_page_has_the_csp_meta_and_no_style_attribute() {
        let site = built(fixture_tree());
        for path in ["index.html", "a/cmp.html", "a/est.html", "a/mna.html"] {
            let html = page(&site, path);
            assert!(
                html.contains(&format!(
                    "http-equiv=\"Content-Security-Policy\" content=\"{CSP_STATIC}\""
                )),
                "{path} must carry the CSP meta"
            );
            assert!(!html.contains("style=\""), "{path} must have no style attr");
            assert!(
                !html.contains("<style"),
                "{path} must have no style element"
            );
        }
    }

    #[test]
    fn no_page_names_adr_0001() {
        let site = built(fixture_tree());
        for (path, bytes) in site.files() {
            if path.ends_with(".html") {
                let text = String::from_utf8_lossy(bytes);
                assert!(!text.contains("ADR 0001"), "{path}");
            }
        }
    }

    #[test]
    fn home_claim_kpi_shows_actual_verification_state_when_zero_supported() {
        let tree = tree_with(|toml, claims| {
            (
                toml.to_owned(),
                claims.replace("primary_source_supported", "unchecked"),
            )
        });
        let site = built(tree);
        let html = page(&site, "index.html");
        let main = main_of(&html);
        assert!(
            !main.contains("Primary-source backed") && !main.contains("Linked to primary locators"),
            "home KPI must not overstate claim verification when 0 are supported: {main}"
        );
        assert!(
            main.contains("<span class=\"wk-kpi-sub\">0 supported · 5 unchecked</span>"),
            "expected exact verification state on home KPI: {main}"
        );
    }

    #[test]
    fn home_discovery_questions_kpi_excludes_withdrawn_questions() {
        let corpus =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini/corpus");
        let base_questions =
            std::fs::read_to_string(corpus.join("registers/questions.csv")).unwrap();
        let with_withdrawn = format!(
            "{base_questions}Q-003,est,Synthetic withdrawn discovery question?,,,,,,false,withdrawn,,,\n"
        );

        let mut tree = fixture_tree();
        tree.insert_bytes(
            "corpus/registers/questions.csv",
            with_withdrawn.into_bytes(),
        );
        let (_model, view) = load_view(tree);
        assert_eq!(
            view.questions().len(),
            3,
            "withdrawn public question remains admitted in LabelledView"
        );
        let site = render(&view, &BuildInfo::default()).unwrap();
        let html = page(&site, "index.html");
        let main = main_of(&html);
        let start = main.find("Discovery questions").unwrap();
        let card = &main[start..start + main[start..].find("</a>").unwrap()];
        assert!(
            card.contains("<strong class=\"wk-kpi-val\">2</strong>"),
            "Discovery questions KPI must count only open questions (2), not withdrawn (3): {card}"
        );
        assert!(
            card.contains("<span class=\"wk-kpi-sub\">Open items for Day 1+</span>"),
            "{card}"
        );
    }
}
