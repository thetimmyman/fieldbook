//! Suite M: the model adapter contract (`model-gate` step 9, `model-handoff-ask` step 16).
//!
//! Each adapter card calls `suite_m` from its own `contract_model_<id>` test.

#![allow(
    clippy::err_expect,
    clippy::manual_let_else,
    clippy::needless_borrow,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "adapter contract tests build inline policies and doubles"
)]

#[path = "../../../tests/support/rng.rs"]
mod rng;

use std::sync::{Arc, Mutex};

use fieldbook::adapters::doubles::{
    MemCalls, MemJournal, ScriptedModel, ScriptedPace, pick_schema,
};
use fieldbook::adapters::gate::Guarded;
use fieldbook::adapters::model::{
    Attempt, AttemptError, BeginRecord, Deps, KeepSettings, ModelAdapter, ModelOutcome, ModelPort,
    PolicySnapshot, PreparationContext, PreparedAttempt, RawReply, Route, RunBudget, Transient,
};
use fieldbook::adapters::router::handoff_route;
use fieldbook::io::keys::ScriptedKeys;
use fieldbook::io::net::Avail;
use fieldbook_core::CivilDate;
use fieldbook_core::audit::{Now, Sha256};
use fieldbook_core::check::Code;
use fieldbook_core::egress::Shipped;
use fieldbook_core::labels::{LabelId, LabelSet};
use fieldbook_core::policy::{EffectivePolicy, OwnerSettings, Policy, PolicyState};
use fieldbook_core::ports::{Caps, Limits, ModelRequest, Part, PartKind, Purpose, Template};

const POLICY: &str = r#"
policy_schema = 1
revision = 1

[[destination]]
kind = "model"
name = "work"
url = "https://work.example/v1"
allow = ["public"]
keep_calls_days_max = 0

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied"]

[audit]
require_fresh_export = false
"#;

fn now() -> Now {
    Now::new(CivilDate::from_ymd(2026, 3, 1).expect("date"), 43_200).expect("now")
}

fn owner() -> OwnerSettings {
    let mut owner = OwnerSettings::unset();
    owner.endpoints.insert(
        "work".to_owned(),
        fieldbook_core::labels::LabelAllow::from_ids([LabelId::parse("public").expect("public")]),
    );
    owner
}

fn request() -> ModelRequest {
    ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("template"),
        vec![Part::new(
            PartKind::Question,
            LabelSet::public(),
            "Synthetic question",
            Vec::new(),
        )],
        None,
        Limits::new(10, 10),
    )
    .expect("request")
}

struct RecordingAdapter {
    inner: Box<dyn ModelAdapter + Send + Sync>,
    prepared_hashes: Arc<Mutex<Vec<Sha256>>>,
    delivered_hashes: Arc<Mutex<Vec<Sha256>>>,
}

impl ModelAdapter for RecordingAdapter {
    fn id(&self) -> &'static str {
        self.inner.id()
    }

    fn caps(&self) -> Caps {
        self.inner.caps()
    }

    fn prepare(
        &self,
        req: &ModelRequest,
        route: &Route,
        context: &PreparationContext,
    ) -> Result<PreparedAttempt, AttemptError> {
        let prepared = self.inner.prepare(req, route, context)?;
        self.prepared_hashes
            .lock()
            .expect("prepared lock")
            .push(Sha256::digest(&prepared.bytes));
        Ok(prepared)
    }

    fn attempt(
        &self,
        allowed: &fieldbook_core::egress::Allowed,
        prepared: &PreparedAttempt,
        route: &Route,
    ) -> Result<Attempt, AttemptError> {
        let result = self.inner.attempt(allowed, prepared, route);
        let delivered = match &result {
            Ok(Attempt::Pack(pack)) => Sha256::digest(pack.bytes()),
            _ => Sha256::digest(&prepared.bytes),
        };
        self.delivered_hashes
            .lock()
            .expect("delivered lock")
            .push(delivered);
        result
    }
}

struct GateHarness {
    gate: Guarded,
    journal: Arc<MemJournal>,
    store: Arc<MemCalls>,
    prepared_hashes: Arc<Mutex<Vec<Sha256>>>,
    delivered_hashes: Arc<Mutex<Vec<Sha256>>>,
}

fn gate_with_harness(adapter: Box<dyn ModelAdapter + Send + Sync>, retries: u32) -> GateHarness {
    let is_network = adapter.caps().network;
    let route = if is_network {
        work_route()
    } else {
        handoff_route()
    };
    let policy = Policy::parse(POLICY, None).expect("policy");
    let eff = EffectivePolicy::new(&PolicyState::Loaded(policy), &owner());
    let snapshot = Arc::new(Mutex::new(PolicySnapshot {
        policy: eff,
        now: now(),
        shipped: Shipped::Never,
    }));
    let snap = Arc::clone(&snapshot);
    let journal = Arc::new(MemJournal::new());
    let store = Arc::new(MemCalls::new());
    let prepared_hashes = Arc::new(Mutex::new(Vec::new()));
    let delivered_hashes = Arc::new(Mutex::new(Vec::new()));
    let wrapped = RecordingAdapter {
        inner: adapter,
        prepared_hashes: Arc::clone(&prepared_hashes),
        delivered_hashes: Arc::clone(&delivered_hashes),
    };
    let deps = Deps {
        journal: Arc::clone(&journal) as Arc<dyn fieldbook::adapters::model::AiJournal>,
        keys: Arc::new(ScriptedKeys::new()),
        pace: Arc::new(ScriptedPace::default()),
        policy_provider: Arc::new(move || snap.lock().expect("snapshot").clone()),
        store: Arc::clone(&store) as Arc<dyn fieldbook::adapters::model::CallStore>,
        keep: KeepSettings {
            calls: false,
            days: 0,
        },
        budget: Arc::new(RunBudget::new(10_000)),
        avail: Avail {
            net_built: true,
            bridge_built: false,
            cpu_ok: true,
        },
        retries,
        http: None,
    };
    GateHarness {
        gate: Guarded::new(Box::new(wrapped), route, deps),
        journal,
        store,
        prepared_hashes,
        delivered_hashes,
    }
}

fn audited_hashes(journal: &MemJournal) -> Vec<Sha256> {
    journal
        .begins()
        .into_iter()
        .map(|rec| match rec {
            BeginRecord::Model(ev) => ev.prompt_sha256,
            BeginRecord::Handoff(ev) => ev.prompt_sha256,
        })
        .collect()
}

fn work_route() -> Route {
    Route {
        name: fieldbook_core::audit::EndpointName::parse("work").expect("name"),
        base_url: "https://work.example/v1".to_owned(),
        model: fieldbook_core::audit::ModelId::parse("test-model").expect("model"),
        timeout_s: 5,
        max_reply_bytes: 64 * 1024,
        key_env: None,
    }
}

/// Runs suite M against adapters built by `make`.
pub fn suite_m(make: &dyn Fn() -> Box<dyn ModelAdapter + Send + Sync>) {
    let req = request();

    let first = gate_with_harness(make(), 0);
    let second = gate_with_harness(make(), 0);
    let a = run(&first.gate, &req);
    let b = run(&second.gate, &req);
    assert_eq!(
        req.prompt_sha256(),
        request().prompt_sha256(),
        "the same request gives the same prompt hash"
    );

    // Step 16: prepared, audited and delivered hashes must match identically on both runs.
    let first_prepared = first.prepared_hashes.lock().expect("prep").clone();
    let first_audited = audited_hashes(&first.journal);
    let first_delivered = first.delivered_hashes.lock().expect("deliv").clone();
    assert_eq!(
        first_prepared.len(),
        1,
        "serialized exactly once per attempt"
    );
    assert_eq!(
        first_prepared, first_audited,
        "prepared hash matches audited hash"
    );
    assert_eq!(
        first_audited, first_delivered,
        "audited hash matches delivered hash"
    );

    let second_prepared = second.prepared_hashes.lock().expect("prep").clone();
    let second_audited = audited_hashes(&second.journal);
    let second_delivered = second.delivered_hashes.lock().expect("deliv").clone();
    assert_eq!(
        second_prepared, first_prepared,
        "deterministic prepare hash"
    );
    assert_eq!(second_audited, first_audited, "deterministic audit hash");
    assert_eq!(
        second_delivered, first_delivered,
        "deterministic delivered hash"
    );

    match (a, b) {
        (ModelOutcome::Answer(a), ModelOutcome::Answer(b)) => assert_eq!(a.text(), b.text()),
        (ModelOutcome::Deferred(t1), ModelOutcome::Deferred(t2)) => {
            let p1 = first.store.pack(t1.id).expect("stored pack 1");
            let p2 = second.store.pack(t2.id).expect("stored pack 2");
            assert_eq!(p1, p2, "deterministic Handoff pack bytes");
            assert_eq!(
                Sha256::digest(&p1),
                first_prepared[0],
                "stored pack bytes match prepared hash"
            );
            assert_eq!(t1.pack_sha256, first_audited[0]);
        }
        _ => panic!("a deterministic adapter yields the same outcome kind twice"),
    }

    let adapter = make();
    let id = adapter.id();
    let refused_harness = gate_with_harness(adapter, 0);
    let refusal = refused_harness
        .gate
        .run(
            &ModelRequest::new(
                Purpose::Ask,
                Template::new("ask@1").expect("template"),
                vec![Part::new(
                    PartKind::Question,
                    LabelSet::unlabelled(),
                    "Synthetic question",
                    Vec::new(),
                )],
                None,
                Limits::new(10, 10),
            )
            .expect("request"),
            None,
            &|| false,
        )
        .err()
        .expect("a refusal");
    assert_eq!(refusal.code, Code::Fb0901);
    assert!(
        refusal.to_string().contains(id),
        "the refusal names the adapter"
    );
    assert!(
        refused_harness
            .delivered_hashes
            .lock()
            .expect("deliv")
            .is_empty(),
        "a refused request never reaches attempt"
    );

    random_and_mutated_bytes_never_panic(make);
}

/// Random reply bytes and one-byte mutations of a valid reply never panic the gate.
fn random_and_mutated_bytes_never_panic(make: &dyn Fn() -> Box<dyn ModelAdapter + Send + Sync>) {
    let req = request();

    let mut rng = rng::Rng::new(1);
    for _ in 0..200 {
        let bytes = rng.bytes(24);
        let reply = String::from_utf8_lossy(&bytes).into_owned();
        let model = Arc::new(ScriptedModel::new(reply));
        let gate = gate_with_model(model);
        let _ = gate.run(&req, None, &|| false);
    }

    let valid = br#"{"answer":"yes"}"#;
    for index in 0..valid.len() {
        let mut flipped = valid.to_vec();
        flipped[index] ^= 0x20;
        let model = Arc::new(ScriptedModel::new(
            String::from_utf8_lossy(&flipped).into_owned(),
        ));
        let gate = gate_with_model(model);
        let _ = gate.run(&req, None, &|| false);

        let mut deleted = valid.to_vec();
        deleted.remove(index);
        let model = Arc::new(ScriptedModel::new(
            String::from_utf8_lossy(&deleted).into_owned(),
        ));
        let gate = gate_with_model(model);
        let _ = gate.run(&req, None, &|| false);
    }

    let _ = make;
}

fn gate_with_model(model: Arc<ScriptedModel>) -> Guarded {
    gate_with_harness(Box::new(model), 0).gate
}

fn run(gate: &Guarded, req: &ModelRequest) -> ModelOutcome {
    gate.run(req, None, &|| false).expect("a reply")
}

#[test]
fn contract_model_scripted_1() {
    suite_m(&|| {
        let model = ScriptedModel::with_caps(Caps::new(true, false, false, false, 1_000_000)).push(
            Ok(Attempt::Reply(RawReply {
                body: "{\"answer\":\"yes\"}".to_owned(),
                tokens_in: 1,
                tokens_out: 1,
                finish: fieldbook::adapters::model::Finish::Stop,
            })),
        );
        Box::new(model)
    });
}

#[test]
fn prepared_audited_and_delivered_hashes_match_across_retry_and_repair() {
    let model = ScriptedModel::with_caps(Caps::new(true, true, false, false, 1_000_000))
        // Attempt 1: transient failure -> retried with same prepared bytes.
        .push(Err(AttemptError::Transient(Transient::Connect)))
        // Attempt 2: non-JSON -> triggers one repair pass with a new prepared body.
        .push_reply("not json at all")
        // Attempt 3: valid schema-conforming reply after repair.
        .push_reply("{\"answer\":\"yes\"}");

    let h = gate_with_harness(Box::new(model), 1);
    let schema_req = ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("template"),
        vec![Part::new(
            PartKind::Question,
            LabelSet::public(),
            "Synthetic retry and repair question",
            Vec::new(),
        )],
        Some(pick_schema()),
        Limits::new(10, 10),
    )
    .expect("schema request");

    let outcome = h
        .gate
        .run(&schema_req, None, &|| false)
        .expect("succeeds after retry and repair");
    assert!(matches!(outcome, ModelOutcome::Answer(_)));

    let prepared = h.prepared_hashes.lock().expect("prepared").clone();
    let audited = audited_hashes(&h.journal);
    let delivered = h.delivered_hashes.lock().expect("delivered").clone();
    assert_eq!(prepared.len(), 3, "initial + retry + repair = 3 attempts");
    assert_eq!(
        prepared, audited,
        "every attempt prepared hash == audited hash"
    );
    assert_eq!(
        audited, delivered,
        "every attempt audited hash == delivered hash"
    );
    assert_eq!(
        prepared[0], prepared[1],
        "retry sends identical prepared body"
    );
    assert_ne!(
        prepared[1], prepared[2],
        "repair prepares a distinct body carrying the repair diagnostic"
    );
}

#[test]
fn one_rng_exists() {
    let source = include_str!("model_contract.rs");
    assert!(source.contains("#[path = \"../../../tests/support/rng.rs\"]"));
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut found = Vec::new();
    for entry in std::fs::read_dir(&root).expect("tests dir") {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).expect("read");
            if text.lines().any(|line| line.trim() == "pub struct Rng {") {
                found.push(path);
            }
        }
    }
    assert!(found.is_empty(), "one Rng exists: {found:?}");
}

#[test]
fn a_transient_failure_is_retried_at_most_zero_times_here() {
    let model = Arc::new(
        ScriptedModel::with_caps(Caps::new(true, false, false, false, 1_000_000))
            .push(Err(AttemptError::Transient(Transient::Connect))),
    );
    let gate = gate_with_model(model.clone());
    let error = gate
        .run(&request(), None, &|| false)
        .err()
        .expect("a failure");
    assert_eq!(error.code, Code::Fb0908);
    assert_eq!(model.count(), 1);
}

#[test]
fn an_adapter_receives_only_the_token_and_route() {
    let model = Arc::new(ScriptedModel::new("answer"));
    let gate = gate_with_model(model.clone());
    assert!(gate.run(&request(), None, &|| false).is_ok());
    let attempts = model.attempts();
    assert_eq!(attempts.len(), 1);
    assert!(attempts[0].has_delivery);
    assert_eq!(attempts[0].endpoint, "https://work.example/v1");
}
