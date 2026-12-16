//! Retained, dedicated version implementations for published compatibility bindings.
//!
//! **Responsibility.** Frozen copies of historical adapters and extractors that cannot
//! drift when current implementations evolve. The compatibility runner dispatches
//! historical vectors through these retained versions.
//!
//! **Rules.** Pure: no I/O.

pub mod bm25f_v1;
pub mod corpus_add_v1;
pub mod csv_rows_v1;
pub mod exact_ids_bm25_v1;
pub mod html_entities_v1;
pub mod html_strip_v1;
pub mod plain_v1;
pub mod policy_readers_v1;
pub mod rules_v1;
pub mod xlsx_sheets_v1;

#[cfg(test)]
mod tests;

use crate::extraction::{ExtractError, Extraction};

/// Retained extractor function signature for published version dispatch.
pub type ExtractorFn = fn(&[u8]) -> Result<Extraction, ExtractError>;

/// Resolves an extractor identifier to its retained function implementation.
///
/// Maps `"plain@1"`, `"html-strip@1"`, `"html-entities@1"`, `"csv-rows@1"`, and `"xlsx-sheets@1"`
/// to their published version implementations.
/// All other identifiers return `None`.
#[must_use]
pub fn extractor_v1(id: &str) -> Option<ExtractorFn> {
    match id {
        "plain@1" => Some(plain_v1::extract),
        "html-strip@1" => Some(html_strip_v1::extract),
        "html-entities@1" => Some(html_entities_v1::extract),
        "csv-rows@1" => Some(csv_rows_v1::extract),
        "xlsx-sheets@1" => Some(xlsx_sheets_v1::extract),
        _ => None,
    }
}
