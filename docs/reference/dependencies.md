# Dependencies

This is the one list of what Fieldbook depends on: crates, developer tools and CI actions. It is read by the owner and by Codex. IT's view of the dependencies is the SBOM and the licence report (artifact 6 of the [intake pack](../intake/README.md)).

- A crate, tool or action is added together with its row in these tables, in the same pull request: name, exact pin, licence, what it is used for and a sentence on why it is needed. Review rejects a missing row or a pin that differs; the complete DEPS-1 to DEPS-5 command is deferred, not a present gate.
- Adding one, or refreshing the lock, is in scope for the card that needs it. The card is `auto` only with passing standard Cargo/cargo-deny checks and exact-source MAX/JEV review of the evidence below; the owner reads the week's merged work.
- Two additions need more. A direct crate past the 15th of the AI build needs a card whose Review is `owner`. A network crate changes `deny.toml`, which only the card `net-stack-spike` edits.
- The decision behind this document is AD-06 in [ADR 0001](../decisions/0001-foundation.md).
- A change to a pin edits this document, `Cargo.toml` or `.config/tools.toml`, and the workflow files in one pull request.

Words used here: a **direct shipped crate** is a crate named in `[dependencies]`, or in a `[target.'cfg(..)'.dependencies]` table, of a shipped crate (`fieldbook-calc`, `fieldbook-core`, `fieldbook-render`, `fieldbook`, `fieldbook-win`). The **transitive count** is the whole-workspace crate/version count under the target and profile algorithm below. Dev-only paths are excluded. Normal dependencies reachable through `xtask` count toward that cap, but not the direct runtime budget. A crate that only `xtask` uses has its row under Pins, with `xtask` as its user (`object`); a dev-only crate is listed under Test-only and dev-only crates. There are two **profiles**: the silent build (default features, the only build in an edition) and the AI build (feature `net`). A crate that only the AI build enables counts as a direct shipped crate of the AI build only.

## Bootstrap providers

`day1-dependencies` provides complete catalog/workflow reference facts and source locations. `day1-dependencies-inputs` adds workspace/tool/lock configuration and the complete strict input aggregate; the checker waits for that final provider. Neither input provider registers a CLI or partial policy gate. `day1-dependencies-checks` supplies an opaque read-only Cargo format-1 metadata decoder. It retains complete feature lists, declaration requirements/kinds/nullable targets and every resolved edge kind/nullable target; validates required shapes, unique IDs and all package/node/member joins; and joins each edge to a declaration by the referenced package name, kind and literal target. Package IDs are opaque, inactive declarations remain facts, and cfg/version interpretation stays with Cargo. Generic member-name selection ignores external namesakes, returns None if absent and refuses ambiguous member names. Unrelated Cargo fields are outside this bounded projection. `day1-dependencies-checks-2` supplies complete target/profile measurements through that decoder. It also retains nonempty Cargo package manifest paths and optional declaration directories, excluding an internal declaration only by member name plus directory identity. External namesakes and inactive pins remain declaration facts. `day1-dependencies-checks-3` supplies complete pure profile budgets and reports over those measurements. The merged providers remain intact. The complete command, DEPS policy/process controls and automated DP-02 are deferred to `later-dependency-checks` (AD-24); no partial command is registered. Initial `day1-dependencies-3` adoption instead uses standard Cargo, the committed lock, cargo-deny and the exact-source review below. Consumers wait only for the actual crate/interface provider they use. Capture, lock-tool bootstrap and exact offline replay remain `later-lock-replay`, not an initial-adoption prerequisite. Deferred controls remain unpassed.

The source-reference interface `deps_references::read_references(root)` reads only this document and `.github/workflows/` under the explicit root. It returns complete rows and action references with relative paths and one-based lines, or a structured read error. Enumeration is sorted; missing, unreadable or unsupported entries refuse. It performs no Cargo resolution, configuration reading or policy comparison; absent catalog entries, mismatched pins and literal tags, local paths or Docker references remain facts.

The four required tables have the exact headers under Shipped runtime crates/Pins, Test-only and dev-only crates, Developer tools before Agent aids, and CI actions. Tables may be empty; every cell is retained with only delimiter padding trimmed. Widths, required cells, separators and canonical identities are checked. Crate and action identities are the initial complete backticked name; tool identities also allow bare names before parenthetical annotations. Crate identities are unique across runtime and dev tables; tools have a separate namespace. Other prose and tables are outside the input grammar. Backtick/tilde fences and four-space-indented code are data; raw HTML block/comment contexts, comments within cells, multiline cells and escaped pipes are unsupported; other inline cell markup is retained verbatim.

Workflow references occur only at `jobs.<job>.uses` and `jobs.<job>.steps[*].uses` in block mappings with bare keys, empty mapping values at job declarations, and indented sequences with exactly one space after the dash. Metadata remains opaque; established `env`, `with`, `strategy`, `matrix`, `inputs`, `outputs`, `on` and `defaults` contexts are data. One-line plain, single-quoted (including doubled quotes), and JSON-compatible double-quoted scalars are supported; plain `#` begins a comment only after whitespace. Literal/folded block bodies (`|`, `>`, with optional `+` or `-`) are data until dedent, including blank lines. Bare sequence scalars/markers, additional dash whitespace, numeric block indentation indicators, multiline quoted scalars, anchors/aliases, dynamic references, indentless steps, and flow or ambiguous forms that could hide references refuse with a location. This is bounded extraction, not general Markdown/YAML validation or a policy verdict.

The configuration provider reads only root `Cargo.toml` workspace declarations, `.config/tools.toml` and `rust-toolchain.toml`, then reuses the reference provider. `[workspace]` supports `members`, `exclude` and `default-members` string arrays plus a string `resolver`; `[workspace.dependencies]` is optional and accepts string pins or one-line inline tables. No explicit `[workspace]` header is required; a present manifest with no recognized workspace declarations yields empty workspace facts. Cargo owns implicit-workspace semantics. Supported dependency fields are string `version`, `package`, `path`, `registry`, `git`, `branch`, `tag`, `rev`; string-array `features`; and boolean `default-features`, `optional`, `workspace`. Top-level `cargo-features` assignments before any table, plus package/lint/profile/feature and root-package/target dependency sections, remain opaque Cargo-owned data, never claimed as validated; section delimiters cannot hide or invent workspace declarations. Ambiguous multiline/unsupported shapes refuse. Syntactically supported path/git/wildcard and policy-fault declarations remain facts; Cargo owns dependency semantics.

`[cargo]` accepts arbitrary bare tool keys with nonempty string pins. Fixed schemas are `[gitleaks]` string `version`/`linux-x64-sha256`, `[poppler]` version, optional `[fuzz]` toolchain, and `[toolchain]` channel/profile with optional components/targets string arrays. Baseline `[lock]` nightly is valid. Complete replay records retain integer `replay_schema = 1` and string mode (`publish-time` or `stable-fallback`), resolver, cutoff, inputs_sha256, snapshot and snapshot_sha256 separately from tool pins; optional nightly remains a tool pin. Ordered `[[lock.adjustment]]` rows contain package/version/reason (`cooldown` or `security`); security rows also contain advisory, approval_commit, approval and approval_sha256. Missing, duplicate, unknown, malformed or unsupported configuration refuses with a relative location. These are shape checks; hash/date/path/approval/resolution semantics remain with [the replay verifier](#the-cooldown). The existing nightly-only `[lock]` is valid and remains sufficient for present adoption; no replay record, adjustment or schema change is required by the reviewed-evidence work order.

Unquoted separator whitespace is ASCII space/TAB; line endings are LF or CRLF. Configuration keys and the listed table names use the bounded unquoted forms; relevant assignments, string arrays and dependency inline tables occupy one line. Single-quoted strings retain their literal bytes; double-quoted basic strings support faithful scalar `\uXXXX`, quote/backslash and `\b`, `\t`, `\n`, `\f`, `\r` escapes; other escapes, raw ASCII controls other than TAB, triple-quoted/multiline forms and trailing garbage refuse; unescaped TAB is retained in both supported string forms. Empty arrays and trailing container commas are supported. The aggregate nests the reference facts unchanged and propagates their read errors; lock fields and adjustment order are retained separately, without validating their semantic values.

## Policy

| Rule | Value | Checked by |
|---|---|---|
| Budget for direct shipped crates | Silent build: 12 at Day 1 (`windows-sys` is one, in `fieldbook-win`), 14 once `extract-xlsx-sheets` has merged (`calamine` and `zip`) and still 14 at R2 (`embed-resource` is build-only). AI build (feature `net`): 17, which adds `ureq`, `rustls` and `rustls-graviola`; the feature `bridge` adds no crate. A direct shipped crate of the AI build past the 15th requires an `owner` review card (`extract-xlsx-sheets` is one) | Actual Cargo target/profile outputs and MAX/JEV review; the count is recorded under [Measurements](#measurements) |
| Cap on transitive crates | Per profile, counted as described below on the two graph targets: silent 120, AI 100. ADR 0001 first set the silent cap at 80 for counts made with `cargo tree -e normal`, when a probe measured 63. The closure counted here is about 17 crates larger on the same lock (Measurements rows 2 and 3: 82 and 83, against 64 and 66 with `cargo tree`), so row 1 met 80 and rows 2 and 3 passed it. Delegated owner acceptance raised the silent cap to 100 (restoring headroom of 17 over row 3's 83), and later to 120 when `zip` 9.9.0 (`constant_time_eq`, `zeroize`, `zeroize_derive`, `syn` 2.x) and `calamine` 0.40.0 (`cfb`, `fnv`, `uuid`, `web-time`, clearing RUSTSEC-2026-0628) brought row 8 to 106, restoring 14 crates of headroom. The AI build has no row yet because `net` is absent, and its 100 was set when a probe measured 87 with `cargo tree`; `net-stack-spike` measures it on this count, and a count above 100 stops that card until the owner decides. The all-target count is reported and not capped (123 at row 8). A cap is a judgment, not a measurement; revisit it when a count comes within 10 of it | Actual Cargo outputs reviewed once per applicable profile: `cargo metadata` with default features for the silent build, with `--features net` for the AI build |
| Registry | crates.io only. No git dependencies, no path dependencies outside the workspace, wildcard requirements denied | `cargo deny check sources` on every pull request |
| Licences | MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, Unlicense. Workspace crates use `LicenseRef-Proprietary` with `publish = false`, and `deny.toml` sets `[licenses.private] ignore = true` | `cargo deny check licenses` on every pull request |
| No C code in the build graph | The named bans below | `cargo deny check bans`; the metadata test also fails if a banned crate is in the normal graph |
| Duplicate versions | `multiple-versions = "warn"`. Exactly one `zip` version is allowed | The metadata test fails on a second `zip` |
| Graph targets | `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc` | `deny.toml` |
| MSRV | No crate may need a newer Rust than the pinned toolchain (1.99.1; `rust-version = "1.99"`) | Resolver 3 prefers releases that fit `rust-version`; `cargo build` fails otherwise |
| Cooldown | A release is adopted only when it is at least 14 days old, and the newest release that qualifies is the one used. This holds for crates, tools, actions and the Rust toolchain | See [The cooldown](#the-cooldown) |
| Justification | Every direct crate has a row below with why it is needed, the alternatives considered and its maintenance health (NFR-M-02 in ADR 0001) | The row and exact-source review are required in the same pull request; automatic DEPS-1 remains deferred. Whether a crate is useful and its maintainers healthy is the row author's judgement, which the owner reads in the week's merged work |

### Counting crates

The silent direct budget is 14 only when both `calamine` and `zip` are active direct normal dependencies of shipped crates in the silent profile; otherwise it is 12. The AI direct budget is 17. Review derives this stage from actual shipped normal-edge facts, not tracker status, catalog rows, lockfile presence, xtask or dev/build edges. A single reader dependency does not select the higher silent ceiling. The merged budget provider retains its pure controls; the real-command/process boundary controls remain deferred and unpassed.

The transitive count is the number of distinct crate-and-version pairs in the normal dependency graph of the whole workspace, `xtask` included, minus the workspace's own crates. It is counted once per profile, on the two graph targets of `deny.toml`. Review uses `cargo metadata --locked --format-version 1 --filter-platform <target>` for each target/profile, retains normal-edge closures and unions crate/version identities across the two targets. The merged measurement/budget providers remain available, without a command gate. The command below counts the same graph for all targets, which is a superset; its figure is reported next to the capped one and is not capped:

```sh
cargo tree --workspace -e normal --target all --prefix none --no-dedupe --format '{p}' | grep -v ' (/' | grep -v ' ([A-Za-z]:' | sort -u | wc -l
```

Run the command once without and once with `--features net`; both counts go in [Measurements](#measurements). The command counts a superset of what the shipped program contains, because `xtask` is included. Direct runtime crates are counted from the `[dependencies]` tables of the five shipped crates, once per crate name and once per profile; an optional crate counts only in the profile that enables it, and a crate in a `cfg(windows)` table counts in both.

### Where versions are declared

Versions and features are declared once, in `[workspace.dependencies]` of the root `Cargo.toml`, as a caret requirement at the version shown in the tables. Member crates write `crate = { workspace = true }`. `Cargo.lock` pins exact versions.

The version in the tables is therefore the floor. The lock resolves the newest release inside the caret range that clears the cooldown, so `Cargo.lock` may hold a newer compatible release. For 0.x crates the range is the minor version (`rust_xlsxwriter` 0.99.1 allows 0.99.x only), so a minor bump is always an edit to this document.

### Named bans

`deny.toml` bans these crates. The aim is to let IT be told, and to check, that no crate in the build graph compiles C code, that the silent build's graph holds no network crate, and that the only network crates in the AI build are the wrapped ones named below. Only the card `net-stack-spike` edits `deny.toml`.

Today the file and the matching `BANNED` list in `xtask/src/graph.rs` hold one unconditional set of thirteen crates, and `native-tls`, `ureq` and `rustls` are banned outright with the rest. The rows below that say *planned* describe the change that `net-stack-spike` would make in its own pull request; they are not today's state, and nothing here changes `deny.toml`, the graph check, the tool pins or the bootstrap.

| Banned | Why |
|---|---|
| `cc` | Drives a C compiler. Banned today; allowed only as a dependency of `embed-resource`, through a `wrappers` entry, which is a planned change owned by the first R2 lock card, which records here what `cc` is used for |
| `cmake` | Builds C and C++ libraries |
| `bindgen` | Generates bindings to C libraries and needs libclang |
| `pkg-config` | Finds system C libraries, so the build would depend on the host |
| `openssl-sys` | Binds the C OpenSSL library |
| `libsqlite3-sys` | Compiles or binds C SQLite |
| `tokio` | An async runtime. A blocking client and a hand-written loopback listener are enough (AD-01) |
| `reqwest`, `hyper`, `curl` | HTTP clients and servers with an async runtime or C |
| `native-tls` | Binds OpenSSL on Linux. Banned unconditionally today. The planned change would keep the ban as the default and allow it only if the spike falls back to schannel on Windows; that is `net-stack-spike`'s decision, not a current exemption |
| `ring`, `aws-lc-rs`, `aws-lc-sys`, `openssl` | Planned: TLS providers that would build C or assembly through `cc` or CMake, added to the ban when that stack arrives |
| `ureq` | Planned: wrapped, allowed only as a dependency of `fieldbook`, under the feature `net` (and `net-pull` once its card exists). It would be the one HTTPS client: the model gate and, later, a `Pull` adapter over HTTPS through `GuardedPull` use it. A second client, or another feature that reaches it, needs a card whose Review is `owner`, a row here and an edit to `deny.toml` by the network-stack card |
| `rustls` | Planned: wrapped, allowed only through `ureq`, `rustls-graviola`, `rustls-platform-verifier` and `fieldbook` |

A model endpoint needs TLS. The proposed stack uses rustls with the pure-Rust graviola provider and the operating system's trust store; the spike must confirm its build graph, and until it lands the thirteen-entry ban stands unchanged.

Features that bring C code into the build graph are off: never enable `rust_xlsxwriter`'s `zlib` feature, which turns on a C zlib through `zip`.

### Checks and their schedule

| Run | Checks | When |
|---|---|---|
| Committed-lock Cargo and exact-source MAX/JEV review | Pins/rows and canonical aliases; every direct/member/unused workspace pin; direct/profile/transitive budgets; exact action SHAs and tool pins; actual release-age evidence | Every dependency/tool/action/lock change before merge; recipe below |
| `cargo deny check bans licenses sources` | Bans, licences, sources. Offline. Runs twice, with default features and with `--all-features` | Every pull request, in `just check` |
| Deferred custom automation | Complete DEPS command in `later-dependency-checks`; full bounded capture/offline replay in `later-lock-replay`. Neither command is implemented or a current adoption prerequisite | Only on their AD-24 triggers; all deferred controls remain unpassed |
| `cargo deny check advisories` | Known advisories | Weekly, and before each release |
| Patch deadlines | An advisory on the CISA known-exploited list is patched within 14 days; a high-severity one within 30 | Owner |

### The cooldown

The cooldown is applied when the lockfile is resolved, not by a network check afterwards. `just lock` regenerates `Cargo.lock` so that it contains no release younger than 14 days:

```sh
cargo +<nightly> generate-lockfile -Zunstable-options \
  --publish-time "$(date -u -d '14 days ago' +%Y-%m-%dT%H:%M:%SZ)"
```

- `<nightly>` is the pin in `.config/tools.toml`, section `[lock]`: `nightly-2026-10-08`. The recipe installs it with the minimal profile. The existing recipe does not write a resolution record. Preserve this valid nightly-only table; record the actual resolver, command and UTC cutoff in review evidence instead.
- The nightly only resolves the lockfile. It never builds, tests or checks anything.
- The date command is GNU `date`. `just lock` runs at home and in CI, both on Linux.
- Everything else that builds uses the stable toolchain from `rust-toolchain.toml`.
- From Rust 1.100 the stable key `[registry] global-min-publish-age = "14 days"` in `.cargo/config.toml` replaces the nightly. The steps are in [toolchain-bump.md](../runbooks/toolchain-bump.md).

**Tools, actions and the toolchain.** These have no lockfile. Whoever writes the card that adds or bumps one reads the release date from the project's release page and uses the newest release that is at least 14 days old. For Rust the rule applies to the minor release, and the pin is that minor's newest point release (AD-02). Dependabot covers GitHub Actions only, monthly, with its own 14-day `cooldown`. Crates change only through `just lock`.

**If `--publish-time` fails.** The first lock card confirms that the flag and its time format work on the pinned nightly. If either does not, that card:

1. Resolves the lockfile with the stable toolchain (`cargo generate-lockfile`).
2. Reads the publish date of every `Cargo.lock` entry from crates.io, and no other host.
3. Lists every entry younger than 14 days in the table [Young lockfile entries](#young-lockfile-entries), with the date it clears.
4. For each, moves to an older release with `cargo update -p <crate> --precise <version>` where one satisfies the requirements, and otherwise leaves it listed.
5. Puts the result in the pull request.

Each later lock refresh repeats steps 1 to 5 until the flag works.

**The security-fix exception.** A release younger than 14 days may fix a security advisory only with the owner's approval in the pull request and a row in [Cooldown exceptions](#cooldown-exceptions). Apply the exact version with standard `cargo update -p <crate> --precise <version>` after resolution, retain the advisory/approval evidence and reapply it on each refresh until the release qualifies. No new approval-record or adjustment format is required by current adoption; the bound replay approval contract below belongs to the deferred capability.

### Review evidence

A dependency change is reviewable before merging when the pull request binds the exact source commit, manifests, committed Cargo.lock and the following actual outputs. MAX/JEV review is a development review, not a product model call or a new executable gate. A successful `--version`, prototype test, parser test or old probe is not this evidence.

1. Compare every direct crate's canonical name, version requirement, features and actual member uses with its row; inspect unused/aliased workspace pins and target/dev/build declarations too. For tools/actions compare actual configuration/workflows, exact pins and 40-hex action SHAs with the rows. Missing, unsupported or mismatched facts block review; do not treat an absent automated checker as a pass.
2. Run stable `cargo build --workspace --locked`, then `cargo build --workspace --frozen` with the populated cache, applicable feature builds/tests and normal `just check`. Run `cargo deny --locked check bans licenses sources` and the same command with `--all-features`. Retain raw outputs and command exits. These prove committed-lock buildability and the existing deny rules, not historical replay.
3. Retain actual metadata/tree outputs for both graph targets and every applicable profile. Review direct shipped normal dependencies and the union of workspace normal closures, including xtask, against the current budget/cap; keep all-target output separate and uncapped. Append the actual Measurements rows; do not reuse earlier estimates as new facts. A profile absent from Cargo is future work, not a silently successful run.
4. Record resolution time, actual Cargo/resolver version, command, UTC cutoff and primary release dates for every registry package in the committed lock. Keep direct requirement floors equal to the reviewed catalog rows; the lock selects the newest compatible release that clears the cutoff. Check every declared floor and locked version against the 14-day policy. Tool/action adoption uses the newest qualifying release. Historical dates in the tables need actual corroboration. If the nightly flag fails, retain its failure and the standard-Cargo fallback/downgrade evidence. Populate Young lockfile entries for every young result; only an explicitly owner-approved security exception may be adopted before it clears.
5. Bind review conclusions to those exact bytes and outputs. Any relevant source, lock, pin, feature or evidence change requires renewed review. Security/cooldown exceptions, licence exceptions, network changes and the AI direct-crate threshold retain their existing owner gates. Do not register a partial DEPS command, lock verifier or baseline helper for this work order.

The full automated dependency checker and its fault controls remain `later-dependency-checks`; exact bounded capture/replay and bootstrap remain `later-lock-replay`. They are not claimed passed, installed or reproducible by this manual evidence. The present nightly-only `[lock]` has `replay = None` in the merged reader and is not an error. Explanatory configuration comments about future replay grant no current capability.

### Deferred replay contract

The following retained contract belongs solely to `later-lock-replay` (AD-24). It is not part of current `just lock`, initial adoption, `just check` or weekly verification; no limited replacement verifier is being built. On rescheduling, implement and test all of it before activating a clean replay result.

**Deferred replay contract — building the lock tool.** After `later-lock-replay` is implemented, normal `just lock` builds or reuses xtask from an isolated copy of a known consistent committed baseline using that baseline's pinned stable toolchain and `cargo build --frozen -p xtask`. Its tool-source and locked-graph provenance must match before reuse. It runs the resulting helper directly against the invocation workspace; edited target manifests never participate in bootstrapping. Missing baseline inputs, dependencies or local toolchain refuse with exit 2, without implicit online resolution or target mutation. Bootstrap files/cache are separate from the capture cache and never enter its snapshot. While initially introducing the capture command, build the new serde_json/std helper before editing manifests; that ignored binary is preparation evidence, not a delivered artifact or the normal post-merge recipe.

**Deferred recorded resolution and replay.** `[lock]` in `.config/tools.toml` holds `replay_schema = 1`, `mode` (`publish-time` or `stable-fallback`), exact `resolver`, `cutoff`, `inputs_sha256`, `snapshot` (repository-relative path) and `snapshot_sha256`. The input digest covers sorted manifest paths/bytes and Cargo resolution configuration, excluding the replay record itself. `snapshot` names an immutable public registry-cache archive under `.config/lock-inputs/`, containing only the crates.io index entries and candidate crate archives consulted by this resolution, with their original registry identity, checksums and publish dates. Capture the initial stable candidates before precise downgrades. Exclude credentials and all unrelated Cargo-home files. A bounded manifest lists each cache path and full hash; reject traversal, unknown entries and mismatches. The same snapshot supplies both resolution modes, including precise security overrides.

`[[lock.adjustment]]` rows are ordered and contain `package` (name plus old version), `version`, and `reason` (`cooldown` or `security`). A security row also requires the advisory id and the owner-approval commit plus repository-relative approval-record path/hash. The public record says only that the exception was approved for this input digest, candidate/version, cutoff and advisory; it contains no person or tracker address. The owner adds that approval in the resolution pull request. Verification checks the approval bytes and binding; an adjustment without them fails.

`just lock-verify` uses an empty temporary checkout and isolated Cargo cache, installs only the recorded snapshot inputs and exact resolver, and replays the recorded generate-lockfile command offline followed by the ordered precise updates offline. It never seeds the run with the candidate Cargo.lock, uses today's registry, or chooses a mode by trying flags again. Publish-time uses the recorded cutoff; fallback uses its retained initial candidates and downgrade list. Residual young entries retain the existing fallback table rule. Compare the resulting lock byte for byte and check the cutoff is at least 14 days before HEAD's committer time. Missing replay inputs/resolver refuse, never silently re-resolve. A fresh resolution captures a fresh snapshot; PR and weekly checks use the identical replay command. This is dependency automation in xtask, not a product network path.

### The monthly lock refresh

A `lock-refresh` card runs once a month. It is `auto` when the checks below pass, and the owner reads it in the week's merged work. The card:

1. Runs `just lock` and reads the `Cargo.lock` diff: new crates, jumps in major or minor version, and any new direct crate. A direct crate that is not in this document stops the card.
2. Runs both locked cargo-deny shapes, advisories and standard committed-lock builds/tests, then obtains renewed exact-source MAX/JEV review under [Review evidence](#review-evidence).
3. Counts direct and transitive crates for each profile and adds a row to [Measurements](#measurements). A transitive count above the cap of its profile stops the card until the owner decides.
4. Opens a pull request. When it also bumps a pin in this document, both change together. A new direct crate past the 15th of the AI build makes the card one whose Review is `owner`.

### Planned replacements

Each of these removes a moving part. The trigger is in AD-24, and the steps are in [toolchain-bump.md](../runbooks/toolchain-bump.md).

| Today | Replaced by | Trigger |
|---|---|---|
| The nightly in `just lock` | `[registry] global-min-publish-age = "14 days"` in `.cargo/config.toml` | Rust 1.100 is pinned |
| `--remap-path-prefix` flags for the workspace, vendor and `CARGO_HOME` paths (R2) | `trim-paths` | Rust 1.101 is pinned |
| `calamine` 0.36.1 (before `extract-xlsx-sheets`) | `calamine` 0.38.0 on `zip` 9 (shipped with `extract-xlsx-sheets`) | Done with `extract-xlsx-sheets` |
| `cargo-cyclonedx` | Another SBOM generator | IT requires CycloneDX 1.6, or `cargo-cyclonedx` goes 12 months without a release |
| `rustc` 1.99.1 | The newest minor at least 14 days old | At most every 12 weeks, as its own card. The next candidate is 1.100, after Day 30 |

## Shipped runtime crates

All come from crates.io. The two tables below are one table split for width: the first holds the pins, the second the reasons.

### Pins

| Crate | Version (released) | Features | Used by | Licence | MSRV |
|---|---|---|---|---|---|
| `serde` | 1.0.230 (2026-12-08) | `derive` | calc, core, render, fieldbook | MIT OR Apache-2.0 | 1.71 |
| `toml` | 1.1.8+spec-1.1.0 (2026-10-09) | default | core, fieldbook, xtask | MIT OR Apache-2.0 | 1.85 |
| `csv` | 1.4.0 (2025-10-17) | default | core, render | Unlicense OR MIT | 1.73 |
| `pulldown-cmark` | 0.13.6 (2026-10-30) | `default-features = false`, `html` | core, render, xtask | MIT | 1.71.1 |
| `unicode-normalization` | 0.1.25 (2025-10-30) | default | core | MIT OR Apache-2.0 | 1.36 |
| `sha2` | 0.11.0 (2026-03-25) | `default-features = false` | core, xtask | MIT OR Apache-2.0 | 1.85 |
| `rust_decimal` | 1.43.0 (2026-09-02) | `default-features = false`, `std` | calc | MIT | 1.67.1 |
| `askama` | 0.16.1 (2026-09-04) | `default-features = false`, `derive`, `std` | render | MIT OR Apache-2.0 | 1.88 |
| `serde_json` | 1.0.157 (2026-12-07) | default | render, fieldbook, xtask | MIT OR Apache-2.0 | 1.71 |
| `clap` | 4.6.7 (2026-09-14) | `default-features = false`, `std`, `derive`, `help`, `usage`, `error-context`, `suggestions` | fieldbook, xtask | MIT OR Apache-2.0 | 1.85 |
| `rust_xlsxwriter` | 0.101.0 (2026-10-20) | none (the default set is empty); never `zlib` | render | MIT OR Apache-2.0 | 1.88 |
| `calamine` (`extract-xlsx-sheets`) | 0.40.0 (2026-12-07) | `default-features = false`; never `chrono`, `dates` or `picture` | core | MIT | 1.89 |
| `zip` (`extract-xlsx-sheets`) | 9.0.5 (2026-10-17) | `default-features = false`, `deflate` | core, xtask; render and fieldbook (tests) | MIT | 1.88 |
| `embed-resource` (R2) | 3.0.12 (2026-10-06) | default | `fieldbook` `build.rs`, Windows only | MIT | 1.76 |
| `windows-sys` (`windows-facts`) | 0.61.2 (2025-10-06) | `default-features = false`, `Win32_Foundation`, `Win32_Security`, `Win32_Security_Authorization`, `Win32_Storage_FileSystem`, `Win32_Storage_CloudFilters`, `Win32_System_Com`, `Win32_System_RemoteDesktop`, `Win32_System_Threading`, `Win32_UI_Shell` | `fieldbook-win`, in `src/sys.rs`; Windows only | MIT OR Apache-2.0 | 1.71 |
| `object` (`core-policy`) | 0.40.0 (2026-08-01) | `default-features = false`, `read_core`, `elf`, `pe` | `xtask`, in `binscan`; not shipped | MIT OR Apache-2.0 | 1.85 |
| `flate2` (`raw-edition`) | 1.1.10 (2026-08-28) | `default-features = false`, `zlib-rs` | `xtask`, in `edition_raw`; not shipped | MIT OR Apache-2.0 | 1.67 |
| `ureq` (AI build) | 3.4.2 (proposed; lands with `net-stack-spike`) | `rustls-no-provider`, `platform-verifier`; optional | `fieldbook`, in `io/net`; AI build only | Confirmed by the spike | Confirmed by the spike |
| `rustls` (AI build) | 0.23.45 (proposed; lands with `net-stack-spike`) | `std`, `tls12`, `custom-provider`; optional | `fieldbook`, in `io/net`; AI build only | Confirmed by the spike | Confirmed by the spike |
| `rustls-graviola` (AI build) | 0.4.0 with `graviola` 0.4.1 (proposed; lands with `net-stack-spike`) | optional | `fieldbook`, in `io/net`; AI build only | Confirmed by the spike | Confirmed by the spike |

`sha2` 0.11 output has no `{:x}` formatting: use `fieldbook_core::hex::lower`. `askama` 0.16 custom filters use `#[askama::filter_fn]`. `rust_xlsxwriter` 0.101.0 brings `zip ^9.0` with only `deflate`, so the graph holds one `zip`, and the lock now takes 9.9.0, the newest release that cleared the cooldown when it was resolved. `zip-advisories` moved `zip` to 9 and `rust_xlsxwriter` to 0.101.x, which closes the five advisories that named `zip` 8.6.0; `calamine` 0.37.0 was the first release on `zip` 9, `extract-xlsx-sheets` pinned `calamine` 0.38.0, and the advisory lock refresh bumped `calamine` to 0.40.0 (clearing RUSTSEC-2026-0628) along with `serde` 1.0.230 (replacing yanked 1.0.229) and `serde_json` 1.0.157 (clearing RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659). `object` is the one row here that no shipped crate uses: only `xtask` (`binscan`, from `core-policy`) depends on it, so it is not among the 12, 14 and 17 below and review does not count it as a direct shipped crate.

That is 12 direct shipped crates at Day 1 in the silent build, 14 with the two rows marked `extract-xlsx-sheets` and still 14 at R2; one of the 12 is `windows-sys`, which only `fieldbook-win` uses. The AI build adds the three proposed rows: 17, past the review trigger of 15 (a direct crate of the AI build past the 15th needs a card whose Review is `owner`, which `extract-xlsx-sheets` is). The three rows are proposals until `net-stack-spike` has run: the card proves the stack on Linux and Windows, repeats the transitive counts, edits `deny.toml` and moves the rows out of "proposed". Proposed pins: `ureq` 3.4.2, `rustls` 0.23.45, `rustls-graviola` 0.4.0 (`graviola` 0.4.1) in Cargo.toml, plus transitive `rustls-platform-verifier` 0.7.1 via `ureq`, all to be confirmed at the spike; `just lock` decides the real pins.

The source of the Bridge token's random bytes is decided by `net-stack-spike`. A `getrandom` row is added by that card only if it chooses the crate, and increases the measured runtime count beyond the listed 17; it is not already included. `embed-resource` is a build dependency and adds no direct shipped crate.

### Justification

| Crate | Why it is needed | Alternatives considered | Maintainer health |
|---|---|---|---|
| `serde` | The typed schema for front matter, register rows and test cases. The serde types are the schema (AD-09) | No practical alternative; hand-written parsers rejected | An individual and a publish team own it; the most widely used crate in the graph |
| `toml` | Front matter, `corpus.toml`, test cases. Its `display` support lets `new` write valid TOML | `toml_edit` (keeps comments but is larger and not serde-first); `basic-toml` (reduced feature set). `fmt` never rewrites front matter, so losing comments is accepted | A team owns it, under the same organisation as `toml_edit`; frequent releases |
| `csv` | RFC 4180 registers read and written with serde | `csv-core` (lower level); a hand parser (quoting rules are easy to get wrong); `polars` (far larger) | One owner; mature and stable; releases are rare by design |
| `pulldown-cmark` | CommonMark with source offsets and the broken-link callback that reads citations | `comrak` (rejected: larger tree, more dependencies); `markdown` (a different event model) | Three owners; steady releases |
| `unicode-normalization` | NFC for `fmt` and paths, NFKC for the tokenizer and the quote match | `icu_normalizer` (needs far more data and code); no hand-written substitute is safe | Five owners in the `unicode-rs` organisation; slow, steady updates that follow Unicode |
| `sha2` | SHA-256 of originals, editions and allowances, the audit journal chain and the backup manifests | `ring` (C and assembly); a hand-written SHA-256 (an audit burden); the `sha256` wrapper crate | Maintained by the RustCrypto organisation team; active |
| `rust_decimal` | Exact decimal arithmetic and rounding strategies for money (AD-14) | `bigdecimal` (arbitrary precision, heavier); `fastnum`; integer minor units (rejected in AD-14) | One owner; steady releases |
| `askama` | Compile-checked HTML templates with escaping | `maud` (macros instead of template files); `tera` and `minijinja` (templates checked at run time); a generic site generator (AD-12) | An organisation team with several owners; active |
| `serde_json` | Search index and Handoff payloads, `--json` reports, golden vectors; in `fieldbook` also model requests and replies, MCP messages and the chat Bridge's bodies | `miniserde` (fewer features); a hand-written writer (escaping bugs) | The same owners as `serde`; very active |
| `clap` | CLI parsing, help, the generated CLI reference, and the test that parses every command chip | `lexopt` and `pico-args` (no derive, no generated help); `argh`; `bpaf` | Two teams own it; very active |
| `rust_xlsxwriter` | `registers.xlsx` and the templates, written deterministically with a fixed creation time | `umya-spreadsheet` (reads and writes, heavier); hand-written OOXML over `zip` (fidelity risk); `calamine` (a reader, used for `xlsx-sheets`; see its row) | One owner, who also wrote the Python library it follows. The risk is a single maintainer |
| `calamine` (`extract-xlsx-sheets`) | The reader of the `xlsx-sheets` method. It gives the value a `.xlsx` or `.xlsm` workbook stored in each cell, one cell at a time, and says whether the cell has a formula, without evaluating one, opening a macro project or following a link. Pure Rust, no feature on | `umya-spreadsheet` (reads and writes; far larger); a reader written over `zip` (shared strings, date styles and shared formulas are easy to get wrong, and it would be a second parser to review); `rust_xlsxwriter` (writes only) | Three owners; a release every one to two months since mid-2025; first published in 2016. It parses files from outside, so the card bounds the file, what it unpacks and the cells it reads, and fuzzes the extractor |
| `zip` (`extract-xlsx-sheets`) | Opens the package of a workbook to count what it inflates to and to read its calculation setting and its link parts, which `calamine` does not expose. The same crate writes the edition zips (`xtask`) and `rust_xlsxwriter` brings it, so one version serves all three | A hand-written zip reader (an attack surface of its own) | Two owners; major versions arrive often, so the pin is exact in intent |
| `embed-resource` (R2) | VERSIONINFO and the manifest of `fieldbook.exe`. It is the only crate that may bring in `cc` | `winres` and `winresource`; a hand-written `build.rs` calling `rc.exe` | One owner; small and stable. It runs only at build time, only on Windows |
| `windows-sys` (`windows-facts`) | The Windows facts the program reads and no other crate may: the known folders, the logon account, group membership, interactive logons, who can write to a folder, reparse, sync-root and network places, and the not-indexed mark. Raw bindings with no build script and no C. Only `fieldbook-win` uses it, and the first-party `unsafe` code is in one file of that crate, `src/sys.rs` | `windows` (safe wrappers, but a much larger graph); `winapi` (no longer maintained); hand-written `extern` blocks (the same unsafe code, with the link names written by hand); the environment variables `USERNAME` and `ProgramData` (PL-03 forbids that route, and a variable is not the process token) | The `windows-rs` project of Microsoft; several owners; frequent releases. It brings one crate, `windows-link` |
| `object` (`core-policy`) | Reads the imported function names of a built ELF or PE for `xtask binscan`, which fails a build that imports a network, process-start or clipboard call. Only `xtask` uses it; no shipped crate depends on it. With the features of the Pins row its only dependency is `memchr`, which `zip` and `pulldown-cmark` already bring | `goblin` (a larger graph); one crate for each format, such as `elf` and `pelite` (two parsers to review); a hand-written reader of the import tables (a parser for one scan, with faults of its own) | Two owners; a release every few months, 0.40.0 in August 2026. It reads the binary of our own build, not input from outside |
| `flate2` (`raw-edition`) | Inflates the Flate streams of each PDF original that `xtask edition-raw` ships, only to count the PDFs that hold an embedded file, so the raw transfer statement can state that count. Attachment entries sit inside compressed object streams, so a scan of the raw bytes finds none. Only `xtask` uses it; `zip` already brings the same version | A hand-written inflater (a decompressor of our own to review); a PDF crate such as `lopdf` (a full parser and a larger graph); fixed text naming the PDFs (goes stale with the next edition) | Owned by the `rust-lang` organisation; steady releases. It reads public PDF originals at home, with a cap on what each stream may inflate to |
| `ureq` (AI build, proposed) | A blocking HTTPS client for one request and one reply; no async runtime. In `io/net` only, behind feature `net` | `reqwest` and `hyper` (async, larger, C paths); `curl` (C); `minreq` (a smaller feature set, no platform certificate store); a hand-written client (TLS and HTTP framing are not written in-house) | A small team; frequent releases. To be confirmed at the spike |
| `rustls` (AI build, proposed) | TLS in Rust with no C of its own. In `io/net` only, behind feature `net` | `native-tls` (OpenSSL on Linux); `openssl` (C) | A funded team; frequent releases |
| `rustls-graviola` (AI build, proposed) | The crypto provider with no C and no `cc`. In `io/net` only, behind feature `net` | `ring` and `aws-lc-rs` (C and assembly through `cc` or CMake); `rustls-rustcrypto` (experimental) | A single maintainer; young. The spike runs it on Windows MSVC, with schannel on `cfg(windows)` as the fallback |

Maintainer health was read from the crates.io owner lists and release histories when the pins were set. Re-read it at each lock refresh and change a row when it has changed.

### Transitive crates worth knowing

| Crate | Brought by | Note |
|---|---|---|
| `flate2` 1.1.10 | `zip` with `deflate`; also a direct `xtask` dependency (Pins) | Uses the `zlib-rs` backend |
| `zlib-rs` 0.6.8 | `flate2` | Pure Rust; licence Zlib, on the allowlist |
| `zopfli` | `zip` with `deflate` | Pure Rust; Apache-2.0. The lock takes 0.8.3 because 0.8.4 was younger than 14 days when pinned |
| `crc32fast`, `memchr` | `zip` (`memchr` also `pulldown-cmark`, and `object` in `xtask`) | Pure Rust |
| `indexmap` | `zip` | Arrives through `zip`; not a direct dependency (see Rejected) |
| `typed-path` | `zip` | Its licence for the version the lock takes was not verified when the pins were set. `cargo deny check licenses` decides at the first lock card |
| `constant_time_eq`, `zeroize`, `zeroize_derive` | `zip` 9.9.0 | Added as required normal dependencies of `zip` from 9.5.0 onward; `zeroize_derive` also pulls `syn` 2.0.119 into the normal closure. Pure Rust; licences on the allowlist |
| `quick-xml`, `encoding_rs`, `codepage`, `atoi_simd`, `fast-float2`, `byteorder`, `log`, `cfb`, `fnv`, `uuid`, `web-time` | `calamine` | The cell reader's parsers; `calamine` 0.39.0/0.40.0 replaced its internal CFB reader with `cfb` (`0.17.0`), which brings `fnv`, `uuid` and `web-time`. Pure Rust; all licences on the allowlist |
| `rustls-platform-verifier` 0.7.1 | `ureq`, through its `platform-verifier` feature; AI build only | Checks server certificates against the operating system's store, so a TLS-inspecting gateway that IT trusts works. Not named in `Cargo.toml`. One of the crates that `deny.toml` lets depend on `rustls` |
| `windows-link` | `windows-sys`; Windows target only | Raw link declarations; pure Rust, no build script |

## Test-only and dev-only crates

None of these is shipped. They are not counted in the budget of 15.

| Crate | Version (released) | Features | Where | Licence | MSRV | Why | Maintainer health |
|---|---|---|---|---|---|---|---|
| `insta` | 1.49.0 (2026-10-03) | `default-features = false` | dev-dependency | Apache-2.0 | 1.66 | Snapshot tests of pages and diagnostics, without `cargo-insta` | Two owners; active |
| `tempfile` | 3.27.0 (2026-03-11) | default | dev-dependency | MIT OR Apache-2.0 | 1.63 | Temporary trees for CLI tests and negative controls | One owner; very widely used, stable |
| `proptest` | 1.12.0 (2026-10-10) | `default-features = false`, `std` | dev-dependency | MIT OR Apache-2.0 | 1.88 | Properties for `fieldbook-calc` and the tokenizer; the Bridge `read_request` property test (P5) | An organisation team plus two owners; steady |

`zip` is not in this table: `fieldbook-core` uses it for `xlsx-sheets`, so it has a row under Pins. `xtask` (the deterministic edition zips) and the render tests (the xlsx read-back) use the same version. The default `zip` features pull in many compressors and an encryption stack; `default-features = false` with `deflate` keeps the graph to pure Rust.

## Developer tools

Pins and checksums live in `.config/tools.toml`. `cargo xtask setup` installs them, from outside the repository, with `cargo install --locked`. The one line in the README is `cargo install --locked just@1.58.0`. `gitleaks` is a release binary whose SHA-256 is checked before it is installed. poppler is the exception: it comes from the operating system's package manager and is pinned and checked, not installed, by xtask.

| Tool | Version (released) | Joins | Note |
|---|---|---|---|
| Rust toolchain | 1.99.1 (2026-10-15) | Now | Pinned in `rust-toolchain.toml` with `rustfmt` and `clippy` |
| Rust nightly | nightly-2026-10-08 | Now | `just lock` only; it resolves and never builds. Retired when 1.100 is pinned |
| `just` | 1.58.0 (2026-08-03) | Now | 1.59.0 was younger than 14 days when pinned |
| `cargo-nextest` | 0.9.148 (2026-10-08) | Now | 0.9.149 was younger than 14 days when pinned |
| `cargo-deny` | 0.20.2 (2026-07-09) | Now | |
| `typos-cli` | 1.51.1 (2026-10-06) | Now | |
| `gitleaks` | 8.30.1 (2026-03-21) | Now | Release binary, SHA-256 checked; `install-action` has no manifest for it |
| poppler (`pdftotext`, `pdfinfo`) | 26.10.0 (2026-10-04) | Card `extract-and-locators` | Home only, from the operating system's package manager, never in CI. `pdftotext` makes the page text and `pdfinfo` reads page counts in the home drill. Pinned in `.config/tools.toml` under `[poppler]`; `extract` records the version it ran in `extraction.toml`. On a different version it warns, naming both on standard error, extracts anyway and records the version it used; `check` still fails when a quote no longer matches its page text |
| Headless Microsoft Edge | The version on the GitHub-hosted runner image; where Edge is not installed, Chromium from the operating system's package manager | Card `edge-harness` | Runs the page harness. Not installed by us and not pinned. Edge is the target and the harness looks for it first; the Linux home machine and the self-hosted runner of the `corpus` job carry only Chromium, so there the harness falls back to Chromium (`chromium`, `chromium-browser`) and names the browser that ran |
| `proptest` | See above | Now | Dev-dependency of `fieldbook-calc` and `fieldbook-core` since card `day30-proptest` |
| `cargo-cyclonedx` | 0.5.9 (2026-03-19) | Day 60 to 75 | Emits CycloneDX 1.3 to 1.5, so pass `--spec-version 1.5` |
| `cargo-about` | 0.9.2 (2026-08-18) | Day 60 to 75 | Licence notices |
| `cargo-mutants` | 27.1.0 (2026-06-02) | P5 for the gate, Day 90 for the report | A gate on the label, policy, egress and authorisation modules of `fieldbook-core`, with an owner-reviewed skip file for mutants that change no behaviour, and a report only on `fieldbook-calc` (`mutation-report`) |
| `cargo-auditable` | 0.7.7 (2026-10-02) | R2 | Embeds the dependency list in the exe |
| BinSkim | 4.4.9.13 (2026-10-06) | R2 | Checks the Windows binary |
| `cargo-fuzz` | 0.13.2 (2026-06-09) | R2 | Bounded PR smoke and scheduled citation and Bridge parser runs |
| Rust nightly for fuzzing | nightly-2026-10-08 | R2 | Separate `[fuzz] toolchain` pin; builds only the fuzz targets |

axe-core joins at Day 90 as a test-only tool; this document gains its row, with a version, in that card.

### Agent aids outside the repository

Some tools help the coding agent or the owner and never touch the product. They live in the agent's own configuration on the owner's machine, or they are reference for a row of the Later table in AD-24 (the table in [ADR 0001](../decisions/0001-foundation.md#ad-24-what-is-not-built-yet-later)). Nothing about them is installed or committed here, and they are not dependencies: the dependency checks and the "row in the same pull request" rule do not apply to them. Three limits hold. They add no code, crate or file to the product, an edition or CI. A `.serena/` folder is never committed. An agent narrative is not execution, release-date or source proof. Required MAX/JEV review assesses the exact source and actual recorded Cargo/cargo-deny/release evidence; it cannot replace those outputs or claim a deferred control passed.

Status is one of: **used now** (a dev aid in use at home), **candidate adapter** (a tool that could sit behind a port on its trigger, run as a separate local service or process, never linked), **candidate for work after IT**, **reference only** (ideas, never a dependency) or **replaced**. A candidate names its port and the slug of the Later row that schedules it. Code that a licence bars (GPL, AGPL, noncommercial, unlicensed) is reference only and never a dependency.

| Tool | Status | Role and plug point | At home now / at work after IT |
|---|---|---|---|
| Serena | Used now | Symbol navigation for the coding agent | At home, not shipped. The application is GPL-3.0-or-later and is never linked. AGENTS.md tells the agent to use its symbol tools and never to commit a `.serena/` folder |
| Understand-Anything | Used now, on trial | A repository orientation graph for the agent | At home, on the Rust workspace. Removed if it shows no gain under SM-01 in ADR 0001 |
| OpenUI | Used now | Design time only, through the `openui-design` skill; never shipped | At home, for design |
| The shared agent skills (`codebase-design`, `domain-modeling`, `tdd`, `openui-design`) | Used now | Design, domain modelling, test-first work and interface design, listed in AGENTS.md | At home, in the agent's own configuration |
| A public agent-skills collection | Replaced | The owner's shared skills cover the same ground | At home, as the shared skills |
| Paperclip | Reference only | Agent dispatch | A pilot only when queue wait is the longest part of card time for two weeks |
| OpenViking | Reference only | None. AGPL: never linked, copied or shipped; at most a consumer of `fieldbook mcp` | At home only, as a separate service |
| WeKnora | Candidate adapter | `IndexPort`, `Classifier` and `Correlator`, as a local service over loopback (`later-semantic-search`) | At home now; its six trial checks become the conformance cases. At work after IT approves a runtime |
| System One Adapter | Candidate adapter | `DecidePort` over `ModelPort` (`later-decision-adapters`) | At home once the Model port exists (MIT) |
| Jev/TypeSafe | Candidate adapter | `DecidePort` (`later-decision-adapters`) | After its hosted terms are checked and an endpoint is approved |
| invoice2data, Docling | Candidate adapters | `Extractor` in `xtask`, writing the staging folder (`later-docx-import`, `later-pdf-native-ocr`) | At home after a measured gap, in `xtask`. On a company device: the program's own `Extractor` methods (core, no new crate) or a reviewed adapter under the same port that writes into the company store's `sources\text\`, on a card whose Review is `owner` (`later-pdf-native-ocr`) |
| openpyxl | Replaced | Replaced by the core method `xlsx-sheets` (`extract-xlsx-sheets`), which reads a workbook inside the program, at home and on a company device | Reference |
| Company data-source connectors | Candidate for work after IT | A `Pull` adapter in the port registry (`later-company-source-read`), behind `GuardedPull`, built only with the feature `net-pull`, which its own card adds. A connector that drives a web form and not a supported interface is not used as a base | The company approves each connection and names a service account. Credentials come from the Windows credential store through the `Secrets` port, and are never in a repository, a file or the company store |
| Laravel, Filament | Candidate for work after IT | The workspace application (`later-workspace-ui`) | Reference now; a candidate when the workspace application is scheduled |
| Metabase | Candidate for work after IT | A feed over the owner's own data (`later-dashboards`) | Reference now. AGPL: a separate service on a read-only role |
| XlsxWriter | Replaced | Replaced by `rust_xlsxwriter` | Reference |
| Finance workflow prompts (Apache-2.0) | Reference only | The finance modules (`later-finance-eac-evm`, `later-finance-cash-irr`, `later-finance-ma`) | Deferred until a finance module is scheduled |
| EVM-analysis, M&A-analysis | Reference only | None. No licence; ideas only. The EVM sample's defect is the calculation case CALC-04 | |
| ERPNext, MIS Builder, cost-core | Reference only | None. GPL, AGPL and noncommercial terms bar linking or shipping | |
| awesome-dashboard | Reference only | None. No blanket licence; ideas only | |
| Other finance libraries | Reference only | The finance modules, when scheduled | Deferred until their module |

An adapter that comes from this table meets the conformance suite of its port, keeps the sources of what it returns, and has every model call in the audit journal. AGPL and GPL tools run as separate local services or processes and never as linked code.

## Deployment tools

Used only by the hosted-edition deploy step ([ADR 0007](../decisions/0007-hosted-edition.md)). They are never in the product, an edition, a Cargo graph or `.config/tools.toml`, and they are installed on the runner for the length of one job. The cooldown applies as for the other tools: the newest release at least 14 days old.

| Tool | Version (released) | Joins | Note |
|---|---|---|---|
| `wrangler` | 4.153.0 (2026-10-26) | Card `hosted-deploy` | Deploys the staged edition as Worker static assets; deploy-time only. Pinned exactly in `deploy/package.json` with an integrity-hashed `deploy/package-lock.json` (lockfile version 3), installed with `npm ci --ignore-scripts`. 4.154.0 was younger than 14 days when pinned. Every one of the 91 locked packages was at least 14 days old when pinned (`npm view <package>@<version> time`); `overrides` hold `semver` at 7.8.5 and `tslib` at 2.8.1 because 7.8.6 (2026-11-02) and 2.9.1 (2026-10-30) were younger. Metrics are off (`WRANGLER_SEND_METRICS=false`). The deploy token can write Worker scripts and nothing else |
| Node.js | 22.23.4 (2026-10-20) | Card `hosted-workflow` | Runs `wrangler` (which needs 22 or later). The workflow installs this exact version with `actions/setup-node`; the record narrows the Node and npm rejections for this step only ([ADR 0007](../decisions/0007-hosted-edition.md)). It comes with `npm` |

## CI actions

Every action is pinned by commit SHA. The workflow line reads `uses: owner/name@<sha> # <version>`, and the SHA must be the commit the version tag points to. The workflow token is read-only.

| Action | Version (released) | Commit SHA | Note |
|---|---|---|---|
| `actions/checkout` | v7.0.1 (2026-07-20) | `3d3c42e5aac5ba805825da76410c181273ba90b1` | |
| `Swatinem/rust-cache` | v2.9.3 (2026-10-20) | `d1527c8f67ef9af357290475d4af4b0fab8f12e0` | Saves the cache on `main` only |
| `taiki-e/install-action` | v2.90.5 (2026-11-15) | `ab49d3c64680143e184118bed66a46419fc15519` | Installs the pinned developer tools in CI |
| `actions/setup-node` | v7.1.0 (2026-10-08) | `949feb2413d6458794dcd2491c4babbbce0c15c1` | Installs the pinned Node for the hosted deploy workflow only, with the package-manager cache off |
| `actions/upload-artifact` | v7.0.2 (2026-10-07) | `cf430e030ddbb5b0abf93d22962f4752f3646cd9` | |
| `actions/download-artifact` | v8.0.2 (2026-10-07) | `9000827ccba6bdab643e8b6fd33ac0654aef8333` | v8 fails on a digest mismatch |

There are no artifact attestations: private repositories need Enterprise Cloud for them.

## In-house instead of a crate

Each of these is small, has a test, and removes a review line for IT.

| What | Where | Replaces |
|---|---|---|
| `CivilDate`, `PartialDate`, `EffectivePeriod` and `Duration`: ISO parse, compare, add days, partial dates (`YYYY`, `YYYY-MM`) that never fill in the missing parts, and business days over a calendar that is passed in as data. No clock is read. `fieldbook-calc` owns them, because a calculation function takes a date or a period, and `fieldbook-core` re-exports them. Accounting periods and working-day calendars for EAC and EVM are data and a Later row (`later-calendar`) and widen no type | `fieldbook-calc` | `jiff`, `chrono` |
| A decimal series with a fixed number of terms for a power or a logarithm (a learning curve, fractional-year escalation, a dated rate of return), and the tolerance each case states. No float is used | `fieldbook-calc` | The maths feature of `rust_decimal`, `f64` |
| A diagnostic `Code` enum and hand-written diagnostics (`path:line:col: error[FB0102]: message`) | `fieldbook-core` | `thiserror`, `anyhow`, `miette`, `ariadne` |
| Hand-written matchers for scans, locators and the citation lexer | `fieldbook-core` | `regex` |
| A sorted `read_dir` walk | `fieldbook` (`io` module) | `walkdir` |
| Polling every 500 ms for `build --watch` (Day 30) | `fieldbook` (`io` module) | `notify`, `watchexec` |
| `hex::lower`, lower-case hexadecimal for digests | `fieldbook-core` | `hex` |
| The tokenizer and BM25F ranking in [search.md](search.md) | `fieldbook-core` | `tantivy`, `lunr`, SQLite FTS5 |
| A hash-chained audit journal, about 15 lines on `sha2` (Day 1) | `fieldbook-core` (chain), `fieldbook` (file) | A logging crate |
| A single-writer lock on the state folder, `std::fs::File::lock` (Day 1), behind the `Store` trait (`folder@1`), so a later shared store replaces the lock and not its callers. The journal chain is per writer. Record-level concurrency for several users waits for `later-shared-store` | `fieldbook` | `fs2`, `fd-lock` |
| The chat Bridge: a loopback listener over `std::net` with fixed limits (AI build with `bridge`, Day 90) | `fieldbook`, `io/net/bridge.rs` | `hyper`, `tokio` |
| `fieldbook mcp`: a synchronous JSON-RPC loop over standard input and output, about 400 lines on `serde_json` (Day 30) | `fieldbook`, feature `mcp` | An MCP SDK |

## Rejected crates

| Rejected | Instead | Why |
|---|---|---|
| `jiff`, `chrono` | `CivilDate` | Only civil dates are needed, and none is read from the clock for output |
| `thiserror`, `anyhow`, `miette`, `ariadne` | Hand-written diagnostics | Diagnostics have a fixed format and stable codes |
| `regex` | Hand-written matchers | The shapes are few and fixed; no engine to review |
| `walkdir`; `notify` | Sorted `read_dir`; polling | Output order must be deterministic; no background processes |
| `schemars` | Generated docs | The serde types are the schema until a second implementation reads the Corpus |
| `scraper` | Tests at the source | No HTML parser dependency; axe-core joins at Day 90 |
| `comrak` | `pulldown-cmark` | Smaller tree, source offsets, fewer dependencies |
| `rusqlite`, `tantivy` | The in-memory index | Reopen on the AD-24 trigger `later-sqlite-tantivy`: search p95 above 100 ms on the laptop, an edition index above 15 MB, a company browser working set above 24 MB, building the in-memory company index in more than 5 s, or a full `check` above 60 s. The persistent adapter would sit behind `IndexPort` |
| `tracing`; `rayon` | None | Diagnostics are the output; no measured need |
| `indexmap` as a direct dependency | `BTreeMap` | Ordered output; `indexmap` still arrives through `zip` |
| `tokio` | A blocking client | A blocking client and a hand-written loopback listener are enough |
| An MCP SDK | `fieldbook mcp` | Not used. `fieldbook mcp` is a synchronous JSON-RPC loop of about 400 lines on `serde_json` |
| `reqwest`, `hyper` | `ureq` | Async HTTP stacks that need `tokio` |
| `curl` | `ureq` | Binds the C library libcurl |
| `ring`, `aws-lc-rs` | `rustls-graviola` | TLS providers that build C or assembly through `cc` or CMake. Their build tools (cc and cmake) are banned by name in `deny.toml` |
| `webpki-roots` | The operating system's certificate store | Bundled roots would ignore the inspection root that IT installs |
| `rustls-rustcrypto` | `rustls-graviola` | Experimental |

## Measurements

Card `day1-dependencies-3` records actual pre-adoption baseline row 0 without changing that lock, then expanded-graph row 1 after its first resolution; each later `lock-refresh` card adds the next row. The card `net-stack-spike` adds the first AI-profile row, and the card `core-policy` adds one silent-profile row when it adds `object`. A row gives one profile, so a refresh adds one row for the silent build and one for the AI build. The counts follow [Counting crates](#counting-crates). The rows are not edited afterwards.

| Lock refresh | Profile | Features | Direct runtime crates | Transitive crates | Notes |
|---|---|---|---|---|---|
| 0 | silent | default | 0 | 5 | Actual pre-adoption main `327d4e0`; all-target count 11 (uncapped). Its graph inputs are unchanged by the documentation-only work-order amendment. |
| 1 | silent | default | 11 | 80 | Initial adoption; all-target count 90 (uncapped). The transitive cap is 80, leaving zero headroom. AI is inapplicable while `net` is absent. |
| 2 | silent | default | 12 | 82 | Card `windows-facts`; adds `fieldbook-win` and `windows-sys` `0.61.2` (`windows-link` `0.2.1` on Windows); all-target count 92 (uncapped), `cargo tree --workspace -e normal` union 64 (62 Linux, 64 Windows, 65 `--target all`). AI is inapplicable while `net` is absent. |
| 3 | silent | default | 12 | 83 | Card `core-policy`; adds `object` `0.40.0` in `xtask` (`memchr` `2.8.3` already in graph); all-target count 93 (uncapped), `cargo tree --workspace -e normal` union 66 (64 Linux, 66 Windows, 67 `--target all`). AI is inapplicable while `net` is absent. |
| 4 | silent | default | 12 | 84 | Card `zip-advisories`; `rust_xlsxwriter` `0.99.1` to `0.101.0`, `zip` `8.6.0` to `9.1.3` (one `zip`), `typed-path` `0.12.3` to `0.13.0`; the one new pair in the closure is `getrandom` `0.4.3`, which `zip` 9.1.3 takes on every non-wasm target (it was in the lock already). Metadata closure 82 Linux, 83 Windows, union 84, within the silent cap of 100, raised from 80 in the Policy before this row was added. All-target count 97 (uncapped; 93 on the same basis in row 3). `cargo tree --workspace -e normal --target all` 76 (67 on main, the figure of row 3). AI is inapplicable while `net` is absent. |
| 5 | silent | default | 12 | 85 | Card `day30-proptest`; adds `proptest` `1.12.0` as a dev-dependency of `fieldbook-calc` and `fieldbook-core` (8 new registry packages, see [Day 30 proptest evidence](#day-30-proptest-evidence)). The metadata closure is 83 Linux, 84 Windows, union 85: the one crate above row 4 is `rand_core` `0.10.1`, an optional dependency of `getrandom` `0.4.3` that `cargo metadata` shows once `proptest` enables a `getrandom` feature, and no normal build compiles it (`cargo tree --workspace -e normal --target all` is 76, the figure of row 4, and `cargo tree -e normal -i rand_core@0.10.1` finds nothing). Within the silent cap of 100. All-target count 98 (uncapped; 97 in row 4), the one new pair again `rand_core` `0.10.1`. AI is inapplicable while `net` is absent. |
| 6 | silent | default | 12 | 85 | Card-less maintenance pull request `pulldown-cmark-advisory`; `pulldown-cmark` `0.13.5` to `0.13.6`, with `js-sys` `0.3.106` to `0.3.107` and `wasm-bindgen`, `wasm-bindgen-macro`, `wasm-bindgen-macro-support`, `wasm-bindgen-shared` `0.2.129` to `0.2.130` (see [pulldown-cmark 0.13.6 evidence](#pulldown-cmark-0136-evidence)). No crate is added to or removed from the lock; only these six change version. The metadata closure counts are unchanged from row 5 (inside it only `pulldown-cmark` changes version): 83 Linux, 84 Windows, union 85, within the silent cap of 100. All-target count 98 (uncapped), unchanged. `cargo tree --workspace -e normal --target all` is 75, one fewer than row 5's 76: `once_cell` `1.21.4` leaves that tree because `wasm-bindgen` 0.2.130 no longer depends on it (a wasm32 edge, outside both graph targets; `once_cell` stays in the lock for other crates). AI is inapplicable while `net` is absent. |
| 7 | silent | default | 14 | 98 | Card `extract-xlsx-sheets`; adds `calamine` `0.38.0` (`default-features = false`, on `zip` 9.1.3 so the graph keeps one `zip`) and direct `zip` `9.0.5` (`default-features = false`, `deflate`) in `fieldbook-core`, bringing 11 newly locked crates (`atoi_simd` `0.18.1`, `byteorder` `1.5.0`, `calamine` `0.38.0`, `codepage` `0.1.3`, `debug_unsafe` `0.1.4`, `encoding_rs` `0.8.44`, `fast-float2` `0.2.4`, `multiversion_no_op` `1.0.0`, `quick-xml` `0.42.0`, `scopeguard` `1.2.0`, `simdutf8` `0.1.5`), all clearing the 14-day cooldown (`<= 2026-11-25`). Metadata normal-edge closure is 96 Linux, 97 Windows, union 98 (within the silent cap of 100; within 10 of the cap, flagged for owner review in the PR). All-target count 111 (uncapped); `cargo tree --workspace -e normal --target all` is 88. AI is inapplicable while `net` is absent. |
| 8 | silent | default | 14 | 106 | Maintenance advisory lock refresh (`calamine` `0.38.0` to `0.40.0`, `serde` `1.0.229` to `1.0.230`, `serde_json` `1.0.154` to `1.0.157`, `zip` `9.1.3` to `9.9.0`, one `zip`; see [calamine 0.40.0 and lock refresh evidence](#calamine-0400-and-lock-refresh-evidence)). Adds 12 newly locked registry packages (7 in the Linux/Windows normal closure: `cfb` `0.17.0`, `fnv` `1.0.7`, `uuid` `1.29.3`, `web-time` `1.1.0` via `calamine` 0.40.0, and `constant_time_eq` `0.6.2`, `zeroize` `1.9.2`, `zeroize_derive` `1.5.0` via `zip` 9.9.0, which also pulls `syn` `2.0.119` into the normal closure; plus 5 wasm-target packages `futures-core` `0.3.34`, `futures-task` `0.3.34`, `futures-util` `0.3.34`, `pin-project-lite` `0.2.19`, `slab` `0.4.12` via `web-time` -> `js-sys`, outside both graph targets). Metadata normal-edge closure is 104 Linux, 105 Windows, union 106, within the silent cap of 120 raised from 100 by delegated owner acceptance. All-target count 123 (uncapped); `cargo tree --workspace -e normal --target all` is 101. AI is inapplicable while `net` is absent. |

### Initial resolution evidence

The pinned `nightly-2026-10-08` resolver, Cargo `1.101.0-nightly (f3865b2a4 2026-09-29)`, resolved at the UTC cutoff `2026-10-15T19:47:16Z`. All 104 selected registry packages below were published by that cutoff. Their official sparse-index checksums and retained crate archive hashes match the committed lock. A fresh online resolution with an empty index and no candidate lock produced the same lock bytes, SHA-256 `528168515369bc8ea14c7581212e0068c05f1e4cf7d00d1fa26caa65cda9c246`. This is current cutoff re-resolution evidence; the deferred historical offline-replay capability is still unpassed.

Stable `1.99.1` locked and frozen workspace builds, both locked cargo-deny variants and workspace tests pass in the retained preparation evidence. The silent graph has 11 direct runtime crates within its budget of 12, and 80 transitive crates at its inclusive cap of 80. The uncapped all-target count is 90. A later dependency or feature change must obtain fresh counts; these measurements grant no cap increase or Windows-runtime/AI result.

| Crate | Locked version | Published (UTC) | Primary index |
|---|---|---|---|
| `anstyle` | `1.0.14` | 2026-03-13T18:59:28Z | [record](https://index.crates.io/an/st/anstyle) |
| `arrayvec` | `0.7.8` | 2026-07-02T12:44:35Z | [record](https://index.crates.io/ar/ra/arrayvec) |
| `askama` | `0.16.1` | 2026-09-04T12:10:52Z | [record](https://index.crates.io/as/ka/askama) |
| `askama_derive` | `0.16.1` | 2026-09-04T12:10:46Z | [record](https://index.crates.io/as/ka/askama_derive) |
| `askama_macros` | `0.16.1` | 2026-09-04T12:10:50Z | [record](https://index.crates.io/as/ka/askama_macros) |
| `askama_parser` | `0.16.1` | 2026-09-04T12:10:42Z | [record](https://index.crates.io/as/ka/askama_parser) |
| `autocfg` | `1.5.1` | 2026-05-22T11:03:04Z | [record](https://index.crates.io/au/to/autocfg) |
| `bitflags` | `2.13.2` | 2026-09-10T01:11:38Z | [record](https://index.crates.io/bi/tf/bitflags) |
| `block-buffer` | `0.12.1` | 2026-06-11T15:40:05Z | [record](https://index.crates.io/bl/oc/block-buffer) |
| `borsh` | `1.8.1` | 2026-08-26T20:58:11Z | [record](https://index.crates.io/bo/rs/borsh) |
| `borsh-derive` | `1.8.1` | 2026-08-26T20:58:07Z | [record](https://index.crates.io/bo/rs/borsh-derive) |
| `bumpalo` | `3.20.3` | 2026-05-22T14:59:11Z | [record](https://index.crates.io/bu/mp/bumpalo) |
| `bytes` | `1.12.1` | 2026-07-08T10:01:28Z | [record](https://index.crates.io/by/te/bytes) |
| `cfg-if` | `1.0.5` | 2026-09-16T17:36:11Z | [record](https://index.crates.io/cf/g-/cfg-if) |
| `cfg_aliases` | `0.2.2` | 2026-07-16T14:57:16Z | [record](https://index.crates.io/cf/g_/cfg_aliases) |
| `clap` | `4.6.7` | 2026-09-14T18:40:28Z | [record](https://index.crates.io/cl/ap/clap) |
| `clap_builder` | `4.6.7` | 2026-09-14T18:40:26Z | [record](https://index.crates.io/cl/ap/clap_builder) |
| `clap_derive` | `4.6.7` | 2026-09-14T18:40:23Z | [record](https://index.crates.io/cl/ap/clap_derive) |
| `clap_lex` | `1.1.1` | 2026-09-14T18:40:24Z | [record](https://index.crates.io/cl/ap/clap_lex) |
| `cpufeatures` | `0.3.1` | 2026-08-26T18:39:59Z | [record](https://index.crates.io/cp/uf/cpufeatures) |
| `crc32fast` | `1.5.2` | 2026-09-12T18:41:46Z | [record](https://index.crates.io/cr/c3/crc32fast) |
| `crypto-common` | `0.2.2` | 2026-05-19T16:01:22Z | [record](https://index.crates.io/cr/yp/crypto-common) |
| `csv` | `1.4.0` | 2025-10-17T13:56:07Z | [record](https://index.crates.io/3/c/csv) |
| `csv-core` | `0.1.13` | 2025-10-17T13:55:35Z | [record](https://index.crates.io/cs/v-/csv-core) |
| `digest` | `0.11.3` | 2026-05-03T12:54:48Z | [record](https://index.crates.io/di/ge/digest) |
| `equivalent` | `1.0.3` | 2026-10-13T23:06:49Z | [record](https://index.crates.io/eq/ui/equivalent) |
| `errno` | `0.3.14` | 2025-09-09T04:35:15Z | [record](https://index.crates.io/er/rn/errno) |
| `fastrand` | `2.5.0` | 2026-07-19T12:40:53Z | [record](https://index.crates.io/fa/st/fastrand) |
| `flate2` | `1.1.10` | 2026-08-28T04:35:22Z | [record](https://index.crates.io/fl/at/flate2) |
| `getrandom` | `0.2.17` | 2026-01-11T21:09:53Z | [record](https://index.crates.io/ge/tr/getrandom) |
| `getrandom` | `0.3.4` | 2025-10-14T17:47:36Z | [record](https://index.crates.io/ge/tr/getrandom) |
| `getrandom` | `0.4.3` | 2026-06-17T18:01:59Z | [record](https://index.crates.io/ge/tr/getrandom) |
| `hashbrown` | `0.17.1` | 2026-05-09T04:35:04Z | [record](https://index.crates.io/ha/sh/hashbrown) |
| `heck` | `0.5.0` | 2024-03-12T22:42:23Z | [record](https://index.crates.io/he/ck/heck) |
| `hybrid-array` | `0.4.15` | 2026-09-08T18:21:39Z | [record](https://index.crates.io/hy/br/hybrid-array) |
| `indexmap` | `2.14.2` | 2026-09-05T01:53:48Z | [record](https://index.crates.io/in/de/indexmap) |
| `insta` | `1.49.0` | 2026-10-03T01:12:59Z | [record](https://index.crates.io/in/st/insta) |
| `itoa` | `1.0.18` | 2026-03-20T00:12:37Z | [record](https://index.crates.io/it/oa/itoa) |
| `libc` | `0.2.190` | 2026-10-02T19:33:19Z | [record](https://index.crates.io/li/bc/libc) |
| `linux-raw-sys` | `0.12.1` | 2025-12-23T00:00:07Z | [record](https://index.crates.io/li/nu/linux-raw-sys) |
| `log` | `0.4.34` | 2026-08-22T11:44:27Z | [record](https://index.crates.io/3/l/log) |
| `memchr` | `2.8.3` | 2026-07-08T00:49:54Z | [record](https://index.crates.io/me/mc/memchr) |
| `num-traits` | `0.2.19` | 2024-05-03T21:27:39Z | [record](https://index.crates.io/nu/m-/num-traits) |
| `once_cell` | `1.21.4` | 2026-03-12T10:59:52Z | [record](https://index.crates.io/on/ce/once_cell) |
| `percent-encoding` | `2.3.2` | 2025-08-21T08:46:50Z | [record](https://index.crates.io/pe/rc/percent-encoding) |
| `ppv-lite86` | `0.2.21` | 2025-03-09T20:01:40Z | [record](https://index.crates.io/pp/v-/ppv-lite86) |
| `proc-macro-crate` | `3.5.0` | 2026-03-04T11:12:33Z | [record](https://index.crates.io/pr/oc/proc-macro-crate) |
| `proc-macro2` | `1.0.107` | 2026-07-19T00:18:25Z | [record](https://index.crates.io/pr/oc/proc-macro2) |
| `pulldown-cmark` | `0.13.4` | 2026-05-20T08:48:23Z | [record](https://index.crates.io/pu/ll/pulldown-cmark) |
| `pulldown-cmark-escape` | `0.11.0` | 2024-05-15T17:28:34Z | [record](https://index.crates.io/pu/ll/pulldown-cmark-escape) |
| `quote` | `1.0.47` | 2026-07-19T00:16:57Z | [record](https://index.crates.io/qu/ot/quote) |
| `r-efi` | `5.3.0` | 2025-06-17T09:12:38Z | [record](https://index.crates.io/r-/ef/r-efi) |
| `r-efi` | `6.0.0` | 2026-02-03T09:53:46Z | [record](https://index.crates.io/r-/ef/r-efi) |
| `rand` | `0.8.8` | 2026-08-25T07:45:50Z | [record](https://index.crates.io/ra/nd/rand) |
| `rand` | `0.9.5` | 2026-07-11T11:16:46Z | [record](https://index.crates.io/ra/nd/rand) |
| `rand_chacha` | `0.3.1` | 2021-06-09T19:46:38Z | [record](https://index.crates.io/ra/nd/rand_chacha) |
| `rand_chacha` | `0.9.0` | 2025-01-27T13:38:26Z | [record](https://index.crates.io/ra/nd/rand_chacha) |
| `rand_core` | `0.6.4` | 2022-09-15T13:23:44Z | [record](https://index.crates.io/ra/nd/rand_core) |
| `rand_core` | `0.9.5` | 2026-01-13T09:22:22Z | [record](https://index.crates.io/ra/nd/rand_core) |
| `rust_decimal` | `1.43.0` | 2026-09-02T00:43:11Z | [record](https://index.crates.io/ru/st/rust_decimal) |
| `rust_xlsxwriter` | `0.99.1` | 2026-09-14T07:22:55Z | [record](https://index.crates.io/ru/st/rust_xlsxwriter) |
| `rustc-hash` | `2.1.3` | 2026-07-02T19:13:03Z | [record](https://index.crates.io/ru/st/rustc-hash) |
| `rustix` | `1.1.5` | 2026-09-16T23:05:02Z | [record](https://index.crates.io/ru/st/rustix) |
| `rustversion` | `1.0.23` | 2026-07-07T02:10:26Z | [record](https://index.crates.io/ru/st/rustversion) |
| `ryu` | `1.0.23` | 2026-02-08T20:34:03Z | [record](https://index.crates.io/3/r/ryu) |
| `serde` | `1.0.229` | 2026-07-18T23:05:13Z | [record](https://index.crates.io/se/rd/serde) |
| `serde_core` | `1.0.229` | 2026-07-18T23:05:10Z | [record](https://index.crates.io/se/rd/serde_core) |
| `serde_derive` | `1.0.229` | 2026-07-18T23:05:07Z | [record](https://index.crates.io/se/rd/serde_derive) |
| `serde_json` | `1.0.154` | 2026-10-11T15:31:46Z | [record](https://index.crates.io/se/rd/serde_json) |
| `serde_spanned` | `1.1.2` | 2026-10-08T00:54:02Z | [record](https://index.crates.io/se/rd/serde_spanned) |
| `sha2` | `0.11.1` | 2026-10-12T18:58:22Z | [record](https://index.crates.io/sh/a2/sha2) |
| `simd-adler32` | `0.3.10` | 2026-07-14T17:42:45Z | [record](https://index.crates.io/si/md/simd-adler32) |
| `similar` | `2.7.0` | 2025-01-19T14:39:11Z | [record](https://index.crates.io/si/mi/similar) |
| `strsim` | `0.11.1` | 2024-04-02T22:18:09Z | [record](https://index.crates.io/st/rs/strsim) |
| `syn` | `2.0.119` | 2026-07-15T00:23:48Z | [record](https://index.crates.io/3/s/syn) |
| `syn` | `3.0.9` | 2026-10-12T15:04:09Z | [record](https://index.crates.io/3/s/syn) |
| `tempfile` | `3.27.0` | 2026-03-11T00:20:04Z | [record](https://index.crates.io/te/mp/tempfile) |
| `tinyvec` | `1.13.3` | 2026-09-13T23:30:12Z | [record](https://index.crates.io/ti/ny/tinyvec) |
| `toml` | `1.1.8+spec-1.1.0` | 2026-10-09T02:46:31Z | [record](https://index.crates.io/to/ml/toml) |
| `toml_datetime` | `1.1.2+spec-1.1.0` | 2026-10-08T00:54:03Z | [record](https://index.crates.io/to/ml/toml_datetime) |
| `toml_edit` | `0.25.17+spec-1.1.0` | 2026-10-09T02:46:32Z | [record](https://index.crates.io/to/ml/toml_edit) |
| `toml_parser` | `1.1.5+spec-1.1.0` | 2026-10-09T02:46:29Z | [record](https://index.crates.io/to/ml/toml_parser) |
| `toml_writer` | `1.1.3+spec-1.1.0` | 2026-10-08T00:54:04Z | [record](https://index.crates.io/to/ml/toml_writer) |
| `typed-path` | `0.12.3` | 2026-02-11T02:30:37Z | [record](https://index.crates.io/ty/pe/typed-path) |
| `typenum` | `1.20.1` | 2026-05-29T16:00:41Z | [record](https://index.crates.io/ty/pe/typenum) |
| `unicase` | `2.10.0` | 2026-10-05T13:11:23Z | [record](https://index.crates.io/un/ic/unicase) |
| `unicode-ident` | `1.0.27` | 2026-10-12T04:20:27Z | [record](https://index.crates.io/un/ic/unicode-ident) |
| `unicode-normalization` | `0.1.25` | 2025-10-30T16:06:38Z | [record](https://index.crates.io/un/ic/unicode-normalization) |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | 2025-06-10T14:23:45Z | [record](https://index.crates.io/wa/si/wasi) |
| `wasip2` | `1.0.4+wasi-0.2.12` | 2026-06-12T17:42:43Z | [record](https://index.crates.io/wa/si/wasip2) |
| `wasm-bindgen` | `0.2.129` | 2026-09-25T07:13:40Z | [record](https://index.crates.io/wa/sm/wasm-bindgen) |
| `wasm-bindgen-macro` | `0.2.129` | 2026-09-25T07:13:38Z | [record](https://index.crates.io/wa/sm/wasm-bindgen-macro) |
| `wasm-bindgen-macro-support` | `0.2.129` | 2026-09-25T07:13:36Z | [record](https://index.crates.io/wa/sm/wasm-bindgen-macro-support) |
| `wasm-bindgen-shared` | `0.2.129` | 2026-09-25T07:13:33Z | [record](https://index.crates.io/wa/sm/wasm-bindgen-shared) |
| `windows-link` | `0.2.1` | 2025-10-06T17:35:08Z | [record](https://index.crates.io/wi/nd/windows-link) |
| `windows-sys` | `0.61.2` | 2025-10-06T19:18:30Z | [record](https://index.crates.io/wi/nd/windows-sys) |
| `winnow` | `1.0.4` | 2026-07-13T14:31:41Z | [record](https://index.crates.io/wi/nn/winnow) |
| `wit-bindgen` | `0.57.1` | 2026-04-17T17:49:55Z | [record](https://index.crates.io/wi/t-/wit-bindgen) |
| `zerocopy` | `0.8.63` | 2026-10-13T20:03:04Z | [record](https://index.crates.io/ze/ro/zerocopy) |
| `zerocopy-derive` | `0.8.63` | 2026-10-13T20:01:58Z | [record](https://index.crates.io/ze/ro/zerocopy-derive) |
| `zip` | `8.6.0` | 2026-04-25T19:11:11Z | [record](https://index.crates.io/3/z/zip) |
| `zlib-rs` | `0.6.8` | 2026-09-15T13:10:00Z | [record](https://index.crates.io/zl/ib/zlib-rs) |
| `zmij` | `1.0.23` | 2026-07-13T12:58:53Z | [record](https://index.crates.io/zm/ij/zmij) |
| `zopfli` | `0.8.4` | 2026-10-11T19:45:43Z | [record](https://index.crates.io/zo/pf/zopfli) |

### Day 30 proptest evidence

Resolved with `just lock` (`cargo +nightly-2026-10-08 generate-lockfile -Zunstable-options --publish-time`, cutoff 2026-10-30T03:30:13Z UTC, stable Cargo 1.99.1 for the builds). The lock diff adds eight packages and removes none. Release dates are the `pubtime` of each record in the crates.io index; every one is older than the cutoff, so the Young lockfile table stays empty.

| Crate | Version | Released | Source |
|---|---|---|---|
| `chacha20` | `0.10.2` | 2026-08-27T17:51:13Z | [record](https://index.crates.io/ch/ac/chacha20) |
| `core_detect` | `1.0.0` | 2021-05-09T16:36:07Z | [record](https://index.crates.io/co/re/core_detect) |
| `proptest` | `1.12.0` | 2026-10-10T18:18:05Z | [record](https://index.crates.io/pr/op/proptest) |
| `rand` | `0.10.3` | 2026-09-20T06:37:47Z | [record](https://index.crates.io/ra/nd/rand) |
| `rand_core` | `0.10.1` | 2026-04-13T15:26:43Z | [record](https://index.crates.io/ra/nd/rand_core) |
| `rand_xorshift` | `0.5.0` | 2026-02-02T08:15:36Z | [record](https://index.crates.io/ra/nd/rand_xorshift) |
| `regex-syntax` | `0.8.11` | 2026-06-09T15:00:25Z | [record](https://index.crates.io/re/ge/regex-syntax) |
| `unarray` | `0.1.4` | 2022-11-30T17:09:42Z | [record](https://index.crates.io/un/ar/unarray) |

`cargo build --workspace --locked`, `cargo build --workspace --frozen`, `cargo deny --locked check bans licenses sources` and the same with `--all-features` all exit 0. The `proptest` requirement `1.12.0` with `default-features = false` and `std` equals its row, and only the `tests/` directories of `fieldbook-calc` and `fieldbook-core` use it.

### pulldown-cmark 0.13.6 evidence

Resolved with `just lock` (`cargo +nightly-2026-10-08 generate-lockfile -Zunstable-options --publish-time`, Cargo `1.101.0-nightly (f3865b2a4 2026-09-29)`, run 2026-11-13T08:57:48Z, so the cutoff is 2026-10-30T08:57:48Z UTC; stable Cargo 1.99.1 for the builds). The lock diff changes six packages and adds or removes none. Release dates are `created_at` from the crates.io API; `pulldown-cmark` `0.13.6` (2026-10-30T08:50:18Z) is the newest of all 115 registry packages in the lock and was published 7 minutes before the cutoff (14 days and 7 minutes before the resolution), so the Young lockfile table stays empty. The floor in `Cargo.toml` moves from `0.13.4` to `0.13.6` and equals the row.

| Crate | Old | New | New released (UTC) |
|---|---|---|---|
| `pulldown-cmark` | `0.13.5` | `0.13.6` | 2026-10-30T08:50:18Z |
| `js-sys` | `0.3.106` | `0.3.107` | 2026-10-30T06:15:06Z |
| `wasm-bindgen` | `0.2.129` | `0.2.130` | 2026-10-30T06:15:04Z |
| `wasm-bindgen-macro` | `0.2.129` | `0.2.130` | 2026-10-30T06:15:02Z |
| `wasm-bindgen-macro-support` | `0.2.129` | `0.2.130` | 2026-10-30T06:15:00Z |
| `wasm-bindgen-shared` | `0.2.129` | `0.2.130` | 2026-10-30T06:14:57Z |

`pulldown-cmark` 0.13.6 fixes RUSTSEC-2026-0433 (quadratic parsing of nested image wikilinks). Its source differs from 0.13.5 by one statement in `src/parse.rs` (`self.wikilink_stack.clear()` after a wikilink is built) and one wikilink test; the code runs only when `ENABLE_WIKILINKS` is set, which no crate in the workspace sets, so no render output can change. The `js-sys` and `wasm-bindgen` family are reached only through wasm-target edges (`getrandom` `0.4.3`; the lock and `cargo metadata` also list an optional `rust_decimal` `1.43.0` edge to `wasm-bindgen`), so neither graph-target closure contains them.

`cargo build --workspace --locked`, `cargo build --workspace --frozen`, `cargo deny --locked check bans licenses sources` and the same with `--all-features` exit 0, and `cargo deny --locked check advisories` no longer reports RUSTSEC-2026-0433.

### calamine 0.40.0 and lock refresh evidence

Resolved with `just lock` (`cargo +nightly-2026-10-08 generate-lockfile -Zunstable-options --publish-time`, Cargo `1.101.0-nightly (f3865b2a4 2026-09-29)`, run `2026-12-22T22:36:24Z`, so the UTC cutoff is `2026-12-08T22:36:24Z`; stable Rust/Cargo `1.99.1` for all builds and tests). The lock holds 138 registry packages (12 added, 43 version bumps, 0 removed). Release dates below are `created_at` from the crates.io API; `serde` `1.0.230` (`2026-12-08T22:29:31Z`) is the newest package in the lock and was published 6 minutes and 53 seconds before the cutoff, so every package cleared the 14-day cooldown and the Young lockfile table stays empty. Direct floors in `Cargo.toml` move to `calamine` `0.40.0`, `serde` `1.0.230`, and `serde_json` `1.0.157`, matching the Pins table.

| Crate | Change | Old | New | New released (UTC) |
|---|---|---|---|---|
| `cfb` | added | - | `0.17.0` | 2026-12-05T22:28:46Z |
| `constant_time_eq` | added | - | `0.6.2` | 2026-11-25T00:48:55Z |
| `fnv` | added | - | `1.0.7` | 2020-05-14T16:06:29Z |
| `futures-core` | added (wasm) | - | `0.3.34` | 2026-08-11T12:13:01Z |
| `futures-task` | added (wasm) | - | `0.3.34` | 2026-08-11T12:13:07Z |
| `futures-util` | added (wasm) | - | `0.3.34` | 2026-08-11T12:13:19Z |
| `pin-project-lite` | added (wasm) | - | `0.2.19` | 2026-12-02T16:29:14Z |
| `slab` | added (wasm) | - | `0.4.12` | 2026-01-31T12:59:22Z |
| `uuid` | added | - | `1.29.3` | 2026-11-17T01:19:44Z |
| `web-time` | added | - | `1.1.0` | 2024-03-01T10:51:46Z |
| `zeroize` | added | - | `1.9.2` | 2026-11-17T14:47:39Z |
| `zeroize_derive` | added | - | `1.5.0` | 2026-06-12T18:21:55Z |
| `anstyle` | bumped | `1.0.14` | `1.0.15` | 2026-12-02T19:20:24Z |
| `arrayvec` | bumped | `0.7.8` | `0.7.9` | 2026-11-28T12:52:29Z |
| `block-buffer` | bumped | `0.12.1` | `0.12.2` | 2026-12-07T11:21:22Z |
| `borsh` | bumped | `1.8.1` | `1.9.0` | 2026-12-07T16:41:19Z |
| `borsh-derive` | bumped | `1.8.1` | `1.9.0` | 2026-12-07T16:41:14Z |
| `bumpalo` | bumped | `3.20.3` | `3.20.4` | 2026-11-13T19:44:09Z |
| `byteorder` | bumped | `1.5.0` | `1.5.1` | 2026-12-01T13:36:10Z |
| `bytes` | bumped | `1.12.1` | `1.12.2` | 2026-11-17T20:58:59Z |
| `calamine` | bumped | `0.38.0` | `0.40.0` | 2026-12-07T00:15:37Z |
| `clap` | bumped | `4.6.7` | `4.6.10` | 2026-11-24T21:41:19Z |
| `clap_builder` | bumped | `4.6.7` | `4.6.10` | 2026-11-24T21:41:17Z |
| `clap_derive` | bumped | `4.6.7` | `4.6.9` | 2026-11-20T01:40:57Z |
| `clap_lex` | bumped | `1.1.1` | `1.1.2` | 2026-11-16T23:54:38Z |
| `crc32fast` | bumped | `1.5.3` | `1.5.6` | 2026-11-24T11:18:29Z |
| `errno` | bumped | `0.3.14` | `0.3.15` | 2026-11-12T09:54:35Z |
| `flate2` | bumped | `1.1.10` | `1.1.11` | 2026-11-06T09:20:41Z |
| `getrandom` | bumped | `0.4.3` | `0.4.4` | 2026-12-07T06:38:24Z |
| `hashbrown` | bumped | `0.17.1` | `0.17.2` | 2026-11-22T01:08:02Z |
| `itoa` | bumped | `1.0.18` | `1.0.19` | 2026-11-09T01:42:29Z |
| `log` | bumped | `0.4.34` | `0.4.35` | 2026-10-30T21:36:19Z |
| `memchr` | bumped | `2.8.3` | `2.8.4` | 2026-12-06T02:05:54Z |
| `nix` | bumped | `0.31.3` | `0.32.0` | 2026-11-14T19:28:01Z |
| `r-efi` | bumped | `6.0.0` | `7.2.0` | 2026-11-13T12:15:09Z |
| `rand` | bumped | `0.10.3` | `0.10.4` | 2026-11-15T13:54:26Z |
| `regex-syntax` | bumped | `0.8.11` | `0.8.12` | 2026-11-18T02:52:58Z |
| `rustc-hash` | bumped | `2.1.3` | `2.1.4` | 2026-12-04T22:49:57Z |
| `serde` | bumped | `1.0.229` | `1.0.230` | 2026-12-08T22:29:31Z |
| `serde_core` | bumped | `1.0.229` | `1.0.230` | 2026-12-08T22:29:27Z |
| `serde_derive` | bumped | `1.0.229` | `1.0.230` | 2026-12-08T22:29:05Z |
| `serde_json` | bumped | `1.0.154` | `1.0.157` | 2026-12-07T03:08:15Z |
| `serde_spanned` | bumped | `1.1.2` | `1.1.3` | 2026-11-06T13:51:59Z |
| `sha2` | bumped | `0.11.1` | `0.11.3` | 2026-11-30T15:13:54Z |
| `syn` | bumped | `3.0.9` | `3.0.10` | 2026-11-09T05:53:12Z |
| `toml` | bumped | `1.1.8+spec-1.1.0` | `1.2.3+spec-1.1.0` | 2026-11-25T01:44:12Z |
| `toml_datetime` | bumped | `1.1.2+spec-1.1.0` | `1.1.3+spec-1.1.0` | 2026-11-06T13:52:00Z |
| `toml_edit` | bumped | `0.25.17+spec-1.1.0` | `0.25.21+spec-1.1.0` | 2026-11-25T01:44:12Z |
| `toml_parser` | bumped | `1.1.5+spec-1.1.0` | `1.1.7+spec-1.1.0` | 2026-11-25T01:44:10Z |
| `toml_writer` | bumped | `1.1.3+spec-1.1.0` | `1.2.0+spec-1.1.0` | 2026-11-04T01:31:04Z |
| `winnow` | bumped | `1.0.4` | `1.0.5` | 2026-11-05T01:18:41Z |
| `zerocopy` | bumped | `0.8.63` | `0.8.66` | 2026-11-25T21:46:47Z |
| `zerocopy-derive` | bumped | `0.8.63` | `0.8.66` | 2026-11-25T21:45:40Z |
| `zip` | bumped | `9.1.3` | `9.9.0` | 2026-11-28T00:29:36Z |
| `zlib-rs` | bumped | `0.6.8` | `0.6.9` | 2026-11-24T10:21:02Z |

`calamine` `0.40.0` clears RUSTSEC-2026-0628 (legacy binary parser bounds checks); `serde_json` `1.0.157` clears RUSTSEC-2026-0649, RUSTSEC-2026-0650 and RUSTSEC-2026-0659; and `serde` / `serde_core` / `serde_derive` `1.0.230` replace the yanked `1.0.229` releases. Because `calamine` 0.39.0+ enables `zip`'s `enforce_header_consistency(true)` (which calls `stream_position()` and restores cursor positions around local-header validation), `ObservedZipReader` in `crates/fieldbook-core/src/extraction/xlsx_sheets/facts.rs` was updated to enforce the semantic ZIP allowlist strictly on `Read::read` (across `[header_start, data_end)`, keeping the 8-byte offset-0 CFBF magic probe exempt and masking bytes below `dir_start` during `ZipArchive::new`'s EOCD tail scan) rather than on pure `Seek::seek`.

`cargo build --workspace --locked`, `cargo build --workspace --frozen`, `cargo deny --locked check advisories`, `cargo deny --locked check bans licenses sources` and the same with `--all-features`, `just check`, `just scan`, `just binscan` (debug and release, after allowlisting POSIX `open` in `xtask/binscan/{silent,ai}.txt` for `getrandom` 0.4.4's Linux `/dev/urandom` fallback reached via `zip` 9.9.0), and the `scheduled_controls` advisory fixtures all exit 0.

## Young lockfile entries

Used only when `--publish-time` fails (see [The cooldown](#the-cooldown)). Empty while the flag works.

| Crate | Version | Released | Clears on |
|---|---|---|---|

## Cooldown exceptions

One row for each security fix adopted before it was 14 days old. Empty until one is adopted.

| Crate | Version | Advisory | Approved in | Dropped when |
|---|---|---|---|---|
