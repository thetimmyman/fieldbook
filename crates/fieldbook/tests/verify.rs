//! Integration tests for `fieldbook verify` (`verify-status-fmt`), each on a temporary copy of
//! `tests/fixtures/corpus-mini`.

#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration tests prepare temporary fixtures and inspect written files and journal state"
)]

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use fieldbook::World;
use fieldbook_core::CivilDate;
use fieldbook_core::audit::Role;
use fieldbook_core::check::{Host, Options, load};
use fieldbook_core::schema::table::{Table, read as read_csv, write as write_csv};
use fieldbook_core::verify::Refusal;
use serde_json::Value;

use fieldbook::io::journal::{set_fail_after_end_append, set_fail_before_begin_append};
use support::faulty::{Fault, FaultKind, FaultyWorld};
use support::temp_copy;
use support::world::TestWorld;

const TODAY: &str = "2026-03-01";

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini")
}

fn svec(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| (*s).to_owned()).collect()
}

fn run(world: &dyn World, args: &[&str]) -> fieldbook::Outcome {
    fieldbook::run(&svec(args), world)
}

fn audit_show_json(world: &dyn World, extra: &[&str]) -> Value {
    let mut args = vec!["audit", "show", "--json"];
    args.extend_from_slice(extra);
    let out = run(world, &args);
    assert_eq!(out.code, 0, "audit show failed: {}", out.stderr);
    serde_json::from_str(&out.stdout).unwrap_or_else(|e| panic!("parse audit show json: {e}"))
}

fn events_of(world: &dyn World, kind: &str) -> Vec<Value> {
    audit_show_json(world, &["--kind", kind])["events"]
        .as_array()
        .expect("events array")
        .clone()
}

fn count(world: &dyn World, kind: &str) -> usize {
    events_of(world, kind).len()
}

fn table_at(root: &Path, rel: &str) -> Table {
    read_csv(&std::fs::read(root.join(rel)).expect("read register")).expect("parse register")
}

/// The cells of the row whose first cell is `id`, keyed by column name.
fn row(root: &Path, rel: &str, id: &str) -> BTreeMap<String, String> {
    let table = table_at(root, rel);
    let found = table
        .rows
        .iter()
        .find(|r| r.cells.first().is_some_and(|c| c == id))
        .unwrap_or_else(|| panic!("no row `{id}` in {rel}"));
    table
        .header
        .cells
        .iter()
        .cloned()
        .zip(found.cells.iter().cloned())
        .collect()
}

fn read_bytes(root: &Path, rel: &str) -> Option<Vec<u8>> {
    std::fs::read(root.join(rel)).ok()
}

fn corpus_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, base: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in std::fs::read_dir(dir).expect("read dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                walk(&path, base, out);
            } else {
                let rel = path
                    .strip_prefix(base)
                    .expect("under base")
                    .to_string_lossy()
                    .replace('\\', "/");
                out.insert(rel, std::fs::read(&path).expect("read file"));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&root.join("corpus"), root, &mut out);
    out
}

fn world_with_role(root: &Path, role: Option<&str>) -> TestWorld {
    let state_dir = root.join(".fieldbook");
    std::fs::create_dir_all(&state_dir).expect("create .fieldbook");
    let content = match role {
        Some(r) => format!("role = \"{r}\"\n"),
        None => String::new(),
    };
    std::fs::write(state_dir.join("settings.toml"), content).expect("write settings.toml");
    let world = TestWorld::new(root);
    world.set_stdin_terminal(true);
    world
}

fn answer(world: &TestWorld, line: &str) {
    world.push_input_line(line);
}

fn verify_args<'a>(claim: &'a str, on: &'a str) -> Vec<&'a str> {
    vec!["verify", claim, "--on", on]
}

fn claims_bytes(root: &Path) -> Option<Vec<u8>> {
    read_bytes(root, "corpus/registers/claims.csv")
}

fn edit_cell(root: &Path, rel: &str, key: &str, column: &str, value: &str) {
    let mut table = table_at(root, rel);
    let col_idx = table
        .header
        .cells
        .iter()
        .position(|c| c == column)
        .unwrap_or_else(|| panic!("column `{column}` not in {rel}"));
    let target_row = table
        .rows
        .iter_mut()
        .find(|r| r.cells.first().is_some_and(|c| c == key))
        .unwrap_or_else(|| panic!("no row `{key}` in {rel}"));
    if col_idx < target_row.cells.len() {
        target_row.cells[col_idx] = value.to_owned();
    } else {
        target_row.cells.resize(col_idx + 1, String::new());
        target_row.cells[col_idx] = value.to_owned();
    }
    std::fs::write(root.join(rel), write_csv(&table)).expect("write register");
}

#[test]
fn yes_writes_exactly_the_three_cells() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before_table = table_at(root, "corpus/registers/claims.csv");

    let world = world_with_role(root, Some("owner"));
    answer(&world, "yes");

    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.lines().count(), 1);
    assert!(out.stdout.contains("CL-CMP-0002"));
    assert!(out.stdout.contains(TODAY));
    assert!(
        out.stderr
            .lines()
            .all(|l| l.starts_with("fieldbook: no verified backup yet")),
        "expected empty stderr, got: {}",
        out.stderr
    );

    let prompts = world.prompts();
    assert_eq!(prompts.len(), 1, "prompt must be flushed exactly once");
    let p = &prompts[0];
    assert!(p.contains("CL-CMP-0002"));
    assert!(p.contains("Synthetic withholding threshold is 5 percent of billed amounts."));
    assert!(p.contains("sec. 2"));
    assert!(p.contains("Synthetic withholding threshold is 5 percent."));
    assert!(p.contains("S-0001-v1"));
    let trimmed_prompt = p.trim_end();
    assert!(
        trimmed_prompt.ends_with("Type yes") || trimmed_prompt.ends_with("Type yes:"),
        "prompt must end with 'Type yes', got: {trimmed_prompt:?}"
    );

    let after_table = table_at(root, "corpus/registers/claims.csv");
    assert_eq!(before_table.rows.len(), after_table.rows.len());
    let header = &before_table.header.cells;
    for (b_row, a_row) in before_table.rows.iter().zip(&after_table.rows) {
        let id = b_row.cells.first().expect("id cell");
        for (idx, col_name) in header.iter().enumerate() {
            let b_val = &b_row.cells[idx];
            let a_val = &a_row.cells[idx];
            if id == "CL-CMP-0002" && col_name == "verification" {
                assert_eq!(a_val, "primary_source_supported");
                assert_ne!(b_val, a_val);
            } else if id == "CL-CMP-0002" && col_name == "verified_on" {
                assert_eq!(a_val, TODAY);
                assert_ne!(b_val, a_val);
            } else if id == "CL-CMP-0002" && col_name == "verified_by_role" {
                assert_eq!(a_val, "owner");
                assert_ne!(b_val, a_val);
            } else {
                assert_eq!(
                    b_val, a_val,
                    "cell mismatch for row {id} in column {col_name}: before={b_val:?}, after={a_val:?}"
                );
            }
        }
    }
}

#[test]
fn no_writes_nothing() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before_bytes = claims_bytes(root);

    let world = world_with_role(root, Some("owner"));
    answer(&world, "no");

    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 1);
    assert_eq!(claims_bytes(root), before_bytes);
    assert_eq!(count(&world, "write.begin"), 0);

    // Empty line (no input) behaves the same.
    let tmp2 = temp_copy(&fixture_root());
    let root2 = tmp2.path();
    let before_bytes2 = claims_bytes(root2);

    let world2 = world_with_role(root2, Some("owner"));
    answer(&world2, "");

    let out2 = run(&world2, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out2.code, 1);
    assert_eq!(claims_bytes(root2), before_bytes2);
    assert_eq!(count(&world2, "write.begin"), 0);
}

#[test]
fn stdin_not_a_terminal_exits_2_and_writes_nothing() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = corpus_files(root);

    let world = TestWorld::new(root);
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 2);
    assert!(
        out.stderr
            .contains("verify needs a terminal; it is for the owner at home")
    );
    assert!(out.stdout.is_empty());
    assert_eq!(corpus_files(root), before);
    assert!(!root.join(".fieldbook").exists());
}

#[test]
fn verify_without_a_role_prints_the_line_and_exits_2() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = corpus_files(root);

    let world = world_with_role(root, None);
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 2);
    assert!(
        out.stderr
            .contains("verify needs a role: add the line role = \"owner\"")
    );
    assert!(out.stderr.contains("or `role = \"lead\"`"));
    assert!(out.stdout.is_empty());
    assert_eq!(corpus_files(root), before);
    assert!(world.prompts().is_empty());
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn an_unknown_id_exits_1() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-9999", TODAY));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("no claim"));
    assert_eq!(corpus_files(root), before);
    assert!(world.prompts().is_empty());
}

#[test]
fn a_tier_c_source_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    edit_cell(
        root,
        "corpus/registers/sources.csv",
        "S-0001",
        "authority_tier",
        "C",
    );
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("FB0209"));
    assert!(out.stderr.contains("cannot supply primary support"));
    assert!(world.prompts().is_empty());
    assert_eq!(corpus_files(root), before);
}

#[test]
fn a_missing_source_version_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    edit_cell(
        root,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "version",
        "9",
    );
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("FB0209"));
    assert!(world.prompts().is_empty());
    assert_eq!(corpus_files(root), before);
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn a_generated_synthesis_source_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    edit_cell(
        root,
        "corpus/registers/sources.csv",
        "S-0001",
        "source_role",
        "generated_synthesis",
    );
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("FB0209"));
    assert!(world.prompts().is_empty());
    assert_eq!(corpus_files(root), before);
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn a_quarantined_version_is_refused() {
    // "quarantined" and "withdrawn" are both valid non-active Lifecycle variants;
    // verify plans under the model and refuses directly with FB0213.
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    edit_cell(
        root,
        "corpus/registers/sources.csv",
        "S-0001",
        "lifecycle",
        "quarantined",
    );
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("FB0213"));
    assert!(world.prompts().is_empty());
    assert_eq!(corpus_files(root), before);
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn a_withdrawn_version_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    edit_cell(
        root,
        "corpus/registers/sources.csv",
        "S-0001",
        "lifecycle",
        "withdrawn",
    );
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("FB0213"));
    assert!(world.prompts().is_empty());
    assert_eq!(corpus_files(root), before);
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn an_as_of_after_the_date_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    let out = run(&world, &verify_args("CL-CMP-0002", "2026-01-20"));
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("as_of"));
    assert!(out.stderr.contains("after the verification date"));
    assert!(world.prompts().is_empty());
    assert_eq!(corpus_files(root), before);
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn a_consequential_claim_needs_the_owner() {
    // 1. Role lead on consequential CL-CMP-0002: exit 1.
    let tmp1 = temp_copy(&fixture_root());
    let root1 = tmp1.path();
    let before_claims1 = claims_bytes(root1);
    let world1 = world_with_role(root1, Some("lead"));
    let out1 = run(&world1, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out1.code, 1);
    assert!(out1.stderr.contains("FB0209"));
    assert!(out1.stderr.contains("owner"));
    assert!(world1.prompts().is_empty());
    assert_eq!(claims_bytes(root1), before_claims1);

    // 2. Fresh copy with role owner: exit 0.
    let tmp2 = temp_copy(&fixture_root());
    let root2 = tmp2.path();
    let world2 = world_with_role(root2, Some("owner"));
    answer(&world2, "yes");
    let out2 = run(&world2, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out2.code, 0, "stderr: {}", out2.stderr);

    // 3. Fresh copy, non-consequential, role lead: exit 0, verified_by_role = "lead".
    let tmp3 = temp_copy(&fixture_root());
    let root3 = tmp3.path();
    edit_cell(
        root3,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "consequential",
        "false",
    );
    let world3 = world_with_role(root3, Some("lead"));
    answer(&world3, "yes");
    let out3 = run(&world3, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out3.code, 0, "stderr: {}", out3.stderr);
    let r3 = row(root3, "corpus/registers/claims.csv", "CL-CMP-0002");
    assert_eq!(r3["verified_by_role"], "lead");

    // 4. Fresh copy, non-consequential, role owner: exit 0, verified_by_role = "owner".
    let tmp4 = temp_copy(&fixture_root());
    let root4 = tmp4.path();
    edit_cell(
        root4,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "consequential",
        "false",
    );
    let world4 = world_with_role(root4, Some("owner"));
    answer(&world4, "yes");
    let out4 = run(&world4, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out4.code, 0, "stderr: {}", out4.stderr);
    let r4 = row(root4, "corpus/registers/claims.csv", "CL-CMP-0002");
    assert_eq!(r4["verified_by_role"], "owner");
}

#[test]
fn an_impossible_date_exits_2() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = corpus_files(root);

    let world = world_with_role(root, Some("owner"));
    answer(&world, "yes");

    let out = run(&world, &verify_args("CL-CMP-0002", "2026-02-30"));
    assert_eq!(out.code, 2);
    assert!(out.stdout.is_empty());
    assert_eq!(corpus_files(root), before);
    assert!(world.prompts().is_empty());
    assert_eq!(count(&world, "write.begin"), 0);
    assert_eq!(count(&world, "write.end"), 0);
}

#[test]
fn verify_records_role_in_the_journal() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    edit_cell(
        root,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "consequential",
        "false",
    );

    let world = world_with_role(root, Some("lead"));
    answer(&world, "yes");

    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let begins = events_of(&world, "write.begin");
    let ends = events_of(&world, "write.end");
    assert_eq!(begins.len(), 1);
    assert_eq!(ends.len(), 1);

    assert_eq!(begins[0]["verb"], "verify");
    assert_eq!(begins[0]["role"], "lead");
    assert_eq!(begins[0]["labels"], serde_json::json!(["public"]));

    assert_eq!(ends[0]["verb"], "verify");
    assert_eq!(ends[0]["role"], "lead");
    assert_eq!(ends[0]["labels"], serde_json::json!(["public"]));

    let verify_audit = run(&world, &["audit", "verify"]);
    assert_eq!(
        verify_audit.code, 0,
        "audit verify stderr: {}",
        verify_audit.stderr
    );
    assert!(verify_audit.stdout.contains("journal ok"));

    let by_id = audit_show_json(&world, &["--id", "CL-CMP-0002"]);
    let kinds: Vec<&str> = by_id["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter_map(|e| e["kind"].as_str())
        .collect();
    assert_eq!(kinds, vec!["write.begin", "write.end"]);
}

#[test]
fn check_strict_is_clean_after_yes() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, Some("owner"));

    let check_args = ["check", "--strict", "--today", TODAY];
    let before_check = run(&world, &check_args);
    assert_eq!(
        before_check.code, 0,
        "initial check stderr: {}",
        before_check.stderr
    );
    let before_stdout = before_check.stdout;

    answer(&world, "yes");
    let verify_out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(verify_out.code, 0, "verify stderr: {}", verify_out.stderr);

    let after_check = run(&world, &check_args);
    assert_eq!(
        after_check.code, 0,
        "subsequent check stderr: {}",
        after_check.stderr
    );
    assert_eq!(after_check.stdout, before_stdout);
}

#[test]
fn each_instrument_needs_its_numbering_cell_and_permits_the_other_empty() {
    let cases = [
        ("far_codified", "citation_codified"),
        ("dfars_codified", "citation_codified"),
        ("cas", "citation_codified"),
        ("federal_register_notice", "citation_codified"),
        ("statute", "citation_codified"),
        ("rfo_model_text", "citation_rfo"),
        ("class_deviation", "citation_rfo"),
        ("proposed_rule", "citation_rfo"),
    ];

    for (inst, req_col) in cases {
        // Step 1: missing required numbering cell refuses before confirmation or write.
        let tmp = temp_copy(&fixture_root());
        let root = tmp.path();
        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "instrument",
            inst,
        );
        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "effective_from",
            "2026-01-15",
        );
        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "text_status",
            "final",
        );
        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "citation_codified",
            "",
        );
        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "citation_rfo",
            "",
        );
        let before_bytes = claims_bytes(root);

        let world = world_with_role(root, Some("owner"));
        answer(&world, "yes");

        let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out.code, 1,
            "instrument {inst} without {req_col} should exit 1"
        );
        assert!(
            out.stderr.contains("FB0209"),
            "missing FB0209 for {inst}: {}",
            out.stderr
        );
        assert!(
            out.stderr.contains(req_col),
            "missing {req_col} in error for {inst}: {}",
            out.stderr
        );
        assert!(world.prompts().is_empty());
        assert_eq!(count(&world, "write.begin"), 0);
        assert_eq!(claims_bytes(root), before_bytes);

        // Step 2: setting required numbering cell (other remains empty) verifies cleanly.
        let tmp2 = temp_copy(&fixture_root());
        let root2 = tmp2.path();
        edit_cell(
            root2,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "instrument",
            inst,
        );
        edit_cell(
            root2,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "effective_from",
            "2026-01-15",
        );
        edit_cell(
            root2,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "text_status",
            "final",
        );
        edit_cell(
            root2,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "citation_codified",
            "",
        );
        edit_cell(
            root2,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "citation_rfo",
            "",
        );
        edit_cell(
            root2,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            req_col,
            "Synthetic cite 1",
        );

        let world2 = world_with_role(root2, Some("owner"));
        answer(&world2, "yes");

        let out2 = run(&world2, &verify_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out2.code, 0,
            "instrument {inst} with {req_col} failed: {}",
            out2.stderr
        );
    }

    // Non-regulatory claim (no instrument) with both citation cells empty exits 0:
    // this baseline fixture CL-CMP-0002 case is verified in `yes_writes_exactly_the_three_cells`.
}

#[test]
fn verify_refuses_unsupported_extension() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();

    edit_cell(
        root,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "locator_kind",
        "ext:synthetic_kind",
    );
    edit_cell(
        root,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "locator",
        "ext synthetic_kind synthetic_payload",
    );

    let world = world_with_role(root, Some("owner"));
    let tree = world.read_tree().expect("read tree");
    let on = CivilDate::parse(TODAY).expect("valid today");
    let (model, _report) = load(&Host::new(tree, on), &Options::new(false));
    assert!(
        model
            .claims()
            .iter()
            .any(|c| c.value.claim_id.to_string() == "CL-CMP-0002"),
        "CL-CMP-0002 must load into Model"
    );

    // Refusal::Rule naming `an available fine locator`
    let plan_res = fieldbook_core::verify::plan(&model, "CL-CMP-0002", on, Role::Owner);
    match plan_res {
        Err(Refusal::Rule(problems)) => {
            let combined = problems
                .iter()
                .map(|p| p.message.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(
                combined.contains("an available fine locator"),
                "expected 'an available fine locator' in rule refusal, got: {combined}"
            );
        }
        other => panic!("expected Err(Refusal::Rule(..)), got {other:?}"),
    }

    // `shown` preserves kind and payload in `Shown`
    let shown = fieldbook_core::verify::shown(&model, "CL-CMP-0002", on).expect("shown succeeds");
    assert!(
        shown.locator_kind.contains("synthetic_kind"),
        "locator_kind should contain 'synthetic_kind', got: {}",
        shown.locator_kind
    );
    assert!(
        shown.locator.contains("synthetic_payload"),
        "locator should contain payload text, got: {}",
        shown.locator
    );
}

/// Run `fieldbook verify` with the write to `fail_name` failing, leaving a pending write behind.
fn interrupt_verify(root: &Path, fail_name: &'static str) {
    let world = world_with_role(root, Some("owner"));
    answer(&world, "yes");
    let faulty = FaultyWorld::new(
        world,
        Fault::FailOnName {
            name: fail_name,
            kind: FaultKind::Io,
        },
    );
    let out = run(&faulty, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 3, "the run must be interrupted: {}", out.stderr);
    assert!(
        root.join(".fieldbook/pending.toml").exists(),
        "pending.toml must exist"
    );
}

/// The bytes a completed verify leaves in `claims.csv`, from a run on a separate temp copy.
fn planned_claims(claim: &str, on: &str) -> Vec<u8> {
    let tmp = temp_copy(&fixture_root());
    let world = world_with_role(tmp.path(), Some("owner"));
    answer(&world, "yes");
    let out = run(&world, &verify_args(claim, on));
    assert_eq!(out.code, 0, "planned verify failed: {}", out.stderr);
    claims_bytes(tmp.path()).expect("planned claims.csv")
}

#[test]
fn verify_prompt_holds_no_lease() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, Some("owner"));
    world.set_wait_for_input(true);

    let verify_out = std::thread::scope(|s| {
        let handle = s.spawn(|| run(&world, &verify_args("CL-CMP-0002", TODAY)));

        assert!(
            world.wait_for_prompts(1),
            "prompt must be flushed while waiting for input"
        );

        let other_writer = run(
            &world,
            &[
                "new",
                "claim",
                "--confirm-public",
                "--area",
                "cmp",
                "--source",
                "S-0002-v2",
                "--at",
                "p. 1",
                "--quote",
                "Another writer",
            ],
        );
        assert_eq!(
            other_writer.code, 0,
            "another writer must exit 0: {}",
            other_writer.stderr
        );

        answer(&world, "yes");
        handle.join().expect("join verify thread")
    });

    assert_eq!(verify_out.code, 0, "verify stderr: {}", verify_out.stderr);

    let other_claim = row(root, "corpus/registers/claims.csv", "CL-CMP-0003");
    assert_eq!(other_claim["quote"], "Another writer");

    let verified_claim = row(root, "corpus/registers/claims.csv", "CL-CMP-0002");
    assert_eq!(verified_claim["verification"], "primary_source_supported");
    assert_eq!(verified_claim["verified_on"], TODAY);
    assert_eq!(verified_claim["verified_by_role"], "owner");

    assert_eq!(count(&world, "write.begin"), 2);
    assert_eq!(count(&world, "write.end"), 2);
}

#[test]
fn changed_evidence_after_prompt_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, Some("owner"));
    world.set_wait_for_input(true);

    let verify_out = std::thread::scope(|s| {
        let handle = s.spawn(|| run(&world, &verify_args("CL-CMP-0002", TODAY)));

        assert!(
            world.wait_for_prompts(1),
            "prompt must be flushed while waiting for input"
        );

        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "quote",
            "Evidence changed while prompt waited.",
        );

        answer(&world, "yes");
        handle.join().expect("join verify thread")
    });

    assert_eq!(verify_out.code, 1);
    assert_eq!(verify_out.stderr, "claim changed; run verify again\n");
    assert!(verify_out.stdout.is_empty(), "stdout must be empty");

    let claim = row(root, "corpus/registers/claims.csv", "CL-CMP-0002");
    assert_eq!(claim["verification"], "unchecked");
    assert_eq!(claim["verified_on"], "");
    assert_eq!(claim["verified_by_role"], "");

    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn changed_role_after_prompt_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, Some("owner"));
    world.set_wait_for_input(true);

    let verify_out = std::thread::scope(|s| {
        let handle = s.spawn(|| run(&world, &verify_args("CL-CMP-0002", TODAY)));

        assert!(
            world.wait_for_prompts(1),
            "prompt must be flushed while waiting for input"
        );

        std::fs::write(root.join(".fieldbook/settings.toml"), "role = \"lead\"\n")
            .expect("rewrite settings.toml");

        answer(&world, "yes");
        handle.join().expect("join verify thread")
    });

    assert_eq!(verify_out.code, 1);
    assert_eq!(verify_out.stderr, "claim changed; run verify again\n");
    assert!(verify_out.stdout.is_empty(), "stdout must be empty");

    let claim = row(root, "corpus/registers/claims.csv", "CL-CMP-0002");
    assert_eq!(claim["verification"], "unchecked");
    assert_eq!(claim["verified_on"], "");
    assert_eq!(claim["verified_by_role"], "");

    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn verify_recovers_when_the_write_never_happened() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let planned = planned_claims("CL-CMP-0002", TODAY);
    let before_claims = claims_bytes(root).expect("initial claims");

    interrupt_verify(root, "claims.csv");
    assert_eq!(
        claims_bytes(root).as_deref(),
        Some(before_claims.as_slice()),
        "claims.csv must be unchanged after interrupted write"
    );

    let world = world_with_role(root, Some("owner"));
    assert!(
        world.read_tree().is_err(),
        "pending generation must refuse ordinary read_tree"
    );

    answer(&world, "yes");
    let recovered = run(&world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(recovered.code, 0, "rerun stderr: {}", recovered.stderr);
    assert_eq!(world.prompts().len(), 1, "rerun must prompt again");
    assert_eq!(claims_bytes(root).as_deref(), Some(planned.as_slice()));
    assert!(
        !root.join(".fieldbook/pending.toml").exists(),
        "pending.toml must be removed"
    );
    assert!(world.read_tree().is_ok(), "read_tree must succeed");
    assert_eq!(count(&world, "write.begin"), 1);
    assert_eq!(count(&world, "write.end"), 1);

    let audit_out = run(&world, &["audit", "verify"]);
    assert_eq!(
        audit_out.code, 0,
        "audit verify stderr: {}",
        audit_out.stderr
    );
}

#[test]
fn verify_recovers_after_the_csv_write() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let planned = planned_claims("CL-CMP-0002", TODAY);

    interrupt_verify(root, "claims.csv");

    std::fs::write(root.join("corpus/registers/claims.csv"), &planned)
        .expect("write planned claims");

    let world = world_with_role(root, Some("owner"));
    let faulty = FaultyWorld::new(
        world,
        Fault::FailOnName {
            name: "claims.csv",
            kind: FaultKind::Io,
        },
    );

    let out = run(&faulty, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 0, "rerun stderr: {}", out.stderr);
    assert!(faulty.inner.prompts().is_empty(), "prompts must be empty");
    assert!(
        out.stdout.contains("CL-CMP-0002") && out.stdout.contains(TODAY),
        "the claim line must be printed, got: {}",
        out.stdout
    );
    assert_eq!(count(&faulty, "write.begin"), 1);
    assert_eq!(count(&faulty, "write.end"), 1);
    assert!(
        !root.join(".fieldbook/pending.toml").exists(),
        "pending.toml must be removed"
    );
    assert_eq!(claims_bytes(root).as_deref(), Some(planned.as_slice()));
    assert!(faulty.read_tree().is_ok(), "read_tree must succeed");

    let audit_out = run(&faulty, &["audit", "verify"]);
    assert_eq!(
        audit_out.code, 0,
        "audit verify stderr: {}",
        audit_out.stderr
    );
}

#[test]
fn verify_recovers_during_completion() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();

    let world = world_with_role(root, Some("owner"));
    answer(&world, "yes");

    // Injected fault in journal.end after write.end is appended and before pending.toml is cleared.
    set_fail_after_end_append(true);
    let out = run(&world, &verify_args("CL-CMP-0002", TODAY));
    set_fail_after_end_append(false);

    assert_eq!(out.code, 3, "expected failure exit code 3: {}", out.stderr);
    assert!(
        root.join(".fieldbook/pending.toml").exists(),
        "pending.toml must remain in place after completion failure"
    );

    let rerun_world = world_with_role(root, Some("owner"));
    let rerun_out = run(&rerun_world, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(rerun_out.code, 0, "rerun stderr: {}", rerun_out.stderr);
    assert!(
        rerun_world.prompts().is_empty(),
        "clean rerun needs no prompt/answer"
    );

    assert_eq!(count(&rerun_world, "write.begin"), 1);
    assert_eq!(count(&rerun_world, "write.end"), 1);

    let r = row(root, "corpus/registers/claims.csv", "CL-CMP-0002");
    assert_eq!(r["verification"], "primary_source_supported");
    assert_eq!(r["verified_on"], TODAY);
    assert_eq!(r["verified_by_role"], "owner");

    let table = table_at(root, "corpus/registers/claims.csv");
    let match_count = table
        .rows
        .iter()
        .filter(|row| row.cells.first().is_some_and(|c| c == "CL-CMP-0002"))
        .count();
    assert_eq!(match_count, 1, "exactly one row for CL-CMP-0002");

    assert!(
        !root.join(".fieldbook/pending.toml").exists(),
        "pending.toml must be removed"
    );
    assert!(rerun_world.read_tree().is_ok(), "read_tree must succeed");

    let audit_out = run(&rerun_world, &["audit", "verify"]);
    assert_eq!(
        audit_out.code, 0,
        "audit verify stderr: {}",
        audit_out.stderr
    );
}

#[test]
fn a_changed_request_is_refused_while_a_verification_is_pending() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let planned = planned_claims("CL-CMP-0002", TODAY);
    let before_claims = claims_bytes(root).expect("initial claims");

    interrupt_verify(root, "claims.csv");
    assert!(root.join(".fieldbook/pending.toml").exists());

    // 1. Rerun with a different date: exit 1, claims unchanged, pending.toml still there.
    let world_date = world_with_role(root, Some("owner"));
    answer(&world_date, "yes");
    let out_date = run(&world_date, &verify_args("CL-CMP-0002", "2026-02-28"));
    assert_eq!(out_date.code, 1);
    assert!(
        out_date.stderr.contains("pending with a different request"),
        "stderr: {}",
        out_date.stderr
    );
    assert_eq!(
        claims_bytes(root).as_deref(),
        Some(before_claims.as_slice())
    );
    assert!(root.join(".fieldbook/pending.toml").exists());

    // 2. Rerun with role changed to lead: exit 1, nothing written, pending.toml still there.
    std::fs::write(root.join(".fieldbook/settings.toml"), "role = \"lead\"\n")
        .expect("write settings.toml");
    let world_lead = world_with_role(root, Some("lead"));
    answer(&world_lead, "yes");
    let out_lead = run(&world_lead, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out_lead.code, 1);
    assert_eq!(
        claims_bytes(root).as_deref(),
        Some(before_claims.as_slice())
    );
    assert!(root.join(".fieldbook/pending.toml").exists());

    // 3. With role agent (empty role): exit 2 and role message.
    let world_agent = world_with_role(root, None);
    let out_agent = run(&world_agent, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out_agent.code, 2);
    assert!(
        out_agent
            .stderr
            .contains("verify needs a role: add the line role = \"owner\""),
        "stderr: {}",
        out_agent.stderr
    );
    assert_eq!(
        claims_bytes(root).as_deref(),
        Some(before_claims.as_slice())
    );
    assert!(root.join(".fieldbook/pending.toml").exists());

    // 4. A third hash on disk after writing planned bytes is refused.
    let mut tampered_table = read_csv(&before_claims).expect("parse before_claims");
    let note_col = tampered_table
        .header
        .cells
        .iter()
        .position(|c| c == "note")
        .expect("note column in claims.csv");
    let target_row = tampered_table
        .rows
        .iter_mut()
        .find(|r| r.cells.first().is_some_and(|c| c == "CL-EST-0001"))
        .expect("CL-EST-0001 row in claims.csv");
    target_row.cells[note_col] = "Tampered note for third hash test.".to_owned();
    let tampered = write_csv(&tampered_table);
    std::fs::write(root.join("corpus/registers/claims.csv"), &tampered).expect("write tampered");

    let world_third = world_with_role(root, Some("owner"));
    let count_before = count(&world_third, "write.begin");
    answer(&world_third, "yes");
    let out_third = run(&world_third, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(out_third.code, 3);
    assert!(
        out_third.stderr.contains("pending write error"),
        "stderr: {}",
        out_third.stderr
    );
    assert_eq!(claims_bytes(root).as_deref(), Some(tampered.as_bytes()));
    assert!(root.join(".fieldbook/pending.toml").exists());
    assert_eq!(count(&world_third, "write.begin"), count_before);

    // 5. Restore and the same command completes.
    std::fs::write(root.join("corpus/registers/claims.csv"), &planned).expect("restore planned");
    let world_restore = world_with_role(root, Some("owner"));
    answer(&world_restore, "yes");
    let out_restore = run(&world_restore, &verify_args("CL-CMP-0002", TODAY));
    assert_eq!(
        out_restore.code, 0,
        "restore completed stderr: {}",
        out_restore.stderr
    );
    assert!(!root.join(".fieldbook/pending.toml").exists());
    assert_eq!(claims_bytes(root).as_deref(), Some(planned.as_slice()));
    assert_eq!(count(&world_restore, "write.begin"), 1);
    assert_eq!(count(&world_restore, "write.end"), 1);

    let audit_out = run(&world_restore, &["audit", "verify"]);
    assert_eq!(
        audit_out.code, 0,
        "audit verify stderr: {}",
        audit_out.stderr
    );
}

#[test]
fn verify_bypassing_recovery_fails() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before_corpus = corpus_files(root);

    interrupt_verify(root, "claims.csv");

    let world = world_with_role(root, Some("owner"));
    assert!(
        world.read_tree().is_err(),
        "read_tree must fail while verification is pending"
    );

    let other_writer = run(
        &world,
        &[
            "new",
            "question",
            "--confirm-public",
            "--area",
            "cmp",
            "Another?",
        ],
    );
    assert_ne!(
        other_writer.code, 0,
        "a different writer must not succeed while pending"
    );
    assert_eq!(
        corpus_files(root),
        before_corpus,
        "Corpus must remain untouched"
    );

    let check_out = run(&world, &["check", "--today", TODAY]);
    assert_ne!(
        check_out.code, 0,
        "ordinary check must report error or refuse to read while pending"
    );

    let audit_out = run(&world, &["audit", "verify"]);
    assert_eq!(
        audit_out.code, 0,
        "audit verify stderr: {}",
        audit_out.stderr
    );
}

fn verify_contradicted_args<'a>(claim: &'a str, on: &'a str) -> Vec<&'a str> {
    vec!["verify", claim, "--contradicted", "--on", on]
}

const CONTRARY_TEXT: &str = "Primary text sets the synthetic withholding threshold at 10 percent.";

#[test]
fn contradicted_writes_claim_conflict_and_question_and_passes_strict_check() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before_claims = table_at(root, "corpus/registers/claims.csv");
    let world = world_with_role(root, Some("owner"));
    answer(&world, CONTRARY_TEXT);
    answer(&world, "yes");

    let out = run(&world, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.lines().count(), 1);
    assert!(out.stdout.contains("CL-CMP-0002"));
    assert!(out.stdout.contains(TODAY));
    assert!(out.stdout.contains("owner"));
    assert!(out.stdout.contains("XC-02"));
    assert!(out.stdout.contains("Q-003"));

    let prompts = world.prompts();
    assert_eq!(
        prompts.len(),
        2,
        "must prompt for conflicting text then yes"
    );
    assert!(prompts[0].contains("CL-CMP-0002"));
    assert!(prompts[0].contains("Conflicting text"));
    assert!(prompts[1].contains(CONTRARY_TEXT));
    let trimmed_confirm = prompts[1].trim_end();
    assert!(
        trimmed_confirm.ends_with("Type yes") || trimmed_confirm.ends_with("Type yes:"),
        "prompt 2 must end with Type yes, got: {trimmed_confirm:?}"
    );

    // Only the four verification/conflict cells of CL-CMP-0002 changed in claims.csv.
    let after_claims = table_at(root, "corpus/registers/claims.csv");
    assert_eq!(before_claims.rows.len(), after_claims.rows.len());
    for (b_row, a_row) in before_claims.rows.iter().zip(&after_claims.rows) {
        let id = b_row.cells.first().expect("id cell");
        for (idx, col_name) in before_claims.header.cells.iter().enumerate() {
            let b_val = &b_row.cells[idx];
            let a_val = &a_row.cells[idx];
            if id == "CL-CMP-0002" && col_name == "verification" {
                assert_eq!(a_val, "contradicted");
            } else if id == "CL-CMP-0002" && col_name == "verified_on" {
                assert_eq!(a_val, TODAY);
            } else if id == "CL-CMP-0002" && col_name == "verified_by_role" {
                assert_eq!(a_val, "owner");
            } else if id == "CL-CMP-0002" && col_name == "conflict_id" {
                assert_eq!(a_val, "XC-02");
            } else {
                assert_eq!(b_val, a_val, "unexpected change on {id}.{col_name}");
            }
        }
    }

    // New unresolved conflict row XC-02 linked to CL-CMP-0002 and Q-003.
    let xc = row(root, "corpus/registers/conflicts.csv", "XC-02");
    assert_eq!(xc["area"], "cmp");
    assert_eq!(xc["status"], "unresolved");
    assert_eq!(xc["claim_ids"], "CL-CMP-0002");
    assert_eq!(xc["question_id"], "Q-003");
    assert!(
        xc["positions"].contains("Synthetic withholding threshold is 5 percent of billed amounts.")
    );
    assert!(xc["positions"].contains(CONTRARY_TEXT));

    // Paired open non-day-one question Q-003.
    let q = row(root, "corpus/registers/questions.csv", "Q-003");
    assert_eq!(q["area"], "cmp");
    assert_eq!(q["day_one"], "false");
    assert_eq!(q["status"], "open");
    assert!(q["question"].contains("XC-02"));
    assert!(q["question"].contains("CL-CMP-0002"));

    // Strict check passes with zero diagnostics and status lists the new open conflict.
    let check_out = run(&world, &["check", "--strict", "--today", TODAY]);
    assert_eq!(check_out.code, 0, "check stderr: {}", check_out.stderr);
    let status_out = run(&world, &["status", "--today", TODAY]);
    assert_eq!(status_out.code, 0, "status stderr: {}", status_out.stderr);
    assert!(
        status_out.stdout.contains("XC-02") && status_out.stdout.contains("open conflict"),
        "status stdout: {}",
        status_out.stdout
    );

    // Journal records one write pair affecting all three records.
    assert_eq!(count(&world, "write.begin"), 1);
    assert_eq!(count(&world, "write.end"), 1);
    for affected_id in ["CL-CMP-0002", "XC-02", "Q-003"] {
        let by_id = audit_show_json(&world, &["--id", affected_id]);
        let kinds: Vec<&str> = by_id["events"]
            .as_array()
            .expect("events array")
            .iter()
            .filter_map(|e| e["kind"].as_str())
            .collect();
        assert_eq!(kinds, vec!["write.begin", "write.end"], "id {affected_id}");
    }
    assert_eq!(run(&world, &["audit", "verify"]).code, 0);

    // Repeating --contradicted on an already-contradicted claim fails closed.
    let snap = corpus_files(root);
    let again = world_with_role(root, Some("owner"));
    answer(&again, CONTRARY_TEXT);
    answer(&again, "yes");
    let dup = run(&again, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(dup.code, 1);
    assert!(dup.stderr.contains("already recorded as contradicted"));
    assert!(again.prompts().is_empty());
    assert_eq!(corpus_files(root), snap);
}

#[test]
fn contradicted_negative_controls_fail_closed_and_write_nothing() {
    // 1. Non-TTY stdin exits 2 and writes nothing (including .fieldbook).
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = corpus_files(root);
    let piped = TestWorld::new(root);
    let out = run(&piped, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("verify needs a terminal"));
    assert_eq!(corpus_files(root), before);
    assert!(!root.join(".fieldbook").exists());

    // 2. Role::Agent exits 2 before prompting or writing.
    let tmp_agent = temp_copy(&fixture_root());
    let root_agent = tmp_agent.path();
    let before_agent = corpus_files(root_agent);
    let agent = world_with_role(root_agent, None);
    let out_agent = run(&agent, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out_agent.code, 2);
    assert!(out_agent.stderr.contains("verify needs a role"));
    assert!(agent.prompts().is_empty());
    assert_eq!(corpus_files(root_agent), before_agent);
    assert_eq!(count(&agent, "write.begin"), 0);

    // 3. Invalid flag combinations exit 2 and write nothing.
    let tmp_flags = temp_copy(&fixture_root());
    let root_flags = tmp_flags.path();
    let before_flags = corpus_files(root_flags);
    let owner = world_with_role(root_flags, Some("owner"));
    for bad in [
        vec!["verify", "--contradicted", "--on", TODAY],
        vec![
            "verify",
            "CL-CMP-0002",
            "CL-EST-0003",
            "--contradicted",
            "--on",
            TODAY,
        ],
        vec![
            "verify",
            "--page",
            "cmp-withhold-case",
            "--contradicted",
            "--on",
            TODAY,
        ],
        vec![
            "verify",
            "CL-CMP-0002",
            "--page",
            "cmp-withhold-case",
            "--contradicted",
            "--on",
            TODAY,
        ],
        vec![
            "verify",
            "CL-CMP-0002",
            "--except",
            "CL-EST-0003",
            "--contradicted",
            "--on",
            TODAY,
        ],
    ] {
        let out_bad = run(&owner, &bad);
        assert_eq!(out_bad.code, 2, "args {bad:?}: {}", out_bad.stderr);
        assert!(out_bad.stderr.contains("--contradicted"));
    }
    assert!(owner.prompts().is_empty());
    assert_eq!(corpus_files(root_flags), before_flags);
    assert_eq!(count(&owner, "write.begin"), 0);

    // 4. Role::Lead refused on consequential claim (FB0209), allowed on non-consequential.
    let tmp_lead = temp_copy(&fixture_root());
    let root_lead = tmp_lead.path();
    let before_lead = corpus_files(root_lead);
    let lead = world_with_role(root_lead, Some("lead"));
    let out_lead = run(&lead, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out_lead.code, 1);
    assert!(out_lead.stderr.contains("FB0209"));
    assert!(lead.prompts().is_empty());
    assert_eq!(corpus_files(root_lead), before_lead);

    edit_cell(
        root_lead,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "consequential",
        "false",
    );
    let lead_ok = world_with_role(root_lead, Some("lead"));
    answer(&lead_ok, CONTRARY_TEXT);
    answer(&lead_ok, "yes");
    let out_lead_ok = run(&lead_ok, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out_lead_ok.code, 0, "stderr: {}", out_lead_ok.stderr);
    assert_eq!(
        row(root_lead, "corpus/registers/claims.csv", "CL-CMP-0002")["verified_by_role"],
        "lead"
    );
    assert_eq!(
        run(&lead_ok, &["check", "--strict", "--today", TODAY]).code,
        0
    );

    // 5. Empty conflicting text, `|` in text, `"no"` confirmation, and marked text all refuse.
    for (line1, line2_opt, expected_err) in [
        ("   ", None, "must not be empty"),
        ("first|second", None, "must not contain `|`"),
        (
            CONTRARY_TEXT,
            Some("no"),
            "not verified; nothing was written",
        ),
        (
            "CONTROLLED UNCLASSIFIED INFORMATION synthetic text",
            None,
            "FB0400",
        ),
    ] {
        let tmp_case = temp_copy(&fixture_root());
        let root_case = tmp_case.path();
        let before_case = corpus_files(root_case);
        let w = world_with_role(root_case, Some("owner"));
        answer(&w, line1);
        if let Some(l2) = line2_opt {
            answer(&w, l2);
        }
        let res = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(res.code, 1, "case {line1:?} stderr: {}", res.stderr);
        assert!(
            res.stderr.contains(expected_err),
            "case {line1:?} expected {expected_err:?}, got: {}",
            res.stderr
        );
        assert_eq!(corpus_files(root_case), before_case);
        assert_eq!(count(&w, "write.begin"), 0);
        if expected_err == "FB0400" {
            let refuses = events_of(&w, "refuse");
            assert_eq!(refuses.len(), 1, "FB0400 must record one refuse event");
            assert_eq!(refuses[0]["code"], "FB0400");
            assert!(
                !refuses[0]
                    .to_string()
                    .contains("CONTROLLED UNCLASSIFIED INFORMATION"),
                "refuse event must not log raw marked text"
            );
        }
    }

    // 6. Company store refuses typed public act with FB0822 BEFORE prompting and logs refuse event.
    let tmp_co = temp_copy(&fixture_root());
    let root_co = tmp_co.path();
    let before_co = corpus_files(root_co);
    let co = world_with_role(root_co, Some("owner"));
    co.set_company_store(true);
    let out_co = run(&co, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out_co.code, 1, "stderr: {}", out_co.stderr);
    assert!(
        out_co.stderr.contains("FB0822"),
        "stderr: {}",
        out_co.stderr
    );
    assert!(
        co.prompts().is_empty(),
        "FB0822 must refuse before prompting"
    );
    assert_eq!(corpus_files(root_co), before_co);
    assert_eq!(count(&co, "write.begin"), 0);
    let co_refuses = events_of(&co, "refuse");
    assert_eq!(co_refuses.len(), 1);
    assert_eq!(co_refuses[0]["code"], "FB0822");
}

#[test]
fn contradicted_prompts_hold_no_lease_and_concurrent_allocations_do_not_collide() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, Some("owner"));
    world.set_wait_for_input(true);

    let out = std::thread::scope(|s| {
        let handle = s.spawn(|| run(&world, &verify_contradicted_args("CL-CMP-0002", TODAY)));
        assert!(world.wait_for_prompts(1), "prompt 1 must flush");

        // Another writer runs while prompt 1 is waiting and claims XC-02 and Q-003.
        let other_xc = run(
            &world,
            &["new", "conflict", "--confirm-public", "--area", "cmp"],
        );
        assert_eq!(other_xc.code, 0, "new conflict stderr: {}", other_xc.stderr);
        assert_eq!(other_xc.stdout, "XC-02\n");
        let other_q = run(
            &world,
            &[
                "new",
                "question",
                "--confirm-public",
                "--area",
                "cmp",
                "Concurrent synthetic question?",
            ],
        );
        assert_eq!(other_q.code, 0, "new question stderr: {}", other_q.stderr);
        assert_eq!(other_q.stdout, "Q-003\n");

        answer(&world, CONTRARY_TEXT);
        assert!(world.wait_for_prompts(2), "prompt 2 must flush");
        answer(&world, "yes");
        handle.join().expect("join verify thread")
    });

    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("XC-03"), "stdout: {}", out.stdout);
    assert!(out.stdout.contains("Q-004"), "stdout: {}", out.stdout);
    assert_eq!(
        row(root, "corpus/registers/claims.csv", "CL-CMP-0002")["conflict_id"],
        "XC-03"
    );
    assert_eq!(
        row(root, "corpus/registers/conflicts.csv", "XC-03")["question_id"],
        "Q-004"
    );
    assert_eq!(count(&world, "write.begin"), 3);
    assert_eq!(count(&world, "write.end"), 3);
}

#[test]
fn contradicted_changed_evidence_during_prompt_is_refused() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, Some("owner"));
    world.set_wait_for_input(true);

    let out = std::thread::scope(|s| {
        let handle = s.spawn(|| run(&world, &verify_contradicted_args("CL-CMP-0002", TODAY)));
        assert!(world.wait_for_prompts(1), "prompt 1 must flush");
        edit_cell(
            root,
            "corpus/registers/claims.csv",
            "CL-CMP-0002",
            "quote",
            "Evidence changed while prompt waited.",
        );
        answer(&world, CONTRARY_TEXT);
        assert!(world.wait_for_prompts(2), "prompt 2 must flush");
        answer(&world, "yes");
        handle.join().expect("join verify thread")
    });

    assert_eq!(out.code, 1);
    assert_eq!(out.stderr, "claim changed; run verify again\n");
    assert_eq!(
        row(root, "corpus/registers/claims.csv", "CL-CMP-0002")["verification"],
        "unchecked"
    );
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn contradicted_recovers_from_before_partial_and_after_write_crashes() {
    // 1. Crash before any file is written (`questions.csv` fails).
    let tmp1 = temp_copy(&fixture_root());
    let root1 = tmp1.path();
    let before1 = corpus_files(root1);
    {
        let w = world_with_role(root1, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let faulty = FaultyWorld::new(
            w,
            Fault::FailOnName {
                name: "questions.csv",
                kind: FaultKind::Io,
            },
        );
        let out = run(&faulty, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 3, "stderr: {}", out.stderr);
        assert!(root1.join(".fieldbook/pending.toml").exists());
        assert_eq!(corpus_files(root1), before1);
    }
    // Different date or different conflicting text while pending must be refused.
    {
        let w_bad_date = world_with_role(root1, Some("owner"));
        let out = run(
            &w_bad_date,
            &verify_contradicted_args("CL-CMP-0002", "2026-02-28"),
        );
        assert_eq!(out.code, 1);
        assert!(out.stderr.contains("pending with a different request"));
        assert!(root1.join(".fieldbook/pending.toml").exists());

        let w_bad_text = world_with_role(root1, Some("owner"));
        answer(&w_bad_text, "Different conflicting text.");
        answer(&w_bad_text, "yes");
        let out2 = run(&w_bad_text, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out2.code, 1);
        assert!(out2.stderr.contains("pending with a different request"));
        assert!(root1.join(".fieldbook/pending.toml").exists());
    }
    // Same command and conflicting text finishes cleanly with XC-02 / Q-003.
    {
        let w = world_with_role(root1, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 0, "stderr: {}", out.stderr);
        assert!(out.stdout.contains("XC-02") && out.stdout.contains("Q-003"));
        assert!(!root1.join(".fieldbook/pending.toml").exists());
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // 2. Partial multi-file write crash: `questions.csv` and `conflicts.csv` landed, `claims.csv` failed.
    let tmp2 = temp_copy(&fixture_root());
    let root2 = tmp2.path();
    {
        let w = world_with_role(root2, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let faulty = FaultyWorld::new(
            w,
            Fault::FailOnName {
                name: "claims.csv",
                kind: FaultKind::Io,
            },
        );
        let out = run(&faulty, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 3, "stderr: {}", out.stderr);
        assert!(root2.join(".fieldbook/pending.toml").exists());
        // Confirm partial write really happened on disk before recovery.
        assert_eq!(
            row(root2, "corpus/registers/conflicts.csv", "XC-02")["status"],
            "unresolved"
        );
        assert_eq!(
            row(root2, "corpus/registers/claims.csv", "CL-CMP-0002")["verification"],
            "unchecked"
        );
    }
    {
        let w = world_with_role(root2, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 0, "partial recovery stderr: {}", out.stderr);
        assert!(!root2.join(".fieldbook/pending.toml").exists());
        assert_eq!(
            table_at(root2, "corpus/registers/conflicts.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "XC-02"))
                .count(),
            1,
            "XC-02 must not be duplicated on partial recovery"
        );
        assert_eq!(
            table_at(root2, "corpus/registers/questions.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "Q-003"))
                .count(),
            1,
            "Q-003 must not be duplicated on partial recovery"
        );
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // 3. Crash after all three files and write.end are on disk (before pending.toml cleared).
    let tmp3 = temp_copy(&fixture_root());
    let root3 = tmp3.path();
    {
        let w = world_with_role(root3, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        set_fail_after_end_append(true);
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        set_fail_after_end_append(false);
        assert_eq!(out.code, 3, "stderr: {}", out.stderr);
        assert!(root3.join(".fieldbook/pending.toml").exists());
    }
    {
        let w = world_with_role(root3, Some("owner"));
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 0, "after-write recovery stderr: {}", out.stderr);
        assert!(w.prompts().is_empty(), "after-write recovery asks nothing");
        assert!(out.stdout.contains("XC-02") && out.stdout.contains("Q-003"));
        assert!(!root3.join(".fieldbook/pending.toml").exists());
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // 4. 1-of-3 partial crash: only `questions.csv` landed, `conflicts.csv` failed.
    let tmp4 = temp_copy(&fixture_root());
    let root4 = tmp4.path();
    {
        let w = world_with_role(root4, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let faulty = FaultyWorld::new(
            w,
            Fault::FailOnName {
                name: "conflicts.csv",
                kind: FaultKind::Io,
            },
        );
        let out = run(&faulty, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 3, "stderr: {}", out.stderr);
        assert_eq!(
            row(root4, "corpus/registers/questions.csv", "Q-003")["status"],
            "open"
        );
        assert!(
            !table_at(root4, "corpus/registers/conflicts.csv")
                .rows
                .iter()
                .any(|r| r.cells.first().is_some_and(|c| c == "XC-02"))
        );
    }
    {
        let w = world_with_role(root4, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 0, "1-of-3 recovery stderr: {}", out.stderr);
        assert_eq!(
            table_at(root4, "corpus/registers/questions.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "Q-003"))
                .count(),
            1
        );
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // 5. Crash before write.begin is appended (`set_fail_before_begin_append`).
    let tmp5 = temp_copy(&fixture_root());
    let root5 = tmp5.path();
    {
        let w = world_with_role(root5, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        set_fail_before_begin_append(true);
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        set_fail_before_begin_append(false);
        assert_eq!(out.code, 3, "stderr: {}", out.stderr);
        assert!(root5.join(".fieldbook/pending.toml").exists());
    }
    {
        let w = world_with_role(root5, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 0, "before-begin recovery stderr: {}", out.stderr);
        assert!(!root5.join(".fieldbook/pending.toml").exists());
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // 6. Post-write pre-write.end crash + changed-role refusal + third-hash detection after claims.csv write.
    let tmp_ref = temp_copy(&fixture_root());
    edit_cell(
        tmp_ref.path(),
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "consequential",
        "false",
    );
    {
        let w = world_with_role(tmp_ref.path(), Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        assert_eq!(
            run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY)).code,
            0
        );
    }
    let planned_claims_bytes =
        read_bytes(tmp_ref.path(), "corpus/registers/claims.csv").expect("planned claims");
    let planned_conflicts_bytes =
        read_bytes(tmp_ref.path(), "corpus/registers/conflicts.csv").expect("planned conflicts");
    let planned_questions_bytes =
        read_bytes(tmp_ref.path(), "corpus/registers/questions.csv").expect("planned questions");

    let tmp6 = temp_copy(&fixture_root());
    let root6 = tmp6.path();
    edit_cell(
        root6,
        "corpus/registers/claims.csv",
        "CL-CMP-0002",
        "consequential",
        "false",
    );
    {
        let w = world_with_role(root6, Some("owner"));
        answer(&w, CONTRARY_TEXT);
        answer(&w, "yes");
        let faulty = FaultyWorld::new(
            w,
            Fault::FailOnName {
                name: "questions.csv",
                kind: FaultKind::Io,
            },
        );
        assert_eq!(
            run(&faulty, &verify_contradicted_args("CL-CMP-0002", TODAY)).code,
            3
        );
    }
    // Pre-write changed-role refusal (`lead` instead of `owner`).
    {
        let w_lead = world_with_role(root6, Some("lead"));
        answer(&w_lead, CONTRARY_TEXT);
        answer(&w_lead, "yes");
        let out_lead = run(&w_lead, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out_lead.code, 1);
        assert!(out_lead.stderr.contains("pending with a different request"));
        assert!(root6.join(".fieldbook/pending.toml").exists());
    }
    // Place all 3 planned files on disk (simulating crash after all writes, before write.end).
    std::fs::write(
        root6.join("corpus/registers/claims.csv"),
        &planned_claims_bytes,
    )
    .expect("write claims");
    std::fs::write(
        root6.join("corpus/registers/conflicts.csv"),
        &planned_conflicts_bytes,
    )
    .expect("write conflicts");
    std::fs::write(
        root6.join("corpus/registers/questions.csv"),
        &planned_questions_bytes,
    )
    .expect("write questions");

    // After-state changed-role refusal (`lead` instead of `owner`).
    {
        let w_lead = world_with_role(root6, Some("lead"));
        let out_lead = run(&w_lead, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out_lead.code, 1);
        assert!(out_lead.stderr.contains("pending with a different request"));
        assert!(root6.join(".fieldbook/pending.toml").exists());
    }
    // Revert conflicts.csv to before-state while claims.csv stays at after-state -> must exit 3 pending write error (not exit 1 AlreadyContradicted).
    {
        let before_xc = read_bytes(&fixture_root(), "corpus/registers/conflicts.csv")
            .expect("before conflicts");
        std::fs::write(root6.join("corpus/registers/conflicts.csv"), &before_xc)
            .expect("write before conflicts");
        let w_partial_revert = world_with_role(root6, Some("owner"));
        let out_rev = run(
            &w_partial_revert,
            &verify_contradicted_args("CL-CMP-0002", TODAY),
        );
        assert_eq!(
            out_rev.code, 3,
            "partial revert while claims.csv is at after-state must fail closed with exit 3, stderr: {}",
            out_rev.stderr
        );
        assert!(
            out_rev.stderr.contains("pending write error"),
            "stderr: {}",
            out_rev.stderr
        );
        assert!(root6.join(".fieldbook/pending.toml").exists());
    }
    // Tamper conflicts.csv to a third hash while claims.csv is already at after-state -> must exit 3 InvalidPending (not exit 1 AlreadyContradicted).
    {
        let mut tampered_xc = planned_conflicts_bytes.clone();
        tampered_xc.extend_from_slice(b"\n");
        std::fs::write(root6.join("corpus/registers/conflicts.csv"), &tampered_xc)
            .expect("write tampered conflicts");
        let w_tampered = world_with_role(root6, Some("owner"));
        let out_tampered = run(&w_tampered, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out_tampered.code, 3,
            "third hash after claims.csv write must fail closed with exit 3, stderr: {}",
            out_tampered.stderr
        );
        assert!(
            out_tampered.stderr.contains("pending write error"),
            "stderr: {}",
            out_tampered.stderr
        );
        assert!(root6.join(".fieldbook/pending.toml").exists());
    }
    // Restore planned conflicts.csv -> clean post-write pre-write.end recovery with 0 prompts, appending write.end.
    std::fs::write(
        root6.join("corpus/registers/conflicts.csv"),
        &planned_conflicts_bytes,
    )
    .expect("restore conflicts");
    {
        let w = world_with_role(root6, Some("owner"));
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 0);
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out.code, 0,
            "post-write pre-end recovery stderr: {}",
            out.stderr
        );
        assert!(w.prompts().is_empty(), "post-write recovery asks nothing");
        assert!(out.stdout.contains("XC-02") && out.stdout.contains("Q-003"));
        assert!(!root6.join(".fieldbook/pending.toml").exists());
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }
}

#[test]
fn contradicted_refuses_assumption_claim_fb0206() {
    for role in ["owner", "lead"] {
        let tmp = temp_copy(&fixture_root());
        let root = tmp.path();
        let before = corpus_files(root);
        let world = world_with_role(root, Some(role));
        answer(&world, CONTRARY_TEXT);
        answer(&world, "yes");

        let out = run(&world, &verify_contradicted_args("CL-EST-0001", TODAY));
        assert_eq!(
            out.code, 1,
            "role={role} must refuse assumption claim with exit 1; stdout={:?} stderr={:?}",
            out.stdout, out.stderr
        );
        assert!(
            out.stderr.contains("FB0206"),
            "role={role} stderr must mention FB0206: {}",
            out.stderr
        );
        assert!(
            out.stderr.contains("assumption"),
            "role={role} stderr must mention assumption: {}",
            out.stderr
        );
        assert!(
            world.prompts().is_empty(),
            "role={role} must refuse before prompting"
        );
        assert_eq!(
            corpus_files(root),
            before,
            "role={role} must leave all registers untouched"
        );
        assert_eq!(count(&world, "write.begin"), 0);

        let check_out = run(&world, &["check", "--strict", "--today", TODAY]);
        assert_eq!(
            check_out.code, 0,
            "role={role} strict check must remain clean: {}",
            check_out.stderr
        );
    }
}

const NFD_CONTRARY_TEXT: &str = "The source says mentor-prote\u{0301}ge\u{0301} differs.";
const NFC_CONTRARY_TEXT: &str = "The source says mentor-prot\u{00e9}g\u{00e9} differs.";

#[test]
fn contradicted_normalizes_nfd_conflicting_text_on_normal_write() {
    assert_ne!(NFD_CONTRARY_TEXT, NFC_CONTRARY_TEXT);

    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let w = world_with_role(root, Some("owner"));
    answer(&w, NFD_CONTRARY_TEXT);
    answer(&w, "yes");

    let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
    assert_eq!(out.code, 0, "normal NFD write stderr: {}", out.stderr);
    let prompts = w.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(
        prompts[1].contains(NFC_CONTRARY_TEXT) && !prompts[1].contains('\u{0301}'),
        "confirmation prompt must display NFC text: {:?}",
        prompts[1]
    );

    let xc = row(root, "corpus/registers/conflicts.csv", "XC-02");
    assert!(
        xc["positions"].contains(NFC_CONTRARY_TEXT) && !xc["positions"].contains('\u{0301}'),
        "conflicts.csv must persist NFC text: {:?}",
        xc["positions"]
    );

    let check_out = run(&w, &["check", "--strict", "--today", TODAY]);
    assert_eq!(
        check_out.code, 0,
        "strict check stderr: {}",
        check_out.stderr
    );
    assert_eq!(run(&w, &["audit", "verify"]).code, 0);
}

#[test]
fn contradicted_recovers_after_write_with_nfd_conflicting_text() {
    assert_ne!(NFD_CONTRARY_TEXT, NFC_CONTRARY_TEXT);

    // (b1) Simulated post-write crash after write.end (`pending.toml` left behind with all 3 files written).
    let tmp_after_end = temp_copy(&fixture_root());
    let root_after_end = tmp_after_end.path();
    {
        let w = world_with_role(root_after_end, Some("owner"));
        answer(&w, NFD_CONTRARY_TEXT);
        answer(&w, "yes");
        set_fail_after_end_append(true);
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        set_fail_after_end_append(false);
        assert_eq!(out.code, 3, "crash injection stderr: {}", out.stderr);
        assert!(root_after_end.join(".fieldbook/pending.toml").exists());
    }
    let planned_claims =
        read_bytes(root_after_end, "corpus/registers/claims.csv").expect("planned claims");
    let planned_conflicts =
        read_bytes(root_after_end, "corpus/registers/conflicts.csv").expect("planned conflicts");
    let planned_questions =
        read_bytes(root_after_end, "corpus/registers/questions.csv").expect("planned questions");
    {
        let w = world_with_role(root_after_end, Some("owner"));
        answer(&w, NFD_CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out.code, 0,
            "post-write recovery with NFD input must exit 0, stderr: {}",
            out.stderr
        );
        assert!(w.prompts().is_empty(), "post-write recovery asks nothing");
        assert!(out.stdout.contains("XC-02") && out.stdout.contains("Q-003"));
        assert!(!root_after_end.join(".fieldbook/pending.toml").exists());
        assert_eq!(
            table_at(root_after_end, "corpus/registers/conflicts.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "XC-02"))
                .count(),
            1
        );
        assert_eq!(
            table_at(root_after_end, "corpus/registers/questions.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "Q-003"))
                .count(),
            1
        );
        let xc = row(root_after_end, "corpus/registers/conflicts.csv", "XC-02");
        assert!(
            xc["positions"].contains(NFC_CONTRARY_TEXT) && !xc["positions"].contains('\u{0301}'),
            "recovered conflicts.csv must hold NFC text: {:?}",
            xc["positions"]
        );
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // (b2) Simulated post-write crash BEFORE write.end (all 3 planned files on disk + pending.toml).
    let tmp_pre_end = temp_copy(&fixture_root());
    let root_pre_end = tmp_pre_end.path();
    {
        let w = world_with_role(root_pre_end, Some("owner"));
        answer(&w, NFD_CONTRARY_TEXT);
        answer(&w, "yes");
        let faulty = FaultyWorld::new(
            w,
            Fault::FailOnName {
                name: "questions.csv",
                kind: FaultKind::Io,
            },
        );
        let out = run(&faulty, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 3, "pre-write fault stderr: {}", out.stderr);
        assert!(root_pre_end.join(".fieldbook/pending.toml").exists());
    }
    std::fs::write(
        root_pre_end.join("corpus/registers/claims.csv"),
        &planned_claims,
    )
    .expect("write planned claims");
    std::fs::write(
        root_pre_end.join("corpus/registers/conflicts.csv"),
        &planned_conflicts,
    )
    .expect("write planned conflicts");
    std::fs::write(
        root_pre_end.join("corpus/registers/questions.csv"),
        &planned_questions,
    )
    .expect("write planned questions");
    {
        let w = world_with_role(root_pre_end, Some("owner"));
        answer(&w, NFD_CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out.code, 0,
            "post-write pre-end recovery with NFD input must exit 0, stderr: {}",
            out.stderr
        );
        assert!(w.prompts().is_empty(), "post-write recovery asks nothing");
        assert!(!root_pre_end.join(".fieldbook/pending.toml").exists());
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }

    // (b3) Partial-write crash (`claims.csv` fails) retrying with the same NFD input.
    let tmp_partial = temp_copy(&fixture_root());
    let root_partial = tmp_partial.path();
    {
        let w = world_with_role(root_partial, Some("owner"));
        answer(&w, NFD_CONTRARY_TEXT);
        answer(&w, "yes");
        let faulty = FaultyWorld::new(
            w,
            Fault::FailOnName {
                name: "claims.csv",
                kind: FaultKind::Io,
            },
        );
        let out = run(&faulty, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(out.code, 3, "partial fault stderr: {}", out.stderr);
        assert!(root_partial.join(".fieldbook/pending.toml").exists());
    }
    {
        let w = world_with_role(root_partial, Some("owner"));
        answer(&w, NFD_CONTRARY_TEXT);
        answer(&w, "yes");
        let out = run(&w, &verify_contradicted_args("CL-CMP-0002", TODAY));
        assert_eq!(
            out.code, 0,
            "partial recovery with NFD input must exit 0, stderr: {}",
            out.stderr
        );
        assert!(!root_partial.join(".fieldbook/pending.toml").exists());
        assert_eq!(
            table_at(root_partial, "corpus/registers/conflicts.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "XC-02"))
                .count(),
            1
        );
        assert_eq!(
            table_at(root_partial, "corpus/registers/questions.csv")
                .rows
                .iter()
                .filter(|r| r.cells.first().is_some_and(|c| c == "Q-003"))
                .count(),
            1
        );
        assert_eq!(count(&w, "write.begin"), 1);
        assert_eq!(count(&w, "write.end"), 1);
        assert_eq!(run(&w, &["audit", "verify"]).code, 0);
        assert_eq!(run(&w, &["check", "--strict", "--today", TODAY]).code, 0);
    }
}
