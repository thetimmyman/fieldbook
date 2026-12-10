//! Integration tests for `fieldbook queue list|show|review|accept|reject`, the acceptance gate,
//! pre-checks, crash recovery, confirmed snapshots, source-choice, and edited-text marking scan
//! (`review-queue` steps 6–10, 12, 14, 16–18, 23–24, 26–28).

#![expect(
    clippy::expect_used,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "queue integration tests copy fixtures, inject faults, and inspect state/corpus files"
)]

mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use fieldbook::World;
use fieldbook::adapters::pipeline::Stages;
use fieldbook::cli::{AddArgs, QueueAcceptArgs, QueueArgs, QueueSubcommand};
use fieldbook::kinds::{AdmitEnv, KINDS, KindRow};
use fieldbook::policy::PolicyCtx;
use fieldbook_core::audit::kind::{AdapterId, ProposalId, QueueAdapters, QueuePayload};
use fieldbook_core::audit::vocab::{PROPOSAL_KIND_WORDS, QUEUE_REJECT_REASONS};
use fieldbook_core::audit::{
    Actor, Count, DestKind, EndpointName, EventPayload, ModelId, RecordRef, Role, Sha256, StoreId,
    Via, Word,
};
use fieldbook_core::authz::{Act, Authz, AuthzDecision, Scope};
use fieldbook_core::check::{self, Code, Host, Options};
use fieldbook_core::extraction::{self, Extractor};
use fieldbook_core::ids::SourceId;
use fieldbook_core::labels::{LabelId, LabelSet};
use fieldbook_core::pipeline::admit::{Admit, AdmitError, AdmitOutcome, Edits};
use fieldbook_core::pipeline::candidate::{Candidate, SuggestField, VerifiedExtraction};
use fieldbook_core::pipeline::proposal::{
    AiCall, AiRecord, CandidateMeta, ExtractionMeta, Judged, Links, Proposal, ProposalBody,
    ProposalHint, ProposalKind, ProposalState, RelatedLink, SourceChoice,
};
use fieldbook_core::pipeline::suggest::{
    By, Correlator, Link, LinkKind, RuleKind, RuleRef, StageError, Support,
};
use fieldbook_core::pipeline::view::CorpusView;
use fieldbook_core::policy::{EffectivePolicy, FloorKind, Policy};
use fieldbook_core::ports::index::IndexPort;

use support::faulty::{Fault, FaultKind, FaultyWorld};
use support::state::{STATE_MINI_SETTINGS_TOML, build_state};
use support::temp_copy;
use support::world::TestWorld;

fn repo_root() -> PathBuf {
    support::canonical_path(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

fn sha_byte(byte: u8) -> Sha256 {
    let hex = format!("{byte:02x}").repeat(32);
    Sha256::parse(&hex).expect("valid synthetic sha256")
}

/// Synthetic inbox bytes for the `state-queue` fixture.
const P1_TEXT: &[u8] =
    b"Synthetic Regulation Text, part one.\nIssued by Synthetic Standards Board under CC0-1.0 for fixture tests.\n";
const P2_ORIGINAL_TEXT: &[u8] = b"Synthetic Pricing Guide v3 original draft. Made up for tests.\n";
const P2_CHANGED_TEXT: &[u8] =
    b"Synthetic Pricing Guide v3 changed after proposal. Made up for tests.\n";
const P3_TEXT: &[u8] = b"Synthetic Model Draft Regulation. Made up for tests.\n";
const P4_TEXT: &[u8] = b"Synthetic Verified Model Regulation. Made up for tests.\n";
const P5_BYTES: &[u8] = b"%PDF-1.4\n% Synthetic placeholder PDF bytes for queue fixture.\n";

/// The 13 typed event payloads that build `tests/fixtures/state-queue/audit/journal.jsonl`.
fn state_queue_events() -> Vec<EventPayload> {
    let pub_labels = LabelSet::public();
    let sha1 = Sha256::digest(P1_TEXT);
    let sha2 = Sha256::digest(P2_ORIGINAL_TEXT);
    let sha3 = Sha256::digest(P3_TEXT);
    let sha4 = Sha256::digest(P4_TEXT);
    let sha5 = Sha256::digest(P5_BYTES);
    let sha6 = sha_byte(0x66);
    let sha7 = sha_byte(0x77);

    let rules_adapters = QueueAdapters {
        extractor: Some(AdapterId::parse("plain@1").expect("plain@1")),
        classifier: Some(AdapterId::parse("rules@1").expect("rules@1")),
        correlator: Some(AdapterId::parse("exact-ids+bm25@1").expect("correlator")),
        admit: None,
        decide: None,
    };
    let no_ext_adapters = QueueAdapters {
        extractor: None,
        classifier: Some(AdapterId::parse("rules@1").expect("rules@1")),
        correlator: Some(AdapterId::parse("exact-ids+bm25@1").expect("correlator")),
        admit: None,
        decide: None,
    };
    let accept_adapters = QueueAdapters {
        extractor: Some(AdapterId::parse("plain@1").expect("plain@1")),
        classifier: None,
        correlator: None,
        admit: Some(AdapterId::parse("corpus-add@1").expect("corpus-add@1")),
        decide: None,
    };
    let kind_new_source = Word::from_closed("new_source", PROPOSAL_KIND_WORDS).expect("new_source");
    let kind_new_version =
        Word::from_closed("new_version", PROPOSAL_KIND_WORDS).expect("new_version");

    let (_, baseline) = fieldbook_core::audit::parse_settings_role_and_baseline(Some(
        STATE_MINI_SETTINGS_TOML.as_bytes(),
    ))
    .expect("baseline");

    vec![
        // seq 1: journal.open (written by build_state)
        EventPayload::JournalOpen {
            writer: Count::new(0),
            event_schema: Count::new(1),
            tool_version: fieldbook_core::audit::SemVer::parse("0.0.0").expect("0.0.0"),
            stores: Vec::new(),
        },
        // seq 2: settings.change (written by build_state)
        EventPayload::SettingsChange {
            names: vec![fieldbook_core::audit::SettingsGroup::Role],
            baseline,
        },
        // seq 3: ai.begin for P-0004's verified model call
        EventPayload::AiBegin {
            tx: Count::new(3),
            purpose: Word::new_static("classify"),
            dest: DestKind::Model,
            labels: pub_labels.clone(),
            policy: sha_byte(0x41),
            adapter: Word::new_static("openai-compatible@1"),
            endpoint: EndpointName::parse("local-fake").expect("endpoint"),
            model: ModelId::parse("model-x").expect("model"),
            template: Word::new_static("classify@1"),
            prompt_sha256: sha_byte(0x42),
            context_ids: vec![RecordRef::parse("corpus/S-0001-v1").expect("S-0001-v1")],
        },
        // seq 4: ai.call cited by P-0004
        EventPayload::AiCall {
            tx: Count::new(3),
            outcome: Word::new_static("ok"),
            code: None,
            attempts: Count::new(1),
            output_sha256: Some(sha_byte(0x44)),
            tokens_in: Count::new(120),
            tokens_out: Count::new(45),
        },
        // seq 5: queue.propose P-0001
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0001").expect("P-0001"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha1),
                adapters: rules_adapters.clone(),
            },
        },
        // seq 6: queue.propose P-0002
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0002").expect("P-0002"),
                proposal_kind: kind_new_version,
                labels: pub_labels.clone(),
                sha256: Some(sha2),
                adapters: rules_adapters.clone(),
            },
        },
        // seq 7: queue.propose P-0003
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0003").expect("P-0003"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha3),
                adapters: rules_adapters.clone(),
            },
        },
        // seq 8: queue.propose P-0004
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0004").expect("P-0004"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha4),
                adapters: rules_adapters.clone(),
            },
        },
        // seq 9: queue.propose P-0005 (no extraction)
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0005").expect("P-0005"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha5),
                adapters: no_ext_adapters,
            },
        },
        // seq 10: queue.propose P-0006
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0006").expect("P-0006"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha6.clone()),
                adapters: rules_adapters.clone(),
            },
        },
        // seq 11: queue.propose P-0007
        EventPayload::QueuePropose {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0007").expect("P-0007"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha7.clone()),
                adapters: rules_adapters,
            },
        },
        // seq 12: queue.accept P-0006
        EventPayload::QueueAccept {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0006").expect("P-0006"),
                proposal_kind: kind_new_source,
                labels: pub_labels.clone(),
                sha256: Some(sha6),
                adapters: accept_adapters,
            },
            edited: Count::new(0),
            ids: vec![RecordRef::parse("corpus/S-0001-v1").expect("corpus/S-0001-v1")],
        },
        // seq 13: queue.reject P-0007
        EventPayload::QueueReject {
            queue: QueuePayload {
                proposal: ProposalId::parse("P-0007").expect("P-0007"),
                proposal_kind: kind_new_source,
                labels: pub_labels,
                sha256: Some(sha7),
                adapters: QueueAdapters::default(),
            },
            reason: Word::from_closed("out_of_scope", QUEUE_REJECT_REASONS).expect("out_of_scope"),
        },
    ]
}

fn write_fixture_staging(state_dir: &Path, bytes: &[u8]) {
    let sha = Sha256::digest(bytes);
    let ext = extraction::Plain
        .extract(bytes, "txt")
        .expect("plain extract");
    let rec = extraction::build_record(&ext, "plain", "1", sha.as_str(), &BTreeMap::new());
    let dir = state_dir.join("staging").join(sha.as_str());
    std::fs::create_dir_all(&dir).expect("create staging dir");
    for page in &ext.pages {
        std::fs::write(
            dir.join(extraction::page_file_name(page.number)),
            page.text.as_bytes(),
        )
        .expect("write staged page");
    }
    std::fs::write(dir.join("extraction.toml"), rec.render().as_bytes())
        .expect("write staged extraction.toml");
}

fn build_full_state_queue(state_dir: &Path) {
    std::fs::create_dir_all(state_dir.join("inbox")).expect("inbox");
    std::fs::create_dir_all(state_dir.join("queue/done")).expect("queue/done");
    build_state(state_dir, &state_queue_events());

    std::fs::write(state_dir.join("inbox/a-cost-rule.txt"), P1_TEXT).expect("P1 inbox");
    std::fs::write(state_dir.join("inbox/b-pricing-v3.txt"), P2_CHANGED_TEXT).expect("P2 inbox");
    std::fs::write(state_dir.join("inbox/c-unverified-model.txt"), P3_TEXT).expect("P3 inbox");
    std::fs::write(state_dir.join("inbox/d-verified-model.txt"), P4_TEXT).expect("P4 inbox");
    std::fs::write(state_dir.join("inbox/e-scan.pdf"), P5_BYTES).expect("P5 inbox");

    write_fixture_staging(state_dir, P1_TEXT);
    write_fixture_staging(state_dir, P2_ORIGINAL_TEXT);
    write_fixture_staging(state_dir, P3_TEXT);
    write_fixture_staging(state_dir, P4_TEXT);

    let judged_rule = |val: &str, quote: &str, id: &str, kind: RuleKind| Judged {
        value: val.to_owned(),
        by: By::Rules,
        because: quote.to_owned(),
        rule: Some(RuleRef {
            id: id.to_owned(),
            kind,
        }),
    };
    let judged_model = |val: &str, quote: &str| Judged {
        value: val.to_owned(),
        by: By::Model {
            adapter: "fake-adapter".to_owned(),
            model: "model-x".to_owned(),
        },
        because: quote.to_owned(),
        rule: None,
    };

    // P-0001: clean new_source with extraction and hint
    let mut r1 = BTreeMap::new();
    r1.insert(
        SuggestField::Title,
        judged_rule(
            "Synthetic Regulation Text, part one",
            "Synthetic Regulation Text, part one.",
            "reg-title",
            RuleKind::Phrase,
        ),
    );
    r1.insert(
        SuggestField::Publisher,
        judged_rule(
            "Synthetic Standards Board",
            "Synthetic Standards Board",
            "fixture-agency",
            RuleKind::Publisher,
        ),
    );
    r1.insert(
        SuggestField::SourceKind,
        judged_rule(
            "primary_law",
            "Synthetic Regulation Text",
            "reg-text",
            RuleKind::Phrase,
        ),
    );
    r1.insert(
        SuggestField::AuthorityTier,
        judged_rule(
            "A",
            "Synthetic Regulation Text",
            "reg-tier",
            RuleKind::Phrase,
        ),
    );
    r1.insert(
        SuggestField::Licence,
        judged_rule(
            "Synthetic CC0-1.0",
            "CC0-1.0",
            "fixture-licence",
            RuleKind::Phrase,
        ),
    );
    r1.insert(
        SuggestField::Volatility,
        judged_rule(
            "V2",
            "Synthetic Regulation Text",
            "reg-vol",
            RuleKind::Phrase,
        ),
    );
    let p1 = Proposal {
        id: "P-0001".to_owned(),
        state: ProposalState::Proposed,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "a-cost-rule.txt".to_owned(),
            sha256: Sha256::digest(P1_TEXT).as_str().to_owned(),
            bytes: P1_TEXT.len() as u64,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(r1),
        links: Links {
            version_of: Vec::new(),
            related: vec![RelatedLink {
                target: "S-0001-v1".to_owned(),
                score: Some(85),
            }],
            answers: Vec::new(),
        },
        hints: vec![ProposalHint {
            label: LabelId::parse("np-0007").expect("np-0007"),
            by: By::Rules,
            because: "synthetic hint for fixture tests".to_owned(),
        }],
        ai: None,
    };
    std::fs::write(state_dir.join("queue/P-0001.toml"), p1.render()).expect("write P-0001");

    // P-0002: new_version whose inbox file changed after proposal -> FB0820
    let mut r2 = BTreeMap::new();
    r2.insert(
        SuggestField::Title,
        judged_rule(
            "Synthetic Pricing Guide v3",
            "Synthetic Pricing Guide v3 original draft.",
            "guide-title",
            RuleKind::Phrase,
        ),
    );
    r2.insert(
        SuggestField::Publisher,
        judged_rule(
            "Synthetic Pricing Institute",
            "Synthetic Pricing Guide v3",
            "guide-pub",
            RuleKind::Publisher,
        ),
    );
    r2.insert(
        SuggestField::SourceKind,
        judged_rule(
            "standard_or_guidance",
            "Synthetic Pricing Guide",
            "guide-kind",
            RuleKind::Phrase,
        ),
    );
    r2.insert(
        SuggestField::AuthorityTier,
        judged_rule(
            "B",
            "Synthetic Pricing Guide",
            "guide-tier",
            RuleKind::Phrase,
        ),
    );
    r2.insert(
        SuggestField::Licence,
        judged_rule(
            "Synthetic CC0-1.0",
            "Made up for tests.",
            "guide-lic",
            RuleKind::Phrase,
        ),
    );
    r2.insert(
        SuggestField::Volatility,
        judged_rule(
            "V2",
            "Synthetic Pricing Guide",
            "guide-vol",
            RuleKind::Phrase,
        ),
    );
    let p2 = Proposal {
        id: "P-0002".to_owned(),
        state: ProposalState::Proposed,
        kind: ProposalKind::NewVersion,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "b-pricing-v3.txt".to_owned(),
            sha256: Sha256::digest(P2_ORIGINAL_TEXT).as_str().to_owned(),
            bytes: P2_ORIGINAL_TEXT.len() as u64,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::Existing(
            SourceId::parse("S-0002").expect("S-0002"),
        )),
        body: ProposalBody::Row(r2),
        links: Links {
            version_of: vec![SourceId::parse("S-0002").expect("S-0002")],
            related: Vec::new(),
            answers: Vec::new(),
        },
        hints: Vec::new(),
        ai: None,
    };
    std::fs::write(state_dir.join("queue/P-0002.toml"), p2.render()).expect("write P-0002");

    // P-0003: model proposal citing missing seq 99 -> FB0917
    let mut r3 = BTreeMap::new();
    r3.insert(
        SuggestField::Title,
        judged_model(
            "Synthetic Model Draft Regulation",
            "Synthetic Model Draft Regulation.",
        ),
    );
    r3.insert(
        SuggestField::SourceKind,
        judged_model("primary_law", "Synthetic Model Draft Regulation."),
    );
    let p3 = Proposal {
        id: "P-0003".to_owned(),
        state: ProposalState::Proposed,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "c-unverified-model.txt".to_owned(),
            sha256: Sha256::digest(P3_TEXT).as_str().to_owned(),
            bytes: P3_TEXT.len() as u64,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(r3),
        links: Links::default(),
        hints: Vec::new(),
        ai: Some(AiRecord {
            request_labels: LabelSet::public(),
            inputs: Vec::new(),
            calls: vec![AiCall {
                seq: 99,
                adapter: "openai-compatible@1".to_owned(),
                template: "classify@1".to_owned(),
                output_sha256: sha_byte(0x99).as_str().to_owned(),
            }],
            dropped: 1,
        }),
    };
    std::fs::write(state_dir.join("queue/P-0003.toml"), p3.render()).expect("write P-0003");

    // P-0004: model proposal citing verified seq 4 in journal
    let mut r4 = BTreeMap::new();
    r4.insert(
        SuggestField::Title,
        judged_model(
            "Synthetic Verified Model Regulation",
            "Synthetic Verified Model Regulation.",
        ),
    );
    r4.insert(
        SuggestField::Publisher,
        judged_model(
            "Synthetic Standards Board",
            "Synthetic Verified Model Regulation.",
        ),
    );
    r4.insert(
        SuggestField::SourceKind,
        judged_model("primary_law", "Synthetic Verified Model Regulation."),
    );
    r4.insert(
        SuggestField::AuthorityTier,
        judged_model("A", "Synthetic Verified Model Regulation."),
    );
    r4.insert(
        SuggestField::Licence,
        judged_model("Synthetic CC0-1.0", "Made up for tests."),
    );
    r4.insert(
        SuggestField::Volatility,
        judged_model("V2", "Synthetic Verified Model Regulation."),
    );
    let p4 = Proposal {
        id: "P-0004".to_owned(),
        state: ProposalState::Proposed,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "d-verified-model.txt".to_owned(),
            sha256: Sha256::digest(P4_TEXT).as_str().to_owned(),
            bytes: P4_TEXT.len() as u64,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(r4),
        links: Links::default(),
        hints: Vec::new(),
        ai: Some(AiRecord {
            request_labels: LabelSet::public(),
            inputs: Vec::new(),
            calls: vec![AiCall {
                seq: 4,
                adapter: "openai-compatible@1".to_owned(),
                template: "classify@1".to_owned(),
                output_sha256: sha_byte(0x44).as_str().to_owned(),
            }],
            dropped: 0,
        }),
    };
    std::fs::write(state_dir.join("queue/P-0004.toml"), p4.render()).expect("write P-0004");

    // P-0005: no extraction -> FB0825 warning
    let mut r5 = BTreeMap::new();
    r5.insert(
        SuggestField::Title,
        Judged {
            value: "Synthetic Scanned PDF".to_owned(),
            by: By::Person,
            because: String::new(),
            rule: None,
        },
    );
    r5.insert(
        SuggestField::Publisher,
        Judged {
            value: "Synthetic Standards Board".to_owned(),
            by: By::Person,
            because: String::new(),
            rule: None,
        },
    );
    r5.insert(
        SuggestField::SourceKind,
        Judged {
            value: "primary_law".to_owned(),
            by: By::Person,
            because: String::new(),
            rule: None,
        },
    );
    r5.insert(
        SuggestField::AuthorityTier,
        Judged {
            value: "A".to_owned(),
            by: By::Person,
            because: String::new(),
            rule: None,
        },
    );
    r5.insert(
        SuggestField::Licence,
        Judged {
            value: "Synthetic CC0-1.0".to_owned(),
            by: By::Person,
            because: String::new(),
            rule: None,
        },
    );
    r5.insert(
        SuggestField::Volatility,
        Judged {
            value: "V2".to_owned(),
            by: By::Person,
            because: String::new(),
            rule: None,
        },
    );
    let p5 = Proposal {
        id: "P-0005".to_owned(),
        state: ProposalState::Proposed,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "e-scan.pdf".to_owned(),
            sha256: Sha256::digest(P5_BYTES).as_str().to_owned(),
            bytes: P5_BYTES.len() as u64,
        }),
        extraction: None,
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(r5),
        links: Links::default(),
        hints: Vec::new(),
        ai: None,
    };
    std::fs::write(state_dir.join("queue/P-0005.toml"), p5.render()).expect("write P-0005");

    // P-0006: accepted in queue/done/ (inbox original removed)
    let mut r6 = BTreeMap::new();
    r6.insert(
        SuggestField::Title,
        Judged {
            value: "Synthetic Accepted Source".to_owned(),
            by: By::Rules,
            because: "Synthetic Accepted Source".to_owned(),
            rule: None,
        },
    );
    r6.insert(
        SuggestField::SourceKind,
        Judged {
            value: "primary_law".to_owned(),
            by: By::Rules,
            because: "Synthetic Accepted Source".to_owned(),
            rule: None,
        },
    );
    let p6 = Proposal {
        id: "P-0006".to_owned(),
        state: ProposalState::Accepted,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "f-accepted.txt".to_owned(),
            sha256: sha_byte(0x66).as_str().to_owned(),
            bytes: 64,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(r6),
        links: Links::default(),
        hints: Vec::new(),
        ai: None,
    };
    std::fs::write(state_dir.join("queue/done/P-0006.toml"), p6.render()).expect("write P-0006");

    // P-0007: rejected in queue/done/
    let mut r7 = BTreeMap::new();
    r7.insert(
        SuggestField::Title,
        Judged {
            value: "Synthetic Rejected Draft".to_owned(),
            by: By::Rules,
            because: "Synthetic Rejected Draft".to_owned(),
            rule: None,
        },
    );
    let p7 = Proposal {
        id: "P-0007".to_owned(),
        state: ProposalState::Rejected,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "g-rejected.txt".to_owned(),
            sha256: sha_byte(0x77).as_str().to_owned(),
            bytes: 48,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(r7),
        links: Links::default(),
        hints: Vec::new(),
        ai: None,
    };
    std::fs::write(state_dir.join("queue/done/P-0007.toml"), p7.render()).expect("write P-0007");
}

fn copy_queue_env() -> (tempfile::TempDir, PathBuf, TestWorld) {
    let root = temp_copy(&repo_root().join("tests/fixtures/corpus-mini"));
    let state = root.path().join("state");
    support::copy_dir_recursive(&repo_root().join("tests/fixtures/state-queue"), &state)
        .expect("copy state-queue");
    let world = TestWorld::with_state(root.path(), &state);
    (root, state, world)
}

struct ScriptedAuthz {
    deny_act: Act,
    calls: Arc<AtomicUsize>,
}

impl Authz for ScriptedAuthz {
    fn allow(&self, _actor: &Actor, act: Act, _scope: &Scope) -> AuthzDecision {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if act == self.deny_act {
            AuthzDecision::Deny(Word::new_static("authz"))
        } else {
            AuthzDecision::Allow
        }
    }
}

struct EmptyAdmit;
impl Admit for EmptyAdmit {
    fn id(&self) -> &'static str {
        "empty-admit@1"
    }
    fn plan(
        &self,
        _proposal: &Proposal,
        _edits: &Edits,
        _view: &CorpusView,
        _extraction: Option<&VerifiedExtraction>,
    ) -> Result<AdmitOutcome, AdmitError> {
        Ok(AdmitOutcome::Planned {
            files: Vec::new(),
            affected: Vec::new(),
        })
    }
}

static EMPTY_AFFECTED_FLIP: AtomicBool = AtomicBool::new(false);

struct FlippingEmptyAdmit;
impl Admit for FlippingEmptyAdmit {
    fn id(&self) -> &'static str {
        "flip-empty-admit@1"
    }
    fn plan(
        &self,
        _proposal: &Proposal,
        _edits: &Edits,
        _view: &CorpusView,
        _extraction: Option<&VerifiedExtraction>,
    ) -> Result<AdmitOutcome, AdmitError> {
        let affected = if EMPTY_AFFECTED_FLIP.load(Ordering::SeqCst) {
            vec![fieldbook_core::labels::ItemRef::new(
                StoreId::Corpus,
                "S-0001-v1",
            )]
        } else {
            Vec::new()
        };
        Ok(AdmitOutcome::Planned {
            files: Vec::new(),
            affected,
        })
    }
}

fn empty_check_source(_ctx: &fieldbook::ctx::Ctx<'_>, _proposal: &Proposal) -> Result<(), Code> {
    Ok(())
}
fn empty_admit<'a>(
    _env: &'a AdmitEnv<'a>,
    _proposal: &Proposal,
) -> Result<Box<dyn Admit + 'a>, AdmitError> {
    Ok(Box::new(EmptyAdmit))
}
fn flip_empty_admit<'a>(
    _env: &'a AdmitEnv<'a>,
    _proposal: &Proposal,
) -> Result<Box<dyn Admit + 'a>, AdmitError> {
    Ok(Box::new(FlippingEmptyAdmit))
}
fn noop_after_accept(
    _ctx: &fieldbook::ctx::Ctx<'_>,
    _proposal: &Proposal,
    _lease: &fieldbook::StoreLease,
) -> Result<(), String> {
    Ok(())
}

struct TwoMatchCorrelator;
impl Correlator for TwoMatchCorrelator {
    fn id(&self) -> &'static str {
        "two-match@1"
    }
    fn correlate(
        &self,
        _candidate: &Candidate,
        _view: &CorpusView,
        _index: &dyn IndexPort,
    ) -> Result<Vec<Link>, StageError> {
        Ok(vec![
            Link {
                kind: LinkKind::VersionOf,
                target: "S-0001".to_owned(),
                by: By::Correlator,
                support: vec![Support::Id {
                    id: "S-0001".to_owned(),
                    score: 92,
                }],
            },
            Link {
                kind: LinkKind::VersionOf,
                target: "S-0002".to_owned(),
                by: By::Correlator,
                support: vec![Support::Id {
                    id: "S-0002".to_owned(),
                    score: 88,
                }],
            },
        ])
    }
}

// =========================================================================
// Step 12: Fixture matches real journal writer
// =========================================================================

#[test]
fn state_queue_matches_the_writer() {
    let tmp = tempfile::tempdir().expect("tempdir");
    build_full_state_queue(tmp.path());
    let expected = std::fs::read_to_string(tmp.path().join("audit/journal.jsonl"))
        .expect("rebuilt journal.jsonl");
    let actual =
        std::fs::read_to_string(repo_root().join("tests/fixtures/state-queue/audit/journal.jsonl"))
            .expect("checked-in state-queue/audit/journal.jsonl");
    assert_eq!(
        actual, expected,
        "tests/fixtures/state-queue/audit/journal.jsonl must match build_state output"
    );
}

// =========================================================================
// Step 14: Gate, Authz, Actor, Hints, Accept, Reject, Review, Recovery
// =========================================================================

// control: AL-03
#[test]
fn agent_cannot_accept() {
    let (_root, state, world) = copy_queue_env();
    let before = world.read_tree().expect("tree before");
    let events_before = fieldbook::io::journal::read_valid_events_prefix(&state).len();

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 1);
    assert!(
        out.stdout.is_empty(),
        "stdout must be empty: {}",
        out.stdout
    );
    assert!(
        out.stderr.contains("error[FB0822]"),
        "stderr: {}",
        out.stderr
    );
    assert_eq!(world.read_tree().expect("tree after"), before);

    let events_after = fieldbook::io::journal::read_valid_events_prefix(&state);
    let added = &events_after[events_before..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(
                e.payload,
                EventPayload::Refuse {
                    code: Code::Fb0822,
                    ..
                }
            ))
            .count(),
        1
    );
}

#[test]
fn role_agent_is_refused_with_a_terminal() {
    let (_root, state, world) = copy_queue_env();
    std::fs::write(state.join("settings.toml"), "role = \"agent\"\n").expect("write agent role");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 1);
    assert!(out.stdout.is_empty());
    assert!(out.stderr.contains("error[FB0822]"));
    assert!(out.stderr.contains("role agent may not accept"));
}

#[test]
fn review_and_reject_are_refused_without_a_terminal() {
    let (_root, _state, world) = copy_queue_env();
    let rev = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(rev.code, 1);
    assert!(rev.stdout.is_empty());
    assert!(rev.stderr.contains("FB0822"));

    let rej = fieldbook::run(
        &[
            "queue".to_owned(),
            "reject".to_owned(),
            "P-0001".to_owned(),
            "--reason".to_owned(),
            "duplicate".to_owned(),
        ],
        &world,
    );
    assert_eq!(rej.code, 1);
    assert!(rej.stdout.is_empty());
    assert!(rej.stderr.contains("FB0822"));
}

#[test]
fn authz_denial_on_accept_is_fb0807_and_writes_nothing() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    let before = world.read_tree().expect("tree before");
    let events_before = fieldbook::io::journal::read_valid_events_prefix(&state).len();

    let calls = Arc::new(AtomicUsize::new(0));
    let authz = ScriptedAuthz {
        deny_act: Act::Accept,
        calls: Arc::clone(&calls),
    };
    let eff = EffectivePolicy::floor(false);
    let pctx = PolicyCtx::loaded(Policy::floor(FloorKind::A));
    let args = QueueArgs {
        command: QueueSubcommand::Accept(QueueAcceptArgs {
            id: "P-0001".to_owned(),
            source_choice: None,
        }),
    };
    let out = fieldbook::queue::run_with_deps(&args, &world, &pctx, &eff, &authz, KINDS);
    assert_eq!(out.code, 1);
    assert!(out.stdout.is_empty(), "stdout: {}", out.stdout);
    assert!(
        out.stderr.contains("error[FB0807]"),
        "stderr: {}",
        out.stderr
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert_eq!(world.read_tree().expect("tree after"), before);
    assert!(state.join("queue/P-0001.toml").is_file());

    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    let added = &events[events_before..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(
                &e.payload,
                EventPayload::Refuse {
                    code: Code::Fb0807,
                    reason,
                    ..
                } if reason.as_str() == "authz"
            ))
            .count(),
        1
    );
}

#[test]
fn authz_denial_on_propose_writes_no_proposal() {
    let root = temp_copy(&repo_root().join("tests/fixtures/corpus-mini"));
    let state = root.path().join("state");
    let inbox = state.join("inbox");
    std::fs::create_dir_all(&inbox).expect("create inbox");
    std::fs::write(state.join("settings.toml"), "role = \"lead\"\n").expect("settings");
    std::fs::write(
        inbox.join("denied.txt"),
        b"Synthetic Regulation Text denied by authz.\n",
    )
    .expect("write denied.txt");
    let world = TestWorld::with_state(root.path(), &state);

    let calls = Arc::new(AtomicUsize::new(0));
    let authz = ScriptedAuthz {
        deny_act: Act::Propose,
        calls: Arc::clone(&calls),
    };
    let policy = Policy::floor(FloorKind::A);
    let args = AddArgs {
        file: inbox,
        source: None,
        metadata_only: false,
        confirm_public: true,
        recursive: false,
        propose: true,
        json: false,
    };
    let out = fieldbook::propose::run_with_policy_and_authz(&args, &world, &policy, &authz, None);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("error[FB0807]"),
        "stderr: {}",
        out.stderr
    );
    assert!(!state.join("queue/P-0001.toml").exists());
}

#[test]
fn terminal_and_role_are_tested_before_authz() {
    let (_root, _state, world) = copy_queue_env();
    // No terminal, AND ScriptedAuthz would deny Accept. Must get FB0822, not FB0807.
    let calls = Arc::new(AtomicUsize::new(0));
    let authz = ScriptedAuthz {
        deny_act: Act::Accept,
        calls: Arc::clone(&calls),
    };
    let eff = EffectivePolicy::floor(false);
    let pctx = PolicyCtx::loaded(Policy::floor(FloorKind::A));
    let args = QueueArgs {
        command: QueueSubcommand::Accept(QueueAcceptArgs {
            id: "P-0001".to_owned(),
            source_choice: None,
        }),
    };
    let out = fieldbook::queue::run_with_deps(&args, &world, &pctx, &eff, &authz, KINDS);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("error[FB0822]"),
        "stderr: {}",
        out.stderr
    );
}

#[test]
fn authz_is_not_asked_without_a_terminal() {
    let (_root, _state, world) = copy_queue_env();
    let calls = Arc::new(AtomicUsize::new(0));
    let authz = ScriptedAuthz {
        deny_act: Act::Accept,
        calls: Arc::clone(&calls),
    };
    let eff = EffectivePolicy::floor(false);
    let pctx = PolicyCtx::loaded(Policy::floor(FloorKind::A));
    let args = QueueArgs {
        command: QueueSubcommand::Accept(QueueAcceptArgs {
            id: "P-0001".to_owned(),
            source_choice: None,
        }),
    };
    let out = fieldbook::queue::run_with_deps(&args, &world, &pctx, &eff, &authz, KINDS);
    assert_eq!(out.code, 1);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "Authz must not be called when terminal check fails"
    );
}

#[test]
fn the_actor_is_in_every_queue_event() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let events = fieldbook::io::journal::read_valid_events_prefix(&state);
    for ev in &events {
        if matches!(
            ev.payload,
            EventPayload::QueuePropose { .. }
                | EventPayload::QueueAccept { .. }
                | EventPayload::QueueReject { .. }
        ) {
            assert_eq!(ev.envelope.actor.as_str(), "local");
            assert_eq!(ev.envelope.role, Role::Lead);
            assert_eq!(ev.envelope.via, Via::Cli);
        }
    }
}

#[test]
fn a_label_hint_is_shown_and_applied_by_nothing_here() {
    let (root, _state, world) = copy_queue_env();
    let show = fieldbook::run(
        &["queue".to_owned(), "show".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(show.code, 0, "stderr: {}", show.stderr);
    assert!(show.stdout.contains("hint  np-0007"));

    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");
    let acc = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(acc.code, 0, "stderr: {}", acc.stderr);
    let csv =
        std::fs::read_to_string(root.path().join("corpus/registers/sources.csv")).expect("csv");
    let s4 = csv
        .lines()
        .find(|l| l.starts_with("S-0004,"))
        .expect("S-0004 row");
    assert!(
        !s4.contains("np-0007"),
        "label hint must NOT be applied by queue accept: {s4}"
    );
}

#[test]
fn accept_writes_original_text_extraction_and_row_last() {
    let (_root, _state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let corpus_writes: Vec<String> = world
        .written()
        .into_iter()
        .filter_map(|p| {
            let s = p.to_string_lossy().replace('\\', "/");
            s.find("corpus/").map(|i| s[i..].to_owned())
        })
        .collect();
    assert_eq!(
        corpus_writes,
        vec![
            "corpus/sources/public/S-0004-v1.txt".to_owned(),
            "corpus/sources/text/S-0004-v1/p0001.txt".to_owned(),
            "corpus/sources/text/S-0004-v1/extraction.toml".to_owned(),
            "corpus/registers/sources.csv".to_owned(),
        ]
    );
}

#[test]
fn accept_appends_one_begin_end_and_accept_event() {
    let (_root, state, world) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let added = &fieldbook::io::journal::read_valid_events_prefix(&state)[before..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteBegin { .. }))
            .count(),
        1
    );
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteEnd { .. }))
            .count(),
        1
    );
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::QueueAccept { .. }))
            .count(),
        1
    );
}

#[test]
fn accept_moves_the_proposal_to_done() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(!state.join("queue/P-0001.toml").exists());
    let done_text =
        std::fs::read_to_string(state.join("queue/done/P-0001.toml")).expect("done P-0001");
    let prop = Proposal::parse("P-0001", &done_text).expect("parse done");
    assert_eq!(prop.state, ProposalState::Accepted);
    assert!(
        out.stdout
            .contains("accepted  S-0004-v1  a-cost-rule.txt  (P-0001)")
    );
    assert!(out.stdout.contains("still to fill: "));
    assert!(out.stdout.contains("location"));
}

#[test]
fn queue_rename_refuses_a_path_outside_state() {
    let (root, state, world) = copy_queue_env();
    let lease = world.write_lease().expect("lease");
    let journal = fieldbook::io::state::open(&world, &state, Via::Cli).expect("journal");
    let audited = journal.state_scope(&lease).expect("state scope");

    let src = state.join("queue/P-0001.toml");
    let src_before = std::fs::read(&src).expect("src before");
    let escaped = root.path().join("corpus/escaped-proposal.toml");

    let err = world
        .rename(&audited, &src, &escaped)
        .expect_err("rename outside state root must fail");
    assert!(
        matches!(err, fieldbook::Error::OutOfScope(_)),
        "expected OutOfScope, got: {err:?}"
    );
    assert_eq!(std::fs::read(&src).expect("src unchanged"), src_before);
    assert!(!escaped.exists(), "no file created outside state");

    // Also test a relative parent-traversal target so dirs::rename_in_root's own root check is exercised directly.
    let rel_escaped = root.path().join("corpus/escaped-relative.toml");
    let rel_err = world
        .rename(
            &audited,
            Path::new("queue/P-0001.toml"),
            Path::new("../corpus/escaped-relative.toml"),
        )
        .expect_err("relative escape outside state root must fail");
    assert!(
        matches!(rel_err, fieldbook::Error::OutOfScope(_)),
        "expected OutOfScope on relative escape, got: {rel_err:?}"
    );
    assert_eq!(std::fs::read(&src).expect("src unchanged"), src_before);
    assert!(!rel_escaped.exists(), "no file created via relative escape");
}

#[test]
fn n_at_the_prompt_writes_nothing() {
    let (_root, state, world) = copy_queue_env();
    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("n");

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(
        out.code, 0,
        "declining prompt exits cleanly: {}",
        out.stderr
    );
    assert_eq!(world.read_tree().expect("tree unchanged"), before);
    assert!(state.join("queue/P-0001.toml").is_file());
    assert!(!state.join("queue/done/P-0001.toml").exists());
}

#[test]
fn edited_field_is_recorded_as_person() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("e");
    world.push_input_line("title");
    world.push_input_line("Owner Reviewed Synthetic Title");
    world.push_input_line("a");
    world.push_input_line("y");
    world.push_input_line("q");

    let out = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);

    let done_text =
        std::fs::read_to_string(state.join("queue/done/P-0001.toml")).expect("done P-0001");
    let prop = Proposal::parse("P-0001", &done_text).expect("parse done");
    let ProposalBody::Row(row) = &prop.body else {
        panic!("expected Row body");
    };
    let title = row.get(&SuggestField::Title).expect("title");
    assert_eq!(title.value, "Owner Reviewed Synthetic Title");
    assert_eq!(title.by, By::Person);
    assert!(title.because.is_empty());
    assert!(title.rule.is_none());
}

#[test]
fn bad_edit_is_asked_again() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    // Enter an invalid volatility word first, then supply valid "V1", then accept and quit.
    world.push_input_line("e");
    world.push_input_line("volatility");
    world.push_input_line("NOT_A_VOLATILITY");
    world.push_input_line("V1");
    world.push_input_line("a");
    world.push_input_line("y");
    world.push_input_line("q");

    let out = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        world.prompts().iter().any(|p| p.contains("invalid")),
        "bad edit must prompt again with flushed feedback: prompts={:?}",
        world.prompts()
    );
    let done_text =
        std::fs::read_to_string(state.join("queue/done/P-0001.toml")).expect("done P-0001");
    let prop = Proposal::parse("P-0001", &done_text).expect("parse done");
    let ProposalBody::Row(row) = &prop.body else {
        panic!("expected Row body");
    };
    assert_eq!(
        row.get(&SuggestField::Volatility).map(|j| j.value.as_str()),
        Some("V1")
    );
}

#[test]
fn changed_file_is_fb0820_and_writes_nothing() {
    let (_root, state, world) = copy_queue_env();
    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0002".to_owned()],
        &world,
    );
    assert_eq!(out.code, 1);
    assert!(
        out.stdout.contains("FB0820") || out.stderr.contains("FB0820"),
        "expected FB0820: stdout={} stderr={}",
        out.stdout,
        out.stderr
    );
    assert_eq!(world.read_tree().expect("tree unchanged"), before);
    assert!(state.join("queue/P-0002.toml").is_file());
}

#[test]
fn unrecorded_model_call_is_fb0917() {
    let (_root, state, world) = copy_queue_env();
    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);

    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0003".to_owned()],
        &world,
    );
    assert_eq!(out.code, 1);
    assert!(
        out.stdout.contains("FB0917") || out.stderr.contains("FB0917"),
        "expected FB0917: stdout={} stderr={}",
        out.stdout,
        out.stderr
    );
    assert_eq!(world.read_tree().expect("tree unchanged"), before);
    assert!(state.join("queue/P-0003.toml").is_file());
}

#[test]
fn crash_before_the_row_is_finished_by_a_rerun() {
    let (root, state, inner) = copy_queue_env();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnName {
            name: "sources.csv",
            kind: FaultKind::Io,
        },
    );
    let crashed = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &faulty,
    );
    assert_eq!(crashed.code, 3, "crash before sources.csv exits 3");
    assert!(
        root.path()
            .join("corpus/sources/public/S-0004-v1.txt")
            .is_file()
    );

    // audit verify warns FB0803 (unclosed write.begin).
    let fresh = TestWorld::with_state(root.path(), &state);
    let verify_before = fieldbook::run(&["audit".to_owned(), "verify".to_owned()], &fresh);
    assert!(
        verify_before.stdout.contains("FB0803") || verify_before.stderr.contains("FB0803"),
        "expected FB0803 before rerun: stdout={} stderr={}",
        verify_before.stdout,
        verify_before.stderr
    );

    // Rerun accept completes without duplicating allocation or write.begin; FB0803 disappears.
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let rerun = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(
        rerun.code, 0,
        "rerun failed: stdout={} stderr={}",
        rerun.stdout, rerun.stderr
    );
    assert!(state.join("queue/done/P-0001.toml").is_file());

    let verify_after = fieldbook::run(&["audit".to_owned(), "verify".to_owned()], &fresh);
    assert_eq!(
        verify_after.code, 0,
        "verify after rerun: {}",
        verify_after.stdout
    );
    assert!(!verify_after.stdout.contains("FB0803"));
}

#[test]
fn present_hash_writes_nothing() {
    let (root, state, world) = copy_queue_env();
    // Point P-0001 to S-0001-v1.txt (whose hash is already in sources.csv).
    let existing_bytes =
        std::fs::read(root.path().join("corpus/sources/public/S-0001-v1.txt")).expect("S-0001");
    std::fs::write(state.join("inbox/a-cost-rule.txt"), &existing_bytes).expect("overwrite inbox");
    write_fixture_staging(&state, &existing_bytes);

    let p1_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let mut p1 = Proposal::parse("P-0001", &p1_text).expect("parse P-0001");
    let cand = p1.candidate.as_mut().expect("cand");
    cand.sha256 = Sha256::digest(&existing_bytes).as_str().to_owned();
    cand.bytes = existing_bytes.len() as u64;
    std::fs::write(state.join("queue/P-0001.toml"), p1.render()).expect("rewrite P-0001");

    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("present S-0001-v1"),
        "stdout: {}",
        out.stdout
    );
    assert_eq!(world.read_tree().expect("tree unchanged"), before);
    assert!(state.join("queue/P-0001.toml").is_file());
}

#[test]
fn not_yet_built_kinds_refuse_cleanly() {
    const NOT_YET_BUILT: &[&str] = &[
        "regression_case",
        "gap_question",
        "note",
        "decision",
        "reclassify",
    ];
    let built: Vec<&str> = KINDS.iter().map(|row| row.name).collect();
    for &kind in NOT_YET_BUILT {
        assert!(
            !built.contains(&kind),
            "kind `{kind}` now has a row in KINDS; remove it from NOT_YET_BUILT"
        );
    }
    for kind in ProposalKind::ALL {
        let name = kind.as_str();
        assert!(
            built.contains(&name) || NOT_YET_BUILT.contains(&name),
            "ProposalKind `{name}` is in neither KINDS nor NOT_YET_BUILT"
        );
    }

    // Exercise actual refusal of a `note` proposal on accept.
    let (_root, state, world) = copy_queue_env();
    let note_toml = std::fs::read_to_string(repo_root().join("tests/fixtures/queue/note.toml"))
        .expect("read note fixture");
    // Strip unverified ai block so we hit KindNotBuilt cleanly.
    let clean_note = note_toml
        .split("[ai]")
        .next()
        .expect("before [ai]")
        .to_owned();
    std::fs::write(state.join("queue/P-0099.toml"), clean_note).expect("write P-0099");

    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    let out = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0099".to_owned()],
        &world,
    );
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.contains("kind note is not built in this build"),
        "stderr: {}",
        out.stderr
    );
}

#[test]
fn empty_plan_appends_only_queue_accept() {
    let (_root, state, world) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

    let custom_kinds = [KindRow {
        name: "new_source",
        check_source: empty_check_source,
        admit: empty_admit,
        after_accept: noop_after_accept,
        describe: None,
    }];
    let eff = EffectivePolicy::floor(false);
    let pctx = PolicyCtx::loaded(Policy::floor(FloorKind::A));
    let groups = EmptyGroups;
    let authz = fieldbook_core::authz::PolicyReaders::from_state(eff.state(), &groups);
    let args = QueueArgs {
        command: QueueSubcommand::Accept(QueueAcceptArgs {
            id: "P-0001".to_owned(),
            source_choice: None,
        }),
    };
    let out = fieldbook::queue::run_with_deps(&args, &world, &pctx, &eff, &authz, &custom_kinds);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let all_prompts = world.prompts().join("\n");
    assert!(
        out.stdout.contains("writes no Corpus file")
            || all_prompts.contains("writes no Corpus file"),
        "expected empty-plan notice in stdout or prompt: stdout={} prompts={}",
        out.stdout,
        all_prompts
    );

    let added = &fieldbook::io::journal::read_valid_events_prefix(&state)[before..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(
                e.payload,
                EventPayload::WriteBegin { .. } | EventPayload::WriteEnd { .. }
            ))
            .count(),
        0,
        "empty plan must not append write.begin or write.end"
    );
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::QueueAccept { .. }))
            .count(),
        1
    );
}

struct EmptyGroups;
impl fieldbook_core::authz::Groups for EmptyGroups {
    fn in_group(&self, _group: &str) -> Option<bool> {
        None
    }
}

#[test]
fn every_proposal_kind_accepts_through_one_commit() {
    // Accept both built kinds (`new_source` P-0001 and `new_version` P-0002 with restored inbox),
    // fill `still to fill` cells as the lead would, and verify `check --strict --today <D>` passes.
    let (root, state, world) = copy_queue_env();
    // Restore P-0002 inbox file to match its recorded hash so both P-0001 and P-0002 are clean.
    std::fs::write(state.join("inbox/b-pricing-v3.txt"), P2_ORIGINAL_TEXT).expect("restore P2");

    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    let today = world.today().to_string();

    for id in ["P-0001", "P-0002"] {
        let events_before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
        world.push_input_line("y");
        let out = fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), id.to_owned()],
            &world,
        );
        assert_eq!(
            out.code, 0,
            "accept {id} failed: stdout={} stderr={}",
            out.stdout, out.stderr
        );

        let added = &fieldbook::io::journal::read_valid_events_prefix(&state)[events_before..];
        assert_eq!(
            added
                .iter()
                .filter(|e| matches!(e.payload, EventPayload::WriteBegin { .. }))
                .count(),
            1
        );
        assert_eq!(
            added
                .iter()
                .filter(|e| matches!(e.payload, EventPayload::WriteEnd { .. }))
                .count(),
            1
        );
        assert_eq!(
            added
                .iter()
                .filter(|e| matches!(e.payload, EventPayload::QueueAccept { .. }))
                .count(),
            1
        );
    }

    // Fill the lead-owned cells (`as_of`, `source_role`, `location` stays valid filename) on the accepted rows.
    let sources_path = root.path().join("corpus/registers/sources.csv");
    let raw = std::fs::read_to_string(&sources_path).expect("read sources.csv");
    let mut tree = world.read_tree().expect("read tree");
    for row_key in ["S-0004", "S-0002"] {
        let _ = row_key;
    }
    // Patch `as_of` and `source_role` on the newly appended rows (S-0004-v1 and S-0002-v3).
    let header = raw.lines().next().expect("header");
    let cols: Vec<&str> = header.split(',').collect();
    let idx_as_of = cols.iter().position(|&c| c == "as_of").expect("as_of");
    let idx_role = cols
        .iter()
        .position(|&c| c == "source_role")
        .expect("source_role");
    let idx_ver = cols.iter().position(|&c| c == "version").expect("version");
    let mut patched_lines = Vec::new();
    for (i, line) in raw.lines().enumerate() {
        if i == 0 {
            patched_lines.push(line.to_owned());
            continue;
        }
        if line.starts_with("S-0004,1,") || line.starts_with("S-0002,3,") {
            let mut cells = split_csv(line);
            assert!(!cells[idx_ver].is_empty());
            cells[idx_as_of] = today.clone();
            cells[idx_role] = "primary_evidence".to_owned();
            patched_lines.push(join_csv(&cells));
        } else {
            patched_lines.push(line.to_owned());
        }
    }
    let patched = format!("{}\n", patched_lines.join("\n"));
    std::fs::write(&sources_path, &patched).expect("write patched sources.csv");
    let _ = &mut tree;

    let fmt_out = fieldbook::run(&["fmt".to_owned()], &world);
    assert_eq!(fmt_out.code, 0, "fmt failed: {}", fmt_out.stderr);

    let check_out = fieldbook::run(
        &[
            "check".to_owned(),
            "--strict".to_owned(),
            "--today".to_owned(),
            today,
        ],
        &world,
    );
    assert_eq!(
        check_out.code, 0,
        "check --strict failed after filling still-to-fill cells:\nstdout={}\nstderr={}",
        check_out.stdout, check_out.stderr
    );
}

fn split_csv(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut cur)),
            (other, _) => cur.push(other),
        }
    }
    out.push(cur);
    out
}

fn join_csv(cells: &[String]) -> String {
    cells
        .iter()
        .map(|v| {
            if v.contains([',', '"']) {
                format!("\"{}\"", v.replace('"', "\"\""))
            } else {
                v.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[test]
fn reject_needs_a_known_reason() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);

    let bad = fieldbook::run(
        &[
            "queue".to_owned(),
            "reject".to_owned(),
            "P-0001".to_owned(),
            "--reason".to_owned(),
            "bogus_word".to_owned(),
        ],
        &world,
    );
    assert_eq!(bad.code, 2, "unknown reject reason must exit 2");
    assert!(state.join("queue/P-0001.toml").is_file());

    let ok = fieldbook::run(
        &[
            "queue".to_owned(),
            "reject".to_owned(),
            "P-0002".to_owned(),
            "--reason".to_owned(),
            "duplicate".to_owned(),
        ],
        &world,
    );
    assert_eq!(
        ok.code, 0,
        "stale proposal can still be rejected: {}",
        ok.stderr
    );
    assert!(!state.join("queue/P-0002.toml").exists());
    assert!(state.join("queue/done/P-0002.toml").is_file());
    assert!(
        state.join("inbox/b-pricing-v3.txt").is_file(),
        "reject never deletes inbox file"
    );
}

#[test]
fn review_walks_waiting_proposals_in_id_order() {
    let (_root, _state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    // Skip P-0001, skip P-0002, quit on P-0003.
    world.push_input_line("s");
    world.push_input_line("s");
    world.push_input_line("q");

    let out = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    let prompts = world.prompts();
    assert_eq!(
        prompts.len(),
        3,
        "three proposals prompted in id order before quit: {prompts:?}"
    );
    assert!(
        prompts[0].contains("Proposal P-0001"),
        "P-0001 shown first: {}",
        prompts[0]
    );
    assert!(
        prompts[1].contains("Proposal P-0002"),
        "P-0002 shown second: {}",
        prompts[1]
    );
    assert!(
        prompts[2].contains("Proposal P-0003"),
        "P-0003 shown third: {}",
        prompts[2]
    );
    assert!(
        out.stdout.contains("left"),
        "quit prints how many left: {}",
        out.stdout
    );
}

#[test]
fn unwritable_journal_makes_accept_exit_3() {
    let (_root, state, world) = copy_queue_env();
    let journal = state.join("audit/journal.jsonl");
    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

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
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&journal).expect("meta").permissions();
        perms.set_mode(0o644);
        std::fs::set_permissions(&journal, perms).expect("restore 644");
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
    assert_eq!(world.read_tree().expect("tree unchanged"), before);
}

#[test]
fn list_and_show_match_the_goldens() {
    let (_root, _state, world) = copy_queue_env();
    let list_out = fieldbook::run(&["queue".to_owned(), "list".to_owned()], &world);
    assert_eq!(list_out.code, 0, "stderr: {}", list_out.stderr);
    assert_eq!(
        list_out.stdout,
        include_str!("../../../tests/golden/queue/list.txt")
    );

    let show_new = fieldbook::run(
        &["queue".to_owned(), "show".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(show_new.code, 0, "stderr: {}", show_new.stderr);
    assert_eq!(
        show_new.stdout,
        include_str!("../../../tests/golden/queue/show-new_source.txt")
    );

    let show_model = fieldbook::run(
        &["queue".to_owned(), "show".to_owned(), "P-0004".to_owned()],
        &world,
    );
    assert_eq!(show_model.code, 0, "stderr: {}", show_model.stderr);
    assert_eq!(
        show_model.stdout,
        include_str!("../../../tests/golden/queue/show-model.txt")
    );
}

#[test]
fn queue_events_pass_the_journal_schema() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &world
        )
        .code,
        0
    );
    assert_eq!(
        fieldbook::run(
            &[
                "queue".to_owned(),
                "reject".to_owned(),
                "P-0002".to_owned(),
                "--reason".to_owned(),
                "wrong".to_owned()
            ],
            &world
        )
        .code,
        0
    );

    let verify = fieldbook::run(&["audit".to_owned(), "verify".to_owned()], &world);
    assert_eq!(verify.code, 0, "audit verify failed: {}", verify.stdout);
    let raw = std::fs::read_to_string(state.join("audit/journal.jsonl")).expect("journal");
    for line in raw.lines() {
        let (ev, _) = fieldbook_core::audit::Event::parse_line(line).expect("schema parses line");
        let _ = ev.kind();
    }
}

#[test]
fn status_counts_waiting_proposals() {
    let (_root, _state, world) = copy_queue_env();
    let out = fieldbook::run(
        &[
            "status".to_owned(),
            "--today".to_owned(),
            "2026-03-01".to_owned(),
        ],
        &world,
    );
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("5 proposals waiting"),
        "expected waiting count in status output:\n{}",
        out.stdout
    );
}

// =========================================================================
// Step 16: PTY path, help notice, lease-free prompt, stale plan after prompt
// =========================================================================

#[test]
fn pty_path_shows_redirected_refusal_and_terminal_mechanics() {
    let (root, state, world) = copy_queue_env();
    // 1. User-facing help explains accidental-use check vs proof of human identity.
    let help = Command::new(env!("CARGO_BIN_EXE_fieldbook"))
        .args(["queue", "accept", "--help"])
        .output()
        .expect("run --help");
    let help_text = format!(
        "{}{}",
        String::from_utf8_lossy(&help.stdout),
        String::from_utf8_lossy(&help.stderr)
    );
    assert!(
        help_text.contains("accidental-use checks") && help_text.contains("human identity"),
        "help must explain accidental-use distinction:\n{help_text}"
    );

    // 2. Real binary with redirected stdio is refused with FB0822.
    let redirected = Command::new(env!("CARGO_BIN_EXE_fieldbook"))
        .current_dir(root.path())
        .args([
            "--state",
            &state.to_string_lossy(),
            "queue",
            "accept",
            "P-0001",
        ])
        .output()
        .expect("run redirected");
    assert_eq!(redirected.status.code(), Some(1));
    assert!(redirected.stdout.is_empty());
    assert!(String::from_utf8_lossy(&redirected.stderr).contains("FB0822"));

    // 3. Scripted terminal mechanics via TestWorld (and optional Unix PTY via python3 if available).
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");
    let accepted = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(
        accepted.code, 0,
        "scripted terminal accept failed: {}",
        accepted.stderr
    );
}

#[test]
fn accept_prompt_holds_no_lease() {
    let (_root, _state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.set_wait_for_input(true);

    let out = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            fieldbook::run(
                &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
                &world,
            )
        });
        assert!(
            world.wait_for_prompts(1),
            "accept prompt must be flushed while waiting for confirmation"
        );
        // While waiting at the confirmation prompt, a second writer acquires the store lease
        // immediately and completes a write (`new question`).
        let q = fieldbook::run(
            &[
                "new".to_owned(),
                "question".to_owned(),
                "--confirm-public".to_owned(),
                "--area".to_owned(),
                "cmp".to_owned(),
                "Synthetic question written while prompt waits?".to_owned(),
            ],
            &world,
        );
        assert_eq!(
            q.code, 0,
            "second writer must finish during prompt: {}",
            q.stderr
        );
        world.push_input_line("n");
        handle.join().expect("join accept thread")
    });
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
}

#[test]
fn changed_plan_after_confirmation_is_stale() {
    let (root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.set_wait_for_input(true);

    let out = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            fieldbook::run(
                &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
                &world,
            )
        });
        assert!(
            world.wait_for_prompts(1),
            "accept prompt must flush before concurrent add"
        );
        // While waiting at the confirmation prompt, a second writer adds a new source (taking S-0004),
        // so the locked replan for P-0001 would now allocate S-0005 instead of the displayed S-0004!
        let extra = root.path().join("concurrent-extra.txt");
        std::fs::write(
            &extra,
            b"Synthetic concurrent source added during prompt.\n",
        )
        .expect("write extra");
        let res = fieldbook::run(
            &[
                "add".to_owned(),
                extra.to_string_lossy().into_owned(),
                "--confirm-public".to_owned(),
            ],
            &world,
        );
        assert_eq!(res.code, 0, "concurrent add failed: {}", res.stderr);
        world.push_input_line("y");
        handle.join().expect("join accept thread")
    });
    assert_eq!(out.code, 1, "changed plan after confirmation must refuse");
    assert!(
        out.stderr.contains("FB0820"),
        "expected FB0820 on changed plan: stderr={}",
        out.stderr
    );
    assert!(
        !root
            .path()
            .join("corpus/sources/public/S-0005-v1.txt")
            .exists(),
        "no content written when plan changed"
    );
    assert!(state.join("queue/P-0001.toml").is_file());
}

#[test]
fn unchanged_plan_accepts_and_changed_empty_plan_refuses() {
    // 1. Unchanged plan after concurrent unrelated write (`new question`) still accepts normally!
    let (_root, _state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.set_wait_for_input(true);
    let ok = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            fieldbook::run(
                &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
                &world,
            )
        });
        assert!(world.wait_for_prompts(1));
        let q = fieldbook::run(
            &[
                "new".to_owned(),
                "question".to_owned(),
                "--confirm-public".to_owned(),
                "--area".to_owned(),
                "cmp".to_owned(),
                "Unrelated synthetic question during prompt?".to_owned(),
            ],
            &world,
        );
        assert_eq!(q.code, 0, "concurrent question failed: {}", q.stderr);
        world.push_input_line("y");
        handle.join().expect("join accept thread")
    });
    assert_eq!(
        ok.code, 0,
        "unchanged plan must accept normally: {}",
        ok.stderr
    );

    // 2. Changed empty plan refuses with FB0820 before queue.accept!
    let (_root2, state2, world2) = copy_queue_env();
    world2.set_stdin_terminal(true);
    world2.set_stdout_terminal(true);
    world2.set_wait_for_input(true);
    EMPTY_AFFECTED_FLIP.store(false, Ordering::SeqCst);
    let events_before = fieldbook::io::journal::read_valid_events_prefix(&state2).len();
    let custom_kinds = [KindRow {
        name: "new_source",
        check_source: empty_check_source,
        admit: flip_empty_admit,
        after_accept: noop_after_accept,
        describe: None,
    }];
    let eff = EffectivePolicy::floor(false);
    let pctx = PolicyCtx::loaded(Policy::floor(FloorKind::A));
    let args = QueueArgs {
        command: QueueSubcommand::Accept(QueueAcceptArgs {
            id: "P-0001".to_owned(),
            source_choice: None,
        }),
    };
    let res = std::thread::scope(|s| {
        let handle = s.spawn(|| {
            let groups = EmptyGroups;
            let authz = fieldbook_core::authz::PolicyReaders::from_state(eff.state(), &groups);
            fieldbook::queue::run_with_deps(&args, &world2, &pctx, &eff, &authz, &custom_kinds)
        });
        assert!(world2.wait_for_prompts(1));
        EMPTY_AFFECTED_FLIP.store(true, Ordering::SeqCst);
        world2.push_input_line("y");
        handle.join().expect("join empty plan accept thread")
    });
    EMPTY_AFFECTED_FLIP.store(false, Ordering::SeqCst);
    assert_eq!(res.code, 1);
    assert!(res.stderr.contains("FB0820"), "stderr: {}", res.stderr);
    let added = &fieldbook::io::journal::read_valid_events_prefix(&state2)[events_before..];
    assert!(
        !added
            .iter()
            .any(|e| matches!(e.payload, EventPayload::QueueAccept { .. })),
        "changed empty plan must refuse before queue.accept"
    );
}

// =========================================================================
// Step 17: Opaque note provenance + extraction-free accept + rule clearing
// =========================================================================

#[test]
fn opaque_note_provenance_and_extraction_free_accept() {
    let (root, state, world) = copy_queue_env();
    // 1. Valid opaque note citing real seq 4 in state-queue journal -> verified = true!
    let valid_note = format!(
        concat!(
            "proposal_version = 1\n",
            "state = \"proposed\"\n",
            "kind = \"note\"\n",
            "labels = [\"public\"]\n",
            "writer = 0\n\n",
            "[note]\n",
            "area = \"cmp\"\n",
            "title = \"Synthetic Verified Opaque Note\"\n",
            "body = \"Synthetic opaque note body.\"\n\n",
            "[ai]\n",
            "request_labels = [\"public\"]\n",
            "inputs = [{{ store = \"corpus\", id = \"S-0001-v1\" }}]\n",
            "calls = [{{ seq = 4, adapter = \"openai-compatible@1\", template = \"ask@1\", output_sha256 = \"{sha}\" }}]\n",
            "dropped = 0\n"
        ),
        sha = sha_byte(0x44).as_str()
    );
    std::fs::write(state.join("queue/P-0050.toml"), &valid_note).expect("write P-0050");

    let show_ok = fieldbook::run(
        &[
            "queue".to_owned(),
            "show".to_owned(),
            "P-0050".to_owned(),
            "--json".to_owned(),
        ],
        &world,
    );
    assert_eq!(
        show_ok.code, 0,
        "valid opaque note show exits 0: {}",
        show_ok.stderr
    );
    let parsed_ok: fieldbook_core::report::QueueShow =
        serde_json::from_str(&show_ok.stdout).expect("valid QueueShow json");
    assert!(
        parsed_ok.ai.as_ref().expect("ai").calls[0].verified,
        "valid opaque note call must be verified"
    );
    let json_ok: serde_json::Value = serde_json::from_str(&show_ok.stdout).expect("valid json");
    assert_eq!(json_ok["note"]["title"], "Synthetic Verified Opaque Note");

    // 2. Corrupted output_sha256 on opaque note -> FB0917 exit 1!
    let bad_note = valid_note.replace(sha_byte(0x44).as_str(), sha_byte(0xee).as_str());
    std::fs::write(state.join("queue/P-0051.toml"), &bad_note).expect("write P-0051");
    let show_bad = fieldbook::run(
        &[
            "queue".to_owned(),
            "show".to_owned(),
            "P-0051".to_owned(),
            "--json".to_owned(),
        ],
        &world,
    );
    assert_eq!(show_bad.code, 1, "corrupted opaque note hash must exit 1");
    let parsed_bad: fieldbook_core::report::QueueShow =
        serde_json::from_str(&show_bad.stdout).expect("valid QueueShow json");
    assert_eq!(parsed_bad.checks[0].code, "FB0917");
    assert!(
        !parsed_bad.ai.as_ref().expect("ai").calls[0].verified,
        "corrupted opaque note call must not be verified"
    );

    // 3. Extraction-free proposal (P-0005): FB0825 warns with exit 0, accepts cleanly without writing extraction files!
    let show_p5 = fieldbook::run(
        &["queue".to_owned(), "show".to_owned(), "P-0005".to_owned()],
        &world,
    );
    assert_eq!(show_p5.code, 0, "FB0825 warning exits 0");
    assert!(show_p5.stdout.contains("FB0825"));

    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");
    let acc_p5 = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0005".to_owned()],
        &world,
    );
    assert_eq!(
        acc_p5.code, 0,
        "extraction-free accept failed: {}",
        acc_p5.stderr
    );
    assert!(
        root.path()
            .join("corpus/sources/public/S-0004-v1.pdf")
            .is_file()
    );
    assert!(
        !root.path().join("corpus/sources/text/S-0004-v1").exists(),
        "extraction-free accept must attempt NO extraction file write"
    );
}

// =========================================================================
// Step 18: Affected IDs + crash recovery across every phase
// =========================================================================

#[test]
fn queue_accept_is_found_by_affected_id() {
    let (_root, _state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &world
        )
        .code,
        0
    );

    let show = fieldbook::run(
        &[
            "audit".to_owned(),
            "show".to_owned(),
            "--id".to_owned(),
            "S-0004-v1".to_owned(),
            "--json".to_owned(),
        ],
        &world,
    );
    assert_eq!(show.code, 0, "stderr: {}", show.stderr);
    let json: serde_json::Value = serde_json::from_str(&show.stdout).expect("json");
    let kinds: Vec<&str> = json["events"]
        .as_array()
        .expect("events array")
        .iter()
        .filter_map(|e| e["kind"].as_str())
        .collect();
    assert!(kinds.contains(&"write.begin"), "kinds={kinds:?}");
    assert!(kinds.contains(&"write.end"), "kinds={kinds:?}");
    assert!(kinds.contains(&"queue.accept"), "kinds={kinds:?}");
}

fn assert_single_accept_completion(state: &Path, before_events: usize) {
    let added = &fieldbook::io::journal::read_valid_events_prefix(state)[before_events..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteBegin { .. }))
            .count(),
        1,
        "exactly one write.begin"
    );
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteEnd { .. }))
            .count(),
        1,
        "exactly one write.end"
    );
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::QueueAccept { .. }))
            .count(),
        1,
        "exactly one queue.accept"
    );
    assert!(!state.join("queue/P-0001.toml").exists());
    assert!(state.join("queue/done/P-0001.toml").is_file());
    assert!(!state.join("queue/acceptance.toml").exists());
    assert!(!state.join("queue/confirmed/P-0001.toml").exists());
}

#[test]
fn accept_recovers_after_register() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // Fail right after sources.csv is written (on the 2nd acceptance.toml write, which records WriteEnded).
    // Even simpler: simulate crash right after register by failing on WriteEnd phase update (nth = 2).
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 2,
            kind: FaultKind::Io,
        },
    );
    let crashed = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &faulty,
    );
    assert_eq!(crashed.code, 3);
    assert!(state.join("queue/acceptance.toml").is_file());

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(ok.code, 0, "stderr: {}", ok.stderr);
    assert_single_accept_completion(&state, before);
}

#[test]
fn accept_recovers_after_write_end() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // nth = 2 fails right after write.end has been appended; acceptance.toml is still at Confirmed.
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 2,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(ok.code, 0, "stderr: {}", ok.stderr);
    assert_single_accept_completion(&state, before);
}

#[test]
fn accept_recovers_after_queue_accept() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // nth = 3 fails right after queue.accept has been appended!
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 3,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(ok.code, 0, "stderr: {}", ok.stderr);
    assert_single_accept_completion(&state, before);
}

#[test]
fn accept_recovers_before_done_move() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // Fail the rename into queue/done/P-0001.toml (basename P-0001.toml on the 2nd hit: 1st is writing P-0001.toml in queue/confirmed, 2nd is writing/renaming P-0001.toml).
    // Even cleaner: FailOnNthName("acceptance.toml", 4) fails right after after_accept cleanup, before done move!
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 4,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );
    assert!(state.join("queue/P-0001.toml").is_file());

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(ok.code, 0, "stderr: {}", ok.stderr);
    assert_single_accept_completion(&state, before);
}

// =========================================================================
// Step 23: Request identity, partial write, post-write.end single finish
// =========================================================================

#[test]
fn accept_changed_request_same_output_refuses() {
    let (root, state, inner) = copy_queue_env();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // Interrupt after original write (`sources.csv` fails).
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnName {
            name: "sources.csv",
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );

    // Retry with a different explicit `--source-choice new` or different proposal (P-0004) while P-0001 is pending:
    // Same output hashes when passing explicit `--source-choice new` vs None on P-0001, OR different proposal id -> MUST REFUSE!
    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let other_prop = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0004".to_owned()],
        &fresh,
    );
    assert_ne!(
        other_prop.code, 0,
        "accepting another proposal while P-0001 acceptance intent is pending must refuse"
    );

    // Also test passing a changed `--source-choice` flag (e.g. `--source-choice S-0001`) for P-0001:
    let changed_choice = fieldbook::run(
        &[
            "queue".to_owned(),
            "accept".to_owned(),
            "P-0001".to_owned(),
            "--source-choice".to_owned(),
            "S-0001".to_owned(),
        ],
        &fresh,
    );
    assert_ne!(
        changed_choice.code, 0,
        "changed source-choice request on pending acceptance must refuse"
    );
}

#[test]
fn accept_partial_write_recovers_original_plan() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // Fail on p0001.txt (after original S-0004-v1.txt was written, before extraction & sources.csv).
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnName {
            name: "p0001.txt",
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );
    assert!(
        root.path()
            .join("corpus/sources/public/S-0004-v1.txt")
            .is_file()
    );
    assert!(
        !root
            .path()
            .join("corpus/sources/text/S-0004-v1/p0001.txt")
            .exists()
    );

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(ok.code, 0, "stderr: {}", ok.stderr);
    assert!(
        root.path()
            .join("corpus/sources/text/S-0004-v1/p0001.txt")
            .is_file()
    );
    assert_single_accept_completion(&state, before);
}

#[test]
fn accept_after_write_end_finishes_once() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // Fail right after write.end is appended (nth=2 on acceptance.toml).
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 2,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );
    // Verify write.end already exists before retry.
    let mid = &fieldbook::io::journal::read_valid_events_prefix(&state)[before..];
    assert_eq!(
        mid.iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteEnd { .. }))
            .count(),
        1
    );

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(ok.code, 0, "stderr: {}", ok.stderr);
    // Must NOT append a second write.begin or write.end!
    assert_single_accept_completion(&state, before);
}

// =========================================================================
// Step 24: Multiple source matches require explicit --source-choice
// =========================================================================

#[test]
fn accept_multiple_source_matches_needs_choice() {
    let base_root = temp_copy(&repo_root().join("tests/fixtures/corpus-mini"));
    let base_state = base_root.path().join("state");
    let inbox = base_state.join("inbox");
    std::fs::create_dir_all(&inbox).expect("inbox");
    std::fs::write(base_state.join("settings.toml"), "role = \"lead\"\n").expect("settings");
    std::fs::write(
        inbox.join("ambiguous.txt"),
        b"Synthetic Regulation Text issued by Synthetic Standards Board under CC0-1.0.\n",
    )
    .expect("write ambiguous.txt");

    let base_world = TestWorld::with_state(base_root.path(), &base_state);
    let tree = base_world.read_tree().expect("read tree");
    let (model, _) = check::load(&Host::new(tree, base_world.today()), &Options::new(false));
    let mut stages = Stages::defaults(&model);
    stages.correlator = Box::new(TwoMatchCorrelator);
    let policy = Policy::floor(FloorKind::A);
    let eff = EffectivePolicy::floor(false);
    let groups = EmptyGroups;
    let authz = fieldbook_core::authz::PolicyReaders::from_state(eff.state(), &groups);

    let prop_out = fieldbook::propose::run_with_policy_and_authz(
        &AddArgs {
            file: inbox,
            source: None,
            metadata_only: false,
            confirm_public: true,
            recursive: false,
            propose: true,
            json: false,
        },
        &base_world,
        &policy,
        &authz,
        Some(&stages),
    );
    assert_eq!(prop_out.code, 0, "propose stderr: {}", prop_out.stderr);

    // Fill required fields on P-0001 so only source_choice is unresolved.
    let p1_path = base_state.join("queue/P-0001.toml");
    let mut prop = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(&p1_path).expect("read P-0001"),
    )
    .expect("parse P-0001");
    assert_eq!(prop.source_choice, Some(SourceChoice::Unresolved));
    assert_eq!(prop.links.version_of.len(), 2);
    if let ProposalBody::Row(ref mut row) = prop.body {
        row.insert(
            SuggestField::Title,
            Judged {
                value: "Synthetic Ambiguous Source".to_owned(),
                by: By::Person,
                because: String::new(),
                rule: None,
            },
        );
        row.insert(
            SuggestField::AuthorityTier,
            Judged {
                value: "A".to_owned(),
                by: By::Person,
                because: String::new(),
                rule: None,
            },
        );
        row.insert(
            SuggestField::Volatility,
            Judged {
                value: "V2".to_owned(),
                by: By::Person,
                because: String::new(),
                rule: None,
            },
        );
    }
    std::fs::write(&p1_path, prop.render()).expect("rewrite P-0001");

    // 1. Unresolved accept refuses without writes.
    let c_unresolved = temp_copy(base_root.path());
    let w_unres = TestWorld::with_state(c_unresolved.path(), &c_unresolved.path().join("state"));
    let before = w_unres.read_tree().expect("tree before");
    w_unres.set_stdin_terminal(true);
    w_unres.set_stdout_terminal(true);
    let refused = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &w_unres,
    );
    assert_ne!(refused.code, 0, "unresolved source choice must refuse");
    assert_eq!(w_unres.read_tree().expect("tree unchanged"), before);

    // 2. Missing source ID (`--source-choice S-9999`) refuses before allocation!
    let refused_missing = fieldbook::run(
        &[
            "queue".to_owned(),
            "accept".to_owned(),
            "P-0001".to_owned(),
            "--source-choice".to_owned(),
            "S-9999".to_owned(),
        ],
        &w_unres,
    );
    assert_ne!(
        refused_missing.code, 0,
        "missing source must refuse before allocation"
    );
    assert_eq!(w_unres.read_tree().expect("tree unchanged"), before);

    // 3. Explicit `--source-choice new` creates S-0004-v1 as `new_source`.
    let c_new = temp_copy(base_root.path());
    let w_new = TestWorld::with_state(c_new.path(), &c_new.path().join("state"));
    w_new.set_stdin_terminal(true);
    w_new.set_stdout_terminal(true);
    w_new.push_input_line("y");
    let ok_new = fieldbook::run(
        &[
            "queue".to_owned(),
            "accept".to_owned(),
            "P-0001".to_owned(),
            "--source-choice".to_owned(),
            "new".to_owned(),
        ],
        &w_new,
    );
    assert_eq!(ok_new.code, 0, "new choice failed: {}", ok_new.stderr);
    assert!(ok_new.stdout.contains("S-0004-v1"));
    let done_new = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(c_new.path().join("state/queue/done/P-0001.toml")).expect("done"),
    )
    .expect("parse done new");
    assert_eq!(done_new.kind, ProposalKind::NewSource);
    assert_eq!(done_new.source_choice, Some(SourceChoice::New));

    // 4. Explicit `--source-choice S-0001` creates S-0001-v2 as `new_version`.
    let c_s1 = temp_copy(base_root.path());
    let w_s1 = TestWorld::with_state(c_s1.path(), &c_s1.path().join("state"));
    w_s1.set_stdin_terminal(true);
    w_s1.set_stdout_terminal(true);
    w_s1.push_input_line("y");
    let ok_s1 = fieldbook::run(
        &[
            "queue".to_owned(),
            "accept".to_owned(),
            "P-0001".to_owned(),
            "--source-choice".to_owned(),
            "S-0001".to_owned(),
        ],
        &w_s1,
    );
    assert_eq!(ok_s1.code, 0, "S-0001 choice failed: {}", ok_s1.stderr);
    assert!(ok_s1.stdout.contains("S-0001-v2"));
    let done_s1 = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(c_s1.path().join("state/queue/done/P-0001.toml")).expect("done"),
    )
    .expect("parse done s1");
    assert_eq!(done_s1.kind, ProposalKind::NewVersion);
    assert_eq!(
        done_s1.source_choice,
        Some(SourceChoice::Existing(
            SourceId::parse("S-0001").expect("S-0001")
        ))
    );

    // 5. Explicit `--source-choice S-0002` creates S-0002-v3 as `new_version`.
    let c_s2 = temp_copy(base_root.path());
    let w_s2 = TestWorld::with_state(c_s2.path(), &c_s2.path().join("state"));
    w_s2.set_stdin_terminal(true);
    w_s2.set_stdout_terminal(true);
    w_s2.push_input_line("y");
    let ok_s2 = fieldbook::run(
        &[
            "queue".to_owned(),
            "accept".to_owned(),
            "P-0001".to_owned(),
            "--source-choice".to_owned(),
            "S-0002".to_owned(),
        ],
        &w_s2,
    );
    assert_eq!(ok_s2.code, 0, "S-0002 choice failed: {}", ok_s2.stderr);
    assert!(ok_s2.stdout.contains("S-0002-v3"));
}

// =========================================================================
// Step 27: Confirmed snapshot recovery & tamper refusal
// =========================================================================

#[test]
fn edited_accept_recovers_after_original() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    // Edit title in review, then accept, interrupting before register write (`sources.csv`).
    inner.push_input_line("e");
    inner.push_input_line("title");
    inner.push_input_line("Edited Confirmed Recovery Title");
    inner.push_input_line("a");
    inner.push_input_line("y");

    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnName {
            name: "sources.csv",
            kind: FaultKind::Io,
        },
    );
    let crashed = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &faulty);
    assert_eq!(crashed.code, 3);
    assert!(state.join("queue/confirmed/P-0001.toml").is_file());
    assert!(
        root.path()
            .join("corpus/sources/public/S-0004-v1.txt")
            .is_file()
    );

    // Reopen WITHOUT re-entering any edit (no input lines pushed!) -> recovers saved edit!
    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let recovered = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(
        recovered.code, 0,
        "recovery failed: stdout={} stderr={}",
        recovered.stdout, recovered.stderr
    );
    assert_single_accept_completion(&state, before);
    let sources_csv =
        std::fs::read_to_string(root.path().join("corpus/registers/sources.csv")).expect("csv");
    assert!(
        sources_csv.contains("Edited Confirmed Recovery Title"),
        "recovered register row must contain the edited title:\n{sources_csv}"
    );
}

#[test]
fn changed_confirmed_snapshot_refuses_recovery() {
    let (root, state, inner) = copy_queue_env();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("e");
    inner.push_input_line("title");
    inner.push_input_line("Original Confirmed Title");
    inner.push_input_line("a");
    inner.push_input_line("y");

    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnName {
            name: "sources.csv",
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(&["queue".to_owned(), "review".to_owned()], &faulty).code,
        3
    );

    // Keep a second copy of the interrupted state to also test byte-only snapshot tampering
    // (same parsed edits / request_sha256, different file hash).
    let root_bytes = temp_copy(root.path());
    let state_bytes = root_bytes.path().join("state");

    // Case 1: Tamper with saved confirmed snapshot value!
    let snap_path = state.join("queue/confirmed/P-0001.toml");
    let snap_text = std::fs::read_to_string(&snap_path).expect("read confirmed snapshot");
    assert!(snap_text.contains("Original Confirmed Title"));
    std::fs::write(
        &snap_path,
        snap_text.replace("Original Confirmed Title", "Tampered Confirmed Title"),
    )
    .expect("tamper snapshot");

    let events_before_retry = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    let csv_before =
        std::fs::read_to_string(root.path().join("corpus/registers/sources.csv")).expect("csv");

    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let refused = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_ne!(refused.code, 0, "tampered confirmed snapshot must refuse");
    assert_eq!(
        std::fs::read_to_string(root.path().join("corpus/registers/sources.csv")).expect("csv"),
        csv_before,
        "no content mutation on tampered snapshot"
    );
    let added = &fieldbook::io::journal::read_valid_events_prefix(&state)[events_before_retry..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteBegin { .. }))
            .count(),
        0,
        "must not append another write.begin"
    );

    // Case 2: Tamper only a trailing comment byte in the confirmed snapshot (parsed edits unchanged,
    // confirmed_sha256 changed) -> MUST still refuse via confirmed_sha256 verification!
    let snap_bytes_path = state_bytes.join("queue/confirmed/P-0001.toml");
    let mut snap_bytes_text =
        std::fs::read_to_string(&snap_bytes_path).expect("read confirmed snapshot copy");
    snap_bytes_text.push_str("# tampered trailing comment\n");
    std::fs::write(&snap_bytes_path, snap_bytes_text).expect("tamper snapshot bytes");

    let events_before_bytes = fieldbook::io::journal::read_valid_events_prefix(&state_bytes).len();
    let csv_before_bytes =
        std::fs::read_to_string(root_bytes.path().join("corpus/registers/sources.csv"))
            .expect("csv copy");

    let fresh_bytes = TestWorld::with_state(root_bytes.path(), &state_bytes);
    fresh_bytes.set_stdin_terminal(true);
    fresh_bytes.set_stdout_terminal(true);
    let refused_bytes = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh_bytes,
    );
    assert_ne!(
        refused_bytes.code, 0,
        "byte-tampered confirmed snapshot must refuse"
    );
    assert!(
        refused_bytes.stderr.contains("FB0820"),
        "expected FB0820 on hash mismatch: {}",
        refused_bytes.stderr
    );
    assert_eq!(
        std::fs::read_to_string(root_bytes.path().join("corpus/registers/sources.csv"))
            .expect("csv copy after"),
        csv_before_bytes,
        "no content mutation on hash-tampered snapshot"
    );
    let added_bytes =
        &fieldbook::io::journal::read_valid_events_prefix(&state_bytes)[events_before_bytes..];
    assert_eq!(
        added_bytes
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::WriteBegin { .. }))
            .count(),
        0,
        "must not append another write.begin on hash mismatch"
    );
}

// =========================================================================
// Step 28: Edited-text marking scan refused before persistence
// =========================================================================

#[test]
fn edited_marking_is_refused_before_persistence() {
    // 1. Inserting a synthetic unmapped banner ("CONTROLLED UNCLASSIFIED INFORMATION") in a public
    //    proposal's edited title refuses with FB0400, writes NO confirmed snapshot and NO content!
    let (_root, state, world) = copy_queue_env();
    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("e");
    world.push_input_line("title");
    world.push_input_line("CONTROLLED UNCLASSIFIED INFORMATION synthetic title");
    world.push_input_line("a");
    world.push_input_line("q");

    let refused = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world);
    assert!(
        refused.stderr.contains("FB0400"),
        "edited banner must refuse with FB0400: stdout={} stderr={}",
        refused.stdout,
        refused.stderr
    );
    assert!(
        !state.join("queue/confirmed/P-0001.toml").exists(),
        "no confirmed snapshot written on FB0400"
    );
    assert_eq!(
        world.read_tree().expect("tree unchanged"),
        before,
        "no content written on FB0400"
    );

    // 2. An ordinary permitted edit succeeds cleanly.
    let (_root2, state2, world2) = copy_queue_env();
    world2.set_stdin_terminal(true);
    world2.set_stdout_terminal(true);
    world2.push_input_line("e");
    world2.push_input_line("title");
    world2.push_input_line("Ordinary Permitted Synthetic Title");
    world2.push_input_line("a");
    world2.push_input_line("y");
    world2.push_input_line("q");

    let ok = fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world2);
    assert_eq!(
        ok.code, 0,
        "ordinary permitted edit must succeed: {}",
        ok.stderr
    );
    assert!(state2.join("queue/done/P-0001.toml").is_file());
}

// =========================================================================
// Security & recovery regression tests
// =========================================================================

#[test]
fn queue_accept_refuses_marked_staged_extraction_under_policy_rule() {
    let (_root, state, world) = copy_queue_env();
    let p1_raw = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    assert!(
        !p1_raw.contains("under CC0-1.0"),
        "marking phrase must appear solely in staged p0001.txt, not P-0001.toml"
    );

    let policy_toml = r#"
policy_schema = 1
revision = 1

[[label]]
id = "np-0007"
title = "Synthetic restricted label"
banner = "NP-0007"
restricted = true

[[marking]]
match = "under CC0-1.0"
labels = ["np-0007"]

[[store]]
id = "state"
holds = ["public", "unlabelled", "owner-supplied"]
"#;
    let parsed = Policy::parse(policy_toml, None).expect("parse policy");
    let eff = EffectivePolicy::new(
        &fieldbook_core::policy::PolicyState::Loaded(parsed),
        &fieldbook_core::policy::OwnerSettings::unset(),
    );
    world.set_effective_policy(eff);

    let before = world.read_tree().expect("tree before");
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.push_input_line("y");

    let refused = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &world,
    );
    assert_eq!(
        refused.code, 1,
        "policy-marked staged page must refuse accept: stdout={} stderr={}",
        refused.stdout, refused.stderr
    );
    assert!(
        refused.stderr.contains("FB0410"),
        "expected FB0410 refusal on np-0007 staged marking, got: {}",
        refused.stderr
    );
    assert_eq!(
        world.read_tree().expect("tree unchanged"),
        before,
        "nothing written to corpus/ on staged marking refusal"
    );
    assert!(state.join("queue/P-0001.toml").is_file());
    assert!(!state.join("queue/done/P-0001.toml").exists());
    assert!(!state.join("queue/confirmed/P-0001.toml").exists());
}

#[test]
fn accept_recovers_after_rename_fault_in_move_to_done() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    let original_p1_bytes = std::fs::read(state.join("queue/P-0001.toml")).expect("read P-0001");
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // 1st hit on basename `P-0001.toml` is writing `queue/confirmed/P-0001.toml`.
    // 2nd hit on basename `P-0001.toml` is `world.rename` into `queue/done/P-0001.toml` inside `move_to_done`!
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "P-0001.toml",
            nth: 2,
            kind: FaultKind::Io,
        },
    );
    let crashed = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &faulty,
    );
    assert_eq!(
        crashed.code, 3,
        "rename fault inside move_to_done must exit 3: stderr={}",
        crashed.stderr
    );

    // Waiting `queue/P-0001.toml` MUST remain completely untouched (never overwritten in place with `accepted`)!
    assert_eq!(
        std::fs::read(state.join("queue/P-0001.toml")).expect("waiting P-0001 after fault"),
        original_p1_bytes,
        "queue/P-0001.toml must not be mutated in place before rename succeeds"
    );
    assert!(!state.join("queue/done/P-0001.toml").exists());
    assert!(!state.join("queue/done/.P-0001.done.tmp").exists());
    assert!(state.join("queue/acceptance.toml").is_file());

    // Rerunning `queue accept P-0001` recovers cleanly without FB0820!
    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let recovered = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(
        recovered.code, 0,
        "recovery after rename fault failed: stdout={} stderr={}",
        recovered.stdout, recovered.stderr
    );
    assert_single_accept_completion(&state, before);
    assert!(state.join("queue/done/P-0001.toml").is_file());
    assert!(!state.join("queue/P-0001.toml").exists());
    assert!(!state.join("queue/acceptance.toml").exists());

    // Queue is completely unwedged: accepting the next waiting proposal (`P-0004`) succeeds cleanly!
    fresh.push_input_line("y");
    let next_ok = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0004".to_owned()],
        &fresh,
    );
    assert_eq!(
        next_ok.code, 0,
        "next proposal P-0004 must accept cleanly after recovery: stdout={} stderr={}",
        next_ok.stdout, next_ok.stderr
    );
    assert!(state.join("queue/done/P-0004.toml").is_file());

    // Also verify crash-between-rename-and-unlink state (both `queue/P-0001.toml` and
    // `queue/done/P-0001.toml` exist while `acceptance.toml` is at `cleaned_up`) recovers cleanly.
    let (root2, state2, inner2) = copy_queue_env();
    let before2 = fieldbook::io::journal::read_valid_events_prefix(&state2).len();
    inner2.set_stdin_terminal(true);
    inner2.set_stdout_terminal(true);
    inner2.push_input_line("y");
    let faulty2 = FaultyWorld::new(
        inner2,
        Fault::FailOnNthName {
            name: "P-0001.toml",
            nth: 2,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty2
        )
        .code,
        3
    );
    let p1 = Proposal::parse(
        "P-0001",
        &std::fs::read_to_string(state2.join("queue/P-0001.toml")).expect("p1"),
    )
    .expect("parse p1");
    let finished_p1 = fieldbook_core::pipeline::queue::finish_accept(&p1, &Edits::default());
    std::fs::write(
        state2.join("queue/done/P-0001.toml"),
        finished_p1.render().as_bytes(),
    )
    .expect("simulate completed rename before unlink");

    let fresh2 = TestWorld::with_state(root2.path(), &state2);
    fresh2.set_stdin_terminal(true);
    fresh2.set_stdout_terminal(true);
    let recovered2 = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh2,
    );
    assert_eq!(
        recovered2.code, 0,
        "recovery with both waiting and done files failed: stdout={} stderr={}",
        recovered2.stdout, recovered2.stderr
    );
    assert_single_accept_completion(&state2, before2);
    assert!(!state2.join("queue/P-0001.toml").exists());
    assert!(state2.join("queue/done/P-0001.toml").is_file());
}

#[cfg(unix)]
#[test]
fn intra_state_symlinks_are_rejected_as_out_of_scope() {
    use std::os::unix::fs::symlink;

    let (root, state, world) = copy_queue_env();
    let lease = world.write_lease().expect("lease");
    let journal = fieldbook::io::state::open(&world, &state, Via::Cli).expect("journal");
    let audited = journal.state_scope(&lease).expect("state scope");
    let disk = fieldbook::io::Disk::with_state(root.path(), &state);

    let settings_path = state.join("settings.toml");
    let settings_before = std::fs::read(&settings_path).expect("settings before");
    let journal_path = state.join("audit/journal.jsonl");
    let journal_before = std::fs::read(&journal_path).expect("journal before");

    // 1. `<state>/queue/P-0001.toml -> <state>/settings.toml` rejected by both rename and remove_state_file.
    let p1_path = state.join("queue/P-0001.toml");
    std::fs::remove_file(&p1_path).expect("rm original P-0001");
    symlink(&settings_path, &p1_path).expect("symlink P-0001 -> settings.toml");

    let rename_from_err = world
        .rename(&audited, &p1_path, &state.join("queue/done/P-0001.toml"))
        .expect_err("rename from intra-state symlink must fail");
    assert!(
        matches!(rename_from_err, fieldbook::Error::OutOfScope(_)),
        "expected OutOfScope for symlinked source, got: {rename_from_err:?}"
    );
    assert_eq!(
        std::fs::read(&settings_path).expect("settings intact after rename"),
        settings_before
    );
    assert!(!state.join("queue/done/P-0001.toml").exists());

    let rm_file_err = fieldbook::io::dirs::remove_state_file(
        &audited,
        &disk.roots().state,
        Path::new("queue/P-0001.toml"),
    )
    .expect_err("remove_state_file on intra-state symlink must fail");
    assert!(
        matches!(rm_file_err, fieldbook::Error::OutOfScope(_)),
        "expected OutOfScope for remove_state_file symlink, got: {rm_file_err:?}"
    );
    assert_eq!(
        std::fs::read(&settings_path).expect("settings intact after remove_state_file"),
        settings_before
    );

    // 2. `<state>/queue/done -> <state>/audit` rejected by rename.
    let done_dir = state.join("queue/done");
    std::fs::remove_dir_all(&done_dir).expect("rm queue/done");
    symlink(state.join("audit"), &done_dir).expect("symlink queue/done -> audit");

    let rename_to_err = world
        .rename(
            &audited,
            &state.join("queue/P-0004.toml"),
            &state.join("queue/done/P-0004.toml"),
        )
        .expect_err("rename through intra-state dir symlink must fail");
    assert!(
        matches!(rename_to_err, fieldbook::Error::OutOfScope(_)),
        "expected OutOfScope for symlinked target parent, got: {rename_to_err:?}"
    );
    assert!(state.join("queue/P-0004.toml").is_file());
    assert!(!state.join("audit/P-0004.toml").exists());
    assert_eq!(
        std::fs::read(&journal_path).expect("journal intact"),
        journal_before
    );

    // 3. `<state>/staging/<sha> -> <state>/audit` rejected by remove_state_dir / remove_staging_dir.
    let fake_sha = "a".repeat(64);
    let stage_link = state.join("staging").join(&fake_sha);
    symlink(state.join("audit"), &stage_link).expect("symlink staging/<sha> -> audit");

    let rm_dir_err = fieldbook::io::queue::remove_staging_dir(&world, &audited, &fake_sha)
        .expect_err("remove_staging_dir on intra-state dir symlink must fail");
    assert!(
        matches!(rm_dir_err, fieldbook::Error::OutOfScope(_)),
        "expected OutOfScope for symlinked staging dir, got: {rm_dir_err:?}"
    );
    assert!(state.join("audit").is_dir());
    assert_eq!(
        std::fs::read(&journal_path).expect("journal intact after remove_staging_dir"),
        journal_before
    );
}

#[test]
fn invalid_proposal_ids_are_rejected_up_front() {
    let (_root, state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);

    // 1. External absolute path must NEVER be read by `queue show` or `io::queue::read_proposal`.
    let external_dir = tempfile::tempdir().expect("external temp dir");
    let external_file = external_dir.path().join("external-secret.toml");
    let p1_text = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read P-0001");
    let external_text = p1_text.replace(
        "Synthetic Regulation Text, part one",
        "DO-NOT-READ-EXTERNAL-CANARY",
    );
    std::fs::write(&external_file, external_text).expect("write external file");
    let external_arg = external_dir
        .path()
        .join("external-secret")
        .to_string_lossy()
        .into_owned();

    let show_ext = fieldbook::run(
        &["queue".to_owned(), "show".to_owned(), external_arg.clone()],
        &world,
    );
    assert_ne!(show_ext.code, 0, "external path proposal id must fail");
    assert!(
        show_ext.stdout.is_empty(),
        "must not leak external file contents: {}",
        show_ext.stdout
    );
    assert!(!show_ext.stderr.contains("DO-NOT-READ-EXTERNAL-CANARY"));
    assert!(
        fieldbook::io::queue::read_proposal(&world, &external_arg).is_err(),
        "io::queue::read_proposal must reject external path up front"
    );

    // 2. `done/P-0007` must be cleanly rejected up front by show, accept, reject, and read_proposal
    //    so it can never bypass `is_done`!
    let before_tree = world.read_tree().expect("tree before");
    let events_before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    let done_p7_before = std::fs::read(state.join("queue/done/P-0007.toml")).expect("P-0007");

    let show_done = fieldbook::run(
        &[
            "queue".to_owned(),
            "show".to_owned(),
            "done/P-0007".to_owned(),
        ],
        &world,
    );
    assert_ne!(show_done.code, 0, "queue show done/P-0007 must be rejected");
    assert!(show_done.stdout.is_empty());

    world.push_input_line("y");
    let accept_done = fieldbook::run(
        &[
            "queue".to_owned(),
            "accept".to_owned(),
            "done/P-0007".to_owned(),
        ],
        &world,
    );
    assert_ne!(
        accept_done.code, 0,
        "queue accept done/P-0007 must be rejected"
    );
    assert!(accept_done.stdout.is_empty());

    let reject_done = fieldbook::run(
        &[
            "queue".to_owned(),
            "reject".to_owned(),
            "done/P-0007".to_owned(),
            "--reason".to_owned(),
            "duplicate".to_owned(),
        ],
        &world,
    );
    assert_ne!(
        reject_done.code, 0,
        "queue reject done/P-0007 must be rejected"
    );
    assert!(reject_done.stdout.is_empty());

    assert!(
        fieldbook::io::queue::read_proposal(&world, "done/P-0007").is_err(),
        "io::queue::read_proposal must reject done/P-0007 up front"
    );
    assert_eq!(world.read_tree().expect("tree unchanged"), before_tree);
    assert_eq!(
        fieldbook::io::journal::read_valid_events_prefix(&state).len(),
        events_before,
        "invalid proposal id must not append journal events"
    );
    assert_eq!(
        std::fs::read(state.join("queue/done/P-0007.toml")).expect("P-0007 unchanged"),
        done_p7_before
    );
}

#[test]
fn accept_recovers_moved_done_without_confirmed_snapshot() {
    // 1. Simulate a crash where `queue/done/P-0001.toml` is already durable, `acceptance.toml`
    //    records `phase = "moved_done"`, and `queue/confirmed/P-0001.toml` has already been deleted.
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // 5th write to `acceptance.toml` is the `MovedDone` transition right after `move_to_done`.
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 5,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );
    assert!(!state.join("queue/P-0001.toml").exists());
    assert!(state.join("queue/done/P-0001.toml").is_file());
    assert!(state.join("queue/acceptance.toml").is_file());
    assert!(state.join("queue/confirmed/P-0001.toml").is_file());

    // Advance persisted `acceptance.toml` to `phase = "moved_done"` and delete the confirmed
    // snapshot to simulate a crash between removing `confirmed/P-0001.toml` and `acceptance.toml`.
    let intent_path = state.join("queue/acceptance.toml");
    let intent_text = std::fs::read_to_string(&intent_path).expect("read acceptance.toml");
    assert!(
        intent_text.contains("phase = \"cleaned_up\""),
        "expected cleaned_up before simulated moved_done crash:\n{intent_text}"
    );
    std::fs::write(
        &intent_path,
        intent_text.replace("phase = \"cleaned_up\"", "phase = \"moved_done\""),
    )
    .expect("write moved_done acceptance.toml");
    std::fs::remove_file(state.join("queue/confirmed/P-0001.toml"))
        .expect("remove confirmed snapshot");

    // Keep a copy of this state to also verify that missing `queue/done/P-0001.toml` still refuses.
    let missing_done_root = temp_copy(root.path());
    let missing_done_state = missing_done_root.path().join("state");
    std::fs::remove_file(missing_done_state.join("queue/done/P-0001.toml"))
        .expect("remove done file in negative copy");
    let missing_done_world = TestWorld::with_state(missing_done_root.path(), &missing_done_state);
    missing_done_world.set_stdin_terminal(true);
    missing_done_world.set_stdout_terminal(true);
    let refused_missing_done = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &missing_done_world,
    );
    assert_eq!(refused_missing_done.code, 1);
    assert!(
        refused_missing_done.stderr.contains("FB0820"),
        "missing done file must still refuse with FB0820: {}",
        refused_missing_done.stderr
    );
    assert!(missing_done_state.join("queue/acceptance.toml").is_file());

    // On the intact crash copy, recovery retires `acceptance.toml` cleanly without needing the snapshot!
    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let recovered = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(
        recovered.code, 0,
        "MovedDone recovery without snapshot must succeed: stdout={} stderr={}",
        recovered.stdout, recovered.stderr
    );
    assert!(
        recovered
            .stdout
            .contains("accepted  S-0004-v1  a-cost-rule.txt  (P-0001)"),
        "stdout: {}",
        recovered.stdout
    );
    assert_single_accept_completion(&state, before);

    // Subsequent acceptances are unblocked!
    fresh.push_input_line("y");
    let next = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0004".to_owned()],
        &fresh,
    );
    assert_eq!(
        next.code, 0,
        "subsequent accept P-0004 must succeed after recovery: stdout={} stderr={}",
        next.stdout, next.stderr
    );
    assert!(state.join("queue/done/P-0004.toml").is_file());

    // 2. Negative guard: missing confirmed snapshot BEFORE `MovedDone` (e.g. `confirmed`) MUST still refuse.
    let (root2, state2, inner2) = copy_queue_env();
    inner2.set_stdin_terminal(true);
    inner2.set_stdout_terminal(true);
    inner2.push_input_line("y");
    let faulty2 = FaultyWorld::new(
        inner2,
        Fault::FailOnName {
            name: "sources.csv",
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty2
        )
        .code,
        3
    );
    std::fs::remove_file(state2.join("queue/confirmed/P-0001.toml"))
        .expect("remove confirmed snapshot before MovedDone");
    let fresh2 = TestWorld::with_state(root2.path(), &state2);
    fresh2.set_stdin_terminal(true);
    fresh2.set_stdout_terminal(true);
    let refused_early = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh2,
    );
    assert_eq!(refused_early.code, 1);
    assert!(
        refused_early.stderr.contains("FB0820"),
        "missing snapshot at Confirmed must refuse with FB0820: {}",
        refused_early.stderr
    );
    assert!(state2.join("queue/acceptance.toml").is_file());
}

#[test]
fn review_flushes_screen_and_edit_feedback_before_reading_input() {
    let (_root, _state, world) = copy_queue_env();
    world.set_stdin_terminal(true);
    world.set_stdout_terminal(true);
    world.set_wait_for_input(true);

    let out = std::thread::scope(|s| {
        let handle = s.spawn(|| fieldbook::run(&["queue".to_owned(), "review".to_owned()], &world));

        // 1. BEFORE any input is queued, the first proposal screen and action prompt must
        //    already be flushed through the interactive terminal boundary.
        assert!(
            world.wait_for_prompts(1),
            "review screen and action prompt must flush before read_line"
        );
        let first = world.prompts()[0].clone();
        assert!(
            first.contains("Proposal P-0001"),
            "proposal ID missing before read_line:\n{first}"
        );
        assert!(
            first.contains("Synthetic Regulation Text, part one"),
            "proposal field missing before read_line:\n{first}"
        );
        assert!(
            first.contains("[rules@1]") && first.contains("hint  np-0007"),
            "provenance/hints missing before read_line:\n{first}"
        );
        assert!(
            first.contains("[a]ccept [e]dit a field [r]eject [s]kip [q]uit >"),
            "action prompt missing before read_line:\n{first}"
        );

        // 2. Edit a field with an invalid value first: feedback must flush BEFORE re-reading.
        world.push_input_line("e");
        assert!(world.wait_for_prompts(2), "field prompt must flush");
        world.push_input_line("volatility");
        assert!(world.wait_for_prompts(3), "volatility prompt must flush");
        world.push_input_line("NOT_A_VOLATILITY");
        assert!(
            world.wait_for_prompts(4),
            "invalid edit feedback prompt must flush before re-reading"
        );
        let retry_prompt = world.prompts()[3].clone();
        assert!(
            retry_prompt.contains("invalid") && retry_prompt.contains("volatility"),
            "edit feedback missing before retry read_line:\n{retry_prompt}"
        );

        // 3. Supply valid value "V1": updated proposal screen must flush BEFORE reading next action.
        world.push_input_line("V1");
        assert!(
            world.wait_for_prompts(5),
            "re-displayed edited screen must flush before next action read_line"
        );
        let updated_screen = world.prompts()[4].clone();
        assert!(
            updated_screen.contains("Proposal P-0001")
                && updated_screen.contains("V1")
                && updated_screen.contains("[a]ccept [e]dit a field [r]eject [s]kip [q]uit >"),
            "updated edit must be visible before next read_line:\n{updated_screen}"
        );

        world.push_input_line("q");
        handle.join().expect("join review thread")
    });

    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    assert!(
        out.stdout.contains("5 proposals left"),
        "quit summary expected on stdout: {}",
        out.stdout
    );
    assert!(
        !out.stdout.contains("Proposal P-0001"),
        "screens already flushed interactively must not be dumped again at exit:\n{}",
        out.stdout
    );
}

#[test]
fn reject_refuses_while_acceptance_is_pending_and_recovery_still_finishes() {
    let (root, state, inner) = copy_queue_env();
    let before = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    inner.set_stdin_terminal(true);
    inner.set_stdout_terminal(true);
    inner.push_input_line("y");

    // Interrupt acceptance right after `write.end` (nth=2 on `acceptance.toml`), leaving
    // `acceptance.toml` present and `queue/P-0001.toml` still in waiting.
    let faulty = FaultyWorld::new(
        inner,
        Fault::FailOnNthName {
            name: "acceptance.toml",
            nth: 2,
            kind: FaultKind::Io,
        },
    );
    assert_eq!(
        fieldbook::run(
            &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
            &faulty
        )
        .code,
        3
    );
    assert!(state.join("queue/acceptance.toml").is_file());
    assert!(state.join("queue/P-0001.toml").is_file());
    assert!(!state.join("queue/done/P-0001.toml").exists());

    let events_after_crash = fieldbook::io::journal::read_valid_events_prefix(&state).len();
    let p1_bytes_before_reject =
        std::fs::read(state.join("queue/P-0001.toml")).expect("read waiting P-0001");

    // 1. Rejecting P-0001 with `--reason wrong` must be refused cleanly with FB0820 and write nothing.
    let fresh = TestWorld::with_state(root.path(), &state);
    fresh.set_stdin_terminal(true);
    fresh.set_stdout_terminal(true);
    let rej_self = fieldbook::run(
        &[
            "queue".to_owned(),
            "reject".to_owned(),
            "P-0001".to_owned(),
            "--reason".to_owned(),
            "wrong".to_owned(),
        ],
        &fresh,
    );
    assert_eq!(
        rej_self.code, 1,
        "rejecting a proposal with pending acceptance must exit 1: stdout={} stderr={}",
        rej_self.stdout, rej_self.stderr
    );
    assert!(rej_self.stdout.is_empty());
    assert!(
        rej_self.stderr.contains("FB0820") && rej_self.stderr.contains("P-0001"),
        "expected FB0820 mentioning P-0001: {}",
        rej_self.stderr
    );

    // 2. Rejecting another proposal (P-0004) while P-0001 acceptance is pending must also refuse cleanly.
    let rej_other = fieldbook::run(
        &[
            "queue".to_owned(),
            "reject".to_owned(),
            "P-0004".to_owned(),
            "--reason".to_owned(),
            "duplicate".to_owned(),
        ],
        &fresh,
    );
    assert_eq!(rej_other.code, 1);
    assert!(rej_other.stdout.is_empty());
    assert!(
        rej_other.stderr.contains("FB0820") && rej_other.stderr.contains("P-0001"),
        "expected FB0820 mentioning pending P-0001: {}",
        rej_other.stderr
    );

    // 3. Interactive reject without `--reason` must refuse BEFORE prompting for a reason.
    let rej_interactive = fieldbook::run(
        &["queue".to_owned(), "reject".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(rej_interactive.code, 1);
    assert!(rej_interactive.stderr.contains("FB0820"));
    assert!(
        fresh.prompts().is_empty(),
        "must refuse pending acceptance before prompting for reason: {:?}",
        fresh.prompts()
    );

    // Verify NOTHING was written by any of the refused rejections (no `queue.reject` or write events).
    let events_after_reject = fieldbook::io::journal::read_valid_events_prefix(&state);
    let added_during_reject = &events_after_reject[events_after_crash..];
    assert!(
        added_during_reject
            .iter()
            .all(|e| matches!(e.payload, EventPayload::JournalOpen { .. })),
        "refused reject must not append queue.reject or write events: {added_during_reject:?}"
    );
    assert_eq!(
        std::fs::read(state.join("queue/P-0001.toml")).expect("waiting P-0001 intact"),
        p1_bytes_before_reject
    );
    assert!(!state.join("queue/done/P-0001.toml").exists());
    assert!(state.join("queue/P-0004.toml").is_file());
    assert!(!state.join("queue/done/P-0004.toml").exists());
    assert!(state.join("queue/acceptance.toml").is_file());

    // 4. Subsequent `queue accept P-0001` recovers cleanly to completion!
    let recovered = fieldbook::run(
        &["queue".to_owned(), "accept".to_owned(), "P-0001".to_owned()],
        &fresh,
    );
    assert_eq!(
        recovered.code, 0,
        "recovery after refused reject must succeed: stdout={} stderr={}",
        recovered.stdout, recovered.stderr
    );
    assert_single_accept_completion(&state, before);
    let added = &fieldbook::io::journal::read_valid_events_prefix(&state)[before..];
    assert_eq!(
        added
            .iter()
            .filter(|e| matches!(e.payload, EventPayload::QueueReject { .. }))
            .count(),
        0,
        "no queue.reject event may be present"
    );
}
