//! `fieldbook verify` over several claims: claim ids, `--page` and `--except`.
//!
//! **Responsibility.** Records that the owner (or lead) verified every selected claim, after
//! one confirmation that lists them, as one audited rewrite of `claims.csv` whose affected
//! records name each claim.
//!
//! **Fixed order.** The order of [`crate::verify`]: refuse a non-terminal, then an agent role;
//! under a short lease finish an interrupted verify that already reached the disk, resolve the
//! selection and plan; prompt holding no lease; then, under a fresh lease, re-read, require the
//! same selection and evidence, and commit.

use fieldbook_core::CivilDate;
use fieldbook_core::audit::{
    Id, OperationIntent, OperationKey, RecordRef, Role, Sha256, StoreId, Verb, Via, Word,
    WriteFile, WriteSet, normalize_affected, request_sha256,
};
use fieldbook_core::check::{self, Host, Model};
use fieldbook_core::labels::LabelSet;
use fieldbook_core::verify::{STATUS, role_message, terminal_message};
use fieldbook_core::verify_many::{self, ManyPlan, ManyRefusal, Selection};

use crate::cli::{EXIT_FINDINGS, EXIT_OK, EXIT_USAGE, VerifyArgs};
use crate::io::{Journal, Recovery};
use crate::verify::{findings_err, io_err, journal_err, usage_err};
use crate::{Outcome, World};

/// Message when the selection or its evidence changed while the person was asked.
const CHANGED: &str = "claims changed; run verify again\n";

/// Run `fieldbook verify` for a selection of several claims.
#[must_use]
pub fn run(args: &VerifyArgs, world: &dyn World) -> Outcome {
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

    let selection = Selection {
        claims: args.claims.clone(),
        pages: args.pages.clone(),
        except: args.except.clone(),
    };

    // C to E. Pending inspection, selection and plan under a short lease.
    let planned = match inspect_and_plan(world, &mut journal, &selection, args.on, role) {
        Ok(p) => p,
        Err(outcome) => return outcome,
    };

    // F. One prompt that lists every claim, holding no lease or journal lock.
    if let Err(err) = world.prompt(&format!(
        "{}{}",
        planned.plan.summary(),
        planned.plan.question()
    )) {
        return io_err(err);
    }
    if world.read_line().trim() != "yes" {
        return Outcome {
            stdout: String::new(),
            stderr: "not verified; nothing was written\n".to_owned(),
            code: EXIT_FINDINGS,
        };
    }

    // G & H. Commit under a fresh lease.
    if let Err(out) = commit(world, &mut journal, &selection, args.on, role, &planned) {
        return out;
    }

    // I. One line per claim, in the single-claim form.
    success(&planned.plan.ids(), args.on, role)
}

/// A plan with the identity of its operation.
struct Planned {
    /// The planned rewrite and what the person is shown.
    plan: ManyPlan,
    /// The claims as store records, in selection order.
    refs: Vec<RecordRef>,
    /// The operation key of this selection.
    key: OperationKey,
}

/// The claims as Corpus record references.
fn refs_of(ids: &[&str]) -> Result<Vec<RecordRef>, Outcome> {
    ids.iter()
        .map(|id| {
            Id::parse(id)
                .map(|parsed| RecordRef::new(StoreId::Corpus, parsed))
                .map_err(|_| findings_err(format!("no claim `{id}` in claims.csv")))
        })
        .collect()
}

/// The operation key for verifying this list of claims.
fn operation_key(refs: &[RecordRef]) -> Result<OperationKey, Outcome> {
    let joined = joined(refs);
    let subject = request_sha256(&[
        ("verb", b"verify"),
        ("store", StoreId::Corpus.as_str().as_bytes()),
        ("claims", joined.as_bytes()),
    ])
    .map_err(|e| usage_err(e.to_string()))?;
    Ok(OperationKey::new(verify_verb()?, subject))
}

/// The verb word of this command.
fn verify_verb() -> Result<Verb, Outcome> {
    Verb::parse("verify").map_err(|e| usage_err(e.to_string()))
}

/// The record references, one per line.
fn joined(refs: &[RecordRef]) -> String {
    let mut out = String::new();
    for record in refs {
        out.push_str(&record.to_string());
        out.push('\n');
    }
    out
}

/// Normalized request hash identifying this verification request.
fn request_hash(
    refs: &[RecordRef],
    role: Role,
    on: CivilDate,
    plan: &ManyPlan,
) -> Result<Sha256, Outcome> {
    let joined = joined(refs);
    let on_str = on.to_string();
    let confirmation = plan.confirmation_sha256();
    let entries: [(&str, &[u8]); 8] = [
        ("verb", b"verify"),
        ("store", b"corpus"),
        ("claims", joined.as_bytes()),
        ("status", STATUS.as_bytes()),
        ("role", role.as_str().as_bytes()),
        ("on", on_str.as_bytes()),
        ("evidence_sha256", plan.evidence_sha256.as_str().as_bytes()),
        ("confirmation_sha256", confirmation.as_str().as_bytes()),
    ];
    request_sha256(&entries).map_err(|e| usage_err(e.to_string()))
}

/// The write set: the rewritten register and every claim it affects.
fn make_writes(plan: &ManyPlan, refs: &[RecordRef]) -> WriteSet {
    WriteSet {
        labels: LabelSet::public(),
        files: vec![WriteFile::new(
            plan.path.clone(),
            Sha256::digest(&plan.bytes).as_str(),
        )],
        affected: normalize_affected(refs),
    }
}

/// Load the model the planner reads, under the given tree.
fn load(tree: &check::Tree, on: CivilDate) -> Model {
    check::load(&Host::new(tree.clone(), on), &check::Options::new(false)).0
}

/// Map a planner refusal to exit code 2 for a malformed selection and 1 otherwise.
fn refusal(err: &ManyRefusal) -> Outcome {
    match err {
        ManyRefusal::Empty | ManyRefusal::ExceptWithoutPage => usage_err(err),
        _ => findings_err(err),
    }
}

/// Steps C to E: finish an interrupted verify that reached the disk, then resolve and plan.
fn inspect_and_plan(
    world: &dyn World,
    journal: &mut Journal<'_>,
    selection: &Selection,
    on: CivilDate,
    role: Role,
) -> Result<Planned, Outcome> {
    let lease = world.write_lease().map_err(io_err)?;
    let tree = world.read_tree_under(&lease).map_err(io_err)?;
    let pending = journal.pending_key(&lease).map_err(|e| journal_err(&e))?;

    // An interrupted verify whose bytes are on disk is finished first: its claims are no
    // longer unchecked, so the same `--page` command could not name them again.
    if let Some(found) = &pending
        && found.key.verb == verify_verb()?
        && let Some(op) = journal
            .pending_intent(&lease, &found.key, found.request_sha256.clone())
            .map_err(|e| journal_err(&e))?
    {
        let on_disk = !op.writes.files.is_empty()
            && op.writes.files.iter().all(|file| {
                tree.get_bytes(&file.path)
                    .is_some_and(|b| Sha256::digest(b).as_str() == file.sha256.as_str())
            });
        if on_disk {
            let recovery = journal
                .recover(&lease, &found.key, found.request_sha256.clone(), &op.writes)
                .map_err(|e| journal_err(&e))?;
            match recovery {
                Recovery::Completed { .. } => return Err(recovered(&op.writes)),
                Recovery::Resume { audited, .. } => {
                    for file in &op.writes.files {
                        let Some(bytes) = tree.get_bytes(&file.path) else {
                            continue;
                        };
                        world
                            .write_file(&audited, &world.tree_root().join(&file.path), bytes)
                            .map_err(io_err)?;
                    }
                    journal
                        .end(audited, Word::new_static("ok"))
                        .map_err(|e| journal_err(&e))?;
                    return Err(recovered(&op.writes));
                }
                Recovery::None => {}
            }
        }
    }

    let model = load(&tree, on);
    let ids = verify_many::resolve(&model, selection).map_err(|e| refusal(&e))?;
    let plan = verify_many::plan(&model, &ids, on, role).map_err(|e| refusal(&e))?;
    let refs = refs_of(&plan.ids())?;
    let key = operation_key(&refs)?;

    if let Some(found) = pending {
        if found.key != key {
            return Err(findings_err(
                "another write is pending in the state folder; finish it with its own command first",
            ));
        }
        if found.request_sha256 != request_hash(&refs, role, on, &plan)? {
            return Err(findings_err(
                "an interrupted verify of these claims is pending with a different request (date, role or evidence changed); run the same command as before",
            ));
        }
    }

    drop(lease);
    Ok(Planned { plan, refs, key })
}

/// Steps G & H: fresh lease, the same selection and evidence, then the audited write.
fn commit(
    world: &dyn World,
    journal: &mut Journal<'_>,
    selection: &Selection,
    on: CivilDate,
    role: Role,
    planned: &Planned,
) -> Result<(), Outcome> {
    let changed = || Outcome {
        stdout: String::new(),
        stderr: CHANGED.to_owned(),
        code: EXIT_FINDINGS,
    };

    let lease = world.write_lease().map_err(io_err)?;
    let tree = world.read_tree_under(&lease).map_err(io_err)?;
    let (fresh_role, _) =
        crate::io::state::read_role_and_baseline(world.state_dir()).map_err(|e| journal_err(&e))?;
    if fresh_role != role {
        return Err(changed());
    }

    let model = load(&tree, on);
    let Ok(ids) = verify_many::resolve(&model, selection) else {
        return Err(changed());
    };
    let Ok(fresh) = verify_many::plan(&model, &ids, on, fresh_role) else {
        return Err(changed());
    };
    if fresh.ids() != planned.plan.ids() || fresh.evidence_sha256 != planned.plan.evidence_sha256 {
        return Err(changed());
    }

    let request = request_hash(&planned.refs, fresh_role, on, &fresh)?;
    let writes = make_writes(&fresh, &planned.refs);
    let intent = OperationIntent {
        schema: 1,
        key: planned.key.clone(),
        request_sha256: request.clone(),
        allocated: Vec::new(),
        allocated_store_uid: None,
        planned_on: on,
    };
    let target = world.tree_root().join(&fresh.path);

    let pending = journal.pending_key(&lease).map_err(|e| journal_err(&e))?;
    if pending
        .as_ref()
        .is_some_and(|found| found.key == planned.key && found.request_sha256 == request)
    {
        match journal
            .recover(&lease, &planned.key, request, &writes)
            .map_err(|e| journal_err(&e))?
        {
            Recovery::Completed { .. } => return Ok(()),
            Recovery::Resume { audited, .. } => {
                world
                    .write_file(&audited, &target, &fresh.bytes)
                    .map_err(io_err)?;
                journal
                    .end(audited, Word::new_static("ok"))
                    .map_err(|e| journal_err(&e))?;
                return Ok(());
            }
            Recovery::None => {}
        }
    }

    let Some(live) = tree.get_bytes(&fresh.path) else {
        return Err(findings_err(
            "claims.csv or sources.csv did not load; run `fieldbook check`",
        ));
    };
    let audited = journal
        .begin_expecting(
            &lease,
            &intent,
            &writes,
            &[(fresh.path.as_str(), Some(Sha256::digest(live)))],
        )
        .map_err(|e| journal_err(&e))?;
    world
        .write_file(&audited, &target, &fresh.bytes)
        .map_err(io_err)?;
    journal
        .end(audited, Word::new_static("ok"))
        .map_err(|e| journal_err(&e))?;
    Ok(())
}

/// One confirmation line per claim, as the single-claim form prints it.
fn success(ids: &[&str], on: CivilDate, role: Role) -> Outcome {
    let mut stdout = String::new();
    for id in ids {
        stdout.push_str(&format!("verified {id} on {on} ({})\n", role.as_str()));
    }
    Outcome {
        stdout,
        stderr: String::new(),
        code: EXIT_OK,
    }
}

/// The outcome after finishing an interrupted verify: its claims, and that nothing else ran.
fn recovered(writes: &WriteSet) -> Outcome {
    let mut stdout = String::new();
    for record in &writes.affected {
        stdout.push_str(&format!("finished the interrupted verify of {record}\n"));
    }
    stdout.push_str("nothing else was written; run the command again for any other claim\n");
    Outcome {
        stdout,
        stderr: String::new(),
        code: EXIT_OK,
    }
}
