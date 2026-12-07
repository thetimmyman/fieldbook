# wiki-area

- **Runs where:** home, CI Linux
- **Schema impact:** none
- **Review:** auto

## Outcome

An area page is a category page: a lead that says what the area covers and how many pages it holds, a jump box, the Overview articles (the area's `concept` pages) first, then one group per subarea with its first eight pages and the rest folded to titles. Every group has the id `wk-<subarea>` and the sidebar's subarea links carry it. A subarea with no page has no group; the page has no "Not built yet" disclosure and no placeholder. A view page is the same page over its one subarea.

## Why

- Design revision 29 writes area pages as wiki categories; the sidebar frame already links each subarea and waits for the anchors.
- Design: the [MAP](../design/MAP.md#routes-and-components) row for `#wiki/area` and the [HANDOFF](../design/HANDOFF.md) section 13 row for this card. Token groups: none added.

## Scope

- Files: `crates/fieldbook-render/templates/area.html`, `crates/fieldbook-render/src/area.rs`, `crates/fieldbook-render/src/nav.rs`, `crates/fieldbook-render/tests/area.rs`, `crates/fieldbook-render/tests/home.rs`, `crates/fieldbook-render/tests/views.rs`, `crates/fieldbook-render/tests/charts.rs`, `crates/fieldbook/tests/build.rs`, `crates/fieldbook/tests/leak_outputs.rs`, `CHANGELOG.md`.
- Registration lines: the tests that asserted the old workspace sections, the charts, the three-up row or the disclosure on an area or view page are rewritten or removed.
- Docs to update: `CHANGELOG.md` (the area-page line).

## Out of scope

- The home page, the article page and the page-type names (their own cards).

## Preconditions

- Cards merged: `wiki-frame`.

## Steps

1. Replace the area template and `area.rs` with the category page: lead, jump box, Overview group, subarea groups, fold.
2. Point the sidebar's subarea links at `a/<area>.html#wk-<subarea>`.
3. Write `tests/area.rs`; rewrite or remove the tests that read the old sections.

## Acceptance

```sh
just check
```

Expected: exit code 0, and `tests/area.rs` passes.

## Negative control

Make the fold keep nine rows in `SHOWN`; `a_group_shows_eight_rows_and_folds_the_rest_to_titles` must fail.

## Rollback

Revert the merge. Nothing else is left behind.

## BLOCKED

If `wiki-frame` is not merged, stop and leave `BLOCKED: wiki-frame` on the work item.
