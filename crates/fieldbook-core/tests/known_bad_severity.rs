//! Verify that the known-bad cases for `FB0308` and `FB0309` in `tests/known-bad/cases.toml`
//! report error-level diagnostics through `fieldbook_core::check::run`.

use fieldbook_core::check::{Host, Options, Severity, Tree};
use fieldbook_core::date::CivilDate;
use fieldbook_core::hash::sha256_hex;
use serde::Deserialize;

const CASES_TOML: &str = include_str!("../../../tests/known-bad/cases.toml");
const FIXTURE_TODAY: &str = include_str!("../../../tests/fixtures/corpus-mini/TODAY");

const CORPUS_FILES: &[(&str, &[u8])] = &[
    (
        "corpus/AGENTS.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/AGENTS.md"),
    ),
    (
        "corpus/ASSISTANT.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/ASSISTANT.md"),
    ),
    (
        "corpus/changes.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/changes.md"),
    ),
    (
        "corpus/corpus.toml",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/corpus.toml"),
    ),
    (
        "corpus/eval/regression.toml",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/eval/regression.toml"),
    ),
    (
        "corpus/pages/compliance/business-systems/cmp-clause-9900-101.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-clause-9900-101.md"
        ),
    ),
    (
        "corpus/pages/compliance/business-systems/cmp-onboarding-checklist.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-onboarding-checklist.md"
        ),
    ),
    (
        "corpus/pages/compliance/business-systems/cmp-review-steps.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-review-steps.md"
        ),
    ),
    (
        "corpus/pages/compliance/business-systems/cmp-system-review.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-system-review.md"
        ),
    ),
    (
        "corpus/pages/compliance/business-systems/cmp-withhold-case.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-withhold-case.md"
        ),
    ),
    (
        "corpus/pages/estimating/pricing/est-baseline-template.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/estimating/pricing/est-baseline-template.md"
        ),
    ),
    (
        "corpus/pages/estimating/pricing/est-calc-01.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/estimating/pricing/est-calc-01.md"
        ),
    ),
    (
        "corpus/pages/estimating/pricing/est-rate-reference.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/estimating/pricing/est-rate-reference.md"
        ),
    ),
    (
        "corpus/pages/estimating/pricing/est-rate-window-brief.md",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/pages/estimating/pricing/est-rate-window-brief.md"
        ),
    ),
    (
        "corpus/pipeline/rules.toml",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/pipeline/rules.toml"),
    ),
    (
        "corpus/registers/claims.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/claims.csv"),
    ),
    (
        "corpus/registers/conflicts.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/conflicts.csv"),
    ),
    (
        "corpus/registers/glossary.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/glossary.csv"),
    ),
    (
        "corpus/registers/questions.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/questions.csv"),
    ),
    (
        "corpus/registers/sources.csv",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/registers/sources.csv"),
    ),
    (
        "corpus/scan-allow.toml",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/scan-allow.toml"),
    ),
    (
        "corpus/sources/text/S-0001-v1/extraction.toml",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/sources/text/S-0001-v1/extraction.toml"
        ),
    ),
    (
        "corpus/sources/text/S-0001-v1/p0001.txt",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/sources/text/S-0001-v1/p0001.txt"
        ),
    ),
    (
        "corpus/templates/brief.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/templates/brief.md"),
    ),
    (
        "corpus/templates/concept.md",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/templates/concept.md"),
    ),
    (
        "corpus/templates/workbooks/90-day-plan.csv",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/templates/workbooks/90-day-plan.csv"
        ),
    ),
    (
        "corpus/templates/workbooks/assumption-register.csv",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/templates/workbooks/assumption-register.csv"
        ),
    ),
    (
        "corpus/templates/workbooks/discovery-log.csv",
        include_bytes!(
            "../../../tests/fixtures/corpus-mini/corpus/templates/workbooks/discovery-log.csv"
        ),
    ),
];

const ORIGINALS: &[(&str, &[u8])] = &[
    (
        "corpus/sources/public/S-0001-v1.txt",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0001-v1.txt"),
    ),
    (
        "corpus/sources/public/S-0002-v2.txt",
        include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0002-v2.txt"),
    ),
];

#[derive(Debug, Deserialize)]
struct CasesFile {
    #[serde(default, rename = "case")]
    cases: Vec<KnownBadCase>,
}

#[derive(Debug, Deserialize)]
struct KnownBadCase {
    code: String,
    #[serde(default)]
    strict: bool,
    at: String,
    #[serde(default)]
    edits: Vec<CaseEdit>,
}

#[derive(Debug, Deserialize)]
struct CaseEdit {
    path: String,
    #[serde(default)]
    find: Option<String>,
    #[serde(default)]
    replace: Option<String>,
}

fn corpus_mini_tree() -> Tree {
    let mut tree = Tree::new();
    for &(path, bytes) in CORPUS_FILES {
        tree.insert_bytes(path, bytes.to_vec());
    }
    for &(path, bytes) in ORIGINALS {
        tree.insert_original(path, sha256_hex(bytes), bytes.len() as u64);
    }
    tree
}

fn apply_find_replace(tree: &mut Tree, edit: &CaseEdit) -> Result<(), String> {
    let find = edit
        .find
        .as_deref()
        .ok_or_else(|| format!("edit on `{}` missing `find`", edit.path))?;
    let replace = edit
        .replace
        .as_deref()
        .ok_or_else(|| format!("edit on `{}` missing `replace`", edit.path))?;
    let bytes = tree
        .get_bytes(&edit.path)
        .ok_or_else(|| format!("path `{}` not found in corpus-mini tree", edit.path))?;
    let text =
        std::str::from_utf8(bytes).map_err(|err| format!("`{}` is not UTF-8: {err}", edit.path))?;
    let matches = text.matches(find).count();
    if matches != 1 {
        return Err(format!(
            "`{find}` in `{}` matched {matches} times (expected 1)",
            edit.path
        ));
    }
    let updated = text.replacen(find, replace, 1);
    tree.insert_bytes(&edit.path, updated.into_bytes());
    Ok(())
}

#[test]
fn known_bad_fb0308_and_fb0309_report_an_error() {
    let parsed: CasesFile = toml::from_str(CASES_TOML).expect("parse tests/known-bad/cases.toml");
    let today = CivilDate::parse(FIXTURE_TODAY.trim()).expect("valid corpus-mini TODAY");
    let base = corpus_mini_tree();

    let clean = fieldbook_core::check::run(&Host::new(base.clone(), today), &Options::new(true));
    assert!(
        clean.diagnostics.is_empty(),
        "corpus-mini base fixture must be strict-clean, got:\n{}",
        clean.render_text()
    );

    for target_code in ["FB0308", "FB0309"] {
        let case = parsed
            .cases
            .iter()
            .find(|c| c.code == target_code)
            .unwrap_or_else(|| panic!("missing known-bad case for {target_code}"));
        assert!(
            !case.strict,
            "known-bad case {target_code} must fail without --strict"
        );

        let mut tree = base.clone();
        for edit in &case.edits {
            if let Err(err) = apply_find_replace(&mut tree, edit) {
                panic!("failed to apply edit for {target_code}: {err}");
            }
        }

        let report = fieldbook_core::check::run(&Host::new(tree, today), &Options::new(false));
        assert!(
            !report.is_ok(),
            "{target_code} must produce at least one error, got:\n{}",
            report.render_text()
        );
        let matching: Vec<_> = report
            .diagnostics
            .iter()
            .filter(|d| d.code.id() == target_code)
            .collect();
        assert_eq!(
            matching.len(),
            1,
            "expected one {target_code} diagnostic, got:\n{}",
            report.render_text()
        );
        assert_eq!(
            matching[0].severity,
            Severity::Error,
            "{target_code} must be reported at error severity, got:\n{}",
            report.render_text()
        );
        assert_eq!(
            format!("{}:{}", matching[0].path, matching[0].line),
            case.at,
            "{target_code} location mismatch"
        );
        assert_eq!(
            report.diagnostics.len(),
            1,
            "{target_code} raised unexpected extra diagnostics:\n{}",
            report.render_text()
        );
    }
}
