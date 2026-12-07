# Plan

This is the execution plan for Fieldbook (AD-21 in [ADR 0001](../decisions/0001-foundation.md#ad-21-codex-execution-plan)). It lists every card in order, and the owner's and the lead's steps. It holds order and phases only: the status of each item is in the owner's tracker, not here.

## How Codex uses this plan

1. Take the first item whose card file exists in [docs/cards/](../cards/) (a finished card's file is deleted; `docs/cards/drafts/` holds cards for phases not yet reached) and whose preconditions have merged, and whose work item in the tracker is not In Progress or Blocked. Skip items marked `(owner)`: they are the owner's. An item marked `(lead)` is drafting work that any agent may take.
2. Read [AGENTS.md](../../AGENTS.md), then the card file. Find the card's work item by its slug and set it In Progress. Work on the branch `card/<slug>`, as an agent author ("Codex (agent)", or a `Co-authored-by` trailer naming the assistant).
3. Follow the card: Steps, Acceptance, Negative control. Keep to its Scope. About 400 to 600 changed lines is normal; split a bigger card at a seam, as [docs/cards/README.md](../cards/README.md#size-and-splitting) says. Close the card as [docs/cards/README.md](../cards/README.md#closing-a-card) says.
4. This file does not change when a card closes. Status is kept in the tracker and nowhere else.

**The tracker.** Work-item status lives in the owner's tracker, not in this repository. Each card is one work item titled by its slug; the slug is the only link. The repository holds no tracker key, item address or status. Find your item by its slug with the tracker command your own agent instructions give. Owner and lead steps are work items too. This file has no status mark.

**Line forms.** An item is `- <slug>: <one line>`. A step for the owner ends `(owner)` and a step for the lead ends `(lead)`; these have no card file. Every slug here is the name of a card file, written or still to be written, or of one that a merged pull request deleted when the card closed. A `later-` slug is the exception: it is a row of the Later table in [AD-24](../decisions/0001-foundation.md#ad-24-what-is-not-built-yet-later), it has no card file until the lead writes one, and Codex skips the line because step 1 needs a card file. The `later-` lines follow the owner's four groups: group 1 (the whole knowledge base) under P6 after `release-1-0-0`, group 2 (pricing, estimating and the rate book) under P7, groups 3 and 4 (estimate at completion and earned value, then the rest) under P8. The cards of P4, P5 and P6 are drafts in `docs/cards/drafts/`; a draft moves to `docs/cards/` by one `git mv` when the phase before it ends. A P4 to P8 line in this file names a draft or is a one-line item with no file.

**Seven items have no deleting commit on `main`.** They are the `LEGACY_MERGED` slugs of the
card lint: `workspace-skeleton`, which was built before card files existed, and six whose pull
requests left no commit that deleted a card file (`hook-environment-isolation`,
`product-first-delivery`, `kb-foundation-guard`, `search-page-view`, `search-index-budget` and
`hosted-edition-adr`). Each counts as merged for every precondition, and the plan lint exempts it.
Its line stays for the record, and nothing waits on it. The list is closed: a card added later is
proved merged by the commit that deleted its file, and is never added to it.

**Recorded card split deviation (`audit-export`).** The `audit-export` card's split rule called for splitting after step 3 when the change passed the 600-line threshold. It merged in one pull request covering both export and offline verification; the follow-up correction hardens commit-time no-replace publication, deterministic partial-pair reconciliation, contiguous coverage for default cursor and freshness, manifest and range verification, sink and target data-root checks, stored line-boundary validation, and independent completeness and CLI no-op controls without adding a separate verifier card.

**Readiness.** A green `just check` shows that the code works; it is not readiness. Authorisation is IT's ([intake artifact 17](../intake/README.md#the-17-artifacts)).

**Merging (D-5).** Codex merges `auto` cards on a green `ci-ok`, including CI and test cards that touch no permissions or secrets. Commits carry the agent author "Codex (agent)". A card marked `Review: owner` waits for the owner. The owner reads the week's merged work in the weekly review; nothing waits for it.

**The three owner gates** (AD-21). The release gate: tags, releases, signing, CI permissions, secrets, the network rows of `deny.toml`, anything under `crates/fieldbook/src/io/net*`, anything in `crates/fieldbook-win`, the label, policy and egress modules of `fieldbook-core` with their leak matrix, and the IT-facing statements in `docs/intake/` and `SECURITY.md`. The status gate: verifying a consequential claim, and accepting a page as `stable`. The format gate: a Corpus format change after the freeze, which needs an accepted ADR 0002 amendment first. A card that touches a gate is `Review: owner`, and so is a card whose Acceptance needs the owner at the laptop; its Why says which. A dependency or a lock refresh is not on the list: it is `auto` with passing committed-lock Cargo/cargo-deny and required exact-source MAX/JEV pin/profile/release-age review, with the dependency row in the same pull request. Security/cooldown and licence exceptions retain owner review. A crate past the 15th direct crate of the AI build needs a card whose Review is `owner`.

**Flow.** Take the first card whose Preconditions have merged. A card's Preconditions name another card only when it uses what that card builds. Cards in flight share no path in their Scope; `docs-checks` fails two cards whose Scope overlaps with no precondition path between them. The shared paths are this file, `CHANGELOG.md`, `crates/fieldbook/src/check/mod.rs` and the other registration files that many cards extend by a line (the list is in [Size and splitting](../cards/README.md#size-and-splitting)): rebase onto `main` before the last commit and keep both sides of a conflict. The lead sets how many cards run at once; start at four and raise it while the queue is deep.

**Cut line and floor.** When time is short, cut from the bottom of this table up; the same table is in [Cut line and floor](../decisions/0001-foundation.md#cut-line-and-floor). Must never moves. Search is Must.

| Priority | Scope |
|---|---|
| Must | `check`; `build` (home, area, page, source version, one generic register template, about, ids, day-one binder); `add` (one file or a folder, with a per-file report); `new`; text extraction; the Day-1 calculation core; deterministic zips; `search` in the CLI and the site, with the regression set; the Edge net-log harness (`edge-harness`); `guard-statuses`; the audit journal; the label, policy and egress core of `fieldbook-core` (`core-labels`, `core-policy`); `backup` and `restore` with the restore drill |
| Could | `verify`, `status`, `fmt`, page context packs, the question log (`ask-log`). They ship by Day 30 if not by Day 1; page context packs go first. `verify`, `status` and `ask-log` are Preconditions of `review-queue`, `model-handoff-ask` and `handoff-context`, so they are built before those cards and not cut |
| `edition-002` | `changes.html` |
| After R2 | P7: pricing, estimating and the indirect rate book. P8: estimate at completion and earned value. They are not on the Day-1 cut line |

**Floor.** If Must is not done by Day −1, `cargo xtask edition-raw --out out/dist` builds `edition-001` with the raw files, `SHA256SUMS`, a clean `check`, the regression result, the written Tier-0 copy steps and the transfer statement, with no site. The site follows in `edition-002`. The floor triggers on the whole Must set, not on search, with one exception: `backup`, `restore` and the restore drill do not trigger it. If they are the only Must items not done, `edition-001` ships on the home gate with the written Tier-0 copy steps in place of Drill 4, and they ship in a `v0.1.x` patch before Day 30. The audit journal is not exempt, because `add` depends on it.

**Day 30 cut order.** If Day 30 is at risk, cut the P4 cards in this order; a cut card moves to P5 unchanged and the Day-30 gate lists it as not built. First `audit-export`, then `stage-command`, then `mcp-server`, then `pipeline-model-adapters`, then `model-adapter-openai` together with `net-stack-spike`. Never cut: `ai-kernel`, `ai-config-and-keys`, `model-gate`, `model-handoff-ask`, `pipeline-ports`, `pipeline-rules-classify`, `pipeline-correlate`, `review-queue`, `ai-drill`, and the Handoff cards already in P4. Cutting the endpoint adapter leaves Handoff only; nothing built earlier depends on a later card. The P5 cards are outside this order, and `index-output-ports` is Could.

The lead may move `build-charts` after P3; edition packaging, release, backup and restore do not depend on charts; the area pages then keep their empty-state lines. At each phase exit the lead measures cards merged per day against the plan and raises concurrency first, merges adjacent cards second, and applies the floor last.

**Reserved ADR numbers.** 0001 and 0002 are taken. 0003: Corpus format v2 (schema 2, the `note` page type, Day 30). 0004: the company boundary (labels, the policy file, egress, stores, sync, ids, records, identity and audit), which holds the R2 shape. 0005: the accepted financial-work foundation. Its work scope, periods, evidence and versioned methods apply before `calc-day1` and `r2-records`; later pricing modules use them. 0006: the edition search index. 0007: the hosted read-only site (`hosted-edition-adr`). A new number is reserved here before its ADR is written.

**Owner minutes.** The weekly budget is upkeep 30 to 60 minutes and review 60 to 120. Each week the owner adds one row to [docs/maintenance.csv](../maintenance.csv); this file holds no weekly line. The log is a measure: the owner reads it, and nothing stops when it runs over.

## Stop and ask

Stop and ask the owner, with a `BLOCKED: <what>` comment on the card's work item, when:

- a Corpus format change is needed after the freeze;
- a change touches a CI permission, a secret, signing, a tag or a release step;
- a negative control stops failing;
- a change adds a network path or a listener;
- anything would bring company, controlled or personal material into the repository (it belongs in company storage, under the data root).

Report and carry on (set the item Blocked, push the branch, take the next card whose Scope is disjoint) when:

- a precondition is missing, or an Acceptance command cannot pass;
- a seed golden case fails: name the case id; never edit a `seed-*` file;
- the lead's committed content fails a check that has landed: name the code and the file;
- ADR 0001 or the reference documents disagree with [docs/design/](../design/), or a card needs a token, string or component the design does not give: report the conflict; do not invent and do not edit `docs/design/`.

Everything else is your call: decide, say why in the pull request, and carry on. The owner clears a block by answering on the work item or in the pull request, or by changing the card.

## F0 Freeze

Exit: see [Phases and exits](../decisions/0001-foundation.md#phases-and-exits), ending Day −9: ADR 0002, ADR 0004 and ADR 0001 accepted and merged, AGENTS.md, PLAN.md and `corpus/ASSISTANT.md` merged, the repository on Pro with its ruleset, hand acquisition started.

- Apply format-changing amendments before accepting ADR 0002 (lead)
- Accept and merge ADR 0002, then ADR 0004, then ADR 0001, by Day −9 (owner)
- Put the repository on GitHub Pro with a ruleset on `main` that requires `ci-ok`, by Day −9 (D-4) (owner)
- Merge AGENTS.md, this plan and `corpus/ASSISTANT.md` by Day −9 (lead)
- Accept each `docs/design/` revision from the UI lane by pull request (owner)
- Create one tracker item per row of the Later table in AD-24, titled by the row's slug; skip a row that already has one (lead)
- Create one tracker item per card in `docs/cards/drafts/`, titled by its slug (lead)
- Acquire public sources without the tool (download, `sha256sum` plus a `sources.csv` row) from F0 until `add-new-and-edition` merges (lead)

## P1 Read

Exit: see [Phases and exits](../decisions/0001-foundation.md#phases-and-exits), ending Day −6: every P1 card in this file merged; `check --strict` clean on the lead's first content; pages render. Content pull requests merge from here.

- public-hosted-runners: restore standard hosted Linux jobs and native Windows checks
- workspace-skeleton: the workspace, the toolchain and tool pins, `just check` and the CI skeleton
- hook-environment-isolation: keep push-hook Git context out of scratch-repository checks
- product-first-delivery: standard-Cargo dependency work order with actual review evidence; complete custom automation deferred
- kb-foundation-guard: exact authority and source-free foundation transitions, since retired with GS-01
- kb-foundation-content: the pinned draft onboarding page, 32 open questions and 51 pending definitions
- core-types-and-strings: standard-library hexadecimal rendering and schema-version lookup
- day1-dependencies: complete catalog/workflow reference facts with source locations, without a policy gate
- day1-dependencies-inputs: workspace/tool/replay configuration and the complete strict input aggregate
- day1-dependencies-checks: strict Cargo metadata shapes, identities and complete declaration/edge facts
- day1-dependencies-checks-2: complete target/profile measurement and raw declaration pin facts
- day1-dependencies-checks-3: complete profile budgets and measurement reports
- day1-dependencies-3: initial crate adoption with committed-lock Cargo/cargo-deny and exact-source MAX/JEV pin/profile/release-age evidence
- core-types-and-strings-2: complete frozen words/chips, `strings::js()`, docs generation and the literal control
- calc-day1: the decimal grammar, `Money`, `Value<T>`, the `Unit` words, the civil and partial date, the period and the duration, and the seeded `Rng` with its one-copy test
- core-ids-and-dates: every identifier form and the `FAMILIES` table, next-id allocation, and the dates of `fieldbook-calc` re-exported
- core-schema-pages: typed `corpus.toml` and page front matter with error positions
- core-csv: read and write the five registers in normal form
- core-schema-registers: typed rows for sources, questions, conflicts and glossary
- core-schema-claims: typed claim rows and the raise-or-not test for statuses
- guard-statuses: the field-level status guard replaces the path rule
- corpus-mini-fixture: the synthetic Corpus every negative control copies
- Write `tests/golden/search/seed-ranked.json`, 10 ranked cases, after `corpus-mini-fixture` merges and before `search-ranking-and-index` (lead)
- check-v0: the diagnostic model and generated `errors.md`
- check-run: `check::run` over a Corpus value, FB0100, the fixed pass list
- check-command: `fieldbook check` with `--strict`, `--today`, `--json` and exit codes
- check-known-bad: one known-bad case per code, and every code accounted for
- check-ci-and-docs: `just check` step 7, the `changes` and `corpus` CI jobs, `ci_ok_needs_every_job`, generated `cli.md`
- docs-checks: card and plan lint, link check, `just new-card`
- check-files: FB0120 to FB0125, files, layout, normal form and paths
- check-registers: FB0200 to FB0203, register files, CSV syntax and keys
- check-register-cells: FB0114, FB0204 to FB0206 and FB0210, cell and cross-column rules
- check-claim-cells: FB0306 and FB0307, locator and quote of consequential claims
- check-register-links: FB0207, FB0208, FB0211 and FB0214, references, supersession, original hashes
- check-promotion: FB0209, FB0213, FB0220 to FB0222 and FB0230, promotion and dates
- check-pages: FB0101 to FB0109, FB0114 and FB0116, front matter
- check-page-links: FB0110 to FB0113, FB0115 and FB0136, page references and links
- check-page-parts: FB0130 to FB0133 and FB0137, the part order and the Change note
- check-page-body: FB0134, FB0135, FB0138 and FB0139, required content and body rules
- check-citations: the citation lexer with the seed goldens, FB0300 to FB0303 and FB0305
- check-citation-rules: FB0117, FB0118, FB0309, FB0310 and FB0320
- check-scans: the marking, identity, claim-language and formula scans, FB0400 to FB0405 and FB0410
- core-labels: the label types and sets, the store rules and admission, the labeller, the placement rules, FB0411, FB0412 and FB0415 (owner review)
- calc-ops: `RoundingPolicy`, exact checked operations, `div_at_stage` and unit conversion
- calc-cases: the Day-1 calculation cases CALC-01 to CALC-04 (see [FM0](../decisions/0001-foundation.md#calculation-core-fm0)), the function table `CALC_FNS`, the run record and `CALC_EPOCH`, FB0500, FB0503 and FB0504
- windows-facts: the Windows system calls in fieldbook-win (known folder, principal, group, interactive logons, place test, writers, not-indexed mark), their wrappers in `io/win.rs`, and the windows CI job (owner review)
- audit-journal: the hash-chained journal and its lock, `audit verify` (with `--repair`) and `audit show` (both with `--json`), the `Audited` token, FB0800 to FB0805
- add-new-and-edition: `fieldbook add`, byte-exact, hashed, idempotent, scanned, journaled
- core-policy: the policy types and the floor, `egress::check` and its `Allowed` token, `LabelledView`, the `Authz` port, the leak matrix, FB0413, FB0807, FB0918 and FB0925 (owner review)
- edition-manifest: shared public selection, fingerprint, checksums, allowlist and ZIP helpers; may merge after check-command and core-labels without renderer work
- build-v0: `fieldbook build`, CSP rung 1, the determinism test, `just site`
- build-tokens: the design tokens in `assets/app.css` with the contrast test
- build-frame: the global frame on every page and `app.js`
- build-site-lints: FB0603 to FB0605 on the built site
- build-page: `p/<page-id>.html` in the frozen part order with Sources from citations
- build-page-types: briefs, the 30/60/90 checklist with its timeline, curriculum stages, MKT pages
- build-registers: the five register pages from one template, and `ids.html`
- build-source-pages: `s/<version-id>.html` and the originals, renderable ones as `.txt`
- build-home-and-areas: `index.html` and the 13 area pages with coverage bars
- build-about: `about.html` and the command chip
- build-charts: inline SVG charts and the calc table, `Unavailable` where data is missing
- build-charts-2: the calc table on calc pages from the case its Fixture line names

### Day-1 content

Each item is its own pull request that the owner reviews. The first four are here; the briefs, the 30/60/90 checklist and the clause cards are in P2, and the regression set is in P3.

- The status vocabularies (generated from the enums), the 13 areas and the 3 views in `corpus.toml` and `corpus/README.md` (lead)
- The glossary: at least 50 terms with aliases (lead)
- Questions Q-001 to Q-032, with the 16 day-one questions flagged (lead)
- The top 15 consequential claims, entered `unchecked` with a fine locator and a quote (lead)

## P2 Print

Exit: see [Phases and exits](../decisions/0001-foundation.md#phases-and-exits), ending Day −3: every P2 card in this file merged; the day-one binder prints; `registers.xlsx` reads back.

- add-folder-mode: `add <dir>` with a per-file report, `--recursive` and `--json`, the last report in `reports/last-add.json`, FB0821
- new-verbs: `fieldbook new page|claim|question|conflict|term`
- edge-harness: the headless Edge harness with net-log and the negative page, `just browser`
- edition-zips: `cargo xtask edition` and `just edition`, the two zips and their files
- release-workflow: `just release` and `release.yml`
- extract-and-locators: `cargo xtask extract`, the `Extractor` port, `extraction.toml` with `[locators]`, FB0212
- quote-match-and-anchors: quote normalisation, FB0304 and FB0308, `s/` locator anchors
- day-one-binder-and-registers-xlsx: `day-one.html` and the print contract
- registers-xlsx: `data/registers.xlsx` with read-back tests, and the CSV copies
- ai-it-story: the IT documents and `SECURITY.md` for the AI build, which is not in the first edition (docs only)
- frame-page-id-hook: the print footer of a reader page shows the bare page id, as the binder footer does, not its route
- binder-calc-case-clause-blocks: binder articles of calc, case and clause-card pages carry the calc table, the Public record and Inference boxes and the clause questions their standalone pages print
- Five briefs, BJ-001, BJ-002, BJ-003, BJ-004 and BJ-006, each one printed page (lead)
- The 30/60/90 checklist in relative days only, and curriculum stages 1 and 2 (lead)
- About 30 clause cards, a stretch (lead)

## P3 Find

Exit: see [Phases and exits](../decisions/0001-foundation.md#phases-and-exits), ending Day −1: every P3 card in this file merged except the Could cards, which follow; the home gate rehearsed.

- Write `corpus/eval/regression.toml`, 20 to 30 questions including negatives, before `search-cli-and-regression` (lead)
- Write `tests/golden/search/seed-tokenize-company.json`, 12 company-shape cases, before `search-core-and-cli` (lead)
- search-core-and-cli: the tokenizer with the seed tokenize goldens
- search-ranking-and-index: pure BM25F integer impacts and the query function; no renderer prerequisite
- search-cli-and-regression: `fieldbook search` and the regression runner, FB0126 to FB0128
- search-page-view: `fieldbook search` lists pages first, above an unchanged ranking; `--units` keeps the flat list
- raw-edition: owner-reviewed raw paired archives and floor drill, independent of renderer and browser work
- search-index-budget: the edition search index holds page and section units only under a 15 MB cap; the budget and the text, not the index
- search-site-index: site serialization of the pure index, after renderer prerequisites
- scale-fixture: `cargo xtask scale`, a synthetic Corpus at 1, 5 and 20 times Day 1 size, and an advisory table
- scheduled-workflow: the weekly `scheduled.yml` with the `lint-controls` and `scale` jobs
- search-js: `search.js` and `search.html`, held to Rust by the goldens
- search-palette: the command palette, search trigger and shortcuts dialog
- hosted-edition-adr: ADR 0007, the hosted read-only site behind sign-on; accepted by the owner-delegated judge and JEV review
- backup-snapshot: `backup`, `backup list` (with `--json`) and `backup verify`, the `[backup]` settings, retention, and the `backup_age` reminder
- restore-and-drill: `restore`, `restore --drill` and Drill 4 in CI on the disposable build-checkout Corpus
- backup-bounded-memory: `backup` holds one file in memory at a time, with a child-process peak-memory test on a 200 MB Corpus
- backup-journal-recording-gaps: `backup` records or reports every journal event, and refuses a missing corpus, an unremovable partial and a snapshot folder that does not match its manifest
- backup-verify-and-label-edges: every snapshot holds the journal so it verifies, and an original takes a source's labels only by its version id
- verify-status-fmt: `fieldbook verify` (Could)
- status-command: `fieldbook status` and `fieldbook status --page`, the desk pages (Could)
- fmt-command: `fieldbook fmt [--check]` (Could)
- page-context-packs: a context pack on each page (Could)
- ask-log: the question log `asked/asked.csv`, written by `search` (Could)
- Verify the 15 consequential claims by Day −2, with `verify` or by hand edit (owner)
- Rehearse the home gate with the lead by Day −1 (owner)

## R1

Exit: see [Gates](../decisions/0001-foundation.md#gates), Day 1: the home gate holds; the owner tags `edition-001` and `v0.1.0`.

- Run the home drill (Drill 1) and the backup drill (Drill 4) and comment "home drill passed" with the commit on its work item (gate item 9) (owner)
- Tag `edition-001` and `v0.1.0`, and print the day-one binder, on Day 1 (owner)
- Send [docs/intake/it-questions.md](../intake/it-questions.md) at the first IT contact (owner)

## Hosted

The edition as a static site behind the owner's login. It needs no phase exit and runs beside the phases; the site holds the public edition only.

- hosted-deploy: the pinned deploy tool, the host configuration and response headers, and `cargo xtask hosted-limits`, the size check
- hosted-gate: `deploy/check-login-gate.sh`, the probe that fails when the hostname answers without the login, with its tests
- hosted-workflow: `hosted.yml`, the deploy workflow in the `hosted` environment, and its workflow controls
- hosted-runbook: the hosted-edition runbook (deploy, verify, roll back, add a reader, rotate the token), its `AGENTS.md` link and the changelog line
- search-ranking-warnings: the regression set judges the page view, and the Corpus content fixes the cases that still miss, so `check` reports no `FB0127` (owner review)
- home-area-placeholders: the home and area placeholders take the design's wording or omission, and the sections the design does not cover are listed for a design revision
- unreleased-status-strip: a strip on every unreleased page saying the build is not an edition and its claims are AI-drafted and unchecked, with counts computed from the claims
- search-palette-design-items: the palette placeholder, the quoted search row, the named shortcuts dialog, the six tokenless values and the role checks left by `search-palette`
- narrow-width-check: `just browser` frames a built page at 375px and fails when it scrolls sideways or a top-bar button is under the control height
- runner-contention: the deploy installs no tool into the runners' shared home folder, and the `corpus` job has room to finish beside another (owner review)

## Reader

The edition as a usable reference for the owner without company data: search that finds the words a reader types, practitioner pages beside the clause cards, pages that list their related pages, Sources without repeats, a frame without placeholder lines, trust signals that say what is true, and a CI that keeps up with the content. It needs no phase exit and runs beside the phases; it holds public and synthetic material only. One of its cards, `source-location-links`, is listed in P4 after `extract-xlsx-sheets`, since it changes the source page after both extraction cards. `design-brief-print-footnote` and `binder-brief-one-sheet` are here, not in P2, because a strict phase needs a card file for each item and the revision has none yet; item 4 of the home gate (each brief prints on one page) needs both, so they merge before the home gate is rehearsed at the P3 exit.

- corpus-job-speed: the `corpus` job in half its time, with a release binary and parallel harness pages, every check kept
- design-r22-reader-pages: design revision 22: related and linked-from lists, one Sources row per claim, unbuilt navigation, the folded Company calibration part, the overdue notice on unreleased builds and the build link's target (owner review)
- frame-unbuilt-entries: navigation entries a build does not hold stop filling the sidebar and tabs with "not available" lines
- page-related-links: each page's rail lists its related pages and the pages that link to it, by title
- sources-dedupe: a page's Sources hold one row per cited claim, with back-references to each marker
- fold-company-sections: with no company overlay loaded, the Company calibration part is folded
- overdue-banner-fold: an unreleased build shows the review notice in its build status banner, not on each page
- ids-split: `ids.html` is an index, one page per id group, and claims in parts of 500 per area by the claims register's part rule
- build-date-target: the top-bar build link reaches the 24px target, and the narrow check drops its exemption
- review-by-basis: a page's `review_by` counts from its newest change note as well as `as_of`, by an ADR 0002 amendment (owner review)
- zip-advisories: `zip` 9.0.5 or later and `rust_xlsxwriter` 0.101.x, which close five published `zip` advisories, with the deterministic zip and workbook bytes kept
- adr-0006-glossary-units: an ADR 0006 amendment that lets the edition search index hold glossary term units, with the measured size and the plan for the cap (owner review)
- kb-dcaa-dcma-guidance-sources: the missing Contract Audit Manual chapters, DCAA guidance for contractors and the Contract Pricing Reference Guides, byte-exact public sources
- kb-rates-practitioner: wrap-rate build-up, pool and base structure, the billing-to-final-rate cycle and an incurred cost submission walkthrough
- kb-hub-pages: the FAR 31.205 cost-principles overview, one page per contract type and the first Cost Accounting Standard hubs, in parts
- search-section-snippets: the edition's site search index cuts each section unit's snippet to 100 code points, as the amended ADR 0006 decided, to stay within its 15 MB cap
- kb-hub-pages-2: concept hubs for Cost Accounting Standards 404 to 415, after the three of the first part, in parts
- kb-hub-pages-3: concept hubs for Cost Accounting Standards 416, 417, 418 and 420, the last of the family
- search-glossary-aliases: glossary terms and aliases for six everyday queries, with six appended regression cases
- design-brief-print-footnote: a design revision of the print footnote, so the six real briefs fit one Letter sheet with the unreleased banner counted, with the footnote's form, type step and spacing from the existing tokens (owner review)
- binder-brief-one-sheet: each of the six briefs prints on one Letter sheet, in the binder and as its own page, with the unreleased banner counted, by print CSS of existing tokens
- design-search-term-rows: a design revision after revision 22 that shows a glossary term row on the edition's search page and in the palette (owner review)
- search-site-terms: site search finds glossary terms by label and alias, within the amended index cap (owner review)
- kb-fpa-core: budgeting, rolling forecast and variance analysis pages
- kb-never-confuse-pass: every Never confuse part states a contrast, in parts by area
- kb-never-confuse-pass-2: every Never confuse part in the remaining areas states a contrast, in parts by area
- kb-never-confuse-pass-3: every Never confuse part in the remaining areas states a contrast, in parts by area
- kb-never-confuse-pass-4: every Never confuse part in the remaining areas states a contrast, in parts by area
- kb-never-confuse-pass-5: every Never confuse part in the remaining areas states a contrast, in parts by area
- kb-never-confuse-pass-6: every Never confuse part in the remaining areas states a contrast, in parts by area
- kb-edition-dates: the Edition date row of each clause card cites the clause's edition, in parts by area
- kb-edition-dates-2: the Edition date row of each clause card cites the clause's edition for the remaining areas after Part 1 (`sup` onward)
- kb-edition-dates-3: the Edition date row of each clause card cites the clause's edition for the remaining areas after Part 2 (`rte` onward)
- kb-edition-dates-4: the Edition date row of each clause card cites the clause's edition for the remaining area after Part 3 (`cmp`)
- kb-edition-dates-5: the Edition date row of each clause card cites the clause's edition for the pages of the last area that Part 4's size budget left (`cmp`)
- claims-csv-parts: the claims copy for Excel as one CSV per claims part, `data/claims-<AREA>-<part>.csv`, so no edition file grows with the claim count (owner review)
- design-claims-copy-paths: a design revision after `claims-csv-parts` for the HANDOFF Paths row, the mockup sentence "Every build writes data/claims.csv", the `data/<register>.csv` wording of `PATHS`, and any per-part CSV links in the claims index (owner review)
- scope-through-squash: `cargo xtask scope` names the way through for a path changed after the card's deleting commit, and the cards README says where the declaration is read and that the check runs on pull requests only
- design-workspace-opening: design revision 26: the empty Changes to review line says what was observed from the check state of the claims, and unbuilt workspace sections fold into one closed Not built yet disclosure (owner review)
- changes-empty-by-check: the empty Changes to review line follows the check state of the claims in scope
- workspace-unbuilt-fold: unbuilt workspace sections fold into one closed "Not built yet" disclosure on the area and view pages
- design-claim-review: design revision 28: the Review index and the review page, with each source passage beside its claims, a Quote found fact apart from verification, and the one `fieldbook verify` command the page prints (owner review)
- verify-many: `fieldbook verify` takes several claim ids, `--page PAGE-ID` more than once and `--except CLAIM-ID...`, lists the claims and asks once, and records them in one audited write that names each claim; an AD-17 amendment (owner review)
- verify-contradicted: `fieldbook verify <claim-id> --contradicted --on YYYY-MM-DD` asks for the conflicting text and records the claim as contradicted with its conflict row (owner review)
- quote-found-fact: the build states for each claim whether its quote was found at the cited place, with the shared quote matcher, as a fact the pages can show and no status reads
- claim-review-pages: `review.html` and `r/<page-id>.html` as revision 28 specifies them, the Library sidebar entry and the reader page's link (owner review if the page script needs an AD-15 budget change)
- design-wiki-structure: design revision 29: the sidebar and top bar frame, the home, area category pages and article layout, plain page-type names, `?q=` search, and a trust presentation with no banner, repeated warning or invented certification (owner review)
- wiki-css: the stylesheet and `app.js` for revision 29: rules for the new roots, the removed frame rules gone, `app.js` smaller
- wiki-frame: the sidebar of 13 areas with counts, the top bar of search, Ask and theme, the no-script drawer, and no build banner, chip or Not built yet disclosure
- wiki-page-type-names: the nine plain page-type names as an unfrozen shared string group
- wiki-article: the article layout with At a glance, On this page, numbered citations, References with the `Status:` line, Related pages and What links here, and no overdue banner
- wiki-home: Home as title, description, search, Ask box with starters, area cards and Start here, with the colophon line
- wiki-area: area pages as wiki categories, overview articles first, then each subarea with the other pages folded
- search-query-param: `search.html?q=` read like `#q=`, and the glossary page listing its terms, inside the `search.js` budget or with an owner-gated AD-15 change (owner review if the budget changes)
- wiki-about-status: the About page with the plain record-status counts and the Edition row
- wiki-quiet-chrome: the unavailable part and its users deleted, the Day chip moved to the plan page, and a site lint that fails on the removed banner, warning and placeholder strings
- source-text-for-review: the extractor records the section labels of the stored HTML sources and the library commits its extracted text, so a review page shows each passage and the build checks each quote
- claim-review-script: the review page script of revision 28: the three-way calls, the exception and id-list commands, the viewer's date and the selection of pages on the index (owner review: the AD-15 budget)

## P4

Exit: see [Phases and exits](../decisions/0001-foundation.md#phases-and-exits), ending Day 30: the E1 gate whenever IT-9 is answered, and the Day-30 gate; `v0.2.0`.

- transfer-and-windows-drill: drill 2 added to the `windows` job
- claims-register-split: the claims register as one page per area with an index, so every page loads within the harness's 60 seconds and the register-page exception ends (placement: lead)
- Run spikes S2, S5 and S6 on the laptop at E1 (owner)
- Run Windows restore drill 3 on the laptop after the first transfer, at E1 (owner)
- Write the 20 cite-check seed cases in `tests/golden/handoff/` before `handoff-cite-check`, at least three of them with a `context` list (lead)
- e1-workbook-templates: the three data-only templates for E1
- ai-kernel: kernel types, the adapter registry, `Ctx` and `AiCtx`, the scans for network code outside `io/net*` and for a model call in a deterministic verb
- policy-load: the policy path, `fieldbook policy show` and `policy check`, the closed state, `policy.change` and FB0414
- ai-config-and-keys: the AI settings tables, the `Key` type, `ai status`
- model-gate: the Model port, `Guarded` (the one audited gate), call records, retry and fallback, contract suite M
- audit-export: `fieldbook audit export` to the policy's audit sink, the manifest and `audit verify --anchor-seq N --anchor-head HEX`, FB0806
- handoff-context: `fieldbook context`, the `ai.pack` event, the context items with their reasons, and `apply_edits` and `resolve_pack` for the page and the Bridge
- context-first-claim-conflicts: a first-time opponent claim in a context pack brings its own source, terms and conflicts, as a selected claim does (HG-02)
- context-edits-conflict-anchor: `apply_edits` labels the opponents of a conflict by position, so adding or pinning the opposing claim no longer relabels the claim the pack was built around (HG-02)
- handoff-cite-check: `fieldbook cite-check` with nine statuses, `outside context` among them; the engine becomes the chat's back end, and its seed cases double as `ask` fixtures and as the vectors of the page's JavaScript port
- pipeline-ports: the Classifier, Correlator and Admit traits, `staged@1`, the contract suites
- extract-csv-rows: the `csv-rows` extraction method for tables, FB0311
- extract-xlsx-sheets: the `xlsx-sheets` extraction method for workbooks, read with `calamine`; `sheet` and `rec` locators on a workbook
- source-location-links: a Reader card placed after `extract-xlsx-sheets`, whose source page it follows: source pages link to the official location and each cited section, as the owner decided, with the owner-approved intake wording (owner review)
- source-ext-link-style: underline official publisher links and size their targets and icons on source pages
- pipeline-rules-classify: `corpus/pipeline/rules.toml`, the `rules@1` classifier, FB0826
- Write about 10 starting rules with examples in `corpus/pipeline/rules.toml`; `check` replays each on its example (lead)
- pipeline-correlate: the `exact-ids+bm25@1` correlator
- review-queue: `add --propose` and `queue list|show|review|accept|reject`, the accept path through `Admit`, the queue desk pages, FB0820 to FB0825 and FB0917
- Write 10 `ask` fixtures from the 20 cite-check seeds, as `tests/fixtures/state-ask/replies/NN-<slug>.txt` (the pasted reply) with `NN-<slug>.toml` (`seed` the seed id, `exit`, `total`, `unresolved`, `statuses` the status words in reply order, `ai_paste = true`), before `model-handoff-ask` (lead)
- model-handoff-ask: the `handoff@1` adapter and the `ask` verb, with `--via handoff` and `--resume`
- Write ADR 0003, Corpus format v2: the `note` page type and `schema_version` 2 (lead)
- Accept ADR 0003 (owner)
- handoff-new-note: `new note --ai-drafted` with the `ai.paste` event, the `note` page type (needs ADR 0003) and the `note` row of the review queue's `KINDS` (this card follows `review-queue`)
- ai-drill: `cargo xtask ai-drill`, the Day-30 gate drill
- net-stack-spike: the TLS and HTTP crates, `src/io/net.rs`, and the `deny.toml` change
- Record the measured transitive counts and binary size of `net-stack-spike` on its work item (lead)
- model-adapter-openai: the `openai-compatible@1` endpoint adapter, only if the spike passes
- pipeline-model-adapters: the `model@1` classifier and correlator, compiled prompt templates, the Handoff file contract
- stage-command: `cargo xtask stage`, which runs poppler into `staging/` and then `add --propose`
- mcp-server: `fieldbook mcp`, read only
- build-watch: `build --watch`
- assistant-page: `assistant.html`, `assist.js` and `assist-data.js`, the Ask drawer and the entry points: Handoff on a file, and the seam through which `chat-bridge` adds live answers
- decision-package: the decision package workbook, after S2 or labelled "preview"; its builder is two functions, `decision_workbook(..) -> Result<Workbook, XlsxError>` and `save_workbook(&mut Workbook) -> Result<Vec<u8>, XlsxError>`, and its entry calls both, so that `decide-port` can add a sheet between them
- decision-package-2: the second part of `decision-package`: the price change bridge sheet (TP-06)
- views-and-day-n: the CPY, CPT and PGM views, Day-N and the plan's today line
- day-n-strings: add `set_start_date`, `set_start_date_plan`, `day_n_of_90` and `day_n_today` to `fieldbook-core::strings`, the corpus-format Strings section and the `strings.js` snapshot (owner review)
- views-and-day-n-2: the second part of `views-and-day-n`: the Day-N chip, "Set your start date", the `fieldbook.start` key and the plan's today line
- design-app-map-page: a design revision for the App map's Releases rows in the ADR 0001 release names and its Stores and effective labels panel in the four ADR 0004 labels and its stores (owner review)
- app-map: `map.html`
- day30-strict-lints: the quote match and the number-unit lint become errors
- day30-proptest: `proptest` as a dev-dependency, with properties for `fieldbook-calc` and the tokenizer
- search-normalise-idempotent: `normalise` and its spec (`search.md`) give the same text on a second pass: today lowercasing after NFKC (NFKC is not run again) and the U+00AD deletion leave sequences that a second pass composes or reorders, for example `J` U+030C, U+0130 U+0316 and `e` U+00AD U+0301; pinned by plain tests
- release-0-2-0: the `v0.2.0` release pull request, with the Day-30 drill for the parts that merged
- design-changes-page: a design revision that gives `changes.html` its layout, strings and empty states: the edition sections of `changes.md`, the ids added since the earlier edition, the removed ids shown in public form and the count of removed ids not shown (owner review)
- changes-page: `changes.html` with `edition-002`

## P5

Exit: see [Phases and exits](../decisions/0001-foundation.md#phases-and-exits), ending Day 90: the Day 60–75 rehearsal and the Day-90 gate; `v0.3.x`.

- ask-promote: asked questions promoted to regression cases or gap questions through `queue review`
- index-output-ports: `IndexPort` and `OutputPort` around the existing code, no change in behaviour (Could)
- decide-port: the Decide port, the `decide` verb, spec files and the AI sheet of the decision package
- chat-bridge: `fieldbook chat` (Cargo feature `bridge`), the loopback Bridge and the chat page
- toolchain-bump-1-100: the Rust pin to 1.100 by the toolchain-bump runbook
- rehearsal-archives: source and vendor archives and the offline rebuild
- rehearsal-two-build-compare: the exe built twice with matching hashes
- full-fm0: the 21 rules and the 13 edge cases
- sbom-and-licences: the SBOM and the licence report
- it-company-story: the IT documents for company data (the policy file, labels, stores, sync, IT-33 through IT-39), docs only
- intake-phase: the Day 60–75 intake request
- Run the trademark check before the R2 intake request (D-3) (owner)
- Confirm ADR 0004 against IT's answers and send the one intake request, on Day 75 (owner)
- Run the PDF-native spike against the committed pdftotext output and record the result in the PDF row of AD-24 (lead)
- Grow the regression set by promotion from the question log, by Day 90 (lead)
- axe-core-checks: no axe-core violations
- mutation-report: the cargo-mutants report on `fieldbook-calc`, and a gate on the label and egress modules of `fieldbook-core` (no surviving mutant)
- ai-integration-doc: `docs/ai-integration.md` as the ports guide, and the SM-03 proof test
- release-0-3-0: the `v0.3.x` release pull request

## P6

Exit: see [Gates](../decisions/0001-foundation.md#gates) (R2), after IT approves: the R2 gate; `v1.0.0` for the knowledge base. Company use starts store by store, as the company's policy lists the labels each store may hold. The IT questions go out at the first IT contact and run in parallel with P1 to P5, so the answers are in hand before P6 starts. Company data is held only after `mutation-report` of P5 has merged with its gate on the label and egress modules.

- r2-state-and-journal: the laptop state folder, `backup` and `restore` over the overlay, state and working folders, Drill 5
- r2-overlay: `init --overlay`, `build --overlay` and the overlay CSV bridge
- Write `tests/golden/search/seed-ranked-company.json`, 4 company-shape ranked cases, from the contract, before `r2-company-ids` (lead)
- r2-company-ids: `store.toml` and `init --overlay --writer`, the id families with six to ten digits, the company index and `--store`, FB0416 and FB0417
- r2-org-intake: `supplied@1` and `overlay-add@1`, with `staged@1` wired for the laptop; company proposals under labels
- Write `tests/golden/sync/{dry-run.txt,first-run.txt,full-run.txt}` for `sync-mini`, from the contract, before `r2-pull-and-sync` (lead)
- r2-pull-and-sync: `systems.toml`, the `Pull` port with `file-drop@1`, `sync` and its proposals, FB0215, FB0216 and FB0830 to FB0834
- Write `tests/golden/records/{dry-run.txt,sync.txt}` and `tests/golden/queue/show-new_record_batch.txt` for `records-mini`, and three `field` cases in `tests/golden/citations/citations-company.json` (a valid `field` citation, one with a column in capitals, one with no column), from the contract, before `r2-records` (lead)
- Confirm the work-object foundation and its three synthetic workflow fixtures before the records port is built (owner)
- r2-records: `types.toml`, record files, the `Register` port with `csv-folder@1`, FB0240, FB0241 and FB0380 to FB0382
- r2-migrate: `migrate`, journaled, and the rehearsal of release checklist item 6
- r2-binskim-fuzz-pe: cargo-auditable, BinSkim, cargo-fuzz (a second target: the Bridge `read_request`) and the PE import check
- r2-sign-workflow: `sign.yml`, Authenticode and the signed catalog
- r2-intake-pack: `cargo xtask intake`, all 17 artifacts
- Rehearse hand-over.md parts A and B on a test laptop before R2, including its empty-profile public-citation/original check (owner)
- release-1-0-0: the ten-item release checklist and `v1.0.0`
- later-effective-as-of: the dated rules library, and the version in force at a past date (group 1)
- later-company-source-read: a company data source read by a web, database or report adapter, one per named system (group 1)
- later-docx-import: Word import for company files (group 1)
- later-pdf-native-ocr: native PDF text, or OCR for scanned originals (group 1)
- later-company-doc-profiles: profiles for company quotes, transactions, bids and estimates (group 1)
- later-semantic-search: a semantic tier after the exact tier (group 1)
- later-feeds: scheduled snapshots of public sources, each a stream of the `Pull` port (group 1)
- later-regulatory-watch: hash and diff of regulation pages, a change sent to the review queue (group 1)

## P7 Price

Exit: set by the owner when P7 starts. P7 follows P6 and the company's approval of the storage. It is the second group of the owner's order: pricing, estimating and the indirect rate book, built on the typed records and the `Register` port of ADR 0004, with the synthetic reference cases first. `core-policy` and the `export` destination have merged before any P7 card starts, because a priced bid is a high-value leak. The recipes "Adding a module", "Adding a calculation function", "Adding a unit" and "Adding an intake target" are already in [docs/cards/README.md](../cards/README.md); a P7 card follows them and adds no recipe of its own.

- Confirm module methods against the accepted work-object foundation before the first P7 card (owner)
- Write the P7 cards from ADR 0005: pricing, estimating, the indirect rate book (lead)
- later-calc-functions: the named functions beyond Day 1, each with a positive and a negative case (group 2)
- later-work-objects: bids, estimates and projects as typed records (group 2)
- later-rate-book: the indirect rate book as dated rate sets (group 2)
- later-quotes: vendor quotes, normalisation of unit basis and currency, comparison of suppliers (group 2)
- later-record-views: the list, record and compare pages for typed records (group 2)
- later-pricing: bid and proposal pricing, computed by the calculation core and drafted by Fieldbook (group 2)
- later-ai-calc-tools: the assistant calls named calculation functions as tools and quotes each run (group 2)

## P8 Complete

Exit: set by the owner when P8 starts. P8 follows P7 in use: estimate at completion and earned value, then the other finance areas by the triggers of the Later table in AD-24.

- Write the P8 cards from ADR 0005 and the AD-24 triggers (lead)
- later-finance-eac-evm: estimate at completion and earned value (group 3)
- later-dependency-checks: complete DEPS command and all process controls, only when its AD-24 trigger is met
- later-lock-replay: complete bounded capture/bootstrap/offline replay, only when its AD-24 trigger is met
- The other rows of group 4 of AD-24, one at a time, by their triggers (lead)

## Any time

- Read the week's merged work (owner)
