//! Integration tests for `fieldbook verify` over several claims (`verify-many`), each on a
//! temporary copy of `tests/fixtures/corpus-mini`.

#![expect(
    clippy::disallowed_methods,
    clippy::expect_used,
    reason = "integration tests prepare temporary fixtures and inspect written files and journal state"
)]

mod support;

use std::path::{Path, PathBuf};

use fieldbook::World;
use fieldbook_core::schema::table::read as read_csv;
use serde_json::Value;

use support::faulty::{Fault, FaultKind, FaultyWorld};
use support::temp_copy;
use support::world::TestWorld;

const TODAY: &str = "2026-03-01";
const CLAIMS: &str = "corpus/registers/claims.csv";
/// A fixture page whose one unchecked claim is `CL-CMP-0002`.
const PAGE_A: &str = "cmp-withhold-case";
/// A fixture page whose one unchecked claim is `CL-EST-0003`.
const PAGE_B: &str = "est-baseline-template";
/// A fixture page that also cites `CL-EST-0001`, which has no source and may not be verified.
const PAGE_BAD: &str = "est-rate-reference";

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/corpus-mini")
}

fn run(world: &dyn World, args: &[&str]) -> fieldbook::Outcome {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    fieldbook::run(&owned, world)
}

fn count(world: &dyn World, kind: &str) -> usize {
    let out = run(world, &["audit", "show", "--json", "--kind", kind]);
    assert_eq!(out.code, 0, "audit show failed: {}", out.stderr);
    let json: Value = serde_json::from_str(&out.stdout).expect("audit show json");
    json["events"].as_array().expect("events array").len()
}

fn world_with_role(root: &Path, role: &str) -> TestWorld {
    let state_dir = root.join(".fieldbook");
    std::fs::create_dir_all(&state_dir).expect("create .fieldbook");
    std::fs::write(
        state_dir.join("settings.toml"),
        format!("role = \"{role}\"\n"),
    )
    .expect("write settings.toml");
    let world = TestWorld::new(root);
    world.set_stdin_terminal(true);
    world
}

fn claims_bytes(root: &Path) -> Vec<u8> {
    std::fs::read(root.join(CLAIMS)).expect("read claims.csv")
}

/// The `verification` cell of one claim.
fn status(root: &Path, id: &str) -> String {
    let table = read_csv(&claims_bytes(root)).expect("parse claims.csv");
    let col = table
        .header
        .cells
        .iter()
        .position(|c| c == "verification")
        .expect("verification column");
    table
        .rows
        .iter()
        .find(|r| r.cells.first().is_some_and(|c| c == id))
        .map(|r| r.cells[col].clone())
        .expect("claim row")
}

#[test]
fn a_page_verifies_its_unchecked_claims_after_one_prompt() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");

    let out = run(
        &world,
        &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY],
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(out.stdout.lines().count(), 2, "stdout: {}", out.stdout);

    let prompts = world.prompts();
    assert_eq!(prompts.len(), 1, "one prompt lists every claim");
    assert!(prompts[0].contains("CL-CMP-0002") && prompts[0].contains("CL-EST-0003"));
    assert!(prompts[0].contains("Verified these 2 claims"));

    assert_eq!(status(root, "CL-CMP-0002"), "primary_source_supported");
    assert_eq!(status(root, "CL-EST-0003"), "primary_source_supported");
    assert_eq!(status(root, "CL-EST-0002"), "unchecked");
    assert_eq!(count(&world, "write.begin"), 1, "one audited write");
    assert_eq!(count(&world, "write.end"), 1);
    assert_eq!(run(&world, &["audit", "verify"]).code, 0);
    assert_eq!(
        run(&world, &["check", "--strict", "--today", TODAY]).code,
        0
    );
}

#[test]
fn except_leaves_the_named_claim_unchecked() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");

    let out = run(
        &world,
        &[
            "verify",
            "--page",
            PAGE_A,
            "--page",
            PAGE_B,
            "--except",
            "CL-EST-0003",
            "--on",
            TODAY,
        ],
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(status(root, "CL-CMP-0002"), "primary_source_supported");
    assert_eq!(status(root, "CL-EST-0003"), "unchecked");
}

#[test]
fn an_except_no_page_selects_is_refused_and_writes_nothing() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = claims_bytes(root);
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");

    let out = run(
        &world,
        &[
            "verify",
            "--page",
            PAGE_B,
            "--except",
            "CL-CMP-0002",
            "--on",
            TODAY,
        ],
    );
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("CL-CMP-0002"), "stderr: {}", out.stderr);
    assert!(world.prompts().is_empty());
    assert_eq!(claims_bytes(root), before);
}

#[test]
fn several_ids_are_one_write() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");

    let out = run(
        &world,
        &["verify", "CL-CMP-0002", "CL-EST-0003", "--on", TODAY],
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(status(root, "CL-CMP-0002"), "primary_source_supported");
    assert_eq!(status(root, "CL-EST-0003"), "primary_source_supported");
    assert_eq!(count(&world, "write.begin"), 1);
}

#[test]
fn any_answer_but_yes_writes_nothing() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = claims_bytes(root);
    let world = world_with_role(root, "owner");
    world.push_input_line("y");

    let out = run(
        &world,
        &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY],
    );
    assert_eq!(out.code, 1);
    assert_eq!(claims_bytes(root), before);
    assert_eq!(count(&world, "write.begin"), 0);
}

#[test]
fn one_ineligible_claim_refuses_the_whole_selection() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = claims_bytes(root);
    // CL-EST-0001 cites no source, so nothing on the page is written, CL-EST-0003 included.
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");

    let out = run(&world, &["verify", "--page", PAGE_BAD, "--on", TODAY]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("CL-EST-0001"), "stderr: {}", out.stderr);
    assert!(out.stderr.contains("--except"), "stderr: {}", out.stderr);
    assert!(world.prompts().is_empty());
    assert_eq!(claims_bytes(root), before);
}

#[test]
fn a_page_with_no_unchecked_claim_and_an_unknown_page_exit_1() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, "owner");

    let none = run(
        &world,
        &["verify", "--page", "cmp-review-steps", "--on", TODAY],
    );
    assert_eq!(none.code, 1);
    assert!(none.stderr.contains("nothing to verify"), "{}", none.stderr);

    let unknown = run(&world, &["verify", "--page", "no-such-page", "--on", TODAY]);
    assert_eq!(unknown.code, 1);
    assert!(
        unknown.stderr.contains("no-such-page"),
        "{}",
        unknown.stderr
    );
}

#[test]
fn an_agent_role_a_pipe_and_an_empty_selection_exit_2() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let before = claims_bytes(root);

    let agent = world_with_role(root, "agent");
    assert_eq!(
        run(
            &agent,
            &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY]
        )
        .code,
        2
    );

    let piped = world_with_role(root, "owner");
    piped.set_stdin_terminal(false);
    assert_eq!(
        run(
            &piped,
            &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY]
        )
        .code,
        2
    );

    let owner = world_with_role(root, "owner");
    assert_eq!(run(&owner, &["verify", "--on", TODAY]).code, 2);
    assert_eq!(
        run(
            &owner,
            &[
                "verify",
                "CL-CMP-0002",
                "--except",
                "CL-EST-0003",
                "--on",
                TODAY
            ]
        )
        .code,
        2
    );
    assert_eq!(claims_bytes(root), before);
}

#[test]
fn an_interrupted_page_verify_is_finished_by_the_same_command() {
    // The bytes a completed run leaves, from a separate copy.
    let done = temp_copy(&fixture_root());
    let done_world = world_with_role(done.path(), "owner");
    done_world.push_input_line("yes");
    assert_eq!(
        run(
            &done_world,
            &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY]
        )
        .code,
        0
    );
    let planned = claims_bytes(done.path());

    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");
    let faulty = FaultyWorld::new(
        world,
        Fault::FailOnName {
            name: "claims.csv",
            kind: FaultKind::Io,
        },
    );
    let out = run(
        &faulty,
        &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY],
    );
    assert_eq!(out.code, 3, "the run must be interrupted: {}", out.stderr);
    assert!(root.join(".fieldbook/pending.toml").exists());

    // The write reached the disk before the interruption: the page now selects nothing, and
    // the same command still finishes the pending operation without asking again.
    std::fs::write(root.join(CLAIMS), &planned).expect("write planned claims");
    let again = world_with_role(root, "owner");
    let out = run(
        &again,
        &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY],
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(again.prompts().is_empty(), "recovery asks nothing");
    assert!(out.stdout.contains("CL-CMP-0002") && out.stdout.contains("CL-EST-0003"));
    assert!(!root.join(".fieldbook/pending.toml").exists());
    assert_eq!(claims_bytes(root), planned);
    assert_eq!(count(&again, "write.begin"), 1);
    assert_eq!(count(&again, "write.end"), 1);
    assert_eq!(run(&again, &["audit", "verify"]).code, 0);
}

#[test]
fn an_interrupted_page_verify_whose_write_never_happened_is_retried() {
    let tmp = temp_copy(&fixture_root());
    let root = tmp.path();
    let world = world_with_role(root, "owner");
    world.push_input_line("yes");
    let faulty = FaultyWorld::new(
        world,
        Fault::FailOnName {
            name: "claims.csv",
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        run(
            &faulty,
            &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY]
        )
        .code,
        3
    );

    let again = world_with_role(root, "owner");
    again.push_input_line("yes");
    let out = run(
        &again,
        &["verify", "--page", PAGE_A, "--page", PAGE_B, "--on", TODAY],
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(status(root, "CL-CMP-0002"), "primary_source_supported");
    assert_eq!(status(root, "CL-EST-0003"), "primary_source_supported");
    assert!(!root.join(".fieldbook/pending.toml").exists());
    assert_eq!(run(&again, &["audit", "verify"]).code, 0);
}
