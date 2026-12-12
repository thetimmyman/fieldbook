//! The one binary Desk writer: `fieldbook status --page` (`AD-17`, `status-command`).
//!
//! **Responsibility.** Read the reports the desk pages show from the state folder under the
//! retained exclusive store lease, admit their labels to the State store, then write the
//! pages and their assets through the atomic helper under a `StateScope` token.
//!
//! **Rules.** Pages go only into `pages/` and `assets/` of the state folder. A failed write
//! leaves the old page. The writer never runs a command and never changes the Corpus.

#![expect(
    clippy::disallowed_methods,
    reason = "the desk writer reads the state reports and the audit journal it renders"
)]

use std::path::Path;

use fieldbook_core::asked::InputGraph;
use fieldbook_core::audit::chain::RawJsonValue;
use fieldbook_core::audit::{LabelSet, RecordRef, Via};
use fieldbook_core::backup::BACKUP_TARGET_TEMPLATE;
use fieldbook_core::labels::{self, ItemRef, LabelGraph, StoreId, effective_item};
use fieldbook_core::pipeline::proposal::{Proposal, ProposalState, SourceChoice};
use fieldbook_core::pipeline::queue::header_from_proposal;
use fieldbook_core::policy::EffectivePolicy;
use fieldbook_core::report::{
    AddReport, AuditShowReport, BackupList, QueueList, QueueShow, ReportSource,
};
use fieldbook_render::desk::{self, activity, backup, import, queue};

use crate::World;

/// The number of newest journal events the Activity page shows.
pub const PAGE_EVENTS: usize = desk::PAGE_EVENTS;

/// The prefix of every line the writer prints for a page it wrote.
pub const WROTE: &str = "wrote ";

/// What one `status --page` run wrote, and whether a source failed to read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeskWrite {
    /// One `wrote <path>` line for each page, in `PAGES` order.
    pub lines: Vec<String>,
    /// `true` when a source was unavailable: the diagnostic page was written and the command
    /// exits 3.
    pub source_failed: bool,
}

/// Reads the desk sources, admits them to State, and writes every page in `PAGES`.
///
/// Returns one `wrote <path>` line for each page, in `PAGES` order.
///
/// # Errors
///
/// Returns the diagnostic to print on standard error when a source is refused by State
/// admission (`FB0412`), when the lease or the journal cannot be acquired, or when a page
/// cannot be written.
pub fn write_desk_pages(
    world: &dyn World,
    policy: &EffectivePolicy,
    today: fieldbook_core::CivilDate,
) -> Result<DeskWrite, String> {
    let state_dir = world.state_dir().to_path_buf();

    let lease = world.write_lease().map_err(|err| format!("{err}\n"))?;
    let coherent_tree = world
        .read_tree_under(&lease)
        .map_err(|err| format!("{err}\n"))?;
    let (coherent_model, _) = fieldbook_core::check::load(
        &fieldbook_core::check::Host::new(coherent_tree, today),
        &fieldbook_core::check::Options::new(false),
    );

    // The reports are read before the journal is opened, so a state folder that holds no
    // journal still renders its empty Activity page rather than the `journal.open` line the
    // write itself appends.
    let mut import_source = read_add_report(&state_dir);
    let mut input_labels = None;
    if let ReportSource::Ready(report) = &import_source {
        input_labels =
            crate::io::backup_classify::report_input_labels(world, &coherent_model, report);
        if input_labels.is_none() {
            import_source = ReportSource::Unavailable {
                diagnostic: "Import provenance is unavailable".to_owned(),
            };
        }
    }
    let show_source = crate::audit::desk_show(&state_dir, PAGE_EVENTS);
    let verify_source = crate::audit::desk_verify(&state_dir);
    let backup_source = read_backup(world);
    let queue_data = load_desk_queue(world, &coherent_model, policy);
    let source_failed = matches!(import_source, ReportSource::Unavailable { .. })
        || matches!(show_source, ReportSource::Unavailable { .. })
        || matches!(verify_source, ReportSource::Unavailable { .. })
        || matches!(backup_source, ReportSource::Unavailable { .. })
        || queue_data.source_failed;

    let rule = policy.store_rule(&StoreId::State);
    let ready_add = match &import_source {
        ReportSource::Ready(report) => Some(report),
        _ => None,
    };
    if crate::io::backup_classify::broken_desk_ledger(world, &coherent_model, ready_add) {
        return Err(format!(
            "error[{}]: status --page refused: a store label ledger (labels.csv) is unreadable\n",
            fieldbook_core::check::Code::Fb0412.id()
        ));
    }
    let mut carried = LabelSet::public();
    if let fieldbook_core::policy::PolicyState::Loaded(loaded) = policy.state() {
        let state_rule = loaded.store_rule(&StoreId::State);
        if !state_rule
            .default
            .contains(&fieldbook_core::labels::UNLABELLED)
        {
            carried = carried.union(&state_rule.default);
        }
    }
    if let ReportSource::Ready(report) = &import_source {
        carried = carried.union(input_labels.as_ref().unwrap_or(&report.labels));
    }
    if let ReportSource::Ready(list) = &backup_source {
        if let Some(target) = &list.target {
            carried = carried.union(&LabelSet::owner_supplied());
            let rules = policy.marking_rules();
            if let Some(mark_set) = fieldbook_core::labels::markings_in(&target.id, &rules) {
                carried = carried.union(&mark_set);
            }
        }
        if let Some(labels) = backup_snapshot_labels(list) {
            carried = carried.union(&labels);
        }
    }
    if let Some(labels) = read_last_backup_labels(&state_dir) {
        carried = carried.union(&labels);
    }
    if let ReportSource::Ready(report) = &show_source
        && let Some(labels) = event_labels(report)
    {
        carried = carried.union(&labels);
    }
    if let Some(labels) = &queue_data.carried_labels {
        carried = carried.union(labels);
    }
    if let Err(refusal) = labels::admit(&carried, &rule) {
        return Err(format!(
            "error[{}]: status --page refused: the desk content carries a label the State store does not hold\n",
            refusal.code.id()
        ));
    }

    let expanded_detail_paths: Vec<String> = queue_data
        .details
        .iter()
        .map(|(id, _)| queue::detail_path(id))
        .collect();
    for path in desk::assets()
        .iter()
        .map(|(path, _)| *path)
        .chain(
            desk::PAGES
                .iter()
                .filter(|page| !page.path.contains("P-nnnn"))
                .map(|page| page.path),
        )
        .chain(expanded_detail_paths.iter().map(String::as_str))
    {
        let ctx = crate::io::root::git_context(world, &state_dir.join(path))
            .map_err(|err| format!("{err}\n"))?;
        if let Err(refusal) = labels::git_guard(&carried, ctx) {
            return Err(format!(
                "error[{}]: status --page refused by Git boundary\n",
                refusal.code.id()
            ));
        }
    }

    let journal =
        crate::io::state::open(world, &state_dir, Via::Cli).map_err(|err| format!("{err}\n"))?;
    let audited = journal
        .state_scope(&lease)
        .map_err(|err| format!("{err}\n"))?;

    for (path, bytes) in desk::assets() {
        let full = state_dir.join(path);
        world
            .write_file(&audited, &full, bytes.as_bytes())
            .map_err(|err| format!("{err}\n"))?;
    }

    let written = world.now().to_string();
    let render = |title: &str, body: String| desk::frame::frame(title, &written, &body);
    let ready_details: Vec<(&str, &QueueShow)> = queue_data
        .details
        .iter()
        .filter_map(|(id, src)| match src {
            ReportSource::Ready(show) => Some((id.as_str(), show)),
            _ => None,
        })
        .collect();

    let mut pages: Vec<(String, String)> = vec![
        (
            import::PATH.to_owned(),
            render(import::TITLE, import::render(&import_source)),
        ),
        (
            activity::PATH.to_owned(),
            render(
                activity::TITLE,
                activity::render(&show_source, &verify_source),
            ),
        ),
        (
            backup::PATH.to_owned(),
            render(backup::TITLE, backup::render(&backup_source)),
        ),
        (
            queue::PATH.to_owned(),
            render(
                queue::TITLE,
                queue::render_list_with_details(&queue_data.list, &ready_details),
            ),
        ),
    ];
    for (id, detail_source) in &queue_data.details {
        let path = queue::detail_path(id);
        let html = desk::frame::frame_detail(
            &queue::detail_title(id),
            &written,
            &queue::render_detail(detail_source),
        );
        pages.push((path, html));
    }

    let mut lines = Vec::with_capacity(pages.len());
    for (path, html) in pages {
        let full = state_dir.join(&path);
        world
            .write_file(&audited, &full, html.as_bytes())
            .map_err(|err| format!("{err}\n"))?;
        lines.push(format!("{WROTE}{path}"));
    }
    Ok(DeskWrite {
        lines,
        source_failed,
    })
}

struct DeskQueueData {
    list: ReportSource<QueueList>,
    details: Vec<(String, ReportSource<QueueShow>)>,
    carried_labels: Option<LabelSet>,
    source_failed: bool,
}

fn load_desk_queue(
    world: &dyn World,
    model: &fieldbook_core::check::Model,
    policy: &EffectivePolicy,
) -> DeskQueueData {
    let state_dir = world.state_dir();
    let Ok((waiting_ids, done_ids)) = crate::io::queue::list_proposal_ids(state_dir) else {
        return DeskQueueData {
            list: ReportSource::Unavailable {
                diagnostic: "Review queue directory could not be read".to_owned(),
            },
            details: Vec::new(),
            carried_labels: None,
            source_failed: true,
        };
    };

    if waiting_ids.is_empty() && done_ids.is_empty() {
        return DeskQueueData {
            list: ReportSource::Ready(QueueList::from_headers(&[], true)),
            details: Vec::new(),
            carried_labels: None,
            source_failed: false,
        };
    }

    let events = crate::io::journal::read_valid_events_prefix(state_dir);
    let graph = InputGraph::new(model);
    let rules = policy.marking_rules();

    let mut headers = Vec::new();
    let mut details = Vec::new();
    let mut carried: Option<LabelSet> = None;
    let mut source_failed = false;
    let mut list_unavailable = false;

    let mut ordered_entries: Vec<(String, bool)> =
        Vec::with_capacity(waiting_ids.len() + done_ids.len());
    for id in waiting_ids {
        ordered_entries.push((id, false));
    }
    for id in done_ids {
        ordered_entries.push((id, true));
    }

    for (id, is_done) in ordered_entries {
        let path = if is_done {
            state_dir.join("queue/done").join(format!("{id}.toml"))
        } else {
            state_dir.join("queue").join(format!("{id}.toml"))
        };
        let Ok(raw_text) = std::fs::read_to_string(&path) else {
            source_failed = true;
            list_unavailable = true;
            details.push((
                id,
                ReportSource::Unavailable {
                    diagnostic: "Proposal file could not be read".to_owned(),
                },
            ));
            continue;
        };
        let Ok(proposal) = Proposal::parse(&id, &raw_text) else {
            source_failed = true;
            list_unavailable = true;
            details.push((
                id,
                ReportSource::Unavailable {
                    diagnostic: "Proposal is not readable".to_owned(),
                },
            ));
            continue;
        };

        let (checks, show) = crate::queue::build_queue_show(
            world,
            model,
            policy,
            &events,
            &proposal,
            crate::kinds::KINDS,
        );

        let Some(prop_labels) =
            resolve_proposal_desk_labels(state_dir, &proposal, &raw_text, &show, &graph, &rules)
        else {
            source_failed = true;
            list_unavailable = true;
            details.push((
                id,
                ReportSource::Unavailable {
                    diagnostic: "Proposal provenance is unavailable".to_owned(),
                },
            ));
            continue;
        };

        carried = Some(match carried {
            Some(prev) => prev.union(&prop_labels),
            None => prop_labels,
        });

        let mut hdr = header_from_proposal(&proposal);
        if hdr.state == ProposalState::Proposed && checks.is_stale() {
            hdr.state = ProposalState::Stale;
        }
        headers.push(hdr);
        details.push((id, ReportSource::Ready(show)));
    }

    let list = if list_unavailable {
        ReportSource::Unavailable {
            diagnostic: "Review queue contains an unreadable or unverified-provenance proposal"
                .to_owned(),
        }
    } else {
        ReportSource::Ready(QueueList::from_headers(&headers, true))
    };

    DeskQueueData {
        list,
        details,
        carried_labels: carried,
        source_failed,
    }
}

fn resolve_proposal_desk_labels(
    state_dir: &Path,
    proposal: &Proposal,
    raw_text: &str,
    show: &QueueShow,
    graph: &InputGraph<'_>,
    rules: &fieldbook_core::labels::MarkingRules,
) -> Option<LabelSet> {
    if proposal.labels.ids().is_empty() {
        return None;
    }
    let mut labels = proposal.labels.clone();
    if let Some(found) = labels::markings_in(raw_text, rules) {
        labels = labels.union(&found);
    }
    if let fieldbook_core::report::QueueShowPreview::Available { files, .. } = &show.preview {
        for file in files {
            if let Some(found) = labels::markings_in(&file.shown, rules) {
                labels = labels.union(&found);
            }
        }
    }

    if let Some(ai) = &proposal.ai {
        labels = labels.union(&ai.request_labels);
        for input in &ai.inputs {
            graph.node(input)?;
            labels = labels.union(&effective_item(graph, input));
        }
    }

    for src_id in &proposal.links.version_of {
        let item = ItemRef::new(StoreId::Corpus, src_id.as_str());
        if graph.node(&item).is_some() {
            labels = labels.union(&effective_item(graph, &item));
        }
    }
    if let Some(SourceChoice::Existing(src_id)) = &proposal.source_choice {
        let item = ItemRef::new(StoreId::Corpus, src_id.as_str());
        if graph.node(&item).is_some() {
            labels = labels.union(&effective_item(graph, &item));
        }
    }
    for rel in &proposal.links.related {
        let item = ItemRef::new(StoreId::Corpus, rel.target.as_str());
        if graph.node(&item).is_some() {
            labels = labels.union(&effective_item(graph, &item));
        }
    }
    for qid in &proposal.links.answers {
        let item = ItemRef::new(StoreId::Corpus, qid.as_str());
        if graph.node(&item).is_some() {
            labels = labels.union(&effective_item(graph, &item));
        }
    }
    if let Some(comp) = &show.completion {
        for rec_str in &comp.ids {
            if let Ok(rec) = RecordRef::parse(rec_str) {
                let item = ItemRef::new(rec.store(), rec.id().as_str());
                if graph.node(&item).is_some() {
                    labels = labels.union(&effective_item(graph, &item));
                }
            }
        }
    }

    // Include retained confirmed-snapshot labels/markings if one exists for this proposal.
    let confirmed_path = state_dir
        .join("queue/confirmed")
        .join(format!("{}.toml", proposal.id));
    if let Ok(conf_text) = std::fs::read_to_string(&confirmed_path) {
        if let Ok(snap) = crate::io::queue::ConfirmedSnapshot::parse_toml(&conf_text) {
            labels = labels.union(&snap.labels);
            for val in snap.edits.fields.values() {
                if let Some(found) = labels::markings_in(val, rules) {
                    labels = labels.union(&found);
                }
            }
            for input in &snap.inputs {
                graph.node(input)?;
                labels = labels.union(&effective_item(graph, input));
            }
        } else {
            labels = labels.union(&LabelSet::unlabelled());
        }
    }

    Some(labels)
}

fn read_add_report(state_dir: &Path) -> ReportSource<AddReport> {
    let path = state_dir.join("reports/last-add.json");
    match std::fs::read_to_string(&path) {
        Ok(text) => match crate::report::parse_saved_add_report(&text) {
            Ok(report) => ReportSource::Ready(report),
            Err(_) => ReportSource::Unavailable {
                diagnostic: "Import report is not readable".to_owned(),
            },
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => ReportSource::Missing,
        Err(err) => ReportSource::Unavailable {
            diagnostic: format!("reports/last-add.json could not be read: {}", err.kind()),
        },
    }
}

fn read_last_backup_labels(state_dir: &Path) -> Option<LabelSet> {
    let text = std::fs::read_to_string(state_dir.join("reports/last-backup.json")).ok()?;
    let report: fieldbook_core::report::LastBackupReport = serde_json::from_str(&text).ok()?;
    if report.verification != "snapshot" || report.labels.is_empty() {
        return None;
    }
    Some(LabelSet::from_ids(report.labels))
}

fn labels_from_names<'a>(items: impl IntoIterator<Item = Option<&'a str>>) -> LabelSet {
    let mut ids = Vec::new();
    let mut count = 0usize;
    let mut invalid = false;
    for item in items {
        count += 1;
        match item.and_then(|id| fieldbook_core::audit::LabelId::parse(id).ok()) {
            Some(id) => ids.push(id),
            None => invalid = true,
        }
    }
    if count == 0 || invalid {
        LabelSet::from_ids(ids).union(&LabelSet::unlabelled())
    } else {
        LabelSet::from_ids(ids)
    }
}

fn backup_snapshot_labels(list: &BackupList) -> Option<LabelSet> {
    let mut out: Option<LabelSet> = None;
    for snapshot in &list.snapshots {
        let snap_set = labels_from_names(snapshot.labels.iter().map(|s| Some(s.as_str())));
        out = Some(match out {
            Some(prev) => prev.union(&snap_set),
            None => snap_set,
        });
    }
    out
}

fn event_labels(report: &AuditShowReport) -> Option<LabelSet> {
    let mut out: Option<LabelSet> = None;
    for event in &report.events {
        if event.get("kind").and_then(RawJsonValue::as_str) == Some("refuse") {
            continue;
        }
        if let Some(RawJsonValue::Array(items)) = event.get("labels") {
            let event_set = labels_from_names(items.iter().map(RawJsonValue::as_str));
            out = Some(match out {
                Some(prev) => prev.union(&event_set),
                None => event_set,
            });
        }
    }
    out
}

fn read_backup(world: &dyn World) -> ReportSource<BackupList> {
    let outcome = crate::backup::run_list(
        world,
        &crate::backup::BackupListArgs {
            target: None,
            in_dir: None,
            json: true,
        },
    );
    match serde_json::from_str::<BackupList>(&outcome.stdout) {
        Ok(list)
            if list
                .findings
                .iter()
                .any(|finding| finding.severity == "error") =>
        {
            ReportSource::Unavailable {
                diagnostic: list
                    .findings
                    .iter()
                    .map(|finding| finding.code.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            }
        }
        Ok(list) => ReportSource::Ready(list),
        Err(_) => ReportSource::Unavailable {
            diagnostic: "backup list did not return a readable report".to_owned(),
        },
    }
}

/// The two role lines `status` prints when `settings.toml` names no role, in order.
#[must_use]
pub const fn role_lines() -> [&'static str; 2] {
    [fieldbook_core::verify::ROLE_LINE, BACKUP_TARGET_TEMPLATE]
}

/// Returns whether `PAGES` still holds every desk page the writer renders.
#[must_use]
pub fn pages_are_complete() -> bool {
    desk::PAGES.iter().all(|page| {
        [
            import::PATH,
            activity::PATH,
            backup::PATH,
            queue::PATH,
            queue::DETAIL_PATH,
        ]
        .contains(&page.path)
    })
}
