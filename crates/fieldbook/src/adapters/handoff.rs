//! `handoff@1`: copy-paste Handoff adapter for the Model port (`model-handoff-ask` step 2).
//!
//! **Responsibility.** Renders a deterministic, LF-only Handoff pack carrying the request's label
//! header and matching policy banners from [`PreparationContext`], verifies the delivery-bound
//! [`Allowed`] token at [`ModelAdapter::attempt`], and returns [`Attempt::Pack`] without touching
//! any network socket, clipboard, file, key, or clock.
//!
//! **Rules.** Never captures policy banners at construction; banners arrive only through
//! [`PreparationContext`] derived from the operation snapshot used for final authorization.
//! Serializes the pack once in [`ModelAdapter::prepare`]; [`ModelAdapter::attempt`] consumes the
//! prepared bytes directly after checking [`Allowed::permits_transfer`].

use fieldbook_core::egress::{Allowed, Operation, Target};
use fieldbook_core::ports::{Caps, ModelRequest};

use crate::adapters::model::{
    Attempt, AttemptError, Deps, ModelAdapter, PackText, Permanent, PreparationContext,
    PreparedAttempt, Reason, Route,
};
pub use crate::io::versions::handoff_v1::{
    ADAPTER_ID, MAX_PROMPT_CHARS, MAX_REPLY_BYTES, TARGET_CHANNEL, render_pack, validate_prepared,
};

/// Copy-paste Handoff adapter (`handoff@1`).
///
/// Holds no policy banners, keys, clock, or I/O handles.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Handoff {
    assistant_label: Option<String>,
}

impl Handoff {
    /// Declared runtime capabilities of `handoff@1` (`[J]`).
    pub const CAPS: Caps = Caps::new(false, false, false, false, MAX_PROMPT_CHARS);

    /// Constructs a [`Handoff`] adapter with the optional configured `assistant_label`.
    ///
    /// Takes no policy banners: banners are supplied per operation via [`PreparationContext`].
    #[must_use]
    pub const fn new(assistant_label: Option<String>) -> Self {
        Self { assistant_label }
    }

    /// Returns the configured default assistant label, if any.
    #[must_use]
    pub fn assistant_label(&self) -> Option<&str> {
        self.assistant_label.as_deref()
    }

    /// Adapter factory registered in [`crate::adapters::FACTORIES`].
    #[must_use]
    pub fn factory(_deps: &Deps) -> Box<dyn ModelAdapter + Send + Sync> {
        Box::new(Self::new(None))
    }
}

impl ModelAdapter for Handoff {
    fn id(&self) -> &'static str {
        "handoff@1"
    }

    fn caps(&self) -> Caps {
        Self::CAPS
    }

    fn prepare(
        &self,
        req: &ModelRequest,
        _route: &Route,
        context: &PreparationContext,
    ) -> Result<PreparedAttempt, AttemptError> {
        let text = render_pack(req, &context.banners);
        Ok(PreparedAttempt {
            target: Target::Reply(TARGET_CHANNEL.to_owned()),
            bytes: text.into_bytes(),
            content_type: "text/plain; charset=utf-8".to_owned(),
        })
    }

    fn attempt(
        &self,
        allowed: &Allowed,
        prepared: &PreparedAttempt,
        _route: &Route,
    ) -> Result<Attempt, AttemptError> {
        let Target::Reply(channel) = &prepared.target else {
            return Err(AttemptError::Permanent(Permanent::Unavailable(
                Reason::Binding,
            )));
        };
        if !allowed.permits_transfer(&prepared.target, &Operation::Reply, &prepared.bytes) {
            return Err(AttemptError::Permanent(Permanent::Unavailable(
                Reason::Binding,
            )));
        }
        let text = validate_prepared(channel, &prepared.bytes)
            .map_err(|_| AttemptError::Permanent(Permanent::Unavailable(Reason::Binding)))?;
        Ok(Attempt::Pack(PackText { text }))
    }
}
