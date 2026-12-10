//! The Review queue desk pages: `pages/queue.html` and `pages/queue/P-nnnn.html`
//! (`AD-17`, `review-queue` steps 6a, 25, 29).
//!
//! **Responsibility.** Render static HTML snapshots of [`QueueList`] and [`QueueShow`] reports
//! using the shared desk frame, RegisterTable, StatusChip, MetaRow, Panel, Fold and CommandChip.
//!
//! **Rules.** No I/O, no clock, no mutation, no inline scripts, no inline `style=""` attributes,
//! and no invented results. Every dynamic string is HTML-escaped. Acceptance chips appear only
//! for actionable waiting proposals.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use fieldbook_core::report::{
    JsonValue, QueueList, QueueListItem, QueuePreviewReason, QueueShow, QueueShowPreview,
    ReportSource,
};

use crate::chip;
use crate::desk::{chip_row, source_line, source_state_line};
use crate::links::escape_html;

/// The list page title and desk-header link text.
pub const TITLE: &str = "Review queue";

/// The list page path relative to the state folder.
pub const PATH: &str = "pages/queue.html";

/// The source summary shown on the list page.
pub const SOURCE: &str = "queue/ · queue/done/";

/// The parameterized detail route title in [`crate::desk::PAGES`].
pub const DETAIL_TITLE: &str = "Proposal detail";

/// The parameterized detail route pattern in [`crate::desk::PAGES`].
pub const DETAIL_PATH: &str = "pages/queue/P-nnnn.html";

/// Returns the concrete relative path for one proposal's detail page.
#[must_use]
pub fn detail_path(id: &str) -> String {
    format!("pages/queue/{id}.html")
}

/// Returns the page heading/title for one proposal's detail page.
#[must_use]
pub fn detail_title(id: &str) -> String {
    format!("Proposal {id}")
}

/// Renders the Review queue list page body from a [`QueueList`] report alone.
#[must_use]
pub fn render_list(source: &ReportSource<QueueList>) -> String {
    render_list_with_details(source, &[])
}

/// Renders the Review queue list page body from a [`QueueList`] report and optional per-proposal
/// [`QueueShow`] details (used by `status --page` to populate suggested titles and origins).
#[must_use]
pub fn render_list_with_details(
    source: &ReportSource<QueueList>,
    details: &[(&str, &QueueShow)],
) -> String {
    let mut out = source_line(SOURCE);
    out.push_str(&chip_row(&[
        "Propose sources from a folder",
        "Review proposals",
    ]));
    out.push('\n');

    match source {
        ReportSource::Missing => {
            out.push_str(&source_state_line(source, "No proposals waiting.", ""));
        }
        ReportSource::Unavailable { .. } => {
            out.push_str(&source_state_line(source, "", "Review queue unavailable"));
            out.push_str("<p>Read failed. No proposal data is shown.</p>\n");
        }
        ReportSource::Ready(list) => {
            let detail_map: BTreeMap<&str, &QueueShow> = details.iter().copied().collect();
            out.push_str(&ready_list(list, &detail_map));
        }
    }
    out
}

fn ready_list(list: &QueueList, details: &BTreeMap<&str, &QueueShow>) -> String {
    let mut out = String::new();
    out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Summary</h2></div><div class=\"panel-b\">\n");
    let _ = writeln!(
        out,
        "<p>{} proposed · {} stale · {} accepted · {} rejected</p>",
        list.counts.proposed, list.counts.stale, list.counts.accepted, list.counts.rejected
    );
    out.push_str("</div></section>\n");

    let mut waiting: Vec<&QueueListItem> = Vec::new();
    let mut done: Vec<&QueueListItem> = Vec::new();
    for item in &list.proposals {
        if item.state == "proposed" || item.state == "stale" {
            waiting.push(item);
        } else {
            done.push(item);
        }
    }

    if waiting.is_empty() {
        out.push_str("<p class=\"empty\">No proposals waiting.</p>\n");
    }

    if waiting.is_empty() && done.is_empty() {
        return out;
    }

    out.push_str(
        "<div class=\"table-wrap\"><table>\n<caption>Proposals in the review queue</caption>\n<thead><tr>",
    );
    for head in [
        "ID",
        "Kind",
        "Title",
        "State",
        "Labels",
        "Extraction",
        "Origin",
    ] {
        let _ = write!(out, "<th scope=\"col\">{head}</th>");
    }
    out.push_str("</tr></thead>\n<tbody>\n");

    for item in waiting.into_iter().chain(done) {
        let detail = details.get(item.id.as_str()).copied();
        let title = row_title(item, detail);
        let state_html = state_chip(&item.state);
        let labels = item.labels.join(", ");
        let extraction = match item.pages {
            Some(pages) => format!("{pages} pages, {} thin", item.thin_pages.unwrap_or(0)),
            None => "none".to_owned(),
        };
        let origin = row_origin(item, detail);
        let href = format!("queue/{}.html", item.id);

        let _ = writeln!(
            out,
            "<tr><td class=\"mono\"><a href=\"{}\">{}</a></td><td>{}</td><td>{}</td><td>{}</td><td class=\"mono\">{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(&href),
            escape_html(&item.id),
            escape_html(&item.kind),
            escape_html(&title),
            state_html,
            escape_html(&labels),
            escape_html(&extraction),
            escape_html(&origin)
        );
    }

    out.push_str("</tbody></table></div>\n");
    out
}

fn row_title(item: &QueueListItem, detail: Option<&QueueShow>) -> String {
    if let Some(show) = detail
        && let Some(row) = &show.row
        && let Some(title) = row.get("title")
        && !title.value.is_empty()
    {
        return title.value.clone();
    }
    if let Some(title) = &item.title {
        return title.clone();
    }
    if let Some(spec) = &item.spec {
        return spec.clone();
    }
    if let Some(file) = &item.file {
        return file.clone();
    }
    "-".to_owned()
}

fn row_origin(item: &QueueListItem, detail: Option<&QueueShow>) -> String {
    if let Some(show) = detail {
        if show.checks.iter().any(|c| c.code == "FB0917") {
            return "unverified origin".to_owned();
        }
        if let Some(ai) = &show.ai
            && !ai.calls.is_empty()
        {
            if ai.calls.iter().all(|c| c.verified) {
                return "model (verified)".to_owned();
            }
            return "unverified origin".to_owned();
        }
        if show.origin.is_some() {
            return "stream".to_owned();
        }
        if let Some(row) = &show.row
            && let Some(first) = row.values().next()
        {
            return first.by.clone();
        }
    }
    if item.file.is_some() {
        "inbox".to_owned()
    } else {
        "queue".to_owned()
    }
}

fn state_chip(state: &str) -> String {
    let (cls, label) = match state {
        "proposed" => (" warn", "Proposed"),
        "stale" => (" bad", "Stale"),
        "accepted" => (" ok", "Accepted"),
        "rejected" => ("", "Rejected"),
        other => ("", other),
    };
    format!("<span class=\"chip{cls}\">{}</span>", escape_html(label))
}

/// Renders one proposal's detail page body (`pages/queue/P-nnnn.html`).
#[must_use]
pub fn render_detail(source: &ReportSource<QueueShow>) -> String {
    let mut out = String::from(
        "<p class=\"meta-row\"><a href=\"../queue.html\">Back to Review queue</a></p>\n",
    );
    match source {
        ReportSource::Missing => {
            out.push_str(&source_line(SOURCE));
            out.push_str(&source_state_line(source, "Proposal not found.", ""));
        }
        ReportSource::Unavailable { .. } => {
            out.push_str(&source_line(SOURCE));
            out.push_str(&source_state_line(source, "", "Proposal unavailable"));
            out.push_str("<p>Read failed. No proposal text is shown.</p>\n");
        }
        ReportSource::Ready(report) => {
            let is_completed = report.state == "accepted" || report.state == "rejected";
            let src_path = if is_completed {
                format!("queue/done/{}.toml", report.id)
            } else {
                format!("queue/{}.toml", report.id)
            };
            out.push_str(&source_line(&src_path));
            out.push_str(&ready_detail(report));
        }
    }
    out
}

fn ready_detail(report: &QueueShow) -> String {
    let mut out = String::new();

    let is_completed = report.state == "accepted" || report.state == "rejected";
    let is_stale = report.state == "stale" || report.checks.iter().any(|c| c.code == "FB0820");
    let has_fb0917 = report.checks.iter().any(|c| c.code == "FB0917");
    let has_error_check = report.checks.iter().any(|c| c.severity == "error");
    let preview_blocked = matches!(
        report.preview,
        QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::Refused
                | QueuePreviewReason::KindNotBuilt
                | QueuePreviewReason::Stale
                | QueuePreviewReason::Completed
        }
    );
    let is_actionable =
        !is_completed && !is_stale && !has_fb0917 && !has_error_check && !preview_blocked;

    // 1. Action or status banner (acceptance chips ONLY for actionable waiting proposals).
    if has_fb0917 {
        out.push_str(
            "<p class=\"unver\">Unverified origin · FB0917 — unverified origin. Accept is refused until the origin resolves in the audit log.</p>\n",
        );
    }
    if is_stale {
        out.push_str("<p class=\"empty\">Propose it again.</p>\n");
    } else if is_actionable {
        let mut chips = Vec::new();
        if let Ok(cmd) = chip::quote("Review proposals", &[]) {
            chips.push(chip::render(&cmd));
        }
        if let Ok(cmd) = chip::quote("Accept a proposal", &[("proposal-id", &report.id)]) {
            chips.push(chip::render(&cmd));
        }
        if let Ok(cmd) = chip::quote("Reject a proposal", &[("proposal-id", &report.id)]) {
            chips.push(chip::render(&cmd));
        }
        if !chips.is_empty() {
            let _ = writeln!(out, "<div class=\"cmd-row\">{}</div>", chips.join(" "));
        }
    } else if !is_completed && !has_fb0917 {
        out.push_str(
            "<p class=\"empty\">Acceptance is not available for this proposal in its current state.</p>\n",
        );
    }

    // 2. Recorded completion panel for accepted / rejected proposals.
    if is_completed {
        out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Recorded completion</h2></div><div class=\"panel-b\">\n");
        let _ = writeln!(out, "<p>Outcome: {}</p>", state_chip(&report.state));
        if let Some(comp) = &report.completion {
            if let Some(seq) = comp.seq {
                let _ = writeln!(
                    out,
                    "<p class=\"meta-row\"><span class=\"mono\">Audit sequence: {seq}</span></p>"
                );
            }
            if !comp.ids.is_empty() {
                let _ = writeln!(
                    out,
                    "<p>Recorded IDs: <span class=\"mono\">{}</span></p>",
                    escape_html(&comp.ids.join(", "))
                );
            }
            if let Some(sc) = &comp.source_choice {
                let choice_text = match &sc.id {
                    Some(id) => format!("{} ({id})", sc.kind),
                    None => sc.kind.clone(),
                };
                let _ = writeln!(
                    out,
                    "<p>Source choice: <span class=\"mono\">{}</span></p>",
                    escape_html(&choice_text)
                );
            }
        }
        out.push_str("</div></section>\n");
    }

    // 3. Metadata summary panel.
    out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Proposal metadata</h2></div><div class=\"panel-b\">\n");
    let _ = writeln!(
        out,
        "<p class=\"meta-row\"><span class=\"mono\">{}</span><span class=\"sep\">·</span><span>{}</span><span class=\"sep\">·</span>{}<span class=\"sep\">·</span><span class=\"mono\">labels: {}</span></p>",
        escape_html(&report.id),
        escape_html(&report.kind),
        state_chip(&report.state),
        escape_html(&report.labels.join(", "))
    );
    if let Some(cand) = &report.candidate {
        let _ = writeln!(
            out,
            "<p class=\"meta-row\"><span class=\"mono\">File: {}</span><span class=\"sep\">·</span><span>{} bytes</span><span class=\"sep\">·</span><span class=\"mono\">SHA-256: {}</span></p>",
            escape_html(&cand.file),
            cand.bytes,
            escape_html(&cand.sha256)
        );
    }
    if let Some(ext) = &report.extraction {
        let _ = writeln!(
            out,
            "<p class=\"meta-row\"><span>Extraction: {} ({})</span><span class=\"sep\">·</span><span>{} pages, {} thin</span></p>",
            escape_html(&ext.adapter),
            escape_html(&ext.method),
            ext.pages,
            ext.thin_pages.len()
        );
    } else if report.candidate.is_some() {
        out.push_str("<p class=\"meta-row\"><span>Extraction: none</span></p>\n");
    }
    if let Some(sc) = &report.source_choice {
        let choice_text = match &sc.id {
            Some(id) => format!("{} ({id})", sc.kind),
            None => sc.kind.clone(),
        };
        let _ = writeln!(
            out,
            "<p class=\"meta-row\"><span>Source choice: <span class=\"mono\">{}</span></span></p>",
            escape_html(&choice_text)
        );
    }
    out.push_str("</div></section>\n");

    // 4. Pre-check results panel (when any pre-check fired).
    if !report.checks.is_empty() {
        out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Pre-checks</h2></div><div class=\"panel-b\">\n<ul>\n");
        for check in &report.checks {
            let cls = if check.severity == "error" {
                "bad"
            } else {
                "warn"
            };
            let seq_suffix = check
                .seq
                .map_or_else(String::new, |s| format!(" · seq {s}"));
            let _ = writeln!(
                out,
                "<li><span class=\"chip {cls}\">{}</span> <span class=\"mono\">{}</span> ({}{})</li>",
                escape_html(&check.severity),
                escape_html(&check.code),
                escape_html(&check.check),
                escape_html(&seq_suffix)
            );
        }
        out.push_str("</ul>\n</div></section>\n");
    }

    // 5. AI provenance panel (show the verified chip ONLY when call.verified == true).
    if let Some(ai) = &report.ai {
        out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Suggestion origin (AI calls)</h2></div><div class=\"panel-b\">\n");
        let _ = writeln!(
            out,
            "<p class=\"meta-row\"><span>{} call(s)</span><span class=\"sep\">·</span><span>{} dropped</span></p>",
            ai.calls.len(),
            ai.dropped
        );
        if !ai.calls.is_empty() {
            out.push_str("<div class=\"table-wrap\"><table>\n<caption>Recorded model calls</caption>\n<thead><tr>");
            for head in ["Seq", "Adapter", "Template", "Audit status"] {
                let _ = write!(out, "<th scope=\"col\">{head}</th>");
            }
            out.push_str("</tr></thead>\n<tbody>\n");
            for call in &ai.calls {
                let status_cell = if call.verified {
                    "<span class=\"chip ok\">verified</span>"
                } else {
                    "<span class=\"chip bad\">unresolved</span>"
                };
                let _ = writeln!(
                    out,
                    "<tr><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td>{}</td></tr>",
                    call.seq,
                    escape_html(&call.adapter),
                    escape_html(&call.template),
                    status_cell
                );
            }
            out.push_str("</tbody></table></div>\n");
        }
        out.push_str("</div></section>\n");
    }

    // 6. Suggested fields / Body panel.
    if let Some(row) = &report.row {
        out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Suggested fields</h2></div><div class=\"panel-b\">\n");
        if row.is_empty() {
            out.push_str("<p class=\"empty\">No fields suggested.</p>\n");
        } else {
            out.push_str("<div class=\"table-wrap\"><table>\n<caption>Suggested source fields</caption>\n<thead><tr>");
            for head in ["Field", "Value", "Origin", "Support"] {
                let _ = write!(out, "<th scope=\"col\">{head}</th>");
            }
            out.push_str("</tr></thead>\n<tbody>\n");
            for (field, judged) in row {
                let origin_text = match &judged.rule {
                    Some(rule) => format!("{} ({}: {})", judged.by, rule.kind, rule.id),
                    None => judged.by.clone(),
                };
                let _ = writeln!(
                    out,
                    "<tr><td class=\"mono\">{}</td><td>{}</td><td class=\"mono\">{}</td><td>{}</td></tr>",
                    escape_html(field),
                    escape_html(&judged.value),
                    escape_html(&origin_text),
                    escape_html(&judged.because)
                );
            }
            out.push_str("</tbody></table></div>\n");
        }
        out.push_str("<p class=\"meta-row\"><span>Not suggested: source_role (stays unknown), source_family, family_basis, as_of, lifecycle, handling</span></p>\n");
        out.push_str("</div></section>\n");
    }

    if let Some(rc) = &report.reclassify {
        out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Reclassification</h2></div><div class=\"panel-b\">\n");
        let _ = writeln!(
            out,
            "<p class=\"mono\">source_version: {}</p>",
            escape_html(&rc.source_version)
        );
        if let Some(dk) = &rc.doc_kind {
            let _ = writeln!(out, "<p class=\"mono\">doc_kind: {}</p>", escape_html(dk));
        }
        if let Some(series) = &rc.series {
            let _ = writeln!(out, "<p class=\"mono\">series: {}</p>", escape_html(series));
        }
        out.push_str("</div></section>\n");
    }

    for (heading, body_opt) in [
        ("Note", &report.note),
        ("Decision", &report.decision),
        ("Regression case", &report.regression_case),
        ("Gap question", &report.gap_question),
    ] {
        if let Some(val) = body_opt {
            out.push_str(&render_opaque_panel(heading, val));
        }
    }

    // 7. Links & hints fold.
    let has_links = report.links.is_some();
    let has_hints = !report.hints.is_empty();
    if has_links || has_hints {
        out.push_str("<details class=\"wk-more\"><summary>Links and label hints</summary>\n");
        if let Some(links) = &report.links {
            if !links.version_of.is_empty() {
                let _ = writeln!(
                    out,
                    "<p>version_of: <span class=\"mono\">{}</span></p>",
                    escape_html(&links.version_of.join(", "))
                );
            }
            if !links.related.is_empty() {
                out.push_str("<ul>\n");
                for rel in &links.related {
                    let score = rel
                        .score
                        .map_or_else(String::new, |s| format!(" (score {s})"));
                    let _ = writeln!(
                        out,
                        "<li>related <span class=\"mono\">{}</span>{}</li>",
                        escape_html(&rel.target),
                        escape_html(&score)
                    );
                }
                out.push_str("</ul>\n");
            }
            if !links.answers.is_empty() {
                let _ = writeln!(
                    out,
                    "<p>answers: <span class=\"mono\">{}</span></p>",
                    escape_html(&links.answers.join(", "))
                );
            }
        }
        if has_hints {
            out.push_str("<ul>\n");
            for hint in &report.hints {
                let _ = writeln!(
                    out,
                    "<li>hint <span class=\"mono\">{}</span> ({}) — {}</li>",
                    escape_html(&hint.label),
                    escape_html(&hint.by),
                    escape_html(&hint.because)
                );
            }
            out.push_str("</ul>\n");
            out.push_str(
                "<p class=\"meta-row\"><span>Hints are advisory and are not applied by queue accept.</span></p>\n",
            );
        }
        out.push_str("</details>\n");
    }

    // 8. Planned writes preview panel (register row last).
    out.push_str("<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">Planned writes</h2></div><div class=\"panel-b\">\n");
    match &report.preview {
        QueueShowPreview::Available { files, affected } => {
            if files.is_empty() {
                out.push_str("<p class=\"empty\">Writes no Corpus file.</p>\n");
            } else {
                out.push_str("<div class=\"table-wrap\"><table>\n<caption>Planned files in write order (register last)</caption>\n<thead><tr>");
                for head in ["Path", "SHA-256", "Change"] {
                    let _ = write!(out, "<th scope=\"col\">{head}</th>");
                }
                out.push_str("</tr></thead>\n<tbody>\n");
                for file in files {
                    let _ = writeln!(
                        out,
                        "<tr><td class=\"mono\">{}</td><td class=\"mono\">{}</td><td>{}</td></tr>",
                        escape_html(&file.path),
                        escape_html(&file.sha256),
                        escape_html(&file.shown)
                    );
                }
                out.push_str("</tbody></table></div>\n");
            }
            if !affected.is_empty() {
                let _ = writeln!(
                    out,
                    "<p class=\"meta-row\"><span>Affected: <span class=\"mono\">{}</span></span></p>",
                    escape_html(&affected.join(", "))
                );
            }
        }
        QueueShowPreview::Unavailable { reason } => {
            let _ = writeln!(
                out,
                "<p class=\"meta-row\"><span>Preview unavailable: <span class=\"mono\">{}</span></span></p>",
                escape_html(reason.as_str())
            );
        }
    }
    out.push_str("</div></section>\n");

    out
}

fn render_opaque_panel(heading: &str, value: &JsonValue) -> String {
    let mut out = format!(
        "<section class=\"panel\"><div class=\"panel-head\"><h2 class=\"panel-title\">{}</h2></div><div class=\"panel-b\">\n",
        escape_html(heading)
    );
    match value {
        JsonValue::Object(map) => {
            out.push_str("<div class=\"table-wrap\"><table>\n<caption>Proposal fields</caption>\n<thead><tr><th scope=\"col\">Key</th><th scope=\"col\">Value</th></tr></thead>\n<tbody>\n");
            for (k, v) in map {
                let _ = writeln!(
                    out,
                    "<tr><td class=\"mono\">{}</td><td>{}</td></tr>",
                    escape_html(k),
                    escape_html(&json_summary(v))
                );
            }
            out.push_str("</tbody></table></div>\n");
        }
        other => {
            let _ = writeln!(out, "<p>{}</p>", escape_html(&json_summary(other)));
        }
    }
    out.push_str("</div></section>\n");
    out
}

fn json_summary(val: &JsonValue) -> String {
    match val {
        JsonValue::Null => "null".to_owned(),
        JsonValue::Bool(b) => b.to_string(),
        JsonValue::Int(n) => n.to_string(),
        JsonValue::Float(f) => f.to_string(),
        JsonValue::String(s) => s.clone(),
        JsonValue::Array(items) => items
            .iter()
            .map(json_summary)
            .collect::<Vec<_>>()
            .join(", "),
        JsonValue::Object(map) => map
            .iter()
            .map(|(k, v)| format!("{k}: {}", json_summary(v)))
            .collect::<Vec<_>>()
            .join("; "),
    }
}
