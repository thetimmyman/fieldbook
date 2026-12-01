# verify-many

- **Runs where:** home, CI Linux, CI Windows
- **Schema impact:** none
- **Review:** owner

## Outcome

`fieldbook verify` takes several claim ids, or `--page PAGE-ID` (repeatable) with `--except CLAIM-ID...`, lists the selected claims, asks once, and records them in one audited rewrite of `claims.csv` that names each claim.

## Why

- The review page of design revision 28 prints one command for a page ([HANDOFF.md](../design/HANDOFF.md), revision 28 change 4). The verb takes one claim per run today, so that command does not exist.
- The verb's row in [AD-17](../decisions/0001-foundation.md#ad-17-authoring-experience) changes, and the command writes `verification` for consequential claims: the status gate ([AGENTS.md](../../AGENTS.md#authority)). The card is `Review: owner`.
- What does not change: a terminal and the owner or lead role are required, an agent role is refused before any claim is read, the only status written is the one [`fieldbook_core::verify`](../../crates/fieldbook-core/src/verify.rs) writes, each claim passes the single-claim promotion rules, and the single-claim form behaves as before, byte for byte.
- One write, not one per claim: the register is rewritten once and the journal's affected records name every claim, so a page of claims is one recoverable operation ([audit-contract.md](../reference/audit-contract.md)). OperationKey: verb `verify`, store, and the record references of the claims in selection order. Request fields: those, the status, the role, the date, the evidence digest over every claim and the digest of the confirmation text.
- A selection is verified whole or not at all. A page selects only its `unchecked` claims; an exception that no named page selects is refused, so a mistyped exception never verifies the claim it meant to leave out.

## Scope

- Files: `crates/fieldbook-core/src/verify.rs`, `crates/fieldbook-core/src/verify_many.rs`, `crates/fieldbook/src/verify.rs`, `crates/fieldbook/src/verify_many.rs`, `crates/fieldbook/tests/verify_many.rs`, `docs/reference/cli.md`.
- Registration lines: `pub mod verify_many;` in `crates/fieldbook-core/src/lib.rs` and in `crates/fieldbook/src/lib.rs`; the `VerifyArgs` fields in `crates/fieldbook/src/cli.rs`; the `verify` entry of the Day 1 row in `docs/decisions/0001-foundation.md`; one line in `CHANGELOG.md`.
- Docs to update: the AD-17 row, `cli.md` (generated), `CHANGELOG.md`.

## Out of scope

- Recording a contradiction: `verify-contradicted`.
- The page that prints the command, and any new chip string in the Verb map: `claim-review-pages`.
- Any change to who may verify, or to the promotion rules.

## Preconditions

- Cards merged: `design-claim-review` (the revision that names this command).

## Steps

1. `fieldbook_core::verify`: split eligibility from the rewrite (`eligible`, `after_bytes_of`), leaving `plan` and `after_bytes` as they were for one claim.
2. `fieldbook_core::verify_many`: `resolve` a selection to claim ids and `plan` one rewrite with the list the person is shown.
3. `crates/fieldbook/src/verify_many.rs`: the fixed order of the single-claim form. An interrupted verify whose bytes reached the disk is finished before the selection is resolved, because its claims are no longer unchecked.
4. `VerifyArgs`: several claim ids, `--page`, `--except`. One id and no page runs the single-claim form.
5. Tests in `--test verify_many`; the existing `--test verify` stays green unchanged.
6. The AD-17 row, `cargo xtask docs`, `CHANGELOG.md`.

## Acceptance

```sh
cargo nextest run --locked -p fieldbook --test verify_many
cargo nextest run --locked -p fieldbook --test verify
just check
```

Expected: each exits 0; the first runs 10 tests.

## Negative control

In `fieldbook_core::verify_many::resolve`, remove the refusal of an exception that no page selects: `cargo nextest run --locked -p fieldbook --test verify_many` must fail on the test of the stray exception. Restore it.

## Rollback

Revert the merge commit. The verb takes one claim again; claims already verified keep their status, and the journal keeps their events.

## BLOCKED

The single-claim tests need a change to pass: comment `BLOCKED: verify-many changes the single-claim form` and push the branch. The journal cannot hold one operation that affects several records: comment `BLOCKED: verify-many needs <what>`.
