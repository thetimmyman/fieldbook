//! Binary tests for `fieldbook audit export` and `fieldbook audit verify --export`
//! (`audit-export` steps 5 to 11).

#![cfg(feature = "test-hooks")]
#![expect(
    clippy::expect_used,
    clippy::disallowed_methods,
    reason = "integration tests copy fixtures, inspect export folders, and drive the real binary"
)]

mod support;

#[path = "support/policy.rs"]
mod policy_support;

use std::path::{Path, PathBuf};

use fieldbook::World;
use fieldbook::io::audit_export::{Layout, export, store_uid_of};
use fieldbook::io::journal::{AtomicStage, Journal, set_atomic_stage_hook};
use fieldbook::io::state;
use fieldbook::policy::PolicyCtx;
use fieldbook_core::audit::export::{Manifest, plan_export, verify_export};
use fieldbook_core::audit::{
    DestKind, EventPayload, Kind, LabelSet, Now, Sha256, Via, Word, ZERO_HASH,
    chain::{seal_body, split_hash_suffix},
};
use fieldbook_core::check::Code;
use fieldbook_core::labels::PlaceFacts;
use fieldbook_core::policy::{ClosedWhy, Policy, Seen};
use policy_support::write_policy;
use support::world::TestWorld;

const AUDIT_POLICY: &str = include_str!("../../../tests/fixtures/policy/audit.toml.in");
const GOLDEN_VERIFY_EXPORT: &str =
    include_str!("../../../tests/golden/json/audit-verify-export.json");
const STEPS_RS: &str = include_str!("../src/io/audit_export.rs");
const EXPORT_RS: &str = include_str!("../../fieldbook-core/src/audit/export.rs");

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_mini() -> PathBuf {
    repo_root().join("tests/fixtures/corpus-mini")
}

fn fixture_today() -> Now {
    let date = fieldbook_core::CivilDate::parse("2026-03-01").expect("fixture date");
    Now::new(date, 43_200).expect("fixture time")
}

struct Fx {
    tmp: tempfile::TempDir,
    state: PathBuf,
    sink: PathBuf,
    policy_path: PathBuf,
    policy_ctx: PolicyCtx,
}

/// A path as the inside of a TOML basic string (Windows paths hold backslashes).
fn toml_escape(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "\\\\")
}

fn fixture() -> Fx {
    let tmp = tempfile::tempdir().expect("temp dir");
    let state = tmp.path().join("state");
    support::copy_dir_recursive(&repo_root().join("tests/fixtures/state-mini"), &state)
        .expect("copy state-mini");
    let sink = tmp.path().join("sink");
    std::fs::create_dir_all(&sink).expect("create sink");
    let text = AUDIT_POLICY.replace("SINK", &toml_escape(&sink));
    let policy_path = write_policy(tmp.path(), "policy.toml", &text);
    let policy = Policy::parse(&text, None).expect("parse audit policy");
    let policy_ctx = PolicyCtx::loaded(policy);
    Fx {
        tmp,
        state,
        sink,
        policy_path,
        policy_ctx,
    }
}

fn sink_canon(fx: &Fx) -> PathBuf {
    // The program resolves paths without the Windows verbatim prefix; the facts are keyed by that.
    let canon = fx.sink.canonicalize().expect("canonical sink");
    let text = canon.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => canon,
    }
}

fn open<'a>(world: &'a TestWorld, fx: &Fx) -> Journal<'a> {
    state::open(world, &fx.state, Via::Cli).expect("open journal")
}

fn manifest_path(fx: &Fx, file: &str) -> PathBuf {
    fx.sink.join(file)
}

fn read_manifest(fx: &Fx, name: &str) -> Manifest {
    let text = std::fs::read_to_string(manifest_path(fx, name)).expect("read manifest");
    Manifest::parse(&text).expect("parse manifest")
}

fn planned_name(journal: &Journal<'_>, policy: &PolicyCtx) -> String {
    let lines = journal.lines().expect("journal lines");
    let chain = lines
        .first()
        .map(|line| line.hash.clone())
        .unwrap_or_else(Sha256::zero);
    let since = journal
        .last_export_to_seq()
        .map_or(1, |seq| seq.saturating_add(1));
    plan_export(
        &lines,
        chain,
        journal.writer(),
        &store_uid_of(journal),
        since,
        policy.hash.clone(),
        env!("CARGO_PKG_VERSION"),
    )
    .expect("plan")
    .file_name
}

fn no_sink_policy() -> Policy {
    Policy::parse("policy_schema = 1\nrevision = 1\n", None).expect("parse no-audit policy")
}

fn labelled_policy(sink: &Path) -> Policy {
    let text = format!(
        concat!(
            "policy_schema = 1\nrevision = 1\n",
            "[[label]]\nid = \"np-0007\"\n",
            "title = \"Synthetic NDA title canary\"\n",
            "banner = \"Synthetic NDA banner canary\"\n",
            "[audit]\nsink = {:?}\nmax_unshipped_hours = 24\n"
        ),
        sink.to_string_lossy()
    );
    Policy::parse(&text, None).expect("parse labelled policy")
}

fn events(fx: &Fx) -> Vec<fieldbook_core::audit::Event> {
    fieldbook::io::journal::read_valid_events_prefix(&fx.state)
}

fn audit_export_events(fx: &Fx) -> Vec<fieldbook_core::audit::Event> {
    events(fx)
        .into_iter()
        .filter(|event| matches!(event.payload, EventPayload::AuditExport { .. }))
        .collect()
}

#[test]
fn export_writes_the_lines_and_a_manifest_under_the_sink() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    assert!(report.written);
    assert!(report.events > 0);
    assert!(fx.sink.join(&report.file).is_file());
    assert!(fx.sink.join(&report.manifest).is_file());
    let count = std::fs::read_dir(&fx.sink).expect("read sink").count();
    assert_eq!(count, 2);
}

// control: AL-06
#[test]
fn the_exported_file_equals_the_journal_lines() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let expected_lines = journal.lines().expect("journal lines before export");
    let expected_first = expected_lines.first().expect("first line").seq;
    let expected_last = expected_lines.last().expect("last line").seq;
    let expected_head = expected_lines.last().expect("last line").hash.clone();
    let expected_bytes: String = expected_lines
        .iter()
        .map(|line| line.raw.as_str())
        .collect();
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    assert!(report.written);
    assert_eq!(report.events, expected_lines.len());
    assert_eq!(report.first_seq, expected_first);
    assert_eq!(report.last_seq, expected_last);
    assert_eq!(report.head, expected_head);
    let exported = std::fs::read(fx.sink.join(&report.file)).expect("read export");
    assert_eq!(exported, expected_bytes.as_bytes());
}

#[test]
fn a_second_export_starts_after_the_last_exported_seq() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let first = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("first export");
    let second = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("second export");
    assert_eq!(second.first_seq, first.last_seq + 1);
    assert_ne!(first.file, second.file);
}

#[test]
fn since_one_re_exports_everything_with_equal_bytes() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let first = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("first export");
    let first_bytes = std::fs::read(fx.sink.join(&first.file)).expect("read first");
    let again = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        Some(1),
    )
    .expect("re-export");
    assert_eq!(again.first_seq, 1);
    let again_bytes = std::fs::read(fx.sink.join(&again.file)).expect("read again");
    assert!(
        again_bytes.starts_with(&first_bytes),
        "the re-export must carry the first export's lines unchanged"
    );
}

// control: AL-06
#[test]
fn a_file_with_other_bytes_is_fb0806_and_nothing_is_written() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let name = planned_name(&journal, &fx.policy_ctx);
    let path = fx.sink.join(&name);
    std::fs::write(&path, b"x").expect("plant conflicting bytes");
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("conflict must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(std::fs::read(&path).expect("read planted"), b"x");
    assert!(
        audit_export_events(&fx).is_empty(),
        "a refused export writes no audit.export event"
    );

    let approved = b"approved-bytes\n";
    let (allowed, audited, direct) =
        one_file_transaction(&world, &fx, &mut journal, "conflict-static.jsonl", approved);
    std::fs::write(&direct, b"x").expect("plant conflicting bytes");
    let err = fieldbook::io::write_export(&world, &allowed, &audited, &direct, approved)
        .expect_err("write_export must not overwrite other bytes");
    assert!(matches!(err, fieldbook::io::WriteExportError::Conflict));
    assert_eq!(std::fs::read(&direct).expect("read planted"), b"x");
    let _ = journal.end(audited, Word::new_static("failed"));
}

#[test]
fn a_target_outside_the_sink_is_refused() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        Some(fx.tmp.path()),
        None,
    )
    .expect_err("outside sink must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "no-row");
}

#[test]
fn a_sink_inside_the_data_root_is_refused() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let text = AUDIT_POLICY.replace("SINK", &toml_escape(&fx.state));
    let policy = Policy::parse(&text, None).expect("parse policy");
    let ctx = PolicyCtx::loaded(policy);
    let mut journal = open(&world, &fx);
    let err = export(&world, &Layout::of(&world), &ctx, &mut journal, None, None)
        .expect_err("sink inside the data root must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "store");
}

fn refuse_events(fx: &Fx) -> usize {
    events(fx)
        .iter()
        .filter(|event| matches!(event.payload, EventPayload::Refuse { .. }))
        .count()
}

#[test]
fn a_sink_that_holds_the_data_root_is_refused_and_journaled() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    // The state folder lies below the temp folder, so a sink at the temp folder holds it.
    let text = AUDIT_POLICY.replace("SINK", &toml_escape(fx.tmp.path()));
    let ctx = PolicyCtx::loaded(Policy::parse(&text, None).expect("parse policy"));
    let mut journal = open(&world, &fx);
    let before = refuse_events(&fx);
    let err = export(&world, &Layout::of(&world), &ctx, &mut journal, None, None)
        .expect_err("a sink above the data root must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "store");
    assert_eq!(refuse_events(&fx), before + 1);
    assert!(
        std::fs::read_dir(fx.tmp.path())
            .expect("read")
            .flatten()
            .all(|entry| !entry.file_name().to_string_lossy().ends_with(".jsonl")),
        "nothing was written beside the data root"
    );
}

#[test]
fn a_target_with_dot_dot_that_leaves_the_sink_is_refused() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let outside = fx.tmp.path().join("elsewhere");
    std::fs::create_dir_all(&outside).expect("create");
    let sneaky = fx.sink.join("..").join("elsewhere");
    let mut journal = open(&world, &fx);
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        Some(&sneaky),
        None,
    )
    .expect_err("a .. path out of the sink must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert!(matches!(err.reason, "no-row" | "store"), "{}", err.reason);
    assert_eq!(std::fs::read_dir(&outside).expect("read").count(), 0);
}

#[cfg(unix)]
#[test]
fn a_symlinked_folder_below_the_sink_that_leaves_it_is_refused() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let outside = fx.tmp.path().join("elsewhere");
    std::fs::create_dir_all(&outside).expect("create");
    std::os::unix::fs::symlink(&outside, fx.sink.join("link")).expect("symlink");
    let mut journal = open(&world, &fx);
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        Some(&fx.sink.join("link")),
        None,
    )
    .expect_err("a symlink out of the sink must be refused");
    assert_eq!(err.reason, "no-row");
    assert_eq!(std::fs::read_dir(&outside).expect("read").count(), 0);
}

#[cfg(unix)]
#[test]
fn a_symlink_at_a_planned_file_name_is_never_followed() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let planned = planned_name(&journal, &fx.policy_ctx);
    let victim = fx.tmp.path().join("victim.txt");
    std::fs::write(&victim, b"keep me\n").expect("victim");
    std::os::unix::fs::symlink(&victim, fx.sink.join(&planned)).expect("symlink");
    let result = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    );
    assert!(result.is_err(), "a planted symlink must stop the export");
    assert_eq!(std::fs::read(&victim).expect("read"), b"keep me\n");
}

#[test]
fn an_unreadable_planned_file_is_refused_and_journaled() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let planned = planned_name(&journal, &fx.policy_ctx);
    // A folder at the planned name cannot be read as a file.
    std::fs::create_dir_all(fx.sink.join(&planned)).expect("create");
    let before = refuse_events(&fx);
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("an unreadable target must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(refuse_events(&fx), before + 1);
}

#[test]
fn a_sink_in_a_sync_root_is_refused() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    world.set_place(
        &sink_canon(&fx),
        PlaceFacts {
            reparse: false,
            sync_root: true,
            network: false,
        },
    );
    let mut journal = open(&world, &fx);
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("sync-root sink must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "store");
}

#[test]
fn a_sink_on_a_network_share_is_valid() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    world.set_place(
        &sink_canon(&fx),
        PlaceFacts {
            reparse: false,
            sync_root: false,
            network: true,
        },
    );
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("network sink is valid");
    assert!(report.written);
}

#[test]
fn the_floor_has_no_sink_and_is_fb0806() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let args = vec![
        "audit".to_owned(),
        "export".to_owned(),
        "--state".to_owned(),
        fx.state.to_string_lossy().into_owned(),
    ];
    let outcome = fieldbook::run(&args, &world);
    assert_eq!(outcome.code, 1, "stderr: {}", outcome.stderr);
    assert!(
        outcome.stderr.contains("FB0806"),
        "stderr: {}",
        outcome.stderr
    );
    assert!(outcome.stderr.contains("no [audit] sink"));
}

#[test]
fn a_policy_with_no_audit_table_is_fb0806() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let ctx = PolicyCtx::loaded(no_sink_policy());
    let mut journal = open(&world, &fx);
    let err = export(&world, &Layout::of(&world), &ctx, &mut journal, None, None)
        .expect_err("no audit table must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "no-row");
}

#[test]
fn a_closed_policy_exports_to_the_recorded_sink() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut ctx = PolicyCtx::closed(ClosedWhy::Invalid);
    ctx.seen_to_record = Some(Seen {
        revision: 1,
        hash: Sha256::digest(b"synthetic-policy"),
        audit_sink: Some(fx.sink.clone()),
    });
    let mut journal = open(&world, &fx);
    let report = export(&world, &Layout::of(&world), &ctx, &mut journal, None, None)
        .expect("closed export to the recorded sink");
    assert!(report.written);
}

#[test]
fn a_closed_policy_with_no_recorded_sink_is_fb0806() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let ctx = PolicyCtx::closed(ClosedWhy::Invalid);
    let mut journal = open(&world, &fx);
    let err = export(&world, &Layout::of(&world), &ctx, &mut journal, None, None)
        .expect_err("closed without a recorded sink must be refused");
    assert_eq!(err.code, Code::Fb0806);
}

#[test]
fn the_events_are_begin_then_files_then_end_then_audit_export() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let tail: Vec<Kind> = events(&fx)
        .iter()
        .rev()
        .take(3)
        .rev()
        .map(|event| event.kind())
        .collect();
    assert_eq!(
        tail,
        vec![Kind::WriteBegin, Kind::WriteEnd, Kind::AuditExport]
    );
    let tail = events(&fx);
    let begin = tail
        .iter()
        .rev()
        .find(|event| event.kind() == Kind::WriteBegin)
        .expect("write.begin");
    match &begin.payload {
        EventPayload::WriteBegin {
            dest,
            labels,
            policy,
            ..
        } => {
            assert_eq!(*dest, Some(DestKind::Audit));
            assert_eq!(labels, &LabelSet::public());
            assert!(policy.is_some());
        }
        other => panic!("unexpected begin payload: {other:?}"),
    }
    let end = tail
        .iter()
        .rev()
        .find(|event| event.kind() == Kind::WriteEnd)
        .expect("write.end");
    match &end.payload {
        EventPayload::WriteEnd { outcome, dest, .. } => {
            assert_eq!(outcome.as_str(), "ok");
            assert_eq!(*dest, Some(DestKind::Audit));
        }
        other => panic!("unexpected end payload: {other:?}"),
    }
}

#[test]
fn audit_export_carries_range_head_and_policy() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let found = audit_export_events(&fx);
    let last = found.last().expect("audit.export");
    match &last.payload {
        EventPayload::AuditExport {
            from_seq,
            to_seq,
            head,
            policy,
            ..
        } => {
            assert_eq!(from_seq.value(), report.first_seq);
            assert_eq!(to_seq.value(), report.last_seq);
            assert_eq!(head, &report.head);
            assert_eq!(policy, &fx.policy_ctx.hash);
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn a_refusal_appends_a_refuse_event_with_dest_audit() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let ctx = PolicyCtx::loaded(no_sink_policy());
    let mut journal = open(&world, &fx);
    let _ =
        export(&world, &Layout::of(&world), &ctx, &mut journal, None, None).expect_err("refused");
    let tail = events(&fx);
    let last = tail.last().expect("a refusal event");
    match &last.payload {
        EventPayload::Refuse {
            code, dest, labels, ..
        } => {
            assert_eq!(code.id(), "FB0806");
            assert_eq!(*dest, Some(DestKind::Audit));
            assert_eq!(labels, &Some(LabelSet::public()));
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn nothing_new_writes_nothing() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let end = journal.lines().expect("lines").last().expect("a line").seq;
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        Some(end + 1),
    )
    .expect("nothing new");
    assert!(!report.written);
    assert_eq!(std::fs::read_dir(&fx.sink).expect("read sink").count(), 0);
    assert!(audit_export_events(&fx).is_empty());
}

#[test]
fn default_export_carries_the_previous_exports_own_events() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let first = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("first export");
    let second = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("second export");
    let begin_line = journal
        .lines()
        .expect("lines")
        .into_iter()
        .find(|line| line.seq == first.last_seq + 1)
        .expect("the first export's write.begin");
    let second_bytes = std::fs::read(fx.sink.join(&second.file)).expect("read second");
    assert!(
        second_bytes.starts_with(begin_line.raw.as_bytes()),
        "the second default export must start at the first one's write.begin"
    );
}

#[test]
fn verify_export_needs_no_state_folder() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = manifest_path(&fx, &report.manifest);
    let empty_state = fx.tmp.path().join("empty-state");
    std::fs::create_dir_all(&empty_state).expect("empty state");
    let bare = TestWorld::with_state(&corpus_mini(), &empty_state);
    let args = vec![
        "audit".to_owned(),
        "verify".to_owned(),
        "--export".to_owned(),
        manifest.to_string_lossy().into_owned(),
        "--state".to_owned(),
        empty_state.to_string_lossy().into_owned(),
    ];
    let outcome = fieldbook::run(&args, &bare);
    assert_eq!(outcome.code, 0, "stderr: {}", outcome.stderr);
    assert!(
        outcome.stdout.starts_with("export ok:"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn verify_export_json_matches_the_golden() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = manifest_path(&fx, &report.manifest);
    let args = vec![
        "audit".to_owned(),
        "verify".to_owned(),
        "--export".to_owned(),
        manifest.to_string_lossy().into_owned(),
        "--json".to_owned(),
    ];
    let outcome = fieldbook::run(&args, &world);
    assert_eq!(outcome.code, 0, "stderr: {}", outcome.stderr);
    assert_eq!(outcome.stdout, GOLDEN_VERIFY_EXPORT);
}

#[test]
fn export_starts_no_process_and_opens_no_socket() {
    for (name, source) in [
        ("io/audit_export.rs", STEPS_RS),
        ("audit/export.rs", EXPORT_RS),
    ] {
        for needle in [
            "std::process",
            "Command::new",
            "TcpStream",
            "TcpListener",
            "UdpSocket",
            "std::net",
        ] {
            assert!(
                !source.contains(needle),
                "{name} must not name `{needle}`: the export makes no connection and starts no process"
            );
        }
    }
}

#[test]
fn the_manifest_names_the_store_uid() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let text = std::fs::read_to_string(fx.sink.join(&report.manifest)).expect("manifest");
    assert!(text.contains("store_uid = \"00000000-0000-0000-0000-000000000000\""));
}

#[test]
fn the_event_and_the_manifest_carry_the_same_store_uid() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = read_manifest(&fx, &report.manifest);
    let event = audit_export_events(&fx).pop().expect("audit.export");
    match event.payload {
        EventPayload::AuditExport { store_uid, .. } => {
            assert_eq!(store_uid.as_str(), manifest.store_uid);
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn a_failed_export_does_not_reset_the_age() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    world.set_now(Now::new(fixture_today().date, 3600).expect("time"));
    let mut journal = open(&world, &fx);
    export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("first export");
    let exported_at = journal.last_time_of(Kind::AuditExport).expect("exported");
    world.set_now(Now::new(fixture_today().date, 7200).expect("time"));
    let name = planned_name(&journal, &fx.policy_ctx);
    std::fs::write(fx.sink.join(&name), b"x").expect("plant conflict");
    let _ = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("refused");
    assert_eq!(journal.last_time_of(Kind::AuditExport), Some(exported_at));
}

#[test]
fn shipped_uses_the_newest_export() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let early = Now::new(fixture_today().date, 3600).expect("time");
    world.set_now(early);
    let mut journal = open(&world, &fx);
    export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("first export");
    let late = Now::new(fixture_today().date, 7200).expect("time");
    world.set_now(late);
    export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("second export");
    assert_eq!(journal.last_time_of(Kind::AuditExport), Some(late));
}

#[test]
fn no_title_or_banner_in_the_export() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let policy = labelled_policy(&fx.sink);
    let ctx = PolicyCtx::loaded(policy);
    let mut journal = open(&world, &fx);
    let report =
        export(&world, &Layout::of(&world), &ctx, &mut journal, None, None).expect("export");
    let text = std::fs::read_to_string(fx.sink.join(&report.file)).expect("read file");
    let manifest = std::fs::read_to_string(fx.sink.join(&report.manifest)).expect("read manifest");
    for canary in ["Synthetic NDA title canary", "Synthetic NDA banner canary"] {
        assert!(!text.contains(canary), "export holds `{canary}`");
        assert!(!manifest.contains(canary), "manifest holds `{canary}`");
    }
}

#[test]
fn audit_export_does_not_trigger_store_reminder() {
    let fx = fixture();
    std::fs::write(
        fx.state.join("settings.toml"),
        concat!(
            "role = \"lead\"\n",
            "[backup]\nwarn_after_days = 0\n",
            "[[backup.target]]\nid = \"t\"\nkind = \"folder\"\npath = \""
        )
        .to_owned()
            + &toml_escape(&fx.tmp.path().join("backups"))
            + "\"\n",
    )
    .expect("write settings");
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let args = vec![
        "audit".to_owned(),
        "export".to_owned(),
        "--state".to_owned(),
        fx.state.to_string_lossy().into_owned(),
        "--policy".to_owned(),
        fx.policy_path.to_string_lossy().into_owned(),
    ];
    let outcome = fieldbook::run(&args, &world);
    assert_eq!(outcome.code, 0, "stderr: {}", outcome.stderr);
    assert!(
        !Journal::thread_wrote_store(),
        "an audit export writes outside the store and must not set wrote_store"
    );
    assert!(
        !outcome.stderr.to_ascii_lowercase().contains("backup"),
        "stderr: {}",
        outcome.stderr
    );
}

#[test]
fn audit_output_preserves_selected_lines_when_closed() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut ctx = PolicyCtx::closed(ClosedWhy::Invalid);
    ctx.seen_to_record = Some(Seen {
        revision: 1,
        hash: Sha256::digest(b"synthetic-policy"),
        audit_sink: Some(fx.sink.clone()),
    });
    let mut journal = open(&world, &fx);
    let expected_lines = journal.lines().expect("lines before export");
    let expected_last = expected_lines.last().expect("last line");
    let expected_bytes: String = expected_lines
        .iter()
        .map(|line| line.raw.as_str())
        .collect();
    let report =
        export(&world, &Layout::of(&world), &ctx, &mut journal, None, None).expect("closed export");
    assert_eq!(report.events, expected_lines.len());
    assert_eq!(report.last_seq, expected_last.seq);
    assert_eq!(report.head, expected_last.hash);
    let exported = std::fs::read(fx.sink.join(&report.file)).expect("read");
    assert_eq!(exported, expected_bytes.as_bytes());
}

#[test]
fn audit_output_binds_both_paths_and_hashes() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let journal_path = fx.sink.join(&report.file);
    let manifest_path = fx.sink.join(&report.manifest);
    assert!(journal_path.is_file());
    assert!(manifest_path.is_file());
    let manifest = read_manifest(&fx, &report.manifest);
    assert_eq!(manifest.file, report.file);
    let exported = std::fs::read(&journal_path).expect("read export");
    assert_eq!(manifest.lines_sha256, Sha256::digest(&exported));
    let begin = events(&fx)
        .into_iter()
        .rev()
        .find(|event| event.kind() == Kind::WriteBegin)
        .expect("write.begin");
    match begin.payload {
        EventPayload::WriteBegin {
            files,
            dest,
            path_sha256,
            policy,
            ..
        } => {
            assert_eq!(files.value(), 2);
            assert_eq!(dest, Some(DestKind::Audit));
            assert!(path_sha256.is_some());
            assert!(policy.is_some());
        }
        other => panic!("unexpected payload: {other:?}"),
    }
}

#[test]
fn audit_export_binds_both_files() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = read_manifest(&fx, &report.manifest);
    let exported = std::fs::read(fx.sink.join(&report.file)).expect("read export");
    assert_eq!(manifest.lines_sha256, Sha256::digest(&exported));
    assert!(
        verify_export(
            &std::fs::read_to_string(fx.sink.join(&report.manifest)).expect("manifest"),
            &exported,
            None,
            None
        )
        .is_empty()
    );
}

fn one_file_transaction<'a>(
    world: &'a TestWorld,
    fx: &Fx,
    journal: &mut Journal<'a>,
    name: &str,
    bytes: &[u8],
) -> (fieldbook_core::egress::Allowed, fieldbook::Audited, PathBuf) {
    let path = fx.sink.join(name);
    let delivery = fieldbook_core::egress::Delivery::single_write(&path, bytes, None);
    let effective = fx.policy_ctx.effective_policy(world);
    let allowed = match fieldbook_core::egress::check(
        &effective,
        &fieldbook_core::egress::Dest::Audit,
        Some(&LabelSet::public()),
        Some(&delivery),
        world.now(),
        fieldbook_core::egress::shipped(journal.last_time_of(Kind::AuditExport), world.now()),
    ) {
        fieldbook_core::egress::Decision::Allowed(allowed) => allowed,
        fieldbook_core::egress::Decision::Denied(denial) => panic!("denied: {denial}"),
    };
    let write_set = fieldbook_core::audit::WriteSet {
        labels: LabelSet::public(),
        files: vec![fieldbook_core::audit::WriteFile::new(
            name.to_owned(),
            Sha256::digest(bytes).as_str().to_owned(),
        )],
        affected: Vec::new(),
    };
    let audited = journal
        .begin_export("audit export", &write_set, &allowed, &sink_canon(fx))
        .expect("begin export");
    (allowed, audited, path)
}

#[test]
fn changed_export_file_is_refused() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let approved = b"approved-bytes\n";
    let (allowed, audited, path) =
        one_file_transaction(&world, &fx, &mut journal, "approved.jsonl", approved);
    let err = fieldbook::io::write_export(&world, &allowed, &audited, &path, b"other-bytes\n")
        .expect_err("changed payload must be refused");
    assert!(matches!(err, fieldbook::io::WriteExportError::Io(_)));
    assert!(!path.exists());
    let rogue = fx.sink.join("rogue.jsonl");
    let err = fieldbook::io::write_export(&world, &allowed, &audited, &rogue, approved)
        .expect_err("changed target must be refused");
    assert!(matches!(err, fieldbook::io::WriteExportError::Io(_)));
    assert!(!rogue.exists());
    let _ = journal.end(audited, Word::new_static("failed"));
}

#[test]
fn file_created_after_export_preflight_is_not_overwritten() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let planned = planned_name(&journal, &fx.policy_ctx);
    let manifest_name = planned.replace(".jsonl", ".manifest.toml");
    let manifest_path = fx.sink.join(&manifest_name);
    let journal_name = planned.clone();
    let manifest_for_hook = manifest_path.clone();
    set_atomic_stage_hook(Some(std::sync::Arc::new(move |stage, path| {
        if stage == AtomicStage::BeforeRename
            && path.file_name().and_then(|n| n.to_str()) == Some(journal_name.as_str())
        {
            let _ = std::fs::write(&manifest_for_hook, b"other-bytes\n");
        }
    })));
    let result = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    );
    set_atomic_stage_hook(None);
    let err = result.expect_err("a conflict in the race window must be refused");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "mismatch");
    assert_eq!(
        std::fs::read(&manifest_path).expect("read conflicting file"),
        b"other-bytes\n"
    );
    assert!(audit_export_events(&fx).is_empty());
}

#[test]
fn a_first_file_created_in_the_race_window_is_not_replaced() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let planned = planned_name(&journal, &fx.policy_ctx);
    let target = fx.sink.join(&planned);
    let for_hook = target.clone();
    let name = planned.clone();
    set_atomic_stage_hook(Some(std::sync::Arc::new(move |stage, path| {
        if stage == AtomicStage::BeforeRename
            && path.file_name().and_then(|n| n.to_str()) == Some(name.as_str())
        {
            let _ = std::fs::write(&for_hook, b"first writer\n");
        }
    })));
    let result = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    );
    set_atomic_stage_hook(None);
    let err = result.expect_err("a file that appeared first must win");
    assert_eq!(err.reason, "mismatch");
    assert_eq!(std::fs::read(&target).expect("read"), b"first writer\n");
    assert!(audit_export_events(&fx).is_empty());
}

#[test]
fn an_existing_zero_byte_file_is_refused_and_never_replaced() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let planned = planned_name(&journal, &fx.policy_ctx);
    let target = fx.sink.join(&planned);
    std::fs::write(&target, b"").expect("plant zero-byte file");
    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("an existing zero-byte file must never be overwritten");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "mismatch");
    assert_eq!(std::fs::read(&target).expect("read"), b"");
    assert!(audit_export_events(&fx).is_empty());

    // A zero-byte file created in the race window right before commit must also win without
    // being overwritten.
    let fx2 = fixture();
    let world2 = TestWorld::with_state(&corpus_mini(), &fx2.state);
    let mut journal2 = open(&world2, &fx2);
    let planned2 = planned_name(&journal2, &fx2.policy_ctx);
    let target2 = fx2.sink.join(&planned2);
    let for_hook = target2.clone();
    let hook_name = planned2.clone();
    set_atomic_stage_hook(Some(std::sync::Arc::new(move |stage, path| {
        if stage == AtomicStage::BeforeRename
            && path.file_name().and_then(|n| n.to_str()) == Some(hook_name.as_str())
        {
            let _ = std::fs::write(&for_hook, b"");
        }
    })));
    let res = export(
        &world2,
        &Layout::of(&world2),
        &fx2.policy_ctx,
        &mut journal2,
        None,
        None,
    );
    set_atomic_stage_hook(None);
    let err2 = res.expect_err("a zero-byte file appearing before commit must be refused");
    assert_eq!(err2.code, Code::Fb0806);
    assert_eq!(err2.reason, "mismatch");
    assert_eq!(std::fs::read(&target2).expect("read"), b"");
    assert!(audit_export_events(&fx2).is_empty());
}

#[test]
fn failed_second_write_leaves_recoverable_segment_and_next_run_reconciles_without_deletes() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let initial_lines = journal.lines().expect("lines before export");
    let initial_last = initial_lines.last().expect("last line").seq;
    let initial_bytes: Vec<u8> = initial_lines
        .iter()
        .flat_map(|line| line.raw.as_bytes().iter().copied())
        .collect();
    let planned_seg = planned_name(&journal, &fx.policy_ctx);
    let planned_man = planned_seg.replace(".jsonl", ".manifest.toml");

    // Simulate a failed second write: place an unreadable directory at the manifest path during
    // BeforeRename of the segment so the segment publishes cleanly and the manifest write fails.
    let seg_name_for_hook = planned_seg.clone();
    let man_dir_for_hook = fx.sink.join(&planned_man);
    set_atomic_stage_hook(Some(std::sync::Arc::new(move |stage, path| {
        if stage == AtomicStage::BeforeRename
            && path.file_name().and_then(|n| n.to_str()) == Some(seg_name_for_hook.as_str())
        {
            let _ = std::fs::create_dir(&man_dir_for_hook);
        }
    })));
    let first_err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("manifest write failure must refuse the export");
    set_atomic_stage_hook(None);
    assert_eq!(first_err.code, Code::Fb0806);
    assert!(
        audit_export_events(&fx).is_empty(),
        "failed export must record no audit.export receipt"
    );
    assert_eq!(journal.last_export_to_seq(), None);
    assert_eq!(journal.last_time_of(Kind::AuditExport), None);

    // Recoverable evidence remains in the sink untouched.
    assert_eq!(
        std::fs::read(fx.sink.join(&planned_seg)).expect("read segment"),
        initial_bytes
    );

    // Clear the transient obstruction (the test-only directory blocking the manifest name) and
    // run the next export: it must reconcile the exact partial pair deterministically without
    // deleting or replacing the existing segment.
    std::fs::remove_dir(fx.sink.join(&planned_man)).expect("clear transient obstruction");

    #[cfg(unix)]
    let seg_inode_before = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(fx.sink.join(&planned_seg))
            .expect("meta")
            .ino()
    };

    let reconciled = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("reconcile partial pair");
    assert!(reconciled.written);
    assert_eq!(reconciled.first_seq, 1);
    assert_eq!(reconciled.last_seq, initial_last);
    assert_eq!(reconciled.file, planned_seg);
    assert_eq!(reconciled.manifest, planned_man);
    assert_eq!(
        std::fs::read(fx.sink.join(&planned_seg)).expect("read reconciled segment"),
        initial_bytes
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        let seg_inode_after = std::fs::metadata(fx.sink.join(&planned_seg))
            .expect("meta")
            .ino();
        assert_eq!(
            seg_inode_before, seg_inode_after,
            "reconciliation must preserve the existing segment file in place without replacing or deleting it"
        );
    }

    // The reconciled pair verifies offline.
    let manifest_text =
        std::fs::read_to_string(fx.sink.join(&reconciled.manifest)).expect("read manifest");
    assert_eq!(
        verify_export(&manifest_text, &initial_bytes, None, None),
        Vec::new()
    );

    // The following default export continues contiguously at initial_last + 1 with zero deletes.
    let next = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("follow-up export");
    assert_eq!(next.first_seq, initial_last + 1);
    assert_eq!(std::fs::read_dir(&fx.sink).expect("read sink").count(), 4);
}

#[test]
fn orphan_manifest_partial_pair_is_reconciled_deterministically_without_deletes() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let lines = journal.lines().expect("lines");
    let chain = lines.first().expect("first").hash.clone();
    let first_half_end = lines.len() as u64 - 1;
    let plan_first = fieldbook_core::audit::export::plan_export_range(
        &lines,
        chain,
        journal.writer(),
        &store_uid_of(&journal),
        1,
        first_half_end,
        fx.policy_ctx.hash.clone(),
        env!("CARGO_PKG_VERSION"),
    )
    .expect("plan first half");
    std::fs::write(
        fx.sink.join(&plan_first.manifest_name),
        plan_first.manifest_text(),
    )
    .expect("plant orphan manifest");

    let reconciled = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("reconcile orphan manifest");
    assert_eq!(reconciled.first_seq, 1);
    assert_eq!(reconciled.last_seq, first_half_end);
    assert_eq!(reconciled.file, plan_first.file_name);
    assert_eq!(reconciled.manifest, plan_first.manifest_name);
    assert_eq!(
        std::fs::read(fx.sink.join(&plan_first.file_name)).expect("segment"),
        plan_first.bytes
    );
    assert_eq!(
        verify_export(
            &plan_first.manifest_text(),
            &std::fs::read(fx.sink.join(&plan_first.file_name)).expect("segment"),
            None,
            None,
        ),
        Vec::new()
    );
}

#[test]
fn gapped_export_preserves_cursor_and_freshness_until_gap_is_filled() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let t1 = Now::new(fixture_today().date, 3600).expect("t1");
    let t2 = Now::new(fixture_today().date, 7200).expect("t2");
    let t3 = Now::new(fixture_today().date, 10_800).expect("t3");

    world.set_now(t1);
    let mut journal = open(&world, &fx);
    let first = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("first export");
    assert_eq!(journal.last_export_to_seq(), Some(first.last_seq));
    assert_eq!(journal.last_time_of(Kind::AuditExport), Some(t1));

    // Export a trailing range that leaves a gap after `first.last_seq`.
    world.set_now(t2);
    let gapped_since = first.last_seq + 3;
    let gapped = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        Some(gapped_since),
    )
    .expect("gapped export");
    assert!(gapped.written);
    assert_eq!(gapped.first_seq, gapped_since);

    // Cursor and freshness must remain pinned to the contiguous prefix from t1 across both the
    // journal reader and the policy snapshot provider.
    assert_eq!(journal.last_export_to_seq(), Some(first.last_seq));
    assert_eq!(journal.last_time_of(Kind::AuditExport), Some(t1));
    assert_eq!(
        fieldbook::io::journal::last_contiguous_export_time(&fx.state),
        Some(t1)
    );
    let provider =
        fieldbook::policy::WorldPolicyProvider::new(&world, &fx.state, corpus_mini(), false);
    let snapshot_after_gap = fieldbook::policy::PolicyProvider::snapshot(&provider)
        .expect("policy snapshot after gapped export");
    assert_eq!(
        snapshot_after_gap.shipped,
        fieldbook_core::egress::shipped(Some(t1), t2),
        "policy snapshot shipped age must reflect the last contiguous export (t1), not the gapped export (t2)"
    );

    // The next default export must start right after `first.last_seq`, fill the gap, and
    // advance both cursor and freshness to t3.
    world.set_now(t3);
    let filled = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("gap-filling default export");
    assert_eq!(filled.first_seq, first.last_seq + 1);
    assert!(filled.last_seq >= gapped.last_seq);
    assert_eq!(journal.last_export_to_seq(), Some(filled.last_seq));
    assert_eq!(journal.last_time_of(Kind::AuditExport), Some(t3));
    let snapshot_after_fill = fieldbook::policy::PolicyProvider::snapshot(&provider)
        .expect("policy snapshot after filling gap");
    assert_eq!(
        snapshot_after_fill.shipped,
        fieldbook_core::egress::shipped(Some(t3), t3)
    );
}

#[test]
fn initial_gapped_export_leaves_cursor_and_freshness_unset() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let t1 = Now::new(fixture_today().date, 3600).expect("t1");
    let t2 = Now::new(fixture_today().date, 7200).expect("t2");

    world.set_now(t1);
    let mut journal = open(&world, &fx);
    let gapped = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        Some(2),
    )
    .expect("initial gapped export");
    assert!(gapped.written);
    assert_eq!(gapped.first_seq, 2);
    assert_eq!(journal.last_export_to_seq(), None);
    assert_eq!(journal.last_time_of(Kind::AuditExport), None);

    world.set_now(t2);
    let full = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("default export starts at 1");
    assert_eq!(full.first_seq, 1);
    assert_eq!(journal.last_export_to_seq(), Some(full.last_seq));
    assert_eq!(journal.last_time_of(Kind::AuditExport), Some(t2));
}

#[test]
fn configured_sink_containing_data_root_is_refused_even_for_disjoint_subfolder() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    // `fx.tmp` is an ancestor of `fx.state`, while `disjoint` does not overlap `fx.state`.
    let disjoint = fx.tmp.path().join("disjoint-out");
    std::fs::create_dir_all(&disjoint).expect("create disjoint subfolder");
    let text = AUDIT_POLICY.replace("SINK", &toml_escape(fx.tmp.path()));
    let ctx = PolicyCtx::loaded(Policy::parse(&text, None).expect("parse policy"));
    let mut journal = open(&world, &fx);
    let before = refuse_events(&fx);
    let err = export(
        &world,
        &Layout::of(&world),
        &ctx,
        &mut journal,
        Some(&disjoint),
        None,
    )
    .expect_err(
        "a configured sink containing the data root must be refused even with a disjoint --to",
    );
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "store");
    assert_eq!(refuse_events(&fx), before + 1);
    assert_eq!(std::fs::read_dir(&disjoint).expect("read").count(), 0);
}

#[test]
fn unterminated_stored_journal_line_is_refused_before_export() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let journal_path = fx.state.join("audit/journal.jsonl");
    let mut raw = std::fs::read(&journal_path).expect("read journal");
    assert_eq!(raw.last(), Some(&b'\n'));
    raw.pop();
    std::fs::write(&journal_path, &raw).expect("strip trailing lf");

    let err = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect_err("unterminated stored journal segment must be refused before export");
    assert_eq!(err.code, Code::Fb0806);
    assert_eq!(err.reason, "store");
    assert_eq!(std::fs::read_dir(&fx.sink).expect("read sink").count(), 0);

    // Cross-segment boundary case: segment 1 lacks a trailing `\n` while segment 2 is valid.
    // Export must refuse rather than concatenating segment 1's last line with segment 2's first.
    let fx2 = fixture();
    let world2 = TestWorld::with_state(&corpus_mini(), &fx2.state);
    let mut journal2 = open(&world2, &fx2);
    let lines = journal2.lines().expect("lines");
    assert!(lines.len() >= 2);
    let mut seg1 = lines[0].raw.clone();
    seg1.pop(); // strip trailing `\n`
    let seg2: String = lines[1..].iter().map(|line| line.raw.as_str()).collect();
    std::fs::write(fx2.state.join("audit/journal.jsonl"), seg1).expect("write seg1");
    std::fs::write(fx2.state.join("audit/journal-0002.jsonl"), seg2).expect("write seg2");

    let err2 = export(
        &world2,
        &Layout::of(&world2),
        &fx2.policy_ctx,
        &mut journal2,
        None,
        None,
    )
    .expect_err("unterminated earlier rotated segment must be refused before export");
    assert_eq!(err2.code, Code::Fb0806);
    assert_eq!(err2.reason, "store");
    assert_eq!(std::fs::read_dir(&fx2.sink).expect("read sink").count(), 0);
}

#[test]
fn verify_export_rejects_non_utf8_manifest_and_emits_json() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = manifest_path(&fx, &report.manifest);
    let mut raw = std::fs::read(&manifest).expect("read manifest");
    let needle = b"tool_version = \"";
    let pos = raw
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("tool_version");
    raw[pos + needle.len()] = 0xff;
    std::fs::write(&manifest, &raw).expect("write malformed manifest");

    let args = vec![
        "audit".to_owned(),
        "verify".to_owned(),
        "--export".to_owned(),
        manifest.to_string_lossy().into_owned(),
        "--json".to_owned(),
    ];
    let outcome = fieldbook::run(&args, &world);
    assert_eq!(outcome.code, 1, "stderr: {}", outcome.stderr);
    let parsed: serde_json::Value =
        serde_json::from_str(&outcome.stdout).expect("valid JSON on non-UTF-8 manifest");
    assert_eq!(parsed["state"], fieldbook_core::strings::cite_statuses()[0]);
    assert_eq!(parsed["exit"], 1);
    assert_eq!(parsed["findings"][0]["code"], "FB0802");
}

#[test]
fn verify_export_emits_json_for_missing_companion_segment() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = manifest_path(&fx, &report.manifest);
    std::fs::remove_file(fx.sink.join(&report.file)).expect("remove companion segment");

    let args_json = vec![
        "audit".to_owned(),
        "verify".to_owned(),
        "--export".to_owned(),
        manifest.to_string_lossy().into_owned(),
        "--json".to_owned(),
    ];
    let outcome = fieldbook::run(&args_json, &world);
    assert_eq!(outcome.code, 1, "stderr: {}", outcome.stderr);
    let parsed: serde_json::Value =
        serde_json::from_str(&outcome.stdout).expect("valid JSON for missing segment");
    assert_eq!(parsed["state"], fieldbook_core::strings::cite_statuses()[0]);
    assert_eq!(parsed["events"], 0);
    assert_eq!(parsed["first_seq"], report.first_seq);
    assert_eq!(parsed["last_seq"], report.last_seq);
    assert_eq!(parsed["exit"], 1);
    assert_eq!(parsed["findings"][0]["code"], "FB0802");

    let args_text = vec![
        "audit".to_owned(),
        "verify".to_owned(),
        "--export".to_owned(),
        manifest.to_string_lossy().into_owned(),
    ];
    let text_outcome = fieldbook::run(&args_text, &world);
    assert_eq!(text_outcome.code, 1);
    assert!(text_outcome.stdout.contains("FB0802"));
}

#[test]
fn cli_empty_range_leaves_both_sink_and_journal_unchanged() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let journal_path = fx.state.join("audit/journal.jsonl");
    let journal_before = std::fs::read(&journal_path).expect("read journal before");
    let expected_end = fieldbook::io::journal::read_export_lines(&fx.state)
        .expect("read lines")
        .last()
        .expect("at least one line")
        .seq;

    let args = vec![
        "audit".to_owned(),
        "export".to_owned(),
        "--state".to_owned(),
        fx.state.to_string_lossy().into_owned(),
        "--policy".to_owned(),
        fx.policy_path.to_string_lossy().into_owned(),
        "--since".to_owned(),
        "1000000".to_owned(),
    ];
    let outcome = fieldbook::run(&args, &world);
    assert_eq!(outcome.code, 0, "stderr: {}", outcome.stderr);
    assert_eq!(
        outcome.stdout,
        format!("audit export: nothing new; the journal ends at {expected_end}\n")
    );
    assert_eq!(std::fs::read_dir(&fx.sink).expect("read sink").count(), 0);
    assert_eq!(
        std::fs::read(&journal_path).expect("read journal after"),
        journal_before,
        "CLI empty-range export must not append journal.open or mutate the journal"
    );

    let mut json_args = args;
    json_args.push("--json".to_owned());
    let json_outcome = fieldbook::run(&json_args, &world);
    assert_eq!(json_outcome.code, 0, "stderr: {}", json_outcome.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&json_outcome.stdout).expect("valid JSON");
    assert_eq!(parsed["written"], false);
    assert_eq!(parsed["events"], 0);
    assert_eq!(
        std::fs::read(&journal_path).expect("read journal after json"),
        journal_before
    );
}

#[test]
fn export_anchor_matches_live_prefix() {
    let fx = fixture();
    let world = TestWorld::with_state(&corpus_mini(), &fx.state);
    let mut journal = open(&world, &fx);
    let report = export(
        &world,
        &Layout::of(&world),
        &fx.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = read_manifest(&fx, &report.manifest);
    let anchor = manifest.head.as_str().to_owned();
    let anchor_seq = manifest.last_seq;
    drop(journal);

    let anchor_args = |with_seq: bool| {
        let mut args = vec![
            "audit".to_owned(),
            "verify".to_owned(),
            "--state".to_owned(),
            fx.state.to_string_lossy().into_owned(),
        ];
        if with_seq {
            args.push("--anchor-seq".to_owned());
            args.push(anchor_seq.to_string());
        }
        args.push("--anchor-head".to_owned());
        args.push(anchor.clone());
        args
    };

    let outcome = fieldbook::run(&anchor_args(true), &world);
    assert_eq!(outcome.code, 0, "after export: {}", outcome.stderr);

    let appended = open(&world, &fx);
    drop(appended);
    let outcome = fieldbook::run(&anchor_args(true), &world);
    assert_eq!(outcome.code, 0, "after append: {}", outcome.stderr);

    let outcome = fieldbook::run(&anchor_args(false), &world);
    assert_eq!(outcome.code, 2, "omitting --anchor-seq is a usage error");

    reseal_prefix(&fx.state, anchor_seq);
    let outcome = fieldbook::run(&anchor_args(true), &world);
    assert_ne!(outcome.code, 0, "a rehashed prefix must fail the anchor");

    let fx2 = fixture();
    let world2 = TestWorld::with_state(&corpus_mini(), &fx2.state);
    let mut journal = open(&world2, &fx2);
    let report = export(
        &world2,
        &Layout::of(&world2),
        &fx2.policy_ctx,
        &mut journal,
        None,
        None,
    )
    .expect("export");
    let manifest = read_manifest(&fx2, &report.manifest);
    drop(journal);
    let _appended = open(&world2, &fx2);
    corrupt_tail(&fx2.state);
    let args = vec![
        "audit".to_owned(),
        "verify".to_owned(),
        "--state".to_owned(),
        fx2.state.to_string_lossy().into_owned(),
        "--anchor-seq".to_owned(),
        manifest.last_seq.to_string(),
        "--anchor-head".to_owned(),
        manifest.head.as_str().to_owned(),
    ];
    let outcome = fieldbook::run(&args, &world2);
    assert_ne!(outcome.code, 0, "a corrupt tail must fail verification");
}

fn reseal_prefix(state: &Path, upto: u64) {
    let path = state.join("audit/journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("read journal");
    let mut out = String::new();
    let mut prev = ZERO_HASH.to_owned();
    for (index, line) in text.lines().enumerate() {
        let seq = u64::try_from(index).unwrap_or(0) + 1;
        if seq > upto {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let (body, _) = split_hash_suffix(line).expect("sealed line");
        let body = if seq == 1 {
            body.replacen("\"writer\":0", "\"writer\":1", 1)
        } else {
            body.to_owned()
        };
        let (sealed, hash) = seal_body(&prev, &body);
        out.push_str(&sealed);
        out.push('\n');
        prev = hash.as_str().to_owned();
    }
    std::fs::write(&path, out).expect("rewrite prefix");
}

fn corrupt_tail(state: &Path) {
    let path = state.join("audit/journal.jsonl");
    let text = std::fs::read_to_string(&path).expect("read journal");
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if let Some(last) = lines.last_mut()
        && let Some(body) = last.find(",\"hash\":\"")
    {
        let mut bytes = last.clone().into_bytes();
        bytes[body + 9] = if bytes[body + 9] == b'a' { b'b' } else { b'a' };
        *last = String::from_utf8(bytes).expect("utf8");
    }
    std::fs::write(&path, format!("{}\n", lines.join("\n"))).expect("rewrite tail");
}
