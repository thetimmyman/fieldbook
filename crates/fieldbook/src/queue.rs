//! Review-queue commands (`queue list`, `show`, `review`, `accept`, `reject`), the
//! human-acceptance gate, pre-checks, and crash-safe recovery (`review-queue` steps 6–10, 16–18,
//! 23–24, 26–28).
//!
//! **Responsibility.**
//! - `gate`: enforce terminal, role (`owner`/`lead`), and `Authz::allow` in strict order,
//!   appending one `refuse` event on denial and keeping stdout empty.
//! - `run_prechecks`: evaluate source freshness (`FB0820`), journal provenance across all
//!   segments (`FB0917`, for every kind including opaque notes), and missing extraction (`FB0825`).
//! - `list` / `show`: read-only text and `--json` views (never open or append to the journal;
//!   never replan completed proposals).
//! - `accept`: hold NO lease while displaying or prompting; re-scan edited text for markings;
//!   recheck plan, authorization, and provenance under the exclusive store lease; persist
//!   labelled `queue/confirmed/<id>.toml` and text-free `queue/acceptance.toml` before content
//!   commit; recover interrupted phases idempotently without duplicate allocation or events.
//! - `reject`: gate + closed reason word -> `queue.reject` -> move to `queue/done/`.
//! - `review`: gate once -> walk waiting proposals in id order with field and source-choice edits.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use fieldbook_core::add::{AddOptions, CompletedSourceCells, plan_add_with_allocation};
use fieldbook_core::asked::InputGraph;
use fieldbook_core::audit::kind::{AdapterId, ProposalId, QueueAdapters, QueuePayload};
use fieldbook_core::audit::vocab::{PROPOSAL_KIND_WORDS, QUEUE_REJECT_REASONS};
use fieldbook_core::audit::{
    Actor, Count, Event, EventPayload, Id, OperationIntent, OperationKey, RecordRef, RefuseAbout,
    Role, Sha256, StoreId, Verb, Via, Word, WriteFile, WriteSet, completed_after_hash,
    normalize_affected, request_sha256,
};
use fieldbook_core::authz::{Act, Authz, AuthzDecision, Groups, PolicyReaders, Scope};
use fieldbook_core::check::{self, Code, Host, Model};
use fieldbook_core::extraction::page_stem;
use fieldbook_core::hash::sha256_hex;
use fieldbook_core::ids::{SourceId, VersionId};
use fieldbook_core::labels::dependencies::ItemRef;
use fieldbook_core::labels::{self, LabelSet, MarkingRules, StoreRule, effective_item};
use fieldbook_core::pipeline::admit::{
    AdmitError, AdmitOutcome, Edits, PlannedWrite, WriteSource, apply_edits,
};
use fieldbook_core::pipeline::candidate::{SuggestField, VerifiedExtraction, Vocab};
use fieldbook_core::pipeline::proposal::{
    Proposal, ProposalBody, ProposalKind, ProposalState, SourceChoice,
};
use fieldbook_core::pipeline::queue::{
    CheckFinding, CheckKind, CheckSeverity, Checks, Header, RejectReason, finish_accept,
    finish_reject, remaining_cells, render_list, render_show_with_describe,
};
use fieldbook_core::pipeline::suggest::By;
use fieldbook_core::pipeline::view::CorpusView;
use fieldbook_core::policy::{EffectivePolicy, FloorKind, Policy};
use fieldbook_core::ports::{ProvenanceRef, verify_provenance};
use fieldbook_core::report::{
    QueueList, QueuePreviewReason, QueueShow, QueueShowCompletion, QueueShowPreview,
    QueueShowPreviewFile, QueueShowSourceChoice,
};
use fieldbook_core::schema::table::{self, Row};

use crate::adapters::pipeline::Stages;
use crate::cli::{
    EXIT_FINDINGS, EXIT_IO, EXIT_OK, EXIT_USAGE, QueueAcceptArgs, QueueArgs, QueueListArgs,
    QueueRejectArgs, QueueShowArgs, QueueSubcommand,
};
use crate::ctx::Ctx;
use crate::io::queue::{AcceptanceIntent, AcceptancePhase, ConfirmedSnapshot};
use crate::io::{Journal, JournalError, Recovery, StoreLease, WorldError};
use crate::kinds::{AdmitEnv, KINDS, KindRow, find_kind_in};
use crate::policy::PolicyCtx;
use crate::{Outcome, World};

struct DefaultGroups;
impl Groups for DefaultGroups {
    fn in_group(&self, _group: &str) -> Option<bool> {
        None
    }
}

/// Gate refusal returned when terminal, role, or authorization denies an act (`review-queue` step 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// Catalogue code (`FB0822` or `FB0807`).
    pub code: Code,
    /// Full diagnostic line (`error[FB0822]: ...` or `error[FB0807]: ...`).
    pub message: String,
}

/// Failure returned by [`gate`]: either a policy/terminal/role refusal (`exit 1`) or an audit I/O
/// failure (`exit 3`).
#[derive(Debug)]
pub enum GateError {
    /// Refused by terminal, role, or `Authz` (refuse event already appended).
    Refused(Refused),
    /// Journal could not be read or appended.
    Io(JournalError),
}

/// Enforces the step-8 acceptance/proposal gate in strict order:
/// - For [`Act::Accept`]: (1) stdin & stdout are terminals (`FB0822`), (2) role is `owner` or
///   `lead` (`FB0822`), (3) `authz.allow(&actor, act, scope)` (`FB0807`).
/// - For [`Act::Propose`]: skips (1) and (2), asks only (3).
///
/// Every refusal appends one `refuse` event and returns [`GateError::Refused`] so the caller
/// writes the diagnostic to stderr with stdout empty and exits 1.
///
/// # Errors
///
/// Returns [`GateError::Refused`] on denial or [`GateError::Io`] if reading role or appending the
/// `refuse` event fails.
pub fn gate(
    world: &dyn World,
    journal: &Journal<'_>,
    authz: &dyn Authz,
    verb: &'static str,
    act: Act,
    scope: &Scope,
    about: &RefuseAbout,
) -> Result<Actor, GateError> {
    if act == Act::Accept && (!world.stdin_is_terminal() || !world.stdout_is_terminal()) {
        journal
            .refuse(Some(verb), Code::Fb0822, Word::new_static("authz"), about)
            .map_err(GateError::Io)?;
        return Err(GateError::Refused(Refused {
            code: Code::Fb0822,
            message: format!("error[FB0822]: {verb} needs a terminal"),
        }));
    }

    let (role, _) =
        crate::io::state::read_role_and_baseline(world.state_dir()).map_err(GateError::Io)?;

    if act == Act::Accept && role == Role::Agent {
        journal
            .refuse(Some(verb), Code::Fb0822, Word::new_static("authz"), about)
            .map_err(GateError::Io)?;
        return Err(GateError::Refused(Refused {
            code: Code::Fb0822,
            message: "error[FB0822]: role agent may not accept; set role in settings.toml"
                .to_owned(),
        }));
    }

    let actor = Actor::new(world.principal(), role, Via::Cli);
    if let AuthzDecision::Deny(_) = authz.allow(&actor, act, scope) {
        journal
            .refuse(Some(verb), Code::Fb0807, Word::new_static("authz"), about)
            .map_err(GateError::Io)?;
        return Err(GateError::Refused(Refused {
            code: Code::Fb0807,
            message: format!(
                "error[FB0807]: {} on {} is not allowed for this actor",
                act_word(act),
                scope.store.as_str()
            ),
        }));
    }

    Ok(actor)
}

const fn act_word(act: Act) -> &'static str {
    match act {
        Act::Read => "read",
        Act::Propose => "propose",
        Act::Accept => "accept",
        Act::Export => "export",
        Act::Admin => "admin",
    }
}

/// Top-level dispatcher for `fieldbook queue <subcommand>`.
#[must_use]
pub fn run(
    args: &QueueArgs,
    world: &dyn World,
    policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
) -> Outcome {
    let groups = DefaultGroups;
    let authz = PolicyReaders::from_state(eff.state(), &groups);
    run_with_deps(args, world, policy_ctx, eff, &authz, KINDS)
}

/// Dispatcher accepting explicit [`Authz`] and [`KindRow`] table (used by integration tests).
#[must_use]
pub fn run_with_deps(
    args: &QueueArgs,
    world: &dyn World,
    policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
    authz: &dyn Authz,
    kinds: &[KindRow],
) -> Outcome {
    match &args.command {
        QueueSubcommand::List(list_args) => run_list(list_args, world),
        QueueSubcommand::Show(show_args) => run_show(show_args, world, policy_ctx, eff, kinds),
        QueueSubcommand::Review => run_review(world, policy_ctx, eff, authz, kinds),
        QueueSubcommand::Accept(accept_args) => {
            run_accept(accept_args, world, policy_ctx, eff, authz, kinds)
        }
        QueueSubcommand::Reject(reject_args) => run_reject(reject_args, world, authz),
    }
}

/// Computes the live queue headers (marking stale file proposals without mutating files) and the
/// [`QueueList`] report. Shared by `queue list` and Desk page generation (`pages.rs`).
///
/// # Errors
///
/// Returns [`WorldError`] if queue files cannot be listed or fail header parsing.
pub fn build_queue_list(
    world: &dyn World,
    all: bool,
) -> Result<(Vec<Header>, QueueList), WorldError> {
    let mut headers = crate::io::queue::read_headers(world.state_dir(), true)?;
    for h in &mut headers {
        if h.state == ProposalState::Proposed
            && h.kind.is_source_bearing()
            && !inbox_file_matches(world, h.file.as_deref(), h.sha256.as_deref())
        {
            h.state = ProposalState::Stale;
        }
    }
    let report = QueueList::from_headers(&headers, all);
    Ok((headers, report))
}

fn inbox_file_matches(world: &dyn World, file: Option<&str>, sha256: Option<&str>) -> bool {
    let (Some(file), Some(expected_sha)) = (file, sha256) else {
        return false;
    };
    let path = world.state_dir().join("inbox").join(file);
    let Ok(Some(bytes)) = world.read_file(&path) else {
        return false;
    };
    Sha256::digest(&bytes).as_str() == expected_sha
}

fn run_list(args: &QueueListArgs, world: &dyn World) -> Outcome {
    let (headers, report) = match build_queue_list(world, args.all) {
        Ok(pair) => pair,
        Err(err) => return io_err(&err),
    };
    let stdout = if args.json {
        let mut json = serde_json::to_string_pretty(&report).unwrap_or_default();
        json.push('\n');
        json
    } else {
        render_list(&headers, args.all)
    };
    Outcome {
        stdout,
        stderr: String::new(),
        code: EXIT_OK,
    }
}

/// Runs the Step 7 pre-checks in order: (1) `check_source` (FB0820), (2) `verify_provenance` on
/// every `ai.calls` entry across all journal segments for every kind (FB0917), (3) missing
/// extraction warning (FB0825).
#[must_use]
pub fn run_prechecks(
    ctx: &Ctx<'_>,
    proposal: &Proposal,
    events: &[Event],
    kinds: &[KindRow],
) -> Checks {
    let mut findings = Vec::new();
    let is_completed = matches!(
        proposal.state,
        ProposalState::Accepted | ProposalState::Rejected
    );

    // (1) Source freshness check (FB0820) for non-completed proposals.
    if !is_completed {
        if proposal.state == ProposalState::Stale {
            let subject = proposal
                .candidate
                .as_ref()
                .map_or(proposal.id.as_str(), |c| c.file.as_str());
            findings.push(CheckFinding {
                check: CheckKind::Source,
                code: Code::Fb0820,
                severity: CheckSeverity::Error,
                seq: None,
                message: format!("proposal `{subject}` is stale"),
            });
        } else if let Some(row) = find_kind_in(kinds, proposal.kind.as_str()) {
            if let Err(code) = (row.check_source)(ctx, proposal) {
                let subject = proposal
                    .candidate
                    .as_ref()
                    .map_or(proposal.id.as_str(), |c| c.file.as_str());
                findings.push(CheckFinding {
                    check: CheckKind::Source,
                    code,
                    severity: CheckSeverity::Error,
                    seq: None,
                    message: format!("candidate file `{subject}` changed or is missing in inbox"),
                });
            }
        } else if proposal.kind.is_source_bearing()
            && !inbox_file_matches(
                ctx.io,
                proposal.candidate.as_ref().map(|c| c.file.as_str()),
                proposal.candidate.as_ref().map(|c| c.sha256.as_str()),
            )
        {
            let subject = proposal
                .candidate
                .as_ref()
                .map_or(proposal.id.as_str(), |c| c.file.as_str());
            findings.push(CheckFinding {
                check: CheckKind::Source,
                code: Code::Fb0820,
                severity: CheckSeverity::Error,
                seq: None,
                message: format!("candidate file `{subject}` changed or is missing in inbox"),
            });
        }
    }

    // (2) Provenance verification on every ai.calls entry, for EVERY proposal kind (including
    // opaque notes and unbuilt kinds). Model attribution also requires recorded calls.
    let mut verified_calls = Vec::new();
    let has_calls = proposal.ai.as_ref().is_some_and(|ai| !ai.calls.is_empty());
    if let Some(ai) = &proposal.ai {
        for call in &ai.calls {
            let ok = Sha256::parse(&call.output_sha256).is_ok_and(|sha| {
                verify_provenance(events, &ProvenanceRef::new(call.seq, sha)).is_ok()
            });
            verified_calls.push(ok);
            if !ok {
                findings.push(CheckFinding {
                    check: CheckKind::Provenance,
                    code: Code::Fb0917,
                    severity: CheckSeverity::Error,
                    seq: Some(call.seq),
                    message: format!(
                        "model call seq {} does not resolve in the audit journal",
                        call.seq
                    ),
                });
            }
        }
    }
    if has_model_attribution(proposal) && !has_calls {
        findings.push(CheckFinding {
            check: CheckKind::Provenance,
            code: Code::Fb0917,
            severity: CheckSeverity::Error,
            seq: None,
            message: "proposal carries model attribution without recorded ai.calls".to_owned(),
        });
    }

    // (3) Missing extraction warning (FB0825) for source-bearing proposals.
    if proposal.kind.is_source_bearing() && proposal.extraction.is_none() {
        findings.push(CheckFinding {
            check: CheckKind::Extraction,
            code: Code::Fb0825,
            severity: CheckSeverity::Warning,
            seq: None,
            message: "proposal has no text extraction".to_owned(),
        });
    }

    Checks {
        findings,
        verified_calls,
    }
}

/// Read-only pre-check runner that does NOT open or mutate the audit journal (used by `queue show`
/// and `pages.rs`).
#[must_use]
pub fn run_prechecks_readonly(world: &dyn World, proposal: &Proposal, events: &[Event]) -> Checks {
    let mut findings = Vec::new();
    let is_completed = matches!(
        proposal.state,
        ProposalState::Accepted | ProposalState::Rejected
    );

    if !is_completed {
        if proposal.state == ProposalState::Stale {
            let subject = proposal
                .candidate
                .as_ref()
                .map_or(proposal.id.as_str(), |c| c.file.as_str());
            findings.push(CheckFinding {
                check: CheckKind::Source,
                code: Code::Fb0820,
                severity: CheckSeverity::Error,
                seq: None,
                message: format!("proposal `{subject}` is stale"),
            });
        } else if proposal.kind.is_source_bearing()
            && !inbox_file_matches(
                world,
                proposal.candidate.as_ref().map(|c| c.file.as_str()),
                proposal.candidate.as_ref().map(|c| c.sha256.as_str()),
            )
        {
            let subject = proposal
                .candidate
                .as_ref()
                .map_or(proposal.id.as_str(), |c| c.file.as_str());
            findings.push(CheckFinding {
                check: CheckKind::Source,
                code: Code::Fb0820,
                severity: CheckSeverity::Error,
                seq: None,
                message: format!("candidate file `{subject}` changed or is missing in inbox"),
            });
        }
    }

    let mut verified_calls = Vec::new();
    let has_calls = proposal.ai.as_ref().is_some_and(|ai| !ai.calls.is_empty());
    if let Some(ai) = &proposal.ai {
        for call in &ai.calls {
            let ok = Sha256::parse(&call.output_sha256).is_ok_and(|sha| {
                verify_provenance(events, &ProvenanceRef::new(call.seq, sha)).is_ok()
            });
            verified_calls.push(ok);
            if !ok {
                findings.push(CheckFinding {
                    check: CheckKind::Provenance,
                    code: Code::Fb0917,
                    severity: CheckSeverity::Error,
                    seq: Some(call.seq),
                    message: format!(
                        "model call seq {} does not resolve in the audit journal",
                        call.seq
                    ),
                });
            }
        }
    }
    if has_model_attribution(proposal) && !has_calls {
        findings.push(CheckFinding {
            check: CheckKind::Provenance,
            code: Code::Fb0917,
            severity: CheckSeverity::Error,
            seq: None,
            message: "proposal carries model attribution without recorded ai.calls".to_owned(),
        });
    }

    if proposal.kind.is_source_bearing() && proposal.extraction.is_none() {
        findings.push(CheckFinding {
            check: CheckKind::Extraction,
            code: Code::Fb0825,
            severity: CheckSeverity::Warning,
            seq: None,
            message: "proposal has no text extraction".to_owned(),
        });
    }

    Checks {
        findings,
        verified_calls,
    }
}

fn has_model_attribution(proposal: &Proposal) -> bool {
    if proposal
        .hints
        .iter()
        .any(|h| matches!(h.by, By::Model { .. }))
    {
        return true;
    }
    match &proposal.body {
        ProposalBody::Row(row) => row.values().any(|j| matches!(j.by, By::Model { .. })),
        ProposalBody::Reclassify { .. } => false,
        ProposalBody::Opaque(tbl) => opaque_table_has_model_by(tbl),
    }
}

fn opaque_table_has_model_by(tbl: &toml::Table) -> bool {
    for (k, v) in tbl {
        if k == "by"
            && let Some(s) = v.as_str()
            && s.starts_with("model:")
        {
            return true;
        }
        match v {
            toml::Value::Table(sub) if opaque_table_has_model_by(sub) => return true,
            toml::Value::Array(arr)
                if arr
                    .iter()
                    .any(|item| item.as_table().is_some_and(opaque_table_has_model_by)) =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

/// Builds the full [`QueueShow`] report for `proposal` over a coherent `model` and `events`,
/// never opening/appending the journal and never replanning completed proposals.
///
/// Shared by `fieldbook queue show` and `fieldbook status --page` (`pages.rs`).
#[must_use]
pub fn build_queue_show(
    world: &dyn World,
    model: &Model,
    eff: &EffectivePolicy,
    events: &[Event],
    proposal: &Proposal,
    kinds: &[KindRow],
) -> (Checks, QueueShow) {
    let checks = run_prechecks_readonly(world, proposal, events);
    let is_completed = matches!(
        proposal.state,
        ProposalState::Accepted | ProposalState::Rejected
    );

    let completion = if is_completed {
        Some(build_completion(proposal, events))
    } else {
        None
    };

    let preview = if is_completed {
        QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::Completed,
        }
    } else if checks.is_stale() {
        QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::Stale,
        }
    } else if checks.has_unverified_provenance() {
        QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::Refused,
        }
    } else if let Some(row) = find_kind_in(kinds, proposal.kind.as_str()) {
        if proposal.source_choice == Some(SourceChoice::Unresolved) {
            QueueShowPreview::Unavailable {
                reason: QueuePreviewReason::UnresolvedSource,
            }
        } else {
            compute_preview(world, model, eff, proposal, row)
        }
    } else {
        QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::KindNotBuilt,
        }
    };

    let report = QueueShow::from_proposal(proposal, &checks, preview, completion);
    (checks, report)
}

fn build_completion(proposal: &Proposal, events: &[Event]) -> QueueShowCompletion {
    let outcome = match proposal.state {
        ProposalState::Accepted => "accepted",
        ProposalState::Rejected => "rejected",
        _ => proposal.state.as_str(),
    };
    let mut seq = None;
    let mut ids = Vec::new();
    for ev in events.iter().rev() {
        match &ev.payload {
            EventPayload::QueueAccept {
                queue,
                ids: accepted_ids,
                ..
            } if proposal.state == ProposalState::Accepted
                && queue.proposal.as_str() == proposal.id =>
            {
                seq = Some(ev.seq);
                ids = accepted_ids.iter().map(ToString::to_string).collect();
                break;
            }
            EventPayload::QueueReject { queue, .. }
                if proposal.state == ProposalState::Rejected
                    && queue.proposal.as_str() == proposal.id =>
            {
                seq = Some(ev.seq);
                break;
            }
            _ => {}
        }
    }
    let source_choice = proposal
        .source_choice
        .as_ref()
        .map(QueueShowSourceChoice::from);
    QueueShowCompletion {
        outcome: outcome.to_owned(),
        seq,
        ids,
        source_choice,
    }
}

fn compute_preview(
    world: &dyn World,
    model: &Model,
    eff: &EffectivePolicy,
    proposal: &Proposal,
    row: &KindRow,
) -> QueueShowPreview {
    let stages = Stages::defaults(model);
    let env = AdmitEnv {
        world,
        model,
        policy: eff,
        stages: &stages,
    };
    let admit = match (row.admit)(&env, proposal) {
        Ok(a) => a,
        Err(AdmitError::KindNotBuilt(_)) => {
            return QueueShowPreview::Unavailable {
                reason: QueuePreviewReason::KindNotBuilt,
            };
        }
        Err(_) => {
            return QueueShowPreview::Unavailable {
                reason: QueuePreviewReason::Unavailable,
            };
        }
    };

    let verified_ext = if proposal.kind.is_source_bearing() && proposal.extraction.is_some() {
        let Some(cand) = &proposal.candidate else {
            return QueueShowPreview::Unavailable {
                reason: QueuePreviewReason::Refused,
            };
        };
        match crate::io::queue::read_verified_extraction(world, &cand.sha256) {
            Ok(v) => Some(v),
            Err(_) => {
                return QueueShowPreview::Unavailable {
                    reason: QueuePreviewReason::Refused,
                };
            }
        }
    } else {
        None
    };

    let view = CorpusView::from_model(model);
    match admit.plan(proposal, &Edits::default(), &view, verified_ext.as_ref()) {
        Ok(AdmitOutcome::Planned { files, affected }) => {
            let preview_files = files
                .iter()
                .map(|pw| QueueShowPreviewFile {
                    path: pw.file.path.clone(),
                    sha256: pw.file.sha256.clone(),
                    shown: format_planned_file_preview(model, pw),
                })
                .collect();
            let affected_refs = affected
                .iter()
                .map(|item| format!("{}/{}", item.store.as_str(), item.id))
                .collect();
            QueueShowPreview::Available {
                files: preview_files,
                affected: affected_refs,
            }
        }
        Ok(AdmitOutcome::Present { .. }) | Err(AdmitError::Invalid(_)) => {
            QueueShowPreview::Unavailable {
                reason: QueuePreviewReason::Refused,
            }
        }
        Err(AdmitError::KindNotBuilt(_)) => QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::KindNotBuilt,
        },
        Err(AdmitError::MissingField(_) | AdmitError::Add(_)) => QueueShowPreview::Unavailable {
            reason: QueuePreviewReason::Unavailable,
        },
    }
}

fn run_show(
    args: &QueueShowArgs,
    world: &dyn World,
    _policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
    kinds: &[KindRow],
) -> Outcome {
    let id = match parse_proposal_id_arg(&args.id) {
        Ok(id) => id,
        Err(out) => return out,
    };
    let (proposal, _, _) = match crate::io::queue::read_proposal(world, id.as_str()) {
        Ok(Some(found)) => found,
        Ok(None) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: proposal `{}` not found\n", args.id),
                code: EXIT_FINDINGS,
            };
        }
        Err(err) => return io_err(&err),
    };

    let tree = match world.read_tree() {
        Ok(t) => t,
        Err(err) => return io_err(&err),
    };
    let (model, _) = check::load(&Host::new(tree, world.today()), &check::Options::new(false));
    let events = crate::io::journal::read_valid_events_prefix(world.state_dir());
    let (checks, report) = build_queue_show(world, &model, eff, &events, &proposal, kinds);

    let describe = find_kind_in(kinds, proposal.kind.as_str()).and_then(|r| r.describe);
    let stdout = if args.json {
        let mut json = serde_json::to_string_pretty(&report).unwrap_or_default();
        json.push('\n');
        json
    } else {
        render_show_with_describe(&proposal, &checks, describe)
    };
    let code = if checks.has_error() {
        EXIT_FINDINGS
    } else {
        EXIT_OK
    };
    Outcome {
        stdout,
        stderr: String::new(),
        code,
    }
}

fn run_reject(args: &QueueRejectArgs, world: &dyn World, authz: &dyn Authz) -> Outcome {
    let id = match parse_proposal_id_arg(&args.id) {
        Ok(id) => id,
        Err(out) => return out,
    };
    let proposal_opt = match crate::io::queue::read_proposal(world, id.as_str()) {
        Ok(opt) => opt,
        Err(err) => return io_err(&err),
    };
    let (scope, about) = match &proposal_opt {
        Some((p, _, _)) => (
            Scope::new(StoreId::Corpus, p.labels.clone()),
            proposal_refuse_about(p),
        ),
        None => (Scope::for_store(StoreId::Corpus), RefuseAbout::default()),
    };

    let journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };

    if let Err(err) = gate(
        world,
        &journal,
        authz,
        "queue reject",
        Act::Accept,
        &scope,
        &about,
    ) {
        return gate_err(err);
    }

    let Some((proposal, _, is_done)) = proposal_opt else {
        return Outcome {
            stdout: String::new(),
            stderr: format!("error: proposal `{}` not found\n", args.id),
            code: EXIT_FINDINGS,
        };
    };
    if is_done {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: proposal `{}` is already {}\n",
                proposal.id,
                proposal.state.as_str()
            ),
            code: EXIT_FINDINGS,
        };
    }

    reject_after_gate(world, &journal, &proposal, args.reason.as_deref())
}

fn reject_after_gate(
    world: &dyn World,
    journal: &Journal<'_>,
    proposal: &Proposal,
    reason_arg: Option<&str>,
) -> Outcome {
    let parsed_arg_reason = if let Some(raw) = reason_arg {
        match RejectReason::parse(raw) {
            Some(r) => Some(r),
            None => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error: unknown rejection reason `{raw}`; expected one of: duplicate, out_of_scope, wrong, unsafe, other\n"
                    ),
                    code: EXIT_USAGE,
                };
            }
        }
    } else {
        None
    };

    // Refuse rejection before prompting when an acceptance intent is already pending.
    match crate::io::queue::read_acceptance_intent(world) {
        Ok(Some(intent)) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: pending acceptance exists for `{}`; finish it before rejecting `{}`\n",
                    intent.proposal, proposal.id
                ),
                code: EXIT_FINDINGS,
            };
        }
        Ok(None) => {}
        Err(err) => return io_err(&err),
    }

    let reason = if let Some(r) = parsed_arg_reason {
        r
    } else {
        if let Err(err) = world.prompt("reason (duplicate, out_of_scope, wrong, unsafe, other)") {
            return io_err(&err);
        }
        let line = world.read_line();
        let trimmed = line.trim();
        match RejectReason::parse(trimmed) {
            Some(r) => r,
            None => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error: unknown rejection reason `{trimmed}`; expected one of: duplicate, out_of_scope, wrong, unsafe, other\n"
                    ),
                    code: EXIT_USAGE,
                };
            }
        }
    };

    let lease = match world.write_lease() {
        Ok(l) => l,
        Err(err) => return io_err(&err),
    };

    // Re-check pending acceptance under the exclusive lease before appending `queue.reject`
    // or moving to `queue/done/` so an interrupted acceptance can never be overwritten with
    // a rejected done file.
    match crate::io::queue::read_acceptance_intent(world) {
        Ok(Some(intent)) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: pending acceptance exists for `{}`; finish it before rejecting `{}`\n",
                    intent.proposal, proposal.id
                ),
                code: EXIT_FINDINGS,
            };
        }
        Ok(None) => {}
        Err(err) => return io_err(&err),
    }

    let (reloaded, _, is_done) = match crate::io::queue::read_proposal(world, &proposal.id) {
        Ok(Some(found)) => found,
        Ok(None) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: proposal `{}` not found\n", proposal.id),
                code: EXIT_FINDINGS,
            };
        }
        Err(err) => return io_err(&err),
    };
    if is_done {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: proposal `{}` is already {}\n",
                reloaded.id,
                reloaded.state.as_str()
            ),
            code: EXIT_FINDINGS,
        };
    }

    let queue_payload =
        match build_queue_payload(&reloaded, reloaded.kind, reloaded.labels.clone(), None) {
            Ok(p) => p,
            Err(msg) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!("error: {msg}\n"),
                    code: EXIT_IO,
                };
            }
        };
    let reason_word =
        Word::from_closed(reason.word(), QUEUE_REJECT_REASONS).unwrap_or_else(|_| unreachable!());

    if let Err(err) = journal.append_payload(EventPayload::QueueReject {
        queue: queue_payload,
        reason: reason_word,
    }) {
        return journal_err(&err);
    }

    let state_audited = match journal.state_scope(&lease) {
        Ok(a) => a,
        Err(err) => return journal_err(&err),
    };
    let finished = finish_reject(&reloaded);
    if let Err(err) = crate::io::queue::move_to_done(world, &state_audited, &finished) {
        return io_err(&err);
    }

    Outcome {
        stdout: format!("rejected  {}  ({})\n", reloaded.id, reason.word()),
        stderr: String::new(),
        code: EXIT_OK,
    }
}

fn run_review(
    world: &dyn World,
    policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
    authz: &dyn Authz,
    kinds: &[KindRow],
) -> Outcome {
    let (waiting_ids, _) = match crate::io::queue::list_proposal_ids(world.state_dir()) {
        Ok(pair) => pair,
        Err(err) => return io_err(&err),
    };

    let first_prop = if let Some(first_id) = waiting_ids.first() {
        match crate::io::queue::read_proposal(world, first_id) {
            Ok(Some((p, _, _))) => Some(p),
            Ok(None) => None,
            Err(err) => return io_err(&err),
        }
    } else {
        None
    };

    let (scope, about) = match &first_prop {
        Some(p) => (
            Scope::new(StoreId::Corpus, p.labels.clone()),
            proposal_refuse_about(p),
        ),
        None => (Scope::for_store(StoreId::Corpus), RefuseAbout::default()),
    };

    let mut journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };

    if let Err(err) = gate(
        world,
        &journal,
        authz,
        "queue review",
        Act::Accept,
        &scope,
        &about,
    ) {
        return gate_err(err);
    }

    if waiting_ids.is_empty() {
        return Outcome {
            stdout: "no proposals waiting\n".to_owned(),
            stderr: String::new(),
            code: EXIT_OK,
        };
    }

    let mut stdout = String::new();
    let mut stderr = String::new();
    let mut pending_notice = String::new();
    let mut remaining = waiting_ids.len();

    for id in &waiting_ids {
        let Some((proposal, prop_bytes, is_done)) =
            (match crate::io::queue::read_proposal(world, id) {
                Ok(opt) => opt,
                Err(err) => return io_err(&err),
            })
        else {
            remaining = remaining.saturating_sub(1);
            continue;
        };
        if is_done {
            remaining = remaining.saturating_sub(1);
            continue;
        }

        let mut edits = Edits::default();
        let events = crate::io::journal::read_valid_events_prefix(world.state_dir());
        let checks = run_prechecks_readonly(world, &proposal, &events);
        let describe = find_kind_in(kinds, proposal.kind.as_str()).and_then(|r| r.describe);

        loop {
            let mut display_prop = proposal.clone();
            apply_edits(&mut display_prop, &edits);
            let screen = render_show_with_describe(&display_prop, &checks, describe);
            let mut prompt_text = String::new();
            if !pending_notice.is_empty() {
                prompt_text.push_str(&pending_notice);
                if !prompt_text.ends_with('\n') {
                    prompt_text.push('\n');
                }
                pending_notice.clear();
            }
            prompt_text.push_str(&screen);
            if !prompt_text.ends_with('\n') {
                prompt_text.push('\n');
            }
            prompt_text.push_str("[a]ccept [e]dit a field [r]eject [s]kip [q]uit >");

            if let Err(err) = world.prompt(&prompt_text) {
                return io_err(&err);
            }
            let choice = world.read_line();
            match choice.trim().to_ascii_lowercase().as_str() {
                "a" | "accept" => {
                    let res = accept_after_gate(
                        world,
                        &mut journal,
                        policy_ctx,
                        eff,
                        authz,
                        kinds,
                        &proposal,
                        &prop_bytes,
                        edits.clone(),
                        None,
                    );
                    stdout.push_str(&res.stdout);
                    stderr.push_str(&res.stderr);
                    if res.code == EXIT_IO {
                        return Outcome {
                            stdout,
                            stderr,
                            code: EXIT_IO,
                        };
                    }
                    pending_notice.push_str(&res.stdout);
                    pending_notice.push_str(&res.stderr);
                    if res.code == EXIT_OK && res.stdout.contains("accepted  ") {
                        remaining = remaining.saturating_sub(1);
                    }
                    break;
                }
                "e" | "edit" => {
                    let prompt_str = if proposal.kind.is_source_bearing() {
                        "field (title, publisher, source_kind, authority_tier, licence, published, effective_from, volatility, tag, purpose, source_choice)"
                    } else {
                        "field"
                    };
                    if let Err(err) = world.prompt(prompt_str) {
                        return io_err(&err);
                    }
                    let field_line = world.read_line();
                    let field_trimmed = field_line.trim();
                    if field_trimmed == "source_choice" && proposal.kind.is_source_bearing() {
                        let mut feedback = String::new();
                        loop {
                            let val_prompt = if feedback.is_empty() {
                                "source_choice (new or SOURCE-ID)".to_owned()
                            } else {
                                format!("{feedback}source_choice (new or SOURCE-ID)")
                            };
                            feedback.clear();
                            if let Err(err) = world.prompt(&val_prompt) {
                                return io_err(&err);
                            }
                            let val_line = world.read_line();
                            let val_trimmed = val_line.trim();
                            if val_trimmed.is_empty() {
                                break;
                            }
                            match parse_source_choice_arg(val_trimmed) {
                                Ok(sc) => {
                                    edits.source_choice = Some(sc);
                                    break;
                                }
                                Err(msg) => {
                                    let _ = writeln!(feedback, "invalid source_choice: {msg}");
                                }
                            }
                        }
                    } else if let Some(field) = SuggestField::parse(field_trimmed)
                        && SuggestField::CORPUS_FIELDS.contains(&field)
                    {
                        let vocab = Vocab::from_schema();
                        let mut feedback = String::new();
                        loop {
                            let val_prompt = if feedback.is_empty() {
                                field.as_str().to_owned()
                            } else {
                                format!("{feedback}{}", field.as_str())
                            };
                            feedback.clear();
                            if let Err(err) = world.prompt(&val_prompt) {
                                return io_err(&err);
                            }
                            let val_line = world.read_line();
                            let val_trimmed = val_line.trim();
                            if val_trimmed.is_empty() {
                                break;
                            }
                            match vocab.accepts_value(field, val_trimmed) {
                                Ok(()) => {
                                    edits.fields.insert(field, val_trimmed.to_owned());
                                    break;
                                }
                                Err(prob) => {
                                    let _ = writeln!(
                                        feedback,
                                        "invalid value for {}: {prob:?}; try again",
                                        field.as_str()
                                    );
                                }
                            }
                        }
                    } else {
                        let _ = writeln!(pending_notice, "unknown field `{field_trimmed}`");
                    }
                }
                "r" | "reject" => {
                    let res = reject_after_gate(world, &journal, &proposal, None);
                    stdout.push_str(&res.stdout);
                    stderr.push_str(&res.stderr);
                    if res.code == EXIT_IO {
                        return Outcome {
                            stdout,
                            stderr,
                            code: EXIT_IO,
                        };
                    }
                    pending_notice.push_str(&res.stdout);
                    pending_notice.push_str(&res.stderr);
                    if res.code == EXIT_OK {
                        remaining = remaining.saturating_sub(1);
                    }
                    break;
                }
                "s" | "skip" => {
                    break;
                }
                "q" | "quit" | "" => {
                    let _ = writeln!(stdout, "{remaining} proposals left");
                    return Outcome {
                        stdout,
                        stderr,
                        code: EXIT_OK,
                    };
                }
                other => {
                    let _ = writeln!(pending_notice, "unknown action `{other}`");
                }
            }
        }
    }

    Outcome {
        stdout,
        stderr,
        code: EXIT_OK,
    }
}

fn run_accept(
    args: &QueueAcceptArgs,
    world: &dyn World,
    policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
    authz: &dyn Authz,
    kinds: &[KindRow],
) -> Outcome {
    let id = match parse_proposal_id_arg(&args.id) {
        Ok(id) => id,
        Err(out) => return out,
    };
    let cli_source_choice = match args.source_choice.as_deref() {
        Some(raw) => match parse_source_choice_arg(raw) {
            Ok(sc) => Some(sc),
            Err(msg) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!("error: invalid --source-choice `{raw}`: {msg}\n"),
                    code: EXIT_USAGE,
                };
            }
        },
        None => None,
    };

    let proposal_opt = match crate::io::queue::read_proposal(world, id.as_str()) {
        Ok(opt) => opt,
        Err(err) => return io_err(&err),
    };
    let (scope, about) = match &proposal_opt {
        Some((p, _, _)) => (
            Scope::new(StoreId::Corpus, p.labels.clone()),
            proposal_refuse_about(p),
        ),
        None => (Scope::for_store(StoreId::Corpus), RefuseAbout::default()),
    };

    let mut journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };

    if let Err(err) = gate(
        world,
        &journal,
        authz,
        "queue accept",
        Act::Accept,
        &scope,
        &about,
    ) {
        return gate_err(err);
    }

    // Check for matching pending acceptance intent BEFORE ordinary read_tree or planning
    // (Steps 9, 18, 23, 26, 27).
    match crate::io::queue::read_acceptance_intent(world) {
        Ok(Some(_)) => {
            return recover_acceptance(
                world,
                &mut journal,
                policy_ctx,
                eff,
                authz,
                kinds,
                &args.id,
                cli_source_choice.as_ref(),
            );
        }
        Ok(None) => {}
        Err(err) => return io_err(&err),
    }

    let Some((proposal, prop_bytes, is_done)) = proposal_opt else {
        return Outcome {
            stdout: String::new(),
            stderr: format!("error: proposal `{}` not found\n", args.id),
            code: EXIT_FINDINGS,
        };
    };
    if is_done {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: proposal `{}` is already {}\n",
                proposal.id,
                proposal.state.as_str()
            ),
            code: EXIT_FINDINGS,
        };
    }

    let mut initial_edits = Edits::default();
    if let Some(sc) = cli_source_choice.clone() {
        initial_edits.source_choice = Some(sc);
    }

    accept_after_gate(
        world,
        &mut journal,
        policy_ctx,
        eff,
        authz,
        kinds,
        &proposal,
        &prop_bytes,
        initial_edits,
        cli_source_choice.as_ref(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "acceptance coordinates world, journal, policy, authz, kinds table, proposal bytes, and edits"
)]
fn accept_after_gate(
    world: &dyn World,
    journal: &mut Journal<'_>,
    policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
    authz: &dyn Authz,
    kinds: &[KindRow],
    proposal: &Proposal,
    prop_bytes: &[u8],
    mut edits: Edits,
    cli_source_choice: Option<&SourceChoice>,
) -> Outcome {
    // Re-check for pending acceptance intent (e.g. if called from queue review).
    if let Ok(Some(_)) = crate::io::queue::read_acceptance_intent(world) {
        return recover_acceptance(
            world,
            journal,
            policy_ctx,
            eff,
            authz,
            kinds,
            &proposal.id,
            cli_source_choice,
        );
    }

    let events = crate::io::journal::read_valid_events_prefix(world.state_dir());
    let checks = run_prechecks_readonly(world, proposal, &events);
    if checks.has_error() {
        let mut stderr = String::new();
        for f in &checks.findings {
            if f.severity == CheckSeverity::Error {
                let _ = writeln!(stderr, "error[{}]: {}", f.code.id(), f.message);
            }
        }
        return Outcome {
            stdout: String::new(),
            stderr,
            code: EXIT_FINDINGS,
        };
    }

    let Some(row) = find_kind_in(kinds, proposal.kind.as_str()) else {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "kind {} is not built in this build\n",
                proposal.kind.as_str()
            ),
            code: EXIT_FINDINGS,
        };
    };

    // Load Model WITHOUT holding any store or journal lease while displaying and prompting!
    let tree = match world.read_tree() {
        Ok(t) => t,
        Err(err) => return io_err(&err),
    };
    let (model, _) = check::load(&Host::new(tree, world.today()), &check::Options::new(false));
    let view = CorpusView::from_model(&model);
    let stages = Stages::defaults(&model);
    let env = AdmitEnv {
        world,
        model: &model,
        policy: eff,
        stages: &stages,
    };
    let admit = match (row.admit)(&env, proposal) {
        Ok(a) => a,
        Err(AdmitError::KindNotBuilt(k)) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("kind {} is not built in this build\n", k.as_str()),
                code: EXIT_FINDINGS,
            };
        }
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: {err}\n"),
                code: EXIT_FINDINGS,
            };
        }
    };

    let verified_ext = if proposal.kind.is_source_bearing() && proposal.extraction.is_some() {
        let Some(cand) = &proposal.candidate else {
            return Outcome {
                stdout: String::new(),
                stderr: "error[FB0212]: proposal lacks candidate metadata\n".to_owned(),
                code: EXIT_FINDINGS,
            };
        };
        match crate::io::queue::read_verified_extraction(world, &cand.sha256) {
            Ok(v) => Some(v),
            Err(err) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0212]: staged extraction failed verification: {err}\n"
                    ),
                    code: EXIT_FINDINGS,
                };
            }
        }
    } else {
        None
    };

    let policy = eff
        .state()
        .policy()
        .unwrap_or_else(|| Policy::floor(FloorKind::for_machine(world.has_company_store())));
    let marking_rules = policy.marking_rules();
    let git_ctx = match crate::io::root::git_context(world, world.tree_root()) {
        Ok(c) => c,
        Err(err) => return io_err(&err),
    };

    // Interactive MissingField completion + Step 28 edited-text marking scan BEFORE confirmation.
    let (displayed_files, displayed_affected, displayed_labels) = loop {
        let eff_labels = scan_effective_labels(
            proposal,
            &edits,
            &model,
            &marking_rules,
            verified_ext.as_ref(),
        );
        if let Err(refusal) = labels::admit(&eff_labels, &StoreRule::corpus()) {
            let about = RefuseAbout {
                labels: Some(refusal.labels.clone()),
                ..proposal_refuse_about(proposal)
            };
            let _ = journal.refuse(
                Some("queue accept"),
                refusal.code,
                Word::new_static("store"),
                &about,
            );
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[{}]: edited proposal carries a label the Corpus does not hold\n",
                    refusal.code.id()
                ),
                code: EXIT_FINDINGS,
            };
        }
        if let Err(refusal) = labels::git_guard(&eff_labels, git_ctx) {
            let about = RefuseAbout {
                labels: Some(refusal.labels.clone()),
                ..proposal_refuse_about(proposal)
            };
            let _ = journal.refuse(
                Some("queue accept"),
                refusal.code,
                Word::new_static("git"),
                &about,
            );
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[{}]: proposal refused by Git boundary\n",
                    refusal.code.id()
                ),
                code: EXIT_FINDINGS,
            };
        }

        match admit.plan(proposal, &edits, &view, verified_ext.as_ref()) {
            Ok(AdmitOutcome::Present { id }) => {
                return Outcome {
                    stdout: format!("present {id}\n"),
                    stderr: String::new(),
                    code: EXIT_OK,
                };
            }
            Ok(AdmitOutcome::Planned { files, affected }) => {
                break (files, affected, eff_labels);
            }
            Err(AdmitError::MissingField(field)) => {
                let vocab = Vocab::from_schema();
                let mut filled = false;
                loop {
                    if let Err(err) =
                        world.prompt(&format!("missing required field {}", field.as_str()))
                    {
                        return io_err(&err);
                    }
                    let line = world.read_line();
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        break;
                    }
                    if vocab.accepts_value(field, trimmed).is_ok() {
                        edits.fields.insert(field, trimmed.to_owned());
                        filled = true;
                        break;
                    }
                }
                if !filled {
                    return Outcome {
                        stdout: String::new(),
                        stderr: format!("error: missing required field `{}`\n", field.as_str()),
                        code: EXIT_FINDINGS,
                    };
                }
            }
            Err(AdmitError::KindNotBuilt(k)) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!("kind {} is not built in this build\n", k.as_str()),
                    code: EXIT_FINDINGS,
                };
            }
            Err(AdmitError::Invalid(code)) => {
                let msg = if proposal.source_choice == Some(SourceChoice::Unresolved)
                    && edits.source_choice.is_none()
                {
                    format!(
                        "error[{}]: multiple source matches; pass --source-choice new|SOURCE-ID\n",
                        code.id()
                    )
                } else {
                    format!("error[{}]: proposal cannot be admitted\n", code.id())
                };
                return Outcome {
                    stdout: String::new(),
                    stderr: msg,
                    code: EXIT_FINDINGS,
                };
            }
            Err(AdmitError::Add(add_err)) => {
                let code = if add_err.is_exhausted() {
                    EXIT_USAGE
                } else {
                    EXIT_FINDINGS
                };
                return Outcome {
                    stdout: String::new(),
                    stderr: format!("error: {add_err}\n"),
                    code,
                };
            }
        }
    };

    let displayed_affected_refs = match qualify_affected(&displayed_affected) {
        Ok(refs) => refs,
        Err(msg) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: {msg}\n"),
                code: EXIT_IO,
            };
        }
    };
    let displayed_plan_hash = compute_planned_hash(
        &displayed_files,
        &displayed_affected_refs,
        &displayed_labels,
    );

    let mut preview_text = String::new();
    if displayed_files.is_empty() {
        preview_text.push_str("writes no Corpus file\n");
    } else {
        for pw in &displayed_files {
            let _ = writeln!(preview_text, "{}", pw.file.path);
            let shown = format_planned_file_preview(&model, pw);
            if !shown.is_empty() {
                preview_text.push_str(&shown);
                if !shown.ends_with('\n') {
                    preview_text.push('\n');
                }
            }
        }
    }

    // Prompt WITHOUT holding any lease or journal lock (Steps 9, 16).
    let confirm_question = if displayed_files.is_empty() {
        format!("{preview_text}Accept this? [y/N]")
    } else {
        format!("{preview_text}Write this? [y/N]")
    };
    if let Err(err) = world.prompt(&confirm_question) {
        return io_err(&err);
    }
    let answer = world.read_line();
    if !matches!(answer.trim(), "y" | "Y") {
        return Outcome {
            stdout: String::new(),
            stderr: String::new(),
            code: EXIT_OK,
        };
    }

    // =========================================================================
    // AFTER CONFIRMATION: acquire exclusive write lease and recheck EVERYTHING!
    // =========================================================================
    let lease = match world.write_lease() {
        Ok(l) => l,
        Err(err) => return io_err(&err),
    };

    // Inspect AcceptanceIntent and PendingWrite before normal tree loading!
    match crate::io::queue::read_acceptance_intent(world) {
        Ok(Some(_)) => {
            return Outcome {
                stdout: String::new(),
                stderr: "error[FB0820]: another acceptance became pending during confirmation\n"
                    .to_owned(),
                code: EXIT_FINDINGS,
            };
        }
        Ok(None) => {}
        Err(err) => return io_err(&err),
    }
    match journal.pending_key(&lease) {
        Ok(Some(_)) => {
            return Outcome {
                stdout: String::new(),
                stderr: "error[FB0820]: a pending write appeared during confirmation\n".to_owned(),
                code: EXIT_FINDINGS,
            };
        }
        Ok(None) => {}
        Err(err) => return journal_err(&err),
    }

    // Reload proposal under lease and verify unchanged bytes.
    let (reloaded_prop, reloaded_bytes, reloaded_done) =
        match crate::io::queue::read_proposal(world, &proposal.id) {
            Ok(Some(found)) => found,
            Ok(None) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0820]: proposal `{}` disappeared during confirmation\n",
                        proposal.id
                    ),
                    code: EXIT_FINDINGS,
                };
            }
            Err(err) => return io_err(&err),
        };
    if reloaded_done || reloaded_bytes != prop_bytes {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error[FB0820]: proposal `{}` changed during confirmation\n",
                proposal.id
            ),
            code: EXIT_FINDINGS,
        };
    }

    let locked_tree = match world.read_tree_under(&lease) {
        Ok(t) => t,
        Err(err) => return io_err(&err),
    };
    let (locked_model, _) = check::load(
        &Host::new(locked_tree.clone(), world.today()),
        &check::Options::new(false),
    );
    let locked_view = CorpusView::from_model(&locked_model);
    let locked_stages = Stages::defaults(&locked_model);
    let locked_env = AdmitEnv {
        world,
        model: &locked_model,
        policy: eff,
        stages: &locked_stages,
    };
    let locked_admit = match (row.admit)(&locked_env, &reloaded_prop) {
        Ok(a) => a,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error[FB0820]: admission adapter changed under lease: {err}\n"),
                code: EXIT_FINDINGS,
            };
        }
    };

    let locked_ext = if reloaded_prop.kind.is_source_bearing() && reloaded_prop.extraction.is_some()
    {
        let Some(cand) = &reloaded_prop.candidate else {
            return Outcome {
                stdout: String::new(),
                stderr: "error[FB0820]: proposal candidate missing under lease\n".to_owned(),
                code: EXIT_FINDINGS,
            };
        };
        match crate::io::queue::read_verified_extraction(world, &cand.sha256) {
            Ok(v) => Some(v),
            Err(err) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0820]: staged extraction changed under lease: {err}\n"
                    ),
                    code: EXIT_FINDINGS,
                };
            }
        }
    } else {
        None
    };

    // Refresh authorization, markings, source freshness, and provenance under the lease!
    let locked_labels = scan_effective_labels(
        &reloaded_prop,
        &edits,
        &locked_model,
        &marking_rules,
        locked_ext.as_ref(),
    );
    let locked_scope = Scope::new(StoreId::Corpus, locked_labels.clone());
    let locked_about = RefuseAbout {
        labels: Some(locked_labels.clone()),
        ..proposal_refuse_about(&reloaded_prop)
    };
    if let Err(err) = gate(
        world,
        journal,
        authz,
        "queue accept",
        Act::Accept,
        &locked_scope,
        &locked_about,
    ) {
        return gate_err(err);
    }

    let locked_events = crate::io::journal::read_valid_events_prefix(world.state_dir());
    let locked_ctx_journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };
    let locked_ctx = Ctx::with_policy(world, locked_ctx_journal, &locked_tree, policy_ctx.clone());
    let locked_checks = run_prechecks(&locked_ctx, &reloaded_prop, &locked_events, kinds);
    if locked_checks.has_error() {
        let mut stderr = String::new();
        for f in &locked_checks.findings {
            if f.severity == CheckSeverity::Error {
                let _ = writeln!(stderr, "error[{}]: {}", f.code.id(), f.message);
            }
        }
        return Outcome {
            stdout: String::new(),
            stderr,
            code: EXIT_FINDINGS,
        };
    }

    if let Err(refusal) = labels::admit(&locked_labels, &StoreRule::corpus()) {
        let _ = journal.refuse(
            Some("queue accept"),
            refusal.code,
            Word::new_static("store"),
            &locked_about,
        );
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error[{}]: proposal labels refused by Corpus under lease\n",
                refusal.code.id()
            ),
            code: EXIT_FINDINGS,
        };
    }
    if let Err(refusal) = labels::git_guard(&locked_labels, git_ctx) {
        let _ = journal.refuse(
            Some("queue accept"),
            refusal.code,
            Word::new_static("git"),
            &locked_about,
        );
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error[{}]: proposal refused by Git boundary under lease\n",
                refusal.code.id()
            ),
            code: EXIT_FINDINGS,
        };
    }

    let (locked_files, locked_affected) =
        match locked_admit.plan(&reloaded_prop, &edits, &locked_view, locked_ext.as_ref()) {
            Ok(AdmitOutcome::Planned { files, affected }) => (files, affected),
            Ok(AdmitOutcome::Present { .. }) | Err(_) => {
                return Outcome {
                    stdout: String::new(),
                    stderr:
                        "error[FB0820]: plan changed after confirmation; run queue accept again\n"
                            .to_owned(),
                    code: EXIT_FINDINGS,
                };
            }
        };

    let locked_affected_refs = match qualify_affected(&locked_affected) {
        Ok(refs) => refs,
        Err(msg) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: {msg}\n"),
                code: EXIT_IO,
            };
        }
    };
    let locked_plan_hash =
        compute_planned_hash(&locked_files, &locked_affected_refs, &locked_labels);

    // Compare planned paths, hashes, labels, and edits with what was displayed!
    if locked_plan_hash != displayed_plan_hash || locked_labels != displayed_labels {
        return Outcome {
            stdout: String::new(),
            stderr: "error[FB0820]: plan changed after confirmation; run queue accept again\n"
                .to_owned(),
            code: EXIT_FINDINGS,
        };
    }

    let proposal_id = match ProposalId::parse(&reloaded_prop.id) {
        Ok(id) => id,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: {err}\n"),
                code: EXIT_IO,
            };
        }
    };
    let op_key = accept_operation_key(StoreId::Corpus, &proposal_id);
    let prop_sha = Sha256::digest(&reloaded_bytes);
    let req_sha = accept_request_sha256(
        &prop_sha,
        &reloaded_prop,
        locked_ext.as_ref(),
        &edits,
        &locked_labels,
        StoreId::Corpus,
        locked_admit.id(),
    );

    // Check State admission before persisting confirmed snapshot & acceptance intent!
    let state_rule = policy.store_rule(&StoreId::State);
    if let Err(refusal) = labels::admit(&locked_labels, &state_rule) {
        let _ = journal.refuse(
            Some("queue accept"),
            refusal.code,
            Word::new_static("store"),
            &locked_about,
        );
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error[{}]: confirmed snapshot refused by State admission\n",
                refusal.code.id()
            ),
            code: EXIT_FINDINGS,
        };
    }

    let confirmed_inputs = collect_confirmed_inputs(&reloaded_prop, &edits);
    let snapshot = ConfirmedSnapshot {
        schema: 1,
        proposal: proposal_id.clone(),
        proposal_sha256: prop_sha,
        request_sha256: req_sha.clone(),
        labels: locked_labels.clone(),
        inputs: confirmed_inputs,
        edits: edits.clone(),
    };

    // Persist confirmed snapshot FIRST, hash its exact bytes into AcceptanceIntent before begin!
    let state_audited = match journal.state_scope(&lease) {
        Ok(a) => a,
        Err(err) => return journal_err(&err),
    };
    let confirmed_sha =
        match crate::io::queue::write_confirmed_snapshot(world, &state_audited, &snapshot) {
            Ok(sha) => sha,
            Err(err) => return io_err(&err),
        };

    let effective_prop = finish_accept(&reloaded_prop, &edits);
    let edited_count = count_edits(&reloaded_prop, &edits);
    let adapters = infer_queue_adapters(&reloaded_prop, Some(locked_admit.id()));
    let candidate_sha = reloaded_prop
        .candidate
        .as_ref()
        .and_then(|c| Sha256::parse(&c.sha256).ok());

    let mut intent = AcceptanceIntent {
        schema: 1,
        proposal: proposal_id,
        proposal_kind: effective_prop.kind.as_str().to_owned(),
        store: StoreId::Corpus,
        verb: op_key.verb.clone(),
        subject_sha256: op_key.subject_sha256.clone(),
        request_sha256: req_sha,
        planned_hash: locked_plan_hash,
        allocated_ids: locked_affected_refs,
        planned_on: world.today(),
        confirmed_sha256: confirmed_sha,
        labels: locked_labels,
        edited_count,
        candidate_sha256: candidate_sha,
        adapters,
        phase: if locked_files.is_empty() {
            AcceptancePhase::WriteEnded
        } else {
            AcceptancePhase::Confirmed
        },
        files: locked_files.iter().map(|pw| pw.file.clone()).collect(),
    };

    if let Err(err) = crate::io::queue::write_acceptance_intent(world, &state_audited, &intent) {
        return io_err(&err);
    }
    drop(state_audited);

    execute_acceptance_phases(
        world,
        journal,
        &lease,
        &locked_ctx,
        row,
        &reloaded_prop,
        &edits,
        &mut intent,
        Some(&locked_files),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "recovery verifies persisted intent, confirmed snapshot, authz, provenance, and resumes remaining phases"
)]
fn recover_acceptance(
    world: &dyn World,
    journal: &mut Journal<'_>,
    policy_ctx: &PolicyCtx,
    eff: &EffectivePolicy,
    authz: &dyn Authz,
    kinds: &[KindRow],
    requested_id: &str,
    cli_source_choice: Option<&SourceChoice>,
) -> Outcome {
    let lease = match world.write_lease() {
        Ok(l) => l,
        Err(err) => return io_err(&err),
    };

    let Some(mut intent) = (match crate::io::queue::read_acceptance_intent(world) {
        Ok(opt) => opt,
        Err(err) => return io_err(&err),
    }) else {
        return Outcome {
            stdout: String::new(),
            stderr: "error: acceptance intent disappeared before recovery\n".to_owned(),
            code: EXIT_IO,
        };
    };

    // Refuse another proposal id or mismatched operation!
    if intent.proposal.as_str() != requested_id {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error: pending acceptance exists for `{}`; finish it before accepting `{requested_id}`\n",
                intent.proposal
            ),
            code: EXIT_FINDINGS,
        };
    }

    let op_key = accept_operation_key(intent.store, &intent.proposal);
    if intent.verb != op_key.verb || intent.subject_sha256 != op_key.subject_sha256 {
        return Outcome {
            stdout: String::new(),
            stderr: "error: acceptance intent operation identity does not match\n".to_owned(),
            code: EXIT_FINDINGS,
        };
    }

    // Load confirmed snapshot and verify its exact byte hash and identity.
    // Once phase == MovedDone, the accepted proposal is already durable in `queue/done/`;
    // allow clean retirement of `acceptance.toml` even if the snapshot was already retired,
    // once done-file and journal durability are verified below.
    let snapshot_opt = match crate::io::queue::read_confirmed_snapshot(
        world,
        intent.proposal.as_str(),
    ) {
        Ok(Some((snapshot, actual_snap_sha))) => {
            if actual_snap_sha != intent.confirmed_sha256
                || snapshot.proposal != intent.proposal
                || snapshot.request_sha256 != intent.request_sha256
            {
                let msg = "error[FB0820]: confirmed recovery snapshot hash or identity changed; refusing recovery\n";
                return Outcome {
                    stdout: String::new(),
                    stderr: msg.to_owned(),
                    code: EXIT_FINDINGS,
                };
            }
            // If caller passed an explicit --source-choice that differs from the confirmed request, refuse!
            if let Some(cli_sc) = cli_source_choice
                && snapshot.edits.source_choice.as_ref() != Some(cli_sc)
            {
                let msg =
                    "error[FB0820]: --source-choice differs from the pending acceptance request\n";
                return Outcome {
                    stdout: String::new(),
                    stderr: msg.to_owned(),
                    code: EXIT_FINDINGS,
                };
            }
            Some(snapshot)
        }
        Ok(None) if intent.phase == AcceptancePhase::MovedDone => None,
        Ok(None) => {
            return Outcome {
                stdout: String::new(),
                stderr:
                    "error[FB0820]: confirmed recovery snapshot is missing; refusing recovery\n"
                        .to_owned(),
                code: EXIT_FINDINGS,
            };
        }
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: confirmed recovery snapshot is unreadable: {err}\n"
                ),
                code: EXIT_FINDINGS,
            };
        }
    };

    let proposal = if let Some(snapshot) = &snapshot_opt {
        let Some((proposal, prop_bytes, is_done)) =
            (match crate::io::queue::read_proposal(world, intent.proposal.as_str()) {
                Ok(opt) => opt,
                Err(err) => return io_err(&err),
            })
        else {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: proposal `{}` is missing during recovery\n",
                    intent.proposal
                ),
                code: EXIT_FINDINGS,
            };
        };

        if is_done && proposal.state != ProposalState::Accepted {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: proposal `{}` in queue/done is {}, not accepted; refusing recovery\n",
                    intent.proposal,
                    proposal.state.as_str()
                ),
                code: EXIT_FINDINGS,
            };
        }

        if !is_done && Sha256::digest(&prop_bytes) != snapshot.proposal_sha256 {
            let already_finished_in_place = intent.phase >= AcceptancePhase::Accepted
                && proposal.state == ProposalState::Accepted
                && proposal.kind.as_str() == intent.proposal_kind
                && proposal
                    .candidate
                    .as_ref()
                    .and_then(|c| Sha256::parse(&c.sha256).ok())
                    == intent.candidate_sha256
                && finish_accept(&proposal, &snapshot.edits)
                    .render()
                    .as_bytes()
                    == prop_bytes;
            if !already_finished_in_place {
                return Outcome {
                    stdout: String::new(),
                    stderr: "error[FB0820]: proposal bytes changed during recovery\n".to_owned(),
                    code: EXIT_FINDINGS,
                };
            }
        }
        proposal
    } else {
        // Snapshot already retired at `MovedDone`: require durable accepted `queue/done/<id>.toml`
        // matching the intent (and verify any leftover waiting copy matches before retirement).
        let done_path = crate::io::queue::done_path(world.state_dir(), intent.proposal.as_str());
        let Some(done_bytes) = (match world.read_file(&done_path) {
            Ok(opt) => opt,
            Err(err) => return io_err(&err),
        }) else {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: confirmed recovery snapshot and done proposal `{}` are missing; refusing recovery\n",
                    intent.proposal
                ),
                code: EXIT_FINDINGS,
            };
        };
        let done_text = match String::from_utf8(done_bytes) {
            Ok(t) => t,
            Err(err) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0820]: done proposal `{}` is not valid UTF-8: {err}\n",
                        intent.proposal
                    ),
                    code: EXIT_FINDINGS,
                };
            }
        };
        let done_proposal = match Proposal::parse(intent.proposal.as_str(), &done_text) {
            Ok(p) => p,
            Err(err) => {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0820]: done proposal `{}` failed to parse: {err}\n",
                        intent.proposal
                    ),
                    code: EXIT_FINDINGS,
                };
            }
        };
        if done_proposal.state != ProposalState::Accepted
            || done_proposal.kind.as_str() != intent.proposal_kind
            || done_proposal
                .candidate
                .as_ref()
                .and_then(|c| Sha256::parse(&c.sha256).ok())
                != intent.candidate_sha256
        {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error[FB0820]: done proposal `{}` does not match pending acceptance intent; refusing recovery\n",
                    intent.proposal
                ),
                code: EXIT_FINDINGS,
            };
        }
        if let Some(cli_sc) = cli_source_choice
            && done_proposal.source_choice.as_ref() != Some(cli_sc)
        {
            return Outcome {
                stdout: String::new(),
                stderr:
                    "error[FB0820]: --source-choice differs from the pending acceptance request\n"
                        .to_owned(),
                code: EXIT_FINDINGS,
            };
        }
        let waiting_path =
            crate::io::queue::waiting_path(world.state_dir(), intent.proposal.as_str());
        if let Some(waiting_bytes) = match world.read_file(&waiting_path) {
            Ok(opt) => opt,
            Err(err) => return io_err(&err),
        } {
            let waiting_matches = String::from_utf8(waiting_bytes)
                .ok()
                .and_then(|t| Proposal::parse(intent.proposal.as_str(), &t).ok())
                .is_some_and(|wp| {
                    wp.id == done_proposal.id && wp.candidate == done_proposal.candidate
                });
            if !waiting_matches {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0820]: waiting proposal `{}` does not match done proposal during recovery\n",
                        intent.proposal
                    ),
                    code: EXIT_FINDINGS,
                };
            }
        }
        done_proposal
    };

    let edits = snapshot_opt
        .as_ref()
        .map(|s| s.edits.clone())
        .unwrap_or_default();

    let Some(row) = find_kind_in(kinds, proposal.kind.as_str()) else {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "kind {} is not built in this build\n",
                proposal.kind.as_str()
            ),
            code: EXIT_FINDINGS,
        };
    };

    // Read tree under the exclusive recovery lease (works even when pending.toml exists!).
    let locked_tree = match world.read_tree_under(&lease) {
        Ok(t) => t,
        Err(err) => return io_err(&err),
    };
    let (locked_model, _) = check::load(
        &Host::new(locked_tree.clone(), intent.planned_on),
        &check::Options::new(false),
    );
    let policy = eff
        .state()
        .policy()
        .unwrap_or_else(|| Policy::floor(FloorKind::for_machine(world.has_company_store())));
    let marking_rules = policy.marking_rules();

    // Load verified staged extraction when still present (required before after_accept cleanup;
    // once after_accept has retired staging, the extracted text is already committed in corpus).
    let recovery_ext = if proposal.kind.is_source_bearing() && proposal.extraction.is_some() {
        let Some(cand) = &proposal.candidate else {
            return Outcome {
                stdout: String::new(),
                stderr: "error[FB0820]: missing candidate during recovery\n".to_owned(),
                code: EXIT_FINDINGS,
            };
        };
        if intent.phase <= AcceptancePhase::WriteEnded
            || crate::io::queue::has_staging(world, &cand.sha256)
        {
            match crate::io::queue::read_verified_extraction(world, &cand.sha256) {
                Ok(v) => Some(v),
                Err(err) => {
                    return Outcome {
                        stdout: String::new(),
                        stderr: format!(
                            "error[FB0820]: staged extraction invalid during recovery: {err}\n"
                        ),
                        code: EXIT_FINDINGS,
                    };
                }
            }
        } else {
            None
        }
    } else {
        None
    };

    // Repeat Step 28 marking scan and Step 26 authorization/provenance recheck during recovery!
    let eff_labels = scan_effective_labels(
        &proposal,
        &edits,
        &locked_model,
        &marking_rules,
        recovery_ext.as_ref(),
    );
    if eff_labels != intent.labels
        || snapshot_opt
            .as_ref()
            .is_some_and(|s| eff_labels != s.labels)
    {
        return Outcome {
            stdout: String::new(),
            stderr: "error[FB0400]: effective labels changed during recovery\n".to_owned(),
            code: EXIT_FINDINGS,
        };
    }
    if let Err(refusal) = labels::admit(&eff_labels, &StoreRule::corpus()) {
        return Outcome {
            stdout: String::new(),
            stderr: format!(
                "error[{}]: labels refused by Corpus during recovery\n",
                refusal.code.id()
            ),
            code: EXIT_FINDINGS,
        };
    }

    let scope = Scope::new(intent.store, eff_labels.clone());
    let about = RefuseAbout {
        labels: Some(eff_labels.clone()),
        ..proposal_refuse_about(&proposal)
    };
    if let Err(err) = gate(
        world,
        journal,
        authz,
        "queue accept",
        Act::Accept,
        &scope,
        &about,
    ) {
        return gate_err(err);
    }

    let events = crate::io::journal::read_valid_events_prefix(world.state_dir());
    if snapshot_opt.is_none() {
        let pending_present = match journal.pending_key(&lease) {
            Ok(opt) => opt.is_some(),
            Err(err) => return journal_err(&err),
        };
        let accept_logged = events.iter().any(|ev| {
            matches!(
                &ev.payload,
                EventPayload::QueueAccept { queue, ids, .. }
                    if queue.proposal == intent.proposal && ids == &intent.allocated_ids
            )
        });
        if pending_present || !accept_logged {
            return Outcome {
                stdout: String::new(),
                stderr: "error[FB0820]: confirmed recovery snapshot is missing before completion became durable; refusing recovery\n".to_owned(),
                code: EXIT_FINDINGS,
            };
        }
    }

    let ctx_journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };
    let locked_ctx = Ctx::with_policy(world, ctx_journal, &locked_tree, policy_ctx.clone());

    // Provenance must still resolve on every recovery!
    if let Some(ai) = &proposal.ai {
        for call in &ai.calls {
            let ok = Sha256::parse(&call.output_sha256).is_ok_and(|sha| {
                verify_provenance(&events, &ProvenanceRef::new(call.seq, sha)).is_ok()
            });
            if !ok {
                return Outcome {
                    stdout: String::new(),
                    stderr: format!(
                        "error[FB0917]: model call seq {} does not resolve during recovery\n",
                        call.seq
                    ),
                    code: EXIT_FINDINGS,
                };
            }
        }
    }

    // Reconstruct PlannedWrites only if phase == Confirmed and content writes have not finished.
    let mut reconstructed_writes = None;
    if intent.phase == AcceptancePhase::Confirmed && !intent.files.is_empty() {
        let already_committed = journal.pending_key(&lease).ok().flatten().is_none()
            && all_files_committed_in_journal(&events, intent.store, &intent.files);
        if already_committed {
            intent.phase = AcceptancePhase::WriteEnded;
        } else {
            let Some(snapshot) = snapshot_opt.as_ref() else {
                let msg =
                    "error[FB0820]: confirmed recovery snapshot is missing; refusing recovery\n";
                return Outcome {
                    stdout: String::new(),
                    stderr: msg.to_owned(),
                    code: EXIT_FINDINGS,
                };
            };
            // Verify normalized request hash still matches!
            let admit_id = intent
                .adapters
                .admit
                .as_ref()
                .map_or("corpus-add@1", AdapterId::as_str);
            let recomputed_req = accept_request_sha256(
                &snapshot.proposal_sha256,
                &proposal,
                recovery_ext.as_ref(),
                &edits,
                &eff_labels,
                intent.store,
                admit_id,
            );
            if recomputed_req != intent.request_sha256 {
                return Outcome {
                    stdout: String::new(),
                    stderr: "error[FB0820]: recovery request digest does not match intent\n"
                        .to_owned(),
                    code: EXIT_FINDINGS,
                };
            }

            let planned = match replan_source_for_recovery(
                &locked_model,
                &proposal,
                &edits,
                recovery_ext.as_ref(),
                &intent,
            ) {
                Ok(p) => p,
                Err(msg) => {
                    return Outcome {
                        stdout: String::new(),
                        stderr: format!(
                            "error[FB0820]: could not reconstruct recovery plan: {msg}\n"
                        ),
                        code: EXIT_FINDINGS,
                    };
                }
            };
            let recomputed_plan_hash =
                compute_planned_hash(&planned, &intent.allocated_ids, &intent.labels);
            if recomputed_plan_hash != intent.planned_hash {
                let msg = "error[FB0820]: reconstructed recovery plan differs from stored intent\n";
                return Outcome {
                    stdout: String::new(),
                    stderr: msg.to_owned(),
                    code: EXIT_FINDINGS,
                };
            }
            reconstructed_writes = Some(planned);
        }
    }

    execute_acceptance_phases(
        world,
        journal,
        &lease,
        &locked_ctx,
        row,
        &proposal,
        &edits,
        &mut intent,
        reconstructed_writes.as_deref(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "phase runner executes content commit/recovery, queue.accept, cleanup, move_to_done, and retirement under one lease"
)]
fn execute_acceptance_phases(
    world: &dyn World,
    journal: &mut Journal<'_>,
    lease: &StoreLease,
    ctx: &Ctx<'_>,
    row: &KindRow,
    proposal: &Proposal,
    edits: &Edits,
    intent: &mut AcceptanceIntent,
    planned_writes: Option<&[PlannedWrite]>,
) -> Outcome {
    let mut stderr = String::new();
    let cand_path = proposal
        .candidate
        .as_ref()
        .map(|c| world.state_dir().join("inbox").join(&c.file));
    let cand_sha = proposal.candidate.as_ref().map(|c| c.sha256.as_str());

    // Phase 1: Content write transaction (Confirmed -> WriteEnded).
    if intent.phase == AcceptancePhase::Confirmed && !intent.files.is_empty() {
        let Some(writes) = planned_writes else {
            return Outcome {
                stdout: String::new(),
                stderr: "error: missing planned writes for content phase\n".to_owned(),
                code: EXIT_IO,
            };
        };
        let op_key = OperationKey::new(intent.verb.clone(), intent.subject_sha256.clone());
        let write_set = WriteSet {
            labels: intent.labels.clone(),
            files: intent.files.clone(),
            affected: intent.allocated_ids.clone(),
        };

        let pending_present = match journal.pending_key(lease) {
            Ok(opt) => opt.is_some(),
            Err(err) => return journal_err(&err),
        };

        if pending_present {
            let rec =
                match journal.recover(lease, &op_key, intent.request_sha256.clone(), &write_set) {
                    Ok(r) => r,
                    Err(err) => return journal_err(&err),
                };
            match rec {
                Recovery::Completed { .. } => {}
                Recovery::Resume { audited, .. } => {
                    let remaining: Vec<PlannedWrite> = writes
                        .iter()
                        .filter(|pw| {
                            let target = world.tree_root().join(&pw.file.path);
                            let already = world
                                .read_file(&target)
                                .ok()
                                .flatten()
                                .is_some_and(|b| Sha256::digest(&b).as_str() == pw.file.sha256);
                            !already
                        })
                        .cloned()
                        .collect();
                    if let Err(err) = crate::io::queue::apply_planned_writes(
                        world,
                        &audited,
                        cand_path.as_deref(),
                        cand_sha,
                        &remaining,
                    ) {
                        return io_err(&err);
                    }
                    if let Err(err) = journal.end(audited, Word::new_static("ok")) {
                        return journal_err(&err);
                    }
                }
                Recovery::None => {
                    let op_intent = OperationIntent {
                        schema: 1,
                        key: op_key,
                        request_sha256: intent.request_sha256.clone(),
                        allocated: intent.allocated_ids.clone(),
                        allocated_store_uid: None,
                        planned_on: intent.planned_on,
                    };
                    let audited = match journal.begin(lease, &op_intent, &write_set) {
                        Ok(a) => a,
                        Err(err) => return journal_err(&err),
                    };
                    if let Err(err) = crate::io::queue::apply_planned_writes(
                        world,
                        &audited,
                        cand_path.as_deref(),
                        cand_sha,
                        writes,
                    ) {
                        return io_err(&err);
                    }
                    if let Err(err) = journal.end(audited, Word::new_static("ok")) {
                        return journal_err(&err);
                    }
                }
            }
        } else {
            let op_intent = OperationIntent {
                schema: 1,
                key: op_key,
                request_sha256: intent.request_sha256.clone(),
                allocated: intent.allocated_ids.clone(),
                allocated_store_uid: None,
                planned_on: intent.planned_on,
            };
            let audited = match journal.begin(lease, &op_intent, &write_set) {
                Ok(a) => a,
                Err(err) => return journal_err(&err),
            };
            if let Err(err) = crate::io::queue::apply_planned_writes(
                world,
                &audited,
                cand_path.as_deref(),
                cand_sha,
                writes,
            ) {
                return io_err(&err);
            }
            if let Err(err) = journal.end(audited, Word::new_static("ok")) {
                return journal_err(&err);
            }
        }

        intent.phase = AcceptancePhase::WriteEnded;
        let state_audited = match journal.state_scope(lease) {
            Ok(a) => a,
            Err(err) => return journal_err(&err),
        };
        if let Err(err) = crate::io::queue::write_acceptance_intent(world, &state_audited, intent) {
            return io_err(&err);
        }
    }

    // Phase 2: Append `queue.accept` exactly once (WriteEnded -> Accepted).
    if intent.phase <= AcceptancePhase::WriteEnded {
        let existing_events = crate::io::journal::read_valid_events_prefix(world.state_dir());
        let already_appended = existing_events.iter().any(|ev| {
            matches!(
                &ev.payload,
                EventPayload::QueueAccept { queue, ids, .. }
                    if queue.proposal == intent.proposal && ids == &intent.allocated_ids
            )
        });
        if !already_appended {
            let proposal_kind = Word::from_closed(&intent.proposal_kind, PROPOSAL_KIND_WORDS)
                .unwrap_or_else(|_| unreachable!());
            let queue_payload = QueuePayload {
                labels: intent.labels.clone(),
                proposal: intent.proposal.clone(),
                proposal_kind,
                sha256: intent.candidate_sha256.clone(),
                adapters: intent.adapters.clone(),
            };
            if let Err(err) = journal.append_payload(EventPayload::QueueAccept {
                queue: queue_payload,
                edited: Count(intent.edited_count),
                ids: intent.allocated_ids.clone(),
            }) {
                return journal_err(&err);
            }
        }
        intent.phase = AcceptancePhase::Accepted;
        let state_audited = match journal.state_scope(lease) {
            Ok(a) => a,
            Err(err) => return journal_err(&err),
        };
        if let Err(err) = crate::io::queue::write_acceptance_intent(world, &state_audited, intent) {
            return io_err(&err);
        }
    }

    // Phase 3: Idempotent `after_accept` callback (Accepted -> CleanedUp).
    if intent.phase <= AcceptancePhase::Accepted {
        if let Err(reason) = (row.after_accept)(ctx, proposal, lease) {
            let _ = writeln!(stderr, "warning   {reason}");
        }
        intent.phase = AcceptancePhase::CleanedUp;
        let state_audited = match journal.state_scope(lease) {
            Ok(a) => a,
            Err(err) => return journal_err(&err),
        };
        if let Err(err) = crate::io::queue::write_acceptance_intent(world, &state_audited, intent) {
            return io_err(&err);
        }
    }

    // Phase 4: Move finished proposal to `queue/done/` (CleanedUp -> MovedDone).
    let finished = finish_accept(proposal, edits);
    if intent.phase <= AcceptancePhase::CleanedUp
        || world.exists(&crate::io::queue::waiting_path(
            world.state_dir(),
            &finished.id,
        ))
    {
        let state_audited = match journal.state_scope(lease) {
            Ok(a) => a,
            Err(err) => return journal_err(&err),
        };
        if let Err(err) = crate::io::queue::move_to_done(world, &state_audited, &finished) {
            return io_err(&err);
        }
        intent.phase = AcceptancePhase::MovedDone;
        if let Err(err) = crate::io::queue::write_acceptance_intent(world, &state_audited, intent) {
            return io_err(&err);
        }
    }

    // Phase 5: Retire acceptance intent FIRST once completion is durable at `MovedDone`,
    // then remove the confirmed snapshot. Removing `acceptance.toml` first ensures a crash
    // between the two removals unblocks the queue immediately instead of wedging recovery.
    let state_audited = match journal.state_scope(lease) {
        Ok(a) => a,
        Err(err) => return journal_err(&err),
    };
    if let Err(err) = crate::io::queue::remove_acceptance_intent(world, &state_audited) {
        return io_err(&err);
    }
    if let Err(err) =
        crate::io::queue::remove_confirmed_snapshot(world, &state_audited, intent.proposal.as_str())
    {
        return io_err(&err);
    }

    // Output confirmation line + `still to fill: ...` for source rows.
    let mut stdout = String::new();
    let version_id_str = intent
        .allocated_ids
        .iter()
        .find(|r| VersionId::parse(r.id().as_str()).is_ok())
        .or_else(|| intent.allocated_ids.first())
        .map_or_else(|| intent.proposal.to_string(), |r| r.id().to_string());

    if let Some(cand) = &proposal.candidate {
        let _ = writeln!(
            stdout,
            "accepted  {version_id_str}  {}  ({})",
            cand.file, proposal.id
        );
        if let Some(last_row) = read_last_sources_row(world) {
            let cells = remaining_cells(&last_row);
            if !cells.is_empty() {
                let _ = writeln!(stdout, "still to fill: {}", cells.join(", "));
            }
        }
    } else {
        let _ = writeln!(stdout, "accepted  {version_id_str}  ({})", proposal.id);
    }

    Outcome {
        stdout,
        stderr,
        code: EXIT_OK,
    }
}

fn read_last_sources_row(world: &dyn World) -> Option<Row> {
    let bytes = world
        .read_file(&world.tree_root().join("corpus/registers/sources.csv"))
        .ok()??;
    let text = std::str::from_utf8(&bytes).ok()?;
    let tbl = table::read(text.as_bytes()).ok()?;
    tbl.rows.into_iter().last()
}

fn all_files_committed_in_journal(events: &[Event], store: StoreId, files: &[WriteFile]) -> bool {
    !files.is_empty()
        && files.iter().all(|wf| {
            completed_after_hash(events, store, &wf.path)
                .is_some_and(|sha| sha.as_str() == wf.sha256)
        })
}

fn replan_source_for_recovery(
    model: &Model,
    proposal: &Proposal,
    edits: &Edits,
    verified_ext: Option<&VerifiedExtraction>,
    intent: &AcceptanceIntent,
) -> Result<Vec<PlannedWrite>, String> {
    let cand = proposal
        .candidate
        .as_ref()
        .ok_or_else(|| "missing candidate metadata".to_owned())?;
    let ProposalBody::Row(row_body) = &proposal.body else {
        return Err("proposal body is not a source row".to_owned());
    };

    let (alloc_source, alloc_version) = parse_allocated_source_version(&intent.allocated_ids)
        .ok_or_else(|| "missing source/version allocation in acceptance intent".to_owned())?;

    let mut cells = BTreeMap::new();
    for (field, judged) in row_body {
        cells.insert(field.as_str().to_owned(), judged.value.clone());
    }
    for (field, val) in &edits.fields {
        cells.insert(field.as_str().to_owned(), val.clone());
    }
    let completed = CompletedSourceCells::parse(&cells).map_err(|e| e.to_string())?;

    let source_opt = if alloc_version.version() > 1 {
        Some(alloc_source.clone())
    } else {
        None
    };
    let options = AddOptions {
        source: source_opt,
        metadata_only: false,
    };

    let mut plan = plan_add_with_allocation(
        model,
        &cand.file,
        &cand.sha256,
        &options,
        Some(&completed),
        &alloc_source,
        &alloc_version,
        intent.planned_on,
    )
    .map_err(|e| e.to_string())?;

    let Some(register_write) = plan.files.pop() else {
        return Err("missing register write in reconstructed plan".to_owned());
    };
    let mut files = Vec::new();
    for orig in plan.files {
        files.push(PlannedWrite::new(orig, WriteSource::Inbox));
    }
    if let Some(verified) = verified_ext {
        for num in 1..=verified.record().page_count {
            let stem = page_stem(num);
            let bytes = verified
                .page_bytes()
                .get(&stem)
                .ok_or_else(|| format!("missing page bytes `{stem}`"))?;
            let sha = verified
                .page_hashes()
                .get(&stem)
                .ok_or_else(|| format!("missing page hash `{stem}`"))?;
            let path = format!("corpus/sources/text/{}/{stem}.txt", plan.ids.version_id);
            files.push(PlannedWrite::new(
                WriteFile::new(path, sha.clone()),
                WriteSource::Rendered(bytes.clone()),
            ));
        }
        let toml_bytes = verified.rendered_toml_bytes();
        let toml_sha = sha256_hex(&toml_bytes);
        let toml_path = format!(
            "corpus/sources/text/{}/extraction.toml",
            plan.ids.version_id
        );
        files.push(PlannedWrite::new(
            WriteFile::new(toml_path, toml_sha),
            WriteSource::Rendered(toml_bytes),
        ));
    }
    files.push(PlannedWrite::new(
        register_write,
        WriteSource::Rendered(plan.sources_csv),
    ));
    Ok(files)
}

fn parse_allocated_source_version(allocated: &[RecordRef]) -> Option<(SourceId, VersionId)> {
    let mut src = None;
    let mut ver = None;
    for r in allocated {
        if let Ok(v) = VersionId::parse(r.id().as_str()) {
            ver = Some(v);
        } else if let Ok(s) = SourceId::parse(r.id().as_str()) {
            src = Some(s);
        }
    }
    match (src, ver) {
        (Some(s), Some(v)) if v.source() == s => Some((s, v)),
        (None, Some(v)) => Some((v.source(), v)),
        _ => None,
    }
}

/// Parses `--source-choice new|SOURCE-ID`.
///
/// # Errors
///
/// Returns a diagnostic message when `raw` is neither `"new"` nor a valid `S-nnnn` identifier.
pub fn parse_source_choice_arg(raw: &str) -> Result<SourceChoice, String> {
    if raw == "new" {
        return Ok(SourceChoice::New);
    }
    SourceId::parse(raw)
        .map(SourceChoice::Existing)
        .map_err(|_| "expected `new` or a source id like `S-0001`".to_owned())
}

/// Validates a CLI proposal identifier argument (`P-nnnn`) before any queue path resolution.
fn parse_proposal_id_arg(raw: &str) -> Result<ProposalId, Outcome> {
    ProposalId::parse(raw).map_err(|_| Outcome {
        stdout: String::new(),
        stderr: format!(
            "error: invalid proposal id `{raw}`; expected a proposal id like `P-0001`\n"
        ),
        code: EXIT_USAGE,
    })
}

/// Scans final merged field text and any verified staged extraction pages with
/// `labels::markings_in`, unioning found labels with the proposal's labels and current effective
/// input labels (`review-queue` step 28).
#[must_use]
pub fn scan_effective_labels(
    proposal: &Proposal,
    edits: &Edits,
    model: &Model,
    rules: &MarkingRules,
    verified_ext: Option<&VerifiedExtraction>,
) -> LabelSet {
    let mut labels = proposal.labels.clone();
    let graph = InputGraph::new(model);

    if let Some(ai) = &proposal.ai {
        labels = labels.union(&ai.request_labels);
        for input in &ai.inputs {
            labels = labels.union(&effective_item(&graph, input));
        }
    }

    let mut merged_text = String::new();
    match &proposal.body {
        ProposalBody::Row(row) => {
            let mut merged: BTreeMap<SuggestField, &str> = BTreeMap::new();
            for (field, judged) in row {
                merged.insert(*field, judged.value.as_str());
            }
            for (field, val) in &edits.fields {
                merged.insert(*field, val.as_str());
            }
            for val in merged.values() {
                merged_text.push_str(val);
                merged_text.push('\n');
            }
        }
        ProposalBody::Reclassify {
            doc_kind, series, ..
        } => {
            if let Some(dk) = doc_kind {
                merged_text.push_str(dk.as_str());
                merged_text.push('\n');
            }
            if let Some(s) = series {
                merged_text.push_str(s);
                merged_text.push('\n');
            }
        }
        ProposalBody::Opaque(table) => {
            collect_toml_strings(table, &mut merged_text);
        }
    }

    if let Some(found) = labels::markings_in(&merged_text, rules) {
        labels = labels.union(&found);
    }
    if let Some(verified) = verified_ext {
        for page in &verified.extraction().pages {
            if let Some(found) = labels::markings_in(&page.text, rules) {
                labels = labels.union(&found);
            }
        }
    }
    labels
}

fn collect_toml_strings(table: &toml::Table, out: &mut String) {
    for val in table.values() {
        match val {
            toml::Value::String(s) => {
                out.push_str(s);
                out.push('\n');
            }
            toml::Value::Table(sub) => collect_toml_strings(sub, out),
            toml::Value::Array(arr) => {
                for item in arr {
                    if let toml::Value::String(s) = item {
                        out.push_str(s);
                        out.push('\n');
                    } else if let toml::Value::Table(sub) = item {
                        collect_toml_strings(sub, out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Computes the deterministic [`OperationKey`] for `queue accept` over `(verb, store, proposal)`.
#[must_use]
pub fn accept_operation_key(store: StoreId, proposal: &ProposalId) -> OperationKey {
    let verb = Verb::parse("queue accept").unwrap_or_else(|_| unreachable!());
    let subject = request_sha256(&[
        ("verb", b"queue accept"),
        ("store", store.as_str().as_bytes()),
        ("proposal", proposal.as_str().as_bytes()),
    ])
    .unwrap_or_else(|_| unreachable!());
    OperationKey::new(verb, subject)
}

/// Computes the normalized request digest binding every behavior-changing acceptance input
/// (`review-queue` step 23).
#[must_use]
pub fn accept_request_sha256(
    proposal_bytes_sha256: &Sha256,
    proposal: &Proposal,
    verified_ext: Option<&VerifiedExtraction>,
    edits: &Edits,
    effective_labels: &LabelSet,
    store: StoreId,
    admit_adapter: &str,
) -> Sha256 {
    let cand_sha = proposal
        .candidate
        .as_ref()
        .map_or("", |c| c.sha256.as_str());
    let mut ext_buf = String::new();
    if let Some(v) = verified_ext {
        let toml_sha = sha256_hex(&v.rendered_toml_bytes());
        let _ = writeln!(ext_buf, "toml:{toml_sha}");
        for (stem, h) in v.page_hashes() {
            let _ = writeln!(ext_buf, "{stem}:{h}");
        }
    }
    let mut edits_buf = String::new();
    for (field, val) in &edits.fields {
        let _ = writeln!(edits_buf, "{}={val}", field.as_str());
    }
    let sc_str = match edits
        .source_choice
        .as_ref()
        .or(proposal.source_choice.as_ref())
    {
        None => "none".to_owned(),
        Some(SourceChoice::Unresolved) => "unresolved".to_owned(),
        Some(SourceChoice::New) => "new".to_owned(),
        Some(SourceChoice::Existing(sid)) => format!("existing:{sid}"),
    };
    let explicit_sc = match &edits.source_choice {
        None => "unset".to_owned(),
        Some(SourceChoice::Unresolved) => "unresolved".to_owned(),
        Some(SourceChoice::New) => "new".to_owned(),
        Some(SourceChoice::Existing(sid)) => format!("existing:{sid}"),
    };
    let labels_str: String = effective_labels
        .ids()
        .iter()
        .map(fieldbook_core::labels::LabelId::as_str)
        .collect::<Vec<_>>()
        .join(",");
    let mut prov_buf = String::new();
    if let Some(ai) = &proposal.ai {
        for call in &ai.calls {
            let _ = writeln!(
                prov_buf,
                "{}:{}:{}:{}",
                call.seq, call.adapter, call.template, call.output_sha256
            );
        }
    }

    request_sha256(&[
        ("admit", admit_adapter.as_bytes()),
        ("candidate_sha256", cand_sha.as_bytes()),
        ("edits", edits_buf.as_bytes()),
        ("explicit_source_choice", explicit_sc.as_bytes()),
        ("extraction", ext_buf.as_bytes()),
        ("labels", labels_str.as_bytes()),
        ("proposal_id", proposal.id.as_bytes()),
        ("proposal_kind", proposal.kind.as_str().as_bytes()),
        ("proposal_sha256", proposal_bytes_sha256.as_str().as_bytes()),
        ("provenance", prov_buf.as_bytes()),
        ("source_choice", sc_str.as_bytes()),
        ("store", store.as_str().as_bytes()),
    ])
    .unwrap_or_else(|_| unreachable!())
}

fn compute_planned_hash(
    files: &[PlannedWrite],
    affected: &[RecordRef],
    labels: &LabelSet,
) -> Sha256 {
    let mut files_buf = String::new();
    for pw in files {
        let _ = writeln!(files_buf, "{}={}", pw.file.path, pw.file.sha256);
    }
    let mut aff_buf = String::new();
    for r in affected {
        let _ = writeln!(aff_buf, "{r}");
    }
    let labels_str: String = labels
        .ids()
        .iter()
        .map(fieldbook_core::labels::LabelId::as_str)
        .collect::<Vec<_>>()
        .join(",");
    request_sha256(&[
        ("affected", aff_buf.as_bytes()),
        ("files", files_buf.as_bytes()),
        ("labels", labels_str.as_bytes()),
    ])
    .unwrap_or_else(|_| unreachable!())
}

fn qualify_affected(items: &[ItemRef]) -> Result<Vec<RecordRef>, String> {
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let id =
            Id::parse(&item.id).map_err(|e| format!("invalid affected id `{}`: {e}", item.id))?;
        out.push(RecordRef::new(item.store, id));
    }
    Ok(normalize_affected(&out))
}

fn collect_confirmed_inputs(proposal: &Proposal, edits: &Edits) -> Vec<ItemRef> {
    let mut set = BTreeSet::new();
    if let Some(ai) = &proposal.ai {
        for input in &ai.inputs {
            set.insert(input.clone());
        }
    }
    if let Some(SourceChoice::Existing(sid)) = edits
        .source_choice
        .as_ref()
        .or(proposal.source_choice.as_ref())
    {
        set.insert(ItemRef::new(StoreId::Corpus, sid.as_str()));
    }
    set.into_iter().collect()
}

fn count_edits(proposal: &Proposal, edits: &Edits) -> u64 {
    let mut n = edits.fields.len() as u64;
    if let Some(chosen) = &edits.source_choice
        && proposal.source_choice.as_ref() != Some(chosen)
    {
        n += 1;
    }
    n
}

fn build_queue_payload(
    proposal: &Proposal,
    effective_kind: ProposalKind,
    labels: LabelSet,
    admit_id: Option<&str>,
) -> Result<QueuePayload, String> {
    let proposal_id = ProposalId::parse(&proposal.id).map_err(|e| e.to_string())?;
    let proposal_kind = Word::from_closed(effective_kind.as_str(), PROPOSAL_KIND_WORDS)
        .map_err(|e| e.to_string())?;
    let sha256 = if effective_kind.is_source_bearing() {
        let cand = proposal
            .candidate
            .as_ref()
            .ok_or_else(|| "source proposal missing candidate sha256".to_owned())?;
        Some(Sha256::parse(&cand.sha256).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let adapters = infer_queue_adapters(proposal, admit_id);
    Ok(QueuePayload {
        labels,
        proposal: proposal_id,
        proposal_kind,
        sha256,
        adapters,
    })
}

fn infer_queue_adapters(proposal: &Proposal, admit_id: Option<&str>) -> QueueAdapters {
    let extractor = proposal
        .extraction
        .as_ref()
        .and_then(|e| AdapterId::parse(&e.adapter).ok());

    let mut classifier = None;
    let mut correlator = None;
    if let ProposalBody::Row(row) = &proposal.body {
        for judged in row.values() {
            match &judged.by {
                By::Rules if classifier.is_none() => {
                    classifier = AdapterId::parse("rules@1").ok();
                }
                By::Model { adapter, .. } if classifier.is_none() => {
                    classifier = AdapterId::parse(adapter).ok();
                }
                By::Correlator if correlator.is_none() => {
                    correlator = AdapterId::parse("exact-ids+bm25@1").ok();
                }
                _ => {}
            }
        }
    }
    if correlator.is_none() && !proposal.links.is_empty() {
        correlator = AdapterId::parse("exact-ids+bm25@1").ok();
    }

    let admit = admit_id.and_then(|id| AdapterId::parse(id).ok());
    let decide = if let (ProposalKind::Decision, ProposalBody::Opaque(tbl)) =
        (proposal.kind, &proposal.body)
    {
        tbl.get("adapter")
            .and_then(toml::Value::as_str)
            .and_then(|s| AdapterId::parse(s).ok())
    } else {
        None
    };

    QueueAdapters {
        extractor,
        classifier,
        correlator,
        admit,
        decide,
    }
}

fn format_planned_file_preview(model: &Model, pw: &PlannedWrite) -> String {
    match &pw.source {
        WriteSource::Inbox => format!("copy from inbox ({})", &pw.file.sha256[..12]),
        WriteSource::Staging(rel) => format!("copy from staging/{rel}"),
        WriteSource::Rendered(bytes) => {
            if pw.file.path == "corpus/registers/sources.csv"
                && let Ok(text) = std::str::from_utf8(bytes)
                && let Ok(tbl) = table::read(text.as_bytes())
                && let Some(last) = tbl.rows.last()
            {
                let mut out = String::new();
                for (col, val) in fieldbook_core::schema::Register::Sources
                    .columns()
                    .iter()
                    .zip(last.cells.iter())
                {
                    let display = if val.is_empty() { "-" } else { val.as_str() };
                    let _ = writeln!(out, "  {} = {display}", col.name);
                }
                return out;
            }
            if let Some(old_bytes) = model.tree().get_bytes(&pw.file.path)
                && let Some(tail) = bytes.strip_prefix(old_bytes)
            {
                return String::from_utf8_lossy(tail).into_owned();
            }
            String::from_utf8_lossy(bytes).into_owned()
        }
    }
}

fn proposal_refuse_about(proposal: &Proposal) -> RefuseAbout {
    let sha256 = proposal
        .candidate
        .as_ref()
        .and_then(|c| Sha256::parse(&c.sha256).ok());
    let name_sha256 = proposal
        .candidate
        .as_ref()
        .map(|c| Sha256::digest(c.file.as_bytes()));
    RefuseAbout {
        sha256,
        name_sha256,
        labels: Some(proposal.labels.clone()),
        dest: None,
        system: None,
        stream: None,
    }
}

fn gate_err(err: GateError) -> Outcome {
    match err {
        GateError::Refused(refused) => Outcome {
            stdout: String::new(),
            stderr: format!("{}\n", refused.message),
            code: EXIT_FINDINGS,
        },
        GateError::Io(jerr) => journal_err(&jerr),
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
