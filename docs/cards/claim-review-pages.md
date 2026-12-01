# claim-review-pages

- **Runs where:** home, CI Linux, CI Windows
- **Schema impact:** none
- **Review:** owner

## Outcome

The edition has `review.html` and one `r/<page-id>.html` per page that cites a claim: each cited source passage beside the claims drawn from it, each quote marked, whether the build found the quote, and the one command that records the page.

## Why

- Design revision 28 ([HANDOFF.md](../design/HANDOFF.md)) specifies the review pages; the library shows every claim as unchecked and no page from which a person can check one.
- The card is split at a seam. This card builds the pages without a script: statuses, passages, the whole-page command with the date left for the person to type, and an index of links. The three-way calls, the exception list, the viewer's date and the selection of pages on the index need a page script and an [AD-15](../decisions/0001-foundation.md) budget, and are a later owner-reviewed card.
- A page writes nothing. The command is one row of the Verb map and takes only a page id; the terminal lists the claims and asks once (`verify-many`).
- A long passage shows the text around each found quote, not the whole place: a place of the stored sources can run to tens of thousands of words. A passage up to 2,400 characters is shown whole.
- The text of a held version is never shown, as on its source page. Where no text is held for a place, the page says so and the quote reads "Quote not checked".
- The two new output paths go into the route tables of ADR 0001 and `corpus-format.md` and into the edition allowlist, and the new chip into the Verb map: the card is `Review: owner`.
- `quote_found::of_with` takes an extraction already read, so a build reads each version's record once, not once per claim.

## Scope

- Files: `crates/fieldbook-render/src/review.rs`, `crates/fieldbook-render/tests/review.rs`, `crates/fieldbook-core/src/quote_found.rs`, `crates/fieldbook-render/src/nav.rs`, `crates/fieldbook-render/src/site.rs`, `crates/fieldbook-render/src/page.rs`, `crates/fieldbook-render/src/chip.rs`, `crates/fieldbook-render/templates/parts/meta_row.html`, `crates/fieldbook-render/assets/app.css`, `tests/support/chip_cases.rs`, `crates/fieldbook/tests/chips.rs`, `xtask/src/allowlist.rs`.
- Registration lines: `pub mod review;` in `crates/fieldbook-render/src/lib.rs`; the chip row and its count in `crates/fieldbook-core/src/strings.rs`; the route rows in `docs/decisions/0001-foundation.md` and `docs/reference/corpus-format.md`; the Verb map row in `docs/reference/corpus-format.md`; one line in `CHANGELOG.md`; the two follow-up lines in `docs/plan/PLAN.md`.
- Docs to update: the route tables, the Verb map, `CHANGELOG.md`.

## Out of scope

- A page script, the three-way calls, `--except` and id-list commands, the index selection: the later script card.
- Recording a contradiction: `verify-contradicted`.
- Extracted text for the library's sources and locators that resolve in it.

## Preconditions

- Cards merged: `design-claim-review`, `verify-many`, `quote-found-fact`.

## Steps

1. `quote_found::of_with`.
2. `review.rs`: the review order, passages grouped by cited place, the passage text with marks, the two pages.
3. The chip row, `chip::KEY_VERIFY_PAGE`, the sidebar entry and route, the planned paths and the reader page's link.
4. The allowlist, the styles, the tests, the docs.

## Acceptance

```sh
cargo nextest run --locked -p fieldbook-render --test review
cargo nextest run --locked -p fieldbook-core quote_found::
just check
```

Expected: each exits 0; the first runs 6 tests.

## Negative control

In `review::render_bar`, print the command for a page with no unchecked claim: `cargo nextest run --locked -p fieldbook-render --test review` must fail on the test of the bar. Restore it.

## Rollback

Revert the merge commit. The edition loses the review pages, the sidebar entry and the reader page's link; no register changes.

## BLOCKED

The pages need a script to be usable at all: comment `BLOCKED: claim-review-pages needs an AD-15 budget` and push the branch.
