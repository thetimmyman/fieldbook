//! Implementation of `fieldbook ask` (`model-handoff-ask` steps 6–10, 18–21).
//!
//! **Responsibility.** Plans the active route through [`ModelPort::plan`], builds a `LabelledView`
//! for the chosen destination, assembles an `ask@1` [`ModelRequest`] within `[assistant]
//! pack_budget_chars`, logs questions under `state`-store admission rules, emits the preview line
//! on stderr before running through the gate, persists `handoff/H-nnnn.ask.toml` via one shared
//! finalizer for both Handoff deferral and availability fallback, resumes tickets via
//! [`ModelPort::resume`], checks citations with [`assist::cite_check`], updates `cite_failed` in
//! `asked/asked.csv`, and files verified answers as waiting `note` proposals with `--note`.
//!
//! **Rules.** Never copies `assist::context_pack` or `assist::cite_check`. Never touches the
//! clipboard or network sockets directly. Answers are printed as plain text and never executed.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Write as IoWrite;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use fieldbook_core::asked::{AskedId, Outcome as AskedOutcome};
use fieldbook_core::assist::{
    Budget, ContextIds, ContextPack, Include, Scope, cite_check, context_pack_for, export_units,
};
use fieldbook_core::audit::{Now, Principal, RefuseAbout, Sha256, Via, Word};
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::{Code, Host, Model, Options, Tree, load};
use fieldbook_core::egress::{self, Allowed, Decision, Dest, LabelledView};
use fieldbook_core::eval::corpus_index;
use fieldbook_core::labels::{self, ItemRef, LabelId, LabelSet, PlaceFacts, StoreId};
use fieldbook_core::manifest::SupportFacts;
use fieldbook_core::policy::EffectivePolicy;
use fieldbook_core::ports::{
    HandoffId, HandoffTicket, Limits, ModelRequest, Part, PartKind, Purpose, RequestError, Template,
};
use fieldbook_core::search::query;
use fieldbook_core::strings;

use crate::adapters::model::{
    Deps, KeepSettings, ModelAnswer, ModelError, ModelOutcome, ModelPort, PolicySnapshot, RunBudget,
};
use crate::adapters::registry::{ADAPTERS, Row};
use crate::adapters::router::Router;
use crate::adapters::{FACTORIES, Factory};
use crate::ask_note::{NoteInput, NoteOutcome, write_note};
use crate::asked::{Cited, Hits, TOP_IDS, Via as AskedVia};
use crate::cli::{
    AskArgs, EXIT_FINDINGS, EXIT_IO, EXIT_OK, EXIT_USAGE, parse_assistant, parse_ticket_id,
};
use crate::io::ai_journal::AiJournalWriter;
use crate::io::ai_settings::read_settings_text;
use crate::io::call_store::DiskCallStore;
use crate::io::keys::EnvKeys;
use crate::io::net::Avail;
use crate::io::pace::RealPace;
use crate::io::reply::{self, AskSidecar};
use crate::io::state::{self, read_asked_settings};
use crate::io::{Audited, Disk, StoreLease, WorldError};
use crate::policy::PolicyCtx;
use crate::settings::{DEFAULT_TIMEOUT_S, Settings};
use crate::{Outcome, World};

/// Default character budget when `corpus.toml` does not set `[assistant] pack_budget_chars`.
const DEFAULT_BUDGET: usize = 12_000;

/// Validated `ask` command mode.
enum ParsedAsk {
    /// New question routed through `ModelPort`.
    Question {
        question: String,
        scope: Scope,
        via: Option<String>,
        note: bool,
    },
    /// Resume an existing Handoff ticket from a reply file or standard input.
    Resume {
        ticket_id: HandoffId,
        from: String,
        assistant: Option<String>,
        note: bool,
    },
}

fn usage_error(msg: impl Into<String>) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{}\n", msg.into()),
        code: EXIT_USAGE,
    }
}

fn io_error(msg: impl Into<String>) -> Outcome {
    Outcome {
        stdout: String::new(),
        stderr: format!("{}\n", msg.into()),
        code: EXIT_IO,
    }
}

fn validate_args(args: &AskArgs) -> Result<ParsedAsk, String> {
    if let Some(ref resume_raw) = args.resume {
        if args.question.is_some() {
            return Err("error: --resume cannot be combined with a question".to_owned());
        }
        if args.via.is_some() {
            return Err("error: --via cannot be used with --resume".to_owned());
        }
        if args.scope.is_some() {
            return Err("error: --scope cannot be used with --resume".to_owned());
        }
        let Some(ref from) = args.from else {
            return Err("error: --resume requires --from FILE|-".to_owned());
        };
        let ticket_id = parse_ticket_id(resume_raw).map_err(|err| format!("error: {err}"))?;
        let assistant = match args.assistant.as_deref() {
            Some(raw) => Some(parse_assistant(raw).map_err(|err| format!("error: {err}"))?),
            None => None,
        };
        return Ok(ParsedAsk::Resume {
            ticket_id,
            from: from.clone(),
            assistant,
            note: args.note,
        });
    }

    if args.from.is_some() {
        return Err("error: --from can only be used with --resume".to_owned());
    }
    if args.assistant.is_some() {
        return Err("error: --assistant can only be used with --resume".to_owned());
    }
    let Some(ref question) = args.question else {
        return Err("error: provide a question or use --resume H-nnnn --from FILE|-".to_owned());
    };
    if question.trim().is_empty() {
        return Err("error: question must not be empty".to_owned());
    }
    let scope = match args.scope.as_deref() {
        Some(raw) => Scope::parse(raw).map_err(|err| format!("error: {err}"))?,
        None => Scope::All,
    };
    if args.note && matches!(scope, Scope::All) {
        return Err(
            "error: --note requires an area (pass --scope area:<code> or --scope page:<id>)"
                .to_owned(),
        );
    }
    Ok(ParsedAsk::Question {
        question: question.clone(),
        scope,
        via: args.via.clone(),
        note: args.note,
    })
}

/// Owned `Send + Sync` world snapshot bridging `&dyn World` to `AiJournalWriter` and `DiskCallStore`
/// while preserving fixed clocks and principals in tests.
pub(crate) struct SnapshotWorld {
    tree_root: PathBuf,
    state_dir: PathBuf,
    cwd: PathBuf,
    today: fieldbook_core::CivilDate,
    now: Now,
    live_clock: bool,
    principal: Principal,
    has_company_store: bool,
    effective_policy: EffectivePolicy,
    store_id: &'static str,
}

impl SnapshotWorld {
    pub(crate) fn capture(world: &dyn World, effective_policy: EffectivePolicy) -> Self {
        let tree_root = world.tree_root().to_path_buf();
        let state_dir = world.state_dir().to_path_buf();
        let captured_now = world.now();
        let disk_now = Disk::with_state(&tree_root, &state_dir).now();
        let live_clock = captured_now.date == disk_now.date
            && captured_now.seconds.abs_diff(disk_now.seconds) <= 2;
        Self {
            tree_root,
            state_dir,
            cwd: world.cwd().to_path_buf(),
            today: world.today(),
            now: captured_now,
            live_clock,
            principal: world.principal(),
            has_company_store: world.has_company_store(),
            effective_policy,
            store_id: world.store_id(),
        }
    }

    fn disk(&self) -> Disk {
        Disk::with_state(&self.tree_root, &self.state_dir)
    }
}

impl World for SnapshotWorld {
    fn read_tree(&self) -> Result<Tree, WorldError> {
        self.disk().read_tree()
    }

    fn write_lease(&self) -> Result<StoreLease, WorldError> {
        self.disk().write_lease()
    }

    fn read_tree_under(&self, lease: &StoreLease) -> Result<Tree, WorldError> {
        self.disk().read_tree_under(lease)
    }

    fn read_file(&self, path: &Path) -> Result<Option<Vec<u8>>, WorldError> {
        self.disk().read_file(path)
    }

    fn write_file(
        &self,
        audited: &Audited,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Sha256, WorldError> {
        self.disk().write_file(audited, path, bytes)
    }

    fn write_outside(
        &self,
        allowed: &Allowed,
        audited: &Audited,
        path: &Path,
        bytes: &[u8],
    ) -> Result<Sha256, WorldError> {
        self.disk().write_outside(allowed, audited, path, bytes)
    }

    fn has_company_store(&self) -> bool {
        self.has_company_store
    }

    fn today(&self) -> fieldbook_core::CivilDate {
        self.today
    }

    fn now(&self) -> Now {
        if self.live_clock {
            let live = self.disk().now();
            if live >= self.now { live } else { self.now }
        } else {
            self.now
        }
    }

    fn principal(&self) -> Principal {
        self.principal.clone()
    }

    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn tree_root(&self) -> &Path {
        &self.tree_root
    }

    fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    fn stdin_is_terminal(&self) -> bool {
        false
    }

    fn read_line(&self) -> String {
        String::new()
    }

    fn prompt(&self, _flag: &str) -> Result<(), WorldError> {
        Ok(())
    }

    fn place(&self, path: &Path) -> PlaceFacts {
        self.disk().place(path)
    }

    fn support_facts(&self) -> SupportFacts {
        self.disk().support_facts()
    }

    fn reset_drill(&self, audited: &Audited) -> Result<(), WorldError> {
        self.disk().reset_drill(audited)
    }

    fn remove_drill(&self, audited: &Audited) -> Result<(), WorldError> {
        self.disk().remove_drill(audited)
    }

    fn store_id(&self) -> &'static str {
        self.store_id
    }

    fn effective_policy(&self) -> EffectivePolicy {
        self.effective_policy.clone()
    }

    fn read_maintenance(&self) -> Result<String, WorldError> {
        self.disk().read_maintenance()
    }

    fn read_state_summary(
        &self,
        today: fieldbook_core::CivilDate,
    ) -> Result<fieldbook_core::status::StateSummary, WorldError> {
        self.disk().read_state_summary(today)
    }
}

/// Loads `settings.toml` from `world.state_dir()`, mapping parse errors to `FB0900` (exit 2).
pub(crate) fn load_settings(world: &dyn World, rows: &[Row]) -> Result<Settings, Outcome> {
    let raw = match read_settings_text(world.state_dir()) {
        Ok(opt) => opt,
        Err(err) => return Err(io_error(err.to_string())),
    };
    match raw {
        None => Ok(Settings::default()),
        Some(text) => Settings::parse(&text, rows).map_err(|errors| {
            let mut stderr = String::new();
            for err in errors {
                let _ = writeln!(stderr, "{err}");
            }
            Outcome {
                stdout: String::new(),
                stderr,
                code: EXIT_USAGE,
            }
        }),
    }
}

fn configured_pack_budget(world: &dyn World) -> usize {
    let path = world.tree_root().join("corpus/corpus.toml");
    let Ok(Some(bytes)) = world.read_file(&path) else {
        return DEFAULT_BUDGET;
    };
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return DEFAULT_BUDGET;
    };
    let Ok(value) = toml::from_str::<toml::Value>(text) else {
        return DEFAULT_BUDGET;
    };
    value
        .get("assistant")
        .and_then(|a| a.get("pack_budget_chars"))
        .and_then(toml::Value::as_integer)
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_BUDGET)
}

/// Builds a production [`Router`] wired to the disk journal, call store, keys, pacer, and active
/// policy snapshot.
///
/// # Errors
///
/// Returns [`ModelError`] (`FB0900`) when a configured endpoint names no built adapter or factory.
pub fn build_router(
    settings: &Settings,
    policy_ctx: &PolicyCtx,
    world: &dyn World,
    rows: &[Row],
    factories: &[Factory],
) -> Result<Router, ModelError> {
    build_router_with_budget(settings, policy_ctx, world, rows, factories, None)
}

/// Builds a production [`Router`] whose shared [`DiskCallStore`] also enforces `max_pack_chars`
/// on every serialized Handoff pack written at the Handoff sink.
///
/// # Errors
///
/// Returns [`ModelError`] (`FB0900`) when a configured endpoint names no built adapter or factory.
pub fn build_router_with_budget(
    settings: &Settings,
    policy_ctx: &PolicyCtx,
    world: &dyn World,
    rows: &[Row],
    factories: &[Factory],
    max_pack_chars: Option<usize>,
) -> Result<Router, ModelError> {
    let effective = EffectivePolicy::new(&policy_ctx.state, &settings.owner());
    let snap_world = Arc::new(SnapshotWorld::capture(world, effective.clone()));
    let state_dir = world.state_dir().to_path_buf();
    let now = world.now();

    let eff_for_policy = effective.clone();
    let state_for_policy = state_dir.clone();
    let policy_provider = Arc::new(move || {
        let last_export = crate::io::journal::last_contiguous_export_time(&state_for_policy);
        let shipped = egress::shipped(last_export, now);
        PolicySnapshot {
            policy: eff_for_policy.clone(),
            now,
            shipped,
        }
    });

    let eff_for_store = effective;
    let store = DiskCallStore::with_state_rule_provider(
        Disk::with_state(world.tree_root(), world.state_dir()),
        Arc::new(move || eff_for_store.store_rule(&StoreId::State)),
    )
    .with_world(Arc::clone(&snap_world) as Arc<dyn World + Send + Sync>)
    .with_max_pack_chars(max_pack_chars);

    let deps = Deps {
        journal: Arc::new(AiJournalWriter::new(snap_world, state_dir)),
        keys: Arc::new(EnvKeys),
        pace: Arc::new(RealPace),
        policy_provider,
        store: Arc::new(store),
        keep: KeepSettings {
            calls: settings.model.keep_calls,
            days: settings.model.keep_days,
        },
        budget: Arc::new(RunBudget::new(settings.model.max_calls_per_run)),
        avail: Avail::real(),
        retries: settings.model.retries,
        http: None,
    };

    Router::from_settings(settings, rows, factories, deps)
}

/// Executes `fieldbook ask` using the production `Router` and `ADAPTERS`/`FACTORIES`.
#[must_use]
pub fn run(args: &AskArgs, policy_ctx: &PolicyCtx, world: &dyn World) -> Outcome {
    run_with_options(args, None, policy_ctx, world, None)
}

/// Executes `fieldbook ask` with optional CLI `--state` flag preservation and live stderr
/// streaming for the pre-send preview line.
#[must_use]
pub fn run_with_options(
    args: &AskArgs,
    state_flag: Option<&Path>,
    policy_ctx: &PolicyCtx,
    world: &dyn World,
    live_stderr: Option<&mut dyn IoWrite>,
) -> Outcome {
    if let Err(msg) = validate_args(args) {
        return usage_error(msg);
    }
    let settings = match load_settings(world, ADAPTERS) {
        Ok(s) => s,
        Err(outcome) => return outcome,
    };
    let budget_limit = configured_pack_budget(world);
    let router = match build_router_with_budget(
        &settings,
        policy_ctx,
        world,
        ADAPTERS,
        FACTORIES,
        Some(budget_limit),
    ) {
        Ok(r) => r,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("{err}\n"),
                code: err.exit_code(),
            };
        }
    };
    run_with_port_options(
        args,
        state_flag,
        policy_ctx,
        &settings,
        world,
        &router,
        None,
        live_stderr,
    )
}

/// Executes `fieldbook ask` with a caller-supplied [`Settings`] and [`ModelPort`] (used by tests
/// to inject a router built on `ScriptedModel` or `Handoff`).
#[must_use]
pub fn run_with_port(
    args: &AskArgs,
    policy_ctx: &PolicyCtx,
    settings: &Settings,
    world: &dyn World,
    port: &dyn ModelPort,
) -> Outcome {
    run_with_port_options(args, None, policy_ctx, settings, world, port, None, None)
}

/// Executes `fieldbook ask` with an optional callback invoked when the stderr preview line is
/// emitted, immediately before [`ModelPort::run`] is called.
#[must_use]
pub fn run_with_port_and_preview_hook(
    args: &AskArgs,
    policy_ctx: &PolicyCtx,
    settings: &Settings,
    world: &dyn World,
    port: &dyn ModelPort,
    on_preview: Option<&mut dyn FnMut(&str)>,
) -> Outcome {
    run_with_port_options(
        args, None, policy_ctx, settings, world, port, on_preview, None,
    )
}

/// Executes `fieldbook ask` with a caller-supplied [`ModelPort`], optional `--state` flag
/// preservation, optional preview hook, and optional live stderr writer flushed before
/// [`ModelPort::run`].
#[expect(
    clippy::too_many_arguments,
    reason = "port orchestration threads CLI args, optional --state override, policy, settings, world, port, preview hook, and live stderr sink"
)]
#[must_use]
pub fn run_with_port_options(
    args: &AskArgs,
    state_flag: Option<&Path>,
    policy_ctx: &PolicyCtx,
    settings: &Settings,
    world: &dyn World,
    port: &dyn ModelPort,
    mut on_preview: Option<&mut dyn FnMut(&str)>,
    live_stderr: Option<&mut dyn IoWrite>,
) -> Outcome {
    let parsed = match validate_args(args) {
        Ok(p) => p,
        Err(msg) => return usage_error(msg),
    };
    let effective = EffectivePolicy::new(&policy_ctx.state, &settings.owner());

    match parsed {
        ParsedAsk::Question {
            question,
            scope,
            via,
            note,
        } => run_new_question(
            &question,
            &scope,
            via.as_deref(),
            note,
            state_flag,
            &effective,
            settings,
            world,
            port,
            &mut on_preview,
            live_stderr,
        ),
        ParsedAsk::Resume {
            ticket_id,
            from,
            assistant,
            note,
        } => run_resume(
            ticket_id,
            &from,
            assistant.as_deref(),
            note,
            &effective,
            settings,
            world,
            port,
        ),
    }
}

fn scope_exists_in_view(view: &LabelledView, scope: &Scope) -> bool {
    match scope {
        Scope::All => true,
        Scope::Area(code) => {
            view.corpus()
                .is_some_and(|c| c.areas().iter().any(|a| a.code.as_str() == code))
                || export_units(view).iter().any(|u| u.area == *code)
        }
        Scope::Page(id) => view.pages().iter().any(|p| p.id.as_str() == id),
    }
}

fn area_for_scope(view: &LabelledView, scope: &Scope) -> Option<String> {
    match scope {
        Scope::All => None,
        Scope::Area(code) => Some(code.clone()),
        Scope::Page(id) => view
            .pages()
            .iter()
            .find(|p| p.id.as_str() == id)
            .map(|p| p.meta.area.as_str().to_owned()),
    }
}

fn render_context_part(pack: &ContextPack) -> String {
    let mut sections: Vec<String> = pack.blocks().iter().map(|b| b.text.clone()).collect();
    if !pack.left_out_budget().is_empty() {
        let mut lines = vec![strings::left_out_budget().to_owned()];
        for b in pack.left_out_budget() {
            lines.push(format!("- {} {}", b.kind, b.id));
        }
        sections.push(lines.join("\n"));
    }
    sections.push(pack.left_out_line().to_owned());
    sections.join("\n\n")
}

/// Computes pre-route search hits (`Hits`) and their store-qualified `ItemRef`s for question logging.
fn pre_route_hits(tree: &Tree, question: &str) -> (Hits, Vec<ItemRef>) {
    let fingerprint =
        crate::asked::fingerprint(tree).unwrap_or_else(|_| Sha256::digest(b"").as_str().to_owned());
    let Ok(index) = corpus_index(tree) else {
        return (
            Hits {
                count: 0,
                top_ids: Vec::new(),
                fingerprint,
            },
            Vec::new(),
        );
    };
    let results = query(&index, question, index.docs.len().max(1));
    let top_ids: Vec<String> = results
        .hits
        .iter()
        .filter_map(|hit| index.docs.get(hit.unit).map(|doc| doc.id.clone()))
        .take(TOP_IDS)
        .collect();
    let hit_inputs: Vec<ItemRef> = top_ids
        .iter()
        .map(|id| ItemRef::new(StoreId::Corpus, id.clone()))
        .collect();
    (
        Hits {
            count: results.total as u64,
            top_ids,
            fingerprint,
        },
        hit_inputs,
    )
}

/// Logs a new question BEFORE the route is tried (Step 9), skipping silently when any label of the
/// question is outside the `state` store's `holds`.
fn maybe_log_question(
    world: &dyn World,
    effective: &EffectivePolicy,
    tree: &Tree,
    question: &str,
    stderr: &mut String,
) -> Option<AskedId> {
    let rules = effective.marking_rules();
    let found = labels::markings_in(question, &rules);
    let log_labels = match &found {
        Some(marked) => LabelSet::owner_supplied().union(marked),
        None => LabelSet::owner_supplied(),
    };
    if labels::admit(&log_labels, &effective.store_rule(&StoreId::State)).is_err() {
        return None;
    }

    let (hits, hit_inputs) = pre_route_hits(tree, question);
    let asked_settings = match read_asked_settings(world.state_dir()) {
        Ok(s) => s,
        Err(err) => {
            let _ = writeln!(stderr, "{}", crate::asked::warning(err));
            return None;
        }
    };
    let journal = match state::open(world, world.state_dir(), Via::Cli) {
        Ok(j) => j,
        Err(err) => {
            let _ = writeln!(stderr, "{}", crate::asked::warning(err));
            return None;
        }
    };
    let logged = crate::asked::log_question(
        world,
        &journal,
        &asked_settings,
        effective,
        AskedVia::Ask,
        &log_labels,
        &hit_inputs,
        question,
        &hits,
        Cited::NotChecked,
    );
    if let Some(warning) = logged.warning {
        let _ = writeln!(stderr, "{warning}");
    }
    logged.id
}

/// Shared ask-sidecar finalizer called for BOTH `ModelOutcome::Deferred(ticket)` and availability
/// fallback tickets carried by `ModelError` (Steps 7, 9, 18, 20).
fn finalize_ask_sidecar(
    world: &dyn World,
    ticket: &HandoffTicket,
    logged_id: Option<AskedId>,
    question: &str,
    scope: &Scope,
    area: Option<&str>,
    req: &ModelRequest,
) -> Result<PathBuf, WorldError> {
    let sidecar = AskSidecar {
        asked: logged_id,
        question: question.to_owned(),
        scope: scope.clone(),
        area: area.map(str::to_owned),
        request_labels: req.labels(),
        provenance: req.input_refs(),
    };
    reply::write_ask_sidecar(world, ticket.id, &sidecar)
}

fn shell_quote_arg(value: &str) -> String {
    if !value.is_empty()
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'-' | b'_' | b':'))
    {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn resume_command(state_flag: Option<&Path>, id: HandoffId) -> String {
    match state_flag {
        Some(path) => {
            let quoted = shell_quote_arg(&path.to_string_lossy());
            format!(
                "fieldbook --state {quoted} ask --resume {} --from FILE",
                id.format()
            )
        }
        None => format!("fieldbook ask --resume {} --from FILE", id.format()),
    }
}

fn build_ask_request(
    template: Template,
    rules_text: &str,
    pack: &ContextPack,
    question: &str,
    limits: Limits,
) -> Result<ModelRequest, RequestError> {
    // Build `ask@1` ModelRequest: Rules, empty History, Context, Question in that order.
    let context_body = render_context_part(pack);
    let context_refs: Vec<ItemRef> = pack
        .items()
        .iter()
        .filter(|i| i.included)
        .map(|i| ItemRef::new(StoreId::Corpus, i.unit.clone()))
        .collect();

    let mut parts = Vec::with_capacity(4);
    if !rules_text.is_empty() {
        parts.push(Part::rules(rules_text));
    }
    parts.push(Part::new(
        PartKind::History,
        LabelSet::public(),
        "",
        Vec::new(),
    ));
    parts.push(Part::new(
        PartKind::Context,
        pack.labels().clone(),
        context_body,
        context_refs,
    ));
    parts.push(Part::owner_typed(PartKind::Question, question));

    ModelRequest::new(Purpose::Ask, template, parts, None, limits)
}

/// Returns the exact Unicode scalar length of the serialized request delivered for `dest`:
/// for Handoff, the rendered pack text (including `Labels:` header, matching policy banners,
/// `ask@1` system instructions, and delimited prompt); for model endpoints, `system() + prompt()`.
fn serialized_request_scalars(
    req: &ModelRequest,
    dest: &Dest,
    effective: &EffectivePolicy,
) -> usize {
    if matches!(dest, Dest::Handoff) {
        let mut banners = BTreeMap::new();
        for label in effective.label_table().known_ids() {
            if let Some(banner) = effective.banner(label) {
                banners.insert(label.clone(), banner.to_owned());
            }
        }
        crate::io::versions::handoff_v1::render_pack(req, &banners)
            .chars()
            .count()
    } else {
        req.system().chars().count() + req.prompt().chars().count()
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "new-question orchestration threads validated CLI inputs, state override, policy, settings, world, model port, preview hook, and live stderr sink"
)]
fn run_new_question(
    question: &str,
    scope: &Scope,
    via: Option<&str>,
    note: bool,
    state_flag: Option<&Path>,
    effective: &EffectivePolicy,
    settings: &Settings,
    world: &dyn World,
    port: &dyn ModelPort,
    on_preview: &mut Option<&mut dyn FnMut(&str)>,
    live_stderr: Option<&mut dyn IoWrite>,
) -> Outcome {
    let tree = match world.read_tree() {
        Ok(t) => t,
        Err(err) => return io_error(err.to_string()),
    };
    let (model, _) = load(
        &Host::new(tree.clone(), world.today()),
        &Options::new(false),
    );

    let mut stderr = String::new();

    // Step 9: Marking scan and question log ONCE before the route is tried.
    let logged_id = maybe_log_question(world, effective, &tree, question, &mut stderr);

    // Step 6: Plan route on base labels (Rules public ∪ Question owner-supplied).
    let base = LabelSet::public().union(&LabelSet::owner_supplied());
    let plan = match port.plan(via, &base) {
        Ok(p) => p,
        Err(err) => {
            let _ = writeln!(stderr, "{err}");
            return Outcome {
                stdout: String::new(),
                stderr,
                code: err.exit_code(),
            };
        }
    };

    // Build selection-only LabelledView for `plan.dest` using current snapshot & export age.
    let now = world.now();
    let last_export = crate::io::journal::last_contiguous_export_time(world.state_dir());
    let shipped = egress::shipped(last_export, now);
    let view_token = match egress::check(effective, &plan.dest, None, None, now, shipped) {
        Decision::Allowed(tok) => tok,
        Decision::Denied(denial) => {
            let _ = writeln!(stderr, "error[{}]: {denial}", denial.code.id());
            return Outcome {
                stdout: String::new(),
                stderr,
                code: EXIT_USAGE,
            };
        }
    };
    let view = LabelledView::new(&model, &view_token, &ReadableStores::corpus());

    if !scope_exists_in_view(&view, scope) {
        let _ = writeln!(stderr, "error: unknown scope `{scope}`: not found in view");
        return Outcome {
            stdout: String::new(),
            stderr,
            code: EXIT_USAGE,
        };
    }

    let area = area_for_scope(&view, scope);
    if note && area.is_none() {
        let _ = writeln!(
            stderr,
            "error: --note requires an area (pass --scope area:<code> or --scope page:<id>)"
        );
        return Outcome {
            stdout: String::new(),
            stderr,
            code: EXIT_USAGE,
        };
    }

    let budget_limit = model
        .corpus()
        .and_then(|c| usize::try_from(c.assistant.pack_budget_chars).ok())
        .filter(|&n| n > 0)
        .unwrap_or(DEFAULT_BUDGET);

    let rules_text = view
        .tree()
        .get_bytes("corpus/ASSISTANT.md")
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or("");
    let template = match Template::new("ask@1") {
        Ok(t) => t,
        Err(err) => return io_error(format!("error: missing ask@1 template: {err}")),
    };
    let limits = Limits::new(settings.model.max_out_tokens, DEFAULT_TIMEOUT_S);

    // Reserve the exact ModelRequest template/framing overhead (and Handoff label/banner header)
    // during context selection so optional blocks trim to fit the actually delivered request.
    let mut extra_reserve = 0usize;
    let mut seen_reserves = BTreeSet::new();
    let mut best_fit: Option<(ContextPack, ModelRequest, usize)> = None;
    let (pack, req, actual_chars) = loop {
        let mut budget = Budget::for_question(budget_limit, rules_text, question);
        budget.repair = extra_reserve;

        let pack = context_pack_for(
            &view,
            &plan.dest,
            Some(effective),
            question,
            &LabelSet::owner_supplied(),
            scope,
            budget,
            &Include::default(),
        );
        let req = match build_ask_request(template, rules_text, &pack, question, limits) {
            Ok(r) => r,
            Err(err) => return io_error(format!("error: cannot build ask@1 request: {err}")),
        };
        let actual_chars = serialized_request_scalars(&req, &plan.dest, effective);
        let needed_reserve = actual_chars.saturating_sub(pack.chars());

        if actual_chars <= budget_limit {
            let replace_best = best_fit
                .as_ref()
                .is_none_or(|(best_pack, _, _)| pack.blocks().len() > best_pack.blocks().len());
            if replace_best {
                best_fit = Some((pack.clone(), req.clone(), actual_chars));
            }
        }

        if needed_reserve == extra_reserve
            || !seen_reserves.insert(needed_reserve)
            || seen_reserves.len() >= 8
        {
            if actual_chars <= budget_limit {
                break (pack, req, actual_chars);
            }
            if let Some(best) = best_fit {
                break best;
            }
            break (pack, req, actual_chars);
        }
        extra_reserve = needed_reserve;
    };

    let rb = pack.request_budget();
    if actual_chars > budget_limit {
        let over_by = actual_chars - budget_limit;
        let _ = writeln!(
            stderr,
            "error: request exceeds pack budget of {budget_limit} characters by {over_by} characters"
        );
        return Outcome {
            stdout: String::new(),
            stderr,
            code: EXIT_USAGE,
        };
    }
    if !rb.sendable && rb.over_by == 0 {
        let _ = writeln!(
            stderr,
            "error: request cannot be sent within the pack budget"
        );
        return Outcome {
            stdout: String::new(),
            stderr,
            code: EXIT_USAGE,
        };
    }

    // Enforce the Git boundary before emitting preview or writing a Handoff pack/sidecar.
    if matches!(plan.dest, Dest::Handoff) {
        let handoff_probe = world.state_dir().join("handoff/H-0001.txt");
        let git_ctx = match crate::io::root::git_context(world, &handoff_probe) {
            Ok(ctx) => ctx,
            Err(err) => return io_error(err.to_string()),
        };
        let req_labels = req.labels();
        if let Err(refusal) = labels::git_guard(&req_labels, git_ctx) {
            if let Ok(journal) = state::open(world, world.state_dir(), Via::Cli) {
                let about = RefuseAbout {
                    labels: Some(refusal.labels.clone()),
                    ..RefuseAbout::default()
                };
                let _ = journal.refuse(Some("ask"), refusal.code, Word::new_static("git"), &about);
            }
            let _ = writeln!(
                stderr,
                "error[{}]: handoff pack refused by Git boundary",
                refusal.code.id()
            );
            return Outcome {
                stdout: String::new(),
                stderr,
                code: EXIT_USAGE,
            };
        }
    }

    // Preview line on stderr BEFORE anything is written or sent.
    let preview = port.preview(&req, via);
    let route_name = preview.route.as_deref().unwrap_or(plan.name.as_str());
    let labels_joined = preview
        .labels
        .iter()
        .map(LabelId::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    let left_out = pack.left_out_budget().len() + view.left_out();
    let preview_line = format!(
        "ask: route {route_name}, labels {labels_joined}, {} characters, left out {left_out} records",
        preview.characters
    );
    if let Some(hook) = on_preview.as_mut() {
        hook(&preview_line);
    }
    if let Some(sink) = live_stderr {
        let res = sink
            .write_all(preview_line.as_bytes())
            .and_then(|()| sink.write_all(b"\n"))
            .and_then(|()| sink.flush());
        if let Err(err) = res
            && err.kind() != std::io::ErrorKind::BrokenPipe
        {
            return io_error(format!("error: cannot write preview to stderr: {err}"));
        }
    } else {
        let _ = writeln!(stderr, "{preview_line}");
    }

    match port.run(&req, via, &|| false) {
        Ok(ModelOutcome::Deferred(ticket)) => {
            if let Err(err) = finalize_ask_sidecar(
                world,
                &ticket,
                logged_id,
                question,
                scope,
                area.as_deref(),
                &req,
            ) {
                let _ = writeln!(
                    stderr,
                    "error: cannot finalize ask sidecar for {}: {err}",
                    ticket.id.format()
                );
                return Outcome {
                    stdout: String::new(),
                    stderr,
                    code: EXIT_IO,
                };
            }
            let pack_path = world
                .state_dir()
                .join(format!("handoff/{}.txt", ticket.id.format()));
            let pack_chars = read_pack_chars(world, &pack_path).unwrap_or(preview.characters);
            let req_label_set = req.labels();
            let req_labels: Vec<&str> = req_label_set.ids().iter().map(LabelId::as_str).collect();
            let mut stdout = String::new();
            let _ = writeln!(
                stdout,
                "pack written: {} ({pack_chars} characters, Labels: {})",
                pack_path.display(),
                req_labels.join(", ")
            );
            let _ = writeln!(
                stdout,
                "paste it into an assistant your organisation approved, save the reply in a file, then run: {}",
                resume_command(state_flag, ticket.id)
            );
            Outcome {
                stdout,
                stderr,
                code: EXIT_OK,
            }
        }
        Ok(ModelOutcome::Answer(answer)) => {
            for w in answer.warnings() {
                let _ = writeln!(stderr, "{w}");
            }
            handle_answer(
                &model,
                effective,
                &plan.dest,
                world,
                &answer,
                question,
                area.as_deref(),
                logged_id,
                note,
                stderr,
            )
        }
        Err(err) => {
            let _ = writeln!(stderr, "{err}");
            let mut stdout = String::new();
            if let Some(ref ticket) = err.ticket {
                match finalize_ask_sidecar(
                    world,
                    ticket,
                    logged_id,
                    question,
                    scope,
                    area.as_deref(),
                    &req,
                ) {
                    Ok(_) => {
                        let pack_path = world
                            .state_dir()
                            .join(format!("handoff/{}.txt", ticket.id.format()));
                        let _ = writeln!(stdout, "fallback pack written: {}", pack_path.display());
                        let _ = writeln!(
                            stdout,
                            "paste it into an assistant your organisation approved, save the reply in a file, then run: {}",
                            resume_command(state_flag, ticket.id)
                        );
                    }
                    Err(sidecar_err) => {
                        let _ = writeln!(
                            stderr,
                            "warning: fallback ask sidecar could not be written: {sidecar_err}"
                        );
                    }
                }
            }
            Outcome {
                stdout,
                stderr,
                code: err.exit_code(),
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "resume validates reply, policy, sidecar, ticket, citations, and optional note proposal"
)]
fn run_resume(
    ticket_id: HandoffId,
    from: &str,
    assistant: Option<&str>,
    note: bool,
    effective: &EffectivePolicy,
    settings: &Settings,
    world: &dyn World,
    port: &dyn ModelPort,
) -> Outcome {
    // Step 4: read reply (non-UTF-8 or folder is usage error exit 2, never FB0916).
    let pasted = match reply::read_reply_in(from, world) {
        Ok(text) => text,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: {err}\n"),
                code: err.exit_code(),
            };
        }
    };

    // Check Closed policy before consuming a ticket (FB0413, exit 2).
    let now = world.now();
    let last_export = crate::io::journal::last_contiguous_export_time(world.state_dir());
    let shipped = egress::shipped(last_export, now);
    if let Decision::Denied(denial) =
        egress::check(effective, &Dest::Handoff, None, None, now, shipped)
    {
        return usage_error(format!("error[{}]: {denial}", denial.code.id()));
    }

    // Read ask sidecar (strict ask_version = 1) before consuming the ticket so malformed sidecars
    // or missing `--note` areas fail closed without burning the ticket.
    let sidecar = match reply::read_ask_sidecar(world, ticket_id) {
        Ok(opt) => opt,
        Err(err) => {
            return usage_error(format!(
                "error[{}]: malformed ask sidecar for {}: {err}",
                Code::Fb0916.id(),
                ticket_id.format()
            ));
        }
    };

    if note {
        let has_area = sidecar.as_ref().and_then(|s| s.area.as_deref()).is_some();
        if !has_area {
            return usage_error(
                "error: --note requires an area, but this ticket was created without one",
            );
        }
    }

    let effective_assistant = assistant.or(settings.model.handoff.assistant_label.as_deref());
    let answer = match port.resume(&ticket_id.format(), &pasted, effective_assistant) {
        Ok(ans) => ans,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("{err}\n"),
                code: err.exit_code(),
            };
        }
    };

    let tree = match world.read_tree() {
        Ok(t) => t,
        Err(err) => return io_error(err.to_string()),
    };
    let (model, _) = load(&Host::new(tree, world.today()), &Options::new(false));

    let question = sidecar.as_ref().map_or("", |s| s.question.as_str());
    let area = sidecar.as_ref().and_then(|s| s.area.as_deref());
    let logged_id = sidecar.as_ref().and_then(|s| s.asked);

    handle_answer(
        &model,
        effective,
        &Dest::Handoff,
        world,
        &answer,
        question,
        area,
        logged_id,
        note,
        String::new(),
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "shared answer handler verifies citations, updates asked outcome, prints report, and writes optional note"
)]
fn handle_answer(
    model: &Model,
    effective: &EffectivePolicy,
    dest: &Dest,
    world: &dyn World,
    answer: &ModelAnswer,
    question: &str,
    area: Option<&str>,
    logged_id: Option<AskedId>,
    note: bool,
    mut stderr: String,
) -> Outcome {
    // Rebuild view from the policy now in force (a Closed policy stops here with FB0413).
    let now = world.now();
    let last_export = crate::io::journal::last_contiguous_export_time(world.state_dir());
    let shipped = egress::shipped(last_export, now);
    let view_token = match egress::check(effective, dest, None, None, now, shipped) {
        Decision::Allowed(tok) => tok,
        Decision::Denied(denial) => {
            let _ = writeln!(stderr, "error[{}]: {denial}", denial.code.id());
            return Outcome {
                stdout: String::new(),
                stderr,
                code: EXIT_USAGE,
            };
        }
    };
    let view = LabelledView::new(model, &view_token, &ReadableStores::corpus());

    let context_ids = ContextIds::from_ids(answer.context_ids().iter().cloned());
    let report = cite_check(&view, answer.text(), Some(&context_ids));
    let cite_failed = report.unresolved > 0 || report.nothing_verifies();

    // Step 9: a broken/unverified citation sets the asked row outcome to `cite_failed`.
    if cite_failed && let Some(asked_id) = logged_id {
        match state::open(world, world.state_dir(), Via::Cli) {
            Ok(journal) => {
                if let Err(err) = crate::io::asked::set_outcome(
                    world,
                    &journal,
                    asked_id,
                    AskedOutcome::CiteFailed,
                    None,
                ) {
                    let _ = writeln!(stderr, "warning: could not update question outcome: {err}");
                }
            }
            Err(err) => {
                let _ = writeln!(stderr, "warning: could not update question outcome: {err}");
            }
        }
    }

    let mut stdout = String::new();
    stdout.push_str(answer.text());
    if !stdout.ends_with('\n') {
        stdout.push('\n');
    }
    stdout.push('\n');
    stdout.push_str(&report.to_text());
    if !stdout.ends_with('\n') {
        stdout.push('\n');
    }

    let prov = answer.provenance();
    if prov.endpoint() == crate::adapters::router::HANDOFF_ROUTE {
        let _ = writeln!(stdout, "via handoff, assistant {}", prov.model());
    } else {
        let _ = writeln!(stdout, "via {}, model {}", prov.endpoint(), prov.model());
    }

    if note {
        let Some(area_code) = area else {
            let _ = writeln!(stderr, "error: --note requires an area");
            return Outcome {
                stdout,
                stderr,
                code: EXIT_USAGE,
            };
        };
        let note_input = NoteInput {
            area: area_code,
            question,
            body: answer.text(),
            request_labels: answer.request_labels(),
            provenance: answer.input_refs(),
            context_ids: answer.context_ids(),
            adapter: prov.adapter(),
            call_seq: answer.call_seq(),
            report: &report,
        };
        match write_note(world, model, effective, &note_input) {
            Ok(NoteOutcome::Written { path, .. }) => {
                let _ = writeln!(stdout, "note written: {}", path.display());
            }
            Ok(NoteOutcome::Refused(msg)) => {
                let _ = writeln!(stdout, "{msg}");
                return Outcome {
                    stdout,
                    stderr,
                    code: EXIT_FINDINGS,
                };
            }
            Ok(NoteOutcome::StoreRefused(msg) | NoteOutcome::GitRefused(msg)) => {
                let _ = writeln!(stderr, "{msg}");
                return Outcome {
                    stdout,
                    stderr,
                    code: EXIT_FINDINGS,
                };
            }
            Err(err) => {
                let _ = writeln!(stderr, "error: could not write note proposal: {err}");
                return Outcome {
                    stdout,
                    stderr,
                    code: EXIT_IO,
                };
            }
        }
    }

    Outcome {
        stdout,
        stderr,
        code: if cite_failed { EXIT_FINDINGS } else { EXIT_OK },
    }
}

fn read_pack_chars(world: &dyn World, path: &Path) -> Option<usize> {
    let bytes = world.read_file(path).ok().flatten()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    Some(text.chars().count())
}
