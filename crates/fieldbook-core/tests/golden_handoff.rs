//! Golden seed tests for `assist::cite_check` (`handoff-cite-check` step 9).

#![expect(
    clippy::disallowed_methods,
    reason = "Golden tests load corpus-mini from disk"
)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use fieldbook_core::assist::{CiteStatus, ContextIds, FactVerdict, cite_check};
use fieldbook_core::audit::Now;
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::{Entry, Host, Options, Tree, load};
use fieldbook_core::date::CivilDate;
use fieldbook_core::egress::{self, Decision, Dest, LabelledView};
use fieldbook_core::policy::EffectivePolicy;
use serde::Deserialize;

const SEED_JSON: &str = include_str!("../../../tests/golden/handoff/seed-cite-check.json");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedFile {
    kind: String,
    version: u32,
    cases: Vec<SeedCase>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedCase {
    id: String,
    answer: String,
    #[serde(default)]
    context: Option<Vec<String>>,
    expect: SeedExpect,
    #[expect(dead_code, reason = "Human-readable note field in golden seed JSON")]
    note: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedExpect {
    citations: Vec<SeedCitation>,
    neutral: Vec<String>,
    uncited: Vec<String>,
    abstentions: usize,
    unresolved: usize,
    total: usize,
    nothing_verifies: bool,
    exit: u8,
    summary: Option<String>,
    #[serde(default)]
    verdict: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SeedCitation {
    reference: String,
    status: CiteStatus,
    source_exists: bool,
    #[serde(default)]
    locator: Option<FactVerdict>,
    #[serde(default)]
    quote: Option<FactVerdict>,
    #[serde(default)]
    code: Option<String>,
    non_canonical: bool,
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
fn seed_cases_pass() {
    let seed: SeedFile = serde_json::from_str(SEED_JSON).expect("parse seed-cite-check.json");
    assert_eq!(seed.kind, "cite-check");
    assert_eq!(seed.version, 1);
    assert!(
        seed.cases.len() >= 20,
        "expected at least 20 seed cases, found {}",
        seed.cases.len()
    );

    let view = corpus_mini_view();
    let mut failures: Vec<String> = Vec::new();

    for case in &seed.cases {
        let ctx = case
            .context
            .as_ref()
            .map(|ids| ContextIds::from_ids(ids.iter().cloned()));
        let report = cite_check(&view, &case.answer, ctx.as_ref());

        let mut errs = Vec::new();
        if report.lines.len() != case.expect.citations.len() {
            errs.push(format!(
                "citations len: got {}, want {}",
                report.lines.len(),
                case.expect.citations.len()
            ));
        } else {
            for (i, (got, want)) in report
                .lines
                .iter()
                .zip(case.expect.citations.iter())
                .enumerate()
            {
                if got.verdict.reference != want.reference {
                    errs.push(format!(
                        "cit[{i}].reference: got {:?}, want {:?}",
                        got.verdict.reference, want.reference
                    ));
                }
                if got.verdict.status != want.status {
                    errs.push(format!(
                        "cit[{i}].status: got {:?}, want {:?}",
                        got.verdict.status, want.status
                    ));
                }
                if got.verdict.source_exists != want.source_exists {
                    errs.push(format!(
                        "cit[{i}].source_exists: got {}, want {}",
                        got.verdict.source_exists, want.source_exists
                    ));
                }
                if let Some(wloc) = want.locator
                    && got.verdict.locator != wloc
                {
                    errs.push(format!(
                        "cit[{i}].locator: got {:?}, want {:?}",
                        got.verdict.locator, wloc
                    ));
                }
                if let Some(wq) = want.quote
                    && got.verdict.quote != wq
                {
                    errs.push(format!(
                        "cit[{i}].quote: got {:?}, want {:?}",
                        got.verdict.quote, wq
                    ));
                }
                let got_code = got.code.map(|c| c.id().to_owned());
                if got_code != want.code {
                    errs.push(format!(
                        "cit[{i}].code: got {:?}, want {:?}",
                        got_code, want.code
                    ));
                }
                if got.non_canonical != want.non_canonical {
                    errs.push(format!(
                        "cit[{i}].non_canonical: got {}, want {}",
                        got.non_canonical, want.non_canonical
                    ));
                }
            }
        }
        if report.neutral != case.expect.neutral {
            errs.push(format!(
                "neutral: got {:?}, want {:?}",
                report.neutral, case.expect.neutral
            ));
        }
        if report.uncited != case.expect.uncited {
            errs.push(format!(
                "uncited: got {:?}, want {:?}",
                report.uncited, case.expect.uncited
            ));
        }
        if report.abstentions != case.expect.abstentions {
            errs.push(format!(
                "abstentions: got {}, want {}",
                report.abstentions, case.expect.abstentions
            ));
        }
        if report.unresolved != case.expect.unresolved {
            errs.push(format!(
                "unresolved: got {}, want {}",
                report.unresolved, case.expect.unresolved
            ));
        }
        if report.total != case.expect.total {
            errs.push(format!(
                "total: got {}, want {}",
                report.total, case.expect.total
            ));
        }
        if report.nothing_verifies() != case.expect.nothing_verifies {
            errs.push(format!(
                "nothing_verifies: got {}, want {}",
                report.nothing_verifies(),
                case.expect.nothing_verifies
            ));
        }
        if report.exit_code() != case.expect.exit {
            errs.push(format!(
                "exit: got {}, want {}",
                report.exit_code(),
                case.expect.exit
            ));
        }
        if report.unresolved_summary() != case.expect.summary {
            errs.push(format!(
                "summary: got {:?}, want {:?}",
                report.unresolved_summary(),
                case.expect.summary
            ));
        }
        if let Some(ref wv) = case.expect.verdict
            && report.verdict_str() != wv.as_str()
        {
            errs.push(format!(
                "verdict: got {}, want {}",
                report.verdict_str(),
                wv
            ));
        }

        if !errs.is_empty() {
            failures.push(format!("{}: {}", case.id, errs.join("; ")));
        }
    }

    assert!(
        failures.is_empty(),
        "seed cases failed:\n{}",
        failures.join("\n")
    );
}

#[test]
fn every_code_from_fb0701_to_fb0707_has_a_seed_case() {
    let seed: SeedFile = serde_json::from_str(SEED_JSON).expect("parse seed-cite-check.json");
    let view = corpus_mini_view();
    let mut seen: BTreeSet<&'static str> = BTreeSet::new();

    for case in &seed.cases {
        let ctx = case
            .context
            .as_ref()
            .map(|ids| ContextIds::from_ids(ids.iter().cloned()));
        let report = cite_check(&view, &case.answer, ctx.as_ref());
        for line in &report.lines {
            if let Some(code) = line.code {
                seen.insert(code.id());
            }
            if line.non_canonical {
                seen.insert("FB0706");
            }
        }
        if !report.uncited.is_empty() {
            seen.insert("FB0705");
        }
        if report.nothing_verifies() {
            seen.insert("FB0707");
        }
    }

    for code in [
        "FB0701", "FB0702", "FB0703", "FB0704", "FB0705", "FB0706", "FB0707",
    ] {
        assert!(
            seen.contains(code),
            "expected at least one seed case to exercise {code}; seen: {seen:?}"
        );
    }
}
