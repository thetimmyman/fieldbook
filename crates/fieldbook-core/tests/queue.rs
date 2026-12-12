//! Core unit and fuzz/mutation tests for `fieldbook_core::pipeline::queue` (`review-queue` step 14).

#![expect(
    clippy::expect_used,
    reason = "test helpers construct valid synthetic fixtures and unwrap them"
)]

#[path = "../../../tests/support/rng.rs"]
mod rng;

use std::collections::BTreeMap;

use fieldbook_core::labels::{LabelId, LabelSet};
use fieldbook_core::pipeline::admit::Edits;
use fieldbook_core::pipeline::candidate::SuggestField;
use fieldbook_core::pipeline::proposal::{
    CandidateMeta, ExtractionMeta, Judged, Links, Proposal, ProposalBody, ProposalHint,
    ProposalKind, ProposalState, SourceChoice,
};
use fieldbook_core::pipeline::queue::{
    Checks, Header, NOT_SUGGESTED_LINE, RejectReason, count_waiting, finish_accept, finish_reject,
    next_id, parse_header, remaining_cells, render_show,
};
use fieldbook_core::pipeline::suggest::{By, RuleKind, RuleRef};
use fieldbook_core::schema::table;
use rng::Rng;

fn sample_proposal() -> Proposal {
    let mut row = BTreeMap::new();
    row.insert(
        SuggestField::Title,
        Judged {
            value: "Synthetic Cost Rule".to_owned(),
            by: By::Rules,
            because: "Synthetic Cost Rule heading on page 1".to_owned(),
            rule: Some(RuleRef {
                id: "rule-title".to_owned(),
                kind: RuleKind::Phrase,
            }),
        },
    );
    row.insert(
        SuggestField::SourceKind,
        Judged {
            value: "primary_law".to_owned(),
            by: By::Rules,
            because: "Synthetic Regulation".to_owned(),
            rule: Some(RuleRef {
                id: "rule-law".to_owned(),
                kind: RuleKind::Phrase,
            }),
        },
    );

    Proposal {
        id: "P-0007".to_owned(),
        state: ProposalState::Proposed,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        writer: 0,
        origin: None,
        candidate: Some(CandidateMeta {
            file: "synthetic.txt".to_owned(),
            sha256: "a".repeat(64),
            bytes: 128,
        }),
        extraction: Some(ExtractionMeta {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 12,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(SourceChoice::New),
        body: ProposalBody::Row(row),
        links: Links::default(),
        hints: vec![ProposalHint {
            label: LabelId::parse("np-0007").expect("valid company label"),
            by: By::Rules,
            because: "matched synthetic hint".to_owned(),
        }],
        ai: None,
    }
}

#[test]
fn next_id_looks_in_queue_and_done() {
    let empty: &[&str] = &[];
    assert_eq!(next_id(empty).expect("empty"), "P-0001");
    assert_eq!(
        next_id(&[
            "P-0001".to_owned(),
            "P-0004".to_owned(),
            "P-0002".to_owned()
        ])
        .expect("gap does not reuse"),
        "P-0005"
    );
    assert_eq!(
        next_id(&[
            "P-0009.toml".to_owned(),
            "queue/done/P-0012.toml".to_owned()
        ])
        .expect("handles filenames and paths"),
        "P-0013"
    );
    assert!(next_id(&["P-9999".to_owned()]).is_err());
}

#[test]
fn count_waiting_counts_proposed_only() {
    let make = |id: &str, state: ProposalState| Header {
        id: id.to_owned(),
        state,
        kind: ProposalKind::NewSource,
        labels: LabelSet::public(),
        file: Some("a.txt".to_owned()),
        sha256: Some("b".repeat(64)),
        pages: Some(1),
        thin_pages: Some(0),
        title: None,
        spec: None,
    };
    let headers = vec![
        make("P-0001", ProposalState::Proposed),
        make("P-0002", ProposalState::Stale),
        make("P-0003", ProposalState::Accepted),
        make("P-0004", ProposalState::Rejected),
        make("P-0005", ProposalState::Proposed),
    ];
    assert_eq!(count_waiting(&headers), 2);
}

#[test]
fn header_is_read_without_the_body() {
    // Deliberately malformed `[row]` body that `Proposal::parse` rejects, while header keys are valid.
    let raw = format!(
        concat!(
            "proposal_version = 1\n",
            "state = \"proposed\"\n",
            "kind = \"new_source\"\n",
            "labels = [\"public\"]\n",
            "\n",
            "[candidate]\n",
            "file = \"synthetic.txt\"\n",
            "sha256 = \"{sha}\"\n",
            "bytes = 42\n",
            "\n",
            "[extraction]\n",
            "adapter = \"text@1\"\n",
            "method = \"plain-text\"\n",
            "pages = 3\n",
            "thin_pages = [2]\n",
            "\n",
            "[row.not_a_real_field]\n",
            "value = \"broken\"\n",
            "by = \"invalid-actor-shape\"\n",
            "because = \"never parsed by parse_header\"\n",
        ),
        sha = "c".repeat(64)
    );
    assert!(
        Proposal::parse("P-0001", &raw).is_err(),
        "full parser must reject invalid body"
    );
    let header = parse_header("P-0001", &raw).expect("parse_header must ignore body");
    assert_eq!(header.id, "P-0001");
    assert_eq!(header.state, ProposalState::Proposed);
    assert_eq!(header.kind, ProposalKind::NewSource);
    assert_eq!(header.file.as_deref(), Some("synthetic.txt"));
    assert_eq!(header.pages, Some(3));
    assert_eq!(header.thin_pages, Some(1));
}

#[test]
fn reject_reasons_are_the_five_words() {
    let words: Vec<&str> = RejectReason::ALL.iter().map(|r| r.word()).collect();
    assert_eq!(
        words,
        vec!["duplicate", "out_of_scope", "wrong", "unsafe", "other"]
    );
    for reason in RejectReason::ALL {
        assert_eq!(RejectReason::parse(reason.word()), Some(reason));
    }
    assert_eq!(RejectReason::parse("unknown"), None);
    assert_eq!(RejectReason::parse("DUPLICATE"), None);
    assert_eq!(RejectReason::parse(""), None);
}

#[test]
fn render_show_names_every_field_not_suggested() {
    let prop = sample_proposal();
    let shown = render_show(&prop, &Checks::default());
    assert!(
        shown.contains(NOT_SUGGESTED_LINE),
        "render_show must include the fixed not-suggested line:\n{shown}"
    );
    for field in [
        "source_role (stays unknown)",
        "source_family",
        "family_basis",
        "as_of",
        "lifecycle",
        "handling",
    ] {
        assert!(
            shown.contains(field),
            "expected `{field}` in render_show:\n{shown}"
        );
    }
    assert!(
        shown.contains(
            "Proposal P-0007  new_source  labels public  synthetic.txt  12 pages, 0 thin"
        )
    );
    assert!(shown.contains("hint  np-0007  matched synthetic hint"));
}

#[test]
fn finish_accept_marks_edited_fields_as_person() {
    let prop = sample_proposal();
    let mut edits = Edits::default();
    edits.fields.insert(
        SuggestField::Title,
        "Owner Edited Synthetic Title".to_owned(),
    );

    let accepted = finish_accept(&prop, &edits);
    assert_eq!(accepted.state, ProposalState::Accepted);
    let ProposalBody::Row(row) = &accepted.body else {
        panic!("expected Row body");
    };
    let title = row.get(&SuggestField::Title).expect("title present");
    assert_eq!(title.value, "Owner Edited Synthetic Title");
    assert_eq!(title.by, By::Person);
    assert!(title.because.is_empty(), "person edit clears because");
    assert!(title.rule.is_none(), "person edit clears rule metadata");

    let sk = row
        .get(&SuggestField::SourceKind)
        .expect("source_kind preserved");
    assert_eq!(sk.by, By::Rules);
    assert!(sk.rule.is_some());

    let rejected = finish_reject(&prop);
    assert_eq!(rejected.state, ProposalState::Rejected);
}

#[test]
fn remaining_cells_lists_empty_required_columns_and_location() {
    let header = fieldbook_core::schema::Register::Sources
        .columns()
        .iter()
        .map(|c| c.name)
        .collect::<Vec<_>>()
        .join(",");
    let build_row = |pairs: &[(&str, &str)]| {
        let cells: Vec<String> = fieldbook_core::schema::Register::Sources
            .columns()
            .iter()
            .map(|c| {
                let val = pairs
                    .iter()
                    .find(|(k, _)| *k == c.name)
                    .map_or("", |(_, v)| *v);
                if val.contains([',', '"']) {
                    format!("\"{}\"", val.replace('"', "\"\""))
                } else {
                    val.to_owned()
                }
            })
            .collect();
        let csv = format!("{header}\n{}\n", cells.join(","));
        let tbl = table::read(csv.as_bytes()).expect("parse synthetic sources row");
        tbl.rows.into_iter().next().expect("one row")
    };

    let sha = "a".repeat(64);
    let row = build_row(&[
        ("source_id", "S-0004"),
        ("version", "1"),
        ("tag", "synthetic-tag"),
        ("title", "Synthetic Title"),
        ("publisher", "Synthetic Board"),
        ("source_kind", "primary_law"),
        ("source_role", "unknown"),
        ("authority_tier", ""),
        ("licence", "Synthetic, no restrictions"),
        ("location", "S-0004-v1.txt"),
        ("sha256", &sha),
        ("published", ""),
        ("effective_from", ""),
        ("as_of", ""),
        ("retrieved", "2026-03-01"),
        ("lifecycle", "active"),
        ("volatility", "V2"),
        ("handling", "public"),
    ]);

    let missing = remaining_cells(&row);
    assert!(missing.contains(&"authority_tier"), "missing={missing:?}");
    assert!(missing.contains(&"as_of"), "missing={missing:?}");
    assert!(
        missing.contains(&"location"),
        "location is always listed until the lead replaces the filename: {missing:?}"
    );
    assert!(
        !missing.contains(&"title"),
        "filled required col not listed"
    );
    assert!(
        !missing.contains(&"source_id"),
        "filled required col not listed"
    );

    let non_tiered = build_row(&[
        ("source_id", "S-0004"),
        ("version", "1"),
        ("tag", "synthetic-tag"),
        ("title", "Synthetic Title"),
        ("publisher", "Synthetic Board"),
        ("source_kind", "benchmark"),
        ("source_role", "unknown"),
        ("authority_tier", ""),
        ("licence", "Synthetic, no restrictions"),
        ("location", "S-0004-v1.txt"),
        ("sha256", &sha),
        ("retrieved", "2026-03-01"),
        ("lifecycle", "active"),
        ("volatility", "V2"),
        ("handling", "public"),
    ]);
    let missing_non_tiered = remaining_cells(&non_tiered);
    assert!(missing_non_tiered.contains(&"location"));
}

#[test]
fn stale_state_in_a_file_is_read_as_stale() {
    let raw = format!(
        concat!(
            "proposal_version = 1\n",
            "state = \"stale\"\n",
            "kind = \"new_source\"\n",
            "labels = [\"public\"]\n",
            "\n",
            "[candidate]\n",
            "file = \"synthetic.txt\"\n",
            "sha256 = \"{sha}\"\n",
            "bytes = 12\n",
        ),
        sha = "d".repeat(64)
    );
    let hdr = parse_header("P-0002", &raw).expect("stale header parses");
    assert_eq!(hdr.state, ProposalState::Stale);
}

#[test]
fn random_and_mutated_bytes_never_panic() {
    let mut rng = Rng::new(1);
    for _ in 0..200 {
        let len = usize::try_from(rng.next_u64() % 513).unwrap_or(0);
        let bytes = rng.bytes(len);
        let text = String::from_utf8_lossy(&bytes);
        let _ = parse_header("P-0001", &text);
    }

    let fixture = include_str!("../../../tests/fixtures/state-queue/queue/P-0001.toml");
    let raw = fixture.as_bytes();
    assert!(!raw.is_empty());

    for i in 0..raw.len() {
        let mut flipped = raw.to_vec();
        flipped[i] ^= 0xff;
        let text = String::from_utf8_lossy(&flipped);
        let _ = parse_header("P-0001", &text);

        let mut deleted = raw.to_vec();
        deleted.remove(i);
        let text = String::from_utf8_lossy(&deleted);
        let _ = parse_header("P-0001", &text);
    }
}
