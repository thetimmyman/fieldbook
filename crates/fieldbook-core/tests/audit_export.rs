//! Tests for the pure audit export planner and verifier (`audit-export` steps 1 and 2).

#![expect(
    clippy::expect_used,
    reason = "integration tests assert pure plan and verification results"
)]

#[path = "../../../tests/support/rng.rs"]
mod rng;

use fieldbook_core::CivilDate;
use fieldbook_core::audit::export::{
    ExportArtifactKind, ExportError, ExportLine, Manifest, contiguous_export_coverage, is_uuid,
    parse_export_filename, plan_export, plan_export_range, verify_export, verify_export_bytes,
};
use fieldbook_core::audit::{
    Actor, Count, Event, EventEnvelope, EventPayload, Kind, Now, Principal, Role, Sha256, StoreId,
    StoreUid, Via, ZERO_HASH, chain::seal_body, sample_payload, split_hash_suffix,
};
use fieldbook_core::check::Code;
use rng::Rng;

fn now() -> Now {
    Now::new(
        CivilDate::parse("2026-03-01").expect("valid date"),
        12 * 3600,
    )
    .expect("valid time")
}

fn env() -> EventEnvelope {
    EventEnvelope::from_actor(
        &Actor::new(Principal::local(), Role::Lead, Via::Cli),
        StoreId::Corpus,
    )
}

fn line_for(kind: Kind, seq: u64, prev: &str) -> (ExportLine, Sha256) {
    let (line, hash) = sample_payload(kind, seq).format_line(seq, now(), &env(), prev);
    (
        ExportLine {
            seq,
            hash: hash.clone(),
            raw: format!("{line}\n"),
        },
        hash,
    )
}

fn three_lines() -> Vec<ExportLine> {
    let (first, h1) = line_for(Kind::JournalOpen, 1, ZERO_HASH);
    let (second, h2) = line_for(Kind::WriteBegin, 2, h1.as_str());
    let (third, _) = line_for(Kind::WriteEnd, 3, h2.as_str());
    vec![first, second, third]
}

fn sha(text: &str) -> Sha256 {
    Sha256::digest(text.as_bytes())
}

fn chain_id(lines: &[ExportLine]) -> Sha256 {
    lines
        .first()
        .map(|line| line.hash.clone())
        .unwrap_or_else(Sha256::zero)
}

fn plan(lines: &[ExportLine], since: u64) -> fieldbook_core::audit::export::ExportPlan {
    plan_export(
        lines,
        chain_id(lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        since,
        sha("policy"),
        "0.1.0",
    )
    .expect("plan")
}

#[test]
fn plan_selects_from_since_to_the_head() {
    let lines = three_lines();
    let planned = plan(&lines, 2);
    assert_eq!(planned.first_seq, 2);
    assert_eq!(planned.last_seq, 3);
    assert_eq!(planned.events(), 2);
    let expected: String = lines[1..].iter().map(|line| line.raw.as_str()).collect();
    assert_eq!(planned.bytes, expected.as_bytes());
}

#[test]
fn the_exported_bytes_are_the_journal_lines_byte_for_byte() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let expected: Vec<u8> = lines
        .iter()
        .flat_map(|line| line.raw.as_bytes().to_vec())
        .collect();
    assert_eq!(planned.bytes, expected);
}

#[test]
fn the_manifest_is_deterministic() {
    let lines = three_lines();
    let first = plan(&lines, 1).manifest_text();
    let second = plan(&lines, 1).manifest_text();
    assert_eq!(first, second);
}

#[test]
fn the_manifest_carries_the_store_uid() {
    let lines = three_lines();
    let uid = "11111111-2222-3333-4444-555555555555";
    let planned =
        plan_export(&lines, chain_id(&lines), 3, uid, 1, sha("policy"), "0.1.0").expect("plan");
    assert!(
        planned
            .manifest_text()
            .contains(&format!("store_uid = \"{uid}\""))
    );
}

#[test]
fn a_machine_without_a_company_store_exports_the_nil_uuid() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    assert!(
        planned
            .manifest_text()
            .contains("store_uid = \"00000000-0000-0000-0000-000000000000\"")
    );
}

#[test]
fn prev_is_the_hash_before_the_first_line_or_zeros() {
    let lines = three_lines();
    assert_eq!(plan(&lines, 1).prev.as_str(), ZERO_HASH);
    assert_eq!(plan(&lines, 2).prev, lines[0].hash);
}

#[test]
fn names_carry_chain_writer_and_range() {
    let lines = three_lines();
    let chain = chain_id(&lines);
    let planned = plan_export(
        &lines,
        chain.clone(),
        7,
        "00000000-0000-0000-0000-000000000000",
        2,
        sha("policy"),
        "0.1.0",
    )
    .expect("plan");
    let prefix = &chain.as_str()[..12.min(chain.as_str().len())];
    assert!(planned.file_name.contains("w7"));
    assert!(planned.file_name.contains(prefix));
    assert!(planned.file_name.ends_with("-000002-3.jsonl"));
    assert_eq!(
        planned.manifest_name,
        format!(
            "{}.manifest.toml",
            planned
                .file_name
                .strip_suffix(".jsonl")
                .expect("jsonl suffix")
        )
    );
}

#[test]
fn since_after_the_head_is_nothing_new() {
    let lines = three_lines();
    let err = plan_export(
        &lines,
        chain_id(&lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        4,
        sha("policy"),
        "0.1.0",
    )
    .expect_err("nothing new");
    assert_eq!(err, ExportError::NothingNew { last_seq: 3 });
}

#[test]
fn two_chains_get_different_names() {
    let lines = three_lines();
    let other = Sha256::digest(b"another chain");
    let first = plan_export(
        &lines,
        chain_id(&lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        1,
        sha("policy"),
        "0.1.0",
    )
    .expect("plan");
    let second = plan_export(
        &lines,
        other,
        0,
        "00000000-0000-0000-0000-000000000000",
        1,
        sha("policy"),
        "0.1.0",
    )
    .expect("plan");
    assert_ne!(first.file_name, second.file_name);
}

#[test]
fn verify_accepts_a_clean_export() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let findings = verify_export(&planned.manifest_text(), &planned.bytes, None, None);
    assert_eq!(findings, Vec::new());
}

#[test]
fn a_changed_byte_is_fb0800_naming_the_line() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let mut bytes = planned.bytes.clone();
    let second = planned.first_seq + 1;
    let offset = lines[0].raw.len() + 10;
    bytes[offset] = if bytes[offset] == b'x' { b'y' } else { b'x' };
    let findings = verify_export(&planned.manifest_text(), &bytes, None, None);
    assert!(
        findings
            .iter()
            .any(|finding| finding.code == Code::Fb0800 && finding.seq == second),
        "findings: {findings:?}"
    );
}

#[test]
fn a_truncated_copy_is_fb0802() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let truncated: String = lines[..2].iter().map(|line| line.raw.as_str()).collect();
    let findings = verify_export(&planned.manifest_text(), truncated.as_bytes(), None, None);
    assert!(
        findings.iter().any(|finding| finding.code == Code::Fb0802),
        "findings: {findings:?}"
    );
}

#[test]
fn a_manifest_with_an_unknown_key_is_refused() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let text = format!("{}evil = 1\n", planned.manifest_text());
    let findings = verify_export(&text, &planned.bytes, None, None);
    assert!(!findings.is_empty());
    assert!(findings.iter().any(|finding| finding.code == Code::Fb0802));
}

#[test]
fn a_line_with_a_free_text_key_is_fb0801() {
    let (first, h1) = line_for(Kind::JournalOpen, 1, ZERO_HASH);
    let (second_raw, _) =
        sample_payload(Kind::WriteBegin, 2).format_line(2, now(), &env(), h1.as_str());
    let (body, _) = split_hash_suffix(&second_raw).expect("sealed line");
    let with_note = format!("{body},\"note\":\"free text\"");
    let (sealed, sealed_hash) = seal_body(h1.as_str(), &with_note);
    let second = ExportLine {
        seq: 2,
        hash: sealed_hash,
        raw: format!("{sealed}\n"),
    };
    let lines = vec![first, second];
    let planned = plan(&lines, 1);
    let findings = verify_export(&planned.manifest_text(), &planned.bytes, None, None);
    assert!(
        findings
            .iter()
            .any(|finding| finding.code == Code::Fb0801 && finding.seq == 2),
        "findings: {findings:?}"
    );
}

#[test]
fn a_wrong_lines_hash_is_fb0802() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let text = planned
        .manifest_text()
        .replace(planned.lines_sha256.as_str(), ZERO_HASH);
    let findings = verify_export(&text, &planned.bytes, None, None);
    assert!(findings.iter().any(|finding| finding.code == Code::Fb0802));
}

#[test]
fn expect_head_is_checked_against_the_segment() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let manifest = planned.manifest_text();
    let good = verify_export(&manifest, &planned.bytes, Some(planned.head.as_str()), None);
    assert_eq!(good, Vec::new());
    let bad = verify_export(&manifest, &planned.bytes, Some(ZERO_HASH), None);
    assert!(bad.iter().any(|finding| finding.code == Code::Fb0802));
}

#[test]
fn a_manifest_with_a_bad_store_uid_is_fb0802() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let text = planned
        .manifest_text()
        .replace("00000000-0000-0000-0000-000000000000", "not-a-uuid");
    let findings = verify_export(&text, &planned.bytes, None, None);
    assert!(findings.iter().any(|finding| finding.code == Code::Fb0802));
}

#[test]
fn a_manifest_naming_a_path_instead_of_a_bare_file_is_fb0802() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let text = planned.manifest_text();
    let name = text
        .lines()
        .find_map(|line| line.strip_prefix("file = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("the manifest has a file line"))
        .to_owned();
    for bad in ["../x.jsonl", "/etc/passwd", "sub/x.jsonl", "C:\\x.jsonl"] {
        let changed = text.replace(&format!("file = \"{name}\""), &format!("file = \"{bad}\""));
        assert_ne!(changed, text);
        let findings = verify_export(&changed, &planned.bytes, None, None);
        assert!(
            findings.iter().any(|finding| finding.code == Code::Fb0802),
            "{bad} must be refused"
        );
    }
}

#[test]
fn verify_export_never_panics_on_random_and_mutated_bytes() {
    let mut rng = Rng::new(1);
    for index in 0..200usize {
        let len = index % 257;
        let manifest = String::from_utf8_lossy(&rng.bytes(len)).into_owned();
        let lines = rng.bytes(len);
        let _ = verify_export(&manifest, &lines, None, None);
    }

    let lines = three_lines();
    let planned = plan(&lines, 1);
    let manifest_text = planned.manifest_text();
    let manifest_bytes = manifest_text.as_bytes();
    for index in 0..manifest_bytes.len() {
        let mut mutated = manifest_bytes.to_vec();
        mutated[index] ^= 0xff;
        let _ = verify_export(
            &String::from_utf8_lossy(&mutated),
            &planned.bytes,
            None,
            None,
        );
        let mut deleted = manifest_bytes.to_vec();
        deleted.remove(index);
        let _ = verify_export(
            &String::from_utf8_lossy(&deleted),
            &planned.bytes,
            None,
            None,
        );
    }
    for index in 0..planned.bytes.len() {
        let mut mutated = planned.bytes.clone();
        mutated[index] ^= 0xff;
        let _ = verify_export(&manifest_text, &mutated, None, None);
        let mut deleted = planned.bytes.clone();
        deleted.remove(index);
        let _ = verify_export(&manifest_text, &deleted, None, None);
    }
}

#[test]
fn a_uuid_is_lower_case_eight_four_four_four_twelve() {
    assert!(is_uuid("00000000-0000-0000-0000-000000000000"));
    assert!(is_uuid("abcdef01-2345-6789-abcd-ef0123456789"));
    assert!(!is_uuid("ABCDEF01-2345-6789-abcd-ef0123456789"));
    assert!(!is_uuid("00000000-0000-0000-0000-00000000000"));
}

#[test]
fn single_event_export_verifies_cleanly() {
    let lines = three_lines();
    let only_first = plan_export_range(
        &lines,
        chain_id(&lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        1,
        1,
        sha("policy"),
        "0.1.0",
    )
    .expect("single first-event plan");
    assert_eq!(only_first.first_seq, 1);
    assert_eq!(only_first.last_seq, 1);
    assert_eq!(only_first.events(), 1);
    assert_eq!(
        verify_export(
            &only_first.manifest_text(),
            &only_first.bytes,
            Some(only_first.head.as_str()),
            Some(1),
        ),
        Vec::new()
    );

    let only_middle = plan_export_range(
        &lines,
        chain_id(&lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        2,
        2,
        sha("policy"),
        "0.1.0",
    )
    .expect("single middle-event plan");
    assert_eq!(only_middle.first_seq, 2);
    assert_eq!(only_middle.last_seq, 2);
    assert_eq!(only_middle.events(), 1);
    assert_eq!(
        verify_export(
            &only_middle.manifest_text(),
            &only_middle.bytes,
            Some(only_middle.head.as_str()),
            Some(2),
        ),
        Vec::new()
    );
}

#[test]
fn reversed_and_zero_manifest_ranges_are_refused() {
    let lines = three_lines();
    let single = plan_export_range(
        &lines,
        chain_id(&lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        3,
        3,
        sha("policy"),
        "0.1.0",
    )
    .expect("single event plan at seq 3");
    let manifest = single.manifest_text();

    let reversed = manifest.replace("last_seq = 3", "last_seq = 2");
    assert_ne!(reversed, manifest);
    let findings = verify_export(&reversed, &single.bytes, None, None);
    assert!(
        findings
            .iter()
            .any(|f| f.code == Code::Fb0802 && f.message.contains("less than first_seq")),
        "reversed bounds must be refused with FB0802, got: {findings:?}"
    );

    let zero_last = manifest.replace("last_seq = 3", "last_seq = 0");
    let findings = verify_export(&zero_last, &single.bytes, None, None);
    assert!(
        findings.iter().any(|f| f.code == Code::Fb0802),
        "last_seq = 0 must be refused with FB0802, got: {findings:?}"
    );
}

#[test]
fn malformed_manifest_utf8_is_refused() {
    let lines = three_lines();
    let planned = plan(&lines, 1);
    let mut raw_manifest = planned.manifest_text().into_bytes();
    // Inject invalid UTF-8 inside tool_version, which lossy decoding would otherwise accept.
    let needle = b"tool_version = \"0.1.0\"";
    let pos = raw_manifest
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("tool_version key");
    raw_manifest[pos + 17] = 0xff;

    let parse_err =
        Manifest::parse_bytes(&raw_manifest).expect_err("non-UTF-8 manifest must fail parsing");
    assert!(
        parse_err
            .iter()
            .any(|f| f.code == Code::Fb0802 && f.message.contains("UTF-8")),
        "findings: {parse_err:?}"
    );

    let findings = verify_export_bytes(&raw_manifest, &planned.bytes, None, None);
    assert!(
        findings
            .iter()
            .any(|f| f.code == Code::Fb0802 && f.message.contains("UTF-8")),
        "findings: {findings:?}"
    );
}

#[test]
fn final_event_sequence_mismatch_is_caught() {
    let (first, h1) = line_for(Kind::JournalOpen, 1, ZERO_HASH);
    // Seal a second line whose JSON seq is 99 instead of 2 while maintaining the hash chain
    // and matching manifest lines_sha256 and head.
    let (bad_second_raw, h2) =
        sample_payload(Kind::WriteBegin, 99).format_line(99, now(), &env(), h1.as_str());
    let second = ExportLine {
        seq: 2,
        hash: h2,
        raw: format!("{bad_second_raw}\n"),
    };
    let lines = vec![first, second];
    let planned = plan(&lines, 1);
    let findings = verify_export(&planned.manifest_text(), &planned.bytes, None, None);
    assert!(
        findings.iter().any(|f| f.code == Code::Fb0802),
        "mismatched final event sequence must fail with FB0802, got: {findings:?}"
    );
}

#[test]
fn malformed_line_boundaries_are_refused_by_planner_and_verifier() {
    let mut lines = three_lines();
    let valid = plan(&lines, 1);

    // Missing trailing line feed in segment bytes is refused by verify_export.
    let mut unterminated_bytes = valid.bytes.clone();
    unterminated_bytes.pop();
    let manifest_for_unterminated = valid.manifest_text().replace(
        valid.lines_sha256.as_str(),
        Sha256::digest(&unterminated_bytes).as_str(),
    );
    let findings = verify_export(&manifest_for_unterminated, &unterminated_bytes, None, None);
    assert!(
        findings
            .iter()
            .any(|f| f.code == Code::Fb0802 && f.message.contains("line feed")),
        "unterminated segment must fail with FB0802, got: {findings:?}"
    );

    // Missing trailing line feed on an ExportLine is refused by plan_export.
    lines[0].raw.pop();
    let err = plan_export(
        &lines,
        chain_id(&lines),
        0,
        "00000000-0000-0000-0000-000000000000",
        1,
        sha("policy"),
        "0.1.0",
    )
    .expect_err("unterminated line must fail planning");
    assert_eq!(err, ExportError::MalformedLine { seq: 1 });
}

fn export_event(seq: u64, from_seq: u64, to_seq: u64, seconds: u32) -> Event {
    let time =
        Now::new(CivilDate::parse("2026-03-01").expect("valid date"), seconds).expect("valid time");
    Event {
        seq,
        time,
        envelope: env(),
        payload: EventPayload::AuditExport {
            from_seq: Count::new(from_seq),
            to_seq: Count::new(to_seq),
            head: sha(&format!("head-{to_seq}")),
            policy: sha("policy"),
            store_uid: StoreUid::nil(),
        },
        hash: sha(&format!("event-{seq}")),
    }
}

#[test]
fn contiguous_export_coverage_advances_only_on_contiguous_prefix() {
    assert_eq!(contiguous_export_coverage(&[]), None);

    // Initial gapped export leaves contiguous coverage unset.
    let initial_gap = vec![export_event(10, 5, 8, 3600)];
    assert_eq!(contiguous_export_coverage(&initial_gap), None);

    // Valid prefix 1..=5 at t1, followed by gapped 9..=12 at t2: stays at (5, t1).
    let t1 = Now::new(CivilDate::parse("2026-03-01").expect("date"), 3600).expect("t1");
    let t3 = Now::new(CivilDate::parse("2026-03-01").expect("date"), 10_800).expect("t3");
    let t5 = Now::new(CivilDate::parse("2026-03-01").expect("date"), 18_000).expect("t5");
    let mut events = vec![export_event(6, 1, 5, 3600), export_event(13, 9, 12, 7200)];
    let cov = contiguous_export_coverage(&events).expect("prefix 1..=5");
    assert_eq!(cov.covered_to, 5);
    assert_eq!(cov.newest_time, t1);

    // Filling the gap 6..=8 at t3 bridges through 12 and advances freshness to t3.
    events.push(export_event(14, 6, 8, 10_800));
    let cov = contiguous_export_coverage(&events).expect("gap filled");
    assert_eq!(cov.covered_to, 12);
    assert_eq!(cov.newest_time, t3);

    // An interior partial re-export 1..=4 at t4 must not advance freshness beyond t3.
    events.push(export_event(15, 1, 4, 14_400));
    let cov = contiguous_export_coverage(&events).expect("interior ignored");
    assert_eq!(cov.covered_to, 12);
    assert_eq!(cov.newest_time, t3);

    // A full re-export 1..=12 at t5 updates freshness to t5.
    events.push(export_event(16, 1, 12, 18_000));
    let cov = contiguous_export_coverage(&events).expect("full re-export");
    assert_eq!(cov.covered_to, 12);
    assert_eq!(cov.newest_time, t5);
}

#[test]
fn parse_export_filename_validates_canonical_names() {
    let lines = three_lines();
    let chain = chain_id(&lines);
    let planned = plan_export(
        &lines,
        chain.clone(),
        2,
        "00000000-0000-0000-0000-000000000000",
        1,
        sha("policy"),
        "0.1.0",
    )
    .expect("plan");
    assert_eq!(
        parse_export_filename(&planned.file_name, 2, &chain),
        Some((1, 3, ExportArtifactKind::Segment))
    );
    assert_eq!(
        parse_export_filename(&planned.manifest_name, 2, &chain),
        Some((1, 3, ExportArtifactKind::Manifest))
    );
    assert_eq!(parse_export_filename(&planned.file_name, 1, &chain), None);
    let prefix = &chain.as_str()[..12];
    assert_eq!(
        parse_export_filename(&format!("journal-w2-{prefix}-000003-2.jsonl"), 2, &chain),
        None
    );
    assert_eq!(
        parse_export_filename(&format!("journal-w2-{prefix}-1-3.jsonl"), 2, &chain),
        None
    );
}
