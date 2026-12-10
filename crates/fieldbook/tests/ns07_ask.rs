//! NS-07 credential-leakage, body-leakage, and retention tests for `fieldbook ask` and `ai test`
//! (`model-handoff-ask` step 13, control NS-07).

#![allow(
    clippy::err_expect,
    clippy::manual_let_else,
    clippy::needless_borrow,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "NS-07 tests inspect temporary state files, journals, Debug strings, and CLI outputs"
)]

#[path = "../../../tests/support/rng.rs"]
mod rng;
mod support;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

use fieldbook::adapters::Factory;
use fieldbook::adapters::doubles::{ScriptedModel, ScriptedPace, test_policy};
use fieldbook::adapters::model::{
    Attempt, AttemptError, Deps, Finish, KeepSettings, ModelOutcome, ModelPort, Permanent,
    PolicySnapshot, RawReply, RunBudget,
};
use fieldbook::adapters::registry::{ADAPTERS, Build, Needs, Port, Row, Sees, State};
use fieldbook::adapters::router::Router;
use fieldbook::ai_status::run_status;
use fieldbook::ask::run_with_port;
use fieldbook::cli::{AiStatusArgs, AskArgs};
use fieldbook::io::Disk;
use fieldbook::io::ai_journal::AiJournalWriter;
use fieldbook::io::call_store::DiskCallStore;
use fieldbook::io::keys::ScriptedKeys;
use fieldbook::io::net::Avail;
use fieldbook::policy::PolicyCtx;
use fieldbook::settings::Settings;
use fieldbook_core::CivilDate;
use fieldbook_core::audit::Now;
use fieldbook_core::egress::Shipped;
use fieldbook_core::labels::{LabelId, LabelSet, StoreId};
use fieldbook_core::policy::Policy;
use fieldbook_core::ports::{Caps, Limits, ModelRequest, Part, PartKind, Purpose, Template};

use support::temp_copy;
use support::world::TestWorld;

const ALPHANUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_mini() -> PathBuf {
    repo_root().join("tests/fixtures/corpus-mini")
}

fn synthetic_key() -> String {
    let mut prng = rng::Rng::new(19);
    let mut out = String::from("FBASKTEST-");
    for _ in 0..38 {
        let idx = usize::try_from(prng.next_u64() % (ALPHANUM.len() as u64)).expect("idx");
        out.push(char::from(ALPHANUM[idx]));
    }
    assert_eq!(out.len(), 48);
    out
}

fn assert_no_key_slice(label: &str, haystack: &str, key: &str) {
    let bytes = key.as_bytes();
    for win in bytes.windows(12) {
        let slice = std::str::from_utf8(win).expect("ascii key");
        assert!(
            !haystack.contains(slice),
            "NS-07 violation in {label}: 12-character slice `{slice}` of planted key appeared"
        );
    }
    assert!(
        !haystack.contains(key),
        "NS-07 violation in {label}: full planted key appeared"
    );
}

fn scan_dir_for_key(dir: &Path, key: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            scan_dir_for_key(&path, key);
        } else if path.is_file() {
            let bytes = std::fs::read(&path).expect("read state file");
            let text = String::from_utf8_lossy(&bytes);
            assert_no_key_slice(&path.display().to_string(), &text, key);
        }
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

#[expect(
    clippy::too_many_arguments,
    reason = "NS-07 test helper threads fixture paths, settings, policy, key, reply, and fault injection"
)]
fn build_endpoint_router(
    corpus_dir: &Path,
    state_dir: &Path,
    settings: &Settings,
    policy_text: &str,
    key_var: &str,
    key_val: &str,
    reply_text: &str,
    force_error: Option<AttemptError>,
) -> (Router, PolicyCtx, Arc<ScriptedKeys>) {
    let policy = Policy::parse(policy_text, None).expect("parse policy");
    let eff = test_policy(policy_text, &settings.owner());
    let policy_ctx = PolicyCtx::loaded(policy);

    let now = Now::new(CivilDate::from_ymd(2026, 3, 1).expect("date"), 43_200).expect("now");
    let snap = Arc::new(Mutex::new(PolicySnapshot {
        policy: eff.clone(),
        now,
        shipped: Shipped::Hours(1),
    }));
    let snap_ref = Arc::clone(&snap);

    let keys = Arc::new(ScriptedKeys::new().with_key(key_var, key_val));
    let world_arc: Arc<dyn fieldbook::World + Send + Sync> =
        Arc::new(TestWorld::with_state(corpus_dir, state_dir));
    let journal = Arc::new(AiJournalWriter::new(world_arc, state_dir));
    let eff_for_store = eff;
    let store = Arc::new(DiskCallStore::with_state_rule_provider(
        Disk::with_state(corpus_dir, state_dir),
        Arc::new(move || eff_for_store.store_rule(&StoreId::State)),
    ));

    let model = Arc::new(if let Some(err) = force_error {
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000)).push(Err(err))
    } else {
        ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000)).push(Ok(
            Attempt::Reply(RawReply {
                body: reply_text.to_owned(),
                tokens_in: 42,
                tokens_out: 17,
                finish: Finish::Stop,
            }),
        ))
    });

    // Store scripted model behind thread-local so the `fn(&Deps)` factory returns it cleanly.
    thread_local! {
        static NEXT_MODEL: std::cell::RefCell<Option<Arc<ScriptedModel>>> =
            const { std::cell::RefCell::new(None) };
    }
    NEXT_MODEL.with(|cell| *cell.borrow_mut() = Some(Arc::clone(&model)));
    fn scripted_factory(
        _deps: &Deps,
    ) -> Box<dyn fieldbook::adapters::model::ModelAdapter + Send + Sync> {
        NEXT_MODEL.with(|cell| {
            let m = cell.borrow_mut().take().expect("scripted model registered");
            Box::new(m) as Box<dyn fieldbook::adapters::model::ModelAdapter + Send + Sync>
        })
    }

    let mut factories = fieldbook::adapters::FACTORIES.to_vec();
    factories.push(Factory {
        id: "scripted@1",
        build: scripted_factory,
    });

    let deps = Deps {
        journal,
        keys: Arc::clone(&keys) as Arc<dyn fieldbook::io::keys::KeySource + Send + Sync>,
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

    let router = Router::from_settings(settings, &rows_with_scripted(), &factories, deps)
        .expect("router from settings");
    (router, policy_ctx, keys)
}

#[test]
fn credentials_and_bodies_stay_out_of_journal_errors_debug_and_status() {
    let key_val = synthetic_key();
    let var_name = "FIELDBOOK_TEST_ASK_KEY";
    let question_canary = "SYNTHETIC_ASK_QUESTION_BODY_CANARY_9821";
    let reply_canary = "SYNTHETIC_ASK_REPLY_BODY_CANARY_7743";
    let reply_text = format!(
        "{reply_canary} Synthetic compliance reviews occur every 30 days [@S-0001-v1, sec. 1]."
    );

    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("create state");

    let policy_text = r#"
policy_schema = 1
revision = 1

[[store]]
id = "state"
holds = ["public", "unlabelled", "owner-supplied"]

[[destination]]
kind = "model"
name = "work"
url = "https://work.example/v1"
allow = ["public", "owner-supplied"]
keep_calls_days_max = 14

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied"]

[audit]
require_fresh_export = false
"#;

    let settings_text = format!(
        r#"
[model]
order = ["work", "handoff"]
keep_calls = true
keep_days = 14

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
key_env = "{var_name}"
"#
    );
    std::fs::write(state.join("settings.toml"), &settings_text).expect("write settings");
    let rows = rows_with_scripted();
    let settings = Settings::parse(&settings_text, &rows).expect("parse settings");

    // 1. Direct gate call: verify Debug of ModelAnswer redacts reply body and key.
    let (router_direct, _ctx_direct, _keys_direct) = build_endpoint_router(
        tmp.path(),
        &state,
        &settings,
        policy_text,
        var_name,
        &key_val,
        &reply_text,
        None,
    );
    let req = ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("ask@1"),
        vec![Part::owner_typed(PartKind::Question, question_canary)],
        None,
        Limits::new(1500, 60),
    )
    .expect("req");
    let ModelOutcome::Answer(answer) = router_direct
        .run(&req, Some("work"), &|| false)
        .expect("direct answer")
    else {
        panic!("expected Answer");
    };
    let answer_debug = format!("{answer:?}");
    assert!(
        !answer_debug.contains(reply_canary),
        "ModelAnswer Debug must NEVER contain reply body: {answer_debug}"
    );
    assert_no_key_slice("ModelAnswer Debug", &answer_debug, &key_val);

    // 2. Failing call: verify ModelError Display and Debug contain neither key nor question body.
    let (router_err, _ctx_err, _keys_err) = build_endpoint_router(
        tmp.path(),
        &state,
        &settings,
        policy_text,
        var_name,
        &key_val,
        &reply_text,
        Some(AttemptError::Permanent(Permanent::Auth)),
    );
    let err = router_err
        .run(&req, Some("work"), &|| false)
        .expect_err("expected auth error");
    let err_display = format!("{err}");
    let err_debug = format!("{err:?}");
    assert!(!err_display.contains(question_canary) && !err_display.contains(reply_canary));
    assert!(!err_debug.contains(question_canary) && !err_debug.contains(reply_canary));
    assert_no_key_slice("ModelError Display", &err_display, &key_val);
    assert_no_key_slice("ModelError Debug", &err_debug, &key_val);

    // 3. Journal and ai status must contain NEITHER the key NOR any request/reply body.
    let journal_text =
        std::fs::read_to_string(state.join("audit/journal.jsonl")).expect("read journal");
    assert!(
        !journal_text.contains(question_canary) && !journal_text.contains(reply_canary),
        "journal must NEVER hold request or reply bodies: {journal_text}"
    );
    assert_no_key_slice("journal", &journal_text, &key_val);

    let world = TestWorld::with_state(tmp.path(), &state);
    let status_text = run_status(
        &AiStatusArgs { json: false },
        &_ctx_direct,
        &state,
        &world,
        &rows,
        _keys_direct.as_ref(),
        true,
    );
    let status_json = run_status(
        &AiStatusArgs { json: true },
        &_ctx_direct,
        &state,
        &world,
        &rows,
        _keys_direct.as_ref(),
        true,
    );
    for (label, text) in [
        ("ai status stdout", &status_text.stdout),
        ("ai status stderr", &status_text.stderr),
        ("ai status --json stdout", &status_json.stdout),
        ("ai status --json stderr", &status_json.stderr),
    ] {
        assert!(
            !text.contains(question_canary) && !text.contains(reply_canary),
            "{label} must NEVER hold request or reply bodies: {text}"
        );
        assert_no_key_slice(label, text, &key_val);
    }

    // 4. Permitted retention: call record C-0001.json holds the bodies under effective retention
    //    and State admission, and NEVER holds the credential key.
    let call_file = state.join("ai/calls/C-0001.json");
    assert!(
        call_file.is_file(),
        "permitted retention must write state/ai/calls/C-0001.json"
    );
    let call_text = std::fs::read_to_string(&call_file).expect("read C-0001.json");
    assert!(call_text.contains(question_canary));
    assert!(call_text.contains(reply_canary));
    assert_no_key_slice("C-0001.json", &call_text, &key_val);

    // 5. Real CLI binary with key in env: ask + ai test leave zero key slices anywhere on disk.
    let cli_tmp = temp_copy(&corpus_mini());
    let cli_state = cli_tmp.path().join("cli-state");
    let bin = env!("CARGO_BIN_EXE_fieldbook");
    for argv in [&["ask", "synthetic"][..], &["ai", "test"][..]] {
        let out = Command::new(bin)
            .current_dir(cli_tmp.path())
            .env(var_name, &key_val)
            .args(argv)
            .arg("--state")
            .arg(&cli_state)
            .output()
            .expect("spawn fieldbook");
        assert_eq!(out.status.code(), Some(0));
        assert_no_key_slice(
            "cli stdout",
            &String::from_utf8_lossy(&out.stdout),
            &key_val,
        );
        assert_no_key_slice(
            "cli stderr",
            &String::from_utf8_lossy(&out.stderr),
            &key_val,
        );
    }
    scan_dir_for_key(&state, &key_val);
    scan_dir_for_key(&cli_state, &key_val);
}

#[test]
fn refused_retention_writes_no_call_record() {
    let key_val = synthetic_key();
    let var_name = "FIELDBOOK_TEST_ASK_KEY";
    let question_canary = "SYNTHETIC_UNRETAINED_QUESTION_4412";
    let reply_canary = "SYNTHETIC_UNRETAINED_REPLY_5512";
    let reply_text = format!(
        "{reply_canary} Synthetic compliance reviews occur every 30 days [@S-0001-v1, sec. 1]."
    );

    // Case A: policy turns retention off (`keep_calls_days_max = 0`).
    let tmp_off = temp_copy(&corpus_mini());
    let state_off = tmp_off.path().join("state");
    std::fs::create_dir_all(&state_off).expect("create state");
    let policy_off = r#"
policy_schema = 1
revision = 1

[[store]]
id = "state"
holds = ["public", "unlabelled", "owner-supplied"]

[[destination]]
kind = "model"
name = "work"
url = "https://work.example/v1"
allow = ["public", "owner-supplied"]
keep_calls_days_max = 0

[audit]
require_fresh_export = false
"#;
    let settings_text = format!(
        r#"
[model]
order = ["work"]
keep_calls = true
keep_days = 14

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
key_env = "{var_name}"
"#
    );
    let settings = Settings::parse(&settings_text, &rows_with_scripted()).expect("parse settings");
    let (router, policy_ctx, _keys) = build_endpoint_router(
        tmp_off.path(),
        &state_off,
        &settings,
        policy_off,
        var_name,
        &key_val,
        &reply_text,
        None,
    );
    let world = TestWorld::with_state(tmp_off.path(), &state_off);
    let out = run_with_port(
        &AskArgs {
            question: Some(format!("synthetic {question_canary}")),
            scope: None,
            via: Some("work".to_owned()),
            note: false,
            resume: None,
            from: None,
            assistant: None,
        },
        &policy_ctx,
        &settings,
        &world,
        &router,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        !state_off.join("ai/calls").exists(),
        "when keep_calls_days_max = 0, no call record may be written"
    );
    assert!(out.stderr.contains("warning:"), "{}", out.stderr);
    scan_dir_for_key(&state_off, &key_val);

    // Case B: retention is on, but the request carries `np-0007` which `state` store does NOT hold.
    let tmp_state = temp_copy(&corpus_mini());
    let state_deny = tmp_state.path().join("state");
    std::fs::create_dir_all(&state_deny).expect("create state");
    let policy_deny_state = r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic controlled"
banner = "SYNTHETIC BANNER NP-0007"

[[store]]
id = "state"
holds = ["public", "unlabelled", "owner-supplied"]

[[destination]]
kind = "model"
name = "work"
url = "https://work.example/v1"
allow = ["public", "owner-supplied", "np-0007"]
keep_calls_days_max = 14

[audit]
require_fresh_export = false
"#;
    let settings_np = Settings::parse(
        &format!(
            r#"
[model]
order = ["work"]
keep_calls = true
keep_days = 14

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied", "np-0007"]
key_env = "{var_name}"
"#
        ),
        &rows_with_scripted(),
    )
    .expect("parse np settings");
    let (router_np, _ctx_np, _keys_np) = build_endpoint_router(
        tmp_state.path(),
        &state_deny,
        &settings_np,
        policy_deny_state,
        var_name,
        &key_val,
        &reply_text,
        None,
    );
    let np_req = ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("ask@1"),
        vec![
            Part::new(
                PartKind::Context,
                LabelSet::from_ids([LabelId::parse("np-0007").expect("np-0007")]),
                "Synthetic controlled context",
                Vec::new(),
            ),
            Part::owner_typed(PartKind::Question, question_canary),
        ],
        None,
        Limits::new(1500, 60),
    )
    .expect("np req");
    let ModelOutcome::Answer(ans) = router_np
        .run(&np_req, Some("work"), &|| false)
        .expect("call succeeds even when state store refuses retention")
    else {
        panic!("expected Answer");
    };
    assert!(
        !ans.warnings().is_empty(),
        "skipped call record must attach a warning"
    );
    assert!(
        !state_deny.join("ai/calls").exists(),
        "state store refusing np-0007 must write no call record"
    );
    scan_dir_for_key(&state_deny, &key_val);
}

#[test]
fn citation_failure_after_permitted_retained_call_keeps_ns07_and_marks_cite_failed() {
    let key_val = synthetic_key();
    let var_name = "FIELDBOOK_TEST_ASK_KEY";
    let question_text = "synthetic compliance review interval";
    let reply_canary = "SYNTHETIC_BROKEN_CITE_REPLY_CANARY_3319";
    let broken_reply = format!(
        "{reply_canary} Synthetic compliance reviews occur every 30 days [@S-0001-v1, sec. 1]. The withholding threshold is 5 percent [@CL-CMP-9999]."
    );

    let tmp = temp_copy(&corpus_mini());
    let state = tmp.path().join("state");
    std::fs::create_dir_all(&state).expect("create state");

    let policy_text = r#"
policy_schema = 1
revision = 1

[[store]]
id = "state"
holds = ["public", "unlabelled", "owner-supplied"]

[[destination]]
kind = "model"
name = "work"
url = "https://work.example/v1"
allow = ["public", "owner-supplied"]
keep_calls_days_max = 14

[audit]
require_fresh_export = false
"#;
    let settings_text = format!(
        r#"
[model]
order = ["work"]
keep_calls = true
keep_days = 14

[model.endpoint.work]
adapter = "scripted@1"
base_url = "https://work.example/v1"
model = "synthetic-model"
allow = ["public", "owner-supplied"]
key_env = "{var_name}"
"#
    );
    std::fs::write(state.join("settings.toml"), &settings_text).expect("write settings");
    let rows = rows_with_scripted();
    let settings = Settings::parse(&settings_text, &rows).expect("parse settings");

    let (router, policy_ctx, keys) = build_endpoint_router(
        tmp.path(),
        &state,
        &settings,
        policy_text,
        var_name,
        &key_val,
        &broken_reply,
        None,
    );
    let world = TestWorld::with_state(tmp.path(), &state);

    let out = run_with_port(
        &AskArgs {
            question: Some(question_text.to_owned()),
            scope: None,
            via: Some("work".to_owned()),
            note: false,
            resume: None,
            from: None,
            assistant: None,
        },
        &policy_ctx,
        &settings,
        &world,
        &router,
    );
    assert_eq!(out.code, 1, "broken citation must exit 1");
    assert!(
        out.stdout.contains("1 of 2 citations do not resolve"),
        "{}",
        out.stdout
    );

    // 1. Call record retained under permitted retention, with no key value.
    let call_file = state.join("ai/calls/C-0001.json");
    assert!(
        call_file.is_file(),
        "permitted call record must be retained"
    );
    let call_text = std::fs::read_to_string(&call_file).expect("read call file");
    assert!(call_text.contains(reply_canary));
    assert_no_key_slice("retained call file", &call_text, &key_val);

    // 2. Question row marked `cite_failed`.
    let rows_logged = fieldbook::io::asked::read_rows(&state)
        .expect("read asked.csv")
        .expect("asked rows exist");
    assert_eq!(rows_logged.len(), 1);
    assert_eq!(
        rows_logged[0].outcome,
        fieldbook_core::asked::Outcome::CiteFailed
    );

    // 3. Journal and ai status carry NEITHER key NOR reply body.
    let journal = std::fs::read_to_string(state.join("audit/journal.jsonl")).expect("journal");
    assert!(!journal.contains(reply_canary), "{journal}");
    assert!(!journal.contains(question_text), "{journal}");
    assert_no_key_slice("journal", &journal, &key_val);

    let status_out = run_status(
        &AiStatusArgs { json: true },
        &policy_ctx,
        &state,
        &world,
        &rows,
        keys.as_ref(),
        true,
    );
    assert!(!status_out.stdout.contains(reply_canary));
    assert_no_key_slice("ai status", &status_out.stdout, &key_val);
    scan_dir_for_key(&state, &key_val);
}
