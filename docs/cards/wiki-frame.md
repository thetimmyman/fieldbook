# wiki-frame

- **Runs where:** home, CI Linux
- **Schema impact:** none
- **Review:** auto

## Outcome

Every page is drawn in the wiki frame: a sidebar of the areas with counts that opens the current area, a top bar of search, Ask and theme, a crumbs row, and no tabs, build chip, banner or foot on a public edition. Below 860px the sidebar is a drawer made of a checkbox, a label and a scrim, with no script. The search field is a GET form to `search.html` with the field `q`, and the palette still opens on Ctrl K.

## Why

- Design revision 29 replaces the six-tab frame with the wiki structure; `wiki-css` holds the rules and this card puts the markup under them.
- Design: the [MAP](../design/MAP.md#routes-and-components) rows for the frame and the [HANDOFF](../design/HANDOFF.md) section 5 roots `.wk`, `.wk-side`, `.wk-top`, `.wk-find`, `.wk-btn`, `.wk-crumbs`. Token groups: none added.

## Scope

- Files: `crates/fieldbook-render/templates/base.html`, `crates/fieldbook-render/templates/frame/sidebar.html`, `crates/fieldbook-render/templates/frame/topbar.html`, `crates/fieldbook-render/templates/frame/crumbs.html`, `crates/fieldbook-render/src/nav.rs`, `crates/fieldbook-render/src/frame.rs`, `crates/fieldbook-render/tests/frame.rs`, `crates/fieldbook-render/tests/palette.rs`, `crates/fieldbook-render/tests/about.rs`, `crates/fieldbook-render/tests/home.rs`, `crates/fieldbook-render/tests/site.rs`, `crates/fieldbook-render/tests/views.rs`, `crates/fieldbook/tests/build.rs`, `crates/fieldbook/tests/leak_outputs.rs`, `crates/fieldbook-render/tests/snapshots/`, `CHANGELOG.md`.
- Registration lines: the tests above that asserted the removed tabs, build-date link, build status banner or `data-section` markup are rewritten or removed, and the snapshots are regenerated.
- Docs to update: `CHANGELOG.md` (`- Changed: every page uses the wiki frame, a sidebar of the areas and a top bar of search, Ask and theme.`).

## Out of scope

- The page bodies of home, area and article, and the Day chip's new place (later cards).

## Preconditions

- Cards merged: `wiki-css`.

## Steps

1. Add the wiki model to `Navigation` (`WikiNav`, `AreaNav`, `SubareaNav`, `subarea_label`).
2. Replace `base.html`, the sidebar, the top bar and the crumbs; render them from `frame.rs`.
3. Rewrite `tests/frame.rs` for the new frame and fix the tests that read the old markup.
4. Regenerate the frame snapshots.

## Acceptance

```sh
just check
```

Expected: exit code 0, and the frame snapshots show the sidebar and top bar.

## Negative control

Put a `<nav>` of section tabs back into `topbar.html`; `top_bar_is_search_ask_and_theme_with_no_tabs` must fail.

## Rollback

Revert the merge. Nothing else is left behind.

## BLOCKED

If `wiki-css` is not merged, stop and leave `BLOCKED: wiki-css` on the work item.
