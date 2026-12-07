# design-wiki-structure

- **Runs where:** home
- **Schema impact:** none
- **Review:** owner

## Outcome

A revision of `docs/design/` is accepted that gives the built site the structure of a normal, trustworthy knowledge book: a persistent sidebar of the 13 areas, a top bar of search, Ask and theme, a home that opens on search and Ask, area pages written as wiki categories, and articles with a lead, an At a glance box, contents, numbered citations and a References section. The same revision removes the unreleased and unchecked chrome from every page and lets citations, quoted passages, sources and the as-of date carry the trust. The build cards then follow it with disjoint scopes.

## Why

- The owner approved this direction and the look of a prototype on 2026-12-06: the app must read like a fully trustable reference, with no banner, warning strip or "not yet" line on any page.
- What stays fixed. Claim status belongs to the registers and an agent never changes it ([AGENTS.md](../../AGENTS.md)), so the design invents no "verified" or "checked" label: each record's status stays available in one quiet place, the References entry and the About page, stated plainly. No framework, no npm, no CDN, no web font, no inline script or style, `connect-src 'none'`, works from `file://`, the script budgets and byte-identical builds all hold (HANDOFF section 0, AD-15).
- Requirement text that changes: NFR-U-07 and the frozen string rows named in the revision paragraph. The matching row of ADR 0001 and the hosted-edition notice in ADR 0007 (control HO-07) are the owner's; this card names them and edits neither.
- Design: this card is the design. It follows the `openui-design` skill: one study of the approved prototype against the current six-tab frame, the chosen family written into the mockup as a self-contained specimen family and checked there in a headless browser, recorded in section 13. It reuses the existing tokens and adds three components.

## Scope

- Files: `docs/design/HANDOFF.md`, `docs/design/MAP.md`, `docs/design/README.md`, `docs/design/MANIFEST.txt`, `docs/design/mockup/index.html`, `docs/plan/PLAN.md`.
- Registration lines: none.
- Docs to update: the design files this revision changes; `MANIFEST.txt` is re-hashed; PLAN.md lists this card and the build cards the revision names.

## Out of scope

- Any Rust, template, CSS or script change: the build cards in PLAN.md bring the build to this revision.
- The ADR 0001 NFR-U-07 row, the ADR 0007 and HO-07 wording about the unreleased notice, and the two bullets of `docs/reference/corpus-format.md` that describe the overdue and build-status banners: each is the owner's, and the cards that build the change list them under Docs to update.
- Any script budget change under AD-15: the search card asks if `search.js` does not fit.

## Preconditions

- Cards merged: none. The revision is numbered after revision 28 and is stacked on its pull request.

## Steps

1. Study the prototype against the six-tab frame; record the choice and the reasons in section 13.
2. The mockup: the `#wiki` specimens (home, area, article, Ask, About), the drawer, narrow and print rules. Tokens only.
3. `HANDOFF.md`: the revision paragraph, the frame, home, area, article and trust sections, the requirement and frozen-string changes, the component rows, the build cards, the study and the checks.
4. `MAP.md`, `README.md`, `PLAN.md`; re-hash `MANIFEST.txt`.

## Acceptance

```sh
(cd docs/design && sha256sum -c MANIFEST.txt)
grep -c 'wk-glance' docs/design/mockup/index.html
typos docs/design
```

Expected: each file prints `OK` and `sha256sum` exits 0; the `grep` prints a count above 0; `typos` exits 0.

## Negative control

Change one byte of `docs/design/HANDOFF.md` after hashing: `(cd docs/design && sha256sum -c MANIFEST.txt)` must print `HANDOFF.md: FAILED` and exit 1. Restore it.

## Rollback

Revert the merge commit. The design returns to revision 28 and the build cards have no rows to build from.

## BLOCKED

The trust presentation cannot be specified without a label that certifies a claim: comment `BLOCKED: trust needs <what>` and push nothing.
