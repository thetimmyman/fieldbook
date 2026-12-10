//! Desk Review queue page tests (`review-queue` steps 6a, 14, 25).

use std::collections::BTreeMap;

use fieldbook_core::report::{
    QueueCheckReport, QueueList, QueueListCounts, QueueListItem, QueuePreviewReason, QueueShow,
    QueueShowAi, QueueShowAiCall, QueueShowCandidate, QueueShowCompletion, QueueShowExtraction,
    QueueShowPreview, QueueShowPreviewFile, QueueShowRowField, QueueShowSourceChoice, ReportSource,
};
use fieldbook_render::csp::CSP_STATIC;
use fieldbook_render::desk::{frame, queue};

fn sample_list() -> QueueList {
    QueueList {
        report_version: 1,
        verb: "queue list".to_owned(),
        proposals: vec![
            QueueListItem {
                id: "P-0006".to_owned(),
                state: "accepted".to_owned(),
                kind: "new_source".to_owned(),
                labels: vec!["public".to_owned()],
                file: Some("done-accepted.txt".to_owned()),
                sha256: Some("6".repeat(64)),
                pages: Some(1),
                thin_pages: Some(0),
                title: None,
                spec: None,
            },
            QueueListItem {
                id: "P-0001".to_owned(),
                state: "proposed".to_owned(),
                kind: "new_source".to_owned(),
                labels: vec!["public".to_owned()],
                file: Some("waiting-first.txt".to_owned()),
                sha256: Some("1".repeat(64)),
                pages: Some(2),
                thin_pages: Some(0),
                title: None,
                spec: None,
            },
            QueueListItem {
                id: "P-0002".to_owned(),
                state: "stale".to_owned(),
                kind: "new_version".to_owned(),
                labels: vec!["public".to_owned()],
                file: Some("waiting-stale.txt".to_owned()),
                sha256: Some("2".repeat(64)),
                pages: Some(1),
                thin_pages: Some(0),
                title: None,
                spec: None,
            },
            QueueListItem {
                id: "P-0007".to_owned(),
                state: "rejected".to_owned(),
                kind: "new_source".to_owned(),
                labels: vec!["public".to_owned()],
                file: Some("done-rejected.txt".to_owned()),
                sha256: Some("7".repeat(64)),
                pages: None,
                thin_pages: None,
                title: None,
                spec: None,
            },
        ],
        counts: QueueListCounts {
            proposed: 1,
            accepted: 1,
            rejected: 1,
            stale: 1,
        },
        exit: 0,
    }
}

fn base_show(id: &str, state: &str) -> QueueShow {
    let mut row = BTreeMap::new();
    row.insert(
        "title".to_owned(),
        QueueShowRowField {
            value: "Synthetic Regulation Rule".to_owned(),
            by: "rules@1".to_owned(),
            because: "Synthetic Regulation Rule".to_owned(),
            rule: None,
        },
    );
    QueueShow {
        report_version: 1,
        verb: "queue show".to_owned(),
        id: id.to_owned(),
        state: state.to_owned(),
        kind: "new_source".to_owned(),
        labels: vec!["public".to_owned()],
        writer: 0,
        origin: None,
        candidate: Some(QueueShowCandidate {
            file: "sample.txt".to_owned(),
            sha256: "a".repeat(64),
            bytes: 120,
        }),
        extraction: Some(QueueShowExtraction {
            adapter: "plain@1".to_owned(),
            method: "plain".to_owned(),
            pages: 1,
            thin_pages: Vec::new(),
        }),
        source_choice: Some(QueueShowSourceChoice {
            kind: "new".to_owned(),
            id: None,
        }),
        checks: Vec::new(),
        preview: QueueShowPreview::Available {
            files: vec![
                QueueShowPreviewFile {
                    path: "corpus/sources/public/S-0004-v1.txt".to_owned(),
                    sha256: "a".repeat(64),
                    shown: "new file (120 bytes)".to_owned(),
                },
                QueueShowPreviewFile {
                    path: "corpus/registers/sources.csv".to_owned(),
                    sha256: "b".repeat(64),
                    shown: "append row S-0004-v1".to_owned(),
                },
            ],
            affected: vec!["corpus/S-0004-v1".to_owned()],
        },
        completion: None,
        row: Some(row),
        reclassify: None,
        links: None,
        hints: Vec::new(),
        ai: None,
        regression_case: None,
        gap_question: None,
        note: None,
        decision: None,
        exit: 0,
    }
}

fn assert_static_page(html: &str, nested: bool) {
    assert!(html.contains(&format!(
        "Content-Security-Policy\" content=\"{CSP_STATIC}\""
    )));
    assert!(!html.contains("style=\""), "no inline style attribute");
    assert!(!html.contains("onclick"), "no inline event handler");
    let expected_script = if nested {
        "<script src=\"../assets/app.js\" defer></script>"
    } else {
        "<script src=\"assets/app.js\" defer></script>"
    };
    assert!(html.contains(expected_script), "expected {expected_script}");
    let stripped = html.replace(expected_script, "");
    assert!(!stripped.contains("<script"), "no inline script tag");
}

#[test]
fn queue_page_lists_waiting_then_done() {
    let body = queue::render_list(&ReportSource::Ready(sample_list()));
    let html = frame::frame(queue::TITLE, "2026-03-01T12:00:00Z", &body);
    assert_static_page(&html, false);

    let pos_p1 = html.find("queue/P-0001.html").expect("P-0001 link");
    let pos_p2 = html.find("queue/P-0002.html").expect("P-0002 link");
    let pos_p6 = html.find("queue/P-0006.html").expect("P-0006 link");
    let pos_p7 = html.find("queue/P-0007.html").expect("P-0007 link");
    assert!(
        pos_p1 < pos_p2 && pos_p2 < pos_p6 && pos_p6 < pos_p7,
        "waiting rows (P-0001, P-0002) must precede completed rows (P-0006, P-0007)"
    );

    // Empty queue says "No proposals waiting."
    let empty_body = queue::render_list(&ReportSource::Missing);
    assert!(empty_body.contains("No proposals waiting."));

    // Unavailable queue shows safe diagnostic and no proposal text.
    let unavail = queue::render_list(&ReportSource::Unavailable {
        diagnostic: "queue unreadable".to_owned(),
    });
    assert!(unavail.contains("Review queue unavailable"));
    assert!(!unavail.contains("waiting-first.txt"));
}

#[test]
fn queue_detail_shows_checks_and_commands() {
    let mut show = base_show("P-0001", "proposed");
    show.checks.push(QueueCheckReport {
        check: "extraction".to_owned(),
        code: "FB0825".to_owned(),
        severity: "warning".to_owned(),
        seq: None,
    });
    let body = queue::render_detail(&ReportSource::Ready(show));
    let html = frame::frame_detail(
        &queue::detail_title("P-0001"),
        "2026-03-01T12:00:00Z",
        &body,
    );
    assert_static_page(&html, true);

    assert!(html.contains("FB0825"));
    let review_cmd = fieldbook_render::chip::quote("Review proposals", &[])
        .map_or_else(|e| panic!("{e}"), |c| c.command);
    assert!(html.contains(&review_cmd));
    assert!(html.contains("fieldbook queue accept P-0001"));
    assert!(html.contains("fieldbook queue reject P-0001 --reason &#60;word&#62;"));
    let pos_orig = html
        .find("corpus/sources/public/S-0004-v1.txt")
        .expect("original in preview");
    let pos_reg = html
        .find("corpus/registers/sources.csv")
        .expect("register in preview");
    assert!(
        pos_orig < pos_reg,
        "register row must appear last in preview"
    );

    // Completed proposal retains completion and offers NO acceptance chip.
    let mut done = base_show("P-0006", "accepted");
    done.preview = QueueShowPreview::Unavailable {
        reason: QueuePreviewReason::Completed,
    };
    done.completion = Some(QueueShowCompletion {
        outcome: "accepted".to_owned(),
        seq: Some(12),
        ids: vec!["corpus/S-0001-v1".to_owned()],
        source_choice: Some(QueueShowSourceChoice {
            kind: "new".to_owned(),
            id: None,
        }),
    });
    let done_html = queue::render_detail(&ReportSource::Ready(done));
    assert!(done_html.contains("Accepted"));
    assert!(done_html.contains("corpus/S-0001-v1"));
    assert!(!done_html.contains("fieldbook queue accept"));
}

#[test]
fn stale_proposal_shows_propose_it_again() {
    let mut show = base_show("P-0002", "stale");
    show.checks.push(QueueCheckReport {
        check: "source".to_owned(),
        code: "FB0820".to_owned(),
        severity: "error".to_owned(),
        seq: None,
    });
    show.preview = QueueShowPreview::Unavailable {
        reason: QueuePreviewReason::Stale,
    };
    show.exit = 1;

    let body = queue::render_detail(&ReportSource::Ready(show));
    let html = frame::frame_detail(
        &queue::detail_title("P-0002"),
        "2026-03-01T12:00:00Z",
        &body,
    );
    assert_static_page(&html, true);
    assert!(html.contains("Propose it again."));
    assert!(!html.contains("fieldbook queue accept"));
    let review_cmd = fieldbook_render::chip::quote("Review proposals", &[])
        .map_or_else(|e| panic!("{e}"), |c| c.command);
    assert!(!html.contains(&review_cmd));
}

#[test]
fn fb0917_shows_unverified_origin() {
    let mut show = base_show("P-0003", "proposed");
    show.checks.push(QueueCheckReport {
        check: "provenance".to_owned(),
        code: "FB0917".to_owned(),
        severity: "error".to_owned(),
        seq: Some(99),
    });
    show.preview = QueueShowPreview::Unavailable {
        reason: QueuePreviewReason::Refused,
    };
    show.ai = Some(QueueShowAi {
        request_labels: vec!["public".to_owned()],
        inputs: Vec::new(),
        calls: vec![QueueShowAiCall {
            seq: 99,
            adapter: "openai-compatible@1".to_owned(),
            template: "classify@1".to_owned(),
            output_sha256: "9".repeat(64),
            verified: false,
        }],
        dropped: 1,
    });
    show.exit = 1;

    let body = queue::render_detail(&ReportSource::Ready(show));
    let html = frame::frame_detail(
        &queue::detail_title("P-0003"),
        "2026-03-01T12:00:00Z",
        &body,
    );
    assert_static_page(&html, true);
    assert!(html.contains("unverified origin"));
    assert!(html.contains("Unverified origin · FB0917"));
    assert!(html.contains("Accept is refused until the origin resolves in the audit log."));
    assert!(
        !html.contains(">verified<"),
        "unverified call must never show verified chip"
    );
    assert!(!html.contains("fieldbook queue accept"));
}

#[test]
fn queue_page_goldens_are_static_and_csp_clean() {
    let list_golden = include_str!("../../../tests/golden/pages/queue.html");
    let detail_golden = include_str!("../../../tests/golden/pages/queue-detail.html");
    assert_static_page(list_golden, false);
    assert_static_page(detail_golden, true);
    assert!(list_golden.contains("queue/P-0001.html"));
    assert!(detail_golden.contains("fieldbook queue accept P-0001"));
}
