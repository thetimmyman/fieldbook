# design-claim-review

- **Runs where:** home
- **Schema impact:** none
- **Review:** owner

## Outcome

A revision of `docs/design/` is accepted that specifies the Review index and the review page, on which each source passage sits beside the claims drawn from it and the page prints the one `fieldbook verify` command that records the review, so that the build cards invent no layout, string or command.

## Why

- The need. Every claim in the Corpus is `unchecked`, and the only way to change that is `fieldbook verify <claim-id> --on YYYY-MM-DD`, one claim at a time, at a terminal that does not show the source text. The edition shows each claim's status and offers nothing to do about it, so a reader cannot check the library in the time the owner's review budget allows ([PLAN.md](../plan/PLAN.md#how-codex-uses-this-plan), Owner minutes).
- What stays fixed. A static page writes nothing and the terminal performs every write ([HANDOFF.md](../design/HANDOFF.md) section 0; AD-15 in [ADR 0001](../decisions/0001-foundation.md)); a person certifies a claim and an agent never does ([AGENTS.md](../../AGENTS.md)); NFR-U-01 asks every answer surface to show the excerpt, the citation, the effective date and the last-verified age. The revision therefore puts the reading and the choosing on the page and leaves the recording to one command.
- The build's own match of a quote against the stored text (`fieldbook_core::quote::find`, the FB0308 check) is shown as a fact of its own and is never a verification value.
- This is a revision of the interface lane in a pull request of its own; each revision needs acceptance ([AGENTS.md](../../AGENTS.md#authority)), so the card is `Review: owner`.
- Design: this card is the design. It follows the `openui-design` skill: one study of three candidate layouts, the chosen one implemented in the mockup and checked there by pointer and keyboard, recorded in section 13. It reuses existing tokens and adds three components.

## Scope

- Files: `docs/design/HANDOFF.md`, `docs/design/MAP.md`, `docs/design/README.md`, `docs/design/MANIFEST.txt`, `docs/design/mockup/index.html`, `docs/plan/PLAN.md`.
- Registration lines: none.
- Docs to update: the design files this revision changes; `MANIFEST.txt` is re-hashed; PLAN.md lists this card and the four build cards the revision names.

## Out of scope

- Any Rust, template, CSS or script change: `verify-many`, `verify-contradicted`, `quote-found-fact` and `claim-review-pages` bring the build to this revision.
- The verb's new selectors and its AD-17 row: `verify-many` and `verify-contradicted`, each `Review: owner`.
- Any script budget change under AD-15: `claim-review-pages` asks for it if the page script does not fit.
- Watching sources for a new version: `later-regulatory-watch`.

## Preconditions

- Cards merged: none. The revision is numbered after the current one in `docs/design/README.md`.

## Steps

1. Study three layouts with the pinned toolkit: a review page per library page with each passage beside its claims; calls on the reader page's claim cards; a tick column on the claims register. Record the choice and its reasons in section 13.
2. The mockup: the `#review` and `#review/<page-id>` routes with synthetic passages and claims, the Library sidebar entry, the reader page's link, the narrow and print rules. Tokens only.
3. `HANDOFF.md`: the revision paragraph, the two routes, the three components and their root selectors, the Quote found row of section 7, the fixed template text, the Claim review pages acceptance, the study record.
4. `MAP.md`: the two routes with their build cards. `README.md`: the current revision. `PLAN.md`: this card and the build cards.
5. Check the mockup in a headless browser at a wide and a narrow width, light and dark, by pointer and keyboard. Re-hash `MANIFEST.txt`.

## Acceptance

```sh
(cd docs/design && sha256sum -c MANIFEST.txt)
grep -c 'fieldbook verify --page' docs/design/mockup/index.html
typos docs/design
just check
```

Expected: each file prints `OK` and `sha256sum` exits 0; the `grep` prints a count above 0 and exits 0; `typos` exits 0; `just check` exits 0.

## Negative control

Change one byte of `docs/design/HANDOFF.md` after hashing: `(cd docs/design && sha256sum -c MANIFEST.txt)` must print `HANDOFF.md: FAILED` and exit 1. Then remove the `ReviewBar` row from the Root selectors table: `just check` must fail and name the component. Restore both.

## Rollback

Revert the merge commit. The design has no review page again, and the four build cards have no rows to build from.

## BLOCKED

The review page cannot be specified without a page that writes or stores something: comment `BLOCKED: claim review needs <what>` and push nothing. A value no token covers: use the nearest token and say so in the pull request.
