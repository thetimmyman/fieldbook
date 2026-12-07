# wiki-css

- **Runs where:** home, CI Linux
- **Schema impact:** none
- **Review:** auto

## Outcome

`app.css` carries the rules of the wiki frame (`.wk` through `.wk-cat`) from the `#wiki` specimens of the design mockup, in tokens only, and no longer carries the rules of SectionTabs, SectionSwitch, ContextNav, BuildChip or Unavailable. `app.js` loses the tabs, the section switch, the build chip, the sidebar overlay and the keys button, and is smaller than before. The templates are unchanged, so this card draws nothing new by itself; `wiki-frame` puts the markup under the rules.

## Why

- Design revision 29 replaces the six-tab frame with a persistent sidebar of the 13 areas, a top bar of search, Ask and theme, and a drawer below 860px that needs no script. The look is fixed by the `#wiki` specimens in `docs/design/mockup/index.html`.
- Design: the [MAP](../design/MAP.md#routes-and-components) rows for the frame and the [HANDOFF](../design/HANDOFF.md) section 5 roots `.wk` to `.wk-cat`. Token groups: space, type, radius, border, z-index and colour tokens as they stand; the nearest token stands in for a raw value of the specimens, and no token is added.

## Scope

- Files: `crates/fieldbook-render/assets/app.css`, `crates/fieldbook-render/assets/app.js`, `crates/fieldbook-render/tests/tokens.rs`, `crates/fieldbook-render/tests/about.rs`, `crates/fieldbook-render/tests/frame.rs`, `crates/fieldbook-render/tests/print.rs`, `crates/fieldbook/tests/pages.rs`.
- Registration lines: the tests of `about.rs`, `frame.rs` and `print.rs`, and the desk frame test of `pages.rs`, that read the removed `initBuildAge` and `ROUTE_SECTIONS` code or the `.sidebar` print rule are removed or pointed at `.wk-side`, so the branch stays green.
- Docs to update: none.

## Out of scope

- The markup of the frame, `nav.rs` and `frame.rs` (`wiki-frame`), and the page bodies of home, area and article (later cards).

## Preconditions

- Cards merged: none; this card stacks on the design branch of revision 29.

## Steps

1. Delete the old frame rules and add the `.wk*` rules from the specimens, mapping each raw value to a token.
2. Move the print footer to carry the edition from `data-edition`.
3. Remove the tabs, section switch, build chip, sidebar overlay and keys button from `app.js`; derive the palette root from the search form.
4. Update the tests that read the removed code.

## Acceptance

```sh
cargo nextest run -p fieldbook-render tokens
just check
```

Expected: exit code 0, `12 tests run: 12 passed` for `tokens`, and `app.js` under the FB0605 budget.

## Negative control

Put `padding: 7px` in a `.wk-side` rule; `cargo nextest run -p fieldbook-render tokens` must fail on `token_use_lint`.

## Rollback

Revert the merge. Nothing else is left behind.

## BLOCKED

If a specimen value has no near token, stop and leave `BLOCKED: token for <value>` on the work item.
