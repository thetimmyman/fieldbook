//! Lenient CSV table extractor (`csv-rows@1`) and `rec` locator resolver (`extract-csv-rows`).
//!
//! **Rules.** Pure: no I/O, no clock. Input and emitted UTF-8 are bounded to 32 MiB; tables over
//! 100,000 data rows or 9,999 windows are refused with [`ExtractError::TooLarge`].

use std::fmt;

use super::methods;
use super::{ExtractError, Extraction, ExtractionToml, Extractor, PageText, TableMeta};

/// Default data rows per window file (`pNNNN.txt`).
pub const WINDOW_ROWS: u32 = 50;

/// Maximum data rows allowed in one CSV extraction (excluding the header row).
pub const MAX_DATA_ROWS: usize = 100_000;

/// Maximum original input size in bytes (32 MiB).
pub const MAX_BYTES: u64 = 33_554_432;

/// Maximum emitted UTF-8 bytes across all window files combined (32 MiB).
pub const MAX_EMITTED_BYTES: u64 = 33_554_432;

/// Maximum window files in one extraction (four-digit `pNNNN.txt` stems).
pub const MAX_WINDOWS: usize = 9_999;

/// Decodes raw CSV bytes into UTF-8 text.
///
/// Accepts UTF-8 (with or without BOM) and UTF-16 LE/BE **only** with a BOM.
/// Rejects invalid UTF-8, NUL bytes/code units, UTF-16 without a BOM, Windows-1252 bytes,
/// and unpaired UTF-16 surrogates with [`ExtractError::NotText`].
pub fn decode(bytes: &[u8]) -> Result<String, ExtractError> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let rest = &bytes[3..];
        if rest.contains(&0) {
            return Err(ExtractError::NotText);
        }
        let s = std::str::from_utf8(rest).map_err(|_| ExtractError::NotText)?;
        return Ok(s.to_owned());
    }

    if bytes.starts_with(&[0xFF, 0xFE]) {
        return decode_utf16(&bytes[2..], true);
    }

    if bytes.starts_with(&[0xFE, 0xFF]) {
        return decode_utf16(&bytes[2..], false);
    }

    if bytes.contains(&0) {
        return Err(ExtractError::NotText);
    }
    let s = std::str::from_utf8(bytes).map_err(|_| ExtractError::NotText)?;
    Ok(s.to_owned())
}

fn decode_utf16(rest: &[u8], little_endian: bool) -> Result<String, ExtractError> {
    if !rest.len().is_multiple_of(2) {
        return Err(ExtractError::NotText);
    }
    let mut units = Vec::with_capacity(rest.len() / 2);
    for chunk in rest.as_chunks::<2>().0 {
        let unit = if little_endian {
            u16::from_le_bytes(*chunk)
        } else {
            u16::from_be_bytes(*chunk)
        };
        if unit == 0 {
            return Err(ExtractError::NotText);
        }
        units.push(unit);
    }
    let mut out = String::with_capacity(units.len());
    for ch in char::decode_utf16(units) {
        let c = ch.map_err(|_| ExtractError::NotText)?;
        out.push(c);
    }
    Ok(out)
}

/// Parses lenient comma-separated CSV text into rows of cells.
///
/// - Rows end at CRLF, LF, or CR; a final line break ends the last row and starts none.
/// - A blank line is a row of one empty cell.
/// - A cell starting with `"` may hold commas, doubled quotes (`""`), and line breaks; text after
///   its closing quote before `,` or a line break is kept as written.
/// - A `"` inside an unquoted cell is kept as written.
/// - Ragged rows are kept without padding.
/// - An unclosed quote at EOF returns `Err(ExtractError::Missing("closing quote"))`.
pub fn parse(text: &str) -> Result<Vec<Vec<String>>, ExtractError> {
    if text.is_empty() {
        return Ok(Vec::new());
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        let mut row: Vec<String> = Vec::new();
        loop {
            if i < len && bytes[i] == b'"' {
                // Quoted cell.
                i += 1;
                let mut cell = String::new();
                let mut closed = false;
                while i < len {
                    if bytes[i] == b'"' {
                        if i + 1 < len && bytes[i + 1] == b'"' {
                            cell.push('"');
                            i += 2;
                        } else {
                            closed = true;
                            i += 1;
                            break;
                        }
                    } else if let Some(ch) = text[i..].chars().next() {
                        cell.push(ch);
                        i += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                if !closed {
                    return Err(ExtractError::Missing("closing quote"));
                }
                // Any text after closing quote up to `,` or line break is kept as written.
                while i < len && bytes[i] != b',' && bytes[i] != b'\r' && bytes[i] != b'\n' {
                    if let Some(ch) = text[i..].chars().next() {
                        cell.push(ch);
                        i += ch.len_utf8();
                    } else {
                        break;
                    }
                }
                row.push(cell);
            } else {
                // Unquoted cell (stray quotes kept as written).
                let start = i;
                while i < len && bytes[i] != b',' && bytes[i] != b'\r' && bytes[i] != b'\n' {
                    i += 1;
                }
                row.push(text[start..i].to_owned());
            }

            if i < len && bytes[i] == b',' {
                i += 1;
                continue;
            }
            if i < len && bytes[i] == b'\r' {
                i += 1;
                if i < len && bytes[i] == b'\n' {
                    i += 1;
                }
                break;
            }
            if i < len && bytes[i] == b'\n' {
                i += 1;
                break;
            }
            break;
        }
        rows.push(row);
    }

    Ok(rows)
}

/// Normalizes one cell for window text: each tab, CRLF, CR, or LF becomes a single space.
fn clean_cell(cell: &str) -> String {
    let mut out = String::with_capacity(cell.len());
    let mut chars = cell.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\t' | '\n' => out.push(' '),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(' ');
            }
            other => out.push(other),
        }
    }
    out
}

fn format_row_line(cells: &[String]) -> String {
    let mut line = String::new();
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            line.push('\t');
        }
        line.push_str(&clean_cell(cell));
    }
    line.push('\n');
    line
}

fn cleaned_cell_byte_len(cell: &str) -> u64 {
    let mut len: u64 = 0;
    let mut chars = cell.chars().peekable();
    while let Some(ch) = chars.next() {
        let add: u64 = match ch {
            '\t' | '\n' => 1,
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                1
            }
            other => other.len_utf8() as u64,
        };
        len = len.saturating_add(add);
    }
    len
}

fn row_line_byte_len(cells: &[String]) -> u64 {
    let mut len: u64 = 0;
    for (idx, cell) in cells.iter().enumerate() {
        if idx > 0 {
            len = len.saturating_add(1);
        }
        len = len.saturating_add(cleaned_cell_byte_len(cell));
    }
    // Trailing '\n'
    len.saturating_add(1)
}

/// Pure CSV table extractor (`csv-rows@1`).
#[derive(Debug, Clone, Copy)]
pub struct CsvRows {
    window_rows: u32,
    max_emitted_bytes: u64,
}

impl Default for CsvRows {
    fn default() -> Self {
        Self::new(WINDOW_ROWS)
    }
}

impl CsvRows {
    /// Creates a [`CsvRows`] extractor with `window_rows` data rows per window (clamped to `>= 1`).
    #[must_use]
    pub const fn new(window_rows: u32) -> Self {
        Self {
            window_rows: if window_rows == 0 { 1 } else { window_rows },
            max_emitted_bytes: MAX_EMITTED_BYTES,
        }
    }

    /// Creates a [`CsvRows`] extractor with a custom emitted-UTF-8 byte cap (for boundary tests).
    #[must_use]
    pub const fn with_max_emitted_bytes(window_rows: u32, max_emitted_bytes: u64) -> Self {
        Self {
            window_rows: if window_rows == 0 { 1 } else { window_rows },
            max_emitted_bytes,
        }
    }

    /// Configured data rows per window.
    #[must_use]
    pub const fn window_rows(&self) -> u32 {
        self.window_rows
    }
}

impl Extractor for CsvRows {
    fn id(&self) -> &'static str {
        "csv-rows@1"
    }

    fn accepts(&self, ext: &str, _head: &[u8]) -> bool {
        ext.eq_ignore_ascii_case("csv")
    }

    fn extract(&self, bytes: &[u8], _ext: &str) -> Result<Extraction, ExtractError> {
        let input_len = bytes.len() as u64;
        if input_len > MAX_BYTES {
            return Err(ExtractError::TooLarge { bytes: input_len });
        }

        let text = decode(bytes)?;
        let rows = parse(&text)?;
        if rows.is_empty() {
            return Err(ExtractError::Missing("header row"));
        }

        let header = &rows[0];
        let data_rows = &rows[1..];
        if data_rows.len() > MAX_DATA_ROWS {
            return Err(ExtractError::TooLarge { bytes: input_len });
        }

        let win_size = self.window_rows as usize;
        let window_count = if data_rows.is_empty() {
            1
        } else {
            data_rows.len().div_ceil(win_size)
        };
        if window_count > MAX_WINDOWS {
            return Err(ExtractError::TooLarge { bytes: input_len });
        }

        // Checked projected UTF-8 byte count across all repeated headers, cells, tabs, and newlines.
        let header_bytes = row_line_byte_len(header);
        let mut projected = header_bytes.saturating_mul(window_count as u64);
        for row in data_rows {
            projected = projected.saturating_add(row_line_byte_len(row));
        }
        if projected > self.max_emitted_bytes {
            return Err(ExtractError::TooLarge { bytes: projected });
        }

        let header_line = format_row_line(header);
        let mut pages = Vec::with_capacity(window_count);

        if data_rows.is_empty() {
            pages.push(PageText {
                number: 1,
                text: header_line,
            });
        } else {
            for (idx, chunk) in data_rows.chunks(win_size).enumerate() {
                let mut buf = String::new();
                buf.push_str(&header_line);
                for row in chunk {
                    buf.push_str(&format_row_line(row));
                }
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "window_count <= MAX_WINDOWS (9_999) fits in u32"
                )]
                let number = (idx + 1) as u32;
                pages.push(PageText { number, text: buf });
            }
        }

        #[expect(
            clippy::cast_possible_truncation,
            reason = "data_rows.len() <= MAX_DATA_ROWS (100_000) fits in u32"
        )]
        let row_count = data_rows.len() as u32;

        #[expect(
            clippy::needless_update,
            reason = "card requires ..TableMeta::default() so future fields edit extraction.rs only"
        )]
        let table = Some(TableMeta {
            window_rows: self.window_rows,
            row_count,
            values_only: false,
            ..TableMeta::default()
        });
        Ok(Extraction {
            method: methods::CSV_ROWS,
            pages,
            table,
        })
    }
}

/// Resolved window file and 1-based line number for a `rec N` locator on a `csv-rows` extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecAt {
    /// 1-based data row number.
    pub n: u32,
    /// 1-based window file number (`pNNNN.txt`).
    pub window: u32,
    /// 1-based line number inside the window file (line 1 is the header; data rows start at 2).
    pub line: u32,
}

/// Failure resolving a `rec` locator against a `csv-rows` extraction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecError {
    /// The key is not a canonical positive integer (`[1-9][0-9]*`).
    NotARow,
    /// The row number exceeds the table's `row_count`.
    Beyond {
        /// Requested 1-based row number.
        n: u32,
        /// Available data rows in the table.
        row_count: u32,
    },
}

impl fmt::Display for RecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotARow => write!(f, "not a positive row number"),
            Self::Beyond { n, row_count } => {
                write!(f, "row {n} is beyond the table's {row_count} data rows")
            }
        }
    }
}

impl std::error::Error for RecError {}

/// Resolves a `rec` locator key (without the `"rec "` prefix) against a `csv-rows` [`ExtractionToml`].
pub fn resolve(ext: &ExtractionToml, key: &str) -> Result<RecAt, RecError> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || !matches!(bytes[0], b'1'..=b'9') || !bytes.iter().all(u8::is_ascii_digit)
    {
        return Err(RecError::NotARow);
    }
    let n = key.parse::<u32>().map_err(|_| RecError::NotARow)?;
    let row_count = ext.row_count.ok_or(RecError::NotARow)?;
    let window_rows = ext
        .window_rows
        .filter(|&w| w >= 1)
        .ok_or(RecError::NotARow)?;

    if n > row_count {
        return Err(RecError::Beyond { n, row_count });
    }

    let window = (n - 1) / window_rows + 1;
    let line = ((n - 1) % window_rows) + 2;
    Ok(RecAt { n, window, line })
}

#[cfg(test)]
#[expect(
    clippy::duplicate_mod,
    reason = "shared seeded test RNG is included at file level per card spec"
)]
#[path = "../../../../tests/support/rng.rs"]
pub(super) mod rng;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extraction::{Unit, Values};

    // --- Step 1: Decoding ---

    #[test]
    fn utf8_is_read() {
        assert_eq!(decode(b"a,b\n1,2\n").unwrap(), "a,b\n1,2\n");
    }

    #[test]
    fn utf8_bom_is_stripped() {
        assert_eq!(decode(b"\xEF\xBB\xBFa,b\n").unwrap(), "a,b\n");
    }

    #[test]
    fn utf16_le_with_bom_is_read() {
        let mut bytes = vec![0xFF, 0xFE];
        for u in "a,b\n".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode(&bytes).unwrap(), "a,b\n");
    }

    #[test]
    fn utf16_be_with_bom_is_read() {
        let mut bytes = vec![0xFE, 0xFF];
        for u in "a,b\n".encode_utf16() {
            bytes.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(decode(&bytes).unwrap(), "a,b\n");
    }

    #[test]
    fn utf16_without_bom_is_not_text() {
        let mut bytes = Vec::new();
        for u in "a,b\n".encode_utf16() {
            bytes.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode(&bytes), Err(ExtractError::NotText));
    }

    #[test]
    fn windows_1252_bytes_are_not_text() {
        assert_eq!(decode(b"price\n\x80100\n"), Err(ExtractError::NotText));
    }

    #[test]
    fn a_nul_byte_is_not_text() {
        assert_eq!(decode(b"a,b\x00c\n"), Err(ExtractError::NotText));
    }

    #[test]
    fn an_unpaired_surrogate_is_not_text() {
        let bytes = [0xFF, 0xFE, 0x00, 0xD8];
        assert_eq!(decode(&bytes), Err(ExtractError::NotText));
    }

    // --- Step 2: Parsing ---

    #[test]
    fn crlf_lf_and_cr_end_rows() {
        let rows = parse("a,b\r\n1,2\n3,4\r5,6").unwrap();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0], vec!["a", "b"]);
        assert_eq!(rows[3], vec!["5", "6"]);
    }

    #[test]
    fn quoted_cell_may_hold_a_comma_and_a_line_break() {
        let rows = parse("a,b\n\"hello, world\",\"line1\nline2\"\n").unwrap();
        assert_eq!(rows[1], vec!["hello, world", "line1\nline2"]);
    }

    #[test]
    fn a_doubled_quote_is_one_quote() {
        let rows = parse("a\n\"say \"\"hi\"\"\"\n").unwrap();
        assert_eq!(rows[1], vec!["say \"hi\""]);
    }

    #[test]
    fn a_stray_quote_in_an_unquoted_cell_is_kept() {
        let rows = parse("a,b\nfoo\"bar,baz\n").unwrap();
        assert_eq!(rows[1], vec!["foo\"bar", "baz"]);
    }

    #[test]
    fn text_after_a_closing_quote_is_kept() {
        let rows = parse("a,b\n\"hello\"tail,ok\n").unwrap();
        assert_eq!(rows[1], vec!["hellotail", "ok"]);
    }

    #[test]
    fn ragged_rows_are_kept() {
        let rows = parse("a,b,c\n1\n2,3,4,5\n").unwrap();
        assert_eq!(rows[0].len(), 3);
        assert_eq!(rows[1].len(), 1);
        assert_eq!(rows[2].len(), 4);
    }

    #[test]
    fn a_final_line_break_adds_no_row() {
        let rows = parse("a\n1\n").unwrap();
        assert_eq!(rows.len(), 2);
    }

    #[test]
    fn a_blank_line_is_a_row() {
        let rows = parse("a\n\n1\n").unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec![""]);
    }

    #[test]
    fn an_open_quote_is_missing() {
        assert_eq!(
            parse("a,b\n\"unclosed,cell\n"),
            Err(ExtractError::Missing("closing quote"))
        );
    }

    // --- Step 3 & 12: Windows & bounds ---

    #[test]
    fn a_table_of_120_rows_makes_windows_of_50_50_20() {
        let mut csv = String::from("id,val\n");
        for i in 1..=120 {
            csv.push_str(&format!("{i},v{i}\n"));
        }
        let ext = CsvRows::default().extract(csv.as_bytes(), "csv").unwrap();
        assert_eq!(ext.pages.len(), 3);
        assert_eq!(ext.pages[0].text.lines().count(), 51);
        assert_eq!(ext.pages[1].text.lines().count(), 51);
        assert_eq!(ext.pages[2].text.lines().count(), 21);
        let meta = ext.table.unwrap();
        assert_eq!(meta.window_rows, 50);
        assert_eq!(meta.row_count, 120);
        assert!(!meta.values_only);
    }

    #[test]
    fn every_window_starts_with_the_header() {
        let mut csv = String::from("col1,col2\n");
        for i in 1..=105 {
            csv.push_str(&format!("r{i},x\n"));
        }
        let ext = CsvRows::default().extract(csv.as_bytes(), "csv").unwrap();
        for page in &ext.pages {
            assert_eq!(page.text.lines().next(), Some("col1\tcol2"));
        }
    }

    #[test]
    fn row_count_excludes_the_header() {
        let ext = CsvRows::default()
            .extract(b"h1,h2\na,b\nc,d\n", "csv")
            .unwrap();
        assert_eq!(ext.table.unwrap().row_count, 2);
    }

    #[test]
    fn a_header_only_table_has_one_window_and_no_rows() {
        let ext = CsvRows::default().extract(b"h1,h2\n", "csv").unwrap();
        assert_eq!(ext.pages.len(), 1);
        assert_eq!(ext.pages[0].text, "h1\th2\n");
        assert_eq!(ext.table.unwrap().row_count, 0);
    }

    #[test]
    fn tab_and_line_break_in_a_cell_become_one_space() {
        let ext = CsvRows::default()
            .extract(b"h\n\"a\tb\nc\"\n", "csv")
            .unwrap();
        assert_eq!(ext.pages[0].text, "h\na b c\n");
    }

    #[test]
    fn crlf_in_a_cell_is_one_space() {
        let ext = CsvRows::default()
            .extract(b"h\n\"a\r\nb\"\n", "csv")
            .unwrap();
        assert_eq!(ext.pages[0].text, "h\na b\n");
    }

    #[test]
    fn an_empty_input_has_no_header() {
        assert_eq!(
            CsvRows::default().extract(b"", "csv"),
            Err(ExtractError::Missing("header row"))
        );
    }

    #[test]
    fn more_than_100000_rows_is_too_large() {
        let mut csv = String::from("a\n");
        for _ in 0..=MAX_DATA_ROWS {
            csv.push_str("1\n");
        }
        assert!(matches!(
            CsvRows::default().extract(csv.as_bytes(), "csv"),
            Err(ExtractError::TooLarge { .. })
        ));
    }

    #[test]
    fn more_than_32_mib_is_too_large() {
        let limit = usize::try_from(MAX_BYTES).unwrap();
        let big = vec![b'a'; limit + 1];
        assert_eq!(
            CsvRows::default().extract(&big, "csv"),
            Err(ExtractError::TooLarge {
                bytes: MAX_BYTES + 1
            })
        );
    }

    #[test]
    fn more_than_9999_windows_is_too_large() {
        let mut csv = String::from("a\n");
        for _ in 0..=MAX_WINDOWS {
            csv.push_str("1\n");
        }
        assert!(matches!(
            CsvRows::new(1).extract(csv.as_bytes(), "csv"),
            Err(ExtractError::TooLarge { .. })
        ));
    }

    #[test]
    fn same_input_same_output() {
        let input = b"a,b\n1,2\n3,4\n";
        let e1 = CsvRows::default().extract(input, "csv").unwrap();
        let e2 = CsvRows::default().extract(input, "csv").unwrap();
        assert_eq!(e1, e2);
    }

    #[test]
    fn utf16_and_utf8_give_the_same_text_files() {
        let s = "a,b\n1,2\n3,4\n";
        let mut utf16 = vec![0xFF, 0xFE];
        for u in s.encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        let e8 = CsvRows::default().extract(s.as_bytes(), "csv").unwrap();
        let e16 = CsvRows::default().extract(&utf16, "csv").unwrap();
        assert_eq!(e8, e16);
    }

    #[test]
    fn table_meta_default_is_empty() {
        let m = TableMeta::default();
        assert_eq!(m.window_rows, 0);
        assert_eq!(m.row_count, 0);
        assert!(!m.values_only);
        assert_eq!(Values::default(), Values::AsWritten);
        assert_eq!(Unit::default(), Unit::Page);
    }

    #[test]
    fn emitted_byte_limit_counts_repeated_headers() {
        // Header is "HEADER_LONG\n" (12 bytes), 2 data rows "1\n", "2\n" (2 bytes each).
        // With window_rows = 1 -> 2 windows -> 2*12 + 4 = 28 bytes emitted.
        let csv = b"HEADER_LONG\n1\n2\n";
        assert!(
            CsvRows::with_max_emitted_bytes(1, 28)
                .extract(csv, "csv")
                .is_ok()
        );
        assert_eq!(
            CsvRows::with_max_emitted_bytes(1, 27).extract(csv, "csv"),
            Err(ExtractError::TooLarge { bytes: 28 })
        );
    }

    #[test]
    fn random_and_mutated_bytes_never_panic() {
        let mut r = rng::Rng::new(1);
        let _block = r.bytes(1 << 20);
        for _ in 0..200 {
            let len = (r.next_u64() % 513) as usize;
            let bytes = r.bytes(len);
            let _ = decode(&bytes);
            let _ = CsvRows::default().extract(&bytes, "csv");
            if let Ok(s) = std::str::from_utf8(&bytes) {
                let _ = parse(s);
            }
        }

        // Also mutate original.csv and original-utf16.csv (first 512 bytes): each byte flipped and deleted.
        let orig_utf8: &[u8] =
            include_bytes!("../../../../tests/fixtures/extract/csv-rows/original.csv");
        let orig_utf16: &[u8] =
            include_bytes!("../../../../tests/fixtures/extract/csv-rows/original-utf16.csv");
        for sample in [orig_utf8, orig_utf16] {
            let cut = &sample[..sample.len().min(512)];
            for i in 0..cut.len() {
                let mut flipped = cut.to_vec();
                flipped[i] ^= 0xFF;
                let _ = decode(&flipped);
                let _ = CsvRows::default().extract(&flipped, "csv");
                if let Ok(s) = std::str::from_utf8(&flipped) {
                    let _ = parse(s);
                }

                let mut deleted = cut.to_vec();
                deleted.remove(i);
                let _ = decode(&deleted);
                let _ = CsvRows::default().extract(&deleted, "csv");
                if let Ok(s) = std::str::from_utf8(&deleted) {
                    let _ = parse(s);
                }
            }
        }

        let dummy_ext = ExtractionToml {
            tool: "csv-rows".to_owned(),
            tool_version: "1".to_owned(),
            method: methods::ExtractionMethod::parse(methods::CSV_ROWS),
            page_count: 3,
            thin_pages: Vec::new(),
            original_sha256: "0".repeat(64),
            pages: std::collections::BTreeMap::new(),
            locators: std::collections::BTreeMap::new(),
            unit: Unit::Window,
            window_rows: Some(50),
            row_count: Some(120),
            values: Some(Values::AsWritten),
            values_only: false,
            values_only_raw: None,
            method_data: None,
            extra: std::collections::BTreeMap::new(),
        };

        for _ in 0..200 {
            let len = (r.next_u64() % 17) as usize;
            let bytes = r.bytes(len);
            let key = String::from_utf8_lossy(&bytes);
            let _ = resolve(&dummy_ext, &key);
        }
    }
}
