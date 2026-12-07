# wiki-home

- **Runs where:** home, CI Linux
- **Schema impact:** none
- **Review:** auto

## Outcome

The home page is the title, a one-line description, a search form, the Ask box (`id="ask"`) with up to three starter questions, one card per area with its page count, and Start here (the briefs). A part with nothing to show is not drawn: no empty panel and no "not available" line. On an unreleased build one muted colophon line says `unreleased_build`; no released edition shows it.

## Why

- Design revision 29 change 2: the home reads like the front page of a wiki; the Continue working, Ready to reuse and Changes to review panels leave the public home.
- Design: the [MAP](../design/MAP.md#routes-and-components) rows for the home and the [HANDOFF](../design/HANDOFF.md) section 5 roots `.wk-home`, `.wk-hero`, `.wk-big`, `.wk-ask`, `.wk-starters`, `.wk-areas`. Token groups: none added.

## Scope

- Files: `crates/fieldbook-render/templates/index.html`, `crates/fieldbook-render/src/home.rs`, `crates/fieldbook-render/tests/home.rs`, `crates/fieldbook-render/src/nav.rs` (the Ask fallback becomes `index.html#ask`), `crates/fieldbook-render/tests/frame.rs`, `crates/fieldbook-render/tests/decision.rs`, `crates/fieldbook/tests/build.rs`, `crates/fieldbook/tests/leak_outputs.rs`, `crates/fieldbook-render/tests/snapshots/`, `CHANGELOG.md`.
- Registration lines: the tests that read the removed home panels, area tile counts or the decision package link on the home page are rewritten or removed, and the snapshots are regenerated.
- Docs to update: `CHANGELOG.md`.

## Out of scope

- The three-up panels on area pages (`wiki-area`), the search `?q=` reading (`search-query-param`).

## Preconditions

- Cards merged: `wiki-frame`.

## Steps

1. Rebuild `index.html` and `home.rs` around the wiki roots.
2. Point the frame's Ask fallback at `index.html#ask`.
3. Rewrite `tests/home.rs` for the new home and fix the tests that read the old one.
4. Regenerate the snapshots.

## Acceptance

```sh
just check
```

Expected: exit code 0, and the home page has one `id="ask"`.

## Negative control

Put a `<section class="panel">` with "Continue working" back into `index.html`; `home_is_title_search_ask_areas_and_start_here` must fail.

## Rollback

Revert the merge. Nothing else is left behind.

## BLOCKED

If `wiki-frame` is not merged, stop and leave `BLOCKED: wiki-frame` on the work item.
