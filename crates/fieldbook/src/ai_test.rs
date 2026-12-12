//! Implementation of `fieldbook ai test [NAME]` (`model-handoff-ask` step 11).
//!
//! **Responsibility.** Builds a fixed `public` `ask@1` request with empty context and the fixed
//! question `"Reply with the word OK."` (holding no Corpus text), runs it through [`ModelPort`]
//! for either the named route or every route in `[model] order` (defaulting to `["handoff"]`),
//! prints pack/token counts and never the reply text, and exits with the first failure's code.
//!
//! **Rules.** Written once for every adapter so endpoint adapters add no code here.

use std::fmt::Write as _;
use std::path::Path;

use fieldbook_core::labels::LabelSet;
use fieldbook_core::ports::{
    Limits, ModelRequest, Part, PartKind, Purpose, RequestError, Template,
};

use crate::adapters::FACTORIES;
use crate::adapters::model::{ModelOutcome, ModelPort};
use crate::adapters::registry::ADAPTERS;
use crate::adapters::router::HANDOFF_ROUTE;
use crate::ask::{build_router, load_settings};
use crate::cli::{AiTestArgs, EXIT_IO, EXIT_OK, EXIT_USAGE};
use crate::policy::PolicyCtx;
use crate::settings::{DEFAULT_TIMEOUT_S, Settings};
use crate::{Outcome, World};

/// Fixed synthetic question text sent by `fieldbook ai test` (program text, labelled `public`).
pub const FIXED_TEST_QUESTION: &str = "Reply with the word OK.";

/// Builds the fixed `public` `ask@1` test request carrying no Corpus text.
///
/// # Errors
///
/// Returns [`RequestError`] only if the built-in `ask@1` template contract changes incompatibly.
pub fn build_test_request(max_out_tokens: u32) -> Result<ModelRequest, RequestError> {
    let template = Template::new("ask@1").unwrap_or_else(|_| unreachable!());
    ModelRequest::new(
        Purpose::Ask,
        template,
        vec![Part::new(
            PartKind::Question,
            LabelSet::public(),
            FIXED_TEST_QUESTION,
            Vec::new(),
        )],
        None,
        Limits::new(max_out_tokens, DEFAULT_TIMEOUT_S),
    )
}

/// Executes `fieldbook ai test [NAME]` using the production router and `ADAPTERS`/`FACTORIES`.
#[must_use]
pub fn run(args: &AiTestArgs, policy_ctx: &PolicyCtx, world: &dyn World) -> Outcome {
    let settings = match load_settings(world, ADAPTERS) {
        Ok(s) => s,
        Err(outcome) => return outcome,
    };
    let router = match build_router(&settings, policy_ctx, world, ADAPTERS, FACTORIES) {
        Ok(r) => r,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("{err}\n"),
                code: err.exit_code(),
            };
        }
    };
    run_with_port(args, &settings, world, &router)
}

/// Executes `fieldbook ai test [NAME]` against a caller-supplied [`Settings`] and [`ModelPort`].
#[must_use]
pub fn run_with_port(
    args: &AiTestArgs,
    settings: &Settings,
    world: &dyn World,
    port: &dyn ModelPort,
) -> Outcome {
    let targets = if let Some(ref name) = args.name {
        let known_in_settings = name == HANDOFF_ROUTE
            || settings
                .model
                .endpoints
                .keys()
                .any(|ep| ep.as_str() == name);
        if !known_in_settings {
            return Outcome {
                stdout: String::new(),
                stderr: format!(
                    "error: unknown route `{name}` (expected `handoff` or a configured endpoint in settings.toml)\n"
                ),
                code: EXIT_USAGE,
            };
        }
        vec![name.clone()]
    } else if settings.model.order.is_empty() {
        vec![HANDOFF_ROUTE.to_owned()]
    } else {
        settings.model.order.clone()
    };

    let req = match build_test_request(settings.model.max_out_tokens) {
        Ok(r) => r,
        Err(err) => {
            return Outcome {
                stdout: String::new(),
                stderr: format!("error: cannot build ai test request: {err}\n"),
                code: EXIT_IO,
            };
        }
    };

    let mut stdout = String::new();
    let mut stderr = String::new();
    let mut first_failure: Option<u8> = None;

    for name in &targets {
        match port.run(&req, Some(name), &|| false) {
            Ok(ModelOutcome::Deferred(ticket)) => {
                let pack_path = world
                    .state_dir()
                    .join(format!("handoff/{}.txt", ticket.id.format()));
                let chars = read_pack_chars(world, &pack_path)
                    .unwrap_or_else(|| req.system().chars().count() + req.prompt().chars().count());
                let _ = writeln!(
                    stdout,
                    "{name}: pack written ({chars} characters), nothing was sent"
                );
            }
            Ok(ModelOutcome::Answer(answer)) => {
                // Never print the reply text.
                let _ = writeln!(
                    stdout,
                    "{name}: reply received ({} characters, {} tokens in, {} out, {} attempts)",
                    answer.text().chars().count(),
                    answer.tokens_in(),
                    answer.tokens_out(),
                    answer.attempts(),
                );
            }
            Err(err) => {
                first_failure.get_or_insert(err.exit_code());
                let _ = writeln!(stderr, "{err}");
                if let Some(ref ticket) = err.ticket {
                    let pack_path = world
                        .state_dir()
                        .join(format!("handoff/{}.txt", ticket.id.format()));
                    let _ = writeln!(stderr, "fallback pack written: {}", pack_path.display());
                }
            }
        }
    }

    Outcome {
        stdout,
        stderr,
        code: first_failure.unwrap_or(EXIT_OK),
    }
}

fn read_pack_chars(world: &dyn World, path: &Path) -> Option<usize> {
    let bytes = world.read_file(path).ok().flatten()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    Some(text.chars().count())
}
