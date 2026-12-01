# quote-found-fact

- **Runs where:** home, CI Linux, CI Windows
- **Schema impact:** none
- **Review:** auto

## Outcome

The build can state for each claim whether its quote was found in the stored text of the cited place, as a fact a page can show beside the verification chip.

## Why

- Design revision 28 change 3 ([HANDOFF.md](../design/HANDOFF.md)) shows "Quote found", "Quote not found" or "Quote not checked" beside each claim on the review pages. The check already makes this match for `FB0308`; no page can read the result.
- The fact is the build's own observation. It never changes `verification`, and no count of supported claims reads it (HANDOFF section 7).
- "Quote not found" follows the rules of `FB0308`, step for step, so the page and the check agree.

## Scope

- Files: `crates/fieldbook-core/src/quote_found.rs`, `crates/fieldbook-render/src/status_chip.rs`.
- Registration lines: `pub mod quote_found;` in `crates/fieldbook-core/src/lib.rs`.
- Docs to update: none; the design already specifies the chip.

## Out of scope

- The pages that show the chip: `claim-review-pages`.
- Any change to `FB0308` or to the quote matcher.

## Preconditions

- Cards merged: `design-claim-review`.

## Steps

1. `QuoteFound` and `quote_found::of(tree, claim)`, with the rules of `check::quotes::match_claim`.
2. `render_quote_found_chip` in `status_chip`, with the tones and icons of HANDOFF section 7.
3. Tests: found, not found, text not held, no quote; the chip's words, tone and icon.

## Acceptance

```sh
cargo nextest run --locked -p fieldbook-core quote_found::tests
cargo nextest run --locked -p fieldbook-render status_chip::quote_found_tests
just check
```

Expected: each exits 0; the first runs 4 tests and the second 2.

## Negative control

In `quote_found::look_for`, return `Found` where the text is held and the quote is not in it: `cargo nextest run --locked -p fieldbook-core quote_found::tests` must fail. Restore it.

## Rollback

Revert the merge commit. Nothing reads the fact yet.

## BLOCKED

The fact cannot agree with `FB0308` without changing the check: comment `BLOCKED: quote-found-fact needs a change to FB0308`.
