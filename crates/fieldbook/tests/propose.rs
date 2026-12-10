//! Integration tests for `fieldbook add <folder> --propose` and `adapters/pipeline.rs`
//! (`review-queue` steps 4, 5, 14, 19, 20).

#![expect(
    clippy::expect_used,
    clippy::disallowed_methods,
    reason = "propose tests copy fixtures, inspect state files, and verify permissions"
)]

mod support;

use std::path::{Path, PathBuf};

use fieldbook::World;
use fieldbook::adapters::pipeline::{Outcome as PipelineOutcome, Stages, run_pipeline};
use fieldbook::cli::AddArgs;
use fieldbook_core::audit::{EventPayload, Sha256};
use fieldbook_core::authz::{Act, Authz, AuthzDecision, Scope};
use fieldbook_core::check::{self, Code, Host, Model, Options};
use fieldbook_core::extraction::{self, ExtractError, Extraction, Extractor, WorkbookRefusal};
use fieldbook_core::ids::SourceId;
use fieldbook_core::labels::LabelSet;
use fieldbook_core::pipeline::admit::CorpusAdd;
use fieldbook_core::pipeline::bm25_index::Bm25Index;
use fieldbook_core::pipeline::candidate::{Candidate, Origin, SuggestField, Vocab};
use fieldbook_core::pipeline::proposal::{
    Proposal, ProposalBody, ProposalKind, ProposalState, SourceChoice,
};
use fieldbook_core::pipeline::rules::{Rules, RulesFile};
use fieldbook_core::pipeline::suggest::{
    By, Classifier, Correlator, Link, LinkKind, RuleKind, RuleRef, StageError, Suggestion,
    Suggestions, Support,
};
use fieldbook_core::pipeline::view::CorpusView;
use fieldbook_core::policy::{FloorKind, Policy};
use fieldbook_core::ports::index::IndexPort;
use fieldbook_core::ports::{HandoffId, HandoffTicket};

use support::temp_copy;
use support::world::TestWorld;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fresh_env() -> (tempfile::TempDir, PathBuf, PathBuf, TestWorld) {
    let root = temp_copy(&repo_root().join("tests/fixtures/corpus-mini"));
    let state = root.path().join("state");
    let inbox = state.join("inbox");
    std::fs::create_dir_all(&inbox).expect("create inbox");
    std::fs::write(state.join("settings.toml"), "role = \"lead\"\n").expect("write settings");
    let world = TestWorld::with_state(root.path(), &state);
    (root, state, inbox, world)
}

fn load_model(world: &TestWorld) -> Model {
    let tree = world.read_tree().expect("read tree");
    let (model, _) = check::load(&Host::new(tree, world.today()), &Options::new(false));
    model
}

fn propose_args(dir: &Path, confirm_public: bool, json: bool) -> AddArgs {
    AddArgs {
        file: dir.to_path_buf(),
        source: None,
        metadata_only: false,
        confirm_public,
        recursive: false,
        propose: true,
        json,
    }
}

struct AllowAllAuthz;
impl Authz for AllowAllAuthz {
    fn allow(
        &self,
        _actor: &fieldbook_core::audit::Actor,
        _act: Act,
        _scope: &Scope,
    ) -> AuthzDecision {
        AuthzDecision::Allow
    }
}

struct InventedQuoteClassifier;
impl Classifier for InventedQuoteClassifier {
    fn id(&self) -> &'static str {
        "invented@1"
    }
    fn classify(&self, _candidate: &Candidate, _vocab: &Vocab) -> Result<Suggestions, StageError> {
        Ok(Suggestions {
            fields: vec![
                Suggestion {
                    field: SuggestField::Title,
                    value: "Fabricated Title That Does Not Exist".to_owned(),
                    by: By::Rules,
                    support: vec![Support::Quote {
                        page: 1,
                        quote: "This quote never appeared anywhere in the document.".to_owned(),
                    }],
                    rule: None,
                },
                Suggestion {
                    field: SuggestField::SourceKind,
                    value: "primary_law".to_owned(),
                    by: By::Rules,
                    support: vec![Support::Quote {
                        page: 1,
                        quote: "Synthetic Regulation Text".to_owned(),
                    }],
                    rule: None,
                },
            ],
            hints: Vec::new(),
        })
    }
}

struct FailingClassifier;
impl Classifier for FailingClassifier {
    fn id(&self) -> &'static str {
        "fail-classify@1"
    }
    fn classify(&self, _candidate: &Candidate, _vocab: &Vocab) -> Result<Suggestions, StageError> {
        Err(StageError::Failed(Code::Fb0910))
    }
}

struct DeferredCorrelator;
impl Correlator for DeferredCorrelator {
    fn id(&self) -> &'static str {
        "defer-correlate@1"
    }
    fn correlate(
        &self,
        _candidate: &Candidate,
        _view: &CorpusView,
        _index: &dyn IndexPort,
    ) -> Result<Vec<Link>, StageError> {
        Ok(Vec::new())
    }
}

struct RealDeferredCorrelator;
impl Correlator for RealDeferredCorrelator {
    fn id(&self) -> &'static str {
        "defer-correlate@1"
    }
    fn correlate(
        &self,
        _candidate: &Candidate,
        _view: &CorpusView,
        _index: &dyn IndexPort,
    ) -> Result<Vec<Link>, StageError> {
        Err(StageError::Deferred(HandoffTicket::new(
            HandoffId::parse("H-0042").expect("valid handoff id"),
            Sha256::digest(b"synthetic handoff pack"),
        )))
    }
}

struct VersionCorrelator(SourceId);
impl Correlator for VersionCorrelator {
    fn id(&self) -> &'static str {
        "scripted-version@1"
    }
    fn correlate(
        &self,
        _candidate: &Candidate,
        _view: &CorpusView,
        _index: &dyn IndexPort,
    ) -> Result<Vec<Link>, StageError> {
        Ok(vec![Link {
            kind: LinkKind::VersionOf,
            target: self.0.as_str().to_owned(),
            by: By::Correlator,
            support: vec![Support::Id {
                id: self.0.as_str().to_owned(),
                score: 95,
            }],
        }])
    }
}

struct EmptyCorrelator;
impl Correlator for EmptyCorrelator {
    fn id(&self) -> &'static str {
        "empty-correlate@1"
    }
    fn correlate(
        &self,
        _candidate: &Candidate,
        _view: &CorpusView,
        _index: &dyn IndexPort,
    ) -> Result<Vec<Link>, StageError> {
        Ok(Vec::new())
    }
}

struct RefusingExtractor;
impl Extractor for RefusingExtractor {
    fn id(&self) -> &'static str {
        "xlsx-sheets@1"
    }
    fn accepts(&self, ext: &str, _head: &[u8]) -> bool {
        ext.eq_ignore_ascii_case("xlsx")
    }
    fn extract(&self, _bytes: &[u8], _ext: &str) -> Result<Extraction, ExtractError> {
        Err(ExtractError::NotWorkbook(WorkbookRefusal::OldFormat))
    }
}

static REFUSING_EXTRACTOR: RefusingExtractor = RefusingExtractor;

fn select_refusing(ext: &str, head: &[u8]) -> Option<&'static dyn Extractor> {
    if ext.eq_ignore_ascii_case("xlsx") {
        Some(&REFUSING_EXTRACTOR)
    } else {
        extraction::select(ext, head)
    }
}

#[test]
fn propose_writes_one_proposal_for_each_new_file() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("alpha.txt"),
        b"Synthetic Regulation Text alpha. Made up for tests.\n",
    )
    .expect("write alpha");
    std::fs::write(
        inbox.join("beta.txt"),
        b"Synthetic Regulation Text beta. Made up for tests.\n",
    )
    .expect("write beta");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout
            .contains("proposed  P-0001  new_source  alpha.txt")
    );
    assert!(
        out.stdout
            .contains("proposed  P-0002  new_source  beta.txt")
    );
    assert!(out.stdout.contains("done: 2 proposed"));
    assert!(state.join("queue/P-0001.toml").is_file());
    assert!(state.join("queue/P-0002.toml").is_file());
}

#[test]
fn report_is_in_byte_order() {
    let (_root, _state, inbox, world) = fresh_env();
    std::fs::write(inbox.join("z-last.txt"), b"Synthetic Regulation Text Z.\n").expect("write z");
    std::fs::write(inbox.join("a-first.txt"), b"Synthetic Regulation Text A.\n").expect("write a");
    std::fs::write(inbox.join("m-mid.txt"), b"Synthetic Regulation Text M.\n").expect("write m");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let lines: Vec<&str> = out.stdout.lines().collect();
    let idx_a = lines
        .iter()
        .position(|l| l.contains("a-first.txt"))
        .expect("a");
    let idx_m = lines
        .iter()
        .position(|l| l.contains("m-mid.txt"))
        .expect("m");
    let idx_z = lines
        .iter()
        .position(|l| l.contains("z-last.txt"))
        .expect("z");
    assert!(
        idx_a < idx_m && idx_m < idx_z,
        "lines not in byte order: {lines:?}"
    );
}

#[test]
fn present_waiting_and_rejected_write_nothing() {
    let (root, state, inbox, world) = fresh_env();
    // 1. Copy an already-present original from corpus-mini into inbox.
    let existing = std::fs::read(root.path().join("corpus/sources/public/S-0001-v1.txt"))
        .expect("read S-0001-v1.txt");
    std::fs::write(inbox.join("already-present.txt"), &existing).expect("write present");
    // 2. Write a new file and propose it once so it becomes waiting.
    std::fs::write(
        inbox.join("already-waiting.txt"),
        b"Synthetic Regulation Text waiting. Made up for tests.\n",
    )
    .expect("write waiting");
    // 3. Write a file that will be rejected.
    let rej_bytes = b"Synthetic Regulation Text rejected. Made up for tests.\n";
    std::fs::write(inbox.join("already-rejected.txt"), rej_bytes).expect("write rejected");

    let first = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(first.code, 0, "first run: {}", first.stderr);
    assert!(
        first
            .stdout
            .contains("present   S-0001-v1  already-present.txt")
    );

    // Move already-rejected's proposal (P-0001, byte order: already-rejected < already-waiting) to done as rejected.
    let p1_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let mut p1 = Proposal::parse("P-0001", &p1_text).expect("parse P-0001");
    p1.state = ProposalState::Rejected;
    std::fs::create_dir_all(state.join("queue/done")).expect("create done");
    std::fs::write(state.join("queue/done/P-0001.toml"), p1.render()).expect("write done P-0001");
    std::fs::remove_file(state.join("queue/P-0001.toml")).expect("rm queue P-0001");

    let propose_events_before = fieldbook::io::journal::read_valid_events_prefix(&state)
        .iter()
        .filter(|e| matches!(e.payload, EventPayload::QueuePropose { .. }))
        .count();
    let second = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(second.code, 0, "second run: {}", second.stderr);
    assert!(
        second
            .stdout
            .contains("present   S-0001-v1  already-present.txt")
    );
    assert!(
        second
            .stdout
            .contains("rejected  P-0001  already-rejected.txt")
    );
    assert!(
        second
            .stdout
            .contains("waiting   P-0002  already-waiting.txt")
    );
    assert!(!state.join("queue/P-0003.toml").exists());
    let propose_events_after = fieldbook::io::journal::read_valid_events_prefix(&state)
        .iter()
        .filter(|e| matches!(e.payload, EventPayload::QueuePropose { .. }))
        .count();
    assert_eq!(
        propose_events_after, propose_events_before,
        "none of the three appends queue.propose"
    );
}

#[test]
fn propose_writes_no_corpus_file() {
    let (_root, _state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("new.txt"),
        b"Synthetic Regulation Text. Made up for tests.\n",
    )
    .expect("write new.txt");
    let before = world.read_tree().expect("read tree before");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert_eq!(world.read_tree().expect("read tree after"), before);
}

#[test]
fn folder_outside_the_inbox_is_a_usage_error() {
    let (root, state, inbox, world) = fresh_env();
    let outside = root.path().join("outside-folder");
    std::fs::create_dir_all(&outside).expect("create outside");
    std::fs::write(outside.join("a.txt"), b"Synthetic text.\n").expect("write a.txt");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            outside.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 2, "outside folder must exit 2");
    assert!(
        out.stderr
            .contains(&state.join("inbox").to_string_lossy().to_string()),
        "error must name inbox path: {}",
        out.stderr
    );

    // --source and --metadata-only with --propose are also exit 2.
    let with_source = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--source".to_owned(),
            "S-0001".to_owned(),
        ],
        &world,
    );
    assert_eq!(with_source.code, 2);

    let with_meta = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--metadata-only".to_owned(),
        ],
        &world,
    );
    assert_eq!(with_meta.code, 2);
}

#[test]
fn new_version_when_the_correlator_finds_one() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("update.txt"),
        b"Synthetic Regulation Text updated version. Made up for tests.\n",
    )
    .expect("write update.txt");

    let model = load_model(&world);
    let mut stages = Stages::defaults(&model);
    stages.correlator = Box::new(VersionCorrelator(
        SourceId::parse("S-0002").expect("S-0002"),
    ));

    let policy = Policy::floor(FloorKind::A);
    let out = fieldbook::propose::run_with_policy_and_authz(
        &propose_args(&inbox, true, false),
        &world,
        &policy,
        &AllowAllAuthz,
        Some(&stages),
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout
            .contains("proposed  P-0001  new_version  update.txt  (of S-0002)"),
        "stdout: {}",
        out.stdout
    );
    let text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let prop = Proposal::parse("P-0001", &text).expect("parse P-0001");
    assert_eq!(prop.kind, ProposalKind::NewVersion);
    assert_eq!(
        prop.source_choice,
        Some(SourceChoice::Existing(
            SourceId::parse("S-0002").expect("S-0002")
        ))
    );
}

#[test]
fn no_extraction_is_fb0825_and_still_a_proposal() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("scan.pdf"),
        b"%PDF-1.4\n% Synthetic placeholder PDF bytes for tests.\n",
    )
    .expect("write scan.pdf");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "FB0825 warning exits 0: {}", out.stderr);
    assert!(
        out.stdout
            .contains("proposed  P-0001  new_source  scan.pdf")
    );
    assert!(out.stdout.contains("warning   FB0825  scan.pdf"));
    let text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let prop = Proposal::parse("P-0001", &text).expect("parse P-0001");
    assert!(prop.extraction.is_none());
}

#[test]
fn plain_text_is_staged_before_the_proposal() {
    let (_root, state, inbox, world) = fresh_env();
    let bytes = b"Synthetic Regulation Text staged test. Made up for tests.\n";
    std::fs::write(inbox.join("staged.txt"), bytes).expect("write staged.txt");
    let sha = Sha256::digest(bytes);

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let staging = state.join("staging").join(sha.as_str());
    assert!(staging.join("p0001.txt").is_file());
    assert!(staging.join("extraction.toml").is_file());
    let prop_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let prop = Proposal::parse("P-0001", &prop_text).expect("parse P-0001");
    assert!(prop.extraction.is_some());
}

#[test]
fn propose_without_confirm_public_is_fb0410() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("unconfirmed.txt"),
        b"Synthetic Regulation Text unconfirmed.\n",
    )
    .expect("write unconfirmed");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 1, "without --confirm-public must exit 1");
    assert!(out.stdout.contains("refused   FB0410  unconfirmed.txt"));
    assert!(!state.join("queue/P-0001.toml").exists());
    assert!(!state.join("staging").exists());
    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    assert!(events.iter().any(|ev| matches!(
        &ev.payload,
        EventPayload::Refuse { code, reason, .. }
            if *code == Code::Fb0410 && reason.as_str() == "unlabelled"
    )));
}

#[test]
fn propose_with_confirm_public_labels_the_proposal_public() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("confirmed.txt"),
        b"Synthetic Regulation Text confirmed.\n",
    )
    .expect("write confirmed");
    let before = world.read_tree().expect("read tree before");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let prop_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let prop = Proposal::parse("P-0001", &prop_text).expect("parse P-0001");
    assert_eq!(prop.labels, LabelSet::public());
    assert_eq!(world.read_tree().expect("tree after"), before);
    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    assert_eq!(
        events
            .iter()
            .filter(|ev| matches!(ev.payload, EventPayload::QueuePropose { .. }))
            .count(),
        1
    );
}

#[test]
fn propose_with_confirm_public_is_refused_with_a_company_store() {
    let (_root, state, inbox, world) = fresh_env();
    world.set_company_store(true);
    std::fs::write(
        inbox.join("company.txt"),
        b"Synthetic Regulation Text company store.\n",
    )
    .expect("write company.txt");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 1, "company store + --confirm-public exits 1");
    assert!(out.stderr.contains("FB0822"), "stderr: {}", out.stderr);
    assert!(!state.join("queue/P-0001.toml").exists());
    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    assert!(events.iter().any(|ev| matches!(
        &ev.payload,
        EventPayload::Refuse { code, reason, .. }
            if *code == Code::Fb0822 && reason.as_str() == "label"
    )));
}

// control: AL-03
#[test]
fn invented_quote_never_reaches_the_queue() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("quoted.txt"),
        b"Synthetic Regulation Text real quote only. Made up for tests.\n",
    )
    .expect("write quoted.txt");

    let model = load_model(&world);
    let mut stages = Stages::defaults(&model);
    stages.classifier = Box::new(InventedQuoteClassifier);
    stages.correlator = Box::new(EmptyCorrelator);

    let policy = Policy::floor(FloorKind::A);
    let out = fieldbook::propose::run_with_policy_and_authz(
        &propose_args(&inbox, true, false),
        &world,
        &policy,
        &AllowAllAuthz,
        Some(&stages),
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    assert!(
        !text.contains("Fabricated Title"),
        "invented quote suggestion must be dropped before reaching queue:\n{text}"
    );
    let prop = Proposal::parse("P-0001", &text).expect("parse P-0001");
    let ProposalBody::Row(row) = &prop.body else {
        panic!("expected Row body");
    };
    assert!(!row.contains_key(&SuggestField::Title));
    assert_eq!(
        row.get(&SuggestField::SourceKind).map(|j| j.value.as_str()),
        Some("primary_law")
    );
}

#[test]
fn failed_stage_names_the_stage_and_writes_nothing() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("fail.txt"),
        b"Synthetic Regulation Text failing stage.\n",
    )
    .expect("write fail.txt");

    let model = load_model(&world);
    let mut stages = Stages::defaults(&model);
    stages.classifier = Box::new(FailingClassifier);
    stages.correlator = Box::new(DeferredCorrelator);

    let policy = Policy::floor(FloorKind::A);
    let out = fieldbook::propose::run_with_policy_and_authz(
        &propose_args(&inbox, true, false),
        &world,
        &policy,
        &AllowAllAuthz,
        Some(&stages),
    );
    assert_eq!(out.code, 1);
    assert!(out.stdout.contains("failed    FB0910  fail.txt"));
    assert!(
        out.stdout.contains("classify") || out.stderr.contains("classify"),
        "output must name the failing stage: stdout={} stderr={}",
        out.stdout,
        out.stderr
    );
    assert!(!state.join("queue/P-0001.toml").exists());
}

#[test]
fn deferred_stage_prints_the_ticket() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("defer.txt"),
        b"Synthetic Regulation Text deferred stage.\n",
    )
    .expect("write defer.txt");

    let model = load_model(&world);
    let mut stages = Stages::defaults(&model);
    stages.correlator = Box::new(RealDeferredCorrelator);

    let policy = Policy::floor(FloorKind::A);
    let out = fieldbook::propose::run_with_policy_and_authz(
        &propose_args(&inbox, true, false),
        &world,
        &policy,
        &AllowAllAuthz,
        Some(&stages),
    );
    assert_eq!(out.code, 0, "deferred is not an error: {}", out.stderr);
    assert!(out.stdout.contains("deferred  H-0042  defer.txt"));
    assert!(!state.join("queue/P-0001.toml").exists());
}

#[test]
fn each_proposal_has_one_queue_propose_event() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(inbox.join("one.txt"), b"Synthetic Regulation Text one.\n").expect("write one");
    std::fs::write(inbox.join("two.txt"), b"Synthetic Regulation Text two.\n").expect("write two");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    let proposed: Vec<String> = events
        .iter()
        .filter_map(|ev| match &ev.payload {
            EventPayload::QueuePropose { queue } => Some(queue.proposal.as_str().to_owned()),
            _ => None,
        })
        .collect();
    assert_eq!(proposed, vec!["P-0001".to_owned(), "P-0002".to_owned()]);
}

#[test]
fn unwritable_journal_exits_3_and_writes_no_proposal() {
    let (_root, state, inbox, world) = fresh_env();
    // Create an initial journal, then lock it read-only.
    let audit_dir = state.join("audit");
    std::fs::create_dir_all(&audit_dir).expect("create audit");
    let journal = audit_dir.join("journal.jsonl");
    support::state::build_state(&state, &support::state::state_mini_events());
    std::fs::write(
        inbox.join("blocked.txt"),
        b"Synthetic Regulation Text blocked.\n",
    )
    .expect("write blocked");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&journal).expect("meta").permissions();
        perms.set_mode(0o444);
        std::fs::set_permissions(&journal, perms).expect("chmod 444");
    }
    #[cfg(not(unix))]
    {
        let mut perms = std::fs::metadata(&journal).expect("meta").permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&journal, perms).expect("set readonly");
    }

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&journal).expect("meta").permissions();
        perms.set_mode(0o644);
        std::fs::set_permissions(&journal, perms).expect("restore chmod 644");
    }
    #[cfg(not(unix))]
    {
        let mut perms = std::fs::metadata(&journal).expect("meta").permissions();
        perms.set_readonly(false);
        std::fs::set_permissions(&journal, perms).expect("restore readonly");
    }

    assert_eq!(
        out.code, 3,
        "unwritable journal must exit 3: {}",
        out.stderr
    );
    assert!(
        !state.join("queue/P-0001.toml").exists(),
        "no proposal written when journal append fails"
    );
}

#[test]
fn json_report_has_version_1() {
    let (_root, state, inbox, world) = fresh_env();
    std::fs::write(
        inbox.join("doc.txt"),
        b"Synthetic Regulation Text json report.\n",
    )
    .expect("write doc.txt");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
            "--json".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&out.stdout).expect("valid json");
    assert_eq!(parsed["report_version"], 1);
    assert_eq!(parsed["verb"], "add --propose");
    assert_eq!(parsed["counts"]["proposed"], 1);
    assert_eq!(parsed["files"][0]["result"], "proposed");
    assert_eq!(parsed["files"][0]["proposal"], "P-0001");
    assert!(state.join("reports/last-add.json").is_file());
}

#[test]
fn defaults_run_the_pipeline_end_to_end() {
    let (_root, _state, _inbox, world) = fresh_env();
    let model = load_model(&world);
    let view = CorpusView::from_model(&model);
    let stages = Stages::defaults(&model);

    // Take the first open question's text directly from corpus-mini.
    let q = model
        .questions()
        .first()
        .expect("at least one open question");
    let q_text = q.value.question.clone();
    let doc_text = format!(
        "{q_text}\nSynthetic Regulation Text, issued by Synthetic Standards Board under CC0-1.0.\n"
    );
    let ext = extraction::Plain
        .extract(doc_text.as_bytes(), "txt")
        .expect("plain extract");
    let cand = Candidate {
        file: "q-answer.txt".to_owned(),
        sha256: Sha256::digest(doc_text.as_bytes()).as_str().to_owned(),
        bytes: doc_text.len() as u64,
        ext: "txt".to_owned(),
        labels: LabelSet::public(),
        extraction: Some(ext),
        origin: None,
    };

    let outcome = run_pipeline(&stages, &view, &cand).expect("run_pipeline succeeds");
    let PipelineOutcome::Proposed { mut proposal, .. } = outcome else {
        panic!("expected Proposed");
    };
    proposal.id = "P-0001".to_owned();

    let ProposalBody::Row(row) = &proposal.body else {
        panic!("expected Row body");
    };
    let purpose = row
        .get(&SuggestField::Purpose)
        .expect("purpose from Answers link");
    assert_eq!(
        purpose.value, q_text,
        "purpose must hold the question's text, not its id"
    );
    assert_eq!(purpose.by, By::Correlator);

    let rendered = proposal.render();
    let reparsed = Proposal::parse("P-0001", &rendered).expect("reparse proposal");
    assert_eq!(
        reparsed.render(),
        rendered,
        "proposal round-trips byte-identically"
    );
}

#[test]
fn rule_metadata_survives_run_pipeline() {
    let (_root, _state, _inbox, world) = fresh_env();
    let model = load_model(&world);
    let view = CorpusView::from_model(&model);
    let vocab = Vocab::from_schema();

    // Two distinct rule IDs with IDENTICAL support text targeting two distinct fields.
    let rules_toml = concat!(
        "[[rule]]\n",
        "id = \"rule-alpha-kind\"\n",
        "when = { phrase = \"Synthetic Shared Marker\" }\n",
        "set = { field = \"source_kind\", value = \"primary_law\" }\n",
        "example = \"Synthetic Shared Marker example text.\"\n",
        "expect = { field = \"source_kind\", value = \"primary_law\", quote = \"Synthetic Shared Marker\" }\n",
        "\n",
        "[[rule]]\n",
        "id = \"rule-beta-pub\"\n",
        "when = { publisher = \"Synthetic Shared Marker\" }\n",
        "set = { field = \"publisher\", value = \"Synthetic Shared Marker\" }\n",
        "example = \"Issued by Synthetic Shared Marker for tests.\"\n",
        "expect = { field = \"publisher\", value = \"Synthetic Shared Marker\", quote = \"Synthetic Shared Marker\" }\n",
    );
    let rules_file = RulesFile::parse(rules_toml, &vocab).expect("parse custom rules");

    let stages = Stages {
        extractors: extraction::select,
        classifier: Box::new(Rules::new(rules_file)),
        correlator: Box::new(EmptyCorrelator),
        index: Box::new(Bm25Index::public(&model)),
        admit: Box::new(CorpusAdd),
    };

    let body = "Synthetic Shared Marker appears verbatim in this synthetic text.\n";
    let ext = extraction::Plain
        .extract(body.as_bytes(), "txt")
        .expect("plain extract");
    let cand = Candidate {
        file: "rules-meta.txt".to_owned(),
        sha256: Sha256::digest(body.as_bytes()).as_str().to_owned(),
        bytes: body.len() as u64,
        ext: "txt".to_owned(),
        labels: LabelSet::public(),
        extraction: Some(ext),
        origin: None,
    };

    let PipelineOutcome::Proposed { mut proposal, .. } =
        run_pipeline(&stages, &view, &cand).expect("run_pipeline")
    else {
        panic!("expected Proposed");
    };
    proposal.id = "P-0001".to_owned();
    let roundtrip = Proposal::parse("P-0001", &proposal.render()).expect("reparse");
    let ProposalBody::Row(row) = &roundtrip.body else {
        panic!("expected Row body");
    };
    let sk = row.get(&SuggestField::SourceKind).expect("source_kind");
    let pub_cell = row.get(&SuggestField::Publisher).expect("publisher");
    assert_eq!(sk.because, pub_cell.because, "identical support text");
    assert_eq!(
        sk.rule,
        Some(RuleRef {
            id: "rule-alpha-kind".to_owned(),
            kind: RuleKind::Phrase
        })
    );
    assert_eq!(
        pub_cell.rule,
        Some(RuleRef {
            id: "rule-beta-pub".to_owned(),
            kind: RuleKind::Publisher
        })
    );
}

#[test]
fn reopened_text_proposal_accepts_complete_extraction() {
    let (root, state, inbox, world) = fresh_env();
    let doc = concat!(
        "Synthetic Regulation Text, part one.\n",
        "Issued by the Synthetic Standards Board under CC0-1.0.\n",
        "\n",
        "Section 1.1 General Rule\n",
        "Synthetic text clause for reopen and accept verification.\n",
    );
    std::fs::write(inbox.join("reopen.txt"), doc).expect("write reopen.txt");

    let prop_out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(prop_out.code, 0, "propose stderr: {}", prop_out.stderr);

    // Supply missing required fields via terminal accept or edit through review -> accept.
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    // Review P-0001: edit title, volatility, authority_tier if needed, then accept and confirm y.
    world.push_input_line("e");
    world.push_input_line("title");
    world.push_input_line("Synthetic Reopened Text Rule");
    world.push_input_line("e");
    world.push_input_line("authority_tier");
    world.push_input_line("A");
    world.push_input_line("e");
    world.push_input_line("volatility");
    world.push_input_line("V2");
    world.push_input_line("a");
    world.push_input_line("y");

    let review_out = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(
        review_out.code, 0,
        "review/accept failed: stdout={} stderr={}",
        review_out.stdout, review_out.stderr
    );
    assert!(
        review_out
            .stdout
            .contains("accepted  S-0004-v1  reopen.txt  (P-0001)")
    );
    assert!(state.join("queue/done/P-0001.toml").is_file());
    assert!(
        root.path()
            .join("corpus/sources/public/S-0004-v1.txt")
            .is_file()
    );
    let ext_toml = std::fs::read_to_string(
        root.path()
            .join("corpus/sources/text/S-0004-v1/extraction.toml"),
    )
    .expect("extraction.toml written");
    assert!(ext_toml.contains("method = \"plain\""));
    assert!(
        root.path()
            .join("corpus/sources/text/S-0004-v1/p0001.txt")
            .is_file()
    );
}

#[test]
fn changed_staging_is_refused_at_accept() {
    let (_root, state, inbox, world) = fresh_env();
    let doc = b"Synthetic Regulation Text, issued by Synthetic Standards Board under CC0-1.0.\n";
    std::fs::write(inbox.join("tamper.txt"), doc).expect("write tamper.txt");
    let sha = Sha256::digest(doc);

    let prop_out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(prop_out.code, 0, "propose stderr: {}", prop_out.stderr);

    // Tamper with staged page text after proposal without updating extraction.toml hash.
    std::fs::write(
        state.join("staging").join(sha.as_str()).join("p0001.txt"),
        b"Tampered staged text!\n",
    )
    .expect("tamper staging");

    let before = world.read_tree().expect("read tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");
    let accept_out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_ne!(accept_out.code, 0, "tampered staging must refuse accept");
    assert_eq!(
        world.read_tree().expect("tree unchanged"),
        before,
        "no content written when staging hash mismatches"
    );
    assert!(state.join("queue/P-0001.toml").is_file());
}

#[test]
fn fresh_csv_propose_reopen_accept_and_changed_staging_refusal() {
    let (root, state, inbox, world) = fresh_env();
    let csv_bytes = std::fs::read(repo_root().join("tests/fixtures/extract/csv-rows/original.csv"))
        .expect("read csv fixture");
    std::fs::write(inbox.join("table.csv"), &csv_bytes).expect("write table.csv");
    assert!(!state.join("staging").exists(), "staging starts empty");

    let prop_out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(prop_out.code, 0, "csv propose stderr: {}", prop_out.stderr);
    assert!(
        prop_out
            .stdout
            .contains("proposed  P-0001  new_source  table.csv")
    );

    let prop_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let prop = Proposal::parse("P-0001", &prop_text).expect("parse csv proposal");
    let ext = prop.extraction.as_ref().expect("csv extraction selected");
    assert_eq!(ext.adapter, "csv-rows@1");
    assert_eq!(ext.method, "csv-rows");

    // 1. Tampered staging copy refuses before content writes.
    let sha = Sha256::digest(&csv_bytes);
    let staging_p1 = state.join("staging").join(sha.as_str()).join("p0001.txt");
    let orig_p1 = std::fs::read(&staging_p1).expect("read staged p0001.txt");
    std::fs::write(&staging_p1, b"corrupted csv window\n").expect("corrupt csv staging");
    let before = world.read_tree().expect("tree before tamper");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    let bad = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_ne!(bad.code, 0, "tampered csv staging must refuse");
    assert_eq!(world.read_tree().expect("tree after tamper"), before);

    // 2. Restore staging and accept through review with required metadata; verify extraction.toml + locators.
    std::fs::write(&staging_p1, &orig_p1).expect("restore staged p0001.txt");
    world.push_input_line("e");
    world.push_input_line("title");
    world.push_input_line("Synthetic CSV Table");
    world.push_input_line("e");
    world.push_input_line("publisher");
    world.push_input_line("Synthetic Standards Board");
    world.push_input_line("e");
    world.push_input_line("source_kind");
    world.push_input_line("primary_law");
    world.push_input_line("e");
    world.push_input_line("authority_tier");
    world.push_input_line("A");
    world.push_input_line("e");
    world.push_input_line("licence");
    world.push_input_line("Synthetic CC0-1.0");
    world.push_input_line("e");
    world.push_input_line("volatility");
    world.push_input_line("V2");
    world.push_input_line("a");
    world.push_input_line("y");

    let ok = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(
        ok.code, 0,
        "csv accept stderr: {} stdout: {}",
        ok.stderr, ok.stdout
    );
    let written_ext = std::fs::read_to_string(
        root.path()
            .join("corpus/sources/text/S-0004-v1/extraction.toml"),
    )
    .expect("read csv extraction.toml");
    assert!(written_ext.contains("method = \"csv-rows\""));
    assert!(written_ext.contains("unit = \"window\""));
    assert!(written_ext.contains("rows = "));
}

#[test]
fn fresh_xlsx_propose_reopen_accept_and_changed_staging_refusal() {
    let (root, state, inbox, world) = fresh_env();
    let xlsx_bytes =
        std::fs::read(repo_root().join("tests/fixtures/extract/xlsx-sheets/original.xlsx"))
            .expect("read xlsx fixture");
    std::fs::write(inbox.join("workbook.xlsx"), &xlsx_bytes).expect("write workbook.xlsx");
    assert!(!state.join("staging").exists(), "staging starts empty");

    let prop_out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(prop_out.code, 0, "xlsx propose stderr: {}", prop_out.stderr);
    assert!(
        prop_out
            .stdout
            .contains("proposed  P-0001  new_source  workbook.xlsx")
    );

    let prop_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let prop = Proposal::parse("P-0001", &prop_text).expect("parse xlsx proposal");
    let ext = prop.extraction.as_ref().expect("xlsx extraction selected");
    assert_eq!(ext.adapter, "xlsx-sheets@1");
    assert_eq!(ext.method, "xlsx-sheets");

    // 1. Tampered staging refuses before content writes.
    let sha = Sha256::digest(&xlsx_bytes);
    let staging_p1 = state.join("staging").join(sha.as_str()).join("p0001.txt");
    let orig_p1 = std::fs::read(&staging_p1).expect("read staged xlsx p0001.txt");
    std::fs::write(&staging_p1, b"corrupted xlsx window\n").expect("corrupt xlsx staging");
    let before = world.read_tree().expect("tree before tamper");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    let bad = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_ne!(bad.code, 0, "tampered xlsx staging must refuse");
    assert_eq!(world.read_tree().expect("tree after tamper"), before);

    // 2. Restore staging and accept; verify workbook metadata (`sheets`, `values = "cached"`, etc.) persists.
    std::fs::write(&staging_p1, &orig_p1).expect("restore staged xlsx p0001.txt");
    world.push_input_line("e");
    world.push_input_line("title");
    world.push_input_line("Synthetic Workbook Source");
    world.push_input_line("e");
    world.push_input_line("publisher");
    world.push_input_line("Synthetic Standards Board");
    world.push_input_line("e");
    world.push_input_line("source_kind");
    world.push_input_line("primary_law");
    world.push_input_line("e");
    world.push_input_line("authority_tier");
    world.push_input_line("A");
    world.push_input_line("e");
    world.push_input_line("licence");
    world.push_input_line("Synthetic CC0-1.0");
    world.push_input_line("e");
    world.push_input_line("volatility");
    world.push_input_line("V2");
    world.push_input_line("a");
    world.push_input_line("y");

    let ok = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(
        ok.code, 0,
        "xlsx accept stderr: {} stdout: {}",
        ok.stderr, ok.stdout
    );
    let written_ext = std::fs::read_to_string(
        root.path()
            .join("corpus/sources/text/S-0004-v1/extraction.toml"),
    )
    .expect("read xlsx extraction.toml");
    assert!(written_ext.contains("method = \"xlsx-sheets\""));
    assert!(written_ext.contains("unit = \"window\""));
    assert!(written_ext.contains("values = \"cached\""));
    assert!(written_ext.contains("[sheets.\"Rates\"]"));
}

#[test]
fn selected_extractor_typed_refusal_and_malformed_staging() {
    let (_root, state, inbox, world) = fresh_env();
    // 1. Typed refusal from selected extractor: records adapter + cause in report & JSON, exits 1, no proposal.
    let xlsx_bytes =
        std::fs::read(repo_root().join("tests/fixtures/extract/xlsx-sheets/original.xlsx"))
            .expect("read xlsx");
    std::fs::write(inbox.join("encrypted.xlsx"), &xlsx_bytes).expect("write encrypted.xlsx");

    let model = load_model(&world);
    let mut stages = Stages::defaults(&model);
    stages.extractors = select_refusing;

    let policy = Policy::floor(FloorKind::A);
    let out = fieldbook::propose::run_with_policy_and_authz(
        &propose_args(&inbox, true, true),
        &world,
        &policy,
        &AllowAllAuthz,
        Some(&stages),
    );
    assert_eq!(out.code, 1, "typed extractor refusal must exit 1");
    let json: serde_json::Value = serde_json::from_str(&out.stdout).expect("valid json");
    assert_eq!(json["files"][0]["result"], "refused");
    assert_eq!(json["files"][0]["adapter"], "xlsx-sheets@1");
    assert_eq!(json["files"][0]["cause"], "not_workbook:old_format");
    assert!(!state.join("queue/P-0001.toml").exists());

    // 2. Malformed declared staging NEVER silently falls back to live extraction.
    let text_bytes = b"Synthetic Regulation Text with malformed staging.\n";
    let sha = Sha256::digest(text_bytes);
    std::fs::remove_file(inbox.join("encrypted.xlsx")).expect("rm encrypted.xlsx");
    std::fs::write(inbox.join("malformed.txt"), text_bytes).expect("write malformed.txt");
    let bad_stage = state.join("staging").join(sha.as_str());
    std::fs::create_dir_all(&bad_stage).expect("create bad staging");
    std::fs::write(bad_stage.join("extraction.toml"), b"not valid toml ===\n")
        .expect("write bad extraction.toml");

    let bad_out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
            "--json".to_owned(),
        ],
        &world,
    );
    assert_eq!(
        bad_out.code, 1,
        "malformed staging must refuse, never silently fall back"
    );
    let bad_json: serde_json::Value = serde_json::from_str(&bad_out.stdout).expect("valid json");
    assert_eq!(bad_json["files"][0]["result"], "refused");
    assert_eq!(bad_json["files"][0]["adapter"], "staged@1");
    assert!(!state.join("queue/P-0001.toml").exists());

    // 3. Verify origin provenance survives run_pipeline cleanly.
    let ext = extraction::Plain
        .extract(text_bytes, "txt")
        .expect("plain extract");
    let cand = Candidate {
        file: "origin.txt".to_owned(),
        sha256: sha.as_str().to_owned(),
        bytes: text_bytes.len() as u64,
        ext: "txt".to_owned(),
        labels: LabelSet::public(),
        extraction: Some(ext),
        origin: Some(Origin {
            system: "sys".to_owned(),
            stream: "strm".to_owned(),
            key: "k1".to_owned(),
            as_of: fieldbook_core::date::PartialDate::parse("2026-02-01").expect("as_of"),
            retrieved: fieldbook_core::CivilDate::from_ymd(2026, 3, 1).expect("date"),
            base: None,
            series: None,
            workbook: false,
        }),
    };
    let view = CorpusView::from_model(&model);
    let default_stages = Stages::defaults(&model);
    let PipelineOutcome::Proposed { proposal, .. } =
        run_pipeline(&default_stages, &view, &cand).expect("run_pipeline with origin")
    else {
        panic!("expected Proposed");
    };
    assert!(proposal.origin.is_some());
}

#[test]
fn staged_extraction_marking_banner_is_refused_by_propose() {
    // 1. Binary/compressed candidate whose raw bytes carry no marking text, paired with a
    //    verified staged@1 extraction containing a built-in marking banner -> refused with FB0400,
    //    NO `labels = ["public"]` proposal written!
    let (_root, state, inbox, world) = fresh_env();
    let pdf_bytes = b"%PDF-1.4\n% Synthetic opaque binary payload without markings.\n";
    let sha = Sha256::digest(pdf_bytes);
    std::fs::write(inbox.join("scanned-banner.pdf"), pdf_bytes).expect("write pdf");

    let staged_text = "CONTROLLED UNCLASSIFIED INFORMATION\nSynthetic staged text for tests.\n";
    let staged_ext = extraction::Extraction {
        method: extraction::methods::SUPPLIED,
        pages: vec![extraction::PageText {
            number: 1,
            text: staged_text.to_owned(),
        }],
        table: None,
    };
    let rec = extraction::build_record(
        &staged_ext,
        "supplied",
        "1",
        sha.as_str(),
        &std::collections::BTreeMap::new(),
    );
    let stage_dir = state.join("staging").join(sha.as_str());
    std::fs::create_dir_all(&stage_dir).expect("create staging dir");
    std::fs::write(stage_dir.join("p0001.txt"), staged_text.as_bytes()).expect("write p0001.txt");
    std::fs::write(stage_dir.join("extraction.toml"), rec.render().as_bytes())
        .expect("write extraction.toml");

    let out = fieldbook::run(
        &[
            "add".to_owned(),
            inbox.to_string_lossy().into_owned(),
            "--propose".to_owned(),
            "--confirm-public".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 1, "marked staged@1 extraction must exit 1");
    assert!(
        out.stdout.contains("refused   FB0400  scanned-banner.pdf"),
        "expected FB0400 refusal, got stdout={} stderr={}",
        out.stdout,
        out.stderr
    );
    assert!(
        !state.join("queue/P-0001.toml").exists(),
        "marked staged@1 candidate must never write a proposal"
    );
    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    assert!(
        events.iter().any(|ev| matches!(
            &ev.payload,
            EventPayload::Refuse { code, .. } if *code == Code::Fb0400
        )),
        "expected FB0400 refuse event in journal"
    );

    // 2. Policy [[marking]] rule matching staged@1 text maps to non-public `np-0007` ->
    //    refused with FB0410 under public Corpus and writes no proposal!
    let (_root2, state2, inbox2, world2) = fresh_env();
    let pdf_bytes2 = b"%PDF-1.4\n% Synthetic opaque binary payload two.\n";
    let sha2 = Sha256::digest(pdf_bytes2);
    std::fs::write(inbox2.join("policy-marked.pdf"), pdf_bytes2).expect("write pdf2");

    let staged_text2 = "SYNTHETIC RESTRICTED CLAUSE\nSynthetic staged text two.\n";
    let staged_ext2 = extraction::Extraction {
        method: extraction::methods::SUPPLIED,
        pages: vec![extraction::PageText {
            number: 1,
            text: staged_text2.to_owned(),
        }],
        table: None,
    };
    let rec2 = extraction::build_record(
        &staged_ext2,
        "supplied",
        "1",
        sha2.as_str(),
        &std::collections::BTreeMap::new(),
    );
    let stage_dir2 = state2.join("staging").join(sha2.as_str());
    std::fs::create_dir_all(&stage_dir2).expect("create staging dir 2");
    std::fs::write(stage_dir2.join("p0001.txt"), staged_text2.as_bytes())
        .expect("write p0001.txt 2");
    std::fs::write(stage_dir2.join("extraction.toml"), rec2.render().as_bytes())
        .expect("write extraction.toml 2");

    let policy_toml = r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic restricted label"
banner = "NP-0007"
restricted = true

[[marking]]
match = "SYNTHETIC RESTRICTED CLAUSE"
labels = ["np-0007"]
"#;
    let policy = Policy::parse(policy_toml, None).expect("parse marking policy");
    let out2 = fieldbook::propose::run_with_policy_and_authz(
        &propose_args(&inbox2, true, false),
        &world2,
        &policy,
        &AllowAllAuthz,
        None,
    );
    assert_eq!(
        out2.code, 1,
        "policy-marked staged@1 extraction must exit 1"
    );
    assert!(
        out2.stdout.contains("refused   FB0410  policy-marked.pdf"),
        "expected FB0410 refusal, got stdout={} stderr={}",
        out2.stdout,
        out2.stderr
    );
    assert!(
        !state2.join("queue/P-0001.toml").exists(),
        "policy-marked staged@1 candidate must never write a proposal"
    );
}
