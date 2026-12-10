//! Integration tests for `csv-rows` extraction and `cite_check` table locator facts.

use fieldbook_core::assist::{CiteStatus, cite_check, cite_facts};
use fieldbook_core::audit::Now;
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::{Host, Options, Tree, load};
use fieldbook_core::date::CivilDate;
use fieldbook_core::egress::{Decision, Dest, LabelledView, Shipped, check};
use fieldbook_core::policy::EffectivePolicy;

const CORPUS_TOML: &str = include_str!("../../../tests/fixtures/corpus-mini/corpus/corpus.toml");
const ASSISTANT_MD: &str = include_str!("../../../tests/fixtures/corpus-mini/corpus/ASSISTANT.md");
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
const S_0001_V1_TXT: &[u8] =
    include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0001-v1.txt");
const S_0002_V2_TXT: &[u8] =
    include_bytes!("../../../tests/fixtures/corpus-mini/corpus/sources/public/S-0002-v2.txt");
const PAGE_MD: &str = include_str!(
    "../../../tests/fixtures/corpus-mini/corpus/pages/compliance/business-systems/cmp-system-review.md"
);

const CSV_ORIGINAL: &[u8] = include_bytes!("../../../tests/fixtures/extract/csv-rows/original.csv");
const CSV_EXTRACTION_TOML: &[u8] =
    include_bytes!("../../../tests/fixtures/extract/csv-rows/expected/extraction.toml");
const CSV_P0001: &[u8] =
    include_bytes!("../../../tests/fixtures/extract/csv-rows/expected/p0001.txt");
const CSV_P0002: &[u8] =
    include_bytes!("../../../tests/fixtures/extract/csv-rows/expected/p0002.txt");
const CSV_P0003: &[u8] =
    include_bytes!("../../../tests/fixtures/extract/csv-rows/expected/p0003.txt");

#[test]
fn cite_check_rec_beyond_row_count_is_broken_locator() {
    let orig_sha = fieldbook_core::hash::sha256_hex(CSV_ORIGINAL);
    let mut tree = Tree::new();
    for dir in [
        "corpus",
        "corpus/eval",
        "corpus/registers",
        "corpus/sources",
        "corpus/sources/public",
        "corpus/sources/text",
        "corpus/sources/text/S-0099-v1",
        "corpus/pages",
        "corpus/pages/compliance",
        "corpus/pages/compliance/business-systems",
    ] {
        tree.insert_dir(dir);
    }
    tree.insert_bytes("corpus/corpus.toml", CORPUS_TOML.as_bytes());
    tree.insert_bytes("corpus/ASSISTANT.md", ASSISTANT_MD.as_bytes());
    tree.insert_bytes("corpus/changes.md", CHANGES_MD.as_bytes());
    let sources = format!(
        "{SOURCES_CSV}S-0099,1,synthetic-csv,Synthetic CSV,Synthetic Board,primary_law,primary_evidence,A,\"Synthetic, no restrictions\",,,S-0099-v1.csv,{orig_sha},2026-01-01,,2026-02-01,2026-02-01,active,,V2,public,,Synthetic test,,,,,\n"
    );
    tree.insert_bytes("corpus/registers/sources.csv", sources.as_bytes());
    tree.insert_bytes("corpus/registers/claims.csv", CLAIMS_CSV.as_bytes());
    tree.insert_bytes("corpus/registers/questions.csv", QUESTIONS_CSV.as_bytes());
    tree.insert_bytes("corpus/registers/conflicts.csv", CONFLICTS_CSV.as_bytes());
    tree.insert_bytes("corpus/registers/glossary.csv", GLOSSARY_CSV.as_bytes());
    tree.insert_bytes("corpus/sources/public/S-0001-v1.txt", S_0001_V1_TXT);
    tree.insert_bytes("corpus/sources/public/S-0002-v2.txt", S_0002_V2_TXT);
    tree.insert_bytes("corpus/sources/public/S-0099-v1.csv", CSV_ORIGINAL);
    tree.insert_bytes(
        "corpus/sources/text/S-0099-v1/extraction.toml",
        CSV_EXTRACTION_TOML,
    );
    tree.insert_bytes("corpus/sources/text/S-0099-v1/p0001.txt", CSV_P0001);
    tree.insert_bytes("corpus/sources/text/S-0099-v1/p0002.txt", CSV_P0002);
    tree.insert_bytes("corpus/sources/text/S-0099-v1/p0003.txt", CSV_P0003);
    tree.insert_bytes(
        "corpus/pages/compliance/business-systems/cmp-system-review.md",
        PAGE_MD.as_bytes(),
    );

    let today = CivilDate::parse("2026-03-01").unwrap();
    let (model, report) = load(&Host::new(tree, today), &Options::new(false));
    assert!(
        report.is_ok(),
        "corpus must load cleanly:\n{}",
        report.render_text()
    );
    let eff = EffectivePolicy::floor(false);
    let now = Now::new(today, 0).unwrap();
    let Decision::Allowed(allowed) = check(&eff, &Dest::Handoff, None, None, now, Shipped::Never)
    else {
        panic!("handoff decision must be allowed");
    };
    let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());

    let facts = cite_facts(&view);
    let csv_fact = facts
        .iter()
        .find(|f| f.id == "S-0099-v1")
        .expect("S-0099-v1 cite fact");
    let loc_facts = &csv_fact.locators;
    assert_eq!(loc_facts.tables.len(), 1);
    assert_eq!(loc_facts.tables[0].sheet, None);
    assert_eq!(loc_facts.tables[0].rows, 120);
    assert_eq!(loc_facts.tables[0].columns, None);

    let ok_report = cite_check(&view, "Item 120 is listed [@S-0099-v1, rec 120].", None);
    assert_eq!(ok_report.lines.len(), 1);
    assert_ne!(ok_report.lines[0].verdict.status, CiteStatus::BrokenLocator);

    let bad_report = cite_check(&view, "Item 121 is listed [@S-0099-v1, rec 121].", None);
    assert_eq!(bad_report.lines.len(), 1);
    assert_eq!(
        bad_report.lines[0].verdict.status,
        CiteStatus::BrokenLocator
    );
}
