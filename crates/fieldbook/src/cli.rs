//! Command-line argument definition (`clap` derive `Cli`, `AD-17`).

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use fieldbook_core::{CivilDate, SourceId};

/// Clean run with zero error findings (`AD-17`).
pub const EXIT_OK: u8 = 0;

/// Run completed with at least one error finding (`AD-17`).
pub const EXIT_FINDINGS: u8 = 1;

/// Command-line usage error or invalid argument (`AD-17`).
pub const EXIT_USAGE: u8 = 2;

/// Input or output failure (`AD-17`).
pub const EXIT_IO: u8 = 3;

/// The four exit codes of `AD-17` and their one-line meanings.
pub const EXIT_CODES: &[(u8, &str)] = &[
    (
        EXIT_OK,
        "Clean (zero errors; warnings do not change the exit code)",
    ),
    (EXIT_FINDINGS, "Findings (at least one error)"),
    (
        EXIT_USAGE,
        "Usage error (invalid command-line arguments or configuration refusal)",
    ),
    (EXIT_IO, "I/O or operational failure"),
];

/// Top-level command-line parser for the `fieldbook` program.
#[derive(Debug, Clone, PartialEq, Eq, Parser)]
#[command(
    version,
    disable_version_flag = true,
    about = "Offline finance reference and Corpus toolkit."
)]
pub struct Cli {
    /// Print version and build identity.
    #[arg(long = "version")]
    pub version: bool,

    /// Path to the state folder (defaults to `.fieldbook/` beside the Corpus).
    #[arg(long = "state", value_name = "PATH", global = true)]
    pub state: Option<PathBuf>,

    /// Hidden test-hook override for the policy file path (`#[cfg(feature = "test-hooks")]`).
    #[cfg(feature = "test-hooks")]
    #[arg(long = "policy", value_name = "FILE", global = true, hide = true)]
    pub policy: Option<PathBuf>,

    /// Hidden test-hook override for the machine `ProgramData` directory (`#[cfg(feature = "test-hooks")]`).
    #[cfg(feature = "test-hooks")]
    #[arg(long = "program-data", value_name = "DIR", global = true, hide = true)]
    pub program_data: Option<PathBuf>,

    /// Subcommand to run.
    #[command(subcommand)]
    pub command: Commands,
}

/// Top-level subcommands (`AD-17`).
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum Commands {
    /// Check the Corpus and print findings.
    Check(CheckArgs),
    /// Normalize registers and page bodies under `corpus/`.
    Fmt(FmtArgs),
    /// Build the static site and workbooks into an edition directory.
    Build(BuildArgs),
    /// Add a source or source version to the Corpus.
    Add(AddArgs),
    /// Create a new page or register row in its entry state.
    New(NewArgs),
    /// Inspect or verify the audit journal.
    Audit(AuditArgs),
    /// Find an id or a word in the Corpus; list the versions of a source.
    Search(SearchArgs),
    /// Show what needs work, and optionally write the desk pages.
    Status(StatusArgs),
    /// Record that the owner (or lead) verified a claim, at a terminal.
    Verify(VerifyArgs),
    /// Create, verify, or list backup snapshots.
    Backup(BackupArgs),
    /// Restore a backup snapshot into a new folder or run the restore drill.
    Restore(RestoreArgs),
    /// Show the active company policy or validate a draft policy file.
    Policy(PolicyArgs),
    /// Inspect AI settings, adapter readiness, policy allow sets and key state.
    Ai(AiArgs),
    /// Build a plain-text context pack for a question from the permitted view.
    Context(ContextArgs),
    /// Check citations in an answer file (or `-` for standard input) against the permitted view.
    CiteCheck(CiteCheckArgs),
    /// Ask a question through the model gate (Handoff by default) or resume a Handoff ticket.
    Ask(AskArgs),
    /// Inspect and decide proposals waiting in the review queue.
    Queue(QueueArgs),
}

/// Typed CLI usage error returned by [`parse_ticket_id`] and [`parse_assistant`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArgError {
    message: String,
}

impl ArgError {
    /// Constructs a new [`ArgError`] with a plain diagnostic message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Returns the error message text.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for ArgError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ArgError {}

/// Parses a Handoff ticket identifier (`H-nnnn`) by delegating directly to
/// [`fieldbook_core::ports::HandoffId::parse`], keeping no second ticket grammar.
///
/// # Errors
///
/// Returns [`ArgError`] for any string rejected by [`fieldbook_core::ports::HandoffId::parse`].
pub fn parse_ticket_id(raw: &str) -> Result<fieldbook_core::ports::HandoffId, ArgError> {
    fieldbook_core::ports::HandoffId::parse(raw).map_err(|err| {
        ArgError::new(format!(
            "invalid --resume ticket `{raw}`: {err} (expected H-nnnn)"
        ))
    })
}

/// Parses an `--assistant` label (`[a-z0-9-]{1,32}`) without panicking on arbitrary input.
///
/// # Errors
///
/// Returns [`ArgError`] when `raw` is empty, longer than 32 bytes, or contains any character
/// outside `[a-z0-9-]`.
pub fn parse_assistant(raw: &str) -> Result<String, ArgError> {
    if raw.is_empty()
        || raw.len() > 32
        || !raw
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err(ArgError::new(format!(
            "invalid --assistant label `{raw}`: expected 1..=32 characters of [a-z0-9-]"
        )));
    }
    Ok(raw.to_owned())
}

/// Arguments for `fieldbook ask`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AskArgs {
    /// Question text to answer from the permitted view (mutually exclusive with `--resume`).
    #[arg(value_name = "QUESTION")]
    pub question: Option<String>,

    /// Restrict selection to one area (`area:<code>`) or lead with one page (`page:<id>`).
    #[arg(long, value_name = "SCOPE")]
    pub scope: Option<String>,

    /// Route name (`handoff` or a configured `[model.endpoint.<name>]`).
    #[arg(long, value_name = "NAME")]
    pub via: Option<String>,

    /// File a verified answer in the review queue as a `note` proposal (requires an area).
    #[arg(long)]
    pub note: bool,

    /// Resume a deferred Handoff ticket (`H-nnnn`) with a saved reply file or `-`.
    #[arg(long, value_name = "H-nnnn")]
    pub resume: Option<String>,

    /// Reply file path, or `-` to read from standard input (required with `--resume`).
    #[arg(long, value_name = "FILE|-", allow_hyphen_values = true)]
    pub from: Option<String>,

    /// Assistant label recorded for provenance on `--resume` (`[a-z0-9-]{1,32}`).
    #[arg(long, value_name = "LABEL")]
    pub assistant: Option<String>,
}

/// Arguments for `fieldbook cite-check`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct CiteCheckArgs {
    /// Answer file path, or `-` to read from standard input (UTF-8, at most 1 MiB).
    pub input: String,
    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook fmt`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct FmtArgs {
    /// List each file that would change and exit 1 without writing.
    #[arg(long)]
    pub check: bool,
}

/// Arguments for `fieldbook verify`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct VerifyArgs {
    /// The claims to verify (`CL-AAA-nnnn`), one or several.
    #[arg(value_name = "CLAIM-ID")]
    pub claims: Vec<String>,

    /// A page whose unchecked claims are verified; repeat it for several pages.
    #[arg(long = "page", value_name = "PAGE-ID")]
    pub pages: Vec<String>,

    /// Claims of the named pages to leave unchecked.
    #[arg(long, value_name = "CLAIM-ID", num_args = 1..)]
    pub except: Vec<String>,

    /// Record the named claim as contradicted and append its conflict row.
    #[arg(long)]
    pub contradicted: bool,

    /// The calendar date (YYYY-MM-DD) the original was read at the locator.
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub on: CivilDate,
}

/// Arguments for `fieldbook search`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct SearchArgs {
    /// Print the results as a JSON object.
    #[arg(long)]
    pub json: bool,

    /// List every matching unit in rank order instead of grouping sections into their page.
    #[arg(long)]
    pub units: bool,

    /// The words to search for; they are joined with single spaces, so quoting is optional. Put `--` before a word that starts with `-`.
    #[arg(value_name = "QUERY", required = true, num_args = 1..)]
    pub words: Vec<String>,
}

/// Arguments for `fieldbook new`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct NewArgs {
    /// Target object kind (`page`, `claim`, `question`, `conflict`, or `term`).
    #[command(subcommand)]
    pub command: NewSubcommand,
}

/// Subcommands under `fieldbook new`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum NewSubcommand {
    /// Create a new Corpus page from a page-type template.
    Page(NewPageArgs),
    /// Append a new claim row in entry state to `claims.csv`.
    Claim(NewClaimArgs),
    /// Append a new open question row to `questions.csv`.
    Question(NewQuestionArgs),
    /// Append a new unresolved conflict row to `conflicts.csv`.
    Conflict(NewConflictArgs),
    /// Append a new glossary term row to `glossary.csv`.
    Term(NewTermArgs),
}

/// Arguments for `fieldbook new page`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct NewPageArgs {
    /// Confirm that the new page is public and may enter the repository Corpus.
    #[arg(long)]
    pub confirm_public: bool,

    /// Page identifier (`<area>-<slug>`).
    #[arg(value_name = "AREA-SLUG")]
    pub id: Option<String>,

    /// Page type: concept, procedure, reference, case, clause-card, calc, checklist, template
    /// or brief.
    #[arg(long = "type", value_name = "TYPE")]
    pub ty: Option<String>,

    /// Subarea of the page's area, which names the folder the page is written in.
    #[arg(long, value_name = "SUBAREA")]
    pub subarea: Option<String>,
}

/// Arguments for `fieldbook new claim`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct NewClaimArgs {
    /// Confirm that the new claim is public and may enter the repository Corpus.
    #[arg(long)]
    pub confirm_public: bool,

    /// Area code (`cmp`, `est`, ...).
    #[arg(long, value_name = "AREA")]
    pub area: Option<String>,

    /// Source version identifier (`S-nnnn-vN`) in `sources.csv`.
    #[arg(long, value_name = "VERSION-ID")]
    pub source: Option<String>,

    /// Locator within the source version (for example `p. 12` or `sec. 1.1`).
    #[arg(long, value_name = "LOCATOR")]
    pub at: Option<String>,

    /// Verbatim quote from the source version.
    #[arg(long, value_name = "TEXT")]
    pub quote: Option<String>,
}

/// Arguments for `fieldbook new question`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct NewQuestionArgs {
    /// Confirm that the new question is public and may enter the repository Corpus.
    #[arg(long)]
    pub confirm_public: bool,

    /// Area code (`cmp`, `est`, ...).
    #[arg(long, value_name = "AREA")]
    pub area: Option<String>,

    /// Question text.
    #[arg(value_name = "TEXT")]
    pub text: Option<String>,
}

/// Arguments for `fieldbook new conflict`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct NewConflictArgs {
    /// Confirm that the new conflict is public and may enter the repository Corpus.
    #[arg(long)]
    pub confirm_public: bool,

    /// Area code (`cmp`, `est`, ...).
    #[arg(long, value_name = "AREA")]
    pub area: Option<String>,
}

/// Arguments for `fieldbook new term`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct NewTermArgs {
    /// Confirm that the new glossary term is public and may enter the repository Corpus.
    #[arg(long)]
    pub confirm_public: bool,

    /// Owner area code (`cmp`, `est`, ...).
    #[arg(long, value_name = "AREA")]
    pub area: Option<String>,

    /// The term id (lowercase snake_case); without it the next `<area>_term_<n>` is used.
    #[arg(long, value_name = "TERM-ID")]
    pub id: Option<String>,
}

/// Arguments for `fieldbook build`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct BuildArgs {
    /// Parent output directory (`DIR/edition` holds the built site).
    #[arg(long = "out", value_name = "DIR", default_value = "out")]
    pub out: PathBuf,

    /// Rebuild when the Corpus changes (checks every 500 ms; Ctrl-C stops).
    #[arg(
        long,
        help = "Rebuild when the Corpus changes (checks every 500 ms; Ctrl-C stops)"
    )]
    pub watch: bool,

    /// Path of an earlier edition's folder or `edition.toml`, for `changes.html`.
    #[arg(long, value_name = "EDITION")]
    pub since: Option<String>,

    /// Optional brand directory (`brand.toml` with explicit public provenance, optional raster logo and stylesheet) to customize palette and logo.
    #[arg(long, value_name = "DIR")]
    pub brand: Option<PathBuf>,
}

/// Arguments for `fieldbook add`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AddArgs {
    /// Path to the source file or folder to add.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,

    /// Existing source ID (`S-nnnn`) when adding a new version of an existing source.
    #[arg(long, value_name = "SOURCE-ID")]
    pub source: Option<SourceId>,

    /// Append the register row without storing a copy of the original file.
    #[arg(long)]
    pub metadata_only: bool,

    /// Confirm that the unlabelled file is public and may enter the repository Corpus.
    #[arg(long)]
    pub confirm_public: bool,

    /// Descend into subfolders when adding a folder.
    #[arg(long)]
    pub recursive: bool,

    /// Propose files from the inbox into the review queue instead of writing to the Corpus.
    #[arg(long)]
    pub propose: bool,

    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook check`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct CheckArgs {
    /// Treat strict-level rules as errors.
    #[arg(long)]
    pub strict: bool,

    /// Calendar date (YYYY-MM-DD) for freshness and as_of checks.
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub today: Option<CivilDate>,

    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,

    /// Optional paths (relative to the working directory) to filter diagnostics.
    #[arg(value_name = "PATHS")]
    pub paths: Vec<PathBuf>,
}

/// Arguments for `fieldbook status`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct StatusArgs {
    /// Calendar date (YYYY-MM-DD) for freshness, instead of the clock.
    #[arg(long, value_name = "YYYY-MM-DD")]
    pub today: Option<CivilDate>,

    /// Write the desk pages into `pages/` of the state folder.
    #[arg(long)]
    pub page: bool,
}

/// Arguments for `fieldbook audit`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AuditArgs {
    /// Audit subcommand (`verify` or `show`).
    #[command(subcommand)]
    pub command: AuditSubcommand,
}

/// Subcommands under `fieldbook audit`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum AuditSubcommand {
    /// Verify the hash chain, vocabulary and envelope of the audit journal.
    Verify(AuditVerifyArgs),
    /// Show events or the head of the audit journal.
    Show(AuditShowArgs),
    /// Copy the journal's lines and a manifest to the policy's audit sink.
    Export(AuditExportArgs),
}

/// Arguments for `fieldbook audit export`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AuditExportArgs {
    /// Write below this folder inside the policy's audit sink.
    #[arg(long, value_name = "DIR")]
    pub to: Option<PathBuf>,

    /// Start the export at this journal sequence number.
    #[arg(long, value_name = "SEQ")]
    pub since: Option<u64>,

    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook audit verify`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AuditVerifyArgs {
    /// Verify an exported copy from its manifest instead of the live journal.
    #[arg(long, value_name = "MANIFEST", conflicts_with_all = ["anchor_seq", "anchor_head", "repair"])]
    pub export: Option<PathBuf>,

    /// Expected 64-character lowercase hexadecimal head hash.
    #[arg(long, value_name = "HEX")]
    pub expect_head: Option<String>,

    /// Expected event sequence length.
    #[arg(long, value_name = "N")]
    pub expect_seq: Option<u64>,

    /// Live-anchor sequence number (requires `--anchor-head`).
    #[arg(long, value_name = "N")]
    pub anchor_seq: Option<u64>,

    /// Live-anchor 64-character lowercase hexadecimal hash at `--anchor-seq`.
    #[arg(long, value_name = "HEX")]
    pub anchor_head: Option<String>,

    /// Move a broken chain aside to `journal.broken-<seq>` and start a new chain.
    #[arg(long)]
    pub repair: bool,

    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook audit show`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AuditShowArgs {
    /// Number of newest matching events to show (default 50).
    #[arg(long, value_name = "N", default_value_t = 50)]
    pub last: usize,

    /// Filter events by event kind.
    #[arg(long, value_name = "K")]
    pub kind: Option<String>,

    /// Filter events by affected or referenced record ID.
    #[arg(long, value_name = "ID")]
    pub id: Option<String>,

    /// Filter events by label ID.
    #[arg(long, value_name = "L")]
    pub label: Option<String>,

    /// Show only the journal sequence count and head hash (`events` array is empty).
    #[arg(long)]
    pub head: bool,

    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook backup`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct BackupArgs {
    /// Backup target identifier in settings.toml.
    #[arg(long, value_name = "ID")]
    pub target: Option<String>,

    /// Destination directory for a one-off backup.
    #[arg(long, value_name = "DIR")]
    pub to: Option<PathBuf>,

    /// Perform checks and report what would be written without writing anything.
    #[arg(long)]
    pub dry_run: bool,

    /// Backup subcommand (verify or list).
    #[command(subcommand)]
    pub command: Option<BackupSubcommand>,
}

/// Subcommands under `fieldbook backup`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum BackupSubcommand {
    /// Verify a backup snapshot or raw copy.
    Verify(BackupVerifyArgs),
    /// List backup snapshots in a target.
    List(BackupListArgs),
}

/// Arguments for `fieldbook backup verify`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct BackupVerifyArgs {
    /// Backup target identifier in settings.toml.
    #[arg(long, value_name = "ID", conflicts_with = "in_dir")]
    pub target: Option<String>,

    /// Inspect snapshots in directory DIR.
    #[arg(long = "in", value_name = "DIR", conflicts_with = "target")]
    pub in_dir: Option<PathBuf>,

    /// Snapshot number to verify.
    #[arg(long, value_name = "N")]
    pub snapshot: Option<u64>,

    /// Verify a raw copy of data folders at PATH.
    #[arg(long, value_name = "PATH")]
    pub raw: Option<PathBuf>,

    /// Support catalogue evidence file.
    #[arg(long, value_name = "FILE")]
    pub support_catalogue: Option<PathBuf>,

    /// Expected SHA-256 digest of support catalogue evidence.
    #[arg(long, value_name = "HEX")]
    pub expect_support_sha256: Option<String>,
}

/// Arguments for `fieldbook backup list`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct BackupListArgs {
    /// Backup target identifier in settings.toml.
    #[arg(long, value_name = "ID", conflicts_with = "in_dir")]
    pub target: Option<String>,

    /// Inspect snapshots in directory DIR.
    #[arg(long = "in", value_name = "DIR", conflicts_with = "target")]
    pub in_dir: Option<PathBuf>,

    /// Print the report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook restore`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct RestoreArgs {
    /// Snapshot number to restore.
    #[arg(long, value_name = "N")]
    pub snapshot: u32,
    /// Restore into this new or empty folder.
    #[arg(long, value_name = "DIR", conflicts_with = "drill")]
    pub to: Option<PathBuf>,
    /// Restore into the drill folder under the state folder, check the copy, then delete it.
    #[arg(long)]
    pub drill: bool,
    /// Backup target identifier in settings.toml.
    #[arg(long, value_name = "ID", conflicts_with = "from")]
    pub target: Option<String>,
    /// Read the snapshot from this folder instead of a settings target.
    #[arg(long, value_name = "DIR")]
    pub from: Option<PathBuf>,
}

/// Arguments for `fieldbook policy`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct PolicyArgs {
    /// Policy subcommand (`show` or `check`).
    #[command(subcommand)]
    pub command: PolicySubcommand,
}

/// Subcommands under `fieldbook policy`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum PolicySubcommand {
    /// Print the active policy state, rules, destination rows, and effective table.
    Show(PolicyShowArgs),
    /// Validate a draft policy file with no side effects.
    Check(PolicyCheckArgs),
}

/// Arguments for `fieldbook policy show`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct PolicyShowArgs {
    /// Print the policy report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook policy check`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct PolicyCheckArgs {
    /// Path to the draft policy file to validate.
    #[arg(value_name = "FILE")]
    pub file: PathBuf,

    /// Print the validation result as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook ai`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AiArgs {
    /// AI subcommand (`status` or `test`).
    #[command(subcommand)]
    pub command: AiSubcommand,
}

/// Subcommands under `fieldbook ai`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum AiSubcommand {
    /// Show AI settings, configured adapters, policy allow sets and key state.
    Status(AiStatusArgs),
    /// Test a configured AI route (or each route in `[model] order`) with a fixed synthetic request.
    Test(AiTestArgs),
}

/// Arguments for `fieldbook ai status`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AiStatusArgs {
    /// Print the AI status report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook ai test`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct AiTestArgs {
    /// Route name (`handoff` or a configured endpoint name); omits to test `[model] order`.
    #[arg(value_name = "NAME")]
    pub name: Option<String>,
}

/// Arguments for `fieldbook context`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct ContextArgs {
    /// Question text used to select and budget the context pack.
    #[arg(value_name = "QUESTION")]
    pub question: String,

    /// Restrict selection to one area (`area:<code>`) or lead with one page (`page:<id>`).
    #[arg(long, value_name = "SCOPE")]
    pub scope: Option<String>,

    /// Maximum Unicode-scalar character budget (defaults to `[assistant] pack_budget_chars`).
    #[arg(long, value_name = "N", allow_hyphen_values = true)]
    pub budget: Option<String>,

    /// Comma-separated exclusion overrides (`tier-d`, `superseded`, `contradicted`).
    #[arg(long, value_name = "CLASSES")]
    pub include: Option<String>,

    /// Print the context report as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Shared accidental-use and attribution notice shown in queue command help (`review-queue` step 16).
const QUEUE_GATE_NOTICE: &str = "\
Note: terminal presence, the writable role setting in settings.toml, and Git author text are \
accidental-use checks and attribution, not proof of a human identity. Agents must not run \
acceptance, label changes, or certification; consequential decisions use the owner review flow \
outside these writable settings.";

/// Arguments for `fieldbook queue`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
#[command(after_help = QUEUE_GATE_NOTICE)]
pub struct QueueArgs {
    /// Queue subcommand (`list`, `show`, `review`, `accept`, or `reject`).
    #[command(subcommand)]
    pub command: QueueSubcommand,
}

/// Subcommands under `fieldbook queue`.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum QueueSubcommand {
    /// List proposals waiting in the review queue (or all proposals with `--all`).
    List(QueueListArgs),
    /// Show one proposal, its pre-check status, and its planned admission preview.
    Show(QueueShowArgs),
    /// Walk waiting proposals interactively in id order at a terminal.
    #[command(after_help = QUEUE_GATE_NOTICE)]
    Review,
    /// Admit one proposal into the Corpus after terminal confirmation.
    Accept(QueueAcceptArgs),
    /// Reject one proposal with a closed reason word at a terminal.
    Reject(QueueRejectArgs),
}

/// Arguments for `fieldbook queue list`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct QueueListArgs {
    /// Include completed proposals from `queue/done/`.
    #[arg(long)]
    pub all: bool,

    /// Print the list as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook queue show`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct QueueShowArgs {
    /// Proposal identifier (`P-nnnn`).
    #[arg(value_name = "PROPOSAL-ID")]
    pub id: String,

    /// Print the proposal details as a JSON object.
    #[arg(long)]
    pub json: bool,
}

/// Arguments for `fieldbook queue accept`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
#[command(after_help = QUEUE_GATE_NOTICE)]
pub struct QueueAcceptArgs {
    /// Proposal identifier (`P-nnnn`).
    #[arg(value_name = "PROPOSAL-ID")]
    pub id: String,

    /// Explicit source choice when multiple existing sources match (`new` or `S-nnnn`).
    #[arg(long = "source-choice", value_name = "NEW|SOURCE-ID")]
    pub source_choice: Option<String>,
}

/// Arguments for `fieldbook queue reject`.
#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
#[command(after_help = QUEUE_GATE_NOTICE)]
pub struct QueueRejectArgs {
    /// Proposal identifier (`P-nnnn`).
    #[arg(value_name = "PROPOSAL-ID")]
    pub id: String,

    /// Rejection reason (`duplicate`, `out_of_scope`, `wrong`, `unsafe`, or `other`).
    #[arg(long, value_name = "WORD")]
    pub reason: Option<String>,
}
