//! Locator parsing, sheet-name escaping, and cell/row resolution for `xlsx-sheets@1`.
//!
//! **Rules.** Pure: no I/O. The text after `sheet ` and after `rec ` on a workbook is
//! parsed and resolved here and nowhere else.

use std::fmt;

use unicode_normalization::UnicodeNormalization;

use crate::extraction::{ExtractionToml, SheetMeta};

/// Maximum Excel column index (`XFD` = 16,384).
pub const MAX_EXCEL_COL: u32 = 16_384;
/// Maximum Excel row index (1,048,576).
pub const MAX_EXCEL_ROW: u32 = 1_048_576;

/// Error resolving a workbook `sheet` or `rec` locator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocateError {
    /// Locator lacks a `NAME!` sheet qualifier.
    MissingSheet,
    /// Sheet name contains an invalid `%` escape (only `%25`, `%3B`, `%5D` are allowed).
    BadEscape,
    /// Decoded sheet name is not present in `[sheets]` (exact NFC match, case-sensitive).
    UnknownSheet(String),
    /// Cell or range syntax is invalid (lower-case, `$`, reversed, one-cell range, past `XFD`).
    NotACell,
    /// Row key is not a positive decimal integer (`[1-9][0-9]*`).
    NotARow,
    /// Cell, range, or row lies outside the sheet's extracted bounds.
    Beyond,
}

impl fmt::Display for LocateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSheet => write!(f, "locator must name a sheet (`NAME!...`)"),
            Self::BadEscape => write!(
                f,
                "invalid percent-escape in sheet name (only %25, %3B, %5D are allowed)"
            ),
            Self::UnknownSheet(name) => write!(f, "unknown sheet `{name}`"),
            Self::NotACell => write!(f, "not a valid cell or cell range"),
            Self::NotARow => write!(f, "not a valid positive row number"),
            Self::Beyond => write!(f, "locator lies outside the sheet bounds"),
        }
    }
}

impl std::error::Error for LocateError {}

/// Encodes a workbook sheet name for use in `sheet NAME!...` and `rec NAME!N` locators.
///
/// Escapes `%` -> `%25`, `;` -> `%3B`, and `]` -> `%5D`.
#[must_use]
pub fn encode_sheet_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        match ch {
            '%' => out.push_str("%25"),
            ';' => out.push_str("%3B"),
            ']' => out.push_str("%5D"),
            other => out.push(other),
        }
    }
    out
}

/// Splits a workbook locator (`NAME!rest`) at the last `!` and decodes the sheet name.
///
/// Only upper-case escapes `%25` (`%`), `%3B` (`;`), and `%5D` (`]`) are permitted.
pub fn sheet_from_locator(text: &str) -> Result<(String, &str), LocateError> {
    let Some((raw_sheet, rest)) = text.rsplit_once('!') else {
        return Err(LocateError::MissingSheet);
    };
    if raw_sheet.is_empty() {
        return Err(LocateError::MissingSheet);
    }

    let bytes = raw_sheet.as_bytes();
    let mut decoded = String::with_capacity(raw_sheet.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b';' || bytes[i] == b']' {
            return Err(LocateError::BadEscape);
        }
        if bytes[i] == b'%' {
            let Some(hex) = raw_sheet.get(i + 1..i + 3) else {
                return Err(LocateError::BadEscape);
            };
            match hex {
                "25" => decoded.push('%'),
                "3B" => decoded.push(';'),
                "5D" => decoded.push(']'),
                _ => return Err(LocateError::BadEscape),
            }
            i += 3;
        } else if let Some(ch) = raw_sheet.get(i..).and_then(|s| s.chars().next()) {
            decoded.push(ch);
            i += ch.len_utf8();
        } else {
            return Err(LocateError::BadEscape);
        }
    }

    Ok((decoded, rest))
}

/// Finds a sheet in `record.sheets` by exact NFC equality (case-sensitive).
fn find_sheet<'a>(record: &'a ExtractionToml, name: &str) -> Option<(&'a str, &'a SheetMeta)> {
    let needle: String = name.nfc().collect();
    for (k, v) in &record.sheets {
        let key_nfc: String = k.nfc().collect();
        if key_nfc == needle {
            return Some((k.as_str(), v));
        }
    }
    None
}

/// One resolved sheet row belonging to a cell range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRow {
    /// 1-based sheet row (`1` is header, `2..=rows+1` are data rows).
    pub sheet_row: u32,
    /// 1-based window file number (`pNNNN.txt`).
    pub window: u32,
    /// 1-based line number within that window file (`1` is header, `2..=window_rows+1` are data rows).
    pub line: u32,
}

/// Resolved cell or cell range within a workbook sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cells {
    /// Canonical sheet name from `[sheets]`.
    pub sheet: String,
    /// 1-based first column (`A` = 1).
    pub first_col: u32,
    /// 1-based last column (inclusive).
    pub last_col: u32,
    /// Resolved `(sheet_row, window, line)` entries in ascending row order.
    pub rows: Vec<CellRow>,
}

/// Resolved data row within a workbook sheet (`rec NAME!N`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RowAt {
    /// Canonical sheet name from `[sheets]`.
    pub sheet: String,
    /// 1-based data row number (`1..=sheet.rows`).
    pub n: u32,
    /// 1-based window file number (`pNNNN.txt`).
    pub window: u32,
    /// 1-based line number within that window file (`2..=window_rows+1`).
    pub line: u32,
}

/// Parses a single A1-style cell reference (`A1`..`XFD1048576`) without `$` or lower-case letters.
fn parse_cell_ref(s: &str) -> Result<(u32, u32), LocateError> {
    if s.is_empty() {
        return Err(LocateError::NotACell);
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_uppercase() {
        i += 1;
    }
    if i == 0 || i > 3 || i == bytes.len() {
        return Err(LocateError::NotACell);
    }
    let col_str = &s[..i];
    let row_str = &s[i..];

    let mut col: u32 = 0;
    for b in col_str.bytes() {
        col = col
            .checked_mul(26)
            .and_then(|v| v.checked_add(u32::from(b - b'A') + 1))
            .ok_or(LocateError::NotACell)?;
    }
    if col == 0 || col > MAX_EXCEL_COL {
        return Err(LocateError::NotACell);
    }

    let row = parse_positive_int(row_str).ok_or(LocateError::NotACell)?;
    if row > MAX_EXCEL_ROW {
        return Err(LocateError::NotACell);
    }
    Ok((row, col))
}

/// Parses `[1-9][0-9]*` as `u32`, rejecting `0`, leading zeros, signs, and non-digits.
pub(crate) fn parse_positive_int(s: &str) -> Option<u32> {
    let first = s.bytes().next()?;
    if !(b'1'..=b'9').contains(&first) {
        return None;
    }
    if !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse::<u32>().ok().filter(|&n| n >= 1)
}

/// Parses an A1 cell (`D214`) or non-degenerate range (`A2:F9`), returning `(r1, c1, r2, c2)`.
pub(crate) fn parse_cell_or_range(cell_part: &str) -> Result<(u32, u32, u32, u32), LocateError> {
    if let Some((left, right)) = cell_part.split_once(':') {
        if right.contains(':') {
            return Err(LocateError::NotACell);
        }
        let (r1, c1) = parse_cell_ref(left)?;
        let (r2, c2) = parse_cell_ref(right)?;
        if r1 > r2 || c1 > c2 || (r1 == r2 && c1 == c2) {
            return Err(LocateError::NotACell);
        }
        Ok((r1, c1, r2, c2))
    } else {
        let (r, c) = parse_cell_ref(cell_part)?;
        Ok((r, c, r, c))
    }
}

/// Resolves a workbook `sheet` locator (`NAME!D214` or `NAME!A2:F9`).
pub fn cells(record: &ExtractionToml, text: &str) -> Result<Cells, LocateError> {
    let (sheet_name, cell_part) = sheet_from_locator(text)?;
    let Some((canon_name, meta)) = find_sheet(record, &sheet_name) else {
        return Err(LocateError::UnknownSheet(sheet_name));
    };
    let Some(wr) = record.window_rows.filter(|&w| w >= 1) else {
        return Err(LocateError::Beyond);
    };

    let (r1, c1, r2, c2) = parse_cell_or_range(cell_part)?;

    let max_row = meta.rows.saturating_add(1);
    if r2 > max_row || c2 > meta.columns {
        return Err(LocateError::Beyond);
    }

    let mut rows = Vec::with_capacity((r2 - r1 + 1) as usize);
    for r in r1..=r2 {
        let (window, line) = if r == 1 {
            (meta.first, 1)
        } else {
            let n = r - 1;
            let window = meta
                .first
                .checked_add((n - 1) / wr)
                .ok_or(LocateError::Beyond)?;
            let line = ((n - 1) % wr).checked_add(2).ok_or(LocateError::Beyond)?;
            (window, line)
        };
        rows.push(CellRow {
            sheet_row: r,
            window,
            line,
        });
    }

    Ok(Cells {
        sheet: canon_name.to_owned(),
        first_col: c1,
        last_col: c2,
        rows,
    })
}

/// Resolves a workbook `rec` locator (`NAME!N`, where `N` is a 1-based data row).
pub fn rec(record: &ExtractionToml, key: &str) -> Result<RowAt, LocateError> {
    let (sheet_name, row_part) = match sheet_from_locator(key) {
        Ok(pair) => pair,
        Err(LocateError::MissingSheet) => return Err(LocateError::NotARow),
        Err(other) => return Err(other),
    };
    let Some((canon_name, meta)) = find_sheet(record, &sheet_name) else {
        return Err(LocateError::UnknownSheet(sheet_name));
    };
    let Some(wr) = record.window_rows.filter(|&w| w >= 1) else {
        return Err(LocateError::Beyond);
    };

    let n = parse_positive_int(row_part).ok_or(LocateError::NotARow)?;
    if n > meta.rows {
        return Err(LocateError::Beyond);
    }

    let window = meta
        .first
        .checked_add((n - 1) / wr)
        .ok_or(LocateError::Beyond)?;
    let line = ((n - 1) % wr).checked_add(2).ok_or(LocateError::Beyond)?;

    Ok(RowAt {
        sheet: canon_name.to_owned(),
        n,
        window,
        line,
    })
}

#[cfg(test)]
#[expect(
    clippy::duplicate_mod,
    reason = "shared seeded test RNG is included at file level per card spec"
)]
#[path = "../../../../../tests/support/rng.rs"]
mod rng;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extraction::{ExtractionMethod, Unit, Values, methods};
    use std::collections::BTreeMap;

    fn sample_record() -> ExtractionToml {
        let mut sheets = BTreeMap::new();
        sheets.insert(
            "Rates".to_owned(),
            SheetMeta {
                name: "Rates".to_owned(),
                first: 1,
                last: 3,
                rows: 120,
                columns: 6,
                hidden: false,
            },
        );
        ExtractionToml {
            tool: "xlsx-sheets".to_owned(),
            tool_version: "0.1.0".to_owned(),
            method: ExtractionMethod::parse(methods::XLSX_SHEETS),
            page_count: 3,
            thin_pages: Vec::new(),
            original_sha256: "0".repeat(64),
            pages: BTreeMap::new(),
            locators: BTreeMap::new(),
            unit: Unit::Window,
            window_rows: Some(50),
            row_count: Some(120),
            values: Some(Values::Cached),
            values_only: false,
            values_only_raw: None,
            flags: Vec::new(),
            sheets,
            method_data: None,
            extra: BTreeMap::new(),
        }
    }

    #[test]
    fn locators_never_panic_on_random_text() {
        let record = sample_record();
        let mut r = rng::Rng::new(1);
        for _ in 0..200 {
            let len = (r.next_u64() % 25) as usize;
            let raw = r.bytes(len);
            let s = String::from_utf8_lossy(&raw);
            let _ = cells(&record, &s);
            let _ = rec(&record, &s);
            let _ = sheet_from_locator(&s);
        }
    }
}
