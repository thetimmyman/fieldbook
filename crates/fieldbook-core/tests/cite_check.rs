//! Unit and integration tests for `assist::cite_check`, `assist::cite_facts`,
//! `assist::check_facts`, and `assist::split` (`handoff-cite-check` steps 1a, 9, 10).

#![expect(
    clippy::disallowed_methods,
    reason = "Tests load corpus-mini and handoff fixtures from disk"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fieldbook_core::assist::{
    CiteFact, CiteStatus, ContextIds, EvidenceText, FactVerdict, LocatorFacts, TableFact,
    ViewEvidence, check_facts, cite_check, cite_facts, split,
};
use fieldbook_core::audit::Now;
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::quotes::read_extraction;
use fieldbook_core::check::{Code, Entry, Host, Options, Tree, load};
use fieldbook_core::cite::KeyKind;
use fieldbook_core::date::CivilDate;
use fieldbook_core::egress::{self, Decision, Dest, LabelledView};
use fieldbook_core::ids::VersionId;
use fieldbook_core::policy::EffectivePolicy;
use fieldbook_core::quote;
use fieldbook_core::strings;
use serde::Deserialize;

#[path = "../../../tests/support/rng.rs"]
mod rng;

struct MapEvidence(BTreeMap<String, String>);

impl EvidenceText for MapEvidence {
    fn text(&self, source_id: &str, locator: &str) -> Option<&str> {
        let key = format!("{source_id}|{locator}");
        self.0.get(&key).map(String::as_str)
    }
}

fn load_tree(root: &Path) -> Tree {
    let mut tree = Tree::new();
    fn walk(base: &Path, dir: &Path, tree: &mut Tree) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()))
            .map(|r| r.unwrap_or_else(|e| panic!("dir entry: {e}")))
            .collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let p = entry.path();
            if p.is_dir() {
                walk(base, &p, tree);
            } else if p.is_file() {
                let rel = p
                    .strip_prefix(base)
                    .unwrap_or_else(|e| panic!("strip prefix: {e}"))
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes =
                    std::fs::read(&p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()));
                tree.insert(rel, Entry::Bytes(bytes));
            }
        }
    }
    walk(root, root, &mut tree);
    tree
}

fn corpus_mini_view() -> LabelledView {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini");
    let tree = load_tree(&root);
    let today = CivilDate::parse("2026-02-15").unwrap_or_else(|e| panic!("date: {e}"));
    let (model, _) = load(&Host::new(tree, today), &Options::new(false));
    let policy = EffectivePolicy::floor(false);
    let now = Now::parse("2026-02-15T00:00:00Z").unwrap_or_else(|e| panic!("now: {e}"));
    let shipped = egress::shipped(None, now);
    let Decision::Allowed(allowed) =
        egress::check(&policy, &Dest::Handoff, None, None, now, shipped)
    else {
        panic!("floor policy must allow Handoff");
    };
    LabelledView::new(&model, &allowed, &ReadableStores::corpus())
}

#[test]
fn cite_facts_cover_every_id_the_engine_can_resolve() {
    let view = corpus_mini_view();
    let facts = cite_facts(&view);
    let ids: Vec<&str> = facts.iter().map(|f| f.id.as_str()).collect();
    for expected in [
        "S-0001-v1",
        "S-0002-v1",
        "S-0002-v2",
        "S-0003-v1",
        "CL-CMP-0001",
        "Q-001",
        "XC-01",
    ] {
        assert!(ids.contains(&expected), "missing {expected} in {ids:?}");
    }
    // Sorted order
    let mut sorted = ids.clone();
    sorted.sort_unstable();
    assert_eq!(ids, sorted);
}

#[test]
fn cite_facts_hold_no_unit_text() {
    let view = corpus_mini_view();
    let facts = cite_facts(&view);
    let json = serde_json::to_string(&facts).expect("serialize facts");
    assert!(!json.contains("Synthetic fixture original"));
    assert!(!json.contains("Synthetic compliance reviews occur every 30 days"));
}

#[test]
fn check_facts_gives_the_same_report_as_cite_check() {
    let view = corpus_mini_view();
    let answer = "Reviews occur every 30 days [@S-0001-v1, sec. 1]. Unknown [@CL-CMP-9999].";
    let r1 = cite_check(&view, answer, None);
    let r2 = check_facts(&cite_facts(&view), &ViewEvidence::new(&view), answer, None);
    assert_eq!(r1, r2);
}

#[test]
fn cite_facts_cover_rec_and_sheet_locators() {
    let facts = vec![
        CiteFact {
            id: "S-0200-v1".to_owned(),
            kind: KeyKind::Version,
            superseded: false,
            weak: false,
            locators: LocatorFacts {
                available: true,
                pages: 0,
                labels: Vec::new(),
                tables: vec![TableFact {
                    sheet: None,
                    rows: 3,
                    columns: None,
                }],
            },
            evidence: None,
        },
        CiteFact {
            id: "S-0201-v1".to_owned(),
            kind: KeyKind::Version,
            superseded: false,
            weak: false,
            locators: LocatorFacts {
                available: true,
                pages: 0,
                labels: Vec::new(),
                tables: vec![TableFact {
                    sheet: Some("Rates".to_owned()),
                    rows: 120,
                    columns: Some(6),
                }],
            },
            evidence: None,
        },
        CiteFact {
            id: "S-0202-v1".to_owned(),
            kind: KeyKind::Version,
            superseded: false,
            weak: false,
            locators: LocatorFacts {
                available: true,
                pages: 1,
                labels: Vec::new(),
                tables: Vec::new(),
            },
            evidence: None,
        },
    ];
    let ev = MapEvidence(BTreeMap::new());

    let ok_rec = check_facts(&facts, &ev, "Row three [@S-0200-v1, rec 3].", None);
    assert_eq!(ok_rec.lines[0].verdict.status, CiteStatus::Verified);

    let bad_rec = check_facts(&facts, &ev, "Row four [@S-0200-v1, rec 4].", None);
    assert_eq!(bad_rec.lines[0].verdict.status, CiteStatus::BrokenLocator);

    let ok_sheet = check_facts(
        &facts,
        &ev,
        "In range [@S-0201-v1, sheet Rates!A1:F121].",
        None,
    );
    assert_eq!(ok_sheet.lines[0].verdict.status, CiteStatus::Verified);

    let bad_sheet = check_facts(
        &facts,
        &ev,
        "Past col [@S-0201-v1, sheet Rates!A1:G2].",
        None,
    );
    assert_eq!(bad_sheet.lines[0].verdict.status, CiteStatus::BrokenLocator);

    let unchk_rec = check_facts(&facts, &ev, "Missing tables [@S-0202-v1, rec 99999].", None);
    assert_eq!(
        unchk_rec.lines[0].verdict.status,
        CiteStatus::UncheckedLocator
    );
}

#[test]
fn precedence_runs_broken_locator_outside_superseded_weak_verified() {
    let view = corpus_mini_view();
    let ctx = ContextIds::from_ids(["S-0001-v1"]);

    // Broken locator beats outside context
    let r = cite_check(
        &view,
        "Page two [@S-0001-v1, p. 2].",
        Some(&ContextIds::from_ids(["S-0002-v2"])),
    );
    assert_eq!(r.lines[0].verdict.status, CiteStatus::BrokenLocator);

    // Outside context beats superseded and weak
    let r2 = cite_check(&view, "Old [@S-0002-v1]. Weak [@S-0003-v1].", Some(&ctx));
    assert_eq!(r2.lines[0].verdict.status, CiteStatus::OutsideContext);
    assert_eq!(r2.lines[1].verdict.status, CiteStatus::OutsideContext);

    // Without context: superseded, weak, verified
    let r3 = cite_check(
        &view,
        "Old [@S-0002-v1]. Weak [@S-0003-v1]. Good [@S-0001-v1, sec. 1].",
        None,
    );
    assert_eq!(r3.lines[0].verdict.status, CiteStatus::Superseded);
    assert_eq!(r3.lines[1].verdict.status, CiteStatus::Weak);
    assert_eq!(r3.lines[2].verdict.status, CiteStatus::Verified);
}

#[test]
fn cite_check_and_check_share_one_locator_test() {
    let view = corpus_mini_view();
    let vid = VersionId::parse("S-0001-v1").expect("vid");
    let ext = read_extraction(view.tree(), &vid).expect("extraction for S-0001-v1");
    let last_page = ext.page_count;
    let past_page = last_page + 1;

    let ok_loc = format!("p. {last_page}");
    let bad_loc = format!("p. {past_page}");
    assert!(quote::locator_resolves(&ext, &ok_loc).is_ok());
    assert_eq!(quote::locator_resolves(&ext, &bad_loc), Err(Code::Fb0304));

    let r_ok = cite_check(&view, &format!("Valid [@S-0001-v1, {ok_loc}]."), None);
    assert_eq!(r_ok.lines[0].verdict.status, CiteStatus::Verified);

    let r_bad = cite_check(&view, &format!("Invalid [@S-0001-v1, {bad_loc}]."), None);
    assert_eq!(r_bad.lines[0].verdict.status, CiteStatus::BrokenLocator);
}

// control: HG-05
#[test]
fn a_reference_outside_the_corpus_and_the_context_is_broken() {
    let view = corpus_mini_view();
    let ctx = ContextIds::from_ids(["S-0001-v1"]);
    let r = cite_check(&view, "Missing [@CL-CMP-9999].", Some(&ctx));
    assert_eq!(r.lines[0].verdict.status, CiteStatus::Broken);
    assert_eq!(r.lines[0].code, Some(Code::Fb0701));
}

#[test]
fn without_a_context_outside_context_is_never_given() {
    let view = corpus_mini_view();
    let r = cite_check(&view, "Good [@S-0001-v1, sec. 1]. Weak [@S-0003-v1].", None);
    assert!(
        r.lines
            .iter()
            .all(|l| l.verdict.status != CiteStatus::OutsideContext)
    );
}

#[test]
fn outside_context_is_not_unresolved_and_not_verified() {
    let view = corpus_mini_view();
    let ctx = ContextIds::from_ids(["S-0001-v1"]);
    let r = cite_check(
        &view,
        "Good [@S-0001-v1, sec. 1]. Other [@S-0003-v1].",
        Some(&ctx),
    );
    assert_eq!(r.lines[1].verdict.status, CiteStatus::OutsideContext);
    assert_eq!(r.unresolved, 0);
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn question_and_conflict_references_are_neutral() {
    let view = corpus_mini_view();
    let r = cite_check(
        &view,
        "Good [@S-0001-v1, sec. 1], open [@Q-001], conflict [@XC-01].",
        None,
    );
    assert_eq!(r.total, 1);
    assert_eq!(r.neutral, vec!["@Q-001", "@XC-01"]);
    assert!(r.uncited.is_empty());
}

#[test]
fn uncited_sentences_are_flagged() {
    let view = corpus_mini_view();
    let r = cite_check(
        &view,
        "Good [@S-0001-v1, sec. 1]. Uncited sentence here.",
        None,
    );
    assert_eq!(r.uncited, vec!["Uncited sentence here."]);
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn the_abstention_phrase_is_allowed_in_any_case_with_or_without_the_full_stop() {
    let view = corpus_mini_view();
    let r = cite_check(
        &view,
        "Good [@S-0001-v1, sec. 1]. not established in the library. NOT ESTABLISHED IN THE LIBRARY",
        None,
    );
    assert_eq!(r.abstentions, 2);
    assert!(r.uncited.is_empty());
}

#[test]
fn tolerant_forms_are_flagged_non_canonical() {
    let view = corpus_mini_view();
    let r = cite_check(
        &view,
        "No space [@S-0001-v1, p.1]. Broken no at [CL-CMP-9999].",
        None,
    );
    assert!(r.lines[0].non_canonical);
    assert_eq!(r.lines[0].verdict.status, CiteStatus::Verified);
    assert_eq!(r.lines[0].code, None);

    assert!(r.lines[1].non_canonical);
    assert_eq!(r.lines[1].verdict.status, CiteStatus::Broken);
    assert_eq!(r.lines[1].code, Some(Code::Fb0701));
    let txt = r.to_text();
    assert!(txt.contains("FB0701"));
    assert!(txt.contains("FB0706"));
}

#[test]
fn an_ai_note_is_weak() {
    let facts = vec![CiteFact {
        id: "cmp-note-001".to_owned(),
        kind: KeyKind::Note,
        superseded: false,
        weak: true,
        locators: LocatorFacts::default(),
        evidence: None,
    }];
    let ev = MapEvidence(BTreeMap::new());
    let r = check_facts(&facts, &ev, "Note [@cmp-note-001].", None);
    assert_eq!(r.lines[0].verdict.status, CiteStatus::Weak);
    assert_eq!(r.lines[0].code, Some(Code::Fb0704));
}

#[test]
fn one_verified_citation_lifts_the_refusal() {
    let view = corpus_mini_view();
    let r = cite_check(&view, "Good [@S-0001-v1, sec. 1]. Weak [@S-0003-v1].", None);
    assert!(!r.nothing_verifies());
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn an_answer_of_only_abstentions_exits_0() {
    let view = corpus_mini_view();
    let r = cite_check(&view, strings::abstention(), None);
    assert!(!r.nothing_verifies());
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn nothing_verifies_is_fb0707_and_exit_1() {
    let view = corpus_mini_view();
    let r = cite_check(&view, "The review runs every 30 days.", None);
    assert!(r.nothing_verifies());
    assert_eq!(r.exit_code(), 1);
    assert_eq!(r.verdict_str(), "refused");
    assert!(r.to_text().contains(strings::refusal()));
}

#[test]
fn sentence_splitting_keeps_locators_whole() {
    let s = split(
        "See [@S-0001-v1, p. 14] and sec. 2 and pp. 1-2 and no. 3 for 3.14 percent. Next sentence.",
    );
    assert_eq!(s.len(), 2);
    assert!(s[0].text.contains("p. 14"));
    assert!(s[0].text.contains("3.14"));
    assert_eq!(s[1].text, "Next sentence.");
}

#[test]
fn cite_check_never_panics_on_random_and_mutated_answers() {
    let view = corpus_mini_view();
    let ctx = ContextIds::from_ids(["S-0001-v1"]);
    let mut r = rng::Rng::new(1);

    for _ in 0..200 {
        let len = (r.next_u64() % 193) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| (r.next_u64() & 0xff) as u8).collect();
        let s = String::from_utf8_lossy(&bytes);
        let _ = split(&s);
        let _ = cite_check(&view, &s, None);
        let _ = cite_check(&view, &s, Some(&ctx));
    }

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/handoff");
    for name in ["answer-mixed.txt", "answer-abstains.txt"] {
        let orig = std::fs::read(root.join(name)).expect("read fixture");
        for i in 0..orig.len() {
            let mut flipped = orig.clone();
            flipped[i] ^= 0x55;
            let sf = String::from_utf8_lossy(&flipped);
            let _ = split(&sf);
            let _ = cite_check(&view, &sf, None);
            let _ = cite_check(&view, &sf, Some(&ctx));

            let mut deleted = orig.clone();
            deleted.remove(i);
            let sd = String::from_utf8_lossy(&deleted);
            let _ = split(&sd);
            let _ = cite_check(&view, &sd, None);
            let _ = cite_check(&view, &sd, Some(&ctx));
        }
    }
}

#[test]
fn missing_facts_never_verify_a_locator() {
    let view = corpus_mini_view();
    let r = cite_check(&view, "Missing extraction [@S-0002-v2, sec. 3].", None);
    assert_eq!(r.lines[0].verdict.locator, FactVerdict::Unchecked);
    assert_eq!(r.lines[0].verdict.status, CiteStatus::UncheckedLocator);
    assert_eq!(r.exit_code(), 1);
}

#[test]
fn quote_mismatch_cannot_be_verified() {
    let view = corpus_mini_view();
    let r = cite_check(
        &view,
        "The rule says \"Synthetic compliance reviews occur every 45 days\" [@S-0001-v1, sec. 1].",
        None,
    );
    assert_eq!(r.lines[0].verdict.quote, FactVerdict::Mismatch);
    assert_eq!(r.lines[0].verdict.status, CiteStatus::QuoteMismatch);
    assert_eq!(r.exit_code(), 1);
}

#[derive(Debug, Deserialize)]
struct SharedFile {
    cases: Vec<SharedCase>,
}

#[derive(Debug, Deserialize)]
struct SharedCase {
    id: String,
    facts: Vec<CiteFact>,
    evidence: BTreeMap<String, String>,
    answer: String,
    context: Option<Vec<String>>,
    expect: SharedExpect,
}

#[derive(Debug, Deserialize)]
struct SharedExpect {
    status: CiteStatus,
    source_exists: bool,
    locator: FactVerdict,
    quote: FactVerdict,
    code: Option<String>,
    non_canonical: bool,
    unresolved: usize,
    exit: u8,
}

#[test]
fn shared_citation_facts_vectors_pass() {
    let raw = include_str!("../../../tests/fixtures/handoff/citation-facts.json");
    let file: SharedFile = serde_json::from_str(raw).expect("parse citation-facts.json");
    for case in &file.cases {
        let ev = MapEvidence(case.evidence.clone());
        let ctx = case
            .context
            .as_ref()
            .map(|ids| ContextIds::from_ids(ids.iter().cloned()));
        let report = check_facts(&case.facts, &ev, &case.answer, ctx.as_ref());
        assert_eq!(report.lines.len(), 1, "case {}", case.id);
        let line = &report.lines[0];
        assert_eq!(line.verdict.status, case.expect.status, "case {}", case.id);
        assert_eq!(
            line.verdict.source_exists, case.expect.source_exists,
            "case {}",
            case.id
        );
        assert_eq!(
            line.verdict.locator, case.expect.locator,
            "case {}",
            case.id
        );
        assert_eq!(line.verdict.quote, case.expect.quote, "case {}", case.id);
        assert_eq!(
            line.code.map(|c| c.id().to_owned()),
            case.expect.code,
            "case {}",
            case.id
        );
        assert_eq!(
            line.non_canonical, case.expect.non_canonical,
            "case {}",
            case.id
        );
        assert_eq!(
            report.unresolved, case.expect.unresolved,
            "case {}",
            case.id
        );
        assert_eq!(report.exit_code(), case.expect.exit, "case {}", case.id);
    }
}
