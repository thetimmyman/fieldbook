//! Workbook worksheet extractor (`xlsx-sheets@1`) for `.xlsx` and `.xlsm` workbooks.
//!
//! **Rules.** Pure: operates only on in-memory bytes. Never evaluates formulas, never reads
//! formula text, never semantically opens macro projects, drawings, embeddings, or charts,
//! and never follows external links. All limits are enforced with checked arithmetic before
//! allocating dense rows or repeating headers.

pub mod cells;
pub mod facts;
pub mod locate;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use calamine::{DataRef, Reader, SheetType, SheetVisible, Xlsx, XlsxError};

use super::csv_rows::WINDOW_ROWS as DEFAULT_WINDOW_ROWS;
use super::methods;
use super::{
    ExtractError, Extraction, Extractor, PageText, SheetMeta, TableMeta, Values, WORKBOOK_FLAGS,
    WorkbookFlag,
};

pub use facts::{
    Facts, Limits, MAX_BYTES, MAX_CELL_TEXT_BYTES, MAX_CELLS, MAX_COLUMNS, MAX_DATA_ROWS,
    MAX_OUTPUT_BYTES, MAX_UNPACKED, MAX_WINDOWS, SemanticReadLog, WorkbookRefusal,
};
pub use locate::{CellRow, Cells, LocateError, RowAt, encode_sheet_name};

/// Default data rows per window file (`pNNNN.txt`), shared with `csv-rows`.
pub const WINDOW_ROWS: u32 = DEFAULT_WINDOW_ROWS;

/// Pure OOXML workbook extractor (`xlsx-sheets@1`).
#[derive(Debug, Clone, Copy)]
pub struct XlsxSheets {
    window_rows: u32,
    limits: Limits,
}

impl Default for XlsxSheets {
    fn default() -> Self {
        Self::new(WINDOW_ROWS)
    }
}

impl XlsxSheets {
    /// Creates an [`XlsxSheets`] extractor with `window_rows` data rows per window (clamped to `>= 1`).
    #[must_use]
    pub const fn new(window_rows: u32) -> Self {
        Self::with_limits(window_rows, Limits::DEFAULT)
    }

    /// Creates an [`XlsxSheets`] extractor with custom resource limits (for tests).
    #[must_use]
    pub const fn with_limits(window_rows: u32, limits: Limits) -> Self {
        Self {
            window_rows: if window_rows == 0 { 1 } else { window_rows },
            limits,
        }
    }

    /// Extracts a workbook while recording all semantic ZIP reads and invoking `on_calamine_open`
    /// right before constructing `calamine::Xlsx` (after scan and shared-string preflight pass).
    pub fn extract_observed(
        &self,
        bytes: &[u8],
        ext: &str,
        on_calamine_open: &mut dyn FnMut(),
    ) -> (Result<Extraction, ExtractError>, SemanticReadLog) {
        let observer = Rc::new(RefCell::new(SemanticReadLog::default()));
        let res = self.extract_inner(bytes, ext, &observer, on_calamine_open);
        let log = observer.borrow().clone();
        (res, log)
    }

    fn extract_inner(
        &self,
        bytes: &[u8],
        ext: &str,
        observer: &facts::SemanticObserver,
        on_calamine_open: &mut dyn FnMut(),
    ) -> Result<Extraction, ExtractError> {
        let pkg = facts::scan_with_observer(bytes, ext, &self.limits, observer)?;
        facts::preflight_shared_strings(bytes, &pkg, &self.limits, observer)?;

        on_calamine_open();

        let reader = facts::ObservedZipReader::new(
            bytes,
            pkg.spans.clone(),
            pkg.dir_start,
            Rc::clone(observer),
        );
        let mut wb = Xlsx::new(reader).map_err(|e| map_xlsx_error(&e))?;
        let is_1904 = wb.has_1904_epoch();

        // Collect worksheets in tab order, skipping chart sheets, dialog sheets, and macro sheets.
        let worksheets: Vec<(String, bool)> = wb
            .sheets_metadata()
            .iter()
            .filter(|s| s.typ == SheetType::WorkSheet)
            .map(|s| {
                let hidden = !matches!(s.visible, SheetVisible::Visible);
                (s.name.clone(), hidden)
            })
            .collect();

        if worksheets.is_empty() {
            return Err(ExtractError::Missing("worksheet"));
        }

        let mut pages: Vec<PageText> = Vec::new();
        let mut sheets_meta: Vec<SheetMeta> = Vec::with_capacity(worksheets.len());
        let mut total_cells: u64 = 0;
        let mut total_data_rows: u32 = 0;
        let mut total_windows: u32 = 0;
        let mut total_output_bytes: u64 = 0;
        let mut has_formulas = false;
        let mut has_uncached_formulas = false;

        for (sheet_name, hidden) in worksheets {
            let mut cells_reader = wb
                .worksheet_cells_reader(&sheet_name)
                .map_err(|e| map_xlsx_error(&e))?;

            // Sparse row map: row_idx (0-based) -> (col_idx (0-based) -> cleaned cell text).
            let mut row_map: BTreeMap<u32, BTreeMap<u32, String>> = BTreeMap::new();
            let mut max_row_idx: u32 = 0;
            let mut max_col_1: u32 = 0;
            let mut sheet_cell_bytes: u64 = 0;

            while let Some(rec) = cells_reader
                .next_cell_with_formula_metadata()
                .map_err(|e| map_xlsx_error(&e))?
            {
                let (row_idx, col_idx) = rec.pos;
                if rec.formula.is_some() {
                    has_formulas = true;
                    if rec.value == DataRef::Empty {
                        has_uncached_formulas = true;
                        continue;
                    }
                }
                if rec.value == DataRef::Empty {
                    continue;
                }

                // Enforce cell count limit.
                total_cells = total_cells
                    .checked_add(1)
                    .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                if total_cells > self.limits.cells {
                    return Err(ExtractError::TooLarge { bytes: total_cells });
                }

                // Enforce column limit BEFORE padding or formatting.
                let col_1 = col_idx
                    .checked_add(1)
                    .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                if col_1 > self.limits.columns {
                    return Err(ExtractError::TooLarge {
                        bytes: u64::from(col_1),
                    });
                }

                // Enforce row and window limits immediately on sparse far-down coordinates.
                if row_idx > 0 {
                    let projected_rows = total_data_rows
                        .checked_add(row_idx)
                        .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                    if projected_rows > self.limits.data_rows {
                        return Err(ExtractError::TooLarge {
                            bytes: u64::from(projected_rows),
                        });
                    }
                    let projected_sheet_windows = row_idx.div_ceil(self.window_rows);
                    let projected_windows = total_windows
                        .checked_add(projected_sheet_windows)
                        .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                    if projected_windows > self.limits.windows {
                        return Err(ExtractError::TooLarge {
                            bytes: u64::from(projected_windows),
                        });
                    }
                }

                // Bound raw string length and running output bytes BEFORE copying into `row_map`
                // (prevents shared-string amplification from allocating gigabytes before output check).
                let pre_len = match &rec.value {
                    DataRef::String(s) | DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => {
                        Some(s.len())
                    }
                    DataRef::SharedString(s) => Some(s.len()),
                    _ => None,
                };
                if let Some(raw_len) = pre_len {
                    if raw_len > self.limits.cell_text_bytes {
                        return Err(ExtractError::TooLarge {
                            bytes: raw_len as u64,
                        });
                    }
                    let running = total_output_bytes
                        .checked_add(sheet_cell_bytes)
                        .and_then(|v| v.checked_add(raw_len as u64))
                        .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                    if running > self.limits.output_bytes {
                        return Err(ExtractError::TooLarge { bytes: running });
                    }
                }

                let text = cells::cell_text(&rec.value, is_1904);
                if text.len() > self.limits.cell_text_bytes {
                    return Err(ExtractError::TooLarge {
                        bytes: text.len() as u64,
                    });
                }
                if text.is_empty() {
                    continue;
                }
                sheet_cell_bytes = sheet_cell_bytes
                    .checked_add(text.len() as u64)
                    .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                let running_after = total_output_bytes
                    .checked_add(sheet_cell_bytes)
                    .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                if running_after > self.limits.output_bytes {
                    return Err(ExtractError::TooLarge {
                        bytes: running_after,
                    });
                }

                if row_idx > max_row_idx {
                    max_row_idx = row_idx;
                }
                if col_1 > max_col_1 {
                    max_col_1 = col_1;
                }
                row_map.entry(row_idx).or_default().insert(col_idx, text);
            }

            let sheet_data_rows = max_row_idx;
            let next_data_rows = total_data_rows
                .checked_add(sheet_data_rows)
                .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
            if next_data_rows > self.limits.data_rows {
                return Err(ExtractError::TooLarge {
                    bytes: u64::from(next_data_rows),
                });
            }

            let sheet_windows = if sheet_data_rows == 0 {
                1
            } else {
                sheet_data_rows.div_ceil(self.window_rows)
            };
            let next_windows = total_windows
                .checked_add(sheet_windows)
                .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
            if next_windows > self.limits.windows {
                return Err(ExtractError::TooLarge {
                    bytes: u64::from(next_windows),
                });
            }

            // Compute projected output bytes BEFORE allocating dense rows or repeating headers.
            let header_bytes = projected_row_bytes(row_map.get(&0))?;
            let repeated_header_bytes = header_bytes
                .checked_mul(u64::from(sheet_windows))
                .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
            total_output_bytes = total_output_bytes
                .checked_add(repeated_header_bytes)
                .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
            if total_output_bytes > self.limits.output_bytes {
                return Err(ExtractError::TooLarge {
                    bytes: total_output_bytes,
                });
            }

            // Blank data rows still contribute 1 byte ('\n'); populated rows contribute
            // their tab separators + cell UTF-8 bytes + '\n'.
            let blank_rows_count =
                u64::from(sheet_data_rows).saturating_sub(row_map.range(1..).count() as u64);
            total_output_bytes = total_output_bytes
                .checked_add(blank_rows_count)
                .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
            if total_output_bytes > self.limits.output_bytes {
                return Err(ExtractError::TooLarge {
                    bytes: total_output_bytes,
                });
            }
            for (_r, cols) in row_map.range(1..) {
                let row_bytes = projected_row_bytes(Some(cols))?;
                total_output_bytes = total_output_bytes
                    .checked_add(row_bytes)
                    .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
                if total_output_bytes > self.limits.output_bytes {
                    return Err(ExtractError::TooLarge {
                        bytes: total_output_bytes,
                    });
                }
            }

            // All bounds passed: materialize header and window files.
            let header_line = format_sparse_row(row_map.get(&0));
            let first_window = total_windows + 1;
            let last_window = next_windows;

            for w in 0..sheet_windows {
                let win_num = first_window + w;
                let mut text = String::new();
                text.push_str(&header_line);
                if sheet_data_rows > 0 {
                    let start_row = w.saturating_mul(self.window_rows).saturating_add(1);
                    let end_row = start_row
                        .saturating_add(self.window_rows.saturating_sub(1))
                        .min(sheet_data_rows);
                    for r in start_row..=end_row {
                        if let Some(cols) = row_map.get(&r) {
                            append_sparse_row(&mut text, cols);
                        } else {
                            text.push('\n');
                        }
                    }
                }
                pages.push(PageText {
                    number: win_num,
                    text,
                });
            }

            sheets_meta.push(SheetMeta {
                name: sheet_name,
                first: first_window,
                last: last_window,
                rows: sheet_data_rows,
                columns: max_col_1,
                hidden,
            });
            total_data_rows = next_data_rows;
            total_windows = next_windows;
        }

        // Build flags in the exact canonical order of WORKBOOK_FLAGS.
        let mut flags = Vec::new();
        for &(flag, _, _) in WORKBOOK_FLAGS {
            let active = match flag {
                WorkbookFlag::Formulas => has_formulas,
                WorkbookFlag::CalcManual => has_formulas && pkg.facts.calc_manual,
                WorkbookFlag::UncachedFormulas => has_formulas && has_uncached_formulas,
                WorkbookFlag::ExternalLinks => pkg.facts.external_links,
            };
            if active {
                flags.push(flag);
            }
        }

        Ok(Extraction {
            method: methods::XLSX_SHEETS,
            pages,
            table: Some(TableMeta {
                window_rows: self.window_rows,
                row_count: total_data_rows,
                values_only: false,
                values: Values::Cached,
                sheets: sheets_meta,
                flags,
            }),
        })
    }
}

fn map_xlsx_error(err: &XlsxError) -> ExtractError {
    match err {
        XlsxError::Password => ExtractError::NotWorkbook(WorkbookRefusal::OldFormat),
        _ => ExtractError::NotWorkbook(WorkbookRefusal::Unreadable),
    }
}

/// Computes the exact emitted UTF-8 byte length of a formatted row line (including leading
/// empty-column tabs and the trailing `\n`) with checked arithmetic.
fn projected_row_bytes(cols: Option<&BTreeMap<u32, String>>) -> Result<u64, ExtractError> {
    let Some(cols) = cols else {
        return Ok(1); // "\n"
    };
    let Some((&last_col, _)) = cols.iter().next_back() else {
        return Ok(1); // "\n"
    };
    // `last_col` tabs separate columns 0..=last_col, plus 1 trailing '\n'.
    let mut total = u64::from(last_col)
        .checked_add(1)
        .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
    for val in cols.values() {
        total = total
            .checked_add(val.len() as u64)
            .ok_or(ExtractError::TooLarge { bytes: u64::MAX })?;
    }
    Ok(total)
}

fn format_sparse_row(cols: Option<&BTreeMap<u32, String>>) -> String {
    let Some(cols) = cols else {
        return "\n".to_owned();
    };
    let mut out = String::new();
    append_sparse_row(&mut out, cols);
    out
}

fn append_sparse_row(out: &mut String, cols: &BTreeMap<u32, String>) {
    let Some((&last_col, _)) = cols.iter().next_back() else {
        out.push('\n');
        return;
    };
    for c in 0..=last_col {
        if c > 0 {
            out.push('\t');
        }
        if let Some(val) = cols.get(&c) {
            out.push_str(val);
        }
    }
    out.push('\n');
}

impl Extractor for XlsxSheets {
    fn id(&self) -> &'static str {
        "xlsx-sheets@1"
    }

    fn accepts(&self, ext: &str, _head: &[u8]) -> bool {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "xlsx" | "xlsm" | "xls" | "xlsb"
        )
    }

    fn extract(&self, bytes: &[u8], ext: &str) -> Result<Extraction, ExtractError> {
        let mut noop = || {};
        let (res, _log) = self.extract_observed(bytes, ext, &mut noop);
        res
    }
}
