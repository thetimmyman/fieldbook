//! Contract tests for `handoff@1` (`model-handoff-ask` steps 3, 16, 21).

#![allow(
    clippy::err_expect,
    clippy::manual_let_else,
    clippy::needless_borrow,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "contract tests read fixture files and drive the gate with doubles"
)]

#[path = "model_contract.rs"]
mod model_contract;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use fieldbook::adapters::FACTORIES;
use fieldbook::adapters::doubles::{MemCalls, MemJournal, ScriptedPace, test_policy};
use fieldbook::adapters::gate::Guarded;
use fieldbook::adapters::handoff::{
    ADAPTER_ID, Handoff, MAX_PROMPT_CHARS, MAX_REPLY_BYTES, TARGET_CHANNEL,
};
use fieldbook::adapters::model::{
    Attempt, AttemptError, BeginRecord, Deps, KeepSettings, ModelAdapter, ModelOutcome, ModelPort,
    PolicySnapshot, PreparationContext, PreparedAttempt, Route, RunBudget,
};
use fieldbook::adapters::registry::ADAPTERS;
use fieldbook::adapters::router::{Router, handoff_route};
use fieldbook::io::keys::ScriptedKeys;
use fieldbook::io::net::Avail;
use fieldbook::settings::Settings;
use fieldbook_core::CivilDate;
use fieldbook_core::audit::{Now, Sha256};
use fieldbook_core::check::Code;
use fieldbook_core::egress::{self, Decision, Delivery, Dest, Shipped, Target, Transfer};
use fieldbook_core::labels::{LabelId, LabelSet};
use fieldbook_core::policy::OwnerSettings;
use fieldbook_core::ports::{Caps, Limits, ModelRequest, Part, PartKind, Purpose, Template};
use serde::Deserialize;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ports/model/handoff@1")
}

fn now() -> Now {
    Now::new(CivilDate::from_ymd(2026, 3, 1).expect("date"), 43_200).expect("now")
}

#[derive(Debug, Deserialize)]
struct FixtureInputFile {
    case: Vec<FixtureCase>,
}

#[derive(Debug, Deserialize)]
struct FixtureCase {
    name: String,
    template: String,
    #[serde(default)]
    rules: Option<String>,
    #[serde(default)]
    context: Option<String>,
    #[serde(default)]
    context_labels: Vec<String>,
    question: String,
    question_labels: Vec<String>,
    expect_pack: String,
    #[serde(default)]
    banners: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
struct FixtureExpectFile {
    adapter: String,
    cases: Vec<String>,
    max_prompt_chars: u32,
    max_reply_bytes: u64,
    network: bool,
}

fn parse_label_set(raw: &[String]) -> LabelSet {
    LabelSet::from_ids(
        raw.iter()
            .map(|s| LabelId::parse(s).expect("valid fixture label")),
    )
}

/// Wrapper around [`Handoff`] that panics if `attempt` is ever reached (proves G4 refuses markings
/// before any adapter attempt runs).
struct PanicHandoff(Handoff);

impl ModelAdapter for PanicHandoff {
    fn id(&self) -> &'static str {
        self.0.id()
    }

    fn caps(&self) -> Caps {
        self.0.caps()
    }

    fn prepare(
        &self,
        req: &ModelRequest,
        route: &Route,
        context: &PreparationContext,
    ) -> Result<PreparedAttempt, AttemptError> {
        self.0.prepare(req, route, context)
    }

    fn attempt(
        &self,
        _allowed: &egress::Allowed,
        _prepared: &PreparedAttempt,
        _route: &Route,
    ) -> Result<Attempt, AttemptError> {
        panic!("gate reached Handoff::attempt despite marking refusal")
    }
}

#[test]
fn contract_model_handoff_1() {
    // 1. Shared Suite M against Handoff.
    model_contract::suite_m(&|| Box::new(Handoff::new(None)));

    let adapter = Handoff::new(Some("synthetic-assistant".to_owned()));
    assert_eq!(adapter.id(), ADAPTER_ID);
    assert_eq!(
        adapter.caps(),
        Caps::new(false, false, false, false, MAX_PROMPT_CHARS)
    );
    assert_eq!(handoff_route().max_reply_bytes, MAX_REPLY_BYTES);
    assert_eq!(adapter.assistant_label(), Some("synthetic-assistant"));

    // 2. Scripted fixture requests (`public`, `owner-supplied`, `np-0007` with banner).
    let dir = fixture_dir();
    let expect: FixtureExpectFile = toml::from_str(
        &std::fs::read_to_string(dir.join("expect.toml")).expect("read expect.toml"),
    )
    .expect("parse expect.toml");
    assert_eq!(expect.adapter, ADAPTER_ID);
    assert_eq!(expect.max_prompt_chars, MAX_PROMPT_CHARS);
    assert_eq!(expect.max_reply_bytes, MAX_REPLY_BYTES);
    assert!(!expect.network);

    let input: FixtureInputFile =
        toml::from_str(&std::fs::read_to_string(dir.join("input.toml")).expect("read input.toml"))
            .expect("parse input.toml");
    let case_names: Vec<String> = input.case.iter().map(|c| c.name.clone()).collect();
    assert_eq!(case_names, expect.cases);

    let policy_text = r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic controlled"
banner = "SYNTHETIC BANNER NP-0007"

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied", "np-0007"]

[audit]
require_fresh_export = false
"#;
    let eff = test_policy(policy_text, &OwnerSettings::unset());
    let route = handoff_route();

    for case in &input.case {
        let mut parts = Vec::new();
        if let Some(ref rules) = case.rules {
            parts.push(Part::rules(rules));
        }
        if let Some(ref context) = case.context {
            parts.push(Part::new(
                PartKind::Context,
                parse_label_set(&case.context_labels),
                context,
                Vec::new(),
            ));
        }
        parts.push(Part::new(
            PartKind::Question,
            parse_label_set(&case.question_labels),
            &case.question,
            Vec::new(),
        ));
        let req = ModelRequest::new(
            Purpose::Ask,
            Template::new(&case.template).expect("template"),
            parts,
            None,
            Limits::new(1500, 60),
        )
        .expect("request");

        let mut banners = BTreeMap::new();
        for (k, v) in &case.banners {
            banners.insert(LabelId::parse(k).expect("label id"), v.clone());
        }
        let prep_ctx = PreparationContext {
            policy_hash: Sha256::parse(eff.hash()).expect("policy hash"),
            banners,
        };

        let prepared1 = adapter.prepare(&req, &route, &prep_ctx).expect("prepare 1");
        let prepared2 = adapter.prepare(&req, &route, &prep_ctx).expect("prepare 2");
        assert_eq!(
            prepared1.bytes, prepared2.bytes,
            "same request and policy must yield identical bytes ({})",
            case.name
        );

        let delivery = Delivery::new(
            vec![Transfer::reply(TARGET_CHANNEL, &prepared1.bytes)],
            None,
        );
        let Decision::Allowed(allowed) = egress::check(
            &eff,
            &Dest::Handoff,
            Some(&req.labels()),
            Some(&delivery),
            now(),
            Shipped::Never,
        ) else {
            panic!("handoff must be allowed for fixture case {}", case.name);
        };

        // Binding check: tampered bytes, wrong target, and selection-only token are all refused.
        let mut tampered = prepared1.clone();
        tampered.bytes.push(b'X');
        assert!(
            adapter.attempt(&allowed, &tampered, &route).is_err(),
            "tampered bytes must be refused at Handoff::attempt"
        );
        let wrong_target = PreparedAttempt {
            target: Target::Reply("other".to_owned()),
            bytes: prepared1.bytes.clone(),
            content_type: prepared1.content_type.clone(),
        };
        assert!(
            adapter.attempt(&allowed, &wrong_target, &route).is_err(),
            "wrong target must be refused at Handoff::attempt"
        );
        let Decision::Allowed(selection_only) =
            egress::check(&eff, &Dest::Handoff, None, None, now(), Shipped::Never)
        else {
            panic!("selection token");
        };
        assert!(
            adapter
                .attempt(&selection_only, &prepared1, &route)
                .is_err(),
            "selection-only token must be refused at Handoff::attempt"
        );

        let attempt = adapter
            .attempt(&allowed, &prepared1, &route)
            .expect("attempt succeeds with bound token");
        let Attempt::Pack(pack) = attempt else {
            panic!("Handoff::attempt must never return Attempt::Reply");
        };

        let expected_pack =
            std::fs::read_to_string(dir.join(&case.expect_pack)).expect("read expected pack file");
        assert_eq!(
            pack.text, expected_pack,
            "pack mismatch for case {}",
            case.name
        );
        assert!(!pack.text.contains('\r'), "pack uses LF only");
        assert!(
            pack.text.ends_with('\n') && !pack.text.ends_with("\n\n"),
            "pack ends with exactly one newline"
        );

        // Question is the last part of the pack.
        let q_pos = pack
            .text
            .rfind("-----BEGIN QUESTION-----")
            .expect("question block");
        let q_end = pack
            .text
            .rfind("-----END QUESTION-----")
            .expect("question end");
        assert!(q_pos < q_end);
        assert!(pack.text[q_pos..q_end].contains(&case.question));
        assert_eq!(pack.text[q_end..].trim(), "-----END QUESTION-----");
    }

    // 3. Banner follows `Labels:` line directly for np-0007.
    let np_pack = std::fs::read_to_string(dir.join("pack-np-0007.txt")).expect("np pack");
    let mut lines = np_pack.lines();
    assert_eq!(lines.next(), Some("Labels: np-0007, owner-supplied"));
    assert_eq!(lines.next(), Some("SYNTHETIC BANNER NP-0007"));

    // 4. Marking in the request is refused by G4 before Handoff::attempt (PanicHandoff wrapper).
    let snap = Arc::new(Mutex::new(PolicySnapshot {
        policy: eff,
        now: now(),
        shipped: Shipped::Never,
    }));
    let snap_ref = Arc::clone(&snap);
    let deps = Deps {
        journal: Arc::new(MemJournal::new()),
        keys: Arc::new(ScriptedKeys::new()),
        pace: Arc::new(ScriptedPace::default()),
        policy_provider: Arc::new(move || snap_ref.lock().expect("snap").clone()),
        store: Arc::new(MemCalls::new()),
        keep: KeepSettings {
            calls: false,
            days: 0,
        },
        budget: Arc::new(RunBudget::new(10)),
        avail: Avail::real(),
        retries: 0,
        http: None,
    };
    let gate = Guarded::new(Box::new(PanicHandoff(Handoff::new(None))), route, deps);
    let marked_req = ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("template"),
        vec![Part::owner_typed(
            PartKind::Question,
            "CUI// CONTROLLED UNCLASSIFIED INFORMATION",
        )],
        None,
        Limits::new(1500, 60),
    )
    .expect("marked request");
    let err = gate
        .run(&marked_req, None, &|| false)
        .expect_err("marking must be refused before attempt");
    assert_eq!(err.code, Code::Fb0902);
}

#[test]
fn handoff_banners_follow_the_operation_snapshot() {
    let policy_one = r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic label"
banner = "SYNTHETIC BANNER REVISION ONE"

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied", "np-0007"]

[audit]
require_fresh_export = false
"#;
    let policy_two = r#"
policy_schema = 1
revision = 2

[[label]]
id = "np-0007"
title = "Synthetic label"
banner = "SYNTHETIC BANNER REVISION TWO"

[[destination]]
kind = "handoff"
allow = ["public", "owner-supplied", "np-0007"]

[audit]
require_fresh_export = false
"#;

    let eff1 = test_policy(policy_one, &OwnerSettings::unset());
    let eff2 = test_policy(policy_two, &OwnerSettings::unset());
    let hash1 = Sha256::parse(eff1.hash()).expect("hash 1");
    let hash2 = Sha256::parse(eff2.hash()).expect("hash 2");
    assert_ne!(hash1, hash2);

    let snap = Arc::new(Mutex::new(PolicySnapshot {
        policy: eff1,
        now: now(),
        shipped: Shipped::Never,
    }));
    let snap_ref = Arc::clone(&snap);
    let journal = Arc::new(MemJournal::new());
    let store = Arc::new(MemCalls::new());
    let deps = Deps {
        journal: Arc::clone(&journal) as Arc<dyn fieldbook::adapters::model::AiJournal>,
        keys: Arc::new(ScriptedKeys::new()),
        pace: Arc::new(ScriptedPace::default()),
        policy_provider: Arc::new(move || snap_ref.lock().expect("snap").clone()),
        store: Arc::clone(&store) as Arc<dyn fieldbook::adapters::model::CallStore>,
        keep: KeepSettings {
            calls: false,
            days: 0,
        },
        budget: Arc::new(RunBudget::new(10)),
        avail: Avail::real(),
        retries: 0,
        http: None,
    };

    // Single router constructed once via FACTORIES (before banner changes).
    let router =
        Router::from_settings(&Settings::default(), ADAPTERS, FACTORIES, deps).expect("router");

    let np = LabelId::parse("np-0007").expect("np-0007");
    let req = ModelRequest::new(
        Purpose::Ask,
        Template::new("ask@1").expect("template"),
        vec![
            Part::new(
                PartKind::Context,
                LabelSet::from_ids([np]),
                "Synthetic controlled context.",
                Vec::new(),
            ),
            Part::owner_typed(PartKind::Question, "Synthetic question"),
        ],
        None,
        Limits::new(1500, 60),
    )
    .expect("request");

    // Operation 1 under banner revision 1.
    let ModelOutcome::Deferred(ticket1) = router.run(&req, None, &|| false).expect("run 1") else {
        panic!("expected deferred pack 1");
    };
    let pack1_bytes = store.pack(ticket1.id).expect("pack 1 bytes");
    let pack1 = String::from_utf8(pack1_bytes.clone()).expect("utf8 pack 1");
    assert!(pack1.contains("SYNTHETIC BANNER REVISION ONE"));
    assert!(!pack1.contains("SYNTHETIC BANNER REVISION TWO"));

    // Change only the policy snapshot's banner on the SAME router.
    snap.lock().expect("snap lock").policy = eff2;

    // Operation 2 under banner revision 2.
    let ModelOutcome::Deferred(ticket2) = router.run(&req, None, &|| false).expect("run 2") else {
        panic!("expected deferred pack 2");
    };
    let pack2_bytes = store.pack(ticket2.id).expect("pack 2 bytes");
    let pack2 = String::from_utf8(pack2_bytes.clone()).expect("utf8 pack 2");
    assert!(
        pack2.contains("SYNTHETIC BANNER REVISION TWO"),
        "second pack must carry the updated banner: {pack2}"
    );
    assert!(
        !pack2.contains("SYNTHETIC BANNER REVISION ONE"),
        "second pack must not carry the stale factory-time banner: {pack2}"
    );
    assert_ne!(pack1_bytes, pack2_bytes);

    let begins = journal.begins();
    assert_eq!(begins.len(), 2);
    let BeginRecord::Handoff(ev1) = &begins[0] else {
        panic!("expected ai.pack 1");
    };
    let BeginRecord::Handoff(ev2) = &begins[1] else {
        panic!("expected ai.pack 2");
    };
    assert_eq!(ev1.policy, hash1);
    assert_eq!(ev1.prompt_sha256, Sha256::digest(&pack1_bytes));
    assert_eq!(ev2.policy, hash2);
    assert_eq!(ev2.prompt_sha256, Sha256::digest(&pack2_bytes));
    assert_ne!(ev1.prompt_sha256, ev2.prompt_sha256);
}
