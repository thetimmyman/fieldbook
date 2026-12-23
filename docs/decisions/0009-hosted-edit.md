# ADR 0009 Hosted interactive editing (Hybrid D1 + GitHub PR)

Status: accepted by the owner. It narrows [ADR 0007](0007-hosted-edition.md) for the hosted site only, alongside [ADR 0008](0008-hosted-ask.md), and changes no Rust crate or offline edition.

## Trigger

The owner wants to update Fieldbook from any browser on personal devices: verify and certify claims from the Claim Review pages, answer onboarding questions in the Questions register, and edit Corpus pages and registers without switching to a terminal.

## Context

The static edition (`out/edition`) and offline Corpus remain file-based in Git so Tier 0 transfers work offline on a locked-down work laptop, every public change has a Git diff validated by `fieldbook check --strict`, and agent authoring works directly in the repository.

At the same time, interactive editing from anywhere needs a thin write layer on the hosted Cloudflare Worker:

1. **Private operational answers** (such as onboarding question answers in `questions.html`) must never be committed to the public `corpus/` repository ([ADR 0004](0004-company-boundary.md)). They belong in a private store (`FIELDBOOK_DB`, Cloudflare D1) behind the owner's Cloudflare Access login, with CSV and JSON export.
2. **Public Corpus edits** (claim verification in `claims.csv`, Markdown page edits under `corpus/pages/`, and public register row updates) belong in Git so `fieldbook check --strict` and `fieldbook fmt --check` validate them before they reach `main` and redeploy. Recording a pending overlay in D1 lets the browser show the update immediately while the GitHub pull request runs CI.

## Decision

The hosted site gains a **hosted edit layer** under `deploy/`: one Worker script (`deploy/worker/index.js`), one D1 schema migration (`deploy/migrations/0001_init.sql`), and two static client assets (`deploy/edit/editor.js`, `deploy/edit/editor.css`, staged under `/_edit/` in `out/hosted/`).

- **Offline editions and Rust crates are unchanged.** `fieldbook build` writes the same static files with `CSP_STATIC` (`connect-src 'none'`). No crate gains a listener, a network call, or a page script.
- **Off means ADR 0007.** When neither the edit bindings (`FIELDBOOK_DB` or `GITHUB_TOKEN`) nor the Ask secrets of ADR 0008 are configured, the Worker forwards every request to `env.ASSETS` untouched and returns 404 on `/api/*`.
- **What the Worker adds to an HTML page when active.** Before `</head>`: a same-origin `<link rel="stylesheet" href="/_edit/editor.css">` and `<script src="/_edit/editor.js" defer></script>`. In the `<meta http-equiv="Content-Security-Policy">` tag and response header: `connect-src 'none'` becomes `connect-src 'self'`. Modified HTML responses omit `ETag` and `Content-Length` and ignore conditional request tags so stale static caches are never reused. No inline script or `style=""` is injected.
- **Authentication and CSRF protection.** Every `/api/*` endpoint sits behind the existing Cloudflare Access reader application on the custom domain. In addition:
  - When `CF_ACCESS_TEAM_DOMAIN` and `CF_ACCESS_AUD` are set, the Worker cryptographically verifies `Cf-Access-Jwt-Assertion` (RS256 against `/cdn-cgi/access/certs`) and fails closed (401/403) if missing or invalid.
  - Every mutating request (`POST`, `PUT`, `DELETE`) requires `Origin` to match the request's own origin and the custom header `X-Fieldbook-Edit: 1`.
- **Private onboarding answers (D1 only).** `PUT /api/questions/:id` writes `status`, `answer`, `answered_on`, `adoption`, and `notes` to `question_answers` in D1 and appends an entry to `audit_log`. It never writes to GitHub. `GET /api/questions/export` exports all saved answers as CSV or JSON.
- **Public Corpus edits (GitHub PR + D1 pending overlay).**
  - `POST /api/claims/verify` updates selected claims (`verification=verified`, `verified_on`, `verified_by_role=owner`) in `corpus/registers/claims.csv` on a new branch `hosted-edit/verify-*`, opens a GitHub pull request, and stores a pending overlay in D1 so the review page immediately shows a `Verified (PR #N pending)` chip.
  - `GET /api/page/:id` and `POST /api/page/:id` read the live Markdown source from `main` using a build-time page path map (`/_edit/page-map.json`) and open a GitHub pull request (`hosted-edit/page-*`) on save.
  - `GET /api/register/:name` and `POST /api/register/:name` read and update a single row of a public register CSV on a new branch (`hosted-edit/register-*`) and open a GitHub pull request.
  - Every write uses a fine-grained GitHub token (`GITHUB_TOKEN`) scoped only to `contents: write` and `pull_requests: write` on the repository named in the Worker secret `GITHUB_REPO`. No repository identifier, account ID, or D1 database ID is committed to the repository.
- **D1 binding without committed identifiers.** `deploy/wrangler.jsonc` keeps `"workers_dev": false`, `"preview_urls": false`, and contains no `account_id`, `routes`, or `database_id`. At deploy time, `hosted.yml` injects the D1 binding from the `hosted` environment secret `CLOUDFLARE_EDIT_DB_ID` into an ephemeral config file, applies every migration in `deploy/migrations/` that the database has not recorded, checks that none is left, and only then runs `wrangler deploy`. A failed migration is rolled back and stops the deploy, so the Worker that needs it does not go live. The deploy token therefore holds two permissions, Workers Scripts write and D1 write.
- **Migrations only add.** The Worker already live runs on the new schema until the upload ends, and `rollback_to` restores a Worker, never a schema. So a migration may add a table, an index, or a column that is nullable or has a default. Dropping or renaming one takes two merges: first the Worker stops using it, then a later migration removes it.
- **Coexistence with ADR 0008.** `deploy/worker/index.js` is the single Worker entry point (`"main": "worker/index.js"`) and cleanly supports both the hosted edit endpoints and ADR 0008's Ask forwarding when those secrets are set.

## What it narrows in ADR 0007

| ADR 0007 says | Now (hosted site only, when edit layer is enabled) |
|---|---|
| Worker has no script, only assets | One script, `deploy/worker/index.js`, serving assets and `/api/*` |
| Hosted HTML bytes are identical to built files | The Worker rewrites `connect-src 'none'` to `connect-src 'self'` and appends `/_edit/editor.css` and `/_edit/editor.js`; offline editions remain unchanged |
| Hosted site is read-only | Authenticated owner requests may save private onboarding answers to D1 and open GitHub PRs for public Corpus edits |

## Controls and evidence

| Control | What it checks | Evidence | Negative control |
|---|---|---|---|
| Script scope | `deploy/wrangler.jsonc` sets `"main": "worker/index.js"`, `"workers_dev": false`, `"preview_urls": false`, and has no `routes`, `route`, `account_id`, or `database_id` | `xtask/tests/hosted_config.rs` | Planted `workers_dev: true`, `routes`, `account_id`, `database_id`, or wrong `main` fails the test |
| No identifiers | `deploy/wrangler.jsonc`, `deploy/_headers`, `deploy/robots.txt`, `deploy/worker/`, and `deploy/edit/` contain no hostnames, account IDs, emails, or 32-hex IDs | `xtask/tests/hosted_config.rs`, `xtask/tests/hosted_workflow.rs`, and `deploy/check-no-identifiers.sh` | Planted identifier fails CI and deploy |
| Off is static | With no edit/ask bindings set, the Worker forwards static assets unchanged and answers `/api/*` with 404 | `node --test deploy/worker/worker.test.mjs` | Removing the guard fails the unit test |
| Access JWT & CSRF | Mutating `/api/*` requests without matching `Origin`, `X-Fieldbook-Edit: 1`, or valid Access JWT (when configured) are rejected | `node --test deploy/worker/worker.test.mjs` | Missing/invalid JWT or mismatched `Origin` fails |
| Gate on API | Unauthenticated requests to `/api/state` on the custom host get a 302 to Access, 401, or 403 | `deploy/check-login-gate.sh` in `hosted.yml` | Synthetic 200 fails the probe |
| Schema first | `hosted.yml` applies the D1 migrations and finds none pending before `wrangler deploy` | `xtask/tests/hosted_workflow.rs` | A missing, late, local or ignored apply, or no check after it, fails the test |
| Private boundary | `PUT /api/questions/:id` writes only to D1 and never invokes the GitHub API | `node --test deploy/worker/worker.test.mjs` | Calling GitHub during question answer fails the test |

## Rollback

Remove the Worker secrets (`GITHUB_TOKEN`, `GITHUB_REPO`, `CF_ACCESS_TEAM_DOMAIN`, `CF_ACCESS_AUD`) and D1 binding, or roll back the Worker version via `hosted.yml` (`rollback_to`). The static site continues serving unaffected. A Worker rollback leaves the D1 schema as it is.
