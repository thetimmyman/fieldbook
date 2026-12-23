//! The claim review pages: `review.html` and `r/<page-id>.html` (`HANDOFF.md` revision 28).

#![expect(clippy::unwrap_used, reason = "integration test helpers")]
#![expect(
    clippy::disallowed_methods,
    reason = "tests read the corpus-mini fixture"
)]

mod review_tests {
    use std::path::Path;

    use fieldbook_core::audit::Now;
    use fieldbook_core::authz::ReadableStores;
    use fieldbook_core::check::{Host, Model, Options, Tree, load};
    use fieldbook_core::date::CivilDate;
    use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
    use fieldbook_core::policy::EffectivePolicy;
    use fieldbook_render::meta::BuildInfo;
    use fieldbook_render::review::{self, Review};
    use fieldbook_render::site::{self, Site};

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

    fn load_view() -> (Model, LabelledView) {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini");
        let mut tree = Tree::new();
        insert_all(&mut tree, &root.join("corpus"), "corpus");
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

    fn built() -> Site {
        let (_model, view) = load_view();
        site::render(&view, &BuildInfo::default()).unwrap()
    }

    fn main_of(site: &Site, path: &str) -> String {
        let html = String::from_utf8(
            site.files()
                .get(path)
                .unwrap_or_else(|| panic!("{path} must be built"))
                .clone(),
        )
        .unwrap();
        let start = html.find("<main").unwrap();
        let end = html[start..].find("</main>").unwrap();
        html[start..start + end].to_owned()
    }

    #[test]
    fn review_order_is_briefs_then_working_pages_then_clause_cards() {
        let (_model, view) = load_view();
        let review = Review::build(&view);
        let ids: Vec<&str> = review.entries.iter().map(|e| e.page.id.as_str()).collect();
        let at = |id: &str| {
            ids.iter()
                .position(|x| *x == id)
                .unwrap_or_else(|| panic!("{id} in {ids:?}"))
        };
        assert_eq!(at("est-rate-window-brief"), 0, "{ids:?}");
        assert!(
            at("cmp-onboarding-checklist") < at("cmp-withhold-case"),
            "{ids:?}"
        );
        assert_eq!(at("cmp-clause-9900-101"), ids.len() - 1, "{ids:?}");
    }

    #[test]
    fn review_page_groups_claims_by_the_place_they_cite_and_marks_the_quote() {
        let site = built();
        let main = main_of(&site, "r/cmp-withhold-case.html");
        assert!(main.contains("<h1>Review: "), "{main}");
        assert!(main.contains("1 of 2 claims checked."), "{main}");
        assert!(main.contains("Passage 1 of 2"), "{main}");
        assert!(main.contains("Passage 2 of 2"), "{main}");
        assert!(
            main.contains("<mark>Synthetic compliance reviews occur every 30 days.</mark>"),
            "{main}"
        );
        assert_eq!(main.matches("class=\"rv-claim\"").count(), 2, "{main}");
        assert!(main.contains("Quote found"), "{main}");
        assert!(main.contains("1 claim from this passage"), "{main}");
    }

    #[test]
    fn review_page_says_so_where_the_text_of_the_place_is_not_held() {
        let site = built();
        let main = main_of(&site, "r/est-rate-window-brief.html");
        assert!(
            main.contains(
                "The text of this place is not held. Open the original and read it there."
            ),
            "{main}"
        );
        assert!(main.contains("Quote not checked"), "{main}");
        assert!(!main.contains("<mark>"), "{main}");
    }

    #[test]
    fn review_bar_prints_the_page_command_and_the_page_holds_no_form() {
        let site = built();
        let open = main_of(&site, "r/cmp-withhold-case.html");
        assert!(
            open.contains("<code>fieldbook verify --page cmp-withhold-case --on YYYY-MM-DD</code>"),
            "{open}"
        );
        assert!(open.contains("this page writes nothing"), "{open}");
        assert!(
            !open.contains("<form") && !open.contains("<input"),
            "{open}"
        );

        let done = main_of(&site, "r/cmp-review-steps.html");
        assert!(
            done.contains("Every claim on this page has been checked."),
            "{done}"
        );
        assert!(!done.contains("fieldbook verify"), "{done}");
    }

    #[test]
    fn review_index_keeps_a_persons_check_apart_from_the_builds_match() {
        let (_model, view) = load_view();
        let review = Review::build(&view);
        let site = built();
        let main = main_of(&site, review::OUTPUT_PATH);
        assert!(
            main.contains("claims have been checked by a person"),
            "{main}"
        );
        assert!(main.contains("the build found the quote of"), "{main}");
        for entry in &review.entries {
            let href = format!("href=\"r/{}.html\"", entry.page.id);
            assert!(main.contains(&href), "{href} in {main}");
            let row = format!("{} of {}</td>", entry.checked, entry.total);
            assert!(main.contains(&row), "{row} in {main}");
        }
        assert_eq!(review::page_paths(&view).len(), review.entries.len());
    }

    #[test]
    fn review_is_reached_from_the_sidebar_and_from_a_page_with_an_open_claim() {
        let (_model, view) = load_view();
        let site = built();
        let page = String::from_utf8(site.files()["p/cmp-withhold-case.html"].clone()).unwrap();
        assert!(
            page.contains("<a href=\"../r/cmp-withhold-case.html\">Review these claims</a>"),
            "the reader page links its review page"
        );
        let checked = String::from_utf8(site.files()["p/cmp-review-steps.html"].clone()).unwrap();
        assert!(!checked.contains("Review these claims"));
        let index = String::from_utf8(site.files()["index.html"].clone()).unwrap();
        assert!(
            index.contains("href=\"review.html\""),
            "the sidebar links Review"
        );
        assert!(review::open_page_count(&view) > 0);
    }

    #[test]
    fn open_claims_emit_hidden_three_way_calls_defaulting_from_quote_found() {
        let site = built();
        // cmp-withhold-case has 1 checked claim and 1 open claim with Quote found.
        let found_page = main_of(&site, "r/cmp-withhold-case.html");
        assert_eq!(
            found_page.matches("class=\"seg rv-call\"").count(),
            1,
            "only the unchecked claim carries a call control: {found_page}"
        );
        assert!(
            found_page.contains("data-rv-default=\"supported\" hidden"),
            "quote-found open claim starts at Supported and stays hidden without scripts: {found_page}"
        );
        assert!(found_page.contains(">Supported</button>"), "{found_page}");
        assert!(
            found_page.contains(">Leave unchecked</button>"),
            "{found_page}"
        );
        assert!(
            found_page.contains(">Contradicted</button>"),
            "{found_page}"
        );
        assert!(
            found_page.contains("data-rv-bar=\"cmp-withhold-case\""),
            "{found_page}"
        );
        assert!(found_page.contains("data-rv-status"), "{found_page}");
        assert!(found_page.contains("data-rv-cmds"), "{found_page}");

        // est-rate-window-brief cites a source whose text is not held (Quote not checked).
        let unheld_page = main_of(&site, "r/est-rate-window-brief.html");
        assert!(
            unheld_page.contains("data-rv-default=\"leave\" hidden"),
            "open claim without a found quote starts at Leave unchecked: {unheld_page}"
        );
        assert!(
            unheld_page.contains("data-rv-choice=\"leave\" aria-pressed=\"true\""),
            "{unheld_page}"
        );

        // Fully checked page emits no call control and no interactive bar hook.
        let done_page = main_of(&site, "r/cmp-review-steps.html");
        assert!(!done_page.contains("rv-call"), "{done_page}");
        assert!(!done_page.contains("data-rv-bar="), "{done_page}");
    }

    #[test]
    fn review_index_emits_hidden_selection_controls_and_index_bar() {
        let site = built();
        let index = main_of(&site, review::OUTPUT_PATH);
        assert!(
            index.contains("<th scope=\"col\" class=\"rv-pick-col\" hidden><span class=\"sr-only\">Select</span></th>"),
            "{index}"
        );
        assert!(
            index.contains("data-rv-pick=\"cmp-withhold-case\""),
            "open page carries a selection checkbox: {index}"
        );
        assert!(
            !index.contains("data-rv-pick=\"cmp-review-steps\""),
            "fully checked page carries no selection checkbox: {index}"
        );
        assert!(
            index.contains("data-rv-index-bar"),
            "index carries the ReviewBar under the table: {index}"
        );
    }
}
