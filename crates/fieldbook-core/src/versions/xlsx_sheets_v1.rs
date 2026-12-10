//! Retained implementation of the `xlsx-sheets@1` extractor (published compatibility binding).
//!
//! **Responsibility.** Frozen entry point for `xlsx-sheets@1` compatibility vectors.
//!
//! **Rules.** Pure: no I/O.

use crate::extraction::xlsx_sheets::XlsxSheets;
use crate::extraction::{ExtractError, Extraction, Extractor};

/// Extract worksheet row windows from `.xlsx` original bytes (`xlsx-sheets@1`).
///
/// # Errors
///
/// Returns [`ExtractError`] for non-workbook bytes, missing worksheets, or size/row/cell/window
/// limits.
pub fn extract(bytes: &[u8]) -> Result<Extraction, ExtractError> {
    XlsxSheets::default().extract(bytes, "xlsx")
}
