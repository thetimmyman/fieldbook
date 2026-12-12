//! Integration tests for `fieldbook ask` and `fieldbook ai test`
//! (`model-handoff-ask` steps 12, 13, 17, 18, 19, 20, 21).

#![allow(
    clippy::err_expect,
    clippy::manual_let_else,
    clippy::needless_borrow,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "integration tests prepare temporary copies of fixtures and assert CLI/in-process outcomes"
)]

#[path = "../../../tests/support/rng.rs"]
mod rng;
mod support;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use fieldbook::adapters::doubles::{
    MemCalls, MemJournal, ScriptedModel, ScriptedPace, test_policy,
};
use fieldbook::adapters::model::{
    Attempt, AttemptError, CallStore, Deps, Finish, KeepSettings, ModelAdapter, ModelOutcome,
    ModelPort, PolicySnapshot, RawReply, RunBudget, TicketMeta, Transient,
};
use fieldbook::adapters::registry::{ADAPTERS, Build, Needs, Port, Row, Sees, State};
use fieldbook::adapters::router::Router;
use fieldbook::adapters::{FACTORIES, Factory};
use fieldbook::ai_test::run_with_port as run_ai_test_with_port;
use fieldbook::ask::{
    build_router, run as run_ask, run_with_port as run_ask_with_port,
    run_with_port_and_preview_hook, run_with_port_options,
};
use fieldbook::cli::{AiTestArgs, AskArgs, parse_assistant, parse_ticket_id};
use fieldbook::io::Disk;
use fieldbook::io::ai_journal::AiJournalWriter;
use fieldbook::io::call_store::DiskCallStore;
use fieldbook::io::journal::{Journal, cleanup_fixture_locks, read_valid_events_prefix};
use fieldbook::io::keys::ScriptedKeys;
use fieldbook::io::net::Avail;
use fieldbook::io::reply::{
    AskSidecar, MAX_REPLY_READ_BYTES, ReplyError, read_reply, write_ask_sidecar,
};
use fieldbook::policy::PolicyCtx;
use fieldbook::settings::Settings;
use fieldbook::{Audited, StoreLease, World, WorldError};
use fieldbook_core::CivilDate;
use fieldbook_core::asked::Outcome as AskedOutcome;
use fieldbook_core::assist::{
    Budget, CiteStatus, ContextIds, Include, Scope, cite_check, context_pack_for,
};
use fieldbook_core::audit::{DestKind, EventPayload, Now, Principal, RecordRef, Sha256, Via};
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::{Code, Host, Options, Tree, load};
use fieldbook_core::egress::{self, Allowed, Decision, Dest, LabelledView, Shipped};
use fieldbook_core::labels::{
    LabelId, LabelSet, MARKED, OWNER_SUPPLIED, PlaceFacts, StoreId, UNLABELLED,
};
use fieldbook_core::pipeline::proposal::{Proposal, ProposalBody, ProposalKind, ProposalState};
use fieldbook_core::policy::{ClosedWhy, EffectivePolicy, Policy, Source};
use fieldbook_core::ports::{
    Caps, Field, HandoffId, Limits, ModelRequest, Part, PartKind, Purpose, Schema, Template,
};
use serde::Deserialize;

use support::temp_copy;
use support::world::TestWorld;

const ASK_POLICY_TOML: &str = include_str!("../../../tests/fixtures/policy/ask.toml");

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_mini() -> PathBuf {
    repo_root().join("tests/fixtures/corpus-mini")
}

fn state_ask_dir() -> PathBuf {
    repo_root().join("tests/fixtures/state-ask")
}

fn fixed_now() -> Now {
    Now::new(CivilDate::from_ymd(2026, 3, 1).expect("date"), 43_200).expect("now")
}

fn default_ask_args(question: &str) -> AskArgs {
    AskArgs {
        question: Some(question.to_owned()),
        scope: None,
        via: None,
        note: false,
        resume: None,
        from: None,
        assistant: None,
    }
}

fn resume_ask_args(ticket: &str, from: &str) -> AskArgs {
    AskArgs {
        question: None,
        scope: None,
        via: None,
        note: false,
        resume: Some(ticket.to_owned()),
        from: Some(from.to_owned()),
        assistant: None,
    }
}

fn loaded_ask_policy() -> Policy {
    Policy::parse(ASK_POLICY_TOML, None).expect("parse tests/fixtures/policy/ask.toml")
}

fn floor_ctx() -> PolicyCtx {
    let dir = tempfile::tempdir().expect("tempdir for floor ctx");
    let state = dir.path().join("state");
    let world = TestWorld::with_state(dir.path(), &state);
    fieldbook::policy::resolve_with_source(&world, &state, dir.path(), false, Source::None)
        .expect("floor policy ctx")
}

/// World wrapper supplying scripted standard input bytes and/or extra in-memory Corpus files.
struct AskTestWorld {
    inner: TestWorld,
    stdin_bytes: Option<Vec<u8>>,
    extra_files: Vec<(String, Vec<u8>)>,
    company_store: Option<bool>,
}

impl AskTestWorld {
    fn new(corpus: &Path, state: &Path) -> Self {
        Self {
            inner: TestWorld::with_state(corpus, state),
            stdin_bytes: None,
            extra_files: Vec::new(),
            company_store: None,
        }
    }

    fn with_stdin(mut self, bytes: impl Into<Vec<u8>>) -> Self {
        self.stdin_bytes = Some(bytes.into());
        self
    }

    fn with_in_memory_file(mut self, rel: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        self.extra_files.push((rel.into(), bytes.into()));
        self
    }

    fn with_company_store(mut self, has_company: bool) -> Self {
        self.company_store = Some(has_company);
        self
    }
}

impl World for AskTestWorld {
    fn read_tree(&self) -> Result<Tree, WorldError> {
        let mut tree = self.inner.read_tree()?;
        for (rel, bytes) in &self.extra_files {
            tree.insert_bytes(rel.clone(), bytes.clone());
        }
        Ok(tree)
    }

    fn write_lease(&self) -> Result<StoreLease, WorldError> {
        self.inner.write_lease()
    }

    fn read_tree_under(&self, lease: &StoreLease) -> Result<Tree, WorldError> {
        let mut tree = self.inner.read_tree_under(lease)?;
        for (rel, bytes) in &self.extra_files {
            tree.insert_bytes(rel.clone(), bytes.clone());
        }
        Ok(tree)
    }

    fn read_file(&self, path: &Path) -> Result<Option<Vec<u8>>, WorldError> {
        self.inner.read_file(path)
    }

    fn write_file(
        &self,
        audited: &Audited,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Sha256, WorldError> {
        self.inner.write_file(audited, path, bytes)
    }

    fn write_outside(
        &self,
        allowed: &Allowed,
        audited: &Audited,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Sha256, WorldError> {
        self.inner.write_outside(allowed, audited, path, bytes)
    }

    fn has_company_store(&self) -> bool {
        self.company_store
            .unwrap_or_else(|| self.inner.has_company_store())
    }

    fn today(&self) -> CivilDate {
        self.inner.today()
    }

    fn now(&self) -> Now {
        self.inner.now()
    }

    fn principal(&self) -> Principal {
        self.inner.principal()
    }

    fn cwd(&self) -> &Path {
        self.inner.cwd()
    }

    fn tree_root(&self) -> &Path {
        self.inner.tree_root()
    }

    fn state_dir(&self) -> &Path {
        self.inner.state_dir()
    }

    fn stdin_is_terminal(&self) -> bool {
        self.inner.stdin_is_terminal()
    }

    fn read_line(&self) -> String {
        self.inner.read_line()
    }

    fn read_stdin(&self, max_bytes: usize) -> Result<Vec<u8>, WorldError> {
        if let Some(ref bytes) = self.stdin_bytes {
            let take = bytes.len().min(max_bytes.saturating_add(1));
            return Ok(bytes[..take].to_vec());
        }
        self.inner.read_stdin(max_bytes)
    }

    fn prompt(&self, flag: &str) -> Result<(), WorldError> {
        self.inner.prompt(flag)
    }

    fn place(&self, path: &Path) -> PlaceFacts {
        self.inner.place(path)
    }

    fn support_facts(&self) -> fieldbook::SupportFacts {
        self.inner.support_facts()
    }

    fn reset_drill(&self, audited: &Audited) -> Result<(), WorldError> {
        self.inner.reset_drill(audited)
    }

    fn remove_drill(&self, audited: &Audited) -> Result<(), WorldError> {
        self.inner.remove_drill(audited)
    }

    fn store_id(&self) -> &'static str {
        self.inner.store_id()
    }

    fn effective_policy(&self) -> EffectivePolicy {
        self.inner.effective_policy()
    }

    fn read_maintenance(&self) -> Result<String, WorldError> {
        self.inner.read_maintenance()
    }

    fn read_state_summary(
        &self,
        today: CivilDate,
    ) -> Result<fieldbook_core::status::StateSummary, WorldError> {
        self.inner.read_state_summary(today)
    }
}

fn rows_with_scripted() -> Vec<Row> {
    let mut rows = ADAPTERS.to_vec();
    rows.push(Row {
        port: Port::Model,
        id: "scripted@1",
        default: false,
        state: State::Built,
        build: Build::Silent,
        krate: env!("CARGO_PKG_NAME"),
        needs: Needs::Net,
        sees: Sees::Labelled,
        calls_model: true,
        settings_keys: &[],
        fixtures: "tests/fixtures/ports/model/handoff@1/",
        suite: "model_contract",
        doc: "model-handoff1",
    });
    rows
}

fn router_with_scripted(
    corpus_dir: &Path,
    state_dir: &Path,
    settings: &Settings,
    policy_ctx: &PolicyCtx,
    shipped: Shipped,
    model: Arc<ScriptedModel>,
) -> Router {
    router_with_scripted_and_budget(
        corpus_dir, state_dir, settings, policy_ctx, shipped, model, None,
    )
}

fn router_with_scripted_and_budget(
    corpus_dir: &Path,
    state_dir: &Path,
    settings: &Settings,
    policy_ctx: &PolicyCtx,
    shipped: Shipped,
    model: Arc<ScriptedModel>,
    max_pack_chars: Option<usize>,
) -> Router {
    let effective = EffectivePolicy::new(&policy_ctx.state, &settings.owner());
    let snap = Arc::new(Mutex::new(PolicySnapshot {
        policy: effective.clone(),
        now: fixed_now(),
        shipped,
    }));
    let snap_ref = Arc::clone(&snap);

    let world_arc: Arc<dyn World + Send + Sync> =
        Arc::new(TestWorld::with_state(corpus_dir, state_dir));
    let journal = Arc::new(AiJournalWriter::new(Arc::clone(&world_arc), state_dir));
    let eff_for_store = effective;
    let store = Arc::new(
        DiskCallStore::with_state_rule_provider(
            Disk::with_state(corpus_dir, state_dir),
            Arc::new(move || eff_for_store.store_rule(&StoreId::State)),
        )
        .with_world(world_arc)
        .with_max_pack_chars(max_pack_chars),
    );

    thread_local! {
        static NEXT_SCRIPTED: std::cell::RefCell<Option<Arc<ScriptedModel>>> =
            const { std::cell::RefCell::new(None) };
    }
    NEXT_SCRIPTED.with(|cell| *cell.borrow_mut() = Some(model));
    fn scripted_factory(_deps: &Deps) -> Box<dyn ModelAdapter + Send + Sync> {
        NEXT_SCRIPTED.with(|cell| {
            let m = cell.borrow_mut().take().expect("scripted model registered");
            Box::new(m) as Box<dyn ModelAdapter + Send + Sync>
        })
    }

    let mut factories = FACTORIES.to_vec();
    factories.push(Factory {
        id: "scripted@1",
        build: scripted_factory,
    });

    let deps = Deps {
        journal,
        keys: Arc::new(ScriptedKeys::new()),
        pace: Arc::new(ScriptedPace::default()),
        policy_provider: Arc::new(move || snap_ref.lock().expect("snap").clone()),
        store,
        keep: KeepSettings {
            calls: settings.model.keep_calls,
            days: settings.model.keep_days,
        },
        budget: Arc::new(RunBudget::new(settings.model.max_calls_per_run)),
        avail: Avail {
            net_built: true,
            bridge_built: false,
            cpu_ok: true,
        },
        retries: 0,
        http: None,
    };

    Router::from_settings(settings, &rows_with_scripted(), &factories, deps)
        .expect("router with scripted")
}

fn np_page_markdown(slug: &str, marker: &str) -> Vec<u8> {
    format!(
        "+++\nid = \"{slug}\"\ntitle = \"Synthetic {slug}\"\narea = \"cmp\"\nsubarea = \"business-systems\"\ntype = \"concept\"\nstage = 1\nreadiness = \"SYNTHETIC-NOW\"\nstatus = \"draft\"\nas_of = 2026-03-01\nhandling = [\"np-0007\"]\nterms = []\nquestions = []\nconflicts = []\nvolatility = \"V2\"\n+++\n\n## Purpose\n\nSynthetic record carrying {marker}.\n\n## The rule\n\nSynthetic rule.\n\n## How it works\n\nSynthetic detail.\n\n## Worked example\n\nSynthetic example.\n\n## Never confuse\n\nSynthetic note.\n\n## Company calibration\n\nSynthetic note.\n\n## Sources\n\n## Change note\n\n- NEW_KNOWLEDGE, 2026-03-01: Synthetic.\n"
    )
    .into_bytes()
}

/// Builds the exact broken-hash journal used by `tests/fixtures/state-known-bad/FB0903` and
/// `FB0904` through the real [`Journal`] writer under the fixed clock, then flips the last hex
/// digit of the final line's hash.
fn generate_broken_ai_journal(corpus_root: &Path, state_dir: &Path) -> Vec<u8> {
    std::fs::create_dir_all(state_dir).expect("create state dir");
    let world = TestWorld::with_state(corpus_root, state_dir);
    {
        let journal = Journal::open(&world, state_dir, Via::Cli).expect("open real journal");
        journal
            .append_payload(EventPayload::AiPack {
                prompt_sha256: Sha256::digest(b"synthetic-known-bad-pack"),
                context_ids: vec![RecordRef::parse("corpus/S-0001-v1").expect("ref")],
                dest: DestKind::Handoff,
                labels: LabelSet::owner_supplied(),
                policy: Sha256::digest(b"synthetic-floor-policy"),
            })
            .expect("append ai.pack");
    }
    let _ = cleanup_fixture_locks(state_dir);

    let journal_path = state_dir.join("audit/journal.jsonl");
    let text = std::fs::read_to_string(&journal_path).expect("read journal.jsonl");
    // Flip the last hex digit of the `"hash":"..."` field on the last line.
    let hash_pos = text.rfind("\"hash\":\"").expect("hash key");
    let digit_idx = hash_pos + "\"hash\":\"".len() + 63;
    let mut bytes = text.into_bytes();
    bytes[digit_idx] = if bytes[digit_idx] == b'0' { b'1' } else { b'0' };
    std::fs::write(&journal_path, &bytes).expect("write corrupted journal");

    bytes
}

// -------------------------------------------------------------------------------------------------
// Step 12: known-bad journal generator match test
// -------------------------------------------------------------------------------------------------

#[test]
fn ai_known_bad_journals_match_the_writer() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("gen-state");
    let expected_jsonl = generate_broken_ai_journal(tmp.path(), &state);

    for code in ["FB0903", "FB0904"] {
        let dir = repo_root()
            .join("tests/fixtures/state-known-bad")
            .join(code);
        let actual_jsonl =
            std::fs::read(dir.join("audit/journal.jsonl")).expect("read checked-in journal.jsonl");
        assert_eq!(
            actual_jsonl, expected_jsonl,
            "{code}/audit/journal.jsonl must match the real writer output with one flipped hash digit"
        );
    }
}

// -------------------------------------------------------------------------------------------------
// Step 13: Handoff pack, events, layout, ordering
// -------------------------------------------------------------------------------------------------

#[test]
fn ask_over_handoff_writes_pack_and_events() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = PolicyCtx::loaded(loaded_ask_policy());

    let out = run_ask(&default_ask_args("synthetic"), &ctx, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("pack written:"), "{}", out.stdout);
    assert!(
        out.stdout
            .contains("fieldbook ask --resume H-0001 --from FILE"),
        "{}",
        out.stdout
    );

    let pack_path = state.join("handoff/H-0001.txt");
    let pack = std::fs::read_to_string(&pack_path).expect("read pack");
    assert_eq!(
        pack.lines().next(),
        Some("Labels: owner-supplied"),
        "public drops beside owner-supplied"
    );

    let events = read_valid_events_prefix(&state);
    let ai_packs: Vec<_> = events
        .iter()
        .filter_map(|e| match &e.payload {
            EventPayload::AiPack {
                prompt_sha256,
                context_ids,
                dest,
                labels,
                policy,
            } => Some((prompt_sha256, context_ids, dest, labels, policy)),
            _ => None,
        })
        .collect();
    assert_eq!(ai_packs.len(), 1, "exactly one ai.pack event");
    assert!(
        !events
            .iter()
            .any(|e| matches!(e.payload, EventPayload::AiBegin { .. })),
        "handoff must append no ai.begin event"
    );
    let (sha, context_ids, dest, labels, policy) = ai_packs[0];
    assert_eq!(*sha, Sha256::digest(pack.as_bytes()));
    assert!(!context_ids.is_empty());
    assert_eq!(*dest, DestKind::Handoff);
    assert_eq!(*labels, LabelSet::owner_supplied());
    assert!(!policy.as_str().is_empty());
}

#[test]
fn pack_ends_with_the_question() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let q = "What is the synthetic review cadence?";
    let out = run_ask(&default_ask_args(q), &ctx, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let pack = std::fs::read_to_string(state.join("handoff/H-0001.txt")).expect("pack");
    let begin_q = pack
        .rfind("-----BEGIN QUESTION-----")
        .expect("begin question");
    let end_q = pack.rfind("-----END QUESTION-----").expect("end question");
    assert!(pack[begin_q..end_q].contains(q));
    assert_eq!(pack[end_q..].trim(), "-----END QUESTION-----");
}

#[test]
fn stderr_line_comes_before_the_pack() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();
    let settings = Settings::default();
    let router = build_router(&settings, &ctx, &world, ADAPTERS, FACTORIES).expect("router");

    let pack_path = state.join("handoff/H-0001.txt");
    let mut saw_preview_before_pack = false;
    let mut captured_line = String::new();
    let mut hook = |line: &str| {
        assert!(
            !pack_path.exists(),
            "stderr preview line must be emitted BEFORE the pack file is written"
        );
        saw_preview_before_pack = true;
        captured_line = line.to_owned();
    };

    let out = run_with_port_and_preview_hook(
        &default_ask_args("synthetic"),
        &ctx,
        &settings,
        &world,
        &router,
        Some(&mut hook),
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(saw_preview_before_pack, "preview hook must fire");
    assert!(pack_path.is_file(), "pack exists after run completes");
    assert!(
        captured_line.starts_with("ask: route handoff, labels owner-supplied, "),
        "{captured_line}"
    );
    assert!(out.stderr.contains(&captured_line), "{}", out.stderr);
}

// -------------------------------------------------------------------------------------------------
// Lead's 10 fixtures + named replies + HG-11
// -------------------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct ReplyExpectToml {
    seed: String,
    exit: u8,
    total: usize,
    unresolved: usize,
    statuses: Vec<String>,
    ai_paste: bool,
}

#[test]
fn resume_runs_the_ten_fixtures() {
    let replies_dir = state_ask_dir().join("replies");
    let mut pairs: Vec<(String, PathBuf, PathBuf)> = Vec::new();
    for entry in std::fs::read_dir(&replies_dir).expect("read replies dir") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
            let slug = path
                .file_stem()
                .and_then(|s| s.to_str())
                .expect("stem")
                .to_owned();
            let txt = path.with_extension("txt");
            assert!(txt.is_file(), "missing txt pair for {slug}");
            pairs.push((slug, txt, path));
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    assert_eq!(pairs.len(), 10, "expected exactly 10 lead ask fixtures");

    for (slug, txt_path, toml_path) in pairs {
        let expect: ReplyExpectToml =
            toml::from_str(&std::fs::read_to_string(&toml_path).expect("read fixture toml"))
                .expect("parse fixture toml");
        assert!(!expect.seed.is_empty(), "{slug}: seed must be non-empty");
        let reply_text = std::fs::read_to_string(&txt_path).expect("read fixture txt");

        let tmp = temp_copy(&corpus_mini());
        let state = tmp.path().join("state");
        let world = AskTestWorld::new(tmp.path(), &state);
        let ctx = floor_ctx();

        let pack_out = run_ask(&default_ask_args("synthetic"), &ctx, &world);
        assert_eq!(pack_out.code, 0, "{slug} pack stderr: {}", pack_out.stderr);

        let pastes_before = read_valid_events_prefix(&state)
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::AiPaste { .. }))
            .count();

        let res = run_ask(
            &resume_ask_args("H-0001", &txt_path.to_string_lossy()),
            &ctx,
            &world,
        );
        assert_eq!(
            res.code, expect.exit,
            "{slug}: expected exit {}, got {}\nstdout:\n{}\nstderr:\n{}",
            expect.exit, res.code, res.stdout, res.stderr
        );

        let pastes_after = read_valid_events_prefix(&state)
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::AiPaste { .. }))
            .count();
        assert_eq!(
            pastes_after - pastes_before,
            usize::from(expect.ai_paste),
            "{slug}: expected ai.paste count"
        );

        // Compare cite_check breakdown against the fixture's exact total, unresolved, and statuses.
        let disk_store = DiskCallStore::new(Disk::with_state(tmp.path(), &state));
        let stored = fieldbook::adapters::model::CallStore::get_ticket(
            &disk_store,
            HandoffId::parse("H-0001").expect("H-0001"),
        )
        .expect("get_ticket")
        .expect("H-0001 exists");
        let tree = world.read_tree().expect("tree");
        let (model, _) = load(&Host::new(tree, world.today()), &Options::new(false));
        let eff = EffectivePolicy::floor(false);
        let Decision::Allowed(tok) = egress::check(
            &eff,
            &Dest::Handoff,
            None,
            None,
            fixed_now(),
            Shipped::Never,
        ) else {
            panic!("floor allows handoff");
        };
        let view = LabelledView::new(&model, &tok, &ReadableStores::corpus());
        let ctx_ids = ContextIds::from_ids(stored.meta.context_ids);
        assert!(
            ctx_ids.contains("S-0001-v1") && !ctx_ids.contains("S-0002-v1"),
            "{slug}: pack must hold S-0001-v1 and exclude superseded S-0002-v1"
        );
        let report = cite_check(&view, &reply_text, Some(&ctx_ids));
        assert_eq!(report.total, expect.total, "{slug} total");
        assert_eq!(report.unresolved, expect.unresolved, "{slug} unresolved");
        let actual_statuses: Vec<String> = report
            .lines
            .iter()
            .map(|c| {
                serde_json::to_value(c.verdict.status)
                    .expect("serialize CiteStatus")
                    .as_str()
                    .expect("snake_case string")
                    .to_owned()
            })
            .collect();
        assert_eq!(actual_statuses, expect.statuses, "{slug} statuses");

        if expect.unresolved > 0 {
            let summary = format!(
                "{} of {} citations do not resolve",
                expect.unresolved, expect.total
            );
            assert!(
                res.stdout.contains(&summary),
                "{slug}: stdout missing `{summary}`:\n{}",
                res.stdout
            );
        }
        if report.nothing_verifies() {
            assert!(
                res.stdout.contains(fieldbook_core::strings::refusal()),
                "{slug}: stdout missing refusal line:\n{}",
                res.stdout
            );
        }
    }
}

#[test]
fn named_replies_give_the_acceptance_counts() {
    let good = state_ask_dir().join("reply-good.txt");
    let broken = state_ask_dir().join("reply-broken.txt");

    for scope in [None, Some("area:cmp".to_owned())] {
        let tmp = temp_copy(&corpus_mini());
        let state = tmp.path().join("state");
        let world = AskTestWorld::new(tmp.path(), &state);
        let ctx = floor_ctx();

        let mut args1 = default_ask_args("synthetic");
        args1.scope = scope.clone();
        assert_eq!(run_ask(&args1, &ctx, &world).code, 0);
        let res_good = run_ask(
            &resume_ask_args("H-0001", &good.to_string_lossy()),
            &ctx,
            &world,
        );
        assert_eq!(
            res_good.code, 0,
            "scope {scope:?} good:\n{}",
            res_good.stdout
        );
        assert!(
            res_good.stdout.contains("verified: [@S-0001-v1, sec. 1]")
                && res_good.stdout.contains("verified: [@S-0001-v1, sec. 2]")
                && !res_good.stdout.contains("do not resolve"),
            "{}",
            res_good.stdout
        );

        let mut args2 = default_ask_args("synthetic");
        args2.scope = scope.clone();
        assert_eq!(run_ask(&args2, &ctx, &world).code, 0);
        let res_broken = run_ask(
            &resume_ask_args("H-0002", &broken.to_string_lossy()),
            &ctx,
            &world,
        );
        assert_eq!(
            res_broken.code, 1,
            "scope {scope:?} broken:\n{}",
            res_broken.stdout
        );
        assert!(
            res_broken
                .stdout
                .contains("1 of 2 citations do not resolve"),
            "{}",
            res_broken.stdout
        );
    }
}

// control: HG-11
#[test]
fn resume_with_a_broken_citation_exits_1() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let broken = state_ask_dir().join("reply-broken.txt");
    let res = run_ask(
        &resume_ask_args("H-0001", &broken.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(
        res.code, 1,
        "stdout: {}\nstderr: {}",
        res.stdout, res.stderr
    );
    assert!(
        res.stdout.contains("1 of 2 citations do not resolve"),
        "{}",
        res.stdout
    );
}

#[test]
fn resume_with_a_broken_citation_marks_the_row_cite_failed() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let broken = state_ask_dir().join("reply-broken.txt");
    let res = run_ask(
        &resume_ask_args("H-0001", &broken.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res.code, 1);

    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read asked.csv")
        .expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, AskedOutcome::CiteFailed);
}

#[test]
fn resume_with_good_citations_leaves_the_row_answered() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let good = state_ask_dir().join("reply-good.txt");
    let res = run_ask(
        &resume_ask_args("H-0001", &good.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res.code, 0, "stderr: {}", res.stderr);

    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read asked.csv")
        .expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].outcome, AskedOutcome::Answered);
}

#[test]
fn resume_marks_a_cite_outside_the_pack() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let f6 = state_ask_dir().join("replies/06-superseded-target.txt");
    let res = run_ask(
        &resume_ask_args("H-0001", &f6.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res.code, 0, "stdout: {}", res.stdout);
    assert!(
        res.stdout.contains(CiteStatus::OutsideContext.label()),
        "expected OutsideContext status in report:\n{}",
        res.stdout
    );
}

#[test]
fn resume_twice_is_fb0916() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let good = state_ask_dir().join("reply-good.txt");
    assert_eq!(
        run_ask(
            &resume_ask_args("H-0001", &good.to_string_lossy()),
            &ctx,
            &world
        )
        .code,
        0
    );
    let second = run_ask(
        &resume_ask_args("H-0001", &good.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(second.code, 2);
    assert!(second.stderr.contains("FB0916"), "{}", second.stderr);
}

#[test]
fn resume_with_an_empty_file_is_fb0916() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let empty = tmp.path().join("empty.txt");
    std::fs::write(&empty, "   \n").expect("write empty");
    let res = run_ask(
        &resume_ask_args("H-0001", &empty.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res.code, 2);
    assert!(res.stderr.contains("FB0916"), "{}", res.stderr);
}

#[test]
fn resume_from_standard_input() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let good_bytes = std::fs::read(state_ask_dir().join("reply-good.txt")).expect("read good");
    let world = AskTestWorld::new(tmp.path(), &state).with_stdin(good_bytes);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let res = run_ask(&resume_ask_args("H-0001", "-"), &ctx, &world);
    assert_eq!(res.code, 0, "stderr: {}", res.stderr);
    assert!(
        res.stdout
            .contains("Synthetic compliance reviews occur every 30 days"),
        "{}",
        res.stdout
    );
}

#[test]
fn resume_with_non_utf8_file_is_usage_exit_2_and_folder_is_refused() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let bad_utf8 = tmp.path().join("bad.bin");
    std::fs::write(&bad_utf8, [0xff, 0xfe, 0x00, 0x80]).expect("write bad utf8");
    let res = run_ask(
        &resume_ask_args("H-0001", &bad_utf8.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res.code, 2);
    assert!(
        !res.stderr.contains("FB0916"),
        "non-UTF-8 must NOT be FB0916: {}",
        res.stderr
    );

    let folder = tmp.path().join("reply-dir");
    std::fs::create_dir_all(&folder).expect("mkdir");
    let res_dir = run_ask(
        &resume_ask_args("H-0001", &folder.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res_dir.code, 2);
    assert!(res_dir.stderr.contains("folder"), "{}", res_dir.stderr);
}

#[test]
fn assistant_label_is_recorded() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    // 1. CLI --assistant flag overrides default.
    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let good = state_ask_dir().join("reply-good.txt");
    let mut args = resume_ask_args("H-0001", &good.to_string_lossy());
    args.assistant = Some("corp-chat-2".to_owned());
    let res = run_ask(&args, &ctx, &world);
    assert_eq!(res.code, 0, "stderr: {}", res.stderr);
    assert!(
        res.stdout.contains("via handoff, assistant corp-chat-2"),
        "{}",
        res.stdout
    );

    // 2. settings.toml `[model.handoff] assistant_label` is used when --assistant is omitted.
    std::fs::write(
        state.join("settings.toml"),
        "[model.handoff]\nassistant_label = \"approved-desk\"\n",
    )
    .expect("write settings");
    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let res2 = run_ask(
        &resume_ask_args("H-0002", &good.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res2.code, 0, "stderr: {}", res2.stderr);
    assert!(
        res2.stdout.contains("via handoff, assistant approved-desk"),
        "{}",
        res2.stdout
    );
}

#[test]
fn provenance_defaults_to_unrecorded() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let good = state_ask_dir().join("reply-good.txt");
    let res = run_ask(
        &resume_ask_args("H-0001", &good.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(res.code, 0);
    assert!(
        res.stdout.contains("via handoff, assistant unrecorded"),
        "{}",
        res.stdout
    );
}

// -------------------------------------------------------------------------------------------------
// Policy, refusals, route selection, view cutting, and Step 17 eligible-work canary test
// -------------------------------------------------------------------------------------------------

#[test]
fn a_label_outside_the_row_sends_nothing() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state dir");
    std::fs::write(state.join("settings.toml"), "[model.handoff]\nallow = []\n").expect("settings");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = PolicyCtx::loaded(loaded_ask_policy());

    let out = run_ask(&default_ask_args("synthetic"), &ctx, &world);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0901"), "{}", out.stderr);
    assert!(!state.join("handoff").exists());
}

#[test]
fn a_model_route_with_no_recent_export_is_fb0925() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state dir");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let model = Arc::new(ScriptedModel::new("should never run"));
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Never,
        Arc::clone(&model),
    );
    let world = AskTestWorld::new(tmp.path(), &state);

    let mut args = default_ask_args("synthetic");
    args.via = Some("work".to_owned());
    let out = run_ask_with_port(&args, &ctx, &settings, &world, &router);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0925"), "{}", out.stderr);
    assert_eq!(model.count(), 0, "model must never be called on FB0925");
    assert!(
        !read_valid_events_prefix(&state)
            .iter()
            .any(|e| matches!(e.payload, EventPayload::AiBegin { .. })),
        "no ai.begin may be appended on FB0925"
    );
}

#[test]
fn marking_in_the_question_is_refused() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let out = run_ask(
        &default_ask_args("CUI// CONTROLLED UNCLASSIFIED INFORMATION"),
        &ctx,
        &world,
    );
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0902"), "{}", out.stderr);
    assert!(
        !out.stderr.contains("question not recorded"),
        "marked question must be skipped before logging, not fail inside log_question: {}",
        out.stderr
    );
    assert!(!state.join("handoff").exists());
}

#[test]
fn a_closed_policy_is_fb0413_and_sends_nothing() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::closed(ClosedWhy::Invalid);
    let model = Arc::new(ScriptedModel::new("should never run"));
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        Arc::clone(&model),
    );
    let world = AskTestWorld::new(tmp.path(), &state);

    let out = run_ask_with_port(
        &default_ask_args("synthetic"),
        &ctx,
        &settings,
        &world,
        &router,
    );
    assert_eq!(out.code, 2);
    assert!(
        out.stderr.contains("FB0413"),
        "expected FB0413, got: {}",
        out.stderr
    );
    assert!(
        !out.stderr.contains("FB0901"),
        "must not fall through to FB0901"
    );
    assert_eq!(model.count(), 0, "scripted model must never be called");
    assert!(!state.join("handoff").exists(), "no file in handoff/");
    assert!(
        !read_valid_events_prefix(&state)
            .iter()
            .any(|e| matches!(e.payload, EventPayload::AiPack { .. })),
        "no ai.pack event when policy is closed"
    );
}

#[test]
fn the_pack_leaves_out_a_record_the_row_does_not_allow() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let marker = "SYNTHETIC_NP_OMITTED_MARKER_8831";
    let world = AskTestWorld::new(tmp.path(), &state).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-secret.md",
        np_page_markdown("cmp-np-secret", marker),
    );
    // Loaded policy whose handoff row does NOT list np-0007.
    let policy = Policy::parse(
        r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic controlled"
banner = "SYNTHETIC BANNER NP-0007"

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied"]
"#,
        None,
    )
    .expect("policy");
    let ctx = PolicyCtx::loaded(policy);

    let out = run_ask(&default_ask_args(marker), &ctx, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let pack = std::fs::read_to_string(state.join("handoff/H-0001.txt")).expect("pack");
    // The question repeats the query token, so verify the CONTEXT block itself excludes the marker
    // and ends with `Left out (policy): 1 records`.
    let ctx_start = pack.find("-----BEGIN CONTEXT").expect("begin context");
    let ctx_end = pack.find("-----END CONTEXT-----").expect("end context");
    let context_slice = &pack[ctx_start..ctx_end];
    assert!(
        !context_slice.contains(marker),
        "omitted record leaked into context: {context_slice}"
    );
    assert!(
        context_slice
            .trim_end()
            .ends_with("Left out (policy): 1 records"),
        "expected policy omission count at end of context:\n{context_slice}"
    );
}

#[test]
fn a_model_request_ends_with_the_fixed_omitted_line_and_no_number() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let marker = "SYNTHETIC_MODEL_OMIT_MARKER_5520";
    let world = AskTestWorld::new(tmp.path(), &state).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-model.md",
        np_page_markdown("cmp-np-model", marker),
    );
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let model = Arc::new(ScriptedModel::new(fieldbook_core::strings::abstention()));
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        Arc::clone(&model),
    );

    let mut args = default_ask_args("synthetic");
    args.via = Some("work".to_owned());
    let out = run_ask_with_port(&args, &ctx, &settings, &world, &router);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let attempts = model.attempts();
    assert_eq!(attempts.len(), 1);
    let sent = String::from_utf8_lossy(&attempts[0].bytes);
    let pos = sent
        .find("Some records were omitted.")
        .expect("model request must contain fixed omitted line");
    let after = &sent[pos + "Some records were omitted.".len()..];
    let first_line_after = after.lines().next().unwrap_or("");
    assert!(
        !first_line_after.chars().any(|c| c.is_ascii_digit()),
        "no digit may follow `Some records were omitted.`: {first_line_after:?}"
    );
    assert!(!sent.contains("Left out (policy):"));
    assert!(!sent.contains(marker));
}

#[test]
fn the_pack_holds_a_record_the_row_allows() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let marker = "SYNTHETIC_NP_ALLOWED_MARKER_7741";
    let world = AskTestWorld::new(tmp.path(), &state).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-allowed.md",
        np_page_markdown("cmp-np-allowed", marker),
    );
    // State store holds np-0007 and handoff row allows np-0007.
    let policy_text = ASK_POLICY_TOML.replace(
        "holds = [\"public\", \"unlabelled\", \"owner-supplied\"]",
        "holds = [\"public\", \"unlabelled\", \"owner-supplied\", \"np-0007\"]",
    );
    let policy = Policy::parse(&policy_text, None).expect("policy");
    let ctx = PolicyCtx::loaded(policy);

    let out = run_ask(&default_ask_args(marker), &ctx, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let pack = std::fs::read_to_string(state.join("handoff/H-0001.txt")).expect("pack");
    let mut lines = pack.lines();
    assert_eq!(lines.next(), Some("Labels: np-0007, owner-supplied"));
    assert_eq!(lines.next(), Some("SYNTHETIC BANNER NP-0007"));
    let ctx_start = pack.find("-----BEGIN CONTEXT").expect("begin context");
    let ctx_end = pack.find("-----END CONTEXT-----").expect("end context");
    assert!(pack[ctx_start..ctx_end].contains(marker));
}

#[test]
fn the_view_is_cut_for_the_planned_route() {
    // 1. Ineligible work route (`work` allows `public` only): owner's question is `owner-supplied`,
    //    so `plan` skips `work` and cuts the view for `handoff`.
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let canary = "SYNTHETIC_HANDOFF_ONLY_CANARY_4190";
    let world = AskTestWorld::new(tmp.path(), &state).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-handoff.md",
        np_page_markdown("cmp-np-handoff", canary),
    );
    let policy = Policy::parse(
        r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic controlled"
banner = "SYNTHETIC BANNER NP-0007"

[[store]]
id = "state"
holds = ["public", "unlabelled", "owner-supplied", "np-0007"]

[[destination]]
kind = "model"
name = "work"
url = "https://work.example/v1"
allow = ["public"]
keep_calls_days_max = 0

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied", "np-0007"]

[audit]
require_fresh_export = false
"#,
        None,
    )
    .expect("policy");
    let ctx = PolicyCtx::loaded(policy);
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let model = Arc::new(ScriptedModel::new("should not run"));
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        Arc::clone(&model),
    );

    let out = run_ask_with_port(&default_ask_args(canary), &ctx, &settings, &world, &router);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(model.count(), 0, "ineligible work must be skipped");
    let pack = std::fs::read_to_string(state.join("handoff/H-0001.txt")).expect("pack");
    let ctx_slice = &pack
        [pack.find("-----BEGIN CONTEXT").unwrap()..pack.find("-----END CONTEXT-----").unwrap()];
    assert!(
        ctx_slice.contains(canary),
        "handoff pack must include np-0007 canary"
    );

    // 2. Step 17: Eligible work route (`work` allows `public` + `owner-supplied` with fresh export;
    //    `handoff` additionally permits `np-0007` canary guaranteed to enter its context).
    //    Planning and running through `work` MUST exclude that canary; running through `handoff`
    //    MUST include it! Forcing every context view to Handoff fails this case.
    let tmp2 = temp_copy(&corpus_mini());
    let state2 = tmp2.path().join("state");
    std::fs::create_dir_all(&state2).expect("state2");
    let eligible_canary = "SYNTHETIC_ELIGIBLE_WORK_CANARY_9021";
    let world2 = AskTestWorld::new(tmp2.path(), &state2).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-eligible.md",
        np_page_markdown("cmp-np-eligible", eligible_canary),
    );
    let eligible_policy_text = ASK_POLICY_TOML.replace(
        "holds = [\"public\", \"unlabelled\", \"owner-supplied\"]",
        "holds = [\"public\", \"unlabelled\", \"owner-supplied\", \"np-0007\"]",
    );
    let ctx2 = PolicyCtx::loaded(Policy::parse(&eligible_policy_text, None).expect("policy2"));
    let settings2 = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings2");
    let work_model = Arc::new(ScriptedModel::new(
        "Synthetic compliance reviews occur every 30 days [@S-0001-v1, sec. 1].",
    ));
    let router2 = router_with_scripted(
        tmp2.path(),
        &state2,
        &settings2,
        &ctx2,
        Shipped::Hours(1),
        Arc::clone(&work_model),
    );

    // Run without --via: eligible `work` is selected; `np-0007` canary MUST be absent from context!
    let out_work = run_ask_with_port(
        &default_ask_args(eligible_canary),
        &ctx2,
        &settings2,
        &world2,
        &router2,
    );
    assert_eq!(out_work.code, 0, "stderr: {}", out_work.stderr);
    assert_eq!(work_model.count(), 1, "eligible work route must be called");
    let attempts = work_model.attempts();
    let sent = String::from_utf8_lossy(&attempts[0].bytes);
    let sent_ctx = &sent
        [sent.find("-----BEGIN CONTEXT").unwrap()..sent.find("-----END CONTEXT-----").unwrap()];
    assert!(
        !sent_ctx.contains(eligible_canary),
        "eligible work context must EXCLUDE handoff-only np-0007 canary: {sent_ctx}"
    );
    assert!(sent_ctx.contains("Some records were omitted."));

    // Now run via `handoff`: the exact same canary MUST enter Handoff's context!
    let mut handoff_args = default_ask_args(eligible_canary);
    handoff_args.via = Some("handoff".to_owned());
    let out_handoff = run_ask_with_port(&handoff_args, &ctx2, &settings2, &world2, &router2);
    assert_eq!(out_handoff.code, 0, "stderr: {}", out_handoff.stderr);
    let pack2 = std::fs::read_to_string(state2.join("handoff/H-0001.txt")).expect("pack2");
    let pack2_ctx = &pack2
        [pack2.find("-----BEGIN CONTEXT").unwrap()..pack2.find("-----END CONTEXT-----").unwrap()];
    assert!(
        pack2_ctx.contains(eligible_canary),
        "handoff context must INCLUDE permitted np-0007 canary: {pack2_ctx}"
    );
}

// -------------------------------------------------------------------------------------------------
// Scripted endpoint, fallback, and Step 18 boundary + fallback-resume tests
// -------------------------------------------------------------------------------------------------

#[test]
fn scripted_endpoint_answer_is_checked() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let model = Arc::new(ScriptedModel::new(
        "Synthetic compliance reviews occur every 30 days [@S-0001-v1, sec. 1].",
    ));
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        model,
    );
    let world = AskTestWorld::new(tmp.path(), &state);

    let out = run_ask_with_port(
        &default_ask_args("synthetic"),
        &ctx,
        &settings,
        &world,
        &router,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("verified: [@S-0001-v1, sec. 1]")
            && !out.stdout.contains("do not resolve"),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains("via work, model synthetic-model"),
        "{}",
        out.stdout
    );

    let events = read_valid_events_prefix(&state);
    let begin_pos = events
        .iter()
        .position(|e| matches!(e.payload, EventPayload::AiBegin { .. }))
        .expect("ai.begin event");
    let call_pos = events
        .iter()
        .position(|e| matches!(e.payload, EventPayload::AiCall { .. }))
        .expect("ai.call event");
    assert!(begin_pos < call_pos, "ai.begin must precede ai.call");
}

#[test]
fn fallback_prints_the_pack_and_the_resume_command() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let model = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Connect))),
    );
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        model,
    );
    let world = AskTestWorld::new(tmp.path(), &state);

    let out = run_ask_with_port(
        &default_ask_args("synthetic"),
        &ctx,
        &settings,
        &world,
        &router,
    );
    assert_eq!(out.code, 3, "fallback must preserve endpoint error exit 3");
    assert!(out.stderr.contains("FB0908"), "{}", out.stderr);
    assert!(out.stdout.contains("H-0001.txt"), "{}", out.stdout);
    assert!(
        out.stdout
            .contains("fieldbook ask --resume H-0001 --from FILE"),
        "{}",
        out.stdout
    );
    assert!(state.join("handoff/H-0001.txt").is_file());
    assert!(state.join("handoff/H-0001.ask.toml").is_file());
}

#[test]
fn availability_fallback_resumes_with_ask_metadata() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());

    // Part A: availability fallback writes H-0001.ask.toml, then resume with broken reply updates
    // the original asked row to `cite_failed`.
    let fail_model_1 = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Connect))),
    );
    let router1 = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        fail_model_1,
    );
    let world = AskTestWorld::new(tmp.path(), &state);

    let mut q1 = default_ask_args("synthetic fallback question one");
    q1.scope = Some("area:cmp".to_owned());
    let fb1 = run_ask_with_port(&q1, &ctx, &settings, &world, &router1);
    assert_eq!(fb1.code, 3);
    let sidecar1_bytes =
        std::fs::read(state.join("handoff/H-0001.ask.toml")).expect("H-0001.ask.toml");
    let sidecar1 = AskSidecar::parse(&sidecar1_bytes).expect("parse H-0001.ask.toml");
    assert_eq!(sidecar1.question, "synthetic fallback question one");
    assert_eq!(sidecar1.scope, Scope::Area("cmp".to_owned()));
    assert_eq!(sidecar1.area.as_deref(), Some("cmp"));
    assert!(sidecar1.asked.is_some());
    assert_eq!(sidecar1.request_labels, LabelSet::owner_supplied());
    assert!(!sidecar1.provenance.is_empty());

    let broken = state_ask_dir().join("reply-broken.txt");
    let res1 = run_ask_with_port(
        &resume_ask_args("H-0001", &broken.to_string_lossy()),
        &ctx,
        &settings,
        &world,
        &router1,
    );
    assert_eq!(res1.code, 1);
    let asked_rows = fieldbook::io::asked::read_rows(&state)
        .expect("read asked")
        .expect("rows");
    assert_eq!(asked_rows[0].outcome, AskedOutcome::CiteFailed);

    // Part B: second fallback ticket resumed with good reply + `--note` files a complete note
    // proposal preserving labels, provenance, question, scope, area, and optional asked id.
    let fail_model_2 = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Timeout))),
    );
    let router2 = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        fail_model_2,
    );
    let mut q2 = default_ask_args("synthetic fallback question two");
    q2.scope = Some("area:cmp".to_owned());
    let fb2 = run_ask_with_port(&q2, &ctx, &settings, &world, &router2);
    assert_eq!(fb2.code, 3);
    assert!(fb2.stdout.contains("H-0002"), "{}", fb2.stdout);

    let good = state_ask_dir().join("reply-good.txt");
    let mut resume_note = resume_ask_args("H-0002", &good.to_string_lossy());
    resume_note.note = true;
    let res2 = run_ask_with_port(&resume_note, &ctx, &settings, &world, &router2);
    assert_eq!(res2.code, 0, "stderr: {}", res2.stderr);

    let prop_text =
        std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001.toml");
    let proposal = Proposal::parse("P-0001", &prop_text).expect("parse P-0001");
    assert_eq!(proposal.kind, ProposalKind::Note);
    assert_eq!(proposal.labels, LabelSet::owner_supplied());
    let ProposalBody::Opaque(note_tbl) = &proposal.body else {
        panic!("expected opaque note table");
    };
    assert_eq!(
        note_tbl.get("area").and_then(toml::Value::as_str),
        Some("cmp")
    );
    assert_eq!(
        note_tbl.get("question").and_then(toml::Value::as_str),
        Some("synthetic fallback question two")
    );
    assert!(
        note_tbl
            .get("provenance")
            .and_then(toml::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    );
    assert!(
        note_tbl
            .get("request_labels")
            .and_then(toml::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    );
}

fn exact_zero_context_total(corpus_dir: &Path, question: &str) -> usize {
    let tree = fieldbook::io::read_tree(corpus_dir).expect("read tree");
    let (model, _) = load(
        &Host::new(tree, CivilDate::from_ymd(2026, 3, 1).expect("date")),
        &Options::new(false),
    );
    let eff = EffectivePolicy::floor(false);
    let Decision::Allowed(tok) = egress::check(
        &eff,
        &Dest::Handoff,
        None,
        None,
        fixed_now(),
        Shipped::Never,
    ) else {
        panic!("floor allows handoff");
    };
    let view = LabelledView::new(&model, &tok, &ReadableStores::corpus());
    let rules = view
        .tree()
        .get_bytes("corpus/ASSISTANT.md")
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");
    // Use limit = 1 to force zero optional blocks while measuring exact serialized Handoff pack
    // (Labels header + ask@1 system instructions + ASSISTANT.md + delimited prompt + question).
    let probe = context_pack_for(
        &view,
        &Dest::Handoff,
        Some(&eff),
        question,
        &LabelSet::owner_supplied(),
        &Scope::All,
        Budget::for_question(1, rules, question),
        &Include::default(),
    );
    let mut parts = Vec::with_capacity(4);
    if !rules.is_empty() {
        parts.push(Part::rules(rules));
    }
    parts.push(Part::new(
        PartKind::History,
        LabelSet::public(),
        "",
        Vec::new(),
    ));
    parts.push(Part::new(
        PartKind::Context,
        probe.labels().clone(),
        probe.left_out_line().to_owned(),
        Vec::new(),
    ));
    parts.push(Part::owner_typed(PartKind::Question, question));
    let req = ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("ask@1 template"),
        parts,
        None,
        Limits::new(2048, 120),
    )
    .expect("build ask@1 probe request");
    let mut banners = std::collections::BTreeMap::new();
    for label in eff.label_table().known_ids() {
        if let Some(banner) = eff.banner(label) {
            banners.insert(label.clone(), banner.to_owned());
        }
    }
    fieldbook::io::versions::handoff_v1::render_pack(&req, &banners)
        .chars()
        .count()
}

fn set_pack_budget_chars(corpus_dir: &Path, limit: usize) {
    let path = corpus_dir.join("corpus/corpus.toml");
    let text = std::fs::read_to_string(&path).expect("read corpus.toml");
    let updated = if text.contains("pack_budget_chars") {
        text.lines()
            .map(|l| {
                if l.trim_start().starts_with("pack_budget_chars") {
                    format!("pack_budget_chars = {limit}")
                } else {
                    l.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join("\n")
            + "\n"
    } else {
        format!("{text}\n[assistant]\npack_budget_chars = {limit}\n")
    };
    std::fs::write(&path, updated).expect("write corpus.toml");
}

#[test]
fn complete_request_at_limit_is_sent() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let q = "zzzzunmatchedboundarytoken";
    let exact_limit = exact_zero_context_total(tmp.path(), q);
    assert!(exact_limit < 120_000, "well below adapter cap");
    set_pack_budget_chars(tmp.path(), exact_limit);

    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();
    let out = run_ask(&default_ask_args(q), &ctx, &world);
    assert_eq!(
        out.code, 0,
        "exact limit ({exact_limit}) must be sendable: stderr={}",
        out.stderr
    );
    let pack_path = state.join("handoff/H-0001.txt");
    assert!(pack_path.is_file());
    let written_scalars = std::fs::read_to_string(&pack_path)
        .expect("read H-0001.txt")
        .chars()
        .count();
    assert_eq!(
        written_scalars, exact_limit,
        "delivered pack at exact limit must match exact_limit Unicode scalars"
    );
}

#[test]
fn one_scalar_over_pack_budget_is_not_sent() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let q_base = "zzzzunmatchedboundarytoken";
    let exact_limit = exact_zero_context_total(tmp.path(), q_base);
    assert!(exact_limit + 1 < 120_000, "well below adapter cap");
    set_pack_budget_chars(tmp.path(), exact_limit);

    let q_over = format!("{q_base}é"); // +1 Unicode scalar (2 UTF-8 bytes)
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    // Use a PanicPort-like check: default router writes to handoff/ only if run is called.
    let out = run_ask(&default_ask_args(&q_over), &ctx, &world);
    assert_eq!(out.code, 2, "1 scalar over pack budget must exit 2");
    assert!(out.stdout.is_empty(), "{}", out.stdout);
    assert!(
        !out.stderr.contains("ask: route "),
        "must fail BEFORE preview"
    );
    assert!(!state.join("handoff").exists(), "no pack or adapter call");
    // Question logging still occurred!
    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read asked.csv")
        .expect("question logged even when over budget");
    assert_eq!(rows.len(), 1);
}

// -------------------------------------------------------------------------------------------------
// --note proposal tests (Step 10 & Step 13)
// -------------------------------------------------------------------------------------------------

#[test]
fn note_writes_a_queue_file_and_an_event() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let mut q = default_ask_args("synthetic");
    q.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q, &ctx, &world).code, 0);

    let good = state_ask_dir().join("reply-good.txt");
    let mut r = resume_ask_args("H-0001", &good.to_string_lossy());
    r.note = true;
    let out = run_ask(&r, &ctx, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(out.stdout.contains("P-0001.toml"), "{}", out.stdout);

    let path = state.join("queue/P-0001.toml");
    assert!(path.is_file());
    let proposal = Proposal::parse("P-0001", &std::fs::read_to_string(&path).expect("read"))
        .expect("parse proposal");
    assert_eq!(proposal.state, ProposalState::Proposed);
    assert_eq!(proposal.kind, ProposalKind::Note);

    let events = read_valid_events_prefix(&state);
    assert!(
        events
            .iter()
            .any(|e| matches!(e.payload, EventPayload::QueuePropose { .. })),
        "queue.propose event must be appended"
    );
}

#[test]
fn note_proposal_holds_question_and_context_ids() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let question = "What synthetic compliance interval applies?";
    let mut q = default_ask_args(question);
    q.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q, &ctx, &world).code, 0);

    let good = state_ask_dir().join("reply-good.txt");
    let mut r = resume_ask_args("H-0001", &good.to_string_lossy());
    r.note = true;
    assert_eq!(run_ask(&r, &ctx, &world).code, 0);

    let proposal = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read"),
    )
    .expect("parse");
    let ProposalBody::Opaque(tbl) = proposal.body else {
        panic!("expected opaque note table");
    };
    assert_eq!(
        tbl.get("question").and_then(toml::Value::as_str),
        Some(question)
    );
    let ctx_arr = tbl
        .get("context")
        .and_then(toml::Value::as_array)
        .expect("context array");
    assert!(
        ctx_arr.iter().any(|v| v.as_str() == Some("S-0001-v1")),
        "context ids must include S-0001-v1: {ctx_arr:?}"
    );
}

#[test]
fn note_table_has_all_eight_keys() {
    let expected_keys = [
        "area",
        "title",
        "question",
        "context",
        "body",
        "origin",
        "request_labels",
        "provenance",
    ];

    // 1. Handoff resume path (page scope -> resolves page's area).
    let tmp_h = temp_copy(&corpus_mini());
    let state_h = tmp_h.path().join("state");
    let world_h = AskTestWorld::new(tmp_h.path(), &state_h);
    let ctx_h = floor_ctx();

    let long_q = "synthetic compliance review rule ".repeat(4); // > 80 chars
    let mut q_h = default_ask_args(&long_q);
    q_h.scope = Some("page:cmp-system-review".to_owned());
    assert_eq!(run_ask(&q_h, &ctx_h, &world_h).code, 0);
    let good = state_ask_dir().join("reply-good.txt");
    let mut r_h = resume_ask_args("H-0001", &good.to_string_lossy());
    r_h.note = true;
    assert_eq!(run_ask(&r_h, &ctx_h, &world_h).code, 0);

    let prop_h = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state_h.join("queue/P-0001.toml")).expect("read"),
    )
    .expect("parse handoff note");
    let ProposalBody::Opaque(tbl_h) = &prop_h.body else {
        panic!("expected opaque note table");
    };
    for key in expected_keys {
        assert!(tbl_h.contains_key(key), "handoff note missing key `{key}`");
    }
    assert_eq!(tbl_h.get("area").and_then(toml::Value::as_str), Some("cmp"));
    assert_eq!(
        tbl_h.get("origin").and_then(toml::Value::as_str),
        Some("ai_drafted")
    );
    assert_eq!(
        tbl_h
            .get("title")
            .and_then(toml::Value::as_str)
            .unwrap()
            .chars()
            .count(),
        80,
        "title must be cut at 80 characters"
    );
    assert_eq!(
        tbl_h.get("question").and_then(toml::Value::as_str),
        Some(long_q.as_str())
    );
    assert!(
        tbl_h
            .get("request_labels")
            .and_then(toml::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    );
    assert!(
        tbl_h
            .get("provenance")
            .and_then(toml::Value::as_array)
            .is_some_and(|a| !a.is_empty())
    );

    // 2. Endpoint answer path (must have all 8 keys and create NO sidecar).
    let tmp_e = temp_copy(&corpus_mini());
    let state_e = tmp_e.path().join("state");
    std::fs::create_dir_all(&state_e).expect("state_e");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx_e = PolicyCtx::loaded(loaded_ask_policy());
    let good_text = std::fs::read_to_string(&good).expect("read good");
    let model = Arc::new(ScriptedModel::new(good_text));
    let router = router_with_scripted(
        tmp_e.path(),
        &state_e,
        &settings,
        &ctx_e,
        Shipped::Hours(1),
        model,
    );
    let world_e = AskTestWorld::new(tmp_e.path(), &state_e);

    let mut q_e = default_ask_args("synthetic endpoint note question");
    q_e.scope = Some("area:cmp".to_owned());
    q_e.note = true;
    let out_e = run_ask_with_port(&q_e, &ctx_e, &settings, &world_e, &router);
    assert_eq!(out_e.code, 0, "stderr: {}", out_e.stderr);
    assert!(
        !state_e.join("handoff").exists(),
        "endpoint answer must create NO sidecar"
    );

    let prop_e = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state_e.join("queue/P-0001.toml")).expect("read"),
    )
    .expect("parse endpoint note");
    let ProposalBody::Opaque(tbl_e) = &prop_e.body else {
        panic!("expected opaque note table");
    };
    for key in expected_keys {
        assert!(tbl_e.contains_key(key), "endpoint note missing key `{key}`");
    }
    assert_eq!(tbl_e.get("area").and_then(toml::Value::as_str), Some("cmp"));
    assert_eq!(
        tbl_e.get("question").and_then(toml::Value::as_str),
        Some("synthetic endpoint note question")
    );
    let ai = prop_e.ai.as_ref().expect("ai record");
    assert_eq!(ai.calls.len(), 1);
    assert_eq!(ai.calls[0].template, "ask@1");
    assert!(ai.calls[0].seq >= 1);
}

#[test]
fn note_is_not_written_for_a_broken_citation() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let mut q = default_ask_args("synthetic");
    q.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q, &ctx, &world).code, 0);

    let broken = state_ask_dir().join("reply-broken.txt");
    let mut r = resume_ask_args("H-0001", &broken.to_string_lossy());
    r.note = true;
    let out = run_ask(&r, &ctx, &world);
    assert_eq!(out.code, 1);
    assert!(
        out.stdout
            .contains("note not written: 1 of 2 citations do not resolve"),
        "{}",
        out.stdout
    );
    assert!(!state.join("queue").exists(), "queue/ must remain empty");
}

#[test]
fn note_needs_an_area() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    // 1. New question with --note and no --scope -> usage error exit 2.
    let mut q = default_ask_args("synthetic");
    q.note = true;
    assert_eq!(run_ask(&q, &ctx, &world).code, 2);

    // 2. Resume with --note on a ticket created without a scoped area -> usage error exit 2.
    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let good = state_ask_dir().join("reply-good.txt");
    let mut r = resume_ask_args("H-0001", &good.to_string_lossy());
    r.note = true;
    assert_eq!(run_ask(&r, &ctx, &world).code, 2);
}

// -------------------------------------------------------------------------------------------------
// Question logging & marking scan ordering (Step 9 & Step 13)
// -------------------------------------------------------------------------------------------------

#[test]
fn ask_log_row_matches_the_run() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read asked.csv")
        .expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].via, fieldbook_core::asked::Via::Ask);
    assert_eq!(rows[0].question, "synthetic");
    assert_eq!(rows[0].labels, LabelSet::owner_supplied());
    assert!(rows[0].result_count > 0);
    assert_eq!(rows[0].inputs.len(), rows[0].top_ids.len());
}

#[test]
fn a_refused_question_is_logged_once() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    std::fs::write(state.join("settings.toml"), "[model.handoff]\nallow = []\n").expect("settings");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let out = run_ask(&default_ask_args("synthetic"), &ctx, &world);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0901"), "{}", out.stderr);

    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read asked.csv")
        .expect("rows");
    assert_eq!(rows.len(), 1, "logged exactly once");
    let ask_events = read_valid_events_prefix(&state)
        .iter()
        .filter(|e| matches!(e.payload, EventPayload::Ask { .. }))
        .count();
    assert_eq!(ask_events, 1, "exactly one ask event");
}

#[test]
fn a_question_with_a_marking_is_refused_and_not_logged() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let out = run_ask(
        &default_ask_args("CUI// CONTROLLED UNCLASSIFIED INFORMATION"),
        &ctx,
        &world,
    );
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0902"), "{}", out.stderr);
    assert!(
        !out.stderr.contains("question not recorded"),
        "marked question must be skipped before logging, not fail inside log_question: {}",
        out.stderr
    );
    assert!(
        fieldbook::io::asked::read_rows(&state)
            .expect("read")
            .is_none(),
        "question with unmapped marking must NOT be logged"
    );
    let events = read_valid_events_prefix(&state);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::Ask { .. }))
            .count(),
        0
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::Refuse { .. }))
            .count(),
        1
    );
}

#[test]
fn a_mapped_label_that_state_does_not_hold_is_not_logged() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    // ask.toml defines `[[marking]] match = "synthetic np banner" labels = ["np-0007"]` and
    // `state` holds = ["public", "unlabelled", "owner-supplied"] (no np-0007).
    let ctx = PolicyCtx::loaded(loaded_ask_policy());

    let out = run_ask(
        &default_ask_args("question containing synthetic np banner text"),
        &ctx,
        &world,
    );
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0902"), "{}", out.stderr);
    assert!(
        !out.stderr.contains("question not recorded") && !out.stderr.contains("warning:"),
        "skipping unheld mapped label must emit NO warning line on stderr: {}",
        out.stderr
    );
    assert!(
        fieldbook::io::asked::read_rows(&state)
            .expect("read")
            .is_none(),
        "asked.csv must stay untouched"
    );
    let events = read_valid_events_prefix(&state);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::Ask { .. }))
            .count(),
        0
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::Refuse { .. }))
            .count(),
        1
    );
}

#[test]
fn a_mapped_label_that_state_holds_is_carried_on_the_row() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let policy_text = ASK_POLICY_TOML.replace(
        "holds = [\"public\", \"unlabelled\", \"owner-supplied\"]",
        "holds = [\"public\", \"unlabelled\", \"owner-supplied\", \"np-0007\"]",
    );
    let ctx = PolicyCtx::loaded(Policy::parse(&policy_text, None).expect("policy"));

    let out = run_ask(
        &default_ask_args("question containing synthetic np banner text"),
        &ctx,
        &world,
    );
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0902"), "{}", out.stderr);

    let expected_labels = LabelSet::from_ids([
        LabelId::parse("np-0007").expect("np-0007"),
        fieldbook_core::labels::OWNER_SUPPLIED.clone(),
    ]);
    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read")
        .expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].labels, expected_labels);

    let ask_events: Vec<_> = read_valid_events_prefix(&state)
        .into_iter()
        .filter_map(|e| match e.payload {
            EventPayload::Ask { labels, .. } => Some(labels),
            _ => None,
        })
        .collect();
    assert_eq!(ask_events, vec![expected_labels]);
}

#[test]
fn a_plain_refused_question_is_logged_owner_supplied() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = PolicyCtx::closed(ClosedWhy::Invalid);

    let out = run_ask(&default_ask_args("synthetic"), &ctx, &world);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("FB0413"), "{}", out.stderr);

    let rows = fieldbook::io::asked::read_rows(&state)
        .expect("read")
        .expect("rows");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].labels, LabelSet::owner_supplied());
}

#[test]
fn a_deferred_question_is_logged_at_pack_time_and_not_at_resume() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let rows_after_pack = fieldbook::io::asked::read_rows(&state)
        .expect("read")
        .expect("rows");
    assert_eq!(rows_after_pack.len(), 1);
    let ask_events_after_pack = read_valid_events_prefix(&state)
        .iter()
        .filter(|e| matches!(e.payload, EventPayload::Ask { .. }))
        .count();
    assert_eq!(ask_events_after_pack, 1);

    let good = state_ask_dir().join("reply-good.txt");
    assert_eq!(
        run_ask(
            &resume_ask_args("H-0001", &good.to_string_lossy()),
            &ctx,
            &world
        )
        .code,
        0
    );
    let rows_after_resume = fieldbook::io::asked::read_rows(&state)
        .expect("read")
        .expect("rows");
    assert_eq!(rows_after_resume.len(), 1, "resume adds no asked.csv row");
    let ask_events_after_resume = read_valid_events_prefix(&state)
        .iter()
        .filter(|e| matches!(e.payload, EventPayload::Ask { .. }))
        .count();
    assert_eq!(ask_events_after_resume, 1, "resume adds no ask event");
}

// -------------------------------------------------------------------------------------------------
// ai test (Step 11 & Step 13)
// -------------------------------------------------------------------------------------------------

#[test]
fn ai_test_over_handoff_writes_a_pack() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();

    let out = fieldbook::ai_test::run(&AiTestArgs { name: None }, &ctx, &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("handoff: pack written (")
            && out.stdout.contains("characters), nothing was sent"),
        "{}",
        out.stdout
    );
    let pack = std::fs::read_to_string(state.join("handoff/H-0001.txt")).expect("pack");
    assert!(pack.starts_with("Labels: public\n"), "{pack}");
    assert!(pack.contains("Reply with the word OK."));
    assert!(!pack.contains("S-0001-v1"), "ai test holds no Corpus text");

    // Unknown route name is a usage error (exit 2).
    let bad = fieldbook::ai_test::run(
        &AiTestArgs {
            name: Some("nonexistent-route".to_owned()),
        },
        &ctx,
        &world,
    );
    assert_eq!(bad.code, 2);
}

#[test]
fn ai_test_over_a_scripted_endpoint_prints_counts_and_not_the_reply() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let settings = Settings::parse(
        r#"
[model]
order = ["work"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let secret_reply = "OK_SYNTHETIC_SECRET_REPLY_TOKEN_991";
    let model = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000)).push(Ok(
            Attempt::Reply(RawReply {
                body: secret_reply.to_owned(),
                tokens_in: 21,
                tokens_out: 4,
                finish: Finish::Stop,
            }),
        )),
    );
    let router = router_with_scripted(
        tmp.path(),
        &state,
        &settings,
        &ctx,
        Shipped::Never, // public call does not require fresh export
        model,
    );
    let world = AskTestWorld::new(tmp.path(), &state);

    let out = run_ai_test_with_port(
        &AiTestArgs {
            name: Some("work".to_owned()),
        },
        &settings,
        &world,
        &router,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains(&format!(
            "work: reply received ({} characters, 21 tokens in, 4 out, 1 attempts)",
            secret_reply.chars().count()
        )),
        "{}",
        out.stdout
    );
    assert!(
        !out.stdout.contains(secret_reply) && !out.stderr.contains(secret_reply),
        "ai test must NEVER print the reply text"
    );
}

// -------------------------------------------------------------------------------------------------
// Fuzz / parser / canonical HandoffId vectors (Steps 5, 13, 19)
// -------------------------------------------------------------------------------------------------

#[test]
fn ask_arguments_never_panic_on_random_and_mutated_bytes() {
    let mut prng = rng::Rng::new(1);
    for len in 0..200usize {
        let n = len % 65;
        let bytes = prng.bytes(n);
        let text = String::from_utf8_lossy(&bytes);
        let _ = parse_ticket_id(&text);
        let _ = parse_assistant(&text);
        let _ = Scope::parse(&text);
    }

    let seeds = [
        "H-0001".to_owned(),
        "area:cmp".to_owned(),
        "page:P-0001".to_owned(),
        "a".repeat(32),
    ];
    for seed in seeds {
        let raw = seed.as_bytes();
        for idx in 0..raw.len() {
            let mut flipped = raw.to_vec();
            flipped[idx] ^= 0xff;
            let text_f = String::from_utf8_lossy(&flipped);
            let _ = parse_ticket_id(&text_f);
            let _ = parse_assistant(&text_f);
            let _ = Scope::parse(&text_f);

            let mut deleted = raw.to_vec();
            deleted.remove(idx);
            let text_d = String::from_utf8_lossy(&deleted);
            let _ = parse_ticket_id(&text_d);
            let _ = parse_assistant(&text_d);
            let _ = Scope::parse(&text_d);
        }
    }
}

#[test]
fn cli_ticket_parsing_matches_canonical_handoff_id_vectors() {
    let valid = ["H-0001", "H-0042", "H-9999"];
    let invalid = [
        "", "H-", "H-0000", "H-001", "H-00001", "H-10000", "h-0001", "P-0001", "H-0001 ",
        " H-0001", "H-000a", "H-0001\n",
    ];

    for raw in valid {
        let core_id = HandoffId::parse(raw).expect("canonical valid");
        let cli_id = parse_ticket_id(raw).expect("CLI accepts canonical valid");
        assert_eq!(cli_id, core_id);
    }
    for raw in invalid {
        assert!(
            HandoffId::parse(raw).is_err(),
            "expected canonical HandoffId::parse to reject `{raw}`"
        );
        assert!(
            parse_ticket_id(raw).is_err(),
            "CLI parse_ticket_id must reject `{raw}` (no divergent grammar)"
        );
    }

    // End-to-end through `ask::run`: H-00001 is rejected with exit 2 usage error.
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();
    let reply = state_ask_dir().join("reply-good.txt");
    let out = run_ask(
        &resume_ask_args("H-00001", &reply.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(out.code, 2, "H-00001 must be rejected as exit 2");
}

// -------------------------------------------------------------------------------------------------
// Step 20: Ticket response_schema enforcement on reopen + malformed schema -> FB0916
// -------------------------------------------------------------------------------------------------

#[test]
fn resume_enforces_retained_ticket_schema_and_rejects_malformed_schema_as_fb0916() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("state");
    let ctx = floor_ctx();
    let settings = Settings::default();
    let world = AskTestWorld::new(tmp.path(), &state);

    // One template (`ask@1`), two constrained tickets with distinct schemas:
    // Ticket H-0001 expects `{"alpha": <string>}`, Ticket H-0002 expects `{"beta": <string>}`.
    let schema_alpha = Schema::object(vec![Field::required("alpha", Schema::string(1, 500))]);
    let schema_beta = Schema::object(vec![Field::required("beta", Schema::string(1, 500))]);

    let router_write = build_router(&settings, &ctx, &world, ADAPTERS, FACTORIES).expect("router");
    let make_req = |schema: Schema| {
        ModelRequest::new(
            Purpose::Ask,
            Template::new("ask@1").expect("ask@1"),
            vec![Part::owner_typed(
                PartKind::Question,
                "synthetic constrained",
            )],
            Some(schema),
            Limits::new(1500, 60),
        )
        .expect("req")
    };
    let ModelOutcome::Deferred(t1) = router_write
        .run(&make_req(schema_alpha), Some("handoff"), &|| false)
        .expect("ticket 1")
    else {
        panic!("expected deferred t1");
    };
    let ModelOutcome::Deferred(t2) = router_write
        .run(&make_req(schema_beta), Some("handoff"), &|| false)
        .expect("ticket 2")
    else {
        panic!("expected deferred t2");
    };
    assert_eq!(t1.id.format(), "H-0001");
    assert_eq!(t2.id.format(), "H-0002");

    // Reopen with a fresh Router (simulating a separate process) and verify cross-schema rejection!
    let router_reopen = build_router(&settings, &ctx, &world, ADAPTERS, FACTORIES).expect("reopen");
    let reply_alpha = tmp.path().join("alpha.json");
    let reply_beta = tmp.path().join("beta.json");
    std::fs::write(
        &reply_alpha,
        format!(
            "{{\"alpha\":\"{}\"}}\n",
            fieldbook_core::strings::abstention()
        ),
    )
    .expect("write alpha");
    std::fs::write(
        &reply_beta,
        format!(
            "{{\"beta\":\"{}\"}}\n",
            fieldbook_core::strings::abstention()
        ),
    )
    .expect("write beta");

    // Wrong ticket's reply (`beta` against `H-0001` expecting `alpha`) is rejected with FB0909!
    let wrong = run_ask_with_port(
        &resume_ask_args("H-0001", &reply_beta.to_string_lossy()),
        &ctx,
        &settings,
        &world,
        &router_reopen,
    );
    assert_eq!(
        wrong.code, 1,
        "wrong schema reply must fail with FB0909 (exit 1): {}",
        wrong.stderr
    );
    assert!(wrong.stderr.contains("FB0909"), "{}", wrong.stderr);

    // Matching reply (`alpha` against `H-0001`) succeeds!
    let right1 = run_ask_with_port(
        &resume_ask_args("H-0001", &reply_alpha.to_string_lossy()),
        &ctx,
        &settings,
        &world,
        &router_reopen,
    );
    assert!(
        !right1.stderr.contains("FB0909") && !right1.stderr.contains("FB0916"),
        "matching schema reply passed schema validation: {}",
        right1.stderr
    );

    // Corrupt `response_schema` in `H-0002.toml` -> FB0916 BEFORE any answer or proposal is produced!
    let t2_path = state.join("handoff/H-0002.toml");
    let t2_text = std::fs::read_to_string(&t2_path).expect("read H-0002.toml");
    let corrupted = format!("{t2_text}\n[response_schema]\nbogus_schema_kind = 123\n");
    std::fs::write(&t2_path, corrupted).expect("corrupt H-0002.toml");
    let mut bad_args = resume_ask_args("H-0002", &reply_beta.to_string_lossy());
    bad_args.note = true;
    // Also give H-0002 a valid sidecar with area so --note reaches resume cleanly.
    let sidecar2 = AskSidecar {
        asked: None,
        question: "synthetic".to_owned(),
        scope: Scope::Area("cmp".to_owned()),
        area: Some("cmp".to_owned()),
        request_labels: LabelSet::owner_supplied(),
        provenance: Vec::new(),
    };
    fieldbook::io::reply::write_ask_sidecar(&world, t2.id, &sidecar2).expect("write sidecar2");

    let bad = run_ask_with_port(&bad_args, &ctx, &settings, &world, &router_reopen);
    assert_eq!(
        bad.code, 2,
        "malformed schema metadata must be FB0916 exit 2"
    );
    assert!(bad.stderr.contains("FB0916"), "{}", bad.stderr);
    assert!(
        bad.stdout.is_empty(),
        "no answer produced on malformed schema"
    );
    assert!(
        !state.join("queue").exists(),
        "no proposal produced on malformed schema"
    );
}

// -------------------------------------------------------------------------------------------------
// Step 21: uncited, weak-only, and abstention-only through BOTH endpoint and resumed handlers
// -------------------------------------------------------------------------------------------------

#[test]
fn uncited_weak_only_and_abstention_only_exit_codes_endpoint_and_resume() {
    let uncited = "Synthetic compliance reviews happen every month without citing a source.";
    // CL-CMP-0002 is an unchecked claim in corpus-mini (valid citation facts, status = weak).
    let weak_only = "Synthetic withholding threshold applies [@CL-CMP-0002].";
    let abstention_only = fieldbook_core::strings::abstention();
    // Verified citation + weak citation: weak finding is NOT independently fatal when something verifies!
    let verified_plus_weak = "Synthetic compliance reviews occur every 30 days [@S-0001-v1, sec. 1]. Another threshold exists [@CL-CMP-0002].";

    let cases: &[(&str, &str, u8)] = &[
        ("uncited", uncited, 1),
        ("weak-only", weak_only, 1),
        ("abstention-only", abstention_only, 0),
        ("verified-plus-weak", verified_plus_weak, 0),
    ];

    for &(label, answer_text, expected_exit) in cases {
        // 1. Resumed Handoff path.
        let tmp_r = temp_copy(&corpus_mini());
        let state_r = tmp_r.path().join("state");
        let world_r = AskTestWorld::new(tmp_r.path(), &state_r);
        let ctx_r = floor_ctx();

        assert_eq!(
            run_ask(&default_ask_args("synthetic"), &ctx_r, &world_r).code,
            0
        );
        let reply_file = tmp_r.path().join(format!("{label}.txt"));
        std::fs::write(&reply_file, answer_text).expect("write reply");
        let res_r = run_ask(
            &resume_ask_args("H-0001", &reply_file.to_string_lossy()),
            &ctx_r,
            &world_r,
        );
        assert_eq!(
            res_r.code, expected_exit,
            "resumed `{label}` expected exit {expected_exit}, got {}\nstdout:\n{}\nstderr:\n{}",
            res_r.code, res_r.stdout, res_r.stderr
        );

        // 2. Endpoint path.
        let tmp_e = temp_copy(&corpus_mini());
        let state_e = tmp_e.path().join("state");
        std::fs::create_dir_all(&state_e).expect("state_e");
        let settings = Settings::parse(
            r#"
[model]
order = ["work"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
            &rows_with_scripted(),
        )
        .expect("settings");
        let ctx_e = PolicyCtx::loaded(loaded_ask_policy());
        let model = Arc::new(ScriptedModel::new(answer_text));
        let router = router_with_scripted(
            tmp_e.path(),
            &state_e,
            &settings,
            &ctx_e,
            Shipped::Hours(1),
            model,
        );
        let world_e = AskTestWorld::new(tmp_e.path(), &state_e);
        let res_e = run_ask_with_port(
            &default_ask_args("synthetic"),
            &ctx_e,
            &settings,
            &world_e,
            &router,
        );
        assert_eq!(
            res_e.code, expected_exit,
            "endpoint `{label}` expected exit {expected_exit}, got {}\nstdout:\n{}\nstderr:\n{}",
            res_e.code, res_e.stdout, res_e.stderr
        );
    }

    // Silence unused imports when MemCalls/MemJournal aren't directly referenced above.
    let _ = (MemCalls::new(), MemJournal::new(), test_policy);
}

// -------------------------------------------------------------------------------------------------
// Security regressions: note marking tightening, Git boundary (FB0415), and >1 MiB UTF-8 (FB0919)
// -------------------------------------------------------------------------------------------------

#[test]
fn note_tightens_proposal_and_journal_labels_from_reply_markings() {
    // 1. Pasted Handoff reply carrying a built-in CUI marking banner tightens top-level
    //    `proposal.labels` and `queue.propose` labels to include `marked` while keeping
    //    `[note].request_labels` and `[ai].request_labels` exact (`owner-supplied`).
    let tmp_h = temp_copy(&corpus_mini());
    let state_h = tmp_h.path().join("state");
    let world_h = AskTestWorld::new(tmp_h.path(), &state_h);
    let ctx_h = floor_ctx();

    let mut q_h = default_ask_args("synthetic");
    q_h.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q_h, &ctx_h, &world_h).code, 0);

    let reply_cui = tmp_h.path().join("reply-cui.txt");
    std::fs::write(
        &reply_cui,
        "CUI// CONTROLLED UNCLASSIFIED INFORMATION: Synthetic compliance reviews happen on schedule [@S-0001-v1, sec. 1]. Secondary review controls apply [@S-0001-v1, sec. 2].\n",
    )
    .expect("write CUI reply");

    // 1a. Under Floor A (no eligible content store holds `marked`), a CUI-marked reply must be
    //     refused by transit destination admission (FB0412) with an audited refusal and no queue file.
    let mut r_h = resume_ask_args("H-0001", &reply_cui.to_string_lossy());
    r_h.note = true;
    let out_refused_marked = run_ask(&r_h, &ctx_h, &world_h);
    assert_eq!(
        out_refused_marked.code, 1,
        "Floor A must refuse marked note with FB0412: stdout={}\nstderr={}",
        out_refused_marked.stdout, out_refused_marked.stderr
    );
    assert!(
        out_refused_marked.stderr.contains("FB0412"),
        "expected FB0412 on stderr, got: {}",
        out_refused_marked.stderr
    );
    assert!(
        !state_h.join("queue").exists(),
        "no queue/ file may be written on FB0412 refusal"
    );
    let events_refused_marked = read_valid_events_prefix(&state_h);
    assert!(
        events_refused_marked.iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0412,
                reason,
                verb: Some(v),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "store" && v.as_str() == "ask" && lbls.contains(&MARKED)
        )),
        "expected audited FB0412 store refusal for marked reply"
    );

    // 1b. When `working` holds `marked` under the active policy, the CUI-marked reply IS admitted
    //     to the transit queue with tightened `proposal.labels = [marked, owner-supplied]` while
    //     keeping `[note].request_labels` and `[ai].request_labels` intact.
    let working_marked_policy = Policy::parse(
        &format!(
            "{ASK_POLICY_TOML}\n[[store]]\nid = \"working\"\nholds = [\"public\", \"unlabelled\", \"marked\"]\n"
        ),
        None,
    )
    .expect("parse working-marked policy");
    let ctx_marked_ok = PolicyCtx::loaded(working_marked_policy);
    assert_eq!(run_ask(&q_h, &ctx_marked_ok, &world_h).code, 0);
    let mut r_h2 = resume_ask_args("H-0002", &reply_cui.to_string_lossy());
    r_h2.note = true;
    let out_h = run_ask(&r_h2, &ctx_marked_ok, &world_h);
    assert_eq!(
        out_h.code, 0,
        "stdout:\n{}\nstderr:\n{}",
        out_h.stdout, out_h.stderr
    );

    let prop_h = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state_h.join("queue/P-0001.toml")).expect("read P-0001"),
    )
    .expect("parse P-0001");
    let expected_marked = LabelSet::from_ids([MARKED, OWNER_SUPPLIED]);
    assert_eq!(
        prop_h.labels, expected_marked,
        "top-level proposal.labels must include `marked`"
    );
    let ai_h = prop_h.ai.as_ref().expect("ai record");
    assert_eq!(
        ai_h.request_labels,
        LabelSet::owner_supplied(),
        "[ai].request_labels must stay exact saved request_labels"
    );
    let ProposalBody::Opaque(tbl_h) = &prop_h.body else {
        panic!("expected opaque note table");
    };
    let req_labels_h: Vec<&str> = tbl_h
        .get("request_labels")
        .and_then(toml::Value::as_array)
        .expect("request_labels array")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(
        req_labels_h,
        vec!["owner-supplied"],
        "[note].request_labels must remain intact"
    );

    let events_h = read_valid_events_prefix(&state_h);
    let propose_ev_h = events_h
        .iter()
        .find_map(|e| match &e.payload {
            EventPayload::QueuePropose { queue } if queue.proposal.as_str() == "P-0001" => {
                Some(queue)
            }
            _ => None,
        })
        .expect("queue.propose event for P-0001");
    assert_eq!(
        propose_ev_h.labels, expected_marked,
        "queue.propose labels must carry tightened effective labels"
    );

    // 2a. Under `ask.toml` (where no content store holds `np-0007`), an endpoint reply carrying
    //     `synthetic np banner` -> `np-0007` must be refused with FB0412 and write no queue file.
    let tmp_e0 = temp_copy(&corpus_mini());
    let state_e0 = tmp_e0.path().join("state");
    std::fs::create_dir_all(&state_e0).expect("state_e0");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let marked_body = "Synthetic compliance reviews apply (synthetic np banner) [@S-0001-v1, sec. 1]. Secondary review controls apply [@S-0001-v1, sec. 2].\n";
    let ctx_e0 = PolicyCtx::loaded(loaded_ask_policy());
    let router0 = router_with_scripted(
        tmp_e0.path(),
        &state_e0,
        &settings,
        &ctx_e0,
        Shipped::Hours(1),
        Arc::new(ScriptedModel::new(marked_body)),
    );
    let world_e0 = AskTestWorld::new(tmp_e0.path(), &state_e0);
    let mut q_e = default_ask_args("synthetic");
    q_e.scope = Some("area:cmp".to_owned());
    q_e.via = Some("work".to_owned());
    q_e.note = true;
    let out_e0 = run_ask_with_port(&q_e, &ctx_e0, &settings, &world_e0, &router0);
    assert_eq!(
        out_e0.code, 1,
        "ask.toml without working/overlay np-0007 must refuse with FB0412: stderr={}",
        out_e0.stderr
    );
    assert!(out_e0.stderr.contains("FB0412"), "{}", out_e0.stderr);
    assert!(!state_e0.join("queue").exists());
    let np_id = LabelId::parse("np-0007").expect("np-0007");
    assert!(
        read_valid_events_prefix(&state_e0).iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0412,
                reason,
                verb: Some(v),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "store" && v.as_str() == "ask" && lbls.contains(&np_id)
        )),
        "expected audited FB0412 refusal carrying np-0007"
    );

    // 2b. When `working` holds `np-0007` under the policy, the same endpoint reply IS admitted
    //     with tightened `proposal.labels = [np-0007, owner-supplied]` while keeping
    //     `[note].request_labels` and `[ai].request_labels` intact.
    let tmp_e = temp_copy(&corpus_mini());
    let state_e = tmp_e.path().join("state");
    std::fs::create_dir_all(&state_e).expect("state_e");
    let working_np_policy = Policy::parse(
        &format!(
            "{ASK_POLICY_TOML}\n[[store]]\nid = \"working\"\nholds = [\"public\", \"unlabelled\", \"np-0007\"]\nreaders = 'EXAMPLE\\Fieldbook-Readers'\n"
        ),
        None,
    )
    .expect("parse working-np policy");
    let ctx_e = PolicyCtx::loaded(working_np_policy);
    let model = Arc::new(ScriptedModel::new(marked_body));
    let router = router_with_scripted(
        tmp_e.path(),
        &state_e,
        &settings,
        &ctx_e,
        Shipped::Hours(1),
        model,
    );
    let world_e = AskTestWorld::new(tmp_e.path(), &state_e);
    let out_e = run_ask_with_port(&q_e, &ctx_e, &settings, &world_e, &router);
    assert_eq!(
        out_e.code, 0,
        "stdout:\n{}\nstderr:\n{}",
        out_e.stdout, out_e.stderr
    );

    let expected_np = LabelSet::from_ids([np_id.clone(), OWNER_SUPPLIED]);
    let prop_e = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state_e.join("queue/P-0001.toml")).expect("read endpoint P-0001"),
    )
    .expect("parse endpoint P-0001");
    assert_eq!(
        prop_e.labels, expected_np,
        "endpoint proposal.labels must include policy marking label np-0007"
    );
    let ai_e = prop_e.ai.as_ref().expect("ai record");
    assert_eq!(
        ai_e.request_labels,
        LabelSet::owner_supplied(),
        "[ai].request_labels must stay exact saved request_labels"
    );
    let ProposalBody::Opaque(tbl_e) = &prop_e.body else {
        panic!("expected opaque note table");
    };
    let req_labels_e: Vec<&str> = tbl_e
        .get("request_labels")
        .and_then(toml::Value::as_array)
        .expect("request_labels array")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert_eq!(
        req_labels_e,
        vec!["owner-supplied"],
        "[note].request_labels must remain intact on endpoint path"
    );

    let events_e = read_valid_events_prefix(&state_e);
    let propose_ev_e = events_e
        .iter()
        .find_map(|e| match &e.payload {
            EventPayload::QueuePropose { queue } if queue.proposal.as_str() == "P-0001" => {
                Some(queue)
            }
            _ => None,
        })
        .expect("queue.propose event for endpoint P-0001");
    assert_eq!(
        propose_ev_e.labels, expected_np,
        "endpoint queue.propose labels must carry tightened effective labels"
    );

    // 2c. Overlay-only `np-0007` policy: refused (FB0412) when `has_company_store == false`,
    //     admitted when `has_company_store == true`.
    let overlay_np_policy = Policy::parse(
        &format!(
            "{ASK_POLICY_TOML}\n[[store]]\nid = \"overlay\"\nholds = [\"public\", \"unlabelled\", \"np-0007\"]\nreaders = 'EXAMPLE\\Fieldbook-Readers'\n"
        ),
        None,
    )
    .expect("parse overlay-np policy");
    let ctx_ov = PolicyCtx::loaded(overlay_np_policy);

    let tmp_ov_no = temp_copy(&corpus_mini());
    let state_ov_no = tmp_ov_no.path().join("state");
    std::fs::create_dir_all(&state_ov_no).expect("state_ov_no");
    let router_ov_no = router_with_scripted(
        tmp_ov_no.path(),
        &state_ov_no,
        &settings,
        &ctx_ov,
        Shipped::Hours(1),
        Arc::new(ScriptedModel::new(marked_body)),
    );
    let world_ov_no = AskTestWorld::new(tmp_ov_no.path(), &state_ov_no).with_company_store(false);
    let out_ov_no = run_ask_with_port(&q_e, &ctx_ov, &settings, &world_ov_no, &router_ov_no);
    assert_eq!(out_ov_no.code, 1, "stderr={}", out_ov_no.stderr);
    assert!(out_ov_no.stderr.contains("FB0412"), "{}", out_ov_no.stderr);
    assert!(!state_ov_no.join("queue").exists());

    let tmp_ov_yes = temp_copy(&corpus_mini());
    let state_ov_yes = tmp_ov_yes.path().join("state");
    std::fs::create_dir_all(&state_ov_yes).expect("state_ov_yes");
    let router_ov_yes = router_with_scripted(
        tmp_ov_yes.path(),
        &state_ov_yes,
        &settings,
        &ctx_ov,
        Shipped::Hours(1),
        Arc::new(ScriptedModel::new(marked_body)),
    );
    let world_ov_yes = AskTestWorld::new(tmp_ov_yes.path(), &state_ov_yes).with_company_store(true);
    let out_ov_yes = run_ask_with_port(&q_e, &ctx_ov, &settings, &world_ov_yes, &router_ov_yes);
    assert_eq!(out_ov_yes.code, 0, "stderr={}", out_ov_yes.stderr);
    let prop_ov = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state_ov_yes.join("queue/P-0001.toml")).expect("read ov P-0001"),
    )
    .expect("parse ov P-0001");
    assert_eq!(prop_ov.labels, expected_np);
}

#[test]
fn note_refuses_fb0415_under_git_boundary_without_writing_queue() {
    let tmp = temp_copy(&corpus_mini());
    std::fs::create_dir_all(tmp.path().join(".git")).expect("create .git dir");
    let state = tmp.path().join(".fieldbook");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx_floor = floor_ctx();

    // 1. Create a ticket inside ignored Home `.fieldbook/`, then remove `.gitignore` so
    //    `.fieldbook/` is no longer ignored under `.git`: `ask --resume --note` must independently
    //    refuse `owner-supplied` with FB0415 and write no `queue/P-nnnn.toml` or `queue.propose`.
    std::fs::write(tmp.path().join(".gitignore"), "/.fieldbook/\n").expect("write .gitignore");
    let mut q1 = default_ask_args("synthetic");
    q1.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q1, &ctx_floor, &world).code, 0);
    std::fs::remove_file(tmp.path().join(".gitignore")).expect("remove .gitignore");

    let good = state_ask_dir().join("reply-good.txt");
    let mut r1 = resume_ask_args("H-0001", &good.to_string_lossy());
    r1.note = true;
    let out1 = run_ask(&r1, &ctx_floor, &world);
    assert_eq!(
        out1.code, 1,
        "unignored .fieldbook under .git must refuse ask --note with exit 1\nstderr: {}",
        out1.stderr
    );
    assert!(
        out1.stderr.contains("FB0415"),
        "expected FB0415 on stderr, got: {}",
        out1.stderr
    );
    assert!(
        !state.join("queue").exists(),
        "queue/ must not be created on FB0415 refusal"
    );
    let events1 = read_valid_events_prefix(&state);
    assert!(
        !events1
            .iter()
            .any(|e| matches!(e.payload, EventPayload::QueuePropose { .. })),
        "no queue.propose event may be appended on FB0415 refusal"
    );
    assert!(
        events1.iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0415,
                reason,
                verb: Some(v),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "git" && v.as_str() == "ask" && lbls.contains(&OWNER_SUPPLIED)
        )),
        "expected FB0415 git refuse event in journal"
    );

    // 2. Paired control: once `.fieldbook/` is ignored in `.gitignore`, clean `owner-supplied`
    //    `ask --note` succeeds inside ignored Home `.fieldbook/`.
    std::fs::write(tmp.path().join(".gitignore"), "/.fieldbook/\n").expect("write .gitignore");
    assert_eq!(run_ask(&q1, &ctx_floor, &world).code, 0);
    let mut r2 = resume_ask_args("H-0002", &good.to_string_lossy());
    r2.note = true;
    let out2 = run_ask(&r2, &ctx_floor, &world);
    assert_eq!(
        out2.code, 0,
        "owner-supplied note inside ignored Home .fieldbook must pass\nstderr: {}",
        out2.stderr
    );
    assert!(state.join("queue/P-0001.toml").is_file());

    // 3. Even inside ignored Home `.fieldbook/` and even when `working` holds `np-0007`, a reply
    //    carrying a marking banner (`np-0007`) is refused with FB0415 and writes no `queue/P-0002.toml`
    //    or `queue.propose`.
    let working_np_policy = Policy::parse(
        &format!(
            "{ASK_POLICY_TOML}\n[[store]]\nid = \"working\"\nholds = [\"public\", \"unlabelled\", \"np-0007\"]\nreaders = 'EXAMPLE\\Fieldbook-Readers'\n"
        ),
        None,
    )
    .expect("working-np policy");
    let ctx_policy = PolicyCtx::loaded(working_np_policy);
    let np_id = LabelId::parse("np-0007").expect("np-0007");
    assert_eq!(run_ask(&q1, &ctx_policy, &world).code, 0);

    let reply_np = tmp.path().join("reply-np.txt");
    std::fs::write(
        &reply_np,
        "Synthetic compliance reviews apply (synthetic np banner) [@S-0001-v1, sec. 1]. Secondary review controls apply [@S-0001-v1, sec. 2].\n",
    )
    .expect("write np reply");
    let mut r3 = resume_ask_args("H-0003", &reply_np.to_string_lossy());
    r3.note = true;
    let out3 = run_ask(&r3, &ctx_policy, &world);
    assert_eq!(
        out3.code, 1,
        "company marking inside ignored Home .fieldbook under .git must refuse with exit 1\nstderr: {}",
        out3.stderr
    );
    assert!(
        out3.stderr.contains("FB0415"),
        "expected FB0415 for company marking under git, got: {}",
        out3.stderr
    );
    assert!(
        !state.join("queue/P-0002.toml").exists(),
        "no P-0002.toml may be written on FB0415 refusal"
    );
    let events3 = read_valid_events_prefix(&state);
    assert!(
        !events3.iter().any(|e| matches!(
            &e.payload,
            EventPayload::QueuePropose { queue } if queue.proposal.as_str() == "P-0002"
        )),
        "no queue.propose event for P-0002 on FB0415 refusal"
    );
    assert!(
        events3.iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0415,
                reason,
                verb: Some(v),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "git" && v.as_str() == "ask" && lbls.contains(&np_id)
        )),
        "expected FB0415 git refuse event carrying np-0007"
    );

    // 4. Company-labelled request (`np-0007` page in pack) inside ignored Home `.fieldbook/`
    //    under `.git` is refused at pack creation with FB0415; and when a pre-existing `np-0007`
    //    ticket is later resumed under `.git` with an unmarked reply, `ask --note` independently
    //    refuses with FB0415 and writes no `queue/P-0002.toml`.
    let policy_np_state = Policy::parse(
        &format!(
            "{}\n[[store]]\nid = \"working\"\nholds = [\"public\", \"unlabelled\", \"np-0007\"]\nreaders = 'EXAMPLE\\Fieldbook-Readers'\n",
            ASK_POLICY_TOML.replace(
                "holds = [\"public\", \"unlabelled\", \"owner-supplied\"]",
                "holds = [\"public\", \"unlabelled\", \"owner-supplied\", \"np-0007\"]",
            )
        ),
        None,
    )
    .expect("policy with np-0007 in state and working holds");
    let ctx_np_state = PolicyCtx::loaded(policy_np_state);
    let world_np = AskTestWorld::new(tmp.path(), &state).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-git.md",
        np_page_markdown("cmp-np-git", "SYNTHETIC_NP_GIT_BOUNDARY_404"),
    );
    let mut q4 = default_ask_args("synthetic");
    q4.scope = Some("area:cmp".to_owned());
    let q4_refused = run_ask(&q4, &ctx_np_state, &world_np);
    assert_eq!(q4_refused.code, 2, "stderr: {}", q4_refused.stderr);
    assert!(
        q4_refused.stderr.contains("FB0415"),
        "{}",
        q4_refused.stderr
    );
    assert!(!state.join("handoff/H-0004.txt").exists());

    // Create H-0004 outside Git, then restore `.git` before resuming with `--note`.
    std::fs::rename(tmp.path().join(".git"), tmp.path().join(".git-paused")).expect("pause .git");
    let q4_out = run_ask(&q4, &ctx_np_state, &world_np);
    std::fs::rename(tmp.path().join(".git-paused"), tmp.path().join(".git")).expect("restore .git");
    assert_eq!(q4_out.code, 0, "stderr: {}", q4_out.stderr);
    let pack4 = std::fs::read_to_string(state.join("handoff/H-0004.txt")).expect("read H-0004");
    assert!(
        pack4.starts_with("Labels: np-0007, owner-supplied\n"),
        "expected np-0007 on H-0004 pack:\n{}",
        pack4.lines().next().unwrap_or("")
    );

    let reply_unmarked = tmp.path().join("reply-unmarked.txt");
    std::fs::write(
        &reply_unmarked,
        format!("{}\n", fieldbook_core::strings::abstention()),
    )
    .expect("write unmarked reply");
    let mut r4 = resume_ask_args("H-0004", &reply_unmarked.to_string_lossy());
    r4.note = true;
    let out4 = run_ask(&r4, &ctx_np_state, &world_np);
    assert_eq!(
        out4.code, 1,
        "company request_labels inside ignored Home .fieldbook under .git must refuse with exit 1\nstderr: {}",
        out4.stderr
    );
    assert!(
        out4.stderr.contains("FB0415"),
        "expected FB0415 for company request_labels under git, got stderr:\n{}\nstdout:\n{}",
        out4.stderr,
        out4.stdout
    );
    assert!(
        !state.join("queue/P-0002.toml").exists(),
        "no P-0002.toml may be written for company request under git"
    );
}

#[test]
fn oversized_multibyte_utf8_reply_reports_fb0919_while_invalid_utf8_exits_2() {
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let ctx = floor_ctx();

    // Em-dash `—` is 3 UTF-8 bytes: [0xE2, 0x80, 0x94].
    // Place `—` starting at `MAX_REPLY_READ_BYTES - 1` so reading `MAX_REPLY_READ_BYTES + 1` bytes
    // splits it across the truncation boundary (keeping [0xE2, 0x80] and dropping 0x94).
    let mut split_2_of_3 = vec![b'a'; MAX_REPLY_READ_BYTES - 1];
    split_2_of_3.extend_from_slice("— synthetic tail\n".as_bytes());
    assert!(
        std::str::from_utf8(&split_2_of_3).is_ok(),
        "fixture must be valid UTF-8"
    );
    let split_2_path = tmp.path().join("oversized-emdash-2of3.txt");
    std::fs::write(&split_2_path, &split_2_of_3).expect("write oversized 2-of-3 reply");

    // Also test the 1-of-3 straddle alignment (`—` starting at byte `MAX_REPLY_READ_BYTES`).
    let mut split_1_of_3 = vec![b'a'; MAX_REPLY_READ_BYTES];
    split_1_of_3.extend_from_slice("— synthetic tail\n".as_bytes());
    assert!(
        std::str::from_utf8(&split_1_of_3).is_ok(),
        "fixture must be valid UTF-8"
    );
    let split_1_path = tmp.path().join("oversized-emdash-1of3.txt");
    std::fs::write(&split_1_path, &split_1_of_3).expect("write oversized 1-of-3 reply");

    let decoded_2 =
        read_reply(&split_2_path.to_string_lossy()).expect("valid oversized UTF-8 must decode");
    assert_eq!(decoded_2.len(), MAX_REPLY_READ_BYTES - 1);
    assert!(decoded_2.len() > 65_536);

    let decoded_1 =
        read_reply(&split_1_path.to_string_lossy()).expect("valid oversized UTF-8 must decode");
    assert_eq!(decoded_1.len(), MAX_REPLY_READ_BYTES);
    assert!(decoded_1.len() > 65_536);

    // End-to-end `ask --resume` via file reports FB0919 (exit 3), never NotUtf8 (exit 2).
    let world = AskTestWorld::new(tmp.path(), &state);
    assert_eq!(
        run_ask(&default_ask_args("synthetic"), &ctx, &world).code,
        0
    );
    let out_file = run_ask(
        &resume_ask_args("H-0001", &split_2_path.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(
        out_file.code, 3,
        "valid >1 MiB multi-byte UTF-8 reply must exit 3 (FB0919)\nstderr: {}",
        out_file.stderr
    );
    assert!(
        out_file.stderr.contains("FB0919"),
        "expected FB0919, got: {}",
        out_file.stderr
    );
    assert!(
        !out_file.stderr.contains("not valid UTF-8"),
        "must not report NotUtf8: {}",
        out_file.stderr
    );

    // Same valid >1 MiB multi-byte UTF-8 reply via stdin (`-`) also reports FB0919 (exit 3).
    let world_stdin = AskTestWorld::new(tmp.path(), &state).with_stdin(split_2_of_3);
    let out_stdin = run_ask(&resume_ask_args("H-0001", "-"), &ctx, &world_stdin);
    assert_eq!(
        out_stdin.code, 3,
        "valid >1 MiB multi-byte UTF-8 stdin must exit 3 (FB0919)\nstderr: {}",
        out_stdin.stderr
    );
    assert!(
        out_stdin.stderr.contains("FB0919"),
        "expected FB0919 on stdin, got: {}",
        out_stdin.stderr
    );

    // Negative control 1: genuinely invalid UTF-8 inside an oversized >1 MiB file -> NotUtf8 (exit 2).
    let mut invalid_big = vec![b'a'; MAX_REPLY_READ_BYTES + 16];
    invalid_big[100] = 0xFF;
    let invalid_big_path = tmp.path().join("invalid-big.txt");
    std::fs::write(&invalid_big_path, &invalid_big).expect("write invalid big file");
    assert!(matches!(
        read_reply(&invalid_big_path.to_string_lossy()),
        Err(ReplyError::NotUtf8(_))
    ));
    let out_inv_big = run_ask(
        &resume_ask_args("H-0001", &invalid_big_path.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(
        out_inv_big.code, 2,
        "invalid UTF-8 in >1 MiB file must still exit 2\nstderr: {}",
        out_inv_big.stderr
    );
    assert!(out_inv_big.stderr.contains("not valid UTF-8"));
    assert!(!out_inv_big.stderr.contains("FB0919"));

    // Negative control 2: incomplete trailing multi-byte sequence in a file `<= MAX_REPLY_READ_BYTES`
    // (not truncated by our read cap) -> NotUtf8 (exit 2).
    let mut truncated_small = vec![b'a'; MAX_REPLY_READ_BYTES - 2];
    truncated_small.extend_from_slice(&[0xE2, 0x80]); // exact MAX_REPLY_READ_BYTES, incomplete `—`
    assert_eq!(truncated_small.len(), MAX_REPLY_READ_BYTES);
    let truncated_small_path = tmp.path().join("truncated-exact-cap.txt");
    std::fs::write(&truncated_small_path, &truncated_small).expect("write exact-cap invalid file");
    assert!(matches!(
        read_reply(&truncated_small_path.to_string_lossy()),
        Err(ReplyError::NotUtf8(_))
    ));
    let out_trunc_small = run_ask(
        &resume_ask_args("H-0001", &truncated_small_path.to_string_lossy()),
        &ctx,
        &world,
    );
    assert_eq!(
        out_trunc_small.code, 2,
        "incomplete UTF-8 at <= MAX_REPLY_READ_BYTES must still exit 2\nstderr: {}",
        out_trunc_small.stderr
    );
    assert!(out_trunc_small.stderr.contains("not valid UTF-8"));
    assert!(!out_trunc_small.stderr.contains("FB0919"));
}

#[test]
fn live_stderr_emits_and_flushes_preview_before_port_run() {
    struct OrderingSink {
        pack_path: PathBuf,
        buf: Vec<u8>,
        flushed_before_pack: bool,
        writes: usize,
        flushes: usize,
    }

    impl std::io::Write for OrderingSink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            assert!(
                !self.pack_path.exists(),
                "live stderr write must occur BEFORE handoff pack file is created"
            );
            self.writes += 1;
            self.buf.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            assert!(
                !self.pack_path.exists(),
                "live stderr flush must occur BEFORE handoff pack file is created"
            );
            self.flushes += 1;
            self.flushed_before_pack = true;
            Ok(())
        }
    }

    // 1. Direct `run_with_port_options` with live stderr sink.
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();
    let settings = Settings::default();
    let router = build_router(&settings, &ctx, &world, ADAPTERS, FACTORIES).expect("router");
    let mut sink = OrderingSink {
        pack_path: state.join("handoff/H-0001.txt"),
        buf: Vec::new(),
        flushed_before_pack: false,
        writes: 0,
        flushes: 0,
    };

    let out = run_with_port_options(
        &default_ask_args("synthetic"),
        None,
        &ctx,
        &settings,
        &world,
        &router,
        None,
        Some(&mut sink),
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        sink.flushed_before_pack,
        "live stderr must flush before run"
    );
    assert!(sink.writes >= 1 && sink.flushes >= 1);
    let streamed = String::from_utf8(sink.buf).expect("utf8 preview");
    assert!(
        streamed.starts_with("ask: route handoff, labels owner-supplied, "),
        "streamed preview: {streamed}"
    );
    assert!(streamed.ends_with('\n'), "streamed preview must end in LF");
    assert!(
        !out.stderr.contains("ask: route "),
        "buffered outcome.stderr must not duplicate live-streamed preview: {}",
        out.stderr
    );
    assert!(state.join("handoff/H-0001.txt").is_file());

    // 2. Top-level production `fieldbook::run_with_live_stderr` entry point.
    let tmp2 = temp_copy(&corpus_mini());
    let state2 = tmp2.path().join("custom state");
    let disk = Disk::with_state(tmp2.path(), &state2);
    let mut sink2 = OrderingSink {
        pack_path: state2.join("handoff/H-0001.txt"),
        buf: Vec::new(),
        flushed_before_pack: false,
        writes: 0,
        flushes: 0,
    };
    let args = vec![
        "--state".to_owned(),
        state2.to_string_lossy().into_owned(),
        "ask".to_owned(),
        "synthetic".to_owned(),
    ];
    let cli_out = fieldbook::run_with_live_stderr(&args, &disk, &mut sink2);
    assert_eq!(cli_out.code, 0, "stderr: {}", cli_out.stderr);
    assert!(
        sink2.flushed_before_pack,
        "run_with_live_stderr must flush preview before pack write"
    );
    let streamed2 = String::from_utf8(sink2.buf).expect("utf8 preview");
    assert!(
        streamed2.starts_with("ask: route handoff, labels owner-supplied, "),
        "{streamed2}"
    );
    assert!(
        !cli_out.stderr.contains("ask: route "),
        "run_with_live_stderr must not duplicate preview in outcome.stderr: {}",
        cli_out.stderr
    );
}

#[test]
fn state_flag_is_preserved_and_quoted_in_resume_and_fallback_commands() {
    // 1. Handoff deferral with `--state` containing spaces preserves and quotes `--state`,
    //    and executing the advertised resume command targets the selected state folder.
    let tmp = temp_copy(&corpus_mini());
    let state_with_space = tmp.path().join("my state dir");
    let disk = Disk::with_state(tmp.path(), tmp.path().join(".fieldbook"));
    let state_arg = state_with_space.to_string_lossy().into_owned();

    let ask_out = fieldbook::run(
        &[
            "--state".to_owned(),
            state_arg.clone(),
            "ask".to_owned(),
            "synthetic".to_owned(),
        ],
        &disk,
    );
    assert_eq!(ask_out.code, 0, "stderr: {}", ask_out.stderr);
    assert!(
        ask_out.stdout.contains(&format!(
            "fieldbook --state '{}' ask --resume H-0001 --from FILE",
            state_arg.replace('\'', "'\\''")
        )),
        "expected quoted --state in resume command, got:\n{}",
        ask_out.stdout
    );
    assert!(state_with_space.join("handoff/H-0001.txt").is_file());
    assert!(
        !tmp.path().join(".fieldbook/handoff/H-0001.txt").exists(),
        "default state dir must remain untouched"
    );

    // Follow the advertised `--state` flag to resume H-0001 successfully.
    let good_reply = state_ask_dir().join("reply-good.txt");
    let resume_out = fieldbook::run(
        &[
            "--state".to_owned(),
            state_arg,
            "ask".to_owned(),
            "--resume".to_owned(),
            "H-0001".to_owned(),
            "--from".to_owned(),
            good_reply.to_string_lossy().into_owned(),
        ],
        &disk,
    );
    assert_eq!(
        resume_out.code, 0,
        "resuming with preserved --state must succeed: stdout={} stderr={}",
        resume_out.stdout, resume_out.stderr
    );

    // 2. Availability fallback also preserves and shell-quotes `--state` (including single quote).
    let tmp2 = temp_copy(&corpus_mini());
    let state2 = tmp2.path().join("state");
    std::fs::create_dir_all(&state2).expect("state2");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let model = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Connect))),
    );
    let router = router_with_scripted(
        tmp2.path(),
        &state2,
        &settings,
        &ctx,
        Shipped::Hours(1),
        model,
    );
    let world = AskTestWorld::new(tmp2.path(), &state2);
    let quoted_state = Path::new("/tmp/o'brien state");
    let fb_out = run_with_port_options(
        &default_ask_args("synthetic"),
        Some(quoted_state),
        &ctx,
        &settings,
        &world,
        &router,
        None,
        None,
    );
    assert_eq!(fb_out.code, 3, "stderr: {}", fb_out.stderr);
    assert!(
        fb_out
            .stdout
            .contains("fieldbook --state '/tmp/o'\\''brien state' ask --resume H-0001 --from FILE"),
        "fallback resume command must preserve and shell-quote --state:\n{}",
        fb_out.stdout
    );
}

#[test]
fn handoff_pack_and_sidecar_enforce_git_boundary_fb0415() {
    // 1. Tracked non-ignored State inside a Git checkout: `ask` refuses with FB0415 before
    //    creating H-0001.txt, H-0001.toml, or H-0001.ask.toml.
    let tmp = temp_copy(&corpus_mini());
    std::fs::create_dir_all(tmp.path().join(".git")).expect("create .git marker");
    let tracked_state = tmp.path().join("tracked-state");
    let world = AskTestWorld::new(tmp.path(), &tracked_state);
    let ctx = floor_ctx();

    let out = run_ask(&default_ask_args("synthetic"), &ctx, &world);
    assert_eq!(
        out.code, 2,
        "tracked non-ignored git state must refuse handoff with exit 2: stdout={} stderr={}",
        out.stdout, out.stderr
    );
    assert!(
        out.stderr.contains("FB0415"),
        "expected FB0415 refusal, got: {}",
        out.stderr
    );
    assert!(
        !tracked_state.join("handoff").exists(),
        "no handoff pack, ticket, or sidecar may be written under tracked Git state"
    );

    let events = read_valid_events_prefix(&tracked_state);
    assert!(
        events.iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0415,
                ..
            }
        )),
        "expected FB0415 refuse audit event, got: {events:?}"
    );

    // 2. Direct `write_ask_sidecar` call under tracked non-ignored Git state also refuses FB0415.
    let sidecar = AskSidecar {
        asked: None,
        question: "owner private question".to_owned(),
        scope: Scope::All,
        area: None,
        request_labels: LabelSet::owner_supplied(),
        provenance: Vec::new(),
    };
    let err = write_ask_sidecar(&world, HandoffId::new(1).expect("H-0001"), &sidecar)
        .expect_err("write_ask_sidecar must refuse tracked non-ignored Git state");
    assert!(
        err.to_string().contains("FB0415"),
        "expected FB0415 from write_ask_sidecar, got: {err}"
    );
    assert!(!tracked_state.join("handoff/H-0001.ask.toml").exists());

    // 3. Positive control: ignored Home `.fieldbook/` inside a Git checkout succeeds.
    std::fs::write(tmp.path().join(".gitignore"), ".fieldbook/\n").expect("write .gitignore");
    let ignored_state = tmp.path().join(".fieldbook");
    let ok_world = AskTestWorld::new(tmp.path(), &ignored_state);
    let ok_out = run_ask(&default_ask_args("synthetic"), &ctx, &ok_world);
    assert_eq!(
        ok_out.code, 0,
        "ignored Home .fieldbook/ must remain permitted: stderr={}",
        ok_out.stderr
    );
    assert!(ignored_state.join("handoff/H-0001.txt").is_file());
    assert!(ignored_state.join("handoff/H-0001.ask.toml").is_file());
}

#[test]
fn request_framing_is_budgeted_and_enforced_within_pack_budget_chars() {
    // 1. A budget equal to the standalone context_pack_for size (smaller than the actual ask@1
    //    ModelRequest + delimiters + Handoff header) must be refused instead of overshooting.
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let q = "zzzzunmatchedboundarytoken";

    let tree = fieldbook::io::read_tree(tmp.path()).expect("read tree");
    let (model, _) = load(
        &Host::new(tree, CivilDate::from_ymd(2026, 3, 1).expect("date")),
        &Options::new(false),
    );
    let eff = EffectivePolicy::floor(false);
    let Decision::Allowed(tok) = egress::check(
        &eff,
        &Dest::Handoff,
        None,
        None,
        fixed_now(),
        Shipped::Never,
    ) else {
        panic!("floor allows handoff");
    };
    let view = LabelledView::new(&model, &tok, &ReadableStores::corpus());
    let rules = view
        .tree()
        .get_bytes("corpus/ASSISTANT.md")
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");
    let standalone_pack_total = context_pack_for(
        &view,
        &Dest::Handoff,
        Some(&eff),
        q,
        &LabelSet::owner_supplied(),
        &Scope::All,
        Budget::for_question(1, rules, q),
        &Include::default(),
    )
    .request_budget()
    .total;
    let real_zero_total = exact_zero_context_total(tmp.path(), q);
    assert!(
        real_zero_total > standalone_pack_total,
        "ask@1 template and delimiters add framing overhead ({real_zero_total} > {standalone_pack_total})"
    );

    set_pack_budget_chars(tmp.path(), standalone_pack_total);
    let world = AskTestWorld::new(tmp.path(), &state);
    let ctx = floor_ctx();
    let refused = run_ask(&default_ask_args(q), &ctx, &world);
    assert_eq!(
        refused.code, 2,
        "standalone pack total below real ask@1 request size must exit 2: stderr={}",
        refused.stderr
    );
    assert!(!state.join("handoff/H-0001.txt").exists());

    // 2. With a tight budget large enough for framing + partial context on a matching query,
    //    optional context blocks trim so the delivered Handoff pack never exceeds `pack_budget_chars`.
    let tmp2 = temp_copy(&corpus_mini());
    let state2 = tmp2.path().join("state");
    let tight_budget = exact_zero_context_total(tmp2.path(), "synthetic") + 250;
    set_pack_budget_chars(tmp2.path(), tight_budget);
    let world2 = AskTestWorld::new(tmp2.path(), &state2);
    let trimmed = run_ask(&default_ask_args("synthetic"), &ctx, &world2);
    assert_eq!(
        trimmed.code, 0,
        "tight budget above framing must trim context and succeed: stderr={}",
        trimmed.stderr
    );
    let written = std::fs::read_to_string(state2.join("handoff/H-0001.txt")).expect("read pack");
    let written_scalars = written.chars().count();
    assert!(
        written_scalars <= tight_budget,
        "delivered Handoff pack ({written_scalars} scalars) must not exceed pack_budget_chars ({tight_budget})"
    );
}

#[test]
fn shared_handoff_sink_enforces_git_boundary_and_pack_budget() {
    // 1. Direct `DiskCallStore::put_pack` under tracked non-ignored Git state refuses with FB0415
    //    and writes NEITHER H-0001.txt NOR H-0001.toml.
    let tmp = temp_copy(&corpus_mini());
    std::fs::create_dir_all(tmp.path().join(".git")).expect("create .git");
    let tracked_state = tmp.path().join("tracked-state");
    let store = DiskCallStore::new(Disk::with_state(tmp.path(), &tracked_state));
    let meta = TicketMeta {
        response_schema: None,
        pack_seq: 1,
        template: "ask@1".to_owned(),
        labels: LabelSet::owner_supplied(),
        context_ids: Vec::new(),
        inputs: Vec::new(),
    };
    let git_err = store
        .put_pack(b"Labels: owner-supplied\n\nsynthetic pack\n", &meta)
        .expect_err("put_pack must enforce Git boundary FB0415");
    assert!(
        git_err.contains("FB0415"),
        "expected FB0415 from put_pack, got: {git_err}"
    );
    assert!(
        !tracked_state.join("handoff").exists(),
        "put_pack must not write H-0001.txt or H-0001.toml on FB0415 refusal"
    );
    assert!(
        read_valid_events_prefix(&tracked_state)
            .iter()
            .any(|e| matches!(
                &e.payload,
                EventPayload::Refuse {
                    code: Code::Fb0415,
                    reason,
                    dest: Some(DestKind::Handoff),
                    ..
                } if reason.as_str() == "git"
            )),
        "expected FB0415 handoff refuse audit event from shared put_pack sink"
    );

    // 2. Availability fallback (`work` endpoint fails -> Router falls back to Handoff) inside a
    //    tracked non-ignored Git checkout is blocked at `DiskCallStore::put_pack` (FB0415),
    //    writing NONE of H-0001.txt, H-0001.toml, or H-0001.ask.toml and advertising no resume.
    let tmp_fb = temp_copy(&corpus_mini());
    std::fs::create_dir_all(tmp_fb.path().join(".git")).expect("create .git");
    let tracked_fb_state = tmp_fb.path().join("tracked-fb");
    std::fs::create_dir_all(&tracked_fb_state).expect("create tracked_fb_state");
    let settings = Settings::parse(
        r#"
[model]
order = ["work", "handoff"]

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
"#,
        &rows_with_scripted(),
    )
    .expect("settings");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let fail_model = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Connect))),
    );
    let router_fb = router_with_scripted(
        tmp_fb.path(),
        &tracked_fb_state,
        &settings,
        &ctx,
        Shipped::Hours(1),
        fail_model,
    );
    let world_fb = AskTestWorld::new(tmp_fb.path(), &tracked_fb_state);
    let fb_out = run_ask_with_port(
        &default_ask_args("synthetic"),
        &ctx,
        &settings,
        &world_fb,
        &router_fb,
    );
    assert_eq!(fb_out.code, 3, "preserves endpoint error exit 3");
    assert!(
        !tracked_fb_state.join("handoff").exists(),
        "availability fallback must write no handoff artifacts under tracked Git state"
    );
    assert!(
        !fb_out.stdout.contains("--resume"),
        "refused fallback must not advertise a resume command:\n{}",
        fb_out.stdout
    );
    assert!(
        read_valid_events_prefix(&tracked_fb_state)
            .iter()
            .any(|e| matches!(
                &e.payload,
                EventPayload::Refuse {
                    code: Code::Fb0415,
                    reason,
                    dest: Some(DestKind::Handoff),
                    ..
                } if reason.as_str() == "git"
            )),
        "expected FB0415 handoff refuse event on availability fallback"
    );

    // 3. Direct `DiskCallStore::put_pack` with `with_max_pack_chars` rejects a serialized pack 1
    //    Unicode scalar over the budget (writing neither pack nor ticket) and accepts exact limit.
    let tmp_bud = temp_copy(&corpus_mini());
    let state_bud = tmp_bud.path().join("state");
    let pack_exact = "Labels: owner-supplied\n\nsynthetic é\n";
    let exact_scalars = pack_exact.chars().count();
    let store_bud = DiskCallStore::new(Disk::with_state(tmp_bud.path(), &state_bud))
        .with_max_pack_chars(Some(exact_scalars));

    let pack_over = format!("{pack_exact}é");
    let bud_err = store_bud
        .put_pack(pack_over.as_bytes(), &meta)
        .expect_err("put_pack must reject pack 1 scalar over configured budget");
    assert!(
        bud_err.contains("exceeds pack budget"),
        "expected pack budget error, got: {bud_err}"
    );
    assert!(
        !state_bud.join("handoff").exists(),
        "oversized put_pack must write neither H-0001.txt nor H-0001.toml"
    );

    let ok_ticket = store_bud
        .put_pack(pack_exact.as_bytes(), &meta)
        .expect("exact-budget pack must succeed");
    assert_eq!(ok_ticket.id.format(), "H-0001");
    assert!(state_bud.join("handoff/H-0001.txt").is_file());
    assert!(state_bud.join("handoff/H-0001.toml").is_file());

    // 4. Availability fallback whose endpoint request fits `pack_budget_chars`, while the Handoff
    //    fallback pack (with added `Labels:` header) exceeds `pack_budget_chars`, is rejected at
    //    the shared Handoff sink with zero handoff files written.
    let tmp_fb_bud = temp_copy(&corpus_mini());
    let state_fb_bud = tmp_fb_bud.path().join("state");
    std::fs::create_dir_all(&state_fb_bud).expect("state_fb_bud");
    let q_fb = "zzzzunmatchedboundarytoken";
    let handoff_zero_total = exact_zero_context_total(tmp_fb_bud.path(), q_fb);
    // Handoff pack adds `Labels: owner-supplied, public\n\n` (~30+ chars) on top of endpoint
    // `system() + prompt()`, so `handoff_zero_total - 5` fits the endpoint request while the
    // fallback Handoff pack overshoots the budget by ~5 scalars.
    let endpoint_fits_handoff_over = handoff_zero_total - 5;
    set_pack_budget_chars(tmp_fb_bud.path(), endpoint_fits_handoff_over);

    let fail_model2 = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Connect))),
    );
    let router_fb_bud = router_with_scripted_and_budget(
        tmp_fb_bud.path(),
        &state_fb_bud,
        &settings,
        &ctx,
        Shipped::Hours(1),
        fail_model2,
        Some(endpoint_fits_handoff_over),
    );
    let world_fb_bud = AskTestWorld::new(tmp_fb_bud.path(), &state_fb_bud);
    let fb_bud_out = run_ask_with_port(
        &default_ask_args(q_fb),
        &ctx,
        &settings,
        &world_fb_bud,
        &router_fb_bud,
    );
    assert_eq!(
        fb_bud_out.code, 3,
        "endpoint ran and returned availability error exit 3: stderr={}",
        fb_bud_out.stderr
    );
    assert!(
        !state_fb_bud.join("handoff").exists(),
        "oversized fallback Handoff pack must be rejected at put_pack with zero handoff files written"
    );
    assert!(
        !fb_bud_out.stdout.contains("--resume"),
        "oversized fallback pack must not advertise a resume command:\n{}",
        fb_bud_out.stdout
    );
}

#[test]
fn resumed_note_resolves_current_input_labels_from_graph() {
    let abstention_reply = format!("{}\n", fieldbook_core::strings::abstention());
    let np_id = LabelId::parse("np-0007").expect("np-0007");
    let expected_np = LabelSet::from_ids([np_id.clone(), OWNER_SUPPLIED]);
    let expected_unlabelled = LabelSet::from_ids([UNLABELLED, OWNER_SUPPLIED]);

    // 1. Create H-0001 while S-0001-v1 is public, then relabel S-0001-v1 to `np-0007` via
    //    `corpus/labels.csv`: resuming `--note` under `ask.toml` (no content store holds np-0007)
    //    must recompute input labels and refuse with FB0412.
    let tmp1 = temp_copy(&corpus_mini());
    let state1 = tmp1.path().join("state");
    let world1 = AskTestWorld::new(tmp1.path(), &state1);
    let ctx_ask = PolicyCtx::loaded(loaded_ask_policy());
    let mut q = default_ask_args("synthetic");
    q.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q, &ctx_ask, &world1).code, 0);

    std::fs::write(
        tmp1.path().join("corpus/labels.csv"),
        "seq,item_id,kind,labels,origin\n1,S-0001-v1,add,np-0007,person\n",
    )
    .expect("write labels.csv");
    let reply1 = tmp1.path().join("reply-abstain.txt");
    std::fs::write(&reply1, &abstention_reply).expect("write abstention");

    let mut r1 = resume_ask_args("H-0001", &reply1.to_string_lossy());
    r1.note = true;
    let out1 = run_ask(&r1, &ctx_ask, &world1);
    assert_eq!(
        out1.code, 1,
        "relabelled input with no holding store must refuse with FB0412: stderr={}",
        out1.stderr
    );
    assert!(out1.stderr.contains("FB0412"), "{}", out1.stderr);
    assert!(!state1.join("queue").exists());
    assert!(
        read_valid_events_prefix(&state1).iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0412,
                reason,
                verb: Some(v),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "store" && v.as_str() == "ask" && lbls.contains(&np_id)
        )),
        "expected FB0412 store refusal carrying recomputed np-0007"
    );

    // 2. When `working` holds `np-0007` (outside Git), resuming `--note` after relabelling
    //    S-0001-v1 in `corpus/labels.csv` admits the proposal with recomputed `proposal.labels`
    //    and `queue.propose` carrying `np-0007` (not stale `owner-supplied`).
    let tmp2 = temp_copy(&corpus_mini());
    let state2 = tmp2.path().join("state");
    let world2 = AskTestWorld::new(tmp2.path(), &state2);
    let working_np_policy = Policy::parse(
        &format!(
            "{ASK_POLICY_TOML}\n[[store]]\nid = \"working\"\nholds = [\"public\", \"unlabelled\", \"np-0007\"]\nreaders = 'EXAMPLE\\Fieldbook-Readers'\n"
        ),
        None,
    )
    .expect("parse working-np policy");
    let ctx_working_np = PolicyCtx::loaded(working_np_policy);
    assert_eq!(run_ask(&q, &ctx_working_np, &world2).code, 0);

    std::fs::write(
        tmp2.path().join("corpus/labels.csv"),
        "seq,item_id,kind,labels,origin\n1,S-0001-v1,add,np-0007,person\n",
    )
    .expect("write labels.csv");
    let reply2 = tmp2.path().join("reply-abstain.txt");
    std::fs::write(&reply2, &abstention_reply).expect("write abstention");

    let mut r2 = resume_ask_args("H-0001", &reply2.to_string_lossy());
    r2.note = true;
    let out2 = run_ask(&r2, &ctx_working_np, &world2);
    assert_eq!(out2.code, 0, "stderr={}", out2.stderr);

    let prop2 = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state2.join("queue/P-0001.toml")).expect("read P-0001"),
    )
    .expect("parse P-0001");
    assert_eq!(
        prop2.labels, expected_np,
        "durable proposal.labels must carry recomputed np-0007 from label graph"
    );
    let propose_ev2 = read_valid_events_prefix(&state2)
        .into_iter()
        .find_map(|e| match e.payload {
            EventPayload::QueuePropose { queue } if queue.proposal.as_str() == "P-0001" => {
                Some(queue)
            }
            _ => None,
        })
        .expect("queue.propose event for P-0001");
    assert_eq!(
        propose_ev2.labels, expected_np,
        "queue.propose audit event must carry recomputed np-0007"
    );

    // 3. Inside ignored Home `.fieldbook/` under `.git`, the same relabelling of S-0001-v1 to
    //    `np-0007` after pack creation refuses `--note` at the Git boundary (FB0415).
    let tmp3 = temp_copy(&corpus_mini());
    std::fs::create_dir_all(tmp3.path().join(".git")).expect("create .git");
    std::fs::write(tmp3.path().join(".gitignore"), "/.fieldbook/\n").expect("write .gitignore");
    let state3 = tmp3.path().join(".fieldbook");
    let world3 = AskTestWorld::new(tmp3.path(), &state3);
    assert_eq!(run_ask(&q, &ctx_working_np, &world3).code, 0);

    std::fs::write(
        tmp3.path().join("corpus/labels.csv"),
        "seq,item_id,kind,labels,origin\n1,S-0001-v1,add,np-0007,person\n",
    )
    .expect("write labels.csv");
    let reply3 = tmp3.path().join("reply-abstain.txt");
    std::fs::write(&reply3, &abstention_reply).expect("write abstention");
    let mut r3 = resume_ask_args("H-0001", &reply3.to_string_lossy());
    r3.note = true;
    let out3 = run_ask(&r3, &ctx_working_np, &world3);
    assert_eq!(out3.code, 1, "stderr={}", out3.stderr);
    assert!(out3.stderr.contains("FB0415"), "{}", out3.stderr);
    assert!(!state3.join("queue").exists());

    // 4. Unresolved provenance reference adds `unlabelled` before store admission, Git admission,
    //    and queue write.
    let tmp4 = temp_copy(&corpus_mini());
    let state4 = tmp4.path().join("state");
    let world4 = AskTestWorld::new(tmp4.path(), &state4);
    let ctx_floor = floor_ctx();
    assert_eq!(run_ask(&q, &ctx_floor, &world4).code, 0);

    let ticket_path = state4.join("handoff/H-0001.toml");
    let ticket_text = std::fs::read_to_string(&ticket_path).expect("read H-0001.toml");
    let updated_ticket =
        format!("{ticket_text}\n[[inputs]]\nstore = \"corpus\"\nid = \"S-9999-v1\"\n");
    std::fs::write(&ticket_path, updated_ticket).expect("append missing input");

    let reply4 = tmp4.path().join("reply-abstain.txt");
    std::fs::write(&reply4, &abstention_reply).expect("write abstention");
    let mut r4 = resume_ask_args("H-0001", &reply4.to_string_lossy());
    r4.note = true;

    // 4a. Under Floor A (outside Git, `working` holds `unlabelled`), proposal carries `unlabelled`.
    let out4 = run_ask(&r4, &ctx_floor, &world4);
    assert_eq!(out4.code, 0, "stderr={}", out4.stderr);
    let prop4 = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state4.join("queue/P-0001.toml")).expect("read P-0001"),
    )
    .expect("parse P-0001");
    assert_eq!(
        prop4.labels, expected_unlabelled,
        "unresolved provenance input must mark durable proposal unlabelled"
    );

    // 4b. When `working` holds `public` only (rejects `unlabelled`), unresolved provenance refuses FB0412.
    let tmp5 = temp_copy(&corpus_mini());
    let state5 = tmp5.path().join("state");
    let world5 = AskTestWorld::new(tmp5.path(), &state5);
    let working_public_only = Policy::parse(
        &format!("{ASK_POLICY_TOML}\n[[store]]\nid = \"working\"\nholds = [\"public\"]\n"),
        None,
    )
    .expect("parse working-public-only policy");
    let ctx_pub_only = PolicyCtx::loaded(working_public_only);
    assert_eq!(run_ask(&q, &ctx_pub_only, &world5).code, 0);
    let t5_path = state5.join("handoff/H-0001.toml");
    let t5_text = std::fs::read_to_string(&t5_path).expect("read H-0001.toml");
    std::fs::write(
        &t5_path,
        format!("{t5_text}\n[[inputs]]\nstore = \"corpus\"\nid = \"S-9999-v1\"\n"),
    )
    .expect("append missing input");
    let reply5 = tmp5.path().join("reply-abstain.txt");
    std::fs::write(&reply5, &abstention_reply).expect("write abstention");
    let mut r5 = resume_ask_args("H-0001", &reply5.to_string_lossy());
    r5.note = true;
    let out5 = run_ask(&r5, &ctx_pub_only, &world5);
    assert_eq!(out5.code, 1, "stderr={}", out5.stderr);
    assert!(out5.stderr.contains("FB0412"), "{}", out5.stderr);
    assert!(!state5.join("queue").exists());
}

#[test]
fn resumed_note_inherits_linked_evidence_labels_through_conflict() {
    let abstention_reply = format!("{}\n", fieldbook_core::strings::abstention());
    let np_id = LabelId::parse("np-0007").expect("np-0007");
    let expected_np = LabelSet::from_ids([np_id.clone(), OWNER_SUPPLIED]);
    let working_np_policy = Policy::parse(
        &format!(
            "{ASK_POLICY_TOML}\n[[store]]\nid = \"working\"\nholds = [\"public\", \"unlabelled\", \"np-0007\"]\nreaders = 'EXAMPLE\\Fieldbook-Readers'\n"
        ),
        None,
    )
    .expect("parse working-np policy");
    let ctx_ask = PolicyCtx::loaded(loaded_ask_policy());
    let ctx_working_np = PolicyCtx::loaded(working_np_policy);

    // Replace `[[inputs]]` in H-0001.toml so ONLY `XC-01` appears in saved provenance, isolating
    // transitive label inheritance through conflict `claim_ids` / `evidence`.
    let rewrite_ticket_to_only_conflict = |ticket_path: &Path, conflict_id: &str| {
        let raw = std::fs::read_to_string(ticket_path).expect("read H-0001.toml");
        let mut val: toml::Value = toml::from_str(&raw).expect("parse H-0001.toml");
        let tbl = val.as_table_mut().expect("ticket table");
        let mut entry = toml::Table::new();
        entry.insert("store".to_owned(), toml::Value::String("corpus".to_owned()));
        entry.insert("id".to_owned(), toml::Value::String(conflict_id.to_owned()));
        tbl.insert(
            "inputs".to_owned(),
            toml::Value::Array(vec![toml::Value::Table(entry)]),
        );
        std::fs::write(
            ticket_path,
            toml::to_string(&val).expect("serialize ticket"),
        )
        .expect("write ticket");
    };

    // 1. Conflict `XC-01` links to `CL-CMP-0001` -> `S-0001-v1`. Relabelling `S-0001-v1` to
    //    `np-0007` in `corpus/labels.csv` after pack creation causes `ask --resume --note` under
    //    `ask.toml` (no store holds `np-0007`) to refuse with FB0412.
    let tmp1 = temp_copy(&corpus_mini());
    let state1 = tmp1.path().join("state");
    let world1 = AskTestWorld::new(tmp1.path(), &state1);
    let mut q = default_ask_args("synthetic withholding check timing");
    q.scope = Some("area:cmp".to_owned());
    assert_eq!(run_ask(&q, &ctx_ask, &world1).code, 0);
    rewrite_ticket_to_only_conflict(&state1.join("handoff/H-0001.toml"), "XC-01");
    std::fs::write(
        tmp1.path().join("corpus/labels.csv"),
        "seq,item_id,kind,labels,origin\n1,S-0001-v1,add,np-0007,person\n",
    )
    .expect("write labels.csv");
    let reply1 = tmp1.path().join("reply-abstain.txt");
    std::fs::write(&reply1, &abstention_reply).expect("write abstention");
    let mut r1 = resume_ask_args("H-0001", &reply1.to_string_lossy());
    r1.note = true;
    let out1 = run_ask(&r1, &ctx_ask, &world1);
    assert_eq!(
        out1.code, 1,
        "conflict linked to relabelled evidence must refuse with FB0412: stderr={}",
        out1.stderr
    );
    assert!(out1.stderr.contains("FB0412"), "{}", out1.stderr);
    assert!(!state1.join("queue").exists());
    assert!(
        read_valid_events_prefix(&state1).iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0412,
                reason,
                verb: Some(v),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "store" && v.as_str() == "ask" && lbls.contains(&np_id)
        )),
        "expected audited FB0412 refusal carrying np-0007 inherited through XC-01"
    );

    // 2. When `working` holds `np-0007` (outside Git), the resumed proposal and `queue.propose`
    //    inherit `np-0007` through `XC-01`'s linked evidence.
    let tmp2 = temp_copy(&corpus_mini());
    let state2 = tmp2.path().join("state");
    let world2 = AskTestWorld::new(tmp2.path(), &state2);
    assert_eq!(run_ask(&q, &ctx_working_np, &world2).code, 0);
    rewrite_ticket_to_only_conflict(&state2.join("handoff/H-0001.toml"), "XC-01");
    std::fs::write(
        tmp2.path().join("corpus/labels.csv"),
        "seq,item_id,kind,labels,origin\n1,S-0001-v1,add,np-0007,person\n",
    )
    .expect("write labels.csv");
    let reply2 = tmp2.path().join("reply-abstain.txt");
    std::fs::write(&reply2, &abstention_reply).expect("write abstention");
    let mut r2 = resume_ask_args("H-0001", &reply2.to_string_lossy());
    r2.note = true;
    let out2 = run_ask(&r2, &ctx_working_np, &world2);
    assert_eq!(out2.code, 0, "stderr={}", out2.stderr);
    let prop2 = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state2.join("queue/P-0001.toml")).expect("read P-0001"),
    )
    .expect("parse P-0001");
    assert_eq!(
        prop2.labels, expected_np,
        "durable proposal.labels must inherit np-0007 through conflict XC-01"
    );
    let propose_ev2 = read_valid_events_prefix(&state2)
        .into_iter()
        .find_map(|e| match e.payload {
            EventPayload::QueuePropose { queue } if queue.proposal.as_str() == "P-0001" => {
                Some(queue)
            }
            _ => None,
        })
        .expect("queue.propose event for P-0001");
    assert_eq!(
        propose_ev2.labels, expected_np,
        "queue.propose must inherit np-0007 through conflict XC-01"
    );

    // 3. Inside ignored Home `.fieldbook/` under `.git`, direct conflict `evidence = S-0001-v1`
    //    (even with no `claim_ids`) propagates `np-0007` and triggers FB0415 Git refusal.
    let tmp3 = temp_copy(&corpus_mini());
    std::fs::create_dir_all(tmp3.path().join(".git")).expect("create .git");
    std::fs::write(tmp3.path().join(".gitignore"), "/.fieldbook/\n").expect("write .gitignore");
    let conflicts_csv = tmp3.path().join("corpus/registers/conflicts.csv");
    let mut conflicts_text = std::fs::read_to_string(&conflicts_csv).expect("read conflicts.csv");
    conflicts_text.push_str(
        "XC-02,cmp,Synthetic evidence-only conflict,Option A|Option B,,,S-0001-v1,,unresolved,,Q-001\n",
    );
    std::fs::write(&conflicts_csv, conflicts_text).expect("write conflicts.csv");
    let state3 = tmp3.path().join(".fieldbook");
    let world3 = AskTestWorld::new(tmp3.path(), &state3);
    assert_eq!(run_ask(&q, &ctx_working_np, &world3).code, 0);
    rewrite_ticket_to_only_conflict(&state3.join("handoff/H-0001.toml"), "XC-02");
    std::fs::write(
        tmp3.path().join("corpus/labels.csv"),
        "seq,item_id,kind,labels,origin\n1,S-0001-v1,add,np-0007,person\n",
    )
    .expect("write labels.csv");
    let reply3 = tmp3.path().join("reply-abstain.txt");
    std::fs::write(&reply3, &abstention_reply).expect("write abstention");
    let mut r3 = resume_ask_args("H-0001", &reply3.to_string_lossy());
    r3.note = true;
    let out3 = run_ask(&r3, &ctx_working_np, &world3);
    assert_eq!(out3.code, 1, "stderr={}", out3.stderr);
    assert!(out3.stderr.contains("FB0415"), "{}", out3.stderr);
    assert!(!state3.join("queue").exists());
}

#[test]
fn handoff_state_store_refusal_propagates_fb0412() {
    // Under `ask.toml`, Handoff allows `np-0007`, while `state` store holds only
    // `["public", "unlabelled", "owner-supplied"]`. A Handoff pack carrying `np-0007` must
    // fail with FB0412 (not FB0916), audit a `store` refusal on `dest = handoff`, and write
    // neither H-0001.txt nor H-0001.toml.
    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    let ctx = PolicyCtx::loaded(loaded_ask_policy());
    let world = AskTestWorld::new(tmp.path(), &state).with_in_memory_file(
        "corpus/pages/compliance/business-systems/cmp-np-store.md",
        np_page_markdown("cmp-np-store", "SYNTHETIC_NP_STORE_412"),
    );
    let mut q = default_ask_args("synthetic");
    q.scope = Some("area:cmp".to_owned());

    let out = run_ask(&q, &ctx, &world);
    assert_eq!(
        out.code, 2,
        "state store admission refusal on Handoff pack must exit 2: stdout={} stderr={}",
        out.stdout, out.stderr
    );
    assert!(
        out.stderr.contains("FB0412"),
        "expected FB0412 diagnostic instead of FB0916, got: {}",
        out.stderr
    );
    assert!(
        !out.stderr.contains("FB0916"),
        "must not mask FB0412 as FB0916: {}",
        out.stderr
    );
    assert!(
        !state.join("handoff").exists(),
        "no handoff files may be written on FB0412 store refusal"
    );
    let np_id = LabelId::parse("np-0007").expect("np-0007");
    assert!(
        read_valid_events_prefix(&state).iter().any(|e| matches!(
            &e.payload,
            EventPayload::Refuse {
                code: Code::Fb0412,
                reason,
                dest: Some(DestKind::Handoff),
                labels: Some(lbls),
                ..
            } if reason.as_str() == "store" && lbls.contains(&np_id)
        )),
        "expected audited FB0412 store refusal event on dest=handoff"
    );
}
