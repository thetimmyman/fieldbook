# wiki-article

- **Runs where:** home, CI Linux
- **Schema impact:** none
- **Review:** auto

## Outcome

A page `p/<page-id>.html` reads as a wiki article: a named breadcrumb, the title, the lead (the Purpose part, with no heading), an `At a glance` box (Area, Subarea, Type, As of, Sources, Claims as `N cited`) in a sticky right rail from 1180px and inline under the lead below it, an `On this page` list, numbered citation markers linking to a numbered `References` list, `Related pages`, `What links here` and a closed `Page history`. Area codes and record ids appear only in References and Page history. There is no chip row above the title, no overdue banner, no `Never verified` text and no readiness chip. A brief still prints on one page.

## Why

- Design revision 29 replaces the evidence-card page with the wiki article; `wiki-css` holds the rules and this card puts the markup under them.
- Design: the [MAP](../design/MAP.md#routes-and-components) article rows and the specimen `#wiki/page` in the mockup. Token groups: none added.

## Scope

- Files: `crates/fieldbook-render/templates/page.html`, `crates/fieldbook-render/templates/types/*.html`, `crates/fieldbook-render/templates/parts/`, `crates/fieldbook-render/src/page.rs`, `crates/fieldbook-render/src/types.rs`, `crates/fieldbook-render/src/related.rs`, `crates/fieldbook-render/src/sources_block.rs`, `crates/fieldbook-render/src/inline.rs`, `crates/fieldbook-render/src/day_one.rs`, `crates/fieldbook-render/assets/app.css`, `crates/fieldbook-render/tests/`, `CHANGELOG.md`.
- Registration lines: the tests that asserted the evidence card, the rail lists, the review-by line, the overdue banner or `Never verified` on a page are rewritten, and the snapshots are regenerated.
- Docs to update: `CHANGELOG.md`.

## Out of scope

- The day-one binder's own layout, the page type names table (`wiki-page-type-names`), home and area pages.

## Preconditions

- Cards merged: `wiki-css`, `wiki-frame`.

## Steps

1. Build an `ArticleView` in `page.rs` and the shared `parts/article.html` base template; the page types extend it.
2. Render References from the claim and version rows; render the two page lists.
3. Rewrite the page tests and regenerate the snapshots.

## Acceptance

```sh
just check
```

Expected: exit code 0.

## Negative control

Put `Never verified` or an overdue banner back into the article; `pages_carry_no_warning_chrome_released_or_not` must fail.

## Rollback

Revert the merge. Nothing else is left behind.

## BLOCKED

If `wiki-frame` is not merged, stop and leave `BLOCKED: wiki-frame` on the work item.
