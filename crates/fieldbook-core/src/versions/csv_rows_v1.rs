//! Retained implementation of the `csv-rows@1` extractor (published compatibility binding).
//!
//! **Responsibility.** Frozen entry point for `csv-rows@1` compatibility vectors.
//!
//! **Rules.** Pure: no I/O.

use crate::extraction::csv_rows::CsvRows;
use crate::extraction::{ExtractError, Extraction, Extractor};

/// Extract table row windows from CSV original bytes (`csv-rows@1`).
///
/// # Errors
///
/// Returns [`ExtractError`] for non-text bytes, missing header/closing quote, or size/row/window
/// limits.
pub fn extract(bytes: &[u8]) -> Result<Extraction, ExtractError> {
    CsvRows::default().extract(bytes, "csv")
}
