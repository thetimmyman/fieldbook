//! `fieldbook verify`: record that the owner (or lead) verified a claim, at a terminal.
//!
//! This file holds the single-claim form; a selection of several claims, or of a page's
//! claims, is [`crate::verify_many`].
//!
//! **Responsibility.** Advances the verification of one claim in `claims.csv` to
//! `primary_source_supported`, stamping the specified date and verifying role.
//!
//! **Fixed order.**
//! A. Refuse immediately if standard input is not a terminal, before reading anything and
//!    before opening the journal, so non-interactive runs write nothing.
//! B. Open the journal and read the caller's role; refuse `Role::Agent` before reading or
//!    showing any claim.
//! C. Parse the claim identifier, construct the store record reference, operation key, and
//!    request hash.
//! D. Under a short exclusive write lease, inspect pending writes in the state directory.
//!    If an identical verify operation was already written to disk (after-state), finish
//!    recovery immediately without re-verifying and without prompting. The write lease is
//!    explicitly dropped at the end of this step: no lease and no journal lock is held while
//!    the person is prompted.
//! E. Plan the verification under the loaded model, evaluating eligibility and promotion rules.
//! F. Prompt the person at the terminal with the claim summary and confirmation question,
//!    requiring an interactive `yes` answer.
//! G. After confirmation, acquire a write lease, re-read the tree and role, verify the claim
//!    evidence is unchanged, and construct the fresh write set and intent.
//! H. Commit the verification: recover an interrupted run if retrying before-state, or begin
//!    and write `claims.csv`, followed by `write.end`.
//! I. Print the one-line confirmation to standard output.

use fieldbook_core::CivilDate;
use fieldbook_core::audit::{
    Id, OperationIntent, OperationKey, RecordRef, RefuseAbout, Role, Sha256, StoreId, Verb, Via,
    Word, WriteFile, WriteSet, normalize_affected, request_sha256,
};
use fieldbook_core::check::{self, Host, Model};
use fieldbook_core::ids::{ConflictId, QuestionId};
use fieldbook_core::labels::{self, LabelSet, StoreRule};
use fieldbook_core::policy::{FloorKind, Policy};
use fieldbook_core::schema::Register;
use fieldbook_core::schema::vocab::{Verification, VerifiedByRole};
use fieldbook_core::verify::{
    CLAIMS_PATH, CONFLICTS_PATH, CONTRADICTED_STATUS, ContradictedPlan, QUESTIONS_PATH, Refusal,
    STATUS, Shown, VerifyPlan, role_message, terminal_message,
};

use crate::add::{add_refuse_reason, label_context};
use crate::cli::{EXIT_FINDINGS, EXIT_IO, EXIT_OK, EXIT_USAGE, VerifyArgs};
use crate::io::{Journal, JournalError, Recovery};
use crate::{Outcome, World, WorldError};

/// Run `fieldbook verify`: interactive terminal verification of a claim.
#[must_use]
pub fn run(args: &VerifyArgs, world: &dyn World) -> Outcome {
    if args.contradicted {
        return run_contradicted(args, world);
    }
    if let ([claim], true, true) = (
        args.claims.as_slice(),
        args.pages.is_empty(),
        args.except.is_empty(),
    ) {
        return run_one(&One { claim, on: args.on }, world);
    }
    crate::verify_many::run(args, world)
}

/// One claim and its date: the request of the single-claim form.
struct One<'a> {
    /// The claim to verify (`CL-AAA-nnnn`).
    claim: &'a str,
    /// The calendar date the original was read at the locator.
    on: CivilDate,
}

/// The single-claim form: one claim, its full evidence shown, one confirmation.
fn run_one(args: &One<'_>, world: &dyn World) -> Outcome {
    // A. Refuse non-terminal standard input before touching state or journal.
    if !world.stdin_is_terminal() {
        return Outcome {
            stdout: String::new(),
            stderr: format!("{}\n", terminal_message()),
            code: EXIT_USAGE,
        };
    }

    // B. Open the journal and read the role; refuse Role::Agent before reading Corpus.
    let mut journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };
    let (role, _) = match crate::io::state::read_role_and_baseline(world.state_dir()) {
        Ok(rb) => rb,
        Err(err) => return journal_err(&err),
    };
    if role == Role::Agent {
        return Outcome {
            stdout: String::new(),
            stderr: format!("{}\n", role_message()),
            code: EXIT_USAGE,
        };
    }

    // C. The claim reference, operation key and request hash.
    let Ok(id) = Id::parse(args.claim) else {
        return findings_err(Refusal::UnknownClaim(args.claim.to_owned()));
    };
    let claim_ref = RecordRef::new(StoreId::Corpus, id.clone());
    let key = match operation_key(&claim_ref) {
        Ok(k) => k,
        Err(out) => return out,
    };

    // D. Pending inspection BEFORE any eligibility or already-verified refusal.
    let model = match inspect_pending(world, &mut journal, args, role, &id, &claim_ref, &key) {
        Ok(m) => m,
        Err(outcome) => return outcome,
    };

    // E. Plan verification under the loaded model.
    let plan = match fieldbook_core::verify::plan(&model, args.claim, args.on, role) {
        Ok(p) => p,
        Err(refusal) => return findings_err(refusal),
    };

    // F. Interactive prompt at the terminal without holding any lease or journal lock.
    if let Err(err) = world.prompt(&format!(
        "{}{}",
        plan.shown.summary(),
        plan.shown.question()
    )) {
        return io_err(err);
    }
    let answer = world.read_line();
    if answer.trim() != "yes" {
        return Outcome {
            stdout: String::new(),
            stderr: "not verified; nothing was written\n".to_owned(),
            code: EXIT_FINDINGS,
        };
    }

    // G & H. Commit the verification under a fresh lease.
    if let Err(out) = commit_verification(world, &mut journal, args, role, &claim_ref, &key, &plan)
    {
        return out;
    }

    // I. Success line.
    success_outcome(&id, args.on, role)
}

/// The operation key for verifying a claim.
fn operation_key(claim_ref: &RecordRef) -> Result<OperationKey, Outcome> {
    let claim_str = claim_ref.to_string();
    let subject = request_sha256(&[
        ("verb", b"verify"),
        ("store", StoreId::Corpus.as_str().as_bytes()),
        ("claim", claim_str.as_bytes()),
    ])
    .map_err(|e| usage_err(e.to_string()))?;
    let verb = Verb::parse("verify").map_err(|e| usage_err(e.to_string()))?;
    Ok(OperationKey::new(verb, subject))
}

/// Normalized request hash identifying this verification request.
fn request_hash(
    claim_ref: &RecordRef,
    role: Role,
    on: CivilDate,
    evidence: &Sha256,
    confirmation: &Sha256,
) -> Result<Sha256, Outcome> {
    let claim_str = claim_ref.to_string();
    let on_str = on.to_string();
    let entries: [(&str, &[u8]); 8] = [
        ("verb", b"verify"),
        ("store", b"corpus"),
        ("claim", claim_str.as_bytes()),
        ("status", STATUS.as_bytes()),
        ("role", role.as_str().as_bytes()),
        ("on", on_str.as_bytes()),
        ("evidence_sha256", evidence.as_str().as_bytes()),
        ("confirmation_sha256", confirmation.as_str().as_bytes()),
    ];
    request_sha256(&entries).map_err(|e| usage_err(e.to_string()))
}

/// Build the [`WriteSet`] containing the updated `claims.csv` bytes.
fn make_writes(path: &str, bytes: &[u8], claim_ref: &RecordRef) -> WriteSet {
    WriteSet {
        labels: LabelSet::public(),
        files: vec![WriteFile::new(
            path.to_owned(),
            Sha256::digest(bytes).as_str(),
        )],
        affected: normalize_affected(std::slice::from_ref(claim_ref)),
    }
}

/// Step D: Inspect pending writes before planning or prompting.
///
/// `Ok` carries the model to plan under. `Err` carries the finished outcome: a refusal, or
/// the success of a completed recovery, in which case nothing more is to be done.
fn inspect_pending(
    world: &dyn World,
    journal: &mut Journal<'_>,
    args: &One<'_>,
    role: Role,
    id: &Id,
    claim_ref: &RecordRef,
    key: &OperationKey,
) -> Result<Model, Outcome> {
    let lease = world.write_lease().map_err(io_err)?;
    let tree = world.read_tree_under(&lease).map_err(io_err)?;
    let (model, _) = check::load(
        &Host::new(tree.clone(), args.on),
        &check::Options::new(false),
    );

    let shown = fieldbook_core::verify::shown(&model, args.claim, args.on).map_err(findings_err)?;
    let evidence =
        fieldbook_core::verify::evidence_sha256(&model, args.claim).map_err(findings_err)?;
    let request = request_hash(
        claim_ref,
        role,
        args.on,
        &evidence,
        &shown.confirmation_sha256(),
    )?;

    let pending = journal.pending_key(&lease).map_err(|e| journal_err(&e))?;
    match pending {
        None => {}
        Some(found) if &found.key != key => {
            return Err(Outcome {
                stdout: String::new(),
                stderr: "another write is pending in the state folder; finish it with its own command first\n".to_owned(),
                code: EXIT_FINDINGS,
            });
        }
        Some(found) if found.request_sha256 != request => {
            return Err(Outcome {
                stdout: String::new(),
                stderr: "an interrupted verify of this claim is pending with a different request (date, role or evidence changed); run the same command as before\n".to_owned(),
                code: EXIT_FINDINGS,
            });
        }
        Some(_) => {
            if let Some(op) = journal
                .pending_intent(&lease, key, request.clone())
                .map_err(|e| journal_err(&e))?
            {
                let is_after_state = !op.writes.files.is_empty()
                    && op.writes.files.iter().all(|file| {
                        tree.get_bytes(&file.path)
                            .is_some_and(|b| Sha256::digest(b).as_str() == file.sha256.as_str())
                    });
                if is_after_state {
                    let bytes =
                        fieldbook_core::verify::after_bytes(&model, args.claim, args.on, role)
                            .map_err(findings_err)?;
                    let writes = make_writes(CLAIMS_PATH, &bytes, claim_ref);
                    let recovery = journal
                        .recover(&lease, key, request.clone(), &writes)
                        .map_err(|e| journal_err(&e))?;
                    match recovery {
                        Recovery::Completed { .. } => {
                            return Err(success_outcome(id, args.on, role));
                        }
                        Recovery::Resume { audited, .. } => {
                            world
                                .write_file(&audited, &world.tree_root().join(CLAIMS_PATH), &bytes)
                                .map_err(io_err)?;
                            journal
                                .end(audited, Word::new_static("ok"))
                                .map_err(|e| journal_err(&e))?;
                            return Err(success_outcome(id, args.on, role));
                        }
                        Recovery::None => {}
                    }
                }
            }
        }
    }

    drop(lease);
    Ok(model)
}

/// Steps G & H: Acquire fresh lease, re-verify evidence, and commit changes.
fn commit_verification(
    world: &dyn World,
    journal: &mut Journal<'_>,
    args: &One<'_>,
    role: Role,
    claim_ref: &RecordRef,
    key: &OperationKey,
    plan: &VerifyPlan,
) -> Result<(), Outcome> {
    let lease = world.write_lease().map_err(io_err)?;
    let fresh_tree = world.read_tree_under(&lease).map_err(io_err)?;
    let (fresh_role, _) =
        crate::io::state::read_role_and_baseline(world.state_dir()).map_err(|e| journal_err(&e))?;
    let (fresh_model, _) = check::load(
        &Host::new(fresh_tree.clone(), args.on),
        &check::Options::new(false),
    );

    if fresh_role != role {
        return Err(Outcome {
            stdout: String::new(),
            stderr: "claim changed; run verify again\n".to_owned(),
            code: EXIT_FINDINGS,
        });
    }

    let Ok(fresh_plan) =
        fieldbook_core::verify::plan(&fresh_model, args.claim, args.on, fresh_role)
    else {
        return Err(Outcome {
            stdout: String::new(),
            stderr: "claim changed; run verify again\n".to_owned(),
            code: EXIT_FINDINGS,
        });
    };
    if fresh_plan.evidence_sha256 != plan.evidence_sha256 {
        return Err(Outcome {
            stdout: String::new(),
            stderr: "claim changed; run verify again\n".to_owned(),
            code: EXIT_FINDINGS,
        });
    }

    let fresh_request = request_hash(
        claim_ref,
        fresh_role,
        args.on,
        &fresh_plan.evidence_sha256,
        &fresh_plan.shown.confirmation_sha256(),
    )?;

    let writes = make_writes(&fresh_plan.path, &fresh_plan.bytes, claim_ref);

    let intent = OperationIntent {
        schema: 1,
        key: key.clone(),
        request_sha256: fresh_request.clone(),
        allocated: Vec::new(),
        allocated_store_uid: None,
        planned_on: args.on,
    };

    let target = world.tree_root().join(&fresh_plan.path);
    let pending = journal.pending_key(&lease).map_err(|e| journal_err(&e))?;
    let is_matching_pending = pending
        .as_ref()
        .is_some_and(|found| found.key == *key && found.request_sha256 == fresh_request);

    let mut need_begin = true;
    if is_matching_pending {
        let recovery = journal
            .recover(&lease, key, fresh_request.clone(), &writes)
            .map_err(|e| journal_err(&e))?;
        match recovery {
            Recovery::Completed { .. } => {
                need_begin = false;
            }
            Recovery::Resume { audited, .. } => {
                world
                    .write_file(&audited, &target, &fresh_plan.bytes)
                    .map_err(io_err)?;
                journal
                    .end(audited, Word::new_static("ok"))
                    .map_err(|e| journal_err(&e))?;
                need_begin = false;
            }
            Recovery::None => {}
        }
    }

    if need_begin {
        let Some(live_bytes) = fresh_tree.get_bytes(&fresh_plan.path) else {
            return Err(findings_err(Refusal::MissingRegister));
        };
        let audited = journal
            .begin_expecting(
                &lease,
                &intent,
                &writes,
                &[(fresh_plan.path.as_str(), Some(Sha256::digest(live_bytes)))],
            )
            .map_err(|e| journal_err(&e))?;
        world
            .write_file(&audited, &target, &fresh_plan.bytes)
            .map_err(io_err)?;
        journal
            .end(audited, Word::new_static("ok"))
            .map_err(|e| journal_err(&e))?;
    }

    Ok(())
}

/// Success outcome with the standard single-line confirmation.
fn success_outcome(id: &Id, on: CivilDate, role: Role) -> Outcome {
    Outcome {
        stdout: format!("verified {id} on {on} ({})\n", role.as_str()),
        stderr: String::new(),
        code: EXIT_OK,
    }
}

/// Record one claim as contradicted and append its unresolved conflict row and paired open
/// question row in one recoverable audited write.
fn run_contradicted(args: &VerifyArgs, world: &dyn World) -> Outcome {
    if !args.pages.is_empty() || !args.except.is_empty() || args.claims.len() != 1 {
        return usage_err(
            "`--contradicted` takes exactly one claim id and may not be combined with `--page` or `--except`",
        );
    }
    let claim = args.claims[0].as_str();

    // A. Refuse non-terminal standard input before touching state or journal.
    if !world.stdin_is_terminal() {
        return Outcome {
            stdout: String::new(),
            stderr: format!("{}\n", terminal_message()),
            code: EXIT_USAGE,
        };
    }

    // B. Open the journal and read the role; refuse Role::Agent before reading Corpus.
    let mut journal = match crate::io::state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => return journal_err(&err),
    };
    let (role, _) = match crate::io::state::read_role_and_baseline(world.state_dir()) {
        Ok(rb) => rb,
        Err(err) => return journal_err(&err),
    };
    if role == Role::Agent {
        return Outcome {
            stdout: String::new(),
            stderr: format!("{}\n", role_message()),
            code: EXIT_USAGE,
        };
    }

    // C. Parse the claim identifier and construct its operation key.
    let Ok(id) = Id::parse(claim) else {
        return findings_err(Refusal::UnknownClaim(claim.to_owned()));
    };
    let claim_ref = RecordRef::new(StoreId::Corpus, id.clone());
    let key = match contradicted_operation_key(&claim_ref) {
        Ok(k) => k,
        Err(out) => return out,
    };

    // D & E. Under a short lease, finish an interrupted write whose files are already on disk,
    // or verify claim eligibility and capture displayed evidence before releasing the lease.
    let (shown, evidence_before) = match inspect_contradicted_pending(
        world,
        &mut journal,
        claim,
        args.on,
        role,
        &id,
        &claim_ref,
        &key,
    ) {
        Ok(pair) => pair,
        Err(outcome) => return outcome,
    };

    // Pre-screen store admission (e.g. company store FB0822) before prompting for user text.
    if let Err(out) = admit_contradicted_text(world, &journal, "") {
        return out;
    }

    // F1. Prompt for conflicting text without holding any lease or journal lock.
    if let Err(err) = world.prompt(&shown.contradicted_text_prompt()) {
        return io_err(err);
    }
    let raw_text = world.read_line();
    let conflicting_text = match fieldbook_core::verify::validate_conflicting_text(&raw_text) {
        Ok(text) => text,
        Err(refusal) => return findings_err(refusal),
    };

    let labels = match admit_contradicted_text(world, &journal, &conflicting_text) {
        Ok(labels) => labels,
        Err(out) => return out,
    };

    // F2. Confirmation prompt without holding any lease or journal lock.
    if let Err(err) = world.prompt(&shown.contradicted_confirmation(&conflicting_text)) {
        return io_err(err);
    }
    let answer = world.read_line();
    if answer.trim() != "yes" {
        return Outcome {
            stdout: String::new(),
            stderr: "not verified; nothing was written\n".to_owned(),
            code: EXIT_FINDINGS,
        };
    }

    // G & H. Acquire a fresh lease, re-check evidence and role, and commit all three registers.
    let committed = match commit_contradicted(
        world,
        &mut journal,
        &ContradictedCommit {
            claim,
            on: args.on,
            role,
            claim_ref: &claim_ref,
            key: &key,
            conflicting_text: &conflicting_text,
            evidence_before: &evidence_before,
            labels,
        },
    ) {
        Ok(plan) => plan,
        Err(out) => return out,
    };

    // I. One-line confirmation.
    contradicted_success_outcome(
        &id,
        args.on,
        role,
        &committed.conflict_id,
        &committed.question_id,
    )
}

/// Inputs to the fresh-lease commit phase of `verify --contradicted`.
struct ContradictedCommit<'a> {
    claim: &'a str,
    on: CivilDate,
    role: Role,
    claim_ref: &'a RecordRef,
    key: &'a OperationKey,
    conflicting_text: &'a str,
    evidence_before: &'a Sha256,
    labels: LabelSet,
}

/// Operation key for `verify --contradicted` on one claim.
fn contradicted_operation_key(claim_ref: &RecordRef) -> Result<OperationKey, Outcome> {
    let claim_str = claim_ref.to_string();
    let subject = request_sha256(&[
        ("verb", b"verify"),
        ("mode", b"contradicted"),
        ("store", StoreId::Corpus.as_str().as_bytes()),
        ("claim", claim_str.as_bytes()),
    ])
    .map_err(|e| usage_err(e.to_string()))?;
    let verb = Verb::parse("verify").map_err(|e| usage_err(e.to_string()))?;
    Ok(OperationKey::new(verb, subject))
}

/// Normalized request hash identifying a contradicted verification request.
fn contradicted_request_hash(
    claim_ref: &RecordRef,
    role: Role,
    on: CivilDate,
    conflicting_text: &str,
    evidence: &Sha256,
    confirmation: &Sha256,
) -> Result<Sha256, Outcome> {
    let claim_str = claim_ref.to_string();
    let on_str = on.to_string();
    let entries: [(&str, &[u8]); 9] = [
        ("verb", b"verify"),
        ("store", b"corpus"),
        ("claim", claim_str.as_bytes()),
        ("status", CONTRADICTED_STATUS.as_bytes()),
        ("role", role.as_str().as_bytes()),
        ("on", on_str.as_bytes()),
        ("conflicting_text", conflicting_text.as_bytes()),
        ("evidence_sha256", evidence.as_str().as_bytes()),
        ("confirmation_sha256", confirmation.as_str().as_bytes()),
    ];
    request_sha256(&entries).map_err(|e| usage_err(e.to_string()))
}

/// Screen supplied conflicting text against Corpus marking rules and Git admission controls.
fn admit_contradicted_text(
    world: &dyn World,
    journal: &Journal<'_>,
    text: &str,
) -> Result<LabelSet, Outcome> {
    let policy = Policy::floor(FloorKind::for_machine(world.has_company_store()));
    let path_sha = Sha256::digest(CONFLICTS_PATH.as_bytes());
    let text_sha = Sha256::digest(text.as_bytes());
    let refused = |refusal: &fieldbook_core::labels::Refusal| -> Outcome {
        let about = RefuseAbout {
            sha256: Some(text_sha.clone()),
            name_sha256: Some(path_sha.clone()),
            labels: Some(refusal.labels.clone()),
            dest: None,
            system: None,
            stream: None,
        };
        let reason = add_refuse_reason(refusal.code);
        if let Err(err) = journal.refuse(Some("verify"), refusal.code, reason, &about) {
            return journal_err(&err);
        }
        Outcome {
            stdout: String::new(),
            stderr: format!(
                "{CONFLICTS_PATH}:1:1: error[{}]: store `{}` refused labels `{}` ({reason})\n",
                refusal.code.id(),
                StoreId::Corpus,
                refusal.labels.to_cell(),
            ),
            code: EXIT_FINDINGS,
        }
    };

    let context = label_context(world, true).map_err(|r| refused(&r))?;
    let found = labels::for_text(text, &policy.marking_rules(), &context);
    labels::admit(&found, &StoreRule::corpus()).map_err(|r| refused(&r))?;
    let git = crate::io::root::git_context(world, world.tree_root()).map_err(io_err)?;
    labels::git_guard(&found, git).map_err(|r| refused(&r))?;
    Ok(found)
}

/// Extract the recorded `(ConflictId, QuestionId)` pair from a pending operation's `allocated`
/// record references (order-independent).
fn extract_allocated_ids(allocated: &[RecordRef]) -> Result<(ConflictId, QuestionId), Outcome> {
    let mut conflict = None;
    let mut question = None;
    for rec in allocated {
        let raw = rec.id().as_str();
        if let Ok(xc) = ConflictId::parse(raw) {
            conflict = Some(xc);
        } else if let Ok(q) = QuestionId::parse(raw) {
            question = Some(q);
        }
    }
    match (conflict, question) {
        (Some(xc), Some(q)) => Ok((xc, q)),
        _ => Err(Outcome {
            stdout: String::new(),
            stderr: "pending write error: interrupted contradicted verify is missing allocated conflict or question id\n"
                .to_owned(),
            code: EXIT_IO,
        }),
    }
}

/// Build the 3-register [`WriteSet`] (`claims.csv`, `conflicts.csv`, `questions.csv`) and the
/// normalized allocated record references (`[XC-nn, Q-nnn]`).
fn make_contradicted_writes(
    plan: &ContradictedPlan,
    claim_ref: &RecordRef,
    labels: LabelSet,
) -> Result<(WriteSet, Vec<RecordRef>), Outcome> {
    let conflict_id = Id::parse(plan.conflict_id.as_str()).map_err(|e| usage_err(e.to_string()))?;
    let question_id = Id::parse(plan.question_id.as_str()).map_err(|e| usage_err(e.to_string()))?;
    let conflict_ref = RecordRef::new(StoreId::Corpus, conflict_id);
    let question_ref = RecordRef::new(StoreId::Corpus, question_id);
    let allocated = normalize_affected(&[conflict_ref.clone(), question_ref.clone()]);
    let affected = normalize_affected(&[claim_ref.clone(), conflict_ref, question_ref]);
    let writes = WriteSet {
        labels,
        files: vec![
            WriteFile::new(
                CLAIMS_PATH.to_owned(),
                Sha256::digest(&plan.claims_bytes).as_str(),
            ),
            WriteFile::new(
                CONFLICTS_PATH.to_owned(),
                Sha256::digest(&plan.conflicts_bytes).as_str(),
            ),
            WriteFile::new(
                QUESTIONS_PATH.to_owned(),
                Sha256::digest(&plan.questions_bytes).as_str(),
            ),
        ],
        affected,
    };
    Ok((writes, allocated))
}

/// Step D & E for `verify --contradicted`: inspect pending writes under a short lease, complete
/// recovery immediately if all three target files are already in after-state on disk (or fail
/// closed via `journal.recover` if `claims.csv` already reflects the write or a register is
/// corrupted to a third hash), otherwise check claim eligibility and release the lease before
/// prompting.
#[expect(
    clippy::too_many_arguments,
    reason = "matches inspect_pending signature plus claim_ref for after-state request recomputation"
)]
fn inspect_contradicted_pending(
    world: &dyn World,
    journal: &mut Journal<'_>,
    claim: &str,
    on: CivilDate,
    role: Role,
    id: &Id,
    claim_ref: &RecordRef,
    key: &OperationKey,
) -> Result<(Shown, Sha256), Outcome> {
    let lease = world.write_lease().map_err(io_err)?;
    let tree = world.read_tree_under(&lease).map_err(io_err)?;
    let (model, _) = check::load(&Host::new(tree.clone(), on), &check::Options::new(false));

    let pending = journal.pending_key(&lease).map_err(|e| journal_err(&e))?;
    match pending {
        None => {}
        Some(found) if &found.key != key => {
            return Err(Outcome {
                stdout: String::new(),
                stderr: "another write is pending in the state folder; finish it with its own command first\n"
                    .to_owned(),
                code: EXIT_FINDINGS,
            });
        }
        Some(found) => {
            if let Some(op) = journal
                .pending_intent(&lease, key, found.request_sha256.clone())
                .map_err(|e| journal_err(&e))?
            {
                if op.intent.planned_on != on {
                    return Err(Outcome {
                        stdout: String::new(),
                        stderr: "an interrupted verify of this claim is pending with a different request (date, role or evidence changed); run the same command as before\n"
                            .to_owned(),
                        code: EXIT_FINDINGS,
                    });
                }
                let is_after_state = !op.writes.files.is_empty()
                    && op.writes.files.iter().all(|file| {
                        tree.get_bytes(&file.path)
                            .is_some_and(|b| Sha256::digest(b).as_str() == file.sha256.as_str())
                    });
                if is_after_state {
                    let (xc_id, q_id) = extract_allocated_ids(&op.intent.allocated)?;
                    let expected_role = match role {
                        Role::Owner => Some(VerifiedByRole::Owner),
                        Role::Lead => Some(VerifiedByRole::Lead),
                        Role::Agent => None,
                    };
                    let claim_matches = model.claims().iter().any(|c| {
                        c.value.claim_id.as_str() == claim
                            && c.value.verification == Verification::Contradicted
                            && c.value.verified_on == Some(on)
                            && c.value.verified_by_role == expected_role
                            && c.value.conflict_id.as_ref() == Some(&xc_id)
                    });
                    let conflicting_text = model
                        .conflicts()
                        .iter()
                        .find(|x| x.value.conflict_id == xc_id)
                        .and_then(|x| x.value.positions.get(1))
                        .map(String::as_str);
                    let mismatched_request = || {
                        Outcome {
                        stdout: String::new(),
                        stderr: "an interrupted verify of this claim is pending with a different request (date, role or evidence changed); run the same command as before\n"
                            .to_owned(),
                        code: EXIT_FINDINGS,
                    }
                    };
                    let Some(conflicting_text) = conflicting_text else {
                        return Err(mismatched_request());
                    };
                    if !claim_matches {
                        return Err(mismatched_request());
                    }
                    let after_shown =
                        fieldbook_core::verify::shown(&model, claim, on).map_err(findings_err)?;
                    let after_evidence =
                        fieldbook_core::verify::contradicted_evidence_sha256(&model, claim)
                            .map_err(findings_err)?;
                    let recomputed_request = contradicted_request_hash(
                        claim_ref,
                        role,
                        on,
                        conflicting_text,
                        &after_evidence,
                        &after_shown.contradicted_confirmation_sha256(conflicting_text),
                    )?;
                    if recomputed_request != found.request_sha256 {
                        return Err(mismatched_request());
                    }
                    let recovery = journal
                        .recover(&lease, key, recomputed_request, &op.writes)
                        .map_err(|e| journal_err(&e))?;
                    match recovery {
                        Recovery::Completed { .. } => {
                            return Err(contradicted_success_outcome(id, on, role, &xc_id, &q_id));
                        }
                        Recovery::Resume { audited, .. } => {
                            for file in &op.writes.files {
                                if let Some(bytes) = tree.get_bytes(&file.path) {
                                    world
                                        .write_file(
                                            &audited,
                                            &world.tree_root().join(&file.path),
                                            bytes,
                                        )
                                        .map_err(io_err)?;
                                }
                            }
                            journal
                                .end(audited, Word::new_static("ok"))
                                .map_err(|e| journal_err(&e))?;
                            return Err(contradicted_success_outcome(id, on, role, &xc_id, &q_id));
                        }
                        Recovery::None => {}
                    }
                } else {
                    // If claims.csv already reached its after-state, the claim is already marked
                    // contradicted on disk, or any target register is unreadable while pending,
                    // delegate immediately to `journal.recover` so third-hash corruption reports
                    // exit-3 `InvalidPending` instead of trapping pending.toml behind exit-1.
                    let claims_at_after = op.writes.files.iter().any(|file| {
                        file.path == CLAIMS_PATH
                            && tree
                                .get_bytes(CLAIMS_PATH)
                                .is_some_and(|b| Sha256::digest(b).as_str() == file.sha256.as_str())
                    });
                    let registers_broken = model.register(Register::Claims).is_none()
                        || model.register(Register::Conflicts).is_none()
                        || model.register(Register::Questions).is_none();
                    let claim_already_contradicted = model.claims().iter().any(|c| {
                        c.value.claim_id.as_str() == claim
                            && c.value.verification == Verification::Contradicted
                    });
                    if claims_at_after || registers_broken || claim_already_contradicted {
                        match journal
                            .recover(&lease, key, found.request_sha256, &op.writes)
                            .map_err(|e| journal_err(&e))?
                        {
                            Recovery::None => {}
                            Recovery::Completed { .. } | Recovery::Resume { .. } => {
                                return Err(Outcome {
                                    stdout: String::new(),
                                    stderr: "pending write error: claims.csv is already updated while another pending register is not in after-state; restore the pending registers before retrying\n"
                                        .to_owned(),
                                    code: EXIT_IO,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let (shown, _) = fieldbook_core::verify::eligible_contradicted(&model, claim, on, role)
        .map_err(findings_err)?;
    let evidence = fieldbook_core::verify::contradicted_evidence_sha256(&model, claim)
        .map_err(findings_err)?;

    drop(lease);
    Ok((shown, evidence))
}

/// Steps G & H for `verify --contradicted`: acquire a fresh lease, re-verify eligibility and
/// evidence, plan (or replan recorded allocated ids on recovery), and commit all three registers.
fn commit_contradicted(
    world: &dyn World,
    journal: &mut Journal<'_>,
    req: &ContradictedCommit<'_>,
) -> Result<ContradictedPlan, Outcome> {
    let changed = || Outcome {
        stdout: String::new(),
        stderr: "claim changed; run verify again\n".to_owned(),
        code: EXIT_FINDINGS,
    };

    let lease = world.write_lease().map_err(io_err)?;
    let fresh_tree = world.read_tree_under(&lease).map_err(io_err)?;
    let (fresh_role, _) =
        crate::io::state::read_role_and_baseline(world.state_dir()).map_err(|e| journal_err(&e))?;
    if fresh_role != req.role {
        return Err(changed());
    }

    let (fresh_model, _) = check::load(
        &Host::new(fresh_tree.clone(), req.on),
        &check::Options::new(false),
    );
    let Ok((fresh_shown, _)) =
        fieldbook_core::verify::eligible_contradicted(&fresh_model, req.claim, req.on, fresh_role)
    else {
        return Err(changed());
    };
    let Ok(fresh_evidence) =
        fieldbook_core::verify::contradicted_evidence_sha256(&fresh_model, req.claim)
    else {
        return Err(changed());
    };
    if fresh_evidence != *req.evidence_before {
        return Err(changed());
    }

    let fresh_request = contradicted_request_hash(
        req.claim_ref,
        fresh_role,
        req.on,
        req.conflicting_text,
        &fresh_evidence,
        &fresh_shown.contradicted_confirmation_sha256(req.conflicting_text),
    )?;

    let pending = journal.pending_key(&lease).map_err(|e| journal_err(&e))?;
    let recorded_ids = match pending {
        None => None,
        Some(found) if &found.key != req.key => {
            return Err(Outcome {
                stdout: String::new(),
                stderr: "another write is pending in the state folder; finish it with its own command first\n"
                    .to_owned(),
                code: EXIT_FINDINGS,
            });
        }
        Some(found) if found.request_sha256 != fresh_request => {
            return Err(Outcome {
                stdout: String::new(),
                stderr: "an interrupted verify of this claim is pending with a different request (date, role or evidence changed); run the same command as before\n"
                    .to_owned(),
                code: EXIT_FINDINGS,
            });
        }
        Some(_) => {
            let op = journal
                .pending_intent(&lease, req.key, fresh_request.clone())
                .map_err(|e| journal_err(&e))?;
            match op {
                Some(op) => Some(extract_allocated_ids(&op.intent.allocated)?),
                None => None,
            }
        }
    };

    let fresh_plan = match &recorded_ids {
        Some((xc_id, q_id)) => fieldbook_core::verify::replan_contradicted(
            &fresh_model,
            req.claim,
            req.on,
            fresh_role,
            req.conflicting_text,
            xc_id,
            q_id,
        )
        .map_err(findings_err)?,
        None => fieldbook_core::verify::plan_contradicted(
            &fresh_model,
            req.claim,
            req.on,
            fresh_role,
            req.conflicting_text,
        )
        .map_err(findings_err)?,
    };

    let (writes, allocated) =
        make_contradicted_writes(&fresh_plan, req.claim_ref, req.labels.clone())?;
    let intent = OperationIntent {
        schema: 1,
        key: req.key.clone(),
        request_sha256: fresh_request.clone(),
        allocated,
        allocated_store_uid: None,
        planned_on: req.on,
    };

    let mut need_begin = true;
    if recorded_ids.is_some() {
        let recovery = journal
            .recover(&lease, req.key, fresh_request, &writes)
            .map_err(|e| journal_err(&e))?;
        match recovery {
            Recovery::Completed { .. } => {
                need_begin = false;
            }
            Recovery::Resume { audited, .. } => {
                write_contradicted_files(world, &audited, &fresh_plan)?;
                journal
                    .end(audited, Word::new_static("ok"))
                    .map_err(|e| journal_err(&e))?;
                need_begin = false;
            }
            Recovery::None => {}
        }
    }

    if need_begin {
        let (Some(live_claims), Some(live_conflicts), Some(live_questions)) = (
            fresh_tree.get_bytes(CLAIMS_PATH),
            fresh_tree.get_bytes(CONFLICTS_PATH),
            fresh_tree.get_bytes(QUESTIONS_PATH),
        ) else {
            return Err(findings_err(Refusal::MissingRegister));
        };
        let audited = journal
            .begin_expecting(
                &lease,
                &intent,
                &writes,
                &[
                    (CLAIMS_PATH, Some(Sha256::digest(live_claims))),
                    (CONFLICTS_PATH, Some(Sha256::digest(live_conflicts))),
                    (QUESTIONS_PATH, Some(Sha256::digest(live_questions))),
                ],
            )
            .map_err(|e| journal_err(&e))?;
        write_contradicted_files(world, &audited, &fresh_plan)?;
        journal
            .end(audited, Word::new_static("ok"))
            .map_err(|e| journal_err(&e))?;
    }

    Ok(fresh_plan)
}

/// Write `questions.csv`, `conflicts.csv`, and `claims.csv` in reference-safe order under
/// `audited`.
fn write_contradicted_files(
    world: &dyn World,
    audited: &crate::Audited,
    plan: &ContradictedPlan,
) -> Result<(), Outcome> {
    let root = world.tree_root();
    world
        .write_file(audited, &root.join(QUESTIONS_PATH), &plan.questions_bytes)
        .map_err(io_err)?;
    world
        .write_file(audited, &root.join(CONFLICTS_PATH), &plan.conflicts_bytes)
        .map_err(io_err)?;
    world
        .write_file(audited, &root.join(CLAIMS_PATH), &plan.claims_bytes)
        .map_err(io_err)?;
    Ok(())
}

/// One-line confirmation printed after recording a contradicted claim.
fn contradicted_success_outcome(
    id: &Id,
    on: CivilDate,
    role: Role,
    conflict_id: &ConflictId,
    question_id: &QuestionId,
) -> Outcome {
    Outcome {
        stdout: format!(
            "contradicted {id} on {on} ({}) -> {conflict_id} ({question_id})\n",
            role.as_str()
        ),
        stderr: String::new(),
        code: EXIT_OK,
    }
}

/// Format an error finding for standard error with exit code 1.
pub(crate) fn findings_err(err: impl std::fmt::Display) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{err}\n"),
        code: EXIT_FINDINGS,
    }
}

/// Format a usage error for standard error with exit code 2.
pub(crate) fn usage_err(err: impl std::fmt::Display) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{err}\n"),
        code: EXIT_USAGE,
    }
}

/// Map a [`JournalError`] to its exit code and message.
pub(crate) fn journal_err(err: &JournalError) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{err}\n"),
        code: err.exit_code(),
    }
}

/// Map an environmental [`WorldError`] to exit code 3.
#[expect(
    clippy::needless_pass_by_value,
    reason = "Result::map_err passes the owned WorldError"
)]
pub(crate) fn io_err(err: WorldError) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{err}\n"),
        code: EXIT_IO,
    }
}
