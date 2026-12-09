//! Implementation of `fieldbook cite-check <file|-> [--json]` (`handoff-cite-check` step 6).
//!
//! **Responsibility.** Reads an answer from a file or standard input (UTF-8, 1..=1 MiB),
//! builds a permitted [`LabelledView`] for `Dest::Handoff`, runs [`assist::cite_check`] with
//! `context = None`, and prints the plain-text or `--json` report.
//!
//! **Rules.** Deterministic verb running with plain [`Ctx`]: never calls a model, never opens a
//! socket, writes no files, and appends no journal events.

use std::path::PathBuf;

use fieldbook_core::assist::cite_check;
use fieldbook_core::authz::ReadableStores;
use fieldbook_core::check::{Host, Options, load};
use fieldbook_core::egress::{self, Decision, Dest, LabelledView};
use fieldbook_core::report::CiteCheckReport;

use crate::cli::{CiteCheckArgs, EXIT_IO, EXIT_USAGE};
use crate::policy::PolicyCtx;
use crate::{Outcome, World};

/// Maximum accepted answer size (1 MiB).
pub const MAX_INPUT_BYTES: usize = 1024 * 1024;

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

/// Executes `fieldbook cite-check <file|-> [--json]`.
#[must_use]
pub fn run(args: &CiteCheckArgs, _policy_ctx: &PolicyCtx, world: &dyn World) -> Outcome {
    let raw_bytes = if args.input == "-" {
        match world.read_stdin(MAX_INPUT_BYTES) {
            Ok(bytes) => bytes,
            Err(err) => return io_error(format!("error: failed to read standard input: {err}")),
        }
    } else {
        let path = {
            let p = PathBuf::from(&args.input);
            if p.is_absolute() {
                p
            } else {
                world.cwd().join(p)
            }
        };
        match crate::io::read_input_file(&path, MAX_INPUT_BYTES) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => {
                return usage_error(format!("error: input file not found: {}", args.input));
            }
            Err(err) => {
                return io_error(format!("error: failed to read `{}`: {err}", args.input));
            }
        }
    };

    if raw_bytes.is_empty() {
        return usage_error("error: input is empty");
    }
    if raw_bytes.len() > MAX_INPUT_BYTES {
        return usage_error(format!(
            "error: input exceeds the 1 MiB limit ({} bytes)",
            raw_bytes.len()
        ));
    }
    let Ok(answer) = String::from_utf8(raw_bytes) else {
        return usage_error("error: input is not valid UTF-8");
    };
    if answer.trim().is_empty() {
        return usage_error("error: input is empty");
    }

    // Check egress policy for Dest::Handoff BEFORE building a view (closed policy -> FB0413, exit 2).
    let effective = world.effective_policy();
    let now = world.now();
    let last_export = crate::io::journal::last_contiguous_export_time(world.state_dir());
    let shipped = egress::shipped(last_export, now);

    let allowed = match egress::check(&effective, &Dest::Handoff, None, None, now, shipped) {
        Decision::Allowed(tok) => tok,
        Decision::Denied(denial) => {
            return usage_error(format!("error[{}]: {denial}", denial.code.id()));
        }
    };

    let tree = match world.read_tree() {
        Ok(t) => t,
        Err(err) => return io_error(format!("error: failed to read Corpus: {err}")),
    };
    let (model, _diags) = load(&Host::new(tree, world.today()), &Options::new(false));
    let view = LabelledView::new(&model, &allowed, &ReadableStores::corpus());

    let report = cite_check(&view, &answer, None);
    let stdout = if args.json {
        let json_report = CiteCheckReport::from_report(&report);
        let mut s = serde_json::to_string_pretty(&json_report).unwrap_or_default();
        s.push('\n');
        s
    } else {
        report.to_text()
    };

    Outcome {
        stdout,
        stderr: String::new(),
        code: report.exit_code(),
    }
}
