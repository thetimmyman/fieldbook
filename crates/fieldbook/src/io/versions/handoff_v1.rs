//! Retained rendering kernel for the Model `handoff@1` adapter (published compatibility binding).
//!
//! **Responsibility.** Frozen pure pack-rendering contract of `handoff@1`: renders the label
//! header (`Labels: <ids>` followed by one policy banner per matching label in id order), a blank
//! line, `req.system()`, a blank line, and `req.prompt()`, using LF line endings only and ending
//! with one trailing newline. A change of contract requires a new `handoff_v2` file; this file
//! and its archived vectors stay executable.
//!
//! **Rules.** Pure: no I/O, no clock, no policy reads.

use std::collections::BTreeMap;

use fieldbook_core::labels::LabelId;
use fieldbook_core::ports::ModelRequest;
use fieldbook_core::strings;

/// Adapter identifier retained by this kernel (`handoff@1`).
pub const ADAPTER_ID: &str = "handoff@1";

/// Declared maximum prompt length in Unicode scalars (`[J]`).
pub const MAX_PROMPT_CHARS: u32 = 120_000;

/// Declared maximum reply body size in bytes (`[J]`).
pub const MAX_REPLY_BYTES: u64 = 65_536;

/// Canonical reply target name bound into the egress [`fieldbook_core::egress::Delivery`].
pub const TARGET_CHANNEL: &str = "handoff";

/// Normalizes CRLF and lone CR to LF.
fn normalize_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Renders the exact Handoff pack text for `req` using the operation snapshot's `banners`.
///
/// Layout:
/// 1. Label header: `Labels: <ids>` (sorted ids joined by `, `) followed by each matching label's
///    banner from `banners` on its own line in id order.
/// 2. One blank line.
/// 3. `req.system()` normalized to LF, without trailing blank lines.
/// 4. One blank line.
/// 5. `req.prompt()` normalized to LF, without trailing blank lines.
///
/// Uses LF only and ends with exactly one trailing `\n`.
#[must_use]
pub fn render_pack(req: &ModelRequest, banners: &BTreeMap<LabelId, String>) -> String {
    let labels = req.labels();
    let label_ids: Vec<&str> = labels.ids().iter().map(LabelId::as_str).collect();
    let mut header = strings::pack_labels().replace("<ids>", &label_ids.join(", "));
    for id in labels.ids() {
        if let Some(banner) = banners.get(id) {
            let norm_banner = normalize_lf(banner);
            let clean = norm_banner.trim_end_matches('\n');
            if !clean.is_empty() {
                header.push('\n');
                header.push_str(clean);
            }
        }
    }

    let system_raw = normalize_lf(&req.system());
    let system = system_raw.trim_end_matches('\n');
    let prompt_raw = normalize_lf(&req.prompt());
    let prompt = prompt_raw.trim_end_matches('\n');

    let mut out = header;
    if !system.is_empty() {
        out.push_str("\n\n");
        out.push_str(system);
    }
    if !prompt.is_empty() {
        out.push_str("\n\n");
        out.push_str(prompt);
    }
    out.push('\n');
    out
}

/// Verifies that `target` is the canonical Handoff reply channel and `bytes` are valid UTF-8.
///
/// # Errors
///
/// Returns `"binding"` when the target channel differs from [`TARGET_CHANNEL`] or `bytes` are not
/// valid UTF-8.
pub fn validate_prepared(target: &str, bytes: &[u8]) -> Result<String, &'static str> {
    if target != TARGET_CHANNEL {
        return Err("binding");
    }
    String::from_utf8(bytes.to_vec()).map_err(|_| "binding")
}
