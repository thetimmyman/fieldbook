//! Offline proof that regulatory change evidence can enter the existing queue.
#![expect(
    clippy::expect_used,
    clippy::disallowed_methods,
    reason = "isolated fixture and queue checks"
)]

mod support;

use std::path::PathBuf;

use fieldbook_core::audit::Sha256;
use fieldbook_core::date::CivilDate;
use fieldbook_core::pipeline::proposal::{Proposal, ProposalState};
use fieldbook_core::pipeline::regulatory_watch::{Observation, Snapshot, WatchError, compare};
use support::{temp_copy, world::TestWorld};

const BASE: &str = include_str!("../../../tests/fixtures/regulatory-watch/baseline.txt");
const REVISED: &str = include_str!("../../../tests/fixtures/regulatory-watch/revised.txt");

fn date(s: &str) -> CivilDate {
    s.parse().expect("valid fixture date")
}

fn snapshot(body: &str) -> Snapshot<'_> {
    Snapshot {
        provision: "SYNTHETIC-FAR 00.000(a)",
        locator: "https://example.invalid/far/00.000#a",
        published: date("2026-10-01"),
        effective: date("2027-01-01"),
        scope: "new awards",
        text: body,
    }
}

#[test]
fn unavailable_and_unchanged_observations_emit_nothing() {
    let base = snapshot(BASE);
    assert!(matches!(
        compare(None, Observation::Retrieved(base)),
        Err(WatchError::MissingBaseline)
    ));
    assert!(matches!(
        compare(Some(base), Observation::Unavailable),
        Err(WatchError::Unavailable)
    ));
    assert!(matches!(
        compare(Some(base), Observation::Retrieved(snapshot(" \t\n"))),
        Err(WatchError::Incomplete)
    ));
    assert!(
        compare(Some(base), Observation::Retrieved(base))
            .expect("compare")
            .is_none()
    );
    let rewrapped = BASE
        .replace('\n', "\r\n")
        .replace("review memo", "review   memo");
    assert!(
        compare(Some(base), Observation::Retrieved(snapshot(&rewrapped)))
            .expect("compare")
            .is_none()
    );
    let other = Snapshot {
        provision: "SYNTHETIC-DFARS 000.000",
        ..base
    };
    assert!(matches!(
        compare(Some(base), Observation::Retrieved(other)),
        Err(WatchError::ProvisionMismatch)
    ));
}

#[test]
fn revision_is_proposed_once_and_never_certifies_a_corpus_claim() {
    let base = snapshot(BASE);
    let revised = Snapshot {
        published: date("2026-12-01"),
        effective: date("2027-03-01"),
        scope: "new awards only; excludes task orders under existing contracts",
        text: REVISED,
        ..base
    };
    let evidence = compare(Some(base), Observation::Retrieved(revised))
        .expect("compare")
        .expect("semantic revision");
    let packet = evidence.review_packet();
    assert!(BASE.contains("requires a review memo"));
    assert!(REVISED.contains("requires a review memo"));
    assert!(packet.contains("excludes task orders under existing contracts"));
    assert!(packet.contains("Effective: 2027-03-01"));
    assert!(packet.contains(Sha256::digest(BASE.as_bytes()).as_str()));
    assert!(packet.contains(Sha256::digest(REVISED.as_bytes()).as_str()));
    assert!(packet.contains("Review required; no claim has been verified"));
    let metadata_only = Snapshot {
        scope: revised.scope,
        ..base
    };
    assert!(
        compare(Some(base), Observation::Retrieved(metadata_only))
            .expect("compare")
            .is_some()
    );

    let date_only = Snapshot {
        effective: revised.effective,
        ..base
    };
    let date_evidence = compare(Some(base), Observation::Retrieved(date_only))
        .expect("compare")
        .expect("effective date alone is a change")
        .review_packet();
    assert!(date_evidence.contains("Effective: 2027-01-01"));
    assert!(date_evidence.contains("Effective: 2027-03-01"));

    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let root = temp_copy(&repo.join("tests/fixtures/corpus-mini"));
    let state = root.path().join("state");
    let inbox = state.join("inbox");
    std::fs::create_dir_all(&inbox).expect("create isolated inbox");
    std::fs::write(state.join("settings.toml"), "role = \"lead\"\n").expect("fixture settings");
    let claim_register = root.path().join("corpus/registers/claims.csv");
    let before = std::fs::read(&claim_register).expect("capture claim register");
    let world = TestWorld::with_state(root.path(), &state);
    std::fs::write(inbox.join("synthetic-change.txt"), packet).expect("fixture packet");
    let args = [
        "add".to_owned(),
        inbox.to_string_lossy().into_owned(),
        "--propose".to_owned(),
        "--confirm-public".to_owned(),
    ];
    let first = fieldbook::run(&args, &world);
    assert_eq!(first.code, 0, "first run: {}", first.stderr);
    assert!(
        first.stdout.contains("proposed  P-0001"),
        "{}",
        first.stdout
    );
    let second = fieldbook::run(&args, &world);
    assert_eq!(second.code, 0, "repeat: {}", second.stderr);
    assert!(
        second.stdout.contains("waiting   P-0001"),
        "{}",
        second.stdout
    );
    assert!(!state.join("queue/P-0002.toml").exists());
    let proposal = std::fs::read_to_string(state.join("queue/P-0001.toml")).expect("read proposal");
    assert_eq!(
        Proposal::parse("P-0001", &proposal)
            .expect("parse proposal")
            .state,
        ProposalState::Proposed
    );
    assert_eq!(
        before,
        std::fs::read(claim_register).expect("read claims after run")
    );
}
