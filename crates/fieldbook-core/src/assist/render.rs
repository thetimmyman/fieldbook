//! Pure text printer for [`CiteReport`] (`handoff-cite-check` step 4).

use crate::check::Code;
use crate::strings;

use super::cite_check::{CiteReport, CiteStatus};

/// Maximum characters shown per uncited sentence line.
const UNCITED_MAX_CHARS: usize = 80;

impl CiteReport {
    /// Renders this report as plain text (used by `fieldbook cite-check` and `ask --resume`).
    ///
    /// Text only: the answer is printed as text and never run, opened, or turned into a command.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();

        for line in &self.lines {
            out.push_str(line.verdict.status.label());
            out.push_str(": [");
            out.push_str(&line.verdict.reference);
            out.push(']');
            if let Some(code) = line.code {
                out.push_str(" (");
                out.push_str(code.id());
                out.push(')');
            }
            if line.non_canonical {
                out.push_str(" [non-canonical, ");
                out.push_str(Code::Fb0706.id());
                out.push(']');
            }
            out.push('\n');

            if line.verdict.status == CiteStatus::Verified {
                out.push_str("  ");
                out.push_str(strings::verified_text());
                out.push_str(".\n");
                if let Some(excerpt) = &line.excerpt
                    && !excerpt.is_empty()
                {
                    out.push_str("  ");
                    out.push_str(excerpt);
                    out.push('\n');
                }
            }
        }

        for sentence in &self.uncited {
            let cut: String = sentence.chars().take(UNCITED_MAX_CHARS).collect();
            out.push_str("uncited: ");
            out.push_str(&cut);
            out.push('\n');
        }

        if let Some(summary) = self.unresolved_summary() {
            out.push_str(&summary);
            out.push('\n');
        }

        if self.nothing_verifies() {
            out.push_str(strings::refusal());
            out.push('\n');
        }

        out
    }
}
