//! `fieldbook add <folder> --propose`: extract, classify, correlate, and queue inbox candidates
//! (`review-queue` steps 5, 19, 20, 21).
//!
//! **Responsibility.** Walk an inbox folder in deterministic byte order, enforce type and label
//! refusals (`FB0821`, `FB0400`, `FB0410`, `FB0822`) before queue/register lookups, stage
//! extracted text into `<state>/staging/<sha256>/`, run [`run_pipeline`], check `Act::Propose`
//! authorization (`FB0807`), append `queue.propose` before writing `queue/P-nnnn.toml`, and save
//! `reports/last-add.json`.
//!
//! **Rules.** Never writes any file under `corpus/`. Every state write uses
//! `journal.state_scope(&lease)`.

use std::fmt::Write as _;
use std::path::Path;

use fieldbook_core::add::{check_type, needs_extraction};
use fieldbook_core::audit::kind::{AdapterId, ProposalId, QueueAdapters, QueuePayload};
use fieldbook_core::audit::vocab::PROPOSAL_KIND_WORDS;
use fieldbook_core::audit::{EventPayload, RefuseAbout, Sha256, StoreId, Via, Word};
use fieldbook_core::authz::{Act, Authz, Groups, PolicyReaders, Scope};
use fieldbook_core::check::{self, Code, Host};
use fieldbook_core::extraction::{ExtractError, WorkbookRefusal};
use fieldbook_core::labels::{self, LabelContext, LabelSet, StoreRule};
use fieldbook_core::pipeline::candidate::Candidate;
use fieldbook_core::pipeline::proposal::{ProposalKind, ProposalState, SourceChoice};
use fieldbook_core::pipeline::queue::next_id;
use fieldbook_core::pipeline::view::CorpusView;
use fieldbook_core::policy::{EffectivePolicy, FloorKind, Policy};
use fieldbook_core::report::{AddFileReport, AddFileResult, AddReport};

use crate::adapters::pipeline::{Outcome as PipelineOutcome, RunError, Stages, run_pipeline};
use crate::add::{label_context, record_add_refusal};
use crate::cli::{AddArgs, EXIT_FINDINGS, EXIT_IO, EXIT_OK, EXIT_USAGE};
use crate::io::{JournalError, WorldError};
use crate::queue::{GateError, gate};
use crate::report::{FileReportEntry, build_add_report, render_add_json, save_last_add_report};
use crate::{Outcome, World};

struct DefaultGroups;
impl Groups for DefaultGroups {
    fn in_group(&self, _group: &str) -> Option<bool> {
        None
    }
}

/// Runs `fieldbook add <folder> --propose` with default stages and policy-derived authorization.
#[must_use]
pub fn run(args: &AddArgs, world: &dyn World, eff: &EffectivePolicy) -> Outcome {
    let groups = DefaultGroups;
    let authz = PolicyReaders::from_state(eff.state(), &groups);
    let policy = eff
        .state()
        .policy()
        .unwrap_or_else(|| Policy::floor(FloorKind::for_machine(world.has_company_store())));
    run_with_policy_and_authz(args, world, &policy, &authz, None)
}

/// Runs `fieldbook add <folder> --propose` with explicit [`Policy`], [`Authz`], and optional
/// scripted [`Stages`] (used by integration tests).
#[must_use]
pub fn run_with_policy_and_authz(
    args: &AddArgs,
    world: &dyn World,
    policy: &Policy,
    authz: &dyn Authz,
    override_stages: Option<&Stages>,
) -> Outcome {
    if args.source.is_some() {
        return Outcome {
            stdout: String::new(),
            stderr: "error: --source cannot be used with --propose\n".to_owned(),
            code: EXIT_USAGE,
        };
    }
    if args.metadata_only {
        return Outcome {
            stdout: String::new(),
            stderr: "error: --metadata-only cannot be used with --propose\n".to_owned(),
            code: EXIT_USAGE,
        };
    }

    let inbox_dir = world.state_dir().join("inbox");
    let Ok((input_path, is_dir)) =
        crate::io::inspect_add_input(&args.file, world.cwd(), world.state_dir())
    else {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: add --propose folder must be {} or inside it\n",
                inbox_dir.display()
            ),
            code: EXIT_USAGE,
        };
    };

    if !is_dir || !is_inside_inbox(world.cwd(), &input_path, &inbox_dir) {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: add --propose folder must be {} or inside it\n",
                inbox_dir.display()
            ),
            code: EXIT_USAGE,
        };
    }

    let inbox_prefix = relative_prefix_in_inbox(world.cwd(), &input_path, &inbox_dir);

    let lease = match world.write_lease() {
        Ok(l) => l,
        Err(err) => return io_err(&err),
    };
    let journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };

    // Resolve label context ONCE for the run: company store + --confirm-public refuses once
    // before the first file (FB0822, reason = label, exit 1).
    let label_ctx = match label_context(world, args.confirm_public) {
        Ok(ctx) => ctx,
        Err(refusal) => {
            if let Err(err) = record_add_refusal(
                &journal,
                refusal.code,
                None,
                None,
                Some(refusal.labels.clone()),
            ) {
                return journal_err(&err);
            }
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[{}]: --confirm-public is refused when a company store is present\n",
                    refusal.code.id()
                ),
                code: EXIT_FINDINGS,
            };
        }
    };

    let candidates = match crate::io::enumerate_folder_candidates(&input_path, args.recursive) {
        Ok(list) => list,
        Err(err) => return io_err(&err),
    };

    let tree = match world.read_tree_under(&lease) {
        Ok(t) => t,
        Err(err) => return io_err(&err),
    };
    let (model, _) = check::load(&Host::new(tree, world.today()), &check::Options::new(false));
    let view = CorpusView::from_model(&model);
    let default_stages;
    let stages = match override_stages {
        Some(s) => s,
        None => {
            default_stages = Stages::defaults(&model);
            &default_stages
        }
    };

    let mut used_ids = match crate::io::queue::all_proposal_ids(world.state_dir()) {
        Ok(ids) => ids,
        Err(err) => return io_err(&err),
    };

    let marking_rules = policy.marking_rules();
    let git_ctx = match crate::io::root::git_context(world, world.tree_root()) {
        Ok(c) => c,
        Err(err) => return io_err(&err),
    };

    let mut text_out = String::new();
    let mut stderr = String::new();
    let mut entries: Vec<FileReportEntry> = Vec::with_capacity(candidates.len());
    let mut had_refused_or_failed = false;
    let mut propose_gate_passed = false;

    for cand in &candidates {
        let inbox_rel = if inbox_prefix.is_empty() {
            cand.rel_name.clone()
        } else {
            format!("{inbox_prefix}/{}", cand.rel_name)
        };

        let bytes = match world.read_file(&cand.disk_path) {
            Ok(Some(b)) => b,
            Ok(None) => {
                return io_err(&WorldError::new(
                    &cand.disk_path,
                    "candidate disappeared during read",
                ));
            }
            Err(err) => return io_err(&err),
        };
        let byte_len = bytes.len() as u64;
        let file_sha = Sha256::digest(&bytes);
        let name_sha = Sha256::digest(inbox_rel.as_bytes());

        // 1. FB0821 type check FIRST.
        if let Err(type_refusal) = check_type(&inbox_rel, &bytes, StoreId::Corpus) {
            if let Err(err) = record_add_refusal(
                &journal,
                type_refusal.code,
                Some(file_sha.clone()),
                Some(name_sha),
                None,
            ) {
                return journal_err(&err);
            }
            had_refused_or_failed = true;
            let _ = writeln!(
                text_out,
                "refused   {}  {}",
                type_refusal.code.id(),
                cand.rel_name
            );
            entries.push(FileReportEntry {
                file: AddFileReport {
                    name: cand.rel_name.clone(),
                    result: AddFileResult::Refused,
                    id: None,
                    proposal: None,
                    ticket: None,
                    sha256: file_sha.as_str().to_owned(),
                    bytes: byte_len,
                    needs_extraction: false,
                    code: Some(type_refusal.code.id().to_owned()),
                    adapter: None,
                    cause: None,
                },
                observed_labels: None,
            });
            continue;
        }

        // 2. Labeller and Corpus admission (FB0400 / FB0410 / FB0415) BEFORE waiting/rejected/present lookup.
        let mut labels = raw_candidate_labels(&inbox_rel, &bytes, policy, &label_ctx);
        if let Err(refusal) = check_corpus_labels(&labels, git_ctx) {
            if let Err(err) = record_add_refusal(
                &journal,
                refusal.code,
                Some(file_sha.clone()),
                Some(name_sha),
                Some(refusal.labels.clone()),
            ) {
                return journal_err(&err);
            }
            had_refused_or_failed = true;
            let _ = writeln!(
                text_out,
                "refused   {}  {}",
                refusal.code.id(),
                cand.rel_name
            );
            entries.push(FileReportEntry {
                file: AddFileReport {
                    name: cand.rel_name.clone(),
                    result: AddFileResult::Refused,
                    id: None,
                    proposal: None,
                    ticket: None,
                    sha256: file_sha.as_str().to_owned(),
                    bytes: byte_len,
                    needs_extraction: false,
                    code: Some(refusal.code.id().to_owned()),
                    adapter: None,
                    cause: None,
                },
                observed_labels: Some(refusal.labels),
            });
            continue;
        }

        // 3. Waiting / rejected / present lookup.
        match crate::io::queue::find_existing_for_hash(world.state_dir(), file_sha.as_str()) {
            Ok(Some((existing_id, ProposalState::Rejected))) => {
                let _ = writeln!(text_out, "rejected  {existing_id}  {}", cand.rel_name);
                entries.push(FileReportEntry {
                    file: AddFileReport {
                        name: cand.rel_name.clone(),
                        result: AddFileResult::Rejected,
                        id: None,
                        proposal: Some(existing_id),
                        ticket: None,
                        sha256: file_sha.as_str().to_owned(),
                        bytes: byte_len,
                        needs_extraction: false,
                        code: None,
                        adapter: None,
                        cause: None,
                    },
                    observed_labels: Some(labels),
                });
                continue;
            }
            Ok(Some((existing_id, _))) => {
                let _ = writeln!(text_out, "waiting   {existing_id}  {}", cand.rel_name);
                entries.push(FileReportEntry {
                    file: AddFileReport {
                        name: cand.rel_name.clone(),
                        result: AddFileResult::Waiting,
                        id: None,
                        proposal: Some(existing_id),
                        ticket: None,
                        sha256: file_sha.as_str().to_owned(),
                        bytes: byte_len,
                        needs_extraction: false,
                        code: None,
                        adapter: None,
                        cause: None,
                    },
                    observed_labels: Some(labels),
                });
                continue;
            }
            Ok(None) => {}
            Err(err) => return io_err(&err),
        }

        if let Some(vid) = view.has_hash(file_sha.as_str()) {
            let _ = writeln!(text_out, "present   {vid}  {}", cand.rel_name);
            entries.push(FileReportEntry {
                file: AddFileReport {
                    name: cand.rel_name.clone(),
                    result: AddFileResult::Present,
                    id: Some(vid.to_string()),
                    proposal: None,
                    ticket: None,
                    sha256: file_sha.as_str().to_owned(),
                    bytes: byte_len,
                    needs_extraction: needs_extraction(&cand.rel_name),
                    code: None,
                    adapter: None,
                    cause: None,
                },
                observed_labels: Some(labels),
            });
            continue;
        }

        // 4. Ask Authz gate with Act::Propose before extracting/staging/creating the first proposal.
        if !propose_gate_passed {
            let scope = Scope::new(StoreId::Corpus, labels.clone());
            let about = RefuseAbout {
                sha256: Some(file_sha.clone()),
                name_sha256: Some(name_sha.clone()),
                labels: Some(labels.clone()),
                ..RefuseAbout::default()
            };
            match gate(world, &journal, authz, "add", Act::Propose, &scope, &about) {
                Ok(_) => propose_gate_passed = true,
                Err(GateError::Refused(refused)) => {
                    return Outcome {
                        stdout: String::new(),
                        stderr: format!("{}\n", refused.message),
                        code: EXIT_FINDINGS,
                    };
                }
                Err(GateError::Io(err)) => return journal_err(&err),
            }
        }

        // 5. Extraction: staged@1 wins when staging/<sha256>/extraction.toml exists;
        //    malformed declared staging NEVER silently falls back.
        let ext = file_extension(&cand.rel_name);
        let (extraction, extractor_adapter) =
            if crate::io::queue::has_staging(world, file_sha.as_str()) {
                match crate::io::queue::read_verified_extraction(world, file_sha.as_str()) {
                    Ok(verified) => {
                        match crate::io::queue::extraction_from_verified(
                            &verified,
                            world.state_dir(),
                        ) {
                            Ok(extracted) => {
                                // Scan staged extraction text for markings just like live extractors.
                                let ext_labels = Candidate::labels_for_extraction(
                                    Some(&extracted),
                                    &marking_rules,
                                    &label_ctx,
                                );
                                labels = labels.union(&ext_labels);
                                if let Err(refusal) = check_corpus_labels(&labels, git_ctx) {
                                    if let Err(err) = record_add_refusal(
                                        &journal,
                                        refusal.code,
                                        Some(file_sha.clone()),
                                        Some(name_sha),
                                        Some(refusal.labels.clone()),
                                    ) {
                                        return journal_err(&err);
                                    }
                                    had_refused_or_failed = true;
                                    let _ = writeln!(
                                        text_out,
                                        "refused   {}  {}",
                                        refusal.code.id(),
                                        cand.rel_name
                                    );
                                    entries.push(FileReportEntry {
                                        file: AddFileReport {
                                            name: cand.rel_name.clone(),
                                            result: AddFileResult::Refused,
                                            id: None,
                                            proposal: None,
                                            ticket: None,
                                            sha256: file_sha.as_str().to_owned(),
                                            bytes: byte_len,
                                            needs_extraction: false,
                                            code: Some(refusal.code.id().to_owned()),
                                            adapter: None,
                                            cause: None,
                                        },
                                        observed_labels: Some(refusal.labels),
                                    });
                                    continue;
                                }
                                (Some(extracted), Some("staged@1".to_owned()))
                            }
                            Err(err) => {
                                had_refused_or_failed = true;
                                let cause = err.to_string();
                                let _ = writeln!(
                                    text_out,
                                    "refused   staged@1  {}  ({cause})",
                                    cand.rel_name
                                );
                                entries.push(FileReportEntry {
                                    file: AddFileReport {
                                        name: cand.rel_name.clone(),
                                        result: AddFileResult::Refused,
                                        id: None,
                                        proposal: None,
                                        ticket: None,
                                        sha256: file_sha.as_str().to_owned(),
                                        bytes: byte_len,
                                        needs_extraction: false,
                                        code: None,
                                        adapter: Some("staged@1".to_owned()),
                                        cause: Some(cause),
                                    },
                                    observed_labels: Some(labels),
                                });
                                continue;
                            }
                        }
                    }
                    Err(err) => {
                        had_refused_or_failed = true;
                        let cause = err.to_string();
                        let _ =
                            writeln!(text_out, "refused   staged@1  {}  ({cause})", cand.rel_name);
                        entries.push(FileReportEntry {
                            file: AddFileReport {
                                name: cand.rel_name.clone(),
                                result: AddFileResult::Refused,
                                id: None,
                                proposal: None,
                                ticket: None,
                                sha256: file_sha.as_str().to_owned(),
                                bytes: byte_len,
                                needs_extraction: false,
                                code: None,
                                adapter: Some("staged@1".to_owned()),
                                cause: Some(cause),
                            },
                            observed_labels: Some(labels),
                        });
                        continue;
                    }
                }
            } else if let Some(extractor) = (stages.extractors)(&ext, &bytes) {
                match extractor.extract(&bytes, &ext) {
                    Ok(extracted) => {
                        // Also scan extracted text for markings (e.g. banners inside XLSX cells).
                        let ext_labels = Candidate::labels_for_extraction(
                            Some(&extracted),
                            &marking_rules,
                            &label_ctx,
                        );
                        labels = labels.union(&ext_labels);
                        if let Err(refusal) = check_corpus_labels(&labels, git_ctx) {
                            if let Err(err) = record_add_refusal(
                                &journal,
                                refusal.code,
                                Some(file_sha.clone()),
                                Some(name_sha),
                                Some(refusal.labels.clone()),
                            ) {
                                return journal_err(&err);
                            }
                            had_refused_or_failed = true;
                            let _ = writeln!(
                                text_out,
                                "refused   {}  {}",
                                refusal.code.id(),
                                cand.rel_name
                            );
                            entries.push(FileReportEntry {
                                file: AddFileReport {
                                    name: cand.rel_name.clone(),
                                    result: AddFileResult::Refused,
                                    id: None,
                                    proposal: None,
                                    ticket: None,
                                    sha256: file_sha.as_str().to_owned(),
                                    bytes: byte_len,
                                    needs_extraction: false,
                                    code: Some(refusal.code.id().to_owned()),
                                    adapter: None,
                                    cause: None,
                                },
                                observed_labels: Some(refusal.labels),
                            });
                            continue;
                        }
                        let state_audited = match journal.state_scope(&lease) {
                            Ok(a) => a,
                            Err(err) => return journal_err(&err),
                        };
                        if let Err(err) = crate::io::queue::write_staging(
                            world,
                            &state_audited,
                            file_sha.as_str(),
                            extractor.id(),
                            &extracted,
                        ) {
                            return io_err(&err);
                        }
                        (Some(extracted), Some(extractor.id().to_owned()))
                    }
                    Err(extract_err) => {
                        had_refused_or_failed = true;
                        let cause = extract_error_cause(&extract_err);
                        let _ = writeln!(
                            text_out,
                            "refused   {}  {}  ({extract_err})",
                            extractor.id(),
                            cand.rel_name
                        );
                        entries.push(FileReportEntry {
                            file: AddFileReport {
                                name: cand.rel_name.clone(),
                                result: AddFileResult::Refused,
                                id: None,
                                proposal: None,
                                ticket: None,
                                sha256: file_sha.as_str().to_owned(),
                                bytes: byte_len,
                                needs_extraction: false,
                                code: None,
                                adapter: Some(extractor.id().to_owned()),
                                cause: Some(cause),
                            },
                            observed_labels: Some(labels),
                        });
                        continue;
                    }
                }
            } else {
                (None, None)
            };

        let candidate = Candidate {
            file: inbox_rel.clone(),
            sha256: file_sha.as_str().to_owned(),
            bytes: byte_len,
            ext,
            labels: labels.clone(),
            origin: None,
            extraction,
        };

        // 6. Run pipeline stages.
        match run_pipeline(stages, &view, &candidate) {
            Ok(PipelineOutcome::Present(vid)) => {
                let _ = writeln!(text_out, "present   {vid}  {}", cand.rel_name);
                entries.push(FileReportEntry {
                    file: AddFileReport {
                        name: cand.rel_name.clone(),
                        result: AddFileResult::Present,
                        id: Some(vid.to_string()),
                        proposal: None,
                        ticket: None,
                        sha256: file_sha.as_str().to_owned(),
                        bytes: byte_len,
                        needs_extraction: needs_extraction(&cand.rel_name),
                        code: None,
                        adapter: None,
                        cause: None,
                    },
                    observed_labels: Some(labels),
                });
            }
            Err(RunError::Failed(code, stage)) => {
                had_refused_or_failed = true;
                let _ = writeln!(
                    text_out,
                    "failed    {}  {}  ({stage})",
                    code.id(),
                    cand.rel_name
                );
                entries.push(FileReportEntry {
                    file: AddFileReport {
                        name: cand.rel_name.clone(),
                        result: AddFileResult::Failed,
                        id: None,
                        proposal: None,
                        ticket: None,
                        sha256: file_sha.as_str().to_owned(),
                        bytes: byte_len,
                        needs_extraction: false,
                        code: Some(code.id().to_owned()),
                        adapter: None,
                        cause: Some(stage.to_owned()),
                    },
                    observed_labels: Some(labels),
                });
            }
            Err(RunError::Deferred(ticket)) => {
                let _ = writeln!(text_out, "deferred  {}  {}", ticket.id, cand.rel_name);
                entries.push(FileReportEntry {
                    file: AddFileReport {
                        name: cand.rel_name.clone(),
                        result: AddFileResult::Deferred,
                        id: None,
                        proposal: None,
                        ticket: Some(ticket.id.to_string()),
                        sha256: file_sha.as_str().to_owned(),
                        bytes: byte_len,
                        needs_extraction: false,
                        code: None,
                        adapter: None,
                        cause: None,
                    },
                    observed_labels: Some(labels),
                });
            }
            Ok(PipelineOutcome::Proposed { mut proposal, .. }) => {
                let new_id = match next_id(&used_ids) {
                    Ok(id) => id,
                    Err(err) => {
                        return Outcome {
                            stdout: String::new(),
                            stderr: format!("error: {err}\n"),
                            code: EXIT_USAGE,
                        };
                    }
                };
                proposal.id = new_id.clone();
                proposal.writer = journal.writer();
                if let (Some(meta), Some(adapter)) = (&mut proposal.extraction, &extractor_adapter)
                {
                    meta.adapter = adapter.clone();
                }

                // Append queue.propose BEFORE writing proposal file; failure writes nothing and exits 3.
                let queue_payload = match build_propose_payload(
                    &proposal,
                    &file_sha,
                    extractor_adapter.as_deref(),
                    stages.classifier.id(),
                    stages.correlator.id(),
                ) {
                    Ok(p) => p,
                    Err(msg) => {
                        return Outcome {
                            stdout: String::new(),
                            stderr: format!("error: {msg}\n"),
                            code: EXIT_IO,
                        };
                    }
                };

                if let Err(err) = journal.append_payload(EventPayload::QueuePropose {
                    queue: queue_payload,
                }) {
                    return journal_err(&err);
                }

                let state_audited = match journal.state_scope(&lease) {
                    Ok(a) => a,
                    Err(err) => return journal_err(&err),
                };
                if let Err(err) = crate::io::queue::write_proposal(world, &state_audited, &proposal)
                {
                    return io_err(&err);
                }
                used_ids.push(new_id.clone());

                if proposal.kind == ProposalKind::NewVersion
                    && let Some(SourceChoice::Existing(sid)) = &proposal.source_choice
                {
                    let _ = writeln!(
                        text_out,
                        "proposed  {new_id}  new_version  {}  (of {sid})",
                        cand.rel_name
                    );
                } else {
                    let _ = writeln!(
                        text_out,
                        "proposed  {new_id}  {}  {}",
                        proposal.kind.as_str(),
                        cand.rel_name
                    );
                }

                if proposal.extraction.is_none() {
                    let _ = writeln!(
                        text_out,
                        "warning   {}  {}",
                        Code::Fb0825.id(),
                        cand.rel_name
                    );
                }

                entries.push(FileReportEntry {
                    file: AddFileReport {
                        name: cand.rel_name.clone(),
                        result: AddFileResult::Proposed,
                        id: None,
                        proposal: Some(new_id),
                        ticket: None,
                        sha256: file_sha.as_str().to_owned(),
                        bytes: byte_len,
                        needs_extraction: false,
                        code: None,
                        adapter: None,
                        cause: None,
                    },
                    observed_labels: Some(labels),
                });
            }
        }
    }

    let exit = if had_refused_or_failed {
        EXIT_FINDINGS
    } else {
        EXIT_OK
    };
    let dir_display = display_dir(&args.file);
    let mut report = build_add_report(dir_display, &entries, StoreId::Corpus, policy, exit);
    report.verb = "add --propose".to_owned();

    if !save_last_add_report(world, &journal, &lease, policy, &report) {
        stderr.push_str("report not saved\n");
    }

    let stdout = if args.json {
        render_add_json(&report)
    } else {
        append_done_summary(&mut text_out, &report);
        text_out
    };

    Outcome {
        stdout,
        stderr,
        code: exit,
    }
}

fn build_propose_payload(
    proposal: &fieldbook_core::pipeline::Proposal,
    file_sha: &Sha256,
    extractor_adapter: Option<&str>,
    classifier_id: &str,
    correlator_id: &str,
) -> Result<QueuePayload, String> {
    let proposal_id = ProposalId::parse(&proposal.id).map_err(|e| e.to_string())?;
    let proposal_kind = Word::from_closed(proposal.kind.as_str(), PROPOSAL_KIND_WORDS)
        .map_err(|e| e.to_string())?;
    let extractor = match extractor_adapter {
        Some(a) => Some(AdapterId::parse(a).map_err(|e| e.to_string())?),
        None => None,
    };
    let classifier = AdapterId::parse(classifier_id).ok();
    let correlator = AdapterId::parse(correlator_id).ok();
    Ok(QueuePayload {
        labels: proposal.labels.clone(),
        proposal: proposal_id,
        proposal_kind,
        sha256: Some(file_sha.clone()),
        adapters: QueueAdapters {
            extractor,
            classifier,
            correlator,
            admit: None,
            decide: None,
        },
    })
}

fn check_corpus_labels(
    labels: &LabelSet,
    git_ctx: fieldbook_core::labels::GitContext,
) -> Result<(), fieldbook_core::labels::Refusal> {
    labels::admit(labels, &StoreRule::corpus())?;
    labels::git_guard(labels, git_ctx)?;
    Ok(())
}

fn raw_candidate_labels(
    file_name: &str,
    bytes: &[u8],
    policy: &Policy,
    context: &LabelContext,
) -> LabelSet {
    let rules = policy.marking_rules();
    let text = String::from_utf8_lossy(bytes);
    let mut set = labels::for_text(&text, &rules, context);
    if let Some(found) = labels::markings_in(file_name, &rules) {
        set = set.union(&found);
    }
    set
}

fn is_inside_inbox(cwd: &Path, input_path: &Path, inbox_dir: &Path) -> bool {
    let Ok(resolved_input) = crate::io::root::resolve_canonical_with_tail(cwd, input_path) else {
        return false;
    };
    let Ok(resolved_inbox) = crate::io::root::resolve_canonical_with_tail(cwd, inbox_dir) else {
        return false;
    };
    resolved_input == resolved_inbox || resolved_input.starts_with(&resolved_inbox)
}

fn relative_prefix_in_inbox(cwd: &Path, input_path: &Path, inbox_dir: &Path) -> String {
    let Ok(resolved_input) = crate::io::root::resolve_canonical_with_tail(cwd, input_path) else {
        return String::new();
    };
    let Ok(resolved_inbox) = crate::io::root::resolve_canonical_with_tail(cwd, inbox_dir) else {
        return String::new();
    };
    match resolved_input.strip_prefix(&resolved_inbox) {
        Ok(rel) if !rel.as_os_str().is_empty() => rel
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/"),
        _ => String::new(),
    }
}

fn file_extension(rel_name: &str) -> String {
    let base = rel_name.rsplit(['/', '\\']).next().unwrap_or(rel_name);
    match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

fn extract_error_cause(err: &ExtractError) -> String {
    match err {
        ExtractError::NotText => "not_text".to_owned(),
        ExtractError::TooLarge { .. } => "too_large".to_owned(),
        ExtractError::ToolMissing(_) => "tool_missing".to_owned(),
        ExtractError::ToolFailed { .. } => "tool_failed".to_owned(),
        ExtractError::Missing(_) => "missing".to_owned(),
        ExtractError::NotWorkbook(WorkbookRefusal::OldFormat) => {
            "not_workbook:old_format".to_owned()
        }
        ExtractError::NotWorkbook(WorkbookRefusal::Binary) => "not_workbook:binary".to_owned(),
        ExtractError::NotWorkbook(WorkbookRefusal::Unreadable) => {
            "not_workbook:unreadable".to_owned()
        }
    }
}

fn display_dir(raw: &Path) -> String {
    raw.to_string_lossy().replace('\\', "/")
}

fn append_done_summary(out: &mut String, report: &AddReport) {
    let c = &report.counts;
    let mut parts = Vec::new();
    if c.proposed > 0 {
        parts.push(format!("{} proposed", c.proposed));
    }
    if c.waiting > 0 {
        parts.push(format!("{} waiting", c.waiting));
    }
    if c.rejected > 0 {
        parts.push(format!("{} rejected", c.rejected));
    }
    if c.present > 0 {
        parts.push(format!("{} present", c.present));
    }
    if c.refused > 0 {
        parts.push(format!("{} refused", c.refused));
    }
    if c.failed > 0 {
        parts.push(format!("{} failed", c.failed));
    }
    if c.deferred > 0 {
        parts.push(format!("{} deferred", c.deferred));
    }
    if parts.is_empty() {
        out.push_str("done: 0 proposed\n");
    } else {
        let _ = writeln!(out, "done: {}", parts.join(", "));
    }
}

fn io_err(err: &WorldError) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{err}\n"),
        code: EXIT_IO,
    }
}

fn journal_err(err: &JournalError) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{err}\n"),
        code: err.exit_code(),
    }
}
