//! Audit journal export to the policy's sink (`audit-export`, ADR 0004 §12).
//!
//! The export writes the journal's own lines and a manifest to a folder outside the data
//! root, through the `&Allowed` door for the fixed `audit` destination. It is text-free: the
//! lines carry typed ids, hashes, counts and words, so the request is labelled `public`.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use fieldbook_core::audit::export::{
    ExportArtifactKind, ExportError, ExportLine, ExportPlan, parse_export_filename, plan_export,
    plan_export_range,
};
use fieldbook_core::audit::{
    Count, DestKind, EventPayload, Kind, LabelSet, RefuseAbout, Sha256, StoreUid, Word,
};
use fieldbook_core::check::Code;
use fieldbook_core::egress::{Decision, Delivery, Dest, Reason, Transfer, check, shipped};
use fieldbook_core::labels::{self, PlaceRole, Placement};

use crate::World;
use crate::io::journal::{Journal, JournalError};
use crate::policy::PolicyCtx;

/// The data-root folders an export target must stay outside of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    /// The Corpus root.
    pub tree_root: PathBuf,
    /// The state folder.
    pub state_dir: PathBuf,
}

impl Layout {
    /// Build the layout from the world's roots.
    #[must_use]
    pub fn of(world: &dyn World) -> Self {
        Self {
            tree_root: world.tree_root().to_path_buf(),
            state_dir: world.state_dir().to_path_buf(),
        }
    }
}

/// A refusal raised by `export`. It carries the journal's closed reason word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// Diagnostic code (`FB0806`).
    pub code: Code,
    /// Journal `refuse` reason word (`no-row`, `store`, or `mismatch`).
    pub reason: &'static str,
    /// Plain explanation shown after `error[FB0806]:`.
    pub message: String,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.id(), self.message)
    }
}

impl std::error::Error for Refusal {}

/// What one successful `audit export` wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// `false` when the journal held nothing at or after `--since`.
    pub written: bool,
    /// Number of exported journal lines.
    pub events: usize,
    /// First exported sequence number.
    pub first_seq: u64,
    /// Last exported sequence number.
    pub last_seq: u64,
    /// Chain hash of the last exported line.
    pub head: Sha256,
    /// File name of the exported journal segment.
    pub file: String,
    /// File name of the manifest.
    pub manifest: String,
    /// The sink folder the files were written to.
    pub path: PathBuf,
    /// The journal's last sequence number when nothing was new.
    pub journal_end: u64,
}

const NO_SINK: &str =
    "the policy has no [audit] sink; IT names the folder in the policy file (IT-35)";

fn refusal(journal: &Journal<'_>, reason: &'static str, message: &str) -> Refusal {
    let word = Word::from_closed(reason, fieldbook_core::audit::kind::REFUSE_REASONS)
        .unwrap_or_else(|_| Word::new_static("store"));
    let _ = journal.refuse(
        Some("audit export"),
        Code::Fb0806,
        word,
        &RefuseAbout {
            dest: Some(DestKind::Audit),
            labels: Some(LabelSet::public()),
            ..RefuseAbout::default()
        },
    );
    Refusal {
        code: Code::Fb0806,
        reason,
        message: message.to_owned(),
    }
}

fn canonical(path: &Path) -> Option<PathBuf> {
    crate::io::root::resolve_outside_path(path).ok()
}

/// Whether one folder is the other or lies below it, in either direction. Both are resolved by
/// the same resolver as the target, so a Windows verbatim prefix cannot make them differ.
fn overlaps(a: &Path, b: &Path) -> bool {
    let a = canonical(a).unwrap_or_else(|| a.to_path_buf());
    let b = canonical(b).unwrap_or_else(|| b.to_path_buf());
    a.starts_with(&b) || b.starts_with(&a)
}

fn journal_refusal(journal: &Journal<'_>, err: &JournalError) -> Refusal {
    refusal(
        journal,
        "store",
        &format!("the journal cannot be read: {err}"),
    )
}

fn validate_target(
    world: &dyn World,
    layout: &Layout,
    policy: &PolicyCtx,
    to: Option<&Path>,
) -> Result<PathBuf, (&'static str, String)> {
    let Some(sink) = policy.audit_sink() else {
        return Err(("no-row", NO_SINK.to_owned()));
    };
    let Some(sink_canon) = canonical(&sink) else {
        return Err((
            "store",
            "the audit sink folder cannot be resolved".to_owned(),
        ));
    };
    if !sink_canon.is_dir() {
        return Err(("store", "the audit sink is not a folder".to_owned()));
    }

    let target = match to {
        Some(path) => path.to_path_buf(),
        None => sink.clone(),
    };
    let Some(target_canon) = canonical(&target) else {
        return Err((
            "store",
            "the export target folder cannot be resolved".to_owned(),
        ));
    };
    if !target_canon.is_dir() {
        return Err(("store", "the export target is not a folder".to_owned()));
    }
    if !target_canon.starts_with(&sink_canon) {
        return Err((
            "no-row",
            "the export target lies outside the policy's audit sink".to_owned(),
        ));
    }
    // Both the configured sink and the selected target folder may be neither inside the data root
    // nor an ancestor of it (a sink that holds the data root would otherwise accept a disjoint
    // subfolder while remaining anchored above the data it describes).
    if overlaps(&sink_canon, &layout.tree_root)
        || overlaps(&sink_canon, &layout.state_dir)
        || overlaps(&target_canon, &layout.tree_root)
        || overlaps(&target_canon, &layout.state_dir)
    {
        return Err((
            "store",
            "the audit sink or export target lies inside, or holds, the data root".to_owned(),
        ));
    }
    let git = crate::io::root::git_context(world, &target_canon)
        .map_err(|_| ("store", "the export target cannot be inspected".to_owned()))?;
    if labels::placement(Placement {
        laptop: false,
        under_git: git.under_git,
        role: PlaceRole::ExportTarget,
        facts: world.place(&target_canon),
        declared: false,
    })
    .is_err()
    {
        return Err((
            "store",
            "the export target is a Git work tree, a sync root, or a reparse point".to_owned(),
        ));
    }
    Ok(target_canon)
}

/// Check whether an explicit `--since SEQ` range is already empty without opening or mutating
/// the journal.
///
/// Returns `Some(ExportReport { written: false, .. })` only when the policy, sink, target, and
/// stored journal are all valid and `since` exceeds the journal's last sequence number. Any
/// refusal or unreadable state returns `None` so the full path can open the journal and record
/// the refusal.
pub(crate) fn check_empty_range_read_only(
    world: &dyn World,
    layout: &Layout,
    policy: &PolicyCtx,
    state_dir: &Path,
    to: Option<&Path>,
    since: Option<u64>,
) -> Option<ExportReport> {
    let since_seq = since.filter(|&seq| seq >= 1)?;
    let target_canon = validate_target(world, layout, policy, to).ok()?;
    let lines = crate::io::journal::read_export_lines(state_dir).ok()?;
    let last_seq = lines.last().map_or(0, |line| line.seq);
    if since_seq > last_seq {
        return Some(ExportReport {
            written: false,
            events: 0,
            first_seq: 0,
            last_seq: 0,
            head: Sha256::zero(),
            file: String::new(),
            manifest: String::new(),
            path: target_canon,
            journal_end: last_seq,
        });
    }
    None
}

#[expect(
    clippy::too_many_arguments,
    reason = "mirrors plan_export_range inputs plus sink target and reconciliation mode"
)]
fn find_recoverable_pair(
    world: &dyn World,
    target_canon: &Path,
    lines: &[ExportLine],
    chain_id: &Sha256,
    writer: u32,
    store_uid: &str,
    effective_since: u64,
    allow_complete_unrecorded: bool,
    policy_hash: &Sha256,
) -> Result<Option<ExportPlan>, String> {
    let names = crate::io::list_dir_entry_names(target_canon)
        .map_err(|err| format!("the export target cannot be read: {err}"))?;
    let journal_last = lines.last().map_or(0, |line| line.seq);
    let mut candidates: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
    for name in &names {
        let Some((first_seq, last_seq, kind)) = parse_export_filename(name, writer, chain_id)
        else {
            continue;
        };
        if first_seq != effective_since || last_seq < effective_since || last_seq > journal_last {
            continue;
        }
        let entry = candidates.entry(last_seq).or_insert((false, false));
        match kind {
            ExportArtifactKind::Segment => entry.0 = true,
            ExportArtifactKind::Manifest => entry.1 = true,
        }
    }

    for (cand_last, (has_segment, has_manifest)) in candidates.into_iter().rev() {
        let is_partial = has_segment ^ has_manifest;
        let is_complete_unrecorded = allow_complete_unrecorded && has_segment && has_manifest;
        if !is_partial && !is_complete_unrecorded {
            continue;
        }
        let Ok(cand_plan) = plan_export_range(
            lines,
            chain_id.clone(),
            writer,
            store_uid,
            effective_since,
            cand_last,
            policy_hash.clone(),
            env!("CARGO_PKG_VERSION"),
        ) else {
            continue;
        };
        if has_segment {
            let seg_path = target_canon.join(&cand_plan.file_name);
            if crate::io::is_symlink_entry(&seg_path) {
                continue;
            }
            if world.read_file(&seg_path).ok().flatten().as_deref()
                != Some(cand_plan.bytes.as_slice())
            {
                continue;
            }
        }
        if has_manifest {
            let man_path = target_canon.join(&cand_plan.manifest_name);
            if crate::io::is_symlink_entry(&man_path) {
                continue;
            }
            let expected_manifest = cand_plan.manifest_text();
            if world.read_file(&man_path).ok().flatten().as_deref()
                != Some(expected_manifest.as_bytes())
            {
                continue;
            }
        }
        return Ok(Some(cand_plan));
    }

    Ok(None)
}

/// Export the journal's lines and a manifest to the policy's sink.
///
/// `to` must lie at or below the sink, both sink and target must stay outside the data root,
/// and both must be existing folders. The default `since` is one after the highest contiguous
/// exported sequence starting at 1, or 1. When a prior run left a partial pair for that
/// starting sequence in the target folder, this run completes that pair deterministically
/// without deleting or replacing any existing sink file.
///
/// # Errors
///
/// Returns [`Refusal`] (`FB0806`) when the policy names no sink, the sink or target is
/// unusable, the journal has malformed line boundaries, or a file already exists at the
/// planned name with other bytes.
pub fn export(
    world: &dyn World,
    layout: &Layout,
    policy: &PolicyCtx,
    journal: &mut Journal<'_>,
    to: Option<&Path>,
    since: Option<u64>,
) -> Result<ExportReport, Refusal> {
    let now = world.now();
    let target_canon = match validate_target(world, layout, policy, to) {
        Ok(path) => path,
        Err((reason, message)) => return Err(refusal(journal, reason, &message)),
    };

    let lines = journal
        .lines()
        .map_err(|err| journal_refusal(journal, &err))?;
    let Some(first_line) = lines.first() else {
        return Ok(ExportReport {
            written: false,
            events: 0,
            first_seq: 0,
            last_seq: 0,
            head: Sha256::zero(),
            file: String::new(),
            manifest: String::new(),
            path: target_canon,
            journal_end: 0,
        });
    };
    let chain_id = first_line.hash.clone();
    let store_uid = store_uid_of(journal);
    let writer = journal.writer();
    let effective_since = since.unwrap_or_else(|| {
        journal
            .last_export_to_seq()
            .map_or(1, |seq| seq.saturating_add(1))
    });
    if effective_since == 0 {
        return Err(refusal(journal, "no-row", "--since must be at least 1"));
    }
    let journal_last = lines.last().map_or(0, |line| line.seq);
    if effective_since > journal_last {
        return Ok(ExportReport {
            written: false,
            events: 0,
            first_seq: 0,
            last_seq: 0,
            head: Sha256::zero(),
            file: String::new(),
            manifest: String::new(),
            path: target_canon,
            journal_end: journal_last,
        });
    }

    let recovered = find_recoverable_pair(
        world,
        &target_canon,
        &lines,
        &chain_id,
        writer,
        &store_uid,
        effective_since,
        since.is_none(),
        &policy.hash,
    )
    .map_err(|msg| refusal(journal, "store", &msg))?;

    let planned = match recovered {
        Some(plan) => plan,
        None => match plan_export(
            &lines,
            chain_id,
            writer,
            &store_uid,
            effective_since,
            policy.hash.clone(),
            env!("CARGO_PKG_VERSION"),
        ) {
            Ok(planned) => planned,
            Err(ExportError::NothingNew { last_seq }) => {
                return Ok(ExportReport {
                    written: false,
                    events: 0,
                    first_seq: 0,
                    last_seq: 0,
                    head: Sha256::zero(),
                    file: String::new(),
                    manifest: String::new(),
                    path: target_canon,
                    journal_end: last_seq,
                });
            }
            Err(ExportError::OutOfRange { .. }) => {
                return Err(refusal(journal, "no-row", "--since must be at least 1"));
            }
            Err(ExportError::MalformedLine { seq }) => {
                return Err(refusal(
                    journal,
                    "store",
                    &format!("journal line {seq} has a malformed line boundary"),
                ));
            }
        },
    };

    let manifest_text = planned.manifest_text();
    let journal_path = target_canon.join(&planned.file_name);
    let manifest_path = target_canon.join(&planned.manifest_name);

    let mut pending_writes: Vec<(&PathBuf, &str, &[u8])> = Vec::new();
    for (path, name, expected) in [
        (
            &journal_path,
            planned.file_name.as_str(),
            planned.bytes.as_slice(),
        ),
        (
            &manifest_path,
            planned.manifest_name.as_str(),
            manifest_text.as_bytes(),
        ),
    ] {
        if crate::io::is_symlink_entry(path) {
            return Err(refusal(
                journal,
                "store",
                "a symlink occupies the export target name",
            ));
        }
        match world.read_file(path) {
            Ok(Some(existing)) if existing == expected => {}
            Ok(Some(_)) => {
                return Err(refusal(
                    journal,
                    "mismatch",
                    "a file at the export target already holds other bytes",
                ));
            }
            Ok(None) => pending_writes.push((path, name, expected)),
            Err(err) => {
                return Err(refusal(
                    journal,
                    "store",
                    &format!("the export target cannot be read: {err}"),
                ));
            }
        }
    }

    let effective = policy.effective_policy(world);
    let age = shipped(journal.last_time_of(Kind::AuditExport), now);
    let public = LabelSet::public();
    if check(&effective, &Dest::Audit, Some(&public), None, now, age).is_denied() {
        return Err(refusal(
            journal,
            "label",
            "the audit destination refused the export",
        ));
    }

    if !pending_writes.is_empty() {
        let transfers: Vec<Transfer> = pending_writes
            .iter()
            .map(|(path, _, bytes)| Transfer::write_path(path, bytes))
            .collect();
        let delivery = Delivery::new(transfers, None);
        let allowed = match check(
            &effective,
            &Dest::Audit,
            Some(&public),
            Some(&delivery),
            now,
            age,
        ) {
            Decision::Allowed(allowed) => allowed,
            Decision::Denied(denial) => {
                let reason = match denial.reason {
                    Reason::NoRow | Reason::Expired => "no-row",
                    Reason::Mismatch => "mismatch",
                    _ => "label",
                };
                return Err(refusal(
                    journal,
                    reason,
                    "the audit destination refused the export",
                ));
            }
        };

        let write_set = fieldbook_core::audit::WriteSet {
            labels: public.clone(),
            files: pending_writes
                .iter()
                .map(|(_, name, bytes)| {
                    fieldbook_core::audit::WriteFile::new(
                        (*name).to_owned(),
                        Sha256::digest(bytes).as_str().to_owned(),
                    )
                })
                .collect(),
            affected: Vec::new(),
        };
        let audited = journal
            .begin_export("audit export", &write_set, &allowed, &target_canon)
            .map_err(|err| refusal(journal, "store", &format!("the export cannot begin: {err}")))?;

        for (path, _, bytes) in &pending_writes {
            match crate::io::write_export(world, &allowed, &audited, path, bytes) {
                Ok(_) => {}
                Err(crate::io::WriteExportError::Conflict) => {
                    let _ = journal.end(audited, Word::new_static("failed"));
                    return Err(refusal(
                        journal,
                        "mismatch",
                        "a file at the export target already holds other bytes",
                    ));
                }
                Err(crate::io::WriteExportError::Io(err)) => {
                    let _ = journal.end(audited, Word::new_static("failed"));
                    return Err(refusal(
                        journal,
                        "store",
                        &format!("the export cannot be written: {err}"),
                    ));
                }
            }
        }
        journal
            .end(audited, Word::new_static("ok"))
            .map_err(|err| refusal(journal, "store", &format!("the export cannot end: {err}")))?;
    }

    let store_uid_typed = StoreUid::parse(&store_uid).unwrap_or_else(|_| StoreUid::nil());
    journal
        .append_payload(EventPayload::AuditExport {
            from_seq: Count::new(planned.first_seq),
            to_seq: Count::new(planned.last_seq),
            head: planned.head.clone(),
            policy: policy.hash.clone(),
            store_uid: store_uid_typed,
        })
        .map_err(|err| {
            refusal(
                journal,
                "store",
                &format!("the export cannot be recorded: {err}"),
            )
        })?;

    Ok(ExportReport {
        written: true,
        events: planned.events(),
        first_seq: planned.first_seq,
        last_seq: planned.last_seq,
        head: planned.head.clone(),
        file: planned.file_name.clone(),
        manifest: planned.manifest_name.clone(),
        path: target_canon,
        journal_end: planned.last_seq,
    })
}

/// The first entry of this run's `journal.open` `stores` list, or the nil UUID.
#[must_use]
pub fn store_uid_of(journal: &Journal<'_>) -> String {
    journal.stores().first().map_or_else(
        || fieldbook_core::audit::NIL_UUID.to_owned(),
        |uid| uid.as_str().to_owned(),
    )
}
