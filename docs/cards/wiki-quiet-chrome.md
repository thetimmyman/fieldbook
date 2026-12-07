# wiki-quiet-chrome

- **Runs where:** home, CI Linux
- **Schema impact:** none
- **Review:** auto

## Outcome

No built page carries warning chrome. The build status banner's counts, the review-overdue banner, the `Unavailable` panel, the "Not built yet" disclosures, the "Never verified" mark and the "not available" lines are gone, and a site lint fails the build if any returns. The Day chip sits in the header of the 90-day plan, and the day-one page carries the start prompt. `unreleased_build` shows only in the print footer, the About page and the home colophon.

## Why

- Design revision 29 (HANDOFF section 13, card 9) removes trust theater: trust is carried by citations, sources and the as-of date.
- Design: the [MAP](../design/MAP.md) rows for the edition line and the DayChip.

## Scope

- Files: `crates/fieldbook-render/src/lint.rs`, `crates/fieldbook-render/tests/site_lints.rs`, `crates/fieldbook-render/templates/parts/unavailable.html`, `crates/fieldbook-render/templates/day-one.html`, `crates/fieldbook-render/src/day_one.rs`, `crates/fieldbook-render/tests/day_n.rs`, `crates/fieldbook-render/assets/day.js`, and the users of the removed pieces: `src/{charts,calc_table,chip,map,meta,nav,page,register,source,area,home}.rs`, `templates/{page,area,index,map,source}.html`, `templates/types/*.html`, `templates/parts/{chart_panel,evidence_card,meta_row,sources_block}.html`, `assets/{app.js,app.css}`, their tests and snapshots, `docs/reference/corpus-format.md`, `CHANGELOG.md`.
- Docs to update: the `FB0604` row of `corpus-format.md`; `CHANGELOG.md`.

## Out of scope

- The page bodies of home, area, article and About (their own cards); this card only removes what would fail the lint.

## Preconditions

- Cards merged: `wiki-frame`.

## Steps

1. Delete `unavailable.html` and every user; leave an object that has not landed out.
2. Remove the overdue banner, the build status counts and "Never verified".
3. Add the removed strings to the site lint; test each.
4. Put the Day chip in the plan header and the start prompt on the day-one page.

## Acceptance

```sh
just check
```

Expected: exit code 0.

## Negative control

Write `Not built yet` into any template; the site lint must fail with `FB0604` (`removed_warning_chrome_is_fb0604`).

## Rollback

Revert the merge. Nothing else is left behind.

## BLOCKED

If `wiki-frame` is not merged, stop and leave `BLOCKED: wiki-frame` on the work item.
